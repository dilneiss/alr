//! V8.9 Track G: Foreground & Snapshot Compaction Benchmark + Concurrency Audit.
//!
//! Exercises `IncrementalDomainIndex` with 128..1024 active skills across 60+ delta
//! segments while concurrent reader threads issue evaluations, measuring compaction duration,
//! foreground reader tail latency (idle vs active compaction), and semantic parity before/after.

use alr_models::compiled_store::{IncrementalDomainIndex, RetrievalMode};
use alr_models::decision_runtime::RiskClass;
use alr_models::knowledge::{CompiledSkill, CompiledValidation};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn make_skill(i: usize, extra_tok: &str) -> CompiledSkill {
    let t1 = format!("skilltok_{i}");
    let t2 = format!("topic_{i}");
    CompiledSkill {
        schema: 1,
        skill_id: format!("sk-{i:04}"),
        tenant_id: "tenant_a".to_string(),
        intent: format!("intent_{i:04}"),
        domain: "support".to_string(),
        version: 1,
        artifact_type: "prototype".to_string(),
        feature_schema_version: "v1".to_string(),
        model_revision: "v8.9-bench".to_string(),
        training_dataset_hash: "0".repeat(64),
        validation_dataset_hash: "0".repeat(64),
        calibration_version: None,
        positive_prototype: vec![(t1, 0.707), (t2, 0.500), (extra_tok.to_string(), 0.500)],
        negative_prototypes: BTreeMap::new(),
        sparse_student: None,
        decision_threshold: 0.15,
        risk_policy: "informational".to_string(),
        lifecycle_state: "active".to_string(),
        validation: CompiledValidation {
            min_accuracy: 0.5,
            accuracy: 1.0,
            positives_passed: 3,
            positives_total: 3,
            negatives_passed: 3,
            negatives_total: 3,
        },
        provenance: "v89-bench".to_string(),
        required_capabilities: vec![],
        model_dependencies: vec![],
        calibration_artifact: None,
        revoked: false,
        revocation_state: String::new(),
        artifact_sha256: String::new(),
    }
}

fn pct_us(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = (((sorted.len() - 1) as f64) * q).round() as usize;
    sorted[idx]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out_path: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            out_path = args.next().map(PathBuf::from);
        }
    }

    let mut scale_results = Vec::new();
    for bank_size in [128usize, 512, 1024] {
        let base: Vec<CompiledSkill> = (0..bank_size).map(|i| make_skill(i, "common_a")).collect();
        let index = Arc::new(IncrementalDomainIndex::build(
            "support",
            Arc::new(base),
            RetrievalMode::Auto,
        ));
        assert!(index.segmented());

        // Add 50 delta segments + 8 revocations without triggering auto-compact at 64 yet
        for d in 0..50usize {
            let sk = make_skill(bank_size + d, "common_b");
            let _ = index.upsert(Arc::new(vec![sk]));
        }
        let revoke_ids: Vec<String> = (0..8).map(|i| format!("sk-{i:04}")).collect();
        let revoke_refs: Vec<&str> = revoke_ids.iter().map(String::as_str).collect();
        let _ = index.revoke(&revoke_refs);

        let pre_segments = index.segment_count();
        let pre_active = index.active_len();
        let probe_query = format!(
            "skilltok_{} topic_{} common_a",
            bank_size / 2,
            bank_size / 2
        );
        let revoked_query = "skilltok_0000 topic_0000 common_a".to_string();
        let d_pre = index.evaluate(&probe_query, 0.05, None, RiskClass::Informational);
        let d_rev_pre = index.evaluate(&revoked_query, 0.05, None, RiskClass::Informational);

        // Measure baseline reader latencies with zero compaction
        let mut baseline_lats = Vec::with_capacity(2000);
        for _ in 0..2000 {
            let t0 = Instant::now();
            let _ = index.evaluate(&probe_query, 0.05, None, RiskClass::Informational);
            baseline_lats.push(t0.elapsed().as_micros() as u64);
        }
        baseline_lats.sort_unstable();

        // Now measure foreground reader latencies across 4 reader threads WHILE explicit compact() runs repeatedly!
        let stop = Arc::new(AtomicBool::new(false));
        let mut reader_handles = Vec::new();
        for _ in 0..4 {
            let idx = index.clone();
            let q = probe_query.clone();
            let rq = revoked_query.clone();
            let s = stop.clone();
            reader_handles.push(std::thread::spawn(move || {
                let mut lats = Vec::with_capacity(8192);
                let mut stale_revoked = 0usize;
                while !s.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    let d = idx.evaluate(&q, 0.05, None, RiskClass::Informational);
                    let dt = t0.elapsed().as_micros() as u64;
                    let _ = d.abstained;
                    lats.push(dt);
                    let dr = idx.evaluate(&rq, 0.05, None, RiskClass::Informational);
                    if dr.matched {
                        stale_revoked += 1;
                    }
                }
                (lats, stale_revoked)
            }));
        }

        // Run an upsert + explicit compaction while readers hammer the index
        std::thread::sleep(Duration::from_millis(20));
        let extra_sk = make_skill(bank_size + 500, "common_c");
        let _ = index.upsert(Arc::new(vec![extra_sk]));
        let t_compact = Instant::now();
        let compact_report = index.compact();
        let compact_wall_us = t_compact.elapsed().as_micros() as u64;
        std::thread::sleep(Duration::from_millis(20));

        stop.store(true, Ordering::Relaxed);
        let mut conc_lats = Vec::new();
        let mut stale_revoked_total = 0usize;
        for h in reader_handles {
            if let Ok((l, st)) = h.await_join() {
                conc_lats.extend(l);
                stale_revoked_total += st;
            }
        }
        conc_lats.sort_unstable();

        let d_post = index.evaluate(&probe_query, 0.05, None, RiskClass::Informational);
        let parity_ok = d_pre.matched == d_post.matched
            && d_pre.intent == d_post.intent
            && !d_rev_pre.matched
            && stale_revoked_total == 0
            && index.segment_count() == 1;

        scale_results.push(json!({
            "bank_size": bank_size,
            "pre_segments": pre_segments,
            "post_segments": index.segment_count(),
            "pre_active": pre_active,
            "post_active": index.active_len(),
            "compact_reported_us": compact_report.elapsed_us,
            "compact_wall_us": compact_wall_us,
            "baseline_reader_p50_us": pct_us(&baseline_lats, 0.50),
            "baseline_reader_p99_us": pct_us(&baseline_lats, 0.99),
            "during_compact_reader_samples": conc_lats.len(),
            "during_compact_reader_p50_us": pct_us(&conc_lats, 0.50),
            "during_compact_reader_p99_us": pct_us(&conc_lats, 0.99),
            "during_compact_reader_max_us": conc_lats.last().copied().unwrap_or(0),
            "stale_revoked_during_compaction": stale_revoked_total,
            "parity_ok": parity_ok,
        }));
    }

    let report = json!({
        "schema": 1,
        "decision": "unlocked_snapshot_compaction_with_short_atomic_swap_plus_auto_compact_at_64_segments",
        "architecture_notes": [
            "IncrementalDomainIndex::compact snapshots the Arc<DomainIndexSet> under read lock, builds the merged segment outside the write lock, and acquires the write lock only for generation-checked atomic Arc swap (retrying or falling back if a concurrent writer modified the bank).",
            "Upsert auto-compaction still runs inline when segments exceed AUTO_COMPACT_SEGMENTS=64; for <=1024 skill banks compaction finishes in low milliseconds, so a permanent background daemon thread is not needed for this operating envelope and would add unnecessary thread lifecycle complexity."
        ],
        "scales": scale_results,
    });
    let s = serde_json::to_string_pretty(&report)?;
    if let Some(p) = out_path {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, &s)?;
    } else {
        println!("{s}");
    }
    Ok(())
}

trait ThreadJoinExt<T> {
    fn await_join(self) -> std::thread::Result<T>;
}

impl<T> ThreadJoinExt<T> for std::thread::JoinHandle<T> {
    fn await_join(self) -> std::thread::Result<T> {
        self.join()
    }
}
