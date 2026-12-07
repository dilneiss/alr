//! V8.9 Track D: Expanded Deterministic Parser & Protocol Mutation Campaign.
//!
//! Exercises 250,000 deterministic byte/structure/UTF-8 mutations across 10 parser,
//! security-limit, revocation, predicate, and artifact targets under `catch_unwind`.
//! Reports zero panics requirement cleanly (note: coverage-guided libFuzzer/cargo-fuzz
//! requires clang on host and is tracked separately).

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compact_verifier::{CompactVerifier, LabelledPair, VerifierTrainConfig};
use alr_models::compression::{CompressedSparseClassifier, CompressionPrecision, CompressionSpec};
use alr_models::compression_v2::{CompressedSparseV2, CompressionV2Spec};
use alr_models::frozen_candidate::FrozenModelArtifact;
use alr_models::knowledge_artifact::{from_compressed_v2, KnowledgeArtifact};
use alr_models::noul_evidence;
use alr_models::noul_predicates::{evaluate_predicate, PredicateExpr};
use alr_serving::limits::InputLimits;
use alr_serving::revocation::{
    PendingImportIntent, PendingRevocationIntent, RevocationCheckpoint, RevocationEntry,
    RevocationKind, GENESIS_HASH,
};
use serde_json::json;
use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Instant;

fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn mutate_bytes(seed: &[u8], rng: &mut u64) -> Vec<u8> {
    let op = next_u64(rng) % 7;
    match op {
        0 => {
            let mut out = seed.to_vec();
            if !out.is_empty() {
                let flips = (next_u64(rng) % 6 + 1) as usize;
                for _ in 0..flips {
                    let idx = (next_u64(rng) as usize) % out.len();
                    out[idx] ^= ((next_u64(rng) % 255) + 1) as u8;
                }
            }
            out
        }
        1 => {
            if seed.is_empty() {
                Vec::new()
            } else {
                let cut = (next_u64(rng) as usize) % seed.len();
                seed[..cut].to_vec()
            }
        }
        2 => {
            let mut out = seed.to_vec();
            if !out.is_empty() {
                let idx = (next_u64(rng) as usize) % out.len();
                let junk: [u8; 4] = [0xFF, 0xFF, 0xFF, 0x7F];
                let take = ((next_u64(rng) as usize) % 4) + 1;
                let n = take.min(out.len() - idx);
                out[idx..idx + n].copy_from_slice(&junk[..n]);
            }
            out
        }
        3 => {
            let mut out = seed.to_vec();
            let extra = (next_u64(rng) % 64) as usize;
            for _ in 0..extra {
                out.push((next_u64(rng) & 0xFF) as u8);
            }
            out
        }
        4 => {
            let len = (next_u64(rng) % 256) as usize;
            (0..len).map(|_| (next_u64(rng) & 0xFF) as u8).collect()
        }
        5 => {
            // Splice random slices or swap bytes
            let mut out = seed.to_vec();
            if out.len() >= 8 {
                let a = (next_u64(rng) as usize) % out.len();
                let b = (next_u64(rng) as usize) % out.len();
                out.swap(a, b);
            }
            out
        }
        _ => {
            // Inject header length extremes or UTF-8 surrogates
            let mut out = seed.to_vec();
            if out.len() >= 16 {
                let pos = (next_u64(rng) as usize) % (out.len() - 4);
                out[pos..pos + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            }
            out
        }
    }
}

fn run_target<F>(
    name: &str,
    seed: &[u8],
    iterations: usize,
    rng_seed: u64,
    mut f: F,
) -> serde_json::Value
where
    F: FnMut(&[u8]),
{
    let t0 = Instant::now();
    let mut rng = rng_seed;
    let mut panics = 0usize;
    let mut first_panic: Option<String> = None;
    for _ in 0..iterations {
        let mut_buf = mutate_bytes(seed, &mut rng);
        let res = catch_unwind(AssertUnwindSafe(|| {
            f(&mut_buf);
        }));
        if let Err(err) = res {
            panics += 1;
            if first_panic.is_none() {
                first_panic = Some(format!("{err:?}"));
            }
        }
    }
    json!({
        "target": name,
        "iterations": iterations,
        "panics": panics,
        "first_panic": first_panic,
        "duration_ms": t0.elapsed().as_millis(),
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out_path: Option<PathBuf> = None;
    let mut per_target: usize = 25_000;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out_path = args.next().map(PathBuf::from),
            "--iterations-per-target" => {
                if let Some(v) = args.next() {
                    per_target = v.parse().unwrap_or(25_000);
                }
            }
            _ => {}
        }
    }

    // Build clean baseline seeds for all 10 targets
    let clf = SparseLinearClassifier::fit(
        &[
            "reset card pin",
            "forgot my password pin",
            "card delivery delayed",
            "where is my card shipment",
        ],
        &["pin_reset", "pin_reset", "card_arrival", "card_arrival"],
        SparseFeatureConfig::default(),
        &LinearTrainConfig::default(),
    );
    let cs1_seed = CompressedSparseClassifier::from_sparse_linear(
        &clf,
        &CompressionSpec {
            vocab_keep_fraction: 1.0,
            weight_rel_prune: 0.0,
            weight_abs_prune: 0.0,
            precision: CompressionPrecision::SparseInt8,
        },
    )
    .to_binary_bytes()?;
    let cs2 = CompressedSparseV2::from_sparse_linear(&clf, &CompressionV2Spec::default());
    let cs2_seed = cs2.to_binary_bytes()?;
    let ka_seed = from_compressed_v2(&cs2, "banking77", "v8.9", "art-mut")?.to_bytes()?;
    let ver = CompactVerifier::train(
        &[
            LabelledPair {
                query: "reset pin".to_string(),
                candidate: "pin reset help".to_string(),
                positive: true,
            },
            LabelledPair {
                query: "track card".to_string(),
                candidate: "pin reset help".to_string(),
                positive: false,
            },
        ],
        &VerifierTrainConfig::default(),
    )?;
    let kv1_seed = ver.to_bytes()?;
    let kv1_sec_seed = ver.to_section_bytes()?;

    let rev_entry_seed = serde_json::to_vec(&RevocationEntry {
        schema: 1,
        seq: 1,
        tenant: "tenant_a".to_string(),
        kind: RevocationKind::Artifact,
        target_id: "art-1".to_string(),
        artifact_id: Some("art-1".to_string()),
        sha256: Some("a".repeat(64)),
        skill_id: None,
        skill_version: None,
        generation: 2,
        restore_generation: 0,
        revoked_by: "admin".to_string(),
        revoked_at: "2026-11-29T00:00:00Z".to_string(),
        reason: "compromised".to_string(),
        prev_entry_hash: GENESIS_HASH.to_string(),
        entry_hash: "b".repeat(64),
    })?;

    let rev_cp_seed = serde_json::to_vec(&RevocationCheckpoint {
        schema: 1,
        tenant: "tenant_a".to_string(),
        authority_id: "auth-1".to_string(),
        authority_configured: true,
        revocation_seq: 1,
        restore_generation: 0,
        latest_generation: 2,
        ledger_tip_hash: "c".repeat(64),
        active_artifact_id: None,
        active_artifact_sha256: None,
        revoked_digests: BTreeSet::new(),
        revoked_artifact_ids: BTreeSet::new(),
        revoked_skill_ids: BTreeSet::new(),
        revoked_candidate_ids: BTreeSet::new(),
        latest_continual_generation: 0,
        revoked_continual_digests: BTreeSet::new(),
        revoked_continual_ids: BTreeSet::new(),
        dataset_inventory_sha256: None,
        updated_at: "2026-11-29T00:00:00Z".to_string(),
        updated_by: "admin".to_string(),
        checkpoint_sha256: "d".repeat(64),
        hmac_sha256: Some("e".repeat(64)),
    })?;

    let pred_seed = serde_json::to_vec(&PredicateExpr::AllOf {
        clauses: vec![
            PredicateExpr::GreaterThan {
                field: "amount".to_string(),
                value: 100.0,
                unit: Some("USD".to_string()),
            },
            PredicateExpr::Contains {
                field: "note".to_string(),
                needle: "verified".to_string(),
                case_sensitive: false,
            },
        ],
    })?;

    let noul_seed = b"The server is running. The server is not running. Amount is 42.5.";
    let frozen_json_seed = serde_json::to_vec(&FrozenModelArtifact::NoulFourStateEvidence {
        dataset_id: "assin2".to_string(),
    })?;

    let limits = InputLimits::default();
    let t_start = Instant::now();
    let results = vec![
        run_target("alrka1_from_bytes", &ka_seed, per_target, 1001, |b| {
            let _ = KnowledgeArtifact::from_bytes(b);
        }),
        run_target(
            "alrcs1_from_binary_bytes",
            &cs1_seed,
            per_target,
            2002,
            |b| {
                let _ = CompressedSparseClassifier::from_binary_bytes(b);
            },
        ),
        run_target(
            "alrcs2_from_binary_bytes",
            &cs2_seed,
            per_target,
            3003,
            |b| {
                let _ = CompressedSparseV2::from_binary_bytes(b);
            },
        ),
        run_target("alrkv1_from_bytes", &kv1_seed, per_target, 4004, |b| {
            let _ = CompactVerifier::from_bytes(b);
        }),
        run_target(
            "alrkv1_section_bytes",
            &kv1_sec_seed,
            per_target,
            5005,
            |b| {
                let _ = CompactVerifier::from_section_bytes(b);
            },
        ),
        run_target(
            "revocation_entry_json",
            &rev_entry_seed,
            per_target,
            6006,
            |b| {
                let _ = serde_json::from_slice::<RevocationEntry>(b);
            },
        ),
        run_target(
            "revocation_checkpoint_and_intents_json",
            &rev_cp_seed,
            per_target,
            7007,
            |b| {
                let _ = serde_json::from_slice::<RevocationCheckpoint>(b);
                let _ = serde_json::from_slice::<PendingRevocationIntent>(b);
                let _ = serde_json::from_slice::<PendingImportIntent>(b);
            },
        ),
        run_target(
            "predicate_expr_parse_and_eval",
            &pred_seed,
            per_target,
            8008,
            |b| {
                if let Ok(expr) = serde_json::from_slice::<PredicateExpr>(b) {
                    let s = String::from_utf8_lossy(b);
                    let _ = evaluate_predicate(&expr, &s);
                } else {
                    let expr = PredicateExpr::GreaterThan {
                        field: "amount".to_string(),
                        value: 10.0,
                        unit: None,
                    };
                    let s = String::from_utf8_lossy(b);
                    let _ = evaluate_predicate(&expr, &s);
                }
            },
        ),
        run_target(
            "noul_evidence_assess_utf8_lossy",
            noul_seed,
            per_target,
            9009,
            |b| {
                let s = String::from_utf8_lossy(b);
                let _ = noul_evidence::assess(&s, "The server is running.");
            },
        ),
        run_target(
            "frozen_artifact_json_and_serving_limits",
            &frozen_json_seed,
            per_target,
            10010,
            |b| {
                let _ = serde_json::from_slice::<FrozenModelArtifact>(b);
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(b) {
                    let _ = limits.check_choice(&v);
                    let _ = limits.check_rubric(&v);
                }
                let s = String::from_utf8_lossy(b);
                let _ = limits.check_text("input", &s);
                let _ = limits.check_proposition(&s);
            },
        ),
    ];

    let total_mutations: usize = results
        .iter()
        .map(|r| r["iterations"].as_u64().unwrap_or(0) as usize)
        .sum();
    let total_panics: usize = results
        .iter()
        .map(|r| r["panics"].as_u64().unwrap_or(0) as usize)
        .sum();

    let report = json!({
        "schema": 1,
        "method": "deterministic_prng_byte_and_schema_mutation_under_catch_unwind",
        "coverage_guided_libfuzzer": {
            "executed": false,
            "reason": "cargo-fuzz and clang/libFuzzer are not installed on this Windows host"
        },
        "targets_count": results.len(),
        "total_mutations": total_mutations,
        "total_panics": total_panics,
        "duration_ms": t_start.elapsed().as_millis(),
        "targets": results,
    });

    let rendered = serde_json::to_string_pretty(&report)?;
    if let Some(p) = out_path {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, rendered)?;
    } else {
        println!("{rendered}");
    }
    if total_panics > 0 {
        std::process::exit(1);
    }
    Ok(())
}
