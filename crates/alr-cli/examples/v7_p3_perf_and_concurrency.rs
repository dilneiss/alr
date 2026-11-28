//! V7 Phase 3: Hot-path optimization verification, 1..1,000 compiled skill scaling,
//! JevTypedJudgeEngine / SystemOneEngine warm profiling, VersionedDecisionCache &
//! ConcurrentSkillRegistry concurrency stress, and live HTTP REST + MCP load (c = 1..500).
//!
//! Writes:
//! * `data/audit/v7/v7-performance.json`
//! * `data/audit/v7/v7-concurrency.json`

use alr_agent::systemone::{
    SystemOneEngine, SystemOneQuestionDef, SystemOneQuestionType, SystemOneRequest,
};
use alr_models::cache_policy::{DecisionCacheEpoch, VersionedDecisionCache};
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{CompiledDomainIndex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::compression::SharedFeaturesSkillBank;
use alr_models::compression_v2::process_peak_rss_bytes;
use alr_models::continuous_learning::{
    ApproverRole, ConcurrentSkillRegistry, GovernanceActor, PromotionCriteria,
    ShadowComparisonEvidence,
};
use alr_models::decision_runtime::{RiskClass, UnifiedDecisionService};
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::jev_playground::{
    JevDecisionRequest, JevPlaygroundPreset, JevState, JevTypedJudgeEngine,
};
use alr_models::knowledge::{
    CompiledSkill, KnowledgeCompiler, KnowledgeProposal, DEFAULT_ALLOWLISTED_CAPABILITIES,
};
use alr_models::learner::LabeledExample;
use alr_models::open_world::SparseClassCentroids;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct LatencyStats {
    count: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_us: f64,
    req_per_sec: f64,
}

impl LatencyStats {
    fn from_nanos(samples_ns: &mut [u128], wall_secs: f64) -> Self {
        if samples_ns.is_empty() {
            return Self::default();
        }
        samples_ns.sort_unstable();
        let n = samples_ns.len();
        let pct = |num: usize, den: usize| -> f64 {
            let idx = ((n - 1) * num) / den;
            samples_ns[idx] as f64 / 1_000.0
        };
        let sum_ns: u128 = samples_ns.iter().copied().sum();
        let mean_us = (sum_ns as f64 / n as f64) / 1_000.0;
        let max_us = samples_ns[n - 1] as f64 / 1_000.0;
        let rps = if wall_secs > 0.0 {
            n as f64 / wall_secs
        } else {
            0.0
        };
        Self {
            count: n,
            p50_us: round2(pct(50, 100)),
            p95_us: round2(pct(95, 100)),
            p99_us: round2(pct(99, 100)),
            max_us: round2(max_us),
            mean_us: round2(mean_us),
            req_per_sec: round2(rps),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "p50_us": self.p50_us,
            "p95_us": self.p95_us,
            "p99_us": self.p99_us,
            "max_us": self.max_us,
            "mean_us": self.mean_us,
            "req_per_sec": self.req_per_sec,
        })
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

#[cfg(target_os = "windows")]
fn child_memory_bytes(child: &Child) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }
    extern "system" {
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let handle = child.as_raw_handle();
    let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) };
    if ok != 0 {
        Some((
            counters.WorkingSetSize as u64,
            counters.PeakWorkingSetSize as u64,
        ))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn child_memory_bytes(child: &Child) -> Option<(u64, u64)> {
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok()?;
    let mut rss = None;
    let mut hwm = None;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            rss = Some(kb * 1024);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            hwm = Some(kb * 1024);
        }
    }
    match (rss, hwm) {
        (Some(r), Some(h)) => Some((r, h)),
        (Some(r), None) => Some((r, r)),
        (None, Some(h)) => Some((h, h)),
        _ => None,
    }
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_loopback_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn default_alr_binary() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "alr.exe" } else { "alr" };
    let rel = PathBuf::from("target/release").join(exe_name);
    if rel.exists() {
        return Some(rel);
    }
    let dbg = PathBuf::from("target/debug").join(exe_name);
    if dbg.exists() {
        return Some(dbg);
    }
    None
}

fn temp_workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("alr-v7-p3-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp workdir");
    dir
}

fn group_by_label<'a>(examples: &'a [IntentExample]) -> BTreeMap<&'a str, Vec<&'a IntentExample>> {
    let mut map: BTreeMap<&'a str, Vec<&'a IntentExample>> = BTreeMap::new();
    for ex in examples {
        if !ex.is_oos && ex.label != "oos" {
            map.entry(ex.label.as_str()).or_default().push(ex);
        }
    }
    map
}

fn compile_domain_prototype_skill(
    skill_id: &str,
    intent: &str,
    domain: &str,
    positives: &[&str],
    negatives: &[(&str, &str)],
) -> CompiledSkill {
    let mut examples = Vec::with_capacity(positives.len() + negatives.len());
    for &t in positives {
        examples.push(LabeledExample::new(t, intent));
    }
    for &(t, lbl) in negatives {
        examples.push(LabeledExample::new(t, lbl));
    }
    let mut prop = KnowledgeProposal::from_examples(skill_id, intent, domain, examples);
    prop.positive_checks = positives.iter().take(2).map(|s| s.to_string()).collect();
    prop.negative_checks = negatives
        .iter()
        .take(2)
        .map(|(s, _)| s.to_string())
        .collect();
    let compiler = KnowledgeCompiler::default();
    let mut compiled = compiler.compile(&prop).expect("compile prototype skill");
    compiled.lifecycle_state = "active".to_string();
    compiled.revoked = false;
    compiled
}

struct SevenSkillSuite {
    proto_skills: Vec<CompiledSkill>,
    student_skills: Vec<CompiledSkill>,
    shared_bank: SharedFeaturesSkillBank,
    val_pairs: Vec<(String, String)>,
}

fn compile_7_skill_suite(dev: &[IntentExample], val: &[IntentExample]) -> SevenSkillSuite {
    let dev_by_lbl = group_by_label(dev);
    let val_by_lbl = group_by_label(val);

    let mut chosen: Vec<String> = dev_by_lbl
        .iter()
        .filter(|(lbl, rows)| {
            rows.len() >= 10 && val_by_lbl.get(*lbl).is_some_and(|v| v.len() >= 6)
        })
        .map(|(lbl, _)| (*lbl).to_string())
        .collect();
    chosen.sort();
    chosen.truncate(7);

    let mut tr_texts: Vec<&str> = Vec::new();
    let mut tr_labels: Vec<&str> = Vec::new();
    let mut val_pairs: Vec<(String, String)> = Vec::new();

    for lbl in &chosen {
        for ex in &dev_by_lbl[lbl.as_str()] {
            tr_texts.push(ex.text.as_str());
            tr_labels.push(ex.label.as_str());
        }
        for ex in &val_by_lbl[lbl.as_str()] {
            val_pairs.push((ex.text.clone(), ex.label.clone()));
        }
    }

    // 1. Prototype skills via KnowledgeCompiler
    let mut proto_skills = Vec::with_capacity(chosen.len());
    for (idx, lbl) in chosen.iter().enumerate() {
        let pos: Vec<&str> = dev_by_lbl[lbl.as_str()]
            .iter()
            .take(12)
            .map(|e| e.text.as_str())
            .collect();
        let mut neg: Vec<(&str, &str)> = Vec::new();
        for (o_idx, other) in chosen.iter().enumerate() {
            if o_idx == idx {
                continue;
            }
            for ex in dev_by_lbl[other.as_str()].iter().take(4) {
                neg.push((ex.text.as_str(), ex.label.as_str()));
            }
        }
        let mut sk =
            compile_domain_prototype_skill(&format!("skill-b77-{idx}"), lbl, "banking", &pos, &neg);
        sk.decision_threshold = 0.12;
        proto_skills.push(sk);
    }

    // 2. Shared SparseLinearClassifier student wrapped across 7 CompiledSkills
    let student = SparseLinearClassifier::fit(
        &tr_texts,
        &tr_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.10,
            batch_size: 32,
            seed: 42,
        },
    );
    let mut student_skills = Vec::with_capacity(chosen.len());
    for (idx, _lbl) in chosen.iter().enumerate() {
        let mut base = proto_skills[idx].clone();
        base.skill_id = format!("student-b77-{idx}");
        base.sparse_student = Some(student.clone());
        base.decision_threshold = 0.20;
        student_skills.push(base);
    }

    // 3. SharedFeaturesSkillBank reference
    let centroids = SparseClassCentroids::fit(&student.vectorizer, &tr_texts, &tr_labels);
    let shared_bank = SharedFeaturesSkillBank::from_multiclass(
        &student,
        &centroids,
        RiskClass::Financial,
        0.20,
        0.05,
    );

    SevenSkillSuite {
        proto_skills,
        student_skills,
        shared_bank,
        val_pairs,
    }
}

fn build_scaling_skills(
    b77_dev: &[IntentExample],
    clinc_dev: &[IntentExample],
    target_count: usize,
) -> (Vec<CompiledSkill>, Vec<String>) {
    let mut raw_classes: Vec<(String, Vec<String>)> = Vec::new();
    for (prefix, dataset) in [("b77", b77_dev), ("clinc", clinc_dev)] {
        let grp = group_by_label(dataset);
        for (lbl, rows) in grp {
            if rows.len() >= 3 {
                raw_classes.push((
                    format!("{prefix}_{lbl}"),
                    rows.iter().take(6).map(|r| r.text.clone()).collect(),
                ));
            }
        }
    }

    // Deterministic synthetic domain intents beyond the 227 real Banking77 + CLINC150 classes
    // so we benchmark full 1,000-skill scaling without recycling identical weights.
    const DOMAINS: &[&str] = &[
        "treasury",
        "compliance",
        "logistics",
        "payroll",
        "procurement",
        "customs",
        "telephony",
        "inventory",
        "underwriting",
        "settlement",
    ];
    const VERBS: &[&str] = &[
        "authorize",
        "reconcile",
        "audit",
        "expedite",
        "suspend",
        "escalate",
        "archive",
        "validate",
        "allocate",
        "amend",
    ];
    const OBJECTS: &[&str] = &[
        "ledger",
        "manifest",
        "schedule",
        "clearance",
        "voucher",
        "rebate",
        "mandate",
        "escrow",
        "dispatch",
        "quota",
    ];
    let mut synth_idx = 0usize;
    while raw_classes.len() < target_count {
        let d = DOMAINS[synth_idx % DOMAINS.len()];
        let v = VERBS[(synth_idx / DOMAINS.len()) % VERBS.len()];
        let o = OBJECTS[(synth_idx / (DOMAINS.len() * VERBS.len())) % OBJECTS.len()];
        let code = format!("kw{synth_idx:04}x");
        let intent = format!("synth_{d}_{v}_{o}_{synth_idx:04}");
        let texts = vec![
            format!("please {v} the {d} {o} ticket {code} immediately"),
            format!("need team to {v} pending {d} {o} workflow {code}"),
            format!("requesting {v} action for {d} {o} batch {code}"),
            format!("help verify and {v} this {d} {o} reference {code}"),
        ];
        raw_classes.push((intent, texts));
        synth_idx += 1;
    }

    let n_use = target_count.min(raw_classes.len());
    let mut skills = Vec::with_capacity(n_use);
    let mut queries = Vec::with_capacity(100);
    for i in 0..n_use {
        let (intent, texts) = &raw_classes[i];
        let next_i = (i + 1) % n_use;
        let next_j = (i + 7) % n_use;
        let pos: Vec<&str> = texts.iter().map(String::as_str).collect();
        let neg = vec![
            (
                raw_classes[next_i].1[0].as_str(),
                raw_classes[next_i].0.as_str(),
            ),
            (
                raw_classes[next_j].1[0].as_str(),
                raw_classes[next_j].0.as_str(),
            ),
        ];
        let mut sk = compile_domain_prototype_skill(
            &format!("scale-sk-{i:04}"),
            intent,
            "enterprise",
            &pos,
            &neg,
        );
        sk.decision_threshold = 0.08;
        skills.push(sk);
        if i % (n_use / 40).max(1) == 0 && queries.len() < 40 {
            queries.push(texts.last().cloned().unwrap_or_default());
        }
    }
    if queries.is_empty() {
        queries.push("cancel transfer order and issue refund".to_string());
    }
    (skills, queries)
}

fn benchmark_p3_1_performance() -> Result<Value, Box<dyn std::error::Error>> {
    let store = DatasetStore::from_env();
    let b77_bundle = store.load_dev_intent_bundle("banking77")?;
    let clinc_bundle = store.load_dev_intent_bundle("clinc150")?;
    let b77_dev = &b77_bundle.train;
    let b77_val = &b77_bundle.validation;
    let clinc_dev = &clinc_bundle.train;

    // --- 1. A/B 7-skill active Banking77 domain ---
    let SevenSkillSuite {
        proto_skills: proto_7,
        student_skills: student_7,
        shared_bank: shared_bank_7,
        val_pairs,
    } = compile_7_skill_suite(b77_dev, b77_val);
    let proto_index_7 = CompiledDomainIndex::build("banking", &proto_7);
    let student_index_7 = CompiledDomainIndex::build("banking", &student_7);
    let indexed_shared_7 = shared_bank_7.compile_indexed();

    let n_iters = (val_pairs.len() * 30).max(2000);
    let query_at = |i: usize| -> (&str, &str) {
        let (q, l) = &val_pairs[i % val_pairs.len()];
        (q.as_str(), l.as_str())
    };

    // Warm up each evaluator briefly
    for i in 0..50 {
        let (q, _) = query_at(i);
        let _ = MultiSkillExecutor::evaluate_loaded_baseline(
            &proto_7,
            "banking",
            q,
            0.05,
            None,
            RiskClass::Financial,
        );
        let _ = proto_index_7.evaluate(q, 0.05, None, RiskClass::Financial);
        let _ = student_index_7.evaluate(q, 0.05, None, RiskClass::Financial);
        let _ = indexed_shared_7.evaluate(q);
    }

    fn run_bench<F: FnMut(&str) -> (bool, Option<String>)>(
        name: &str,
        ram_bytes: usize,
        val_pairs: &[(String, String)],
        n_iters: usize,
        mut eval_fn: F,
    ) -> Value {
        let mut lats = Vec::with_capacity(n_iters);
        let mut ok_cnt = 0usize;
        let mut matched_cnt = 0usize;
        let t_wall = Instant::now();
        for i in 0..n_iters {
            let (q, lbl) = &val_pairs[i % val_pairs.len()];
            let t0 = Instant::now();
            let (matched, pred) = eval_fn(q.as_str());
            lats.push(t0.elapsed().as_nanos());
            if matched {
                matched_cnt += 1;
                if pred.as_deref() == Some(lbl.as_str()) {
                    ok_cnt += 1;
                }
            }
        }
        let wall_s = t_wall.elapsed().as_secs_f64();
        let stats = LatencyStats::from_nanos(&mut lats, wall_s);
        json!({
            "mode": name,
            "skills": 7,
            "ram_bytes": ram_bytes,
            "iterations": n_iters,
            "matched_fraction": round4(matched_cnt as f64 / n_iters as f64),
            "selective_accuracy": round4(ok_cnt as f64 / matched_cnt.max(1) as f64),
            "overall_accuracy": round4(ok_cnt as f64 / n_iters as f64),
            "latency": stats.to_json(),
        })
    }

    let b6_proto = run_bench(
        "v6_baseline_prototype_linear",
        proto_7
            .iter()
            .map(|s| s.positive_prototype.len() * 24 + s.negative_prototypes.len() * 64)
            .sum(),
        &val_pairs,
        n_iters,
        |q| {
            let d = MultiSkillExecutor::evaluate_loaded_baseline(
                &proto_7,
                "banking",
                q,
                0.05,
                None,
                RiskClass::Financial,
            );
            (d.matched, d.intent)
        },
    );
    let b7_proto = run_bench(
        "v7_compiled_domain_index_proto",
        proto_index_7.total_ram_bytes(),
        &val_pairs,
        n_iters,
        |q| {
            let d = proto_index_7.evaluate(q, 0.05, None, RiskClass::Financial);
            (d.matched, d.intent)
        },
    );
    let b6_student = run_bench(
        "v6_baseline_student_linear",
        student_7
            .iter()
            .filter_map(|s| s.sparse_student.as_ref().map(|c| c.weight_bytes()))
            .sum(),
        &val_pairs,
        n_iters,
        |q| {
            let d = MultiSkillExecutor::evaluate_loaded_baseline(
                &student_7,
                "banking",
                q,
                0.05,
                None,
                RiskClass::Financial,
            );
            (d.matched, d.intent)
        },
    );
    let b7_student = run_bench(
        "v7_compiled_domain_index_student",
        student_index_7.total_ram_bytes(),
        &val_pairs,
        n_iters,
        |q| {
            let d = student_index_7.evaluate(q, 0.05, None, RiskClass::Financial);
            (d.matched, d.intent)
        },
    );
    let b6_shared_idx = run_bench(
        "v6_indexed_shared_skill_bank",
        indexed_shared_7.total_ram_bytes(),
        &val_pairs,
        n_iters,
        |q| {
            let d = indexed_shared_7.evaluate(q);
            (d.matched, d.intent)
        },
    );

    let base_proto_p50 = b6_proto["latency"]["p50_us"].as_f64().unwrap_or(1.0);
    let new_proto_p50 = b7_proto["latency"]["p50_us"].as_f64().unwrap_or(1.0);
    let base_student_p50 = b6_student["latency"]["p50_us"].as_f64().unwrap_or(1.0);
    let new_student_p50 = b7_student["latency"]["p50_us"].as_f64().unwrap_or(1.0);

    // --- 2. 1..1,000 Compiled Skill Scaling Sweep ---
    let (all_1000, scale_queries) = build_scaling_skills(b77_dev, clinc_dev, 1000);
    let mut scaling_rows = Vec::new();
    for &k in &[1usize, 7, 25, 100, 250, 500, 1000] {
        let slice = &all_1000[..k];
        let t_build = Instant::now();
        let idx = CompiledDomainIndex::build("enterprise", slice);
        let build_ms = round2(t_build.elapsed().as_secs_f64() * 1000.0);
        let iters = if k >= 500 { 600 } else { 1500 };

        for q in scale_queries.iter().take(10) {
            let _ = idx.evaluate(q, 0.05, None, RiskClass::Informational);
        }
        let mut v7_lats = Vec::with_capacity(iters);
        let t_w7 = Instant::now();
        for i in 0..iters {
            let q = &scale_queries[i % scale_queries.len()];
            let t0 = Instant::now();
            let _ = idx.evaluate(q, 0.05, None, RiskClass::Informational);
            v7_lats.push(t0.elapsed().as_nanos());
        }
        let v7_stats = LatencyStats::from_nanos(&mut v7_lats, t_w7.elapsed().as_secs_f64());

        // Compare against legacy unindexed linear evaluator (fewer iters at N>=500)
        let base_iters = if k >= 500 {
            40
        } else if k >= 100 {
            120
        } else {
            400
        };
        let mut base_lats = Vec::with_capacity(base_iters);
        let t_wb = Instant::now();
        for i in 0..base_iters {
            let q = &scale_queries[i % scale_queries.len()];
            let t0 = Instant::now();
            let _ = MultiSkillExecutor::evaluate_loaded_baseline(
                slice,
                "enterprise",
                q,
                0.05,
                None,
                RiskClass::Informational,
            );
            base_lats.push(t0.elapsed().as_nanos());
        }
        let base_stats = LatencyStats::from_nanos(&mut base_lats, t_wb.elapsed().as_secs_f64());

        scaling_rows.push(json!({
            "skills": k,
            "build_ms": build_ms,
            "index_ram_bytes": idx.total_ram_bytes(),
            "v7_indexed": v7_stats.to_json(),
            "v6_linear_baseline": base_stats.to_json(),
            "speedup_p50_x": round2(base_stats.p50_us / v7_stats.p50_us.max(0.01)),
            "speedup_rps_x": round2(v7_stats.req_per_sec / base_stats.req_per_sec.max(0.01)),
        }));
    }

    // --- 3. JevTypedJudgeEngine & SystemOneEngine Warm Evaluation ---
    let jev = JevTypedJudgeEngine::new();
    let sysone = SystemOneEngine::new();
    let svc = UnifiedDecisionService::from_env("alr-v7-perf");
    let presets = JevPlaygroundPreset::all_presets();
    let mut varied_jev_reqs: Vec<JevDecisionRequest> = Vec::with_capacity(64);
    for i in 0..64 {
        let base = &presets[i % presets.len()].request;
        let mut cloned = base.clone();
        let mutated_state = match &cloned.state {
            JevState::Texto(s) => JevState::Texto(format!("{s} [trace_id={i}]")),
            JevState::Objeto(v) => {
                let mut obj = v.clone();
                if let Some(m) = obj.as_object_mut() {
                    m.insert("bench_seq".into(), json!(i));
                }
                JevState::Objeto(obj)
            }
        };
        cloned.state = mutated_state;
        varied_jev_reqs.push(cloned);
    }

    let mut sys_reqs: Vec<SystemOneRequest> = Vec::with_capacity(64);
    for (i, jreq) in varied_jev_reqs.iter().enumerate() {
        let mut qs: HashMap<String, SystemOneQuestionDef> = HashMap::new();
        for (qid, qdef) in &jreq.questions {
            let qt = match qdef.r#type.as_str() {
                "noul" => SystemOneQuestionType::Noul,
                "score" => SystemOneQuestionType::Score,
                _ => SystemOneQuestionType::Choice,
            };
            qs.insert(
                qid.clone(),
                SystemOneQuestionDef {
                    question_type: qt,
                    instructions: Value::String(
                        qdef.instructions
                            .clone()
                            .unwrap_or_else(|| "Select matching category".into()),
                    ),
                    criteria: qdef.criteria.clone(),
                },
            );
        }
        sys_reqs.push(SystemOneRequest {
            state: json!({ "text": jreq.state.as_text(), "seq": i }),
            questions: qs,
            temperature: 1.0,
        });
    }

    // Warmup
    for r in varied_jev_reqs.iter().take(8) {
        let _ = jev.evaluate_headless(r)?;
    }

    let jev_iters = 640usize;
    let mut jev_hl_lats = Vec::with_capacity(jev_iters);
    let t_jhl = Instant::now();
    for i in 0..jev_iters {
        let r = &varied_jev_reqs[i % varied_jev_reqs.len()];
        let t0 = Instant::now();
        let _ = jev.evaluate_headless(r)?;
        jev_hl_lats.push(t0.elapsed().as_nanos());
    }
    let jev_hl_stats = LatencyStats::from_nanos(&mut jev_hl_lats, t_jhl.elapsed().as_secs_f64());

    let mut sys_lats = Vec::with_capacity(jev_iters);
    let t_sys = Instant::now();
    for i in 0..jev_iters {
        let r = &sys_reqs[i % sys_reqs.len()];
        let t0 = Instant::now();
        let _ = sysone.ask_with_service(r, &svc, RiskClass::Informational)?;
        sys_lats.push(t0.elapsed().as_nanos());
    }
    let sys_stats = LatencyStats::from_nanos(&mut sys_lats, t_sys.elapsed().as_secs_f64());

    // Direct VersionedDecisionCache fast envelope cache test (warm repeated vs unique)
    let mut env_hit_lats = Vec::with_capacity(2000);
    let t_eh = Instant::now();
    for _ in 0..2000 {
        let t0 = Instant::now();
        let _ =
            svc.get_or_compute_envelope(RiskClass::Informational, "choice|route|billing", || {
                svc.envelope(
                    "choice",
                    0.95,
                    &BTreeMap::from([("billing".into(), 0.95)]),
                    "billing",
                    "compiled_skill",
                    RiskClass::Informational,
                    json!({}),
                )
            });
        env_hit_lats.push(t0.elapsed().as_nanos());
    }
    let env_hit_stats = LatencyStats::from_nanos(&mut env_hit_lats, t_eh.elapsed().as_secs_f64());

    // --- 4. Optional Live ONNX E5 Single-Query Baseline ---
    let e5_baseline = measure_e5_onnx_baseline(&val_pairs);

    Ok(json!({
        "phase": "P3.1",
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "ab_7_skills": {
            "v6_prototype_linear": b6_proto,
            "v7_prototype_indexed": b7_proto,
            "v6_student_linear": b6_student,
            "v7_student_indexed": b7_student,
            "v6_indexed_shared_skill_bank": b6_shared_idx,
            "speedup_prototype_p50_x": round2(base_proto_p50 / new_proto_p50.max(0.01)),
            "speedup_student_p50_x": round2(base_student_p50 / new_student_p50.max(0.01)),
            "targets": {
                "p50_us_lte": 25.0,
                "p95_us_lte": 80.0,
                "p99_us_lte": 120.0,
                "req_per_sec_gte": 30_000.0,
            }
        },
        "skill_scaling": scaling_rows,
        "jev_and_systemone": {
            "jev_evaluate_headless_unique": jev_hl_stats.to_json(),
            "systemone_ask_with_service_64_variants": sys_stats.to_json(),
            "versioned_decision_cache_warm_hit": env_hit_stats.to_json(),
            "service_cache_stats": svc.cache_stats(),
        },
        "e5_onnx_baseline": e5_baseline,
        "process_peak_rss_bytes": process_peak_rss_bytes(),
    }))
}

#[cfg(feature = "onnx")]
fn measure_e5_onnx_baseline(val_pairs: &[(String, String)]) -> Value {
    use alr_semantic::{E5OnnxEncoder, ModelStore};
    let store = ModelStore::from_env();
    let encoder = match E5OnnxEncoder::load(&store, "e5-small", 4) {
        Ok(e) => e,
        Err(e) => return json!({ "status": "load_error", "error": e.to_string() }),
    };
    let n = 60usize;
    // Warm up 3 calls
    for (q, _) in val_pairs.iter().take(3) {
        let _ = encoder.encode_query(q);
    }
    let mut lats = Vec::with_capacity(n);
    let t_w = Instant::now();
    for i in 0..n {
        let q = &val_pairs[i % val_pairs.len()].0;
        let t0 = Instant::now();
        let _ = encoder.encode_query(q);
        lats.push(t0.elapsed().as_nanos());
    }
    let stats = LatencyStats::from_nanos(&mut lats, t_w.elapsed().as_secs_f64());
    json!({
        "status": "measured_live_onnx",
        "model": "e5-small",
        "stats": stats.to_json(),
        "p50_ms": round2(stats.p50_us / 1000.0),
        "p95_ms": round2(stats.p95_us / 1000.0),
        "process_peak_rss_bytes": process_peak_rss_bytes(),
    })
}

#[cfg(not(feature = "onnx"))]
fn measure_e5_onnx_baseline(_val_pairs: &[(String, String)]) -> Value {
    json!({ "status": "onnx_feature_disabled" })
}

fn benchmark_cache_multithreaded_stress() -> Result<Value, Box<dyn std::error::Error>> {
    let max_entries = 512usize;
    let max_bytes = 256 * 1024usize;
    let cache = Arc::new(VersionedDecisionCache::<String>::new(
        max_entries,
        max_bytes,
    ));
    let n_threads = 16usize;
    let ops_per_thread = 1200usize;
    let stale_leaks = Arc::new(AtomicUsize::new(0));
    let total_ops = Arc::new(AtomicUsize::new(0));

    let t0 = Instant::now();
    let mut handles = Vec::with_capacity(n_threads);
    for tid in 0..n_threads {
        let cache = cache.clone();
        let stale = stale_leaks.clone();
        let ops = total_ops.clone();
        handles.push(std::thread::spawn(move || {
            let mut epoch = DecisionCacheEpoch {
                tenant_id: format!("tenant-{}", tid % 4),
                model_revision: format!("worker-{tid}"),
                ..Default::default()
            };
            for step in 0..ops_per_thread {
                let key = format!("query-{}", step % 40);
                if step > 0 && step % 300 == 0 {
                    // Rotate all critical epoch dimensions dynamically under concurrent load.
                    epoch.skill_bank_revision += 1;
                    epoch.drift_generation += 1;
                    epoch.calibration_version = format!("v7-cal-{}", step / 300);
                    epoch.risk_class = if step % 600 == 0 {
                        "financial".into()
                    } else {
                        "informational".into()
                    };
                    if step == 600 {
                        epoch.revoked_skills.insert("sk-revoked".into());
                    }
                    if step == 900 {
                        epoch.policy_version = "strict-v2".into();
                    }
                    if cache.get(&epoch, &key).is_some() {
                        stale.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let val = format!("rev{}:{}", epoch.skill_bank_revision, key);
                cache.insert(&epoch, &key, val.clone(), 256);
                if let Some(got) = cache.get(&epoch, &key) {
                    if !got.starts_with(&format!("rev{}:", epoch.skill_bank_revision)) {
                        stale.fetch_add(1, Ordering::Relaxed);
                    }
                }
                ops.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    for h in handles {
        h.join().expect("cache worker thread");
    }

    // Explicitly verify tenant wipe leaves other tenants intact
    let e0 = DecisionCacheEpoch {
        tenant_id: "tenant-0".into(),
        ..Default::default()
    };
    let e1 = DecisionCacheEpoch {
        tenant_id: "tenant-1".into(),
        ..Default::default()
    };
    cache.insert(&e0, "sentinel", "t0-ok".into(), 64);
    cache.insert(&e1, "sentinel", "t1-ok".into(), 64);
    cache.invalidate_tenant("tenant-0");
    let tenant_isolation_ok = cache.get(&e0, "sentinel").is_none()
        && cache.get(&e1, "sentinel").as_deref() == Some("t1-ok");

    let stats = cache.stats();
    Ok(json!({
        "threads": n_threads,
        "total_ops": total_ops.load(Ordering::Relaxed),
        "wall_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        "stale_leaks": stale_leaks.load(Ordering::Relaxed),
        "tenant_isolation_after_wipe": tenant_isolation_ok,
        "bounded_entries_ok": stats.entries <= max_entries,
        "bounded_bytes_ok": stats.approx_bytes <= max_bytes,
        "stats": stats,
    }))
}

fn benchmark_concurrent_registry_swaps() -> Result<Value, Box<dyn std::error::Error>> {
    let root = temp_workdir("registry");
    let store = CompiledSkillStore::new(&root);
    let compiler = KnowledgeCompiler::default();
    let seed_examples = vec![
        LabeledExample::new("cancel transfer immediately", "cancel_transfer"),
        LabeledExample::new("cancel wire payment order", "cancel_transfer"),
        LabeledExample::new("refund duplicate billing charge", "refund_charge"),
        LabeledExample::new("refund double transaction today", "refund_charge"),
    ];
    for (sid, intent, pos, neg) in [
        (
            "sk-cancel",
            "cancel_transfer",
            "cancel transfer order",
            "refund double charge",
        ),
        (
            "sk-refund",
            "refund_charge",
            "refund duplicate charge",
            "cancel transfer order",
        ),
    ] {
        let mut p = KnowledgeProposal::from_examples(sid, intent, "banking", seed_examples.clone());
        p.tenant_id = "t-conc".into();
        p.positive_checks = vec![pos.into()];
        p.negative_checks = vec![neg.into()];
        let c = store.compile_and_save(&compiler, &p, DEFAULT_ALLOWLISTED_CAPABILITIES)?;
        store.activate("t-conc", sid, c.version)?;
    }

    let registry = Arc::new(ConcurrentSkillRegistry::open(store, "t-conc", "banking")?);
    let stop = Arc::new(AtomicBool::new(false));
    let n_readers = 16usize;
    let total_reads = Arc::new(AtomicUsize::new(0));
    let mut reader_handles = Vec::with_capacity(n_readers);
    for _ in 0..n_readers {
        let reg = registry.clone();
        let st = stop.clone();
        let reads = total_reads.clone();
        reader_handles.push(std::thread::spawn(move || {
            let mut lats = Vec::with_capacity(8192);
            while !st.load(Ordering::Relaxed) {
                let t0 = Instant::now();
                let _ = reg.evaluate(
                    "please cancel transfer wire immediately",
                    0.05,
                    None,
                    RiskClass::Financial,
                );
                lats.push(t0.elapsed().as_nanos());
                reads.fetch_add(1, Ordering::Relaxed);
            }
            lats
        }));
    }

    // Writer thread performs live shadow compile -> promote -> rollback -> revoke
    let tr_x = [
        "cancel transfer immediately",
        "cancel wire payment order",
        "refund duplicate billing charge",
        "refund double transaction today",
    ];
    let tr_y = [
        "cancel_transfer",
        "cancel_transfer",
        "refund_charge",
        "refund_charge",
    ];
    let student = SparseLinearClassifier::fit(
        &tr_x,
        &tr_y,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let proposer = GovernanceActor {
        id: "teacher-v7".into(),
        role: ApproverRole::TeacherProposer,
    };
    let reviewer = GovernanceActor {
        id: "reviewer-v7".into(),
        role: ApproverRole::HumanReviewer,
    };
    let cand = registry.compile_shadow_student(
        "sk-cancel",
        "cancel_transfer",
        student,
        &["cancel transfer order"],
        &["refund duplicate billing charge"],
        0.50,
        0.15,
        RiskClass::Financial,
        "h1",
        "h2",
    )?;
    let ev = ShadowComparisonEvidence {
        candidate_version: cand.version,
        active_version: Some(1),
        candidate_accuracy: 0.99,
        active_accuracy: 0.90,
        candidate_ood_far: 0.01,
        active_ood_far: 0.02,
        candidate_ece: 0.02,
        prior_domain_retention: 1.0,
        candidate_bytes: 2048,
        active_bytes: 2048,
        candidate_p50_us: 15,
        active_p50_us: 20,
        validation_dataset_hash: "val".into(),
        safety_regression: false,
    };
    let outcome = registry.promote_shadow_checked(
        "sk-cancel",
        &proposer,
        &reviewer,
        &ev,
        &PromotionCriteria::for_risk(RiskClass::Financial),
    )?;
    assert!(outcome.approved);
    std::thread::sleep(Duration::from_millis(25));
    registry.rollback_atomic("sk-cancel", 1)?;
    std::thread::sleep(Duration::from_millis(25));
    registry.revoke_atomic("sk-cancel", "audit drill")?;
    std::thread::sleep(Duration::from_millis(25));

    stop.store(true, Ordering::Relaxed);
    let mut all_lats = Vec::new();
    for h in reader_handles {
        all_lats.extend(h.join().expect("reader thread"));
    }
    let stats = LatencyStats::from_nanos(&mut all_lats, 0.075);
    let post_revoke = registry.evaluate(
        "please cancel transfer order",
        0.05,
        None,
        RiskClass::Financial,
    );
    let cancel_revoked_ok = post_revoke.intent.as_deref() != Some("cancel_transfer");
    let _ = std::fs::remove_dir_all(&root);

    Ok(json!({
        "reader_threads": n_readers,
        "total_reads": total_reads.load(Ordering::Relaxed),
        "promotion_approved": outcome.approved,
        "post_revoke_blocked": cancel_revoked_ok,
        "reader_latency": stats.to_json(),
        "timeline_events": registry.timeline().len(),
    }))
}

async fn run_live_http_stage(
    client: &reqwest::Client,
    url: &str,
    payloads: &[Value],
    concurrency: usize,
    total_requests: usize,
) -> Value {
    let sem = Arc::new(tokio::sync::Semaphore::new(concurrency));
    let ok = Arc::new(AtomicUsize::new(0));
    let errs = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(total_requests);

    let t_wall = Instant::now();
    for i in 0..total_requests {
        let permit = sem.clone().acquire_owned().await.expect("semaphore");
        let client = client.clone();
        let url = url.to_string();
        let body = payloads[i % payloads.len()].clone();
        let ok = ok.clone();
        let errs = errs.clone();
        handles.push(tokio::spawn(async move {
            let _p = permit;
            let t0 = Instant::now();
            match client.post(&url).json(&body).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let _ = resp.bytes().await;
                    ok.fetch_add(1, Ordering::Relaxed);
                    t0.elapsed().as_nanos()
                }
                _ => {
                    errs.fetch_add(1, Ordering::Relaxed);
                    t0.elapsed().as_nanos()
                }
            }
        }));
    }

    let mut lats = Vec::with_capacity(total_requests);
    for h in handles {
        if let Ok(ns) = h.await {
            lats.push(ns);
        }
    }
    let wall_s = t_wall.elapsed().as_secs_f64();
    let stats = LatencyStats::from_nanos(&mut lats, wall_s);
    json!({
        "concurrency": concurrency,
        "requests": total_requests,
        "ok": ok.load(Ordering::Relaxed),
        "errors": errs.load(Ordering::Relaxed),
        "wall_ms": round2(wall_s * 1000.0),
        "latency": stats.to_json(),
    })
}

fn benchmark_live_http_and_mcp(alr_bin: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    let abs_bin = std::fs::canonicalize(alr_bin)?;
    let workdir = temp_workdir("live-servers");
    let pg_dir = workdir.join("pg_work");
    let mcp_dir = workdir.join("mcp_work");
    std::fs::create_dir_all(&pg_dir)?;
    std::fs::create_dir_all(&mcp_dir)?;

    let pg_port = free_loopback_port();
    let mcp_port = free_loopback_port();
    let bench_api_key = "v7-p3-bench-api-key-9012";
    let bench_pg_pw = "v7-p3-bench-pg-pw-9012";

    let pg_log = workdir.join("pg.log");
    let pg_err = workdir.join("pg.err");
    let mcp_log = workdir.join("mcp.log");
    let mcp_err = workdir.join("mcp.err");

    let mut pg_child = ChildGuard(
        Command::new(&abs_bin)
            .args([
                "--database-url",
                "sqlite://pg_state.db",
                "playground",
                "--port",
                &pg_port.to_string(),
            ])
            .current_dir(&pg_dir)
            .env("ALR_BIND_HOST", "127.0.0.1")
            .env("ALR_API_KEY", bench_api_key)
            .env("ALR_PLAYGROUND_PASSWORD", bench_pg_pw)
            .env("ALR_MAX_CONCURRENT_REQUESTS", "1024")
            .env_remove("ALR_TEACHER_URL")
            .env_remove("ALR_RATE_LIMIT_RPS")
            .stdout(Stdio::from(std::fs::File::create(&pg_log)?))
            .stderr(Stdio::from(std::fs::File::create(&pg_err)?))
            .spawn()?,
    );
    let mut mcp_child = ChildGuard(
        Command::new(&abs_bin)
            .args([
                "--database-url",
                "sqlite://mcp_state.db",
                "mcp",
                "--port",
                &mcp_port.to_string(),
            ])
            .current_dir(&mcp_dir)
            .env("ALR_BIND_HOST", "127.0.0.1")
            .env("ALR_API_KEY", bench_api_key)
            .env_remove("ALR_TEACHER_URL")
            .stdout(Stdio::from(std::fs::File::create(&mcp_log)?))
            .stderr(Stdio::from(std::fs::File::create(&mcp_err)?))
            .spawn()?,
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(8)
        .enable_all()
        .build()?;

    let mut def_headers = reqwest::header::HeaderMap::new();
    def_headers.insert(
        reqwest::header::AUTHORIZATION,
        reqwest::header::HeaderValue::from_str(&format!("Bearer {bench_api_key}"))?,
    );
    let client = reqwest::Client::builder()
        .default_headers(def_headers)
        .no_proxy()
        .connect_timeout(Duration::from_millis(500))
        .pool_max_idle_per_host(600)
        .timeout(Duration::from_secs(20))
        .build()?;

    let health_url = format!("http://127.0.0.1:{pg_port}/health");
    let systemone_url = format!("http://127.0.0.1:{pg_port}/v1/systemone");
    let decisions_url = format!("http://127.0.0.1:{pg_port}/api/v1/decisions");
    let mcp_url = format!("http://127.0.0.1:{mcp_port}/mcp");

    let ready = rt.block_on(async {
        let mut pg_ok = false;
        let mut mcp_ok = false;
        for _ in 0..80 {
            if let Ok(Some(st)) = pg_child.0.try_wait() {
                let err_txt = std::fs::read_to_string(&pg_err).unwrap_or_default();
                let out_txt = std::fs::read_to_string(&pg_log).unwrap_or_default();
                return Err(format!(
                    "playground exited early ({st}): out={out_txt} err={err_txt}"
                ));
            }
            if let Ok(Some(st)) = mcp_child.0.try_wait() {
                let err_txt = std::fs::read_to_string(&mcp_err).unwrap_or_default();
                let out_txt = std::fs::read_to_string(&mcp_log).unwrap_or_default();
                return Err(format!(
                    "mcp exited early ({st}): out={out_txt} err={err_txt}"
                ));
            }
            if !pg_ok {
                if let Ok(r) = client.get(&health_url).send().await {
                    if r.status().is_success() {
                        pg_ok = true;
                    }
                }
            }
            if !mcp_ok {
                let probe = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
                if let Ok(r) = client.post(&mcp_url).json(&probe).send().await {
                    if r.status().is_success() {
                        mcp_ok = true;
                    }
                }
            }
            if pg_ok && mcp_ok {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let pg_err_txt = std::fs::read_to_string(&pg_err).unwrap_or_default();
        let mcp_err_txt = std::fs::read_to_string(&mcp_err).unwrap_or_default();
        Err(format!(
            "timed out waiting for live servers (pg_ok={pg_ok}, mcp_ok={mcp_ok}) pg_err={pg_err_txt} mcp_err={mcp_err_txt}"
        ))
    });
    if let Err(msg) = ready {
        return Err(msg.into());
    }

    // Construct diverse payloads
    let sys_payloads: Vec<Value> = (0..16)
        .map(|i| {
            json!({
                "state": format!("Customer ticket #{i}: unauthorized duplicate card charge on checking account, wants refund"),
                "questions": {
                    "route": {
                        "type": "choice",
                        "instructions": "Select destination queue",
                        "criteria": {
                            "billing": "refund, charge, payment, invoice, card billing dispute",
                            "technical": "bug, crash, timeout, server 500 error",
                            "sales": "pricing, enterprise contract, annual renewal"
                        }
                    },
                    "urgent": {
                        "type": "noul",
                        "instructions": "Evaluate urgency and unauthorized billing signal «Customer ticket»"
                    }
                }
            })
        })
        .collect();

    let dec_payloads: Vec<Value> = (0..16)
        .map(|i| {
            json!({
                "model": "alr-systemone-native-v1",
                "state": format!("Order ORD-{i}: invoice duplicate billing dispute requesting immediate refund"),
                "questions": {
                    "queue": {
                        "type": "choice",
                        "instructions": "Route support ticket",
                        "criteria": {
                            "billing": "invoice duplicate billing refund dispute charge",
                            "technical": "api outage crash latency timeout",
                            "legal": "subpoena lawsuit regulatory demand"
                        }
                    }
                }
            })
        })
        .collect();

    let mcp_payloads: Vec<Value> = (0..16)
        .map(|i| {
            json!({
                "jsonrpc": "2.0",
                "id": i + 1,
                "method": "tools/call",
                "params": {
                    "name": "alr.decide",
                    "arguments": {
                        "risk_class": "financial",
                        "request": sys_payloads[i % sys_payloads.len()]
                    }
                }
            })
        })
        .collect();

    // Warm up each live endpoint before measuring
    rt.block_on(async {
        for _ in 0..8 {
            let _ = client
                .post(&systemone_url)
                .json(&sys_payloads[0])
                .send()
                .await;
            let _ = client
                .post(&decisions_url)
                .json(&dec_payloads[0])
                .send()
                .await;
            let _ = client.post(&mcp_url).json(&mcp_payloads[0]).send().await;
        }
    });

    let concurrencies = [1usize, 10, 25, 50, 100, 250, 500];
    let mut sys_stages = Vec::new();
    let mut dec_stages = Vec::new();
    let mut mcp_stages = Vec::new();

    for &c in &concurrencies {
        let n_reqs = match c {
            1 => 250,
            10 => 600,
            25 => 800,
            50 => 1000,
            100 => 1200,
            250 => 1500,
            _ => 2000,
        };
        let s_res = rt.block_on(run_live_http_stage(
            &client,
            &systemone_url,
            &sys_payloads,
            c,
            n_reqs,
        ));
        let d_res = rt.block_on(run_live_http_stage(
            &client,
            &decisions_url,
            &dec_payloads,
            c,
            n_reqs,
        ));
        let m_res = rt.block_on(run_live_http_stage(
            &client,
            &mcp_url,
            &mcp_payloads,
            c,
            n_reqs,
        ));
        let pg_mem = child_memory_bytes(&pg_child.0);
        let mcp_mem = child_memory_bytes(&mcp_child.0);
        sys_stages.push(json!({
            "run": s_res,
            "playground_rss_bytes": pg_mem.map(|m| m.0),
            "playground_peak_rss_bytes": pg_mem.map(|m| m.1),
        }));
        dec_stages.push(json!({
            "run": d_res,
            "playground_rss_bytes": pg_mem.map(|m| m.0),
            "playground_peak_rss_bytes": pg_mem.map(|m| m.1),
        }));
        mcp_stages.push(json!({
            "run": m_res,
            "mcp_rss_bytes": mcp_mem.map(|m| m.0),
            "mcp_peak_rss_bytes": mcp_mem.map(|m| m.1),
        }));
    }

    let pg_final_mem = child_memory_bytes(&pg_child.0);
    let mcp_final_mem = child_memory_bytes(&mcp_child.0);
    drop(pg_child);
    drop(mcp_child);
    let _ = std::fs::remove_dir_all(&workdir);

    Ok(json!({
        "alr_binary": abs_bin.display().to_string(),
        "http_config": {
            "alr_max_concurrent_requests": 1024,
            "rate_limit_rps": 0,
            "bearer_auth_enabled": true
        },
        "concurrencies": concurrencies,
        "rest_systemone": sys_stages,
        "rest_decisions": dec_stages,
        "mcp_decide": mcp_stages,
        "server_final_memory": {
            "playground_rss_bytes": pg_final_mem.map(|m| m.0),
            "playground_peak_rss_bytes": pg_final_mem.map(|m| m.1),
            "mcp_rss_bytes": mcp_final_mem.map(|m| m.0),
            "mcp_peak_rss_bytes": mcp_final_mem.map(|m| m.1),
        }
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut out_perf = PathBuf::from("data/audit/v7/v7-performance.json");
    let mut out_conc = PathBuf::from("data/audit/v7/v7-concurrency.json");
    let mut alr_bin_override: Option<PathBuf> = None;
    let mut only_concurrency = false;
    let mut only_perf = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-perf" if i + 1 < args.len() => {
                out_perf = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--out-concurrency" if i + 1 < args.len() => {
                out_conc = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--alr-bin" if i + 1 < args.len() => {
                alr_bin_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--only-concurrency" => {
                only_concurrency = true;
                i += 1;
            }
            "--only-perf" => {
                only_perf = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if !only_concurrency {
        let perf_json = benchmark_p3_1_performance()?;
        if let Some(p) = out_perf.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&out_perf, serde_json::to_string_pretty(&perf_json)?)?;
        println!("Wrote P3.1 performance report -> {}", out_perf.display());
    }

    if !only_perf {
        let cache_stress = benchmark_cache_multithreaded_stress()?;
        let reg_stress = benchmark_concurrent_registry_swaps()?;
        let alr_bin = alr_bin_override
            .or_else(default_alr_binary)
            .ok_or("compiled alr binary not found; pass --alr-bin or build release alr first")?;
        let live_http = benchmark_live_http_and_mcp(&alr_bin)?;

        let conc_json = json!({
            "phase": "P3.2",
            "generated_at": chrono::Utc::now().to_rfc3339(),
            "versioned_decision_cache_stress": cache_stress,
            "concurrent_skill_registry_swaps": reg_stress,
            "live_server_load": live_http,
        });
        if let Some(p) = out_conc.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&out_conc, serde_json::to_string_pretty(&conc_json)?)?;
        println!("Wrote P3.2 concurrency report -> {}", out_conc.display());
    }

    Ok(())
}
