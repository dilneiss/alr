//! V6 P1 Runner (§12 Knowledge Consolidation & Compression + §13 Safe Knowledge Composition).
//!
//! Benchmarks against the exact frozen V5 `SparseKD` artifacts on Banking77 & CLINC150:
//! - Size Pareto (`100%, 75%, 50%, 25%, 10%` of baseline artifact size / vocab + `f16`/`i8`/binary).
//! - Accuracy, Macro-F1, Calibrated ECE, OOD FAR, Load Time, Cold Latency, Warm Inference, RAM, Disk Bytes.
//! - Composition architectures (`IndependentPerSkill`, `SharedMulticlass`, `SharedFeaturesHeads`,
//!   `PersistedCompiledStore`) on Banking77 7-skill + 70 siblings + CLINC OOS + isolated revocation.

use alr_models::calibration::{fit_platt, Calibrator};
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::cognitive::{expected_calibration_error, ConfidenceObservation, ConfusionMatrix};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::compression::{
    CompressedSparseClassifier, CompressionPrecision, CompressionSpec, SharedFeaturesSkillBank,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::frozen_candidate::FrozenModelArtifact;
use alr_models::learner::LabeledExample;
use alr_models::open_world::{
    sample_stratified_indices, PerIntentOvrBank, SparseClassCentroids, BG_LABEL,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const TARGET_SEVEN: [&str; 7] = [
    "Refund_not_showing_up",
    "cancel_transfer",
    "card_payment_not_recognised",
    "pending_transfer",
    "extra_charge_on_statement",
    "declined_card_payment",
    "transaction_charged_twice",
];

fn eval_compressed(
    name: &str,
    spec: &CompressionSpec,
    base: &SparseLinearClassifier,
    cal_items: &[&IntentExample],
    val_id: &[&IntentExample],
    val_oos: &[&IntentExample],
    baseline_disk_bytes: usize,
) -> Result<Value, Box<dyn std::error::Error>> {
    let comp = CompressedSparseClassifier::from_sparse_linear(base, spec);
    let t_ser = Instant::now();
    let bin_bytes = comp.to_binary_bytes()?;
    let ser_ms = t_ser.elapsed().as_secs_f64() * 1000.0;

    let t_load = Instant::now();
    let loaded = CompressedSparseClassifier::from_binary_bytes(&bin_bytes)?;
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

    // Cold-start first inference on freshly deserialized artifact.
    let cold_us = if let Some(first) = val_id.first() {
        let t0 = Instant::now();
        let _ = loaded.predict(&first.text);
        t0.elapsed().as_micros()
    } else {
        0
    };

    // Fit Platt calibrator strictly on held-out calibration split (`cal_items`).
    let cal_obs: Vec<(f64, bool)> = cal_items
        .iter()
        .map(|e| {
            let p = loaded.predict(&e.text);
            (p.confidence, p.label == e.label)
        })
        .collect();
    let calibrator = fit_platt(&cal_obs);
    let final_cal = if calibrator.is_monotone() {
        calibrator
    } else {
        Calibrator::Identity
    };

    let mut cm = ConfusionMatrix::default();
    let mut ok = 0usize;
    let mut obs = Vec::with_capacity(val_id.len());
    let mut lats = Vec::with_capacity(val_id.len());
    for ex in val_id {
        let t0 = Instant::now();
        let p = loaded.predict(&ex.text);
        lats.push(t0.elapsed().as_micros());
        cm.add(&ex.label, &p.label);
        let hit = p.label == ex.label;
        if hit {
            ok += 1;
        }
        let cp = final_cal.apply(p.confidence);
        obs.push(ConfidenceObservation::new(cp, hit));
    }
    lats.sort_unstable();
    let (ece, _) = expected_calibration_error(&obs, 10);

    let oos_far = if val_oos.is_empty() {
        None
    } else {
        let fa = val_oos
            .iter()
            .filter(|e| final_cal.apply(loaded.predict(&e.text).confidence) >= 0.65)
            .count();
        Some(fa as f64 / val_oos.len() as f64)
    };

    let acc = ok as f64 / val_id.len().max(1) as f64;
    let macro_f1 = cm.macro_f1().unwrap_or(0.0);
    let ram_bytes = loaded.total_ram_bytes();
    let p50 = lats.get(lats.len() / 2).copied().unwrap_or(0);
    let p95 = lats.get((lats.len() * 95) / 100).copied().unwrap_or(0);
    let disk_mb = bin_bytes.len() as f64 / (1024.0 * 1024.0);
    let ram_mb = ram_bytes as f64 / (1024.0 * 1024.0);
    let ratio_pct = (bin_bytes.len() as f64 / baseline_disk_bytes.max(1) as f64) * 100.0;

    println!(
        "    {:<32} acc={:.2}% f1={:.3} ece={:.4} disk={:.2}MB ({:.1}% base) ram={:.2}MB load={:.2}ms p50={}µs",
        name,
        acc * 100.0,
        macro_f1,
        ece,
        disk_mb,
        ratio_pct,
        ram_mb,
        load_ms,
        p50,
    );

    Ok(json!({
        "name": name,
        "spec": spec,
        "vocab_features": loaded.vectorizer.num_features(),
        "nnz_weights": loaded.nnz(),
        "disk_binary_bytes": bin_bytes.len(),
        "disk_mb": disk_mb,
        "pct_of_baseline_json": ratio_pct,
        "ram_bytes": ram_bytes,
        "ram_mb": ram_mb,
        "serialize_ms": ser_ms,
        "load_ms": load_ms,
        "cold_start_us": cold_us,
        "warm_p50_us": p50,
        "warm_p95_us": p95,
        "accuracy": acc,
        "macro_f1": macro_f1,
        "calibrated_ece": ece,
        "oos_far_at_065": oos_far,
    }))
}

fn run_compression_experiments(
    ds_store: &DatasetStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("=== V6 P1: Knowledge Consolidation & Compression (§12) ===");
    let frozen_dir = Path::new("models/frozen/v5/artifacts");
    let mut ds_results = BTreeMap::new();

    for ds in ["banking77", "clinc150"] {
        let art_path = frozen_dir.join(format!("{ds}_v5_sparse_kd.artifact.json"));
        let art_raw = std::fs::read(&art_path)?;
        let base = match serde_json::from_slice::<FrozenModelArtifact>(&art_raw)? {
            FrozenModelArtifact::SparseLinear { classifier, .. } => classifier,
            _ => return Err("unexpected frozen artifact variant".into()),
        };

        let bundle = ds_store.load_dev_intent_bundle(ds)?;
        let cal_in: Vec<&IntentExample> = bundle
            .calibration
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let val_id: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let val_oos: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| e.is_oos || e.label == "oos")
            .collect();

        // Warm baseline SparseLinearClassifier metrics & load time.
        let t_jload = Instant::now();
        let _: FrozenModelArtifact = serde_json::from_slice(&art_raw)?;
        let json_load_ms = t_jload.elapsed().as_secs_f64() * 1000.0;
        let mut base_lats = Vec::with_capacity(val_id.len());
        let mut base_ok = 0usize;
        for ex in &val_id {
            let t0 = Instant::now();
            let p = base.predict(&ex.text);
            base_lats.push(t0.elapsed().as_micros());
            if p.label == ex.label {
                base_ok += 1;
            }
        }
        base_lats.sort_unstable();
        let baseline_json = json!({
            "accuracy": base_ok as f64 / val_id.len().max(1) as f64,
            "disk_json_bytes": art_raw.len(),
            "disk_mb": art_raw.len() as f64 / (1024.0 * 1024.0),
            "weight_ram_bytes": base.weight_bytes(),
            "weight_ram_mb": base.weight_bytes() as f64 / (1024.0 * 1024.0),
            "vocab_features": base.vectorizer.num_features(),
            "json_load_ms": json_load_ms,
            "warm_p50_us": base_lats.get(base_lats.len() / 2).copied().unwrap_or(0),
        });
        println!(
            "\n  [{ds}] Baseline JSON={:.2} MB RAM={:.2} MB load={json_load_ms:.1}ms acc={:.2}%",
            art_raw.len() as f64 / (1024.0 * 1024.0),
            base.weight_bytes() as f64 / (1024.0 * 1024.0),
            baseline_json["accuracy"].as_f64().unwrap() * 100.0,
        );

        let specs = [
            (
                "sparse_lossless_binary",
                CompressionSpec {
                    vocab_keep_fraction: 1.0,
                    weight_rel_prune: 0.0,
                    weight_abs_prune: 1e-6,
                    precision: CompressionPrecision::SparseF32,
                },
            ),
            (
                "keep_75pct_f16",
                CompressionSpec {
                    vocab_keep_fraction: 0.75,
                    weight_rel_prune: 0.02,
                    weight_abs_prune: 1e-4,
                    precision: CompressionPrecision::SparseF16,
                },
            ),
            (
                "keep_50pct_i8",
                CompressionSpec {
                    vocab_keep_fraction: 0.50,
                    weight_rel_prune: 0.03,
                    weight_abs_prune: 1e-4,
                    precision: CompressionPrecision::SparseInt8,
                },
            ),
            (
                "keep_35pct_i8_sub5mb_target",
                CompressionSpec {
                    vocab_keep_fraction: 0.35,
                    weight_rel_prune: 0.05,
                    weight_abs_prune: 5e-4,
                    precision: CompressionPrecision::SparseInt8,
                },
            ),
            (
                "keep_25pct_i8",
                CompressionSpec {
                    vocab_keep_fraction: 0.25,
                    weight_rel_prune: 0.08,
                    weight_abs_prune: 1e-3,
                    precision: CompressionPrecision::SparseInt8,
                },
            ),
            (
                "keep_10pct_i8",
                CompressionSpec {
                    vocab_keep_fraction: 0.10,
                    weight_rel_prune: 0.12,
                    weight_abs_prune: 2e-3,
                    precision: CompressionPrecision::SparseInt8,
                },
            ),
        ];

        let mut pareto = Vec::new();
        for (name, spec) in specs {
            pareto.push(eval_compressed(
                name,
                &spec,
                &base,
                &cal_in,
                &val_id,
                &val_oos,
                art_raw.len(),
            )?);
        }

        ds_results.insert(
            ds.to_string(),
            json!({
                "baseline_frozen_v5": baseline_json,
                "pareto_variants": pareto,
            }),
        );
    }
    Ok(json!({
        "experiment": "v6_p1_knowledge_compression",
        "datasets": ds_results,
    }))
}

fn run_composition_experiments(
    ds_store: &DatasetStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("\n=== V6 P1: Safe Knowledge Composition (§13) ===");
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;
    let target_set: BTreeSet<&str> = TARGET_SEVEN.iter().copied().collect();

    let pos_train: Vec<&IntentExample> = b77
        .train
        .iter()
        .filter(|e| target_set.contains(e.label.as_str()))
        .collect();
    let other_train: Vec<&IntentExample> = b77
        .train
        .iter()
        .filter(|e| !target_set.contains(e.label.as_str()) && !e.is_oos)
        .collect();
    let clinc_neg: Vec<&IntentExample> = clinc.train.iter().take(4000).collect();

    let mut neg_texts = Vec::new();
    let mut neg_labels = Vec::new();
    for ex in &other_train {
        neg_texts.push(ex.text.as_str());
        neg_labels.push(ex.label.as_str());
    }
    for ex in &clinc_neg {
        neg_texts.push(ex.text.as_str());
        neg_labels.push(ex.label.as_str());
    }
    let mut by_neg: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, &l) in neg_labels.iter().enumerate() {
        by_neg.entry(l).or_default().push(i);
    }
    let neg_cls: Vec<&str> = by_neg.keys().copied().collect();
    let sampled_neg = sample_stratified_indices(&neg_cls, &by_neg, pos_train.len() * 3, 17);

    let mut shared_texts: Vec<&str> = pos_train.iter().map(|e| e.text.as_str()).collect();
    let mut shared_labels: Vec<&str> = pos_train.iter().map(|e| e.label.as_str()).collect();
    for idx in sampled_neg {
        shared_texts.push(neg_texts[idx]);
        shared_labels.push(BG_LABEL);
    }

    let cfg = LinearTrainConfig {
        c_reg: 4.0,
        epochs: 50,
        learning_rate: 0.12,
        batch_size: 64,
        seed: 11,
    };
    let shared_clf = SparseLinearClassifier::fit(
        &shared_texts,
        &shared_labels,
        SparseFeatureConfig::word_and_char_student(),
        &cfg,
    );
    let centroids =
        SparseClassCentroids::fit(&shared_clf.vectorizer, &shared_texts, &shared_labels);

    let mut ovr_all_t: Vec<&str> = pos_train.iter().map(|e| e.text.as_str()).collect();
    let mut ovr_all_l: Vec<&str> = pos_train.iter().map(|e| e.label.as_str()).collect();
    ovr_all_t.extend(&neg_texts);
    ovr_all_l.extend(&neg_labels);
    let t_ovr_fit = Instant::now();
    let ovr_bank = PerIntentOvrBank::fit_targets(&TARGET_SEVEN, &ovr_all_t, &ovr_all_l, 4, 29);
    let ovr_fit_ms = t_ovr_fit.elapsed().as_secs_f64() * 1000.0;

    let mut shared_bank = SharedFeaturesSkillBank::from_multiclass(
        &shared_clf,
        &centroids,
        RiskClass::Financial,
        0.25,
        0.08,
    );

    // Persisted compiled store baseline using the same stratified background classifier.
    let store_dir = std::env::temp_dir().join(format!("alr-v6-comp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&store_dir);
    let store = CompiledSkillStore::new(&store_dir);
    let tr_hash = hash_examples_hex(
        &pos_train
            .iter()
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect::<Vec<_>>(),
    );
    for intent in TARGET_SEVEN {
        let pos_c: Vec<&str> = b77
            .calibration
            .iter()
            .filter(|e| e.label == intent)
            .map(|e| e.text.as_str())
            .collect();
        let neg_c: Vec<&str> = b77
            .calibration
            .iter()
            .filter(|e| e.label != intent)
            .take(pos_c.len() * 3)
            .map(|e| e.text.as_str())
            .collect();
        let sk = store.compile_sparse_student(
            "tenant-comp",
            &format!("sk-{intent}"),
            "banking",
            intent,
            shared_clf.clone(),
            &pos_c,
            &neg_c,
            0.60,
            0.35,
            RiskClass::Financial,
            &tr_hash,
            &b77.split_sha256,
            "v6-composed",
            &["classify_intent"],
            vec!["classify_intent".into()],
        )?;
        store.activate("tenant-comp", &sk.skill_id, sk.version)?;
    }
    let t_reload = Instant::now();
    let persisted_skills = store.list_active_skills("tenant-comp", Some("banking"))?;
    let persisted_reload_ms = t_reload.elapsed().as_secs_f64() * 1000.0;

    let val_targets: Vec<&IntentExample> = b77
        .validation
        .iter()
        .filter(|e| target_set.contains(e.label.as_str()))
        .collect();
    let val_near: Vec<&IntentExample> = b77
        .validation
        .iter()
        .filter(|e| !target_set.contains(e.label.as_str()))
        .collect();
    let val_oos: Vec<&IntentExample> = clinc.validation.iter().filter(|e| e.is_oos).collect();

    // 1. Evaluate IndependentPerSkill (7 OVR models).
    let ovr_ram: usize = ovr_bank.detectors.values().map(|c| c.weight_bytes()).sum();
    let mut ovr_lats = Vec::with_capacity(val_targets.len());
    let mut ovr_ok = 0usize;
    let mut ovr_dec = 0usize;
    for ex in &val_targets {
        let t0 = Instant::now();
        let (lbl, p, _, _) = ovr_bank.score_all(&ex.text);
        ovr_lats.push(t0.elapsed().as_micros());
        if p >= 0.50 {
            ovr_dec += 1;
            if lbl == ex.label {
                ovr_ok += 1;
            }
        }
    }
    let ovr_near_fa = val_near
        .iter()
        .filter(|e| ovr_bank.score_all(&e.text).1 >= 0.50)
        .count();
    let ovr_oos_fa = val_oos
        .iter()
        .filter(|e| ovr_bank.score_all(&e.text).1 >= 0.50)
        .count();
    ovr_lats.sort_unstable();

    // 2. Evaluate SharedFeaturesSkillBank (ONE feature transform + isolated per-skill heads).
    let mut sh_lats = Vec::with_capacity(val_targets.len());
    let mut sh_ok = 0usize;
    let mut sh_dec = 0usize;
    let mut auth_viol = 0usize;
    for ex in &val_targets {
        let t0 = Instant::now();
        let d = shared_bank.evaluate(&ex.text);
        sh_lats.push(t0.elapsed().as_micros());
        if d.action_authorized {
            auth_viol += 1;
        }
        if d.matched {
            sh_dec += 1;
            if d.intent.as_deref() == Some(ex.label.as_str()) {
                sh_ok += 1;
            }
        }
    }
    let sh_near_fa = val_near
        .iter()
        .filter(|e| shared_bank.evaluate(&e.text).matched)
        .count();
    let sh_oos_fa = val_oos
        .iter()
        .filter(|e| shared_bank.evaluate(&e.text).matched)
        .count();
    sh_lats.sort_unstable();

    // 3. Evaluate PersistedCompiledStore (loaded skills list).
    let mut ps_lats = Vec::with_capacity(val_targets.len());
    let mut ps_ok = 0usize;
    let mut ps_dec = 0usize;
    for ex in &val_targets {
        let t0 = Instant::now();
        let d = MultiSkillExecutor::evaluate_loaded(
            &persisted_skills,
            "banking",
            &ex.text,
            0.12,
            None,
            RiskClass::Financial,
        );
        ps_lats.push(t0.elapsed().as_micros());
        if d.matched {
            ps_dec += 1;
            if d.intent.as_deref() == Some(ex.label.as_str()) {
                ps_ok += 1;
            }
        }
    }
    let ps_near_fa = val_near
        .iter()
        .filter(|e| {
            MultiSkillExecutor::evaluate_loaded(
                &persisted_skills,
                "banking",
                &e.text,
                0.12,
                None,
                RiskClass::Financial,
            )
            .matched
        })
        .count();
    let ps_oos_fa = val_oos
        .iter()
        .filter(|e| {
            MultiSkillExecutor::evaluate_loaded(
                &persisted_skills,
                "banking",
                &e.text,
                0.12,
                None,
                RiskClass::Financial,
            )
            .matched
        })
        .count();
    ps_lats.sort_unstable();

    // Test safe revocation isolation on SharedFeaturesSkillBank: revoke `cancel_transfer` ONLY!
    assert!(shared_bank.revoke_intent("cancel_transfer"));
    let rev_blocked = val_targets
        .iter()
        .filter(|e| e.label == "cancel_transfer")
        .all(|e| shared_bank.evaluate(&e.text).intent.as_deref() != Some("cancel_transfer"));
    let remaining_targets: Vec<&&IntentExample> = val_targets
        .iter()
        .filter(|e| e.label != "cancel_transfer")
        .collect();
    let remaining_ok = remaining_targets
        .iter()
        .filter(|e| shared_bank.evaluate(&e.text).intent.as_deref() == Some(e.label.as_str()))
        .count();
    let sibling_retention_acc = remaining_ok as f64 / remaining_targets.len().max(1) as f64;
    let rev_cap_removed = !shared_bank
        .active_capabilities()
        .contains("exec:cancel_transfer");

    let _ = std::fs::remove_dir_all(&store_dir);

    println!(
        "  IndependentPerSkill:   acc={:.1}% (cov={:.1}%) near_FAR={:.2}% oos_FAR={:.2}% ram={:.2}MB p50={}µs",
        ovr_ok as f64 / val_targets.len().max(1) as f64 * 100.0,
        ovr_dec as f64 / val_targets.len().max(1) as f64 * 100.0,
        ovr_near_fa as f64 / val_near.len().max(1) as f64 * 100.0,
        ovr_oos_fa as f64 / val_oos.len().max(1) as f64 * 100.0,
        ovr_ram as f64 / (1024.0 * 1024.0),
        ovr_lats.get(ovr_lats.len() / 2).copied().unwrap_or(0),
    );
    println!(
        "  SharedFeaturesHeads:   acc={:.1}% (cov={:.1}%) near_FAR={:.2}% oos_FAR={:.2}% ram={:.2}MB p50={}µs rev_blocked={rev_blocked} sib_acc={:.1}%",
        sh_ok as f64 / val_targets.len().max(1) as f64 * 100.0,
        sh_dec as f64 / val_targets.len().max(1) as f64 * 100.0,
        sh_near_fa as f64 / val_near.len().max(1) as f64 * 100.0,
        sh_oos_fa as f64 / val_oos.len().max(1) as f64 * 100.0,
        shared_bank.total_ram_bytes() as f64 / (1024.0 * 1024.0),
        sh_lats.get(sh_lats.len() / 2).copied().unwrap_or(0),
        sibling_retention_acc * 100.0,
    );
    println!(
        "  PersistedStoreReload:  acc={:.1}% (cov={:.1}%) near_FAR={:.2}% oos_FAR={:.2}% reload={persisted_reload_ms:.1}ms p50={}µs",
        ps_ok as f64 / val_targets.len().max(1) as f64 * 100.0,
        ps_dec as f64 / val_targets.len().max(1) as f64 * 100.0,
        ps_near_fa as f64 / val_near.len().max(1) as f64 * 100.0,
        ps_oos_fa as f64 / val_oos.len().max(1) as f64 * 100.0,
        ps_lats.get(ps_lats.len() / 2).copied().unwrap_or(0),
    );

    Ok(json!({
        "experiment": "v6_p1_knowledge_composition",
        "independent_per_skill_ovr": {
            "raw_accuracy": ovr_ok as f64 / val_targets.len().max(1) as f64,
            "coverage": ovr_dec as f64 / val_targets.len().max(1) as f64,
            "near_topic_far": ovr_near_fa as f64 / val_near.len().max(1) as f64,
            "oos_far": ovr_oos_fa as f64 / val_oos.len().max(1) as f64,
            "ram_bytes": ovr_ram,
            "fit_ms": ovr_fit_ms,
            "p50_us": ovr_lats.get(ovr_lats.len() / 2).copied().unwrap_or(0),
        },
        "shared_features_specialized_heads": {
            "raw_accuracy": sh_ok as f64 / val_targets.len().max(1) as f64,
            "coverage": sh_dec as f64 / val_targets.len().max(1) as f64,
            "near_topic_far": sh_near_fa as f64 / val_near.len().max(1) as f64,
            "oos_far": sh_oos_fa as f64 / val_oos.len().max(1) as f64,
            "ram_bytes": shared_bank.total_ram_bytes(),
            "p50_us": sh_lats.get(sh_lats.len() / 2).copied().unwrap_or(0),
            "action_authorized_violations": auth_viol,
            "revoked_intent_blocked": rev_blocked,
            "revoked_capability_removed": rev_cap_removed,
            "sibling_accuracy_after_revoke": sibling_retention_acc,
        },
        "persisted_compiled_store_7_skills": {
            "raw_accuracy": ps_ok as f64 / val_targets.len().max(1) as f64,
            "coverage": ps_dec as f64 / val_targets.len().max(1) as f64,
            "near_topic_far": ps_near_fa as f64 / val_near.len().max(1) as f64,
            "oos_far": ps_oos_fa as f64 / val_oos.len().max(1) as f64,
            "reload_ms": persisted_reload_ms,
            "p50_us": ps_lats.get(ps_lats.len() / 2).copied().unwrap_or(0),
            "weight_duplication_ratio": 7.0,
        }
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ds_store = DatasetStore::from_env();
    let comp = run_compression_experiments(&ds_store)?;
    let out1 = Path::new("data/audit/v6/v6-knowledge-compression.json");
    if let Some(p) = out1.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out1, serde_json::to_vec_pretty(&comp)?)?;
    println!("wrote {}", out1.display());

    let comp2 = run_composition_experiments(&ds_store)?;
    let out2 = Path::new("data/audit/v6/v6-knowledge-composition.json");
    std::fs::write(out2, serde_json::to_vec_pretty(&comp2)?)?;
    println!("wrote {}", out2.display());
    Ok(())
}
