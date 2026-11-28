//! V7 P0.2: Freeze All V6 Baseline Models Cleanly under `models/frozen/v6/`.
//!
//! Produces a self-contained, SHA-256 verified directory structure:
//! * `models/frozen/v6/candidates/`  - serialized model artifacts (not committed if >size threshold)
//! * `models/frozen/v6/compression/` - ALRCS1 compressed binary classifiers
//! * `models/frozen/v6/calibration/` - frozen split-fitted Calibrator JSONs (manifest-verified)
//! * `models/frozen/v6/routing/`     - frozen LayeredGateConfig & composition routing policies
//! * `models/frozen/v6/evidence/`    - validation predictions (.jsonl, gitignored) & summary JSON
//! * `models/frozen/v6/submission-manifest.json` & `v6-baseline-manifest.json`
//!
//! Strictly uses ONLY `dev_export/{train,calibration,validation}` — NEVER opens `final_test`.

use alr_models::calibration::{fit_isotonic, fit_platt, fit_temperature, Calibrator};
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::cognitive::{expected_calibration_error, ConfidenceObservation, ConfusionMatrix};
use alr_models::compression::{
    CompressedSparseClassifier, CompressionPrecision, CompressionSpec, SharedFeaturesSkillBank,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::sealed_final_eval::FinalEvalHandle;
use alr_models::external_datasets::{
    sha256_file, Assin2Entailment, Assin2Pair, DatasetFileSpec, DatasetManifest, DatasetStore,
    IntentExample,
};
use alr_models::frozen_candidate::{
    compute_worktree_snapshot_id, evaluate_submission_manifest, FrozenCalibratorArtifact,
    FrozenCandidateSpec, FrozenModelArtifact, FrozenSubmissionManifest, ValidationPredictionRecord,
    SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::noul_predicates::{
    format_assin2_ordinal_pair, kendall_tau_b, score_ordinal_predictions, OrdinalScorePredictor,
};
use alr_models::noul_router::NoulBinaryDomainClassifier;
use alr_models::open_world::{
    accept_layered, extract_open_world_signals, sample_stratified_indices, LayeredGateConfig,
    OpenWorldSignals, PerIntentOvrBank, SparseClassCentroids, BG_LABEL,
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

fn pct_u128(sorted: &[u128], pct: usize) -> u128 {
    if sorted.is_empty() {
        0
    } else {
        sorted[((sorted.len() - 1) * pct) / 100]
    }
}

fn fit_cal_strict(pairs: &[(f64, bool)]) -> (Calibrator, f64, f64) {
    let split = ((pairs.len() * 70) / 100).clamp(1, pairs.len().saturating_sub(1).max(1));
    let (fit_p, sel_p) = pairs.split_at(split);
    let sel = if sel_p.is_empty() { fit_p } else { sel_p };
    let cands = [
        Calibrator::Identity,
        fit_temperature(fit_p),
        fit_platt(fit_p),
        fit_isotonic(fit_p),
    ];
    let mut best = Calibrator::Identity;
    let mut best_nll = f64::INFINITY;
    let mut best_ece = 0.0;
    for c in cands {
        if !c.is_monotone() {
            continue;
        }
        let mut nll = 0.0;
        let mut obs = Vec::with_capacity(sel.len());
        for &(raw, ok) in sel {
            let q = c.apply(raw).clamp(1e-6, 1.0 - 1e-6);
            nll += if ok { -q.ln() } else { -(1.0 - q).ln() };
            obs.push(ConfidenceObservation::new(q, ok));
        }
        let mean_nll = nll / sel.len().max(1) as f64;
        let (ece, _) = expected_calibration_error(&obs, 10);
        if mean_nll.is_finite() && mean_nll < best_nll {
            best_nll = mean_nll;
            best_ece = ece;
            best = c;
        }
    }
    (best, best_nll, best_ece)
}

fn tune_cal_gate(
    cal_rows: &[(bool, OpenWorldSignals)],
    min_id_tpr: f64,
    use_ovr: bool,
) -> LayeredGateConfig {
    let id_sigs: Vec<&OpenWorldSignals> = cal_rows.iter().filter(|x| !x.0).map(|x| &x.1).collect();
    let qgrid = |vals: Vec<f64>| -> Vec<f64> {
        if vals.is_empty() {
            return vec![0.0];
        }
        let mut s = vals;
        s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut out = Vec::new();
        for p in [0usize, 3, 6, 9, 12, 16] {
            out.push(s[((s.len() - 1) * p) / 100]);
        }
        out.push(0.0);
        out
    };
    let pg = qgrid(id_sigs.iter().map(|s| s.p_top_with_bg).collect());
    let bg = qgrid(id_sigs.iter().map(|s| s.bg_logit_margin).collect());
    let pr = qgrid(id_sigs.iter().map(|s| s.pos_proto_sim).collect());
    let sd = qgrid(id_sigs.iter().map(|s| s.support_density).collect());
    let ov = if use_ovr {
        qgrid(id_sigs.iter().map(|s| s.ovr_max_prob).collect())
    } else {
        vec![0.0]
    };

    let id_tot = cal_rows.iter().filter(|x| !x.0).count().max(1);
    let ood_tot = cal_rows.iter().filter(|x| x.0).count().max(1);
    let mut best = LayeredGateConfig::disabled();
    best.use_structural_guard = true;
    let mut best_far = f64::INFINITY;
    let mut best_cov = 0.0;

    for &mp in &pg {
        for &bm in &bg {
            for &ps in &pr {
                for &s in &[sd[0], sd[1]] {
                    for &o in &ov {
                        let gate = LayeredGateConfig {
                            min_top_prob_with_bg: mp,
                            min_bg_logit_margin: bm,
                            min_pos_proto_sim: ps,
                            min_support_density: s,
                            min_ovr_prob: o,
                            use_structural_guard: true,
                        };
                        let mut id_acc = 0usize;
                        let mut ood_fa = 0usize;
                        for &(is_ood, ref sig) in cal_rows {
                            let (ok, _) = accept_layered(sig, &gate);
                            if is_ood && ok {
                                ood_fa += 1;
                            } else if !is_ood && ok {
                                id_acc += 1;
                            }
                        }
                        let cov = id_acc as f64 / id_tot as f64;
                        let far = ood_fa as f64 / ood_tot as f64;
                        if cov >= min_id_tpr
                            && (far < best_far - 1e-9
                                || ((far - best_far).abs() < 1e-9 && cov > best_cov))
                        {
                            best_far = far;
                            best_cov = cov;
                            best = gate;
                        }
                    }
                }
            }
        }
    }
    best
}

fn write_val_jsonl(path: &Path, rows: &[ValidationPredictionRecord]) -> std::io::Result<String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut buf = String::new();
    for r in rows {
        buf.push_str(&serde_json::to_string(r).unwrap_or_default());
        buf.push('\n');
    }
    std::fs::write(path, buf)?;
    Ok(sha256_file(path).map(|x| x.0).unwrap_or_default())
}

fn load_or_train_v6_sparse(
    v5_path: &Path,
    train_id: &[&IntentExample],
    dataset_id: &str,
) -> Result<SparseLinearClassifier, Box<dyn std::error::Error>> {
    if v5_path.is_file() {
        let bytes = std::fs::read(v5_path)?;
        if let Ok(FrozenModelArtifact::SparseLinear { classifier, .. }) =
            serde_json::from_slice(&bytes)
        {
            return Ok(classifier);
        }
    }
    let texts: Vec<&str> = train_id.iter().map(|e| e.text.as_str()).collect();
    let labels: Vec<&str> = train_id.iter().map(|e| e.label.as_str()).collect();
    Ok(SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.12,
            batch_size: if dataset_id == "banking77" { 64 } else { 128 },
            seed: 11,
        },
    ))
}

fn write_cal_artifact(
    root: &Path,
    cid: &str,
    dataset_id: &str,
    cal: &Calibrator,
    samples: usize,
    nll: f64,
    ece: f64,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    let rel = format!("calibration/{cid}.cal.json");
    let art = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: cid.into(),
        dataset_id: dataset_id.into(),
        fitted_on_split: "calibration_70_30_split".into(),
        selection_basis: "lowest_held_out_cal_select_nll_with_monotonicity_guard".into(),
        calibrator: cal.clone(),
        cal_samples: samples,
        cal_nll: nll,
        cal_ece: ece,
    };
    let abs = root.join(&rel);
    std::fs::write(&abs, serde_json::to_vec_pretty(&art)?)?;
    Ok((rel, sha256_file(&abs)?.0))
}

struct SparseEvalRequest<'a> {
    root: &'a Path,
    cid: &'a str,
    ds: &'a str,
    art: FrozenModelArtifact,
    oos_threshold: Option<f64>,
    cal_items: &'a [&'a IntentExample],
    val_id: &'a [&'a IntentExample],
    val_oos: &'a [&'a IntentExample],
    ds_manifest_sha: &'a str,
    dev_split_sha: &'a str,
    artifact_kind: &'a str,
    extra_meta: Value,
}

fn eval_sparse_and_record(
    req: SparseEvalRequest<'_>,
) -> Result<(FrozenCandidateSpec, Value), Box<dyn std::error::Error>> {
    let SparseEvalRequest {
        root,
        cid,
        ds,
        art,
        oos_threshold,
        cal_items,
        val_id,
        val_oos,
        ds_manifest_sha,
        dev_split_sha,
        artifact_kind,
        extra_meta,
    } = req;
    let preloaded_raw = match &art {
        FrozenModelArtifact::CompressedBinaryRef { binary_path, .. } => Some(
            CompressedSparseClassifier::from_binary_bytes(&std::fs::read(root.join(binary_path))?)?,
        ),
        _ => None,
    };
    let predict_raw = |text: &str| match (&art, preloaded_raw.as_ref()) {
        (_, Some(c)) => c.predict(text),
        (FrozenModelArtifact::SparseLinear { classifier, .. }, _) => classifier.predict(text),
        (FrozenModelArtifact::CompressedSparse { classifier, .. }, _) => classifier.predict(text),
        _ => unreachable!(),
    };

    let cal_pairs: Vec<(f64, bool)> = cal_items
        .iter()
        .map(|e| {
            let p = predict_raw(&e.text);
            (p.confidence, p.label == e.label)
        })
        .collect();
    let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
    let (cal_rel, cal_sha) = write_cal_artifact(root, cid, ds, &cal, cal_pairs.len(), cnll, cece)?;

    let art_rel = format!("candidates/{cid}.artifact.json");
    let art_abs = root.join(&art_rel);
    std::fs::write(&art_abs, serde_json::to_vec(&art)?)?;
    let (art_sha, art_bytes) = sha256_file(&art_abs)?;

    // Re-load from disk cleanly to verify zero-retraining inference works end-to-end.
    let reloaded: FrozenModelArtifact = serde_json::from_slice(&std::fs::read(&art_abs)?)?;
    let mut lats = Vec::with_capacity(val_id.len());
    let mut ok_cnt = 0usize;
    let mut dec_cnt = 0usize;
    let mut obs = Vec::new();
    let mut cm = ConfusionMatrix::default();
    let mut rows = Vec::with_capacity(val_id.len() + val_oos.len());

    // Preload CompressedBinaryRef once outside latency measurement!
    let preloaded_bin = match &reloaded {
        FrozenModelArtifact::CompressedBinaryRef { binary_path, .. } => Some(
            CompressedSparseClassifier::from_binary_bytes(&std::fs::read(root.join(binary_path))?)?,
        ),
        _ => None,
    };
    let predict_reloaded = |text: &str| -> (String, f64) {
        match (&reloaded, preloaded_bin.as_ref()) {
            (_, Some(c)) => {
                let p = c.predict(text);
                (p.label, p.confidence)
            }
            (FrozenModelArtifact::SparseLinear { classifier, .. }, _) => {
                let p = classifier.predict(text);
                (p.label, p.confidence)
            }
            (FrozenModelArtifact::CompressedSparse { classifier, .. }, _) => {
                let p = classifier.predict(text);
                (p.label, p.confidence)
            }
            _ => unreachable!(),
        }
    };

    for ex in val_id {
        let t0 = Instant::now();
        let (lbl, raw_p) = match (&reloaded, preloaded_bin.as_ref()) {
            (_, Some(c)) => {
                let p = c.predict(&ex.text);
                (p.label, p.confidence)
            }
            (FrozenModelArtifact::SparseLinear { classifier, .. }, _) => {
                let p = classifier.predict(&ex.text);
                (p.label, p.confidence)
            }
            (FrozenModelArtifact::CompressedSparse { classifier, .. }, _) => {
                let p = classifier.predict(&ex.text);
                (p.label, p.confidence)
            }
            _ => predict_reloaded(&ex.text),
        };
        lats.push(t0.elapsed().as_micros());
        let cal_p = cal.apply(raw_p);
        let abs = oos_threshold.is_some_and(|thr| cal_p < thr);
        if !abs {
            dec_cnt += 1;
            cm.add(&ex.label, &lbl);
            let ok = lbl == ex.label;
            if ok {
                ok_cnt += 1;
            }
            obs.push(ConfidenceObservation::new(cal_p, ok));
        }
        rows.push(ValidationPredictionRecord {
            id: ex.id.clone(),
            truth: ex.label.clone(),
            predicted: if abs { "__abstain__".into() } else { lbl },
            raw_prob: raw_p,
            calibrated_prob: cal_p,
            abstained: abs,
        });
    }
    let mut oos_fa = 0usize;
    for ex in val_oos {
        let (lbl, raw_p) = if let Some(c) = preloaded_bin.as_ref() {
            let p = c.predict(&ex.text);
            (p.label, p.confidence)
        } else {
            predict_reloaded(&ex.text)
        };
        let cal_p = cal.apply(raw_p);
        let abs = oos_threshold.is_some_and(|thr| cal_p < thr);
        if !abs {
            oos_fa += 1;
        }
        rows.push(ValidationPredictionRecord {
            id: ex.id.clone(),
            truth: "__oos_redacted__".into(),
            predicted: if abs { "__abstain__".into() } else { lbl },
            raw_prob: raw_p,
            calibrated_prob: cal_p,
            abstained: abs,
        });
    }
    lats.sort_unstable();
    let (ece, _) = expected_calibration_error(&obs, 10);
    let pred_rel = format!("evidence/{cid}.val.jsonl");
    let pred_sha = write_val_jsonl(&root.join(&pred_rel), &rows)?;

    let raw_acc = ok_cnt as f64 / val_id.len().max(1) as f64;
    let sel_acc = ok_cnt as f64 / dec_cnt.max(1) as f64;
    let cov = dec_cnt as f64 / val_id.len().max(1) as f64;
    let macro_f1 = cm.macro_f1().unwrap_or(0.0);
    let oos_far = if val_oos.is_empty() {
        None
    } else {
        Some(oos_fa as f64 / val_oos.len() as f64)
    };
    let val_m = json!({
        "raw_accuracy": raw_acc,
        "selective_accuracy": sel_acc,
        "coverage": cov,
        "macro_f1": macro_f1,
        "calibrated_ece": ece,
        "oos_far": oos_far,
        "p50_us": pct_u128(&lats, 50),
        "p95_us": pct_u128(&lats, 95),
        "p99_us": pct_u128(&lats, 99),
        "weight_ram_bytes": reloaded.weight_ram_bytes(),
        "extra": extra_meta,
    });
    let spec = FrozenCandidateSpec {
        candidate_id: cid.into(),
        dataset_id: ds.into(),
        status: "frozen_v6_baseline".into(),
        artifact_kind: artifact_kind.into(),
        artifact_path: art_rel,
        artifact_sha256: art_sha,
        artifact_bytes: art_bytes,
        weight_ram_bytes: reloaded.weight_ram_bytes(),
        teacher_artifact_path: None,
        teacher_artifact_sha256: None,
        calibrator_path: cal_rel,
        calibrator_sha256: cal_sha,
        calibrator_method: cal.method_name().into(),
        thresholds: json!({"oos_threshold": oos_threshold}),
        training_config: extra_meta,
        feature_config: json!({"config": "word_and_char_student"}),
        model_revision: format!("alr-v6-{cid}"),
        dataset_manifest_sha256: ds_manifest_sha.into(),
        dev_split_sha256: dev_split_sha.into(),
        val_predictions_path: Some(pred_rel),
        val_predictions_sha256: Some(pred_sha),
        validation_metrics: val_m.clone(),
    };
    Ok((spec, val_m))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V7 P0.2: Freezing All 10 V6 Baseline Candidates under models/frozen/v6/ ===");
    let root = Path::new("models/frozen/v6");
    for sub in [
        "candidates",
        "compression",
        "calibration",
        "routing",
        "evidence",
    ] {
        std::fs::create_dir_all(root.join(sub))?;
    }

    let ds_store = DatasetStore::from_env();
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;
    let assin2 = ds_store.load_dev_assin2_bundle()?;

    let (git_rev, snapshot_id) = compute_worktree_snapshot_id(Path::new("."))?;
    let rustc_out = std::process::Command::new("rustc")
        .arg("--version")
        .output()?;
    let toolchain = String::from_utf8_lossy(&rustc_out.stdout)
        .trim()
        .to_string();
    let hardware = json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
    });

    let mut candidates: Vec<FrozenCandidateSpec> = Vec::new();
    let mut summaries = BTreeMap::new();

    // -------------------------------------------------------------------------
    // 1-3: Banking77 Full Sparse + Compressed F16 + Compressed Int8
    // -------------------------------------------------------------------------
    let b77_tr: Vec<&IntentExample> = b77.train.iter().filter(|e| !e.is_oos).collect();
    let b77_cal: Vec<&IntentExample> = b77.calibration.iter().filter(|e| !e.is_oos).collect();
    let b77_val: Vec<&IntentExample> = b77.validation.iter().filter(|e| !e.is_oos).collect();
    let b77_sparse = load_or_train_v6_sparse(
        Path::new("models/frozen/v5/artifacts/banking77_v5_sparse_kd.artifact.json"),
        &b77_tr,
        "banking77",
    )?;

    let (spec1, sum1) = eval_sparse_and_record(SparseEvalRequest {
        root,
        cid: "banking77_v6_sparse_kd",
        ds: "banking77",
        art: FrozenModelArtifact::SparseLinear {
            dataset_id: "banking77".into(),
            feature_label: "word_and_char_student".into(),
            oos_threshold: None,
            classifier: b77_sparse.clone(),
        },
        oos_threshold: None,
        cal_items: &b77_cal,
        val_id: &b77_val,
        val_oos: &[],
        ds_manifest_sha: &b77.manifest.canonical_sha256(),
        dev_split_sha: &b77.split_sha256,
        artifact_kind: "sparse_linear",
        extra_meta: json!({"source": "v6_sparse_kd"}),
    })?;
    println!(
        "  [1/10] banking77_v6_sparse_kd: acc={:.2}% ram={}B",
        sum1["raw_accuracy"].as_f64().unwrap() * 100.0,
        spec1.weight_ram_bytes
    );
    candidates.push(spec1);
    summaries.insert("banking77_v6_sparse_kd", sum1);

    for (idx, cid, spec_c, prec_str) in [
        (
            2,
            "banking77_v6_compressed_f16",
            CompressionSpec {
                vocab_keep_fraction: 0.75,
                weight_rel_prune: 0.02,
                weight_abs_prune: 1e-4,
                precision: CompressionPrecision::SparseF16,
            },
            "sparse_f16",
        ),
        (
            3,
            "banking77_v6_compressed_i8",
            CompressionSpec {
                vocab_keep_fraction: 0.50,
                weight_rel_prune: 0.03,
                weight_abs_prune: 1e-4,
                precision: CompressionPrecision::SparseInt8,
            },
            "sparse_i8",
        ),
    ] {
        let comp = CompressedSparseClassifier::from_sparse_linear(&b77_sparse, &spec_c);
        let bin_rel = format!("compression/{cid}.alrcs1");
        let bin_bytes = comp.to_binary_bytes()?;
        std::fs::write(root.join(&bin_rel), &bin_bytes)?;
        let (bin_sha, bin_len) = sha256_file(&root.join(&bin_rel))?;
        let (spec, sum) = eval_sparse_and_record(SparseEvalRequest {
            root,
            cid,
            ds: "banking77",
            art: FrozenModelArtifact::CompressedBinaryRef {
                dataset_id: "banking77".into(),
                precision: prec_str.into(),
                binary_path: bin_rel,
                binary_sha256: bin_sha,
                oos_threshold: None,
                ram_bytes: comp.total_ram_bytes(),
            },
            oos_threshold: None,
            cal_items: &b77_cal,
            val_id: &b77_val,
            val_oos: &[],
            ds_manifest_sha: &b77.manifest.canonical_sha256(),
            dev_split_sha: &b77.split_sha256,
            artifact_kind: "compressed_binary_ref",
            extra_meta: json!({"binary_bytes": bin_len, "nnz": comp.nnz()}),
        })?;
        println!(
            "  [{idx}/10] {cid}: acc={:.2}% bin={}B ram={}B p50={}us",
            sum["raw_accuracy"].as_f64().unwrap() * 100.0,
            bin_len,
            spec.weight_ram_bytes,
            sum["p50_us"]
        );
        candidates.push(spec);
        summaries.insert(cid, sum);
    }

    // -------------------------------------------------------------------------
    // 4-5: Banking77 7-Skill Open-World & Indexed Shared Bank
    // -------------------------------------------------------------------------
    let target_set: BTreeSet<&str> = TARGET_SEVEN.iter().copied().collect();
    let known_seven: BTreeSet<String> = TARGET_SEVEN.iter().map(|s| s.to_string()).collect();
    let pos_tr: Vec<&IntentExample> = b77
        .train
        .iter()
        .filter(|e| target_set.contains(e.label.as_str()))
        .collect();
    let other_b77: Vec<&IntentExample> = b77
        .train
        .iter()
        .filter(|e| !target_set.contains(e.label.as_str()) && !e.is_oos)
        .collect();
    let clinc_neg: Vec<&IntentExample> = clinc.train.iter().take(4000).collect();

    let mut neg_texts = Vec::new();
    let mut neg_labels = Vec::new();
    for ex in &other_b77 {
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
    let sampled_neg = sample_stratified_indices(&neg_cls, &by_neg, pos_tr.len() * 3, 17);
    let mut ow7_tr_t: Vec<&str> = pos_tr.iter().map(|e| e.text.as_str()).collect();
    let mut ow7_tr_l: Vec<&str> = pos_tr.iter().map(|e| e.label.as_str()).collect();
    for idx in sampled_neg {
        ow7_tr_t.push(neg_texts[idx]);
        ow7_tr_l.push(BG_LABEL);
    }
    let ow7_clf = SparseLinearClassifier::fit(
        &ow7_tr_t,
        &ow7_tr_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 50,
            learning_rate: 0.12,
            batch_size: 64,
            seed: 11,
        },
    );
    let ow7_cent = SparseClassCentroids::fit(&ow7_clf.vectorizer, &ow7_tr_t, &ow7_tr_l);
    let mut ovr_t: Vec<&str> = pos_tr.iter().map(|e| e.text.as_str()).collect();
    let mut ovr_l: Vec<&str> = pos_tr.iter().map(|e| e.label.as_str()).collect();
    ovr_t.extend(&neg_texts);
    ovr_l.extend(&neg_labels);
    let ovr_bank = PerIntentOvrBank::fit_targets(&TARGET_SEVEN, &ovr_t, &ovr_l, 4, 29);

    let empty_revoked = BTreeSet::new();
    let mut cal_ow7 = Vec::new();
    for ex in &b77.calibration {
        let is_ood = !target_set.contains(ex.label.as_str());
        let sig = extract_open_world_signals(
            &ow7_clf,
            &ow7_cent,
            Some(&ovr_bank),
            &empty_revoked,
            &ex.text,
        );
        cal_ow7.push((is_ood, sig));
    }
    for ex in clinc.calibration.iter().filter(|e| e.is_oos) {
        let sig = extract_open_world_signals(
            &ow7_clf,
            &ow7_cent,
            Some(&ovr_bank),
            &empty_revoked,
            &ex.text,
        );
        cal_ow7.push((true, sig));
    }
    let b77_gate = tune_cal_gate(&cal_ow7, 0.85, true);
    std::fs::write(
        root.join("routing/banking77_v6_open_world_gate.json"),
        serde_json::to_vec_pretty(&b77_gate)?,
    )?;

    // Candidate 4: banking77_v6_open_world_7skill
    {
        let cid = "banking77_v6_open_world_7skill";
        let cal_pairs: Vec<(f64, bool)> = b77
            .calibration
            .iter()
            .filter(|e| target_set.contains(e.label.as_str()))
            .map(|e| {
                let sig = extract_open_world_signals(
                    &ow7_clf,
                    &ow7_cent,
                    Some(&ovr_bank),
                    &empty_revoked,
                    &e.text,
                );
                (sig.p_top_with_bg, sig.predicted_intent == e.label)
            })
            .collect();
        let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
        let (cal_rel, cal_sha) =
            write_cal_artifact(root, cid, "banking77", &cal, cal_pairs.len(), cnll, cece)?;

        let mut id_tot = 0usize;
        let mut id_dec = 0usize;
        let mut id_ok = 0usize;
        let mut sib_fa = 0usize;
        let mut sib_tot = 0usize;
        let mut lats = Vec::new();
        for ex in &b77.validation {
            let is_target = target_set.contains(ex.label.as_str());
            let t0 = Instant::now();
            let sig = extract_open_world_signals(
                &ow7_clf,
                &ow7_cent,
                Some(&ovr_bank),
                &empty_revoked,
                &ex.text,
            );
            let (acc, _) = accept_layered(&sig, &b77_gate);
            if is_target {
                lats.push(t0.elapsed().as_micros());
                id_tot += 1;
                if acc {
                    id_dec += 1;
                    if sig.predicted_intent == ex.label {
                        id_ok += 1;
                    }
                }
            } else {
                sib_tot += 1;
                if acc {
                    sib_fa += 1;
                }
            }
        }
        let art = FrozenModelArtifact::OpenWorldLayeredSparse {
            dataset_id: "banking77".into(),
            classifier: ow7_clf.clone(),
            centroids: ow7_cent.clone(),
            ovr_bank: Some(ovr_bank),
            gate: b77_gate.clone(),
            revoked_intents: BTreeSet::new(),
            known_intents: Some(known_seven.clone()),
        };
        let art_rel = format!("candidates/{cid}.artifact.json");
        std::fs::write(root.join(&art_rel), serde_json::to_vec(&art)?)?;
        let (art_sha, art_bytes) = sha256_file(&root.join(&art_rel))?;
        lats.sort_unstable();
        let vm = json!({
            "id_coverage": id_dec as f64 / id_tot.max(1) as f64,
            "id_selective_accuracy": id_ok as f64 / id_dec.max(1) as f64,
            "near_topic_sibling_far": sib_fa as f64 / sib_tot.max(1) as f64,
            "p50_us": pct_u128(&lats, 50),
        });
        println!(
            "  [4/10] {cid}: sel_acc={:.2}% cov={:.2}% sib_far={:.2}%",
            vm["id_selective_accuracy"].as_f64().unwrap() * 100.0,
            vm["id_coverage"].as_f64().unwrap() * 100.0,
            vm["near_topic_sibling_far"].as_f64().unwrap() * 100.0
        );
        candidates.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: "banking77".into(),
            status: "frozen_v6_baseline".into(),
            artifact_kind: "open_world_layered_sparse".into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: ow7_clf.weight_bytes(),
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: cal.method_name().into(),
            thresholds: serde_json::to_value(&b77_gate)?,
            training_config: json!({"target_skills": 7}),
            feature_config: json!({"config": "word_and_char_student + centroids + ovr"}),
            model_revision: format!("alr-v6-{cid}"),
            dataset_manifest_sha256: b77.manifest.canonical_sha256(),
            dev_split_sha256: b77.split_sha256.clone(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: vm.clone(),
        });
        summaries.insert(cid, vm);
    }

    // Candidate 5: banking77_v6_indexed_7skill
    {
        let cid = "banking77_v6_indexed_7skill";
        let indexed_bank = SharedFeaturesSkillBank::from_multiclass(
            &ow7_clf,
            &ow7_cent,
            RiskClass::Financial,
            0.25,
            0.08,
        )
        .compile_indexed();
        std::fs::write(
            root.join("routing/banking77_v6_indexed_routing.json"),
            serde_json::to_vec_pretty(
                &json!({"risk_class": "financial", "min_prob_with_bg": 0.25, "min_proto_sim": 0.08, "heads": TARGET_SEVEN}),
            )?,
        )?;
        let cal_pairs: Vec<(f64, bool)> = b77
            .calibration
            .iter()
            .filter(|e| target_set.contains(e.label.as_str()))
            .map(|e| {
                let d = indexed_bank.evaluate(&e.text);
                (
                    d.prob_with_bg,
                    d.intent.as_deref() == Some(e.label.as_str()),
                )
            })
            .collect();
        let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
        let (cal_rel, cal_sha) =
            write_cal_artifact(root, cid, "banking77", &cal, cal_pairs.len(), cnll, cece)?;
        let art = FrozenModelArtifact::IndexedSkillBank {
            dataset_id: "banking77".into(),
            bank: indexed_bank.clone(),
            known_intents: Some(known_seven),
        };
        let art_rel = format!("candidates/{cid}.artifact.json");
        std::fs::write(root.join(&art_rel), serde_json::to_vec(&art)?)?;
        let (art_sha, art_bytes) = sha256_file(&root.join(&art_rel))?;

        let mut id_tot = 0usize;
        let mut id_dec = 0usize;
        let mut id_ok = 0usize;
        let mut lats = Vec::new();
        for ex in &b77.validation {
            if !target_set.contains(ex.label.as_str()) {
                continue;
            }
            id_tot += 1;
            let t0 = Instant::now();
            let d = indexed_bank.evaluate(&ex.text);
            lats.push(t0.elapsed().as_micros());
            if d.matched {
                id_dec += 1;
                if d.intent.as_deref() == Some(ex.label.as_str()) {
                    id_ok += 1;
                }
            }
        }
        lats.sort_unstable();
        let vm = json!({
            "id_coverage": id_dec as f64 / id_tot.max(1) as f64,
            "id_selective_accuracy": id_ok as f64 / id_dec.max(1) as f64,
            "p50_us": pct_u128(&lats, 50),
            "p95_us": pct_u128(&lats, 95),
            "ram_bytes": indexed_bank.total_ram_bytes(),
        });
        println!(
            "  [5/10] {cid}: sel_acc={:.2}% cov={:.2}% p50={}us ram={}B",
            vm["id_selective_accuracy"].as_f64().unwrap() * 100.0,
            vm["id_coverage"].as_f64().unwrap() * 100.0,
            vm["p50_us"],
            indexed_bank.total_ram_bytes()
        );
        candidates.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: "banking77".into(),
            status: "frozen_v6_baseline".into(),
            artifact_kind: "indexed_skill_bank".into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: indexed_bank.total_ram_bytes(),
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: cal.method_name().into(),
            thresholds: json!({"min_prob_with_bg": 0.25, "min_proto_sim": 0.08}),
            training_config: json!({"heads": 7}),
            feature_config: json!({"layout": "column_indexed_csr"}),
            model_revision: format!("alr-v6-{cid}"),
            dataset_manifest_sha256: b77.manifest.canonical_sha256(),
            dev_split_sha256: b77.split_sha256.clone(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: vm.clone(),
        });
        summaries.insert(cid, vm);
    }

    // -------------------------------------------------------------------------
    // 6-8: CLINC150 Sparse KD + Compressed Int8 + Open-World Layered
    // -------------------------------------------------------------------------
    let cl_tr: Vec<&IntentExample> = clinc
        .train
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let cl_cal: Vec<&IntentExample> = clinc
        .calibration
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let cl_val_id: Vec<&IntentExample> = clinc
        .validation
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let cl_val_oos: Vec<&IntentExample> = clinc
        .validation
        .iter()
        .filter(|e| e.is_oos || e.label == "oos")
        .collect();
    let cl_sparse = load_or_train_v6_sparse(
        Path::new("models/frozen/v5/artifacts/clinc150_v5_sparse_kd.artifact.json"),
        &cl_tr,
        "clinc150",
    )?;

    let (spec6, sum6) = eval_sparse_and_record(SparseEvalRequest {
        root,
        cid: "clinc150_v6_sparse_kd",
        ds: "clinc150",
        art: FrozenModelArtifact::SparseLinear {
            dataset_id: "clinc150".into(),
            feature_label: "word_and_char_student".into(),
            oos_threshold: Some(0.55),
            classifier: cl_sparse.clone(),
        },
        oos_threshold: Some(0.55),
        cal_items: &cl_cal,
        val_id: &cl_val_id,
        val_oos: &cl_val_oos,
        ds_manifest_sha: &clinc.manifest.canonical_sha256(),
        dev_split_sha: &clinc.split_sha256,
        artifact_kind: "sparse_linear",
        extra_meta: json!({"source": "v6_sparse_kd", "oos_threshold": 0.55}),
    })?;
    println!(
        "  [6/10] clinc150_v6_sparse_kd: sel_acc={:.2}% cov={:.2}% oos_far={:?}",
        sum6["selective_accuracy"].as_f64().unwrap() * 100.0,
        sum6["coverage"].as_f64().unwrap() * 100.0,
        sum6["oos_far"]
    );
    candidates.push(spec6);
    summaries.insert("clinc150_v6_sparse_kd", sum6);

    {
        let cid = "clinc150_v6_compressed_i8";
        let comp = CompressedSparseClassifier::from_sparse_linear(
            &cl_sparse,
            &CompressionSpec {
                vocab_keep_fraction: 0.50,
                weight_rel_prune: 0.03,
                weight_abs_prune: 1e-4,
                precision: CompressionPrecision::SparseInt8,
            },
        );
        let bin_rel = format!("compression/{cid}.alrcs1");
        std::fs::write(root.join(&bin_rel), comp.to_binary_bytes()?)?;
        let (bin_sha, bin_len) = sha256_file(&root.join(&bin_rel))?;
        let (spec7, sum7) = eval_sparse_and_record(SparseEvalRequest {
            root,
            cid,
            ds: "clinc150",
            art: FrozenModelArtifact::CompressedBinaryRef {
                dataset_id: "clinc150".into(),
                precision: "sparse_i8".into(),
                binary_path: bin_rel,
                binary_sha256: bin_sha,
                oos_threshold: None,
                ram_bytes: comp.total_ram_bytes(),
            },
            oos_threshold: None,
            cal_items: &cl_cal,
            val_id: &cl_val_id,
            val_oos: &[],
            ds_manifest_sha: &clinc.manifest.canonical_sha256(),
            dev_split_sha: &clinc.split_sha256,
            artifact_kind: "compressed_binary_ref",
            extra_meta: json!({"binary_bytes": bin_len, "nnz": comp.nnz()}),
        })?;
        println!(
            "  [7/10] {cid}: acc={:.2}% bin={}B p50={}us",
            sum7["raw_accuracy"].as_f64().unwrap() * 100.0,
            bin_len,
            sum7["p50_us"]
        );
        candidates.push(spec7);
        summaries.insert(cid, sum7);
    }

    // Candidate 8: clinc150_v6_open_world
    {
        let cid = "clinc150_v6_open_world";
        let mut ctr_t: Vec<&str> = Vec::with_capacity(clinc.train.len());
        let mut ctr_l: Vec<&str> = Vec::with_capacity(clinc.train.len());
        for ex in &clinc.train {
            ctr_t.push(ex.text.as_str());
            ctr_l.push(if ex.is_oos || ex.label == "oos" {
                BG_LABEL
            } else {
                ex.label.as_str()
            });
        }
        let cl_ow_clf = SparseLinearClassifier::fit(
            &ctr_t,
            &ctr_l,
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.12,
                batch_size: 128,
                seed: 11,
            },
        );
        let cl_cent = SparseClassCentroids::fit(&cl_ow_clf.vectorizer, &ctr_t, &ctr_l);
        let mut cal_rows = Vec::with_capacity(clinc.calibration.len());
        for ex in &clinc.calibration {
            let is_ood = ex.is_oos || ex.label == "oos";
            let sig =
                extract_open_world_signals(&cl_ow_clf, &cl_cent, None, &empty_revoked, &ex.text);
            cal_rows.push((is_ood, sig));
        }
        let cl_gate = tune_cal_gate(&cal_rows, 0.85, false);
        std::fs::write(
            root.join("routing/clinc150_v6_open_world_gate.json"),
            serde_json::to_vec_pretty(&cl_gate)?,
        )?;
        let cal_pairs: Vec<(f64, bool)> = cl_cal
            .iter()
            .map(|e| {
                let sig =
                    extract_open_world_signals(&cl_ow_clf, &cl_cent, None, &empty_revoked, &e.text);
                (sig.p_top_with_bg, sig.predicted_intent == e.label)
            })
            .collect();
        let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
        let (cal_rel, cal_sha) =
            write_cal_artifact(root, cid, "clinc150", &cal, cal_pairs.len(), cnll, cece)?;
        let art = FrozenModelArtifact::OpenWorldLayeredSparse {
            dataset_id: "clinc150".into(),
            classifier: cl_ow_clf.clone(),
            centroids: cl_cent.clone(),
            ovr_bank: None,
            gate: cl_gate.clone(),
            revoked_intents: BTreeSet::new(),
            known_intents: None,
        };
        let art_rel = format!("candidates/{cid}.artifact.json");
        std::fs::write(root.join(&art_rel), serde_json::to_vec(&art)?)?;
        let (art_sha, art_bytes) = sha256_file(&root.join(&art_rel))?;

        let mut id_dec = 0usize;
        let mut id_ok = 0usize;
        let mut oos_fa = 0usize;
        let mut lats = Vec::with_capacity(cl_val_id.len());
        for ex in &cl_val_id {
            let t0 = Instant::now();
            let sig =
                extract_open_world_signals(&cl_ow_clf, &cl_cent, None, &empty_revoked, &ex.text);
            let (acc, _) = accept_layered(&sig, &cl_gate);
            lats.push(t0.elapsed().as_micros());
            if acc {
                id_dec += 1;
                if sig.predicted_intent == ex.label {
                    id_ok += 1;
                }
            }
        }
        for ex in &cl_val_oos {
            let sig =
                extract_open_world_signals(&cl_ow_clf, &cl_cent, None, &empty_revoked, &ex.text);
            if accept_layered(&sig, &cl_gate).0 {
                oos_fa += 1;
            }
        }
        lats.sort_unstable();
        let vm = json!({
            "id_coverage": id_dec as f64 / cl_val_id.len().max(1) as f64,
            "id_selective_accuracy": id_ok as f64 / id_dec.max(1) as f64,
            "oos_far": oos_fa as f64 / cl_val_oos.len().max(1) as f64,
            "p50_us": pct_u128(&lats, 50),
        });
        println!(
            "  [8/10] {cid}: sel_acc={:.2}% cov={:.2}% oos_far={:.2}%",
            vm["id_selective_accuracy"].as_f64().unwrap() * 100.0,
            vm["id_coverage"].as_f64().unwrap() * 100.0,
            vm["oos_far"].as_f64().unwrap() * 100.0
        );
        candidates.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: "clinc150".into(),
            status: "frozen_v6_baseline".into(),
            artifact_kind: "open_world_layered_sparse".into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: cl_ow_clf.weight_bytes(),
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: cal.method_name().into(),
            thresholds: serde_json::to_value(&cl_gate)?,
            training_config: json!({"epochs": 40, "includes_bg": true}),
            feature_config: json!({"config": "word_and_char_student + centroids"}),
            model_revision: format!("alr-v6-{cid}"),
            dataset_manifest_sha256: clinc.manifest.canonical_sha256(),
            dev_split_sha256: clinc.split_sha256.clone(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: vm.clone(),
        });
        summaries.insert(cid, vm);
    }

    // -------------------------------------------------------------------------
    // 9-10: ASSIN 2 Noul Binary + ASSIN 2 Ordinal Score (5-level STS)
    // -------------------------------------------------------------------------
    {
        let cid = "assin2_v6_noul_binary";
        let v5_assin =
            Path::new("models/frozen/v5/artifacts/assin2_v5_sparse_binary.artifact.json");
        let (noul_clf, cutoff) = if v5_assin.is_file() {
            if let Ok(FrozenModelArtifact::NoulBinarySparse {
                classifier, cutoff, ..
            }) = serde_json::from_slice(&std::fs::read(v5_assin)?)
            {
                (classifier, cutoff)
            } else {
                unreachable!()
            }
        } else {
            let pairs: Vec<(&str, &str, Option<&str>, bool)> = assin2
                .train
                .iter()
                .map(|p| {
                    (
                        p.premise.as_str(),
                        p.hypothesis.as_str(),
                        None,
                        p.entailment == Assin2Entailment::Entailment,
                    )
                })
                .collect();
            (NoulBinaryDomainClassifier::fit(&pairs, 0.5, 11), 0.50)
        };
        let cal_pairs: Vec<(f64, bool)> = assin2
            .calibration
            .iter()
            .map(|p| {
                let (py, _) = noul_clf.predict_proba(&p.premise, &p.hypothesis, None);
                let yhat = py >= cutoff;
                let y = p.entailment == Assin2Entailment::Entailment;
                (py.max(1.0 - py), yhat == y)
            })
            .collect();
        let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
        let (cal_rel, cal_sha) =
            write_cal_artifact(root, cid, "assin2", &cal, cal_pairs.len(), cnll, cece)?;
        let art = FrozenModelArtifact::NoulBinarySparse {
            dataset_id: "assin2".into(),
            cutoff,
            classifier: noul_clf.clone(),
        };
        let art_rel = format!("candidates/{cid}.artifact.json");
        std::fs::write(root.join(&art_rel), serde_json::to_vec(&art)?)?;
        let (art_sha, art_bytes) = sha256_file(&root.join(&art_rel))?;

        let mut ok = 0usize;
        let mut lats = Vec::with_capacity(assin2.validation.len());
        for p in &assin2.validation {
            let t0 = Instant::now();
            let (py, _) = noul_clf.predict_proba(&p.premise, &p.hypothesis, None);
            lats.push(t0.elapsed().as_micros());
            if (py >= cutoff) == (p.entailment == Assin2Entailment::Entailment) {
                ok += 1;
            }
        }
        lats.sort_unstable();
        let vm = json!({
            "accuracy": ok as f64 / assin2.validation.len().max(1) as f64,
            "cutoff": cutoff,
            "p50_us": pct_u128(&lats, 50),
        });
        println!(
            "  [9/10] {cid}: acc={:.2}% p50={}us",
            vm["accuracy"].as_f64().unwrap() * 100.0,
            vm["p50_us"]
        );
        candidates.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: "assin2".into(),
            status: "frozen_v6_baseline".into(),
            artifact_kind: "noul_binary_sparse".into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: noul_clf.classifier.weight_bytes(),
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: cal.method_name().into(),
            thresholds: json!({"cutoff": cutoff}),
            training_config: json!({"seed": 11}),
            feature_config: json!({"format": "noul_pair_masked"}),
            model_revision: format!("alr-v6-{cid}"),
            dataset_manifest_sha256: assin2.manifest.canonical_sha256(),
            dev_split_sha256: assin2.split_sha256.clone(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: vm.clone(),
        });
        summaries.insert(cid, vm);
    }

    {
        let cid = "assin2_v6_ordinal_score";
        let tr_texts: Vec<String> = assin2
            .train
            .iter()
            .map(|p| format_assin2_ordinal_pair(&p.premise, &p.hypothesis))
            .collect();
        let tr_refs: Vec<&str> = tr_texts.iter().map(String::as_str).collect();
        let tr_lvls: Vec<usize> = assin2
            .train
            .iter()
            .map(|p| (p.similarity - 1.0).round().clamp(0.0, 4.0) as usize)
            .collect();
        let ord = OrdinalScorePredictor::fit(&tr_refs, &tr_lvls, 5, 42)?;
        let cal_pairs: Vec<(f64, bool)> = assin2
            .calibration
            .iter()
            .map(|p| {
                let s = format_assin2_ordinal_pair(&p.premise, &p.hypothesis);
                let out = ord.predict(&s);
                let g = (p.similarity - 1.0).round().clamp(0.0, 4.0) as usize;
                (out.confidence, out.predicted_level == g)
            })
            .collect();
        let (cal, cnll, cece) = fit_cal_strict(&cal_pairs);
        let (cal_rel, cal_sha) =
            write_cal_artifact(root, cid, "assin2", &cal, cal_pairs.len(), cnll, cece)?;
        let art = FrozenModelArtifact::OrdinalScore {
            dataset_id: "assin2".into(),
            scale_min: 1.0,
            scale_max: 5.0,
            predictor: ord.clone(),
        };
        let ram = art.weight_ram_bytes();
        let art_rel = format!("candidates/{cid}.artifact.json");
        std::fs::write(root.join(&art_rel), serde_json::to_vec(&art)?)?;
        let (art_sha, art_bytes) = sha256_file(&root.join(&art_rel))?;

        let mut pairs = Vec::with_capacity(assin2.validation.len());
        let mut gold = Vec::with_capacity(assin2.validation.len());
        let mut lats = Vec::with_capacity(assin2.validation.len());
        for p in &assin2.validation {
            let s = format_assin2_ordinal_pair(&p.premise, &p.hypothesis);
            let t0 = Instant::now();
            let out = ord.predict(&s);
            lats.push(t0.elapsed().as_micros());
            pairs.push((out.expected_score, out.predicted_level));
            gold.push((p.similarity - 1.0).clamp(0.0, 4.0));
        }
        lats.sort_unstable();
        let om = score_ordinal_predictions(&pairs, &gold);
        let _ = kendall_tau_b;
        let vm = json!({
            "mae": om.mae,
            "rmse": om.rmse,
            "spearman_rho": om.spearman_rho,
            "kendall_tau": om.kendall_tau,
            "exact_agreement": om.exact_agreement,
            "within_one_agreement": om.within_one_agreement,
            "p50_us": pct_u128(&lats, 50),
        });
        println!(
            "  [10/10] {cid}: mae={:.4} rho={:.4} tau={:.4} exact={:.1}%",
            om.mae,
            om.spearman_rho,
            om.kendall_tau,
            om.exact_agreement * 100.0
        );
        candidates.push(FrozenCandidateSpec {
            candidate_id: cid.into(),
            dataset_id: "assin2".into(),
            status: "frozen_v6_baseline".into(),
            artifact_kind: "ordinal_score".into(),
            artifact_path: art_rel,
            artifact_sha256: art_sha,
            artifact_bytes: art_bytes,
            weight_ram_bytes: ram,
            teacher_artifact_path: None,
            teacher_artifact_sha256: None,
            calibrator_path: cal_rel,
            calibrator_sha256: cal_sha,
            calibrator_method: cal.method_name().into(),
            thresholds: json!({"scale_min": 1.0, "scale_max": 5.0}),
            training_config: json!({"levels": 5, "seed": 42}),
            feature_config: json!({"format": "format_assin2_ordinal_pair"}),
            model_revision: format!("alr-v6-{cid}"),
            dataset_manifest_sha256: assin2.manifest.canonical_sha256(),
            dev_split_sha256: assin2.split_sha256.clone(),
            val_predictions_path: None,
            val_predictions_sha256: None,
            validation_metrics: vm.clone(),
        });
        summaries.insert(cid, vm);
    }

    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v6_frozen_baseline_complete".into(),
        git_revision: git_rev.clone(),
        snapshot_id: snapshot_id.clone(),
        toolchain,
        hardware,
        created_at: chrono::Utc::now().to_rfc3339(),
        reconstruction_note: "All 10 V6 baseline candidates frozen cleanly under models/frozen/v6/ across candidates/, compression/, calibration/, routing/, and evidence/ strictly from dev_export with zero sealed_final access.".into(),
        maintainer_eval_command: "cargo run -p alr-cli --release -- final-eval --manifest models/frozen/v6/submission-manifest.json --out data/audit/v7/v6-final-eval-maintainer.json".into(),
        candidates,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    std::fs::write(
        root.join("submission-manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    std::fs::write(
        root.join("v6-baseline-manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    std::fs::write(
        root.join("evidence/v6-baseline-summary.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "git_revision": git_rev,
            "snapshot_id": snapshot_id,
            "manifest_sha256": manifest.manifest_sha256,
            "candidates": summaries,
        }))?,
    )?;

    // Also run an isolated synthetic dry-run proving `evaluate_submission_manifest` executes all V6
    // artifact formats cleanly without ever touching real final partitions.
    let dry_root = std::env::temp_dir().join(format!("alr-v7-p0-dryrun-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dry_root);
    std::fs::create_dir_all(dry_root.join("banking77"))?;
    std::fs::create_dir_all(dry_root.join("clinc150"))?;
    std::fs::create_dir_all(dry_root.join("assin2"))?;
    let mk_dm = |id: &str, task: &str| DatasetManifest {
        schema: 1,
        dataset_id: id.into(),
        original_author: "synthetic-dryrun".into(),
        source_url: "https://example.invalid/dryrun".into(),
        revision: "v7-p0-dryrun".into(),
        license: "MIT".into(),
        attribution: "synthetic".into(),
        language: "en".into(),
        task: task.into(),
        files: vec![DatasetFileSpec {
            path: "final_test.jsonl".into(),
            url: "https://example.invalid/final_test.jsonl".into(),
            sha256: "b".repeat(64),
            bytes: 64,
        }],
        partitions: vec!["final_test".into()],
        sample_counts: BTreeMap::new(),
        label_mapping: BTreeMap::new(),
        provenance: "synthetic dry-run fixture".into(),
        known_contamination_risks: vec![],
    };
    let mut b_syn = String::new();
    for (idx, lbl) in TARGET_SEVEN.iter().enumerate() {
        b_syn.push_str(&serde_json::to_string(&IntentExample {
            id: format!("dry_b_{idx}"),
            text: format!("help with {} please", lbl.replace('_', " ")),
            label: (*lbl).to_string(),
            domain: Some("banking".into()),
            is_oos: false,
        })?);
        b_syn.push('\n');
    }
    b_syn.push_str(&serde_json::to_string(&IntentExample {
        id: "dry_b_oos".into(),
        text: "order spicy pepperoni pizza for dinner".into(),
        label: "top_up_reverted".into(),
        domain: Some("banking".into()),
        is_oos: false,
    })?);
    b_syn.push('\n');
    std::fs::write(dry_root.join("banking77/final_test.jsonl"), &b_syn)?;
    std::fs::write(
        dry_root.join("banking77/manifest.json"),
        serde_json::to_vec_pretty(&mk_dm("banking77", "intent"))?,
    )?;
    std::fs::write(dry_root.join("clinc150/final_test.jsonl"), &b_syn)?;
    std::fs::write(
        dry_root.join("clinc150/manifest.json"),
        serde_json::to_vec_pretty(&mk_dm("clinc150", "intent"))?,
    )?;
    let mut a_syn = String::new();
    a_syn.push_str(&serde_json::to_string(&Assin2Pair {
        id: "dry_a_1".into(),
        premise: "O cliente pagou a fatura ontem".into(),
        hypothesis: "A fatura foi paga pelo cliente".into(),
        entailment: Assin2Entailment::Entailment,
        similarity: 4.5,
    })?);
    a_syn.push('\n');
    a_syn.push_str(&serde_json::to_string(&Assin2Pair {
        id: "dry_a_2".into(),
        premise: "O cachorro dorme na sala".into(),
        hypothesis: "O navio saiu do porto".into(),
        entailment: Assin2Entailment::None,
        similarity: 1.0,
    })?);
    a_syn.push('\n');
    std::fs::write(dry_root.join("assin2/final_test.jsonl"), &a_syn)?;
    std::fs::write(
        dry_root.join("assin2/manifest.json"),
        serde_json::to_vec_pretty(&mk_dm("assin2", "entailment"))?,
    )?;

    let dry_handle = FinalEvalHandle::open(&dry_root)?;
    let dry_reports = evaluate_submission_manifest(
        &root.join("submission-manifest.json"),
        &dry_handle,
        false,
        None,
    )?;
    let _ = std::fs::remove_dir_all(&dry_root);
    let dry_out = Path::new("data/audit/v7/v7-final-eval-dryrun.json");
    if let Some(p) = dry_out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(
        dry_out,
        serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "note": "Synthetic isolated dry-run over real frozen V6 submission-manifest.json (zero real final_test access)",
            "candidate_count": dry_reports.len(),
            "reports": dry_reports,
        }))?,
    )?;
    println!(
        "Froze {} V6 baseline candidates -> {} (dry-run verified {})",
        manifest.candidates.len(),
        root.display(),
        dry_out.display()
    );
    Ok(())
}
