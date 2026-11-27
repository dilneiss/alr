//! V3 evaluation runner: partitions, calibration fitting and canonical artifacts.
//!
//! Usage:
//!
//! ```text
//! v3_runner --freeze-v2                 # write data/splits/kit-jev-v2.json
//! v3_runner --verify-v2                 # verify the manifest against the catalog
//! v3_runner --fit                       # fit calibrators on `calibration`, write artifacts
//! v3_runner --partition validation      # evaluate one partition (raw + calibrated)
//! v3_runner --partition dev --out data/audit/v3-dev.json
//! ```
//!
//! The `sealed_final` partition is refused unless `ALR_ALLOW_SEALED=1` is set, and
//! every attempt is appended to `data/audit/sealed-access.log`. This is a
//! procedural control, not a cryptographic one; see `kit_split_v2` docs.

use alr_cli::kit_eval::{
    aggregate_records, apply_calibration, evaluate_partition, EvalRecord, SplitEvaluation,
};
use alr_cli::kit_split::{load_catalog_bytes, sha256_hex};
use alr_cli::kit_split_v2::{Partition, PartitionManifest, MANIFEST_V2_PATH, SEALED_ENV};
use alr_models::calibration::{
    binary_nll, fit_beta, fit_isotonic, fit_platt, fit_temperature, CalibrationArtifact,
    CalibrationMetrics, Calibrator, FitSpec, ENGINE_SEMANTIC_VERSION,
};
use alr_models::cognitive::{expected_calibration_error, ConfidenceObservation};
use alr_models::jev_playground::JevTypedJudgeEngine;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const CALIBRATION_DIR: &str = "models/calibration";
const PRIMITIVES: [&str; 3] = ["noul", "choice", "score"];

fn git_sha() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn toolchain() -> String {
    Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn hardware() -> String {
    format!(
        "{} {} / {} cores",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    )
}

fn pairs(records: &[EvalRecord], primitive: &str) -> Vec<(f64, bool)> {
    records
        .iter()
        .filter(|r| r.primitive == primitive && !r.abstained)
        .map(|r| (r.confidence, r.correct))
        .collect()
}

fn ece_of(pairs: &[(f64, bool)], calibrator: &Calibrator) -> f64 {
    let obs: Vec<ConfidenceObservation> = pairs
        .iter()
        .map(|(p, y)| ConfidenceObservation::new(calibrator.apply(*p), *y))
        .collect();
    expected_calibration_error(&obs, 10).0
}

fn metrics_of(pairs: &[(f64, bool)], calibrator: &Calibrator) -> CalibrationMetrics {
    let obs: Vec<ConfidenceObservation> = pairs
        .iter()
        .map(|(p, y)| ConfidenceObservation::new(calibrator.apply(*p), *y))
        .collect();
    let (ece, _) = expected_calibration_error(&obs, 10);
    let brier = obs
        .iter()
        .map(|o| {
            let p = o.confidence;
            let y = if o.correct { 1.0 } else { 0.0 };
            (p - y) * (p - y)
        })
        .sum::<f64>()
        / obs.len().max(1) as f64;
    let nll = binary_nll(|p| calibrator.apply(p), pairs);
    let errors = obs
        .iter()
        .filter(|o| !o.correct && o.confidence >= 0.80)
        .count();
    CalibrationMetrics {
        examples: obs.len(),
        accuracy_on_decided: if obs.is_empty() {
            0.0
        } else {
            obs.iter().filter(|o| o.correct).count() as f64 / obs.len() as f64
        },
        coverage: 1.0,
        ece,
        brier,
        nll,
        high_confidence_errors: errors,
        high_confidence_total: obs.iter().filter(|o| o.confidence >= 0.80).count(),
    }
}

fn candidates(pairs: &[(f64, bool)]) -> Vec<Calibrator> {
    vec![
        Calibrator::Identity,
        fit_temperature(pairs),
        fit_platt(pairs),
        fit_beta(pairs),
        fit_isotonic(pairs),
    ]
}

fn freeze() -> Result<(), String> {
    let (bytes, catalog) = load_catalog_bytes()?;
    let created = "2026-11-27".to_string();
    let manifest =
        PartitionManifest::build(&catalog, "kit-jev catalog (embedded)", &bytes, &created);
    std::fs::create_dir_all("data/splits").map_err(|e| e.to_string())?;
    std::fs::write(
        MANIFEST_V2_PATH,
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for (name, part) in &manifest.parts {
        println!(
            "{name:>20}: {} apps, {} checks",
            part.apps.len(),
            part.checks
        );
    }
    println!("integrity: {}", manifest.integrity);
    for (a, b) in [
        (Partition::Calibration, Partition::Validation),
        (Partition::Calibration, Partition::SealedFinal),
        (Partition::Validation, Partition::SealedFinal),
    ] {
        if !manifest.is_disjoint(a, b) {
            return Err(format!("{} and {} overlap", a.as_str(), b.as_str()));
        }
    }
    println!("disjointness: calibration / validation / sealed_final OK");
    Ok(())
}

fn verify() -> Result<(), String> {
    let (bytes, catalog) = load_catalog_bytes()?;
    let raw = std::fs::read_to_string(MANIFEST_V2_PATH).map_err(|e| e.to_string())?;
    let manifest: PartitionManifest = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    manifest.verify(&catalog, &bytes)?;
    println!("manifest OK · integrity {}", manifest.integrity);
    Ok(())
}

fn load_or_default_calibrators(dir: &Path) -> Result<BTreeMap<String, Calibrator>, String> {
    let path = dir.join("manifest.json");
    let mut out = BTreeMap::new();
    if !path.exists() {
        return Ok(out);
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let manifest: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let entries = manifest["artifacts"]
        .as_array()
        .ok_or_else(|| "calibration manifest has no artifacts".to_string())?;
    for entry in entries {
        let file = entry["path"]
            .as_str()
            .ok_or_else(|| "artifact entry without path".to_string())?;
        let raw = std::fs::read_to_string(dir.join(file)).map_err(|e| e.to_string())?;
        let artifact: CalibrationArtifact =
            serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        artifact.check_compatible()?;
        let expected = entry["sha256"].as_str().unwrap_or_default();
        let actual = sha256_hex(raw.as_bytes());
        if !expected.is_empty() && expected != actual {
            return Err(format!("artifact {file} hash mismatch"));
        }
        out.insert(artifact.primitive.clone(), artifact.calibrator);
    }
    Ok(out)
}

fn fit() -> Result<(), String> {
    let (bytes, catalog) = load_catalog_bytes()?;
    let engine = JevTypedJudgeEngine::new();
    let calibration = Partition::Calibration;
    let validation = Partition::Validation;
    let (_, cal_records) = evaluate_partition(&catalog, &engine, "calibration", |id| {
        calibration.includes(id)
    });
    let (_, val_records) = evaluate_partition(&catalog, &engine, "validation", |id| {
        validation.includes(id)
    });

    std::fs::create_dir_all(CALIBRATION_DIR).map_err(|e| e.to_string())?;
    let dataset_sha = sha256_hex(bytes.as_slice());
    let mut manifest_entries = Vec::new();
    let mut report = serde_json::Map::new();

    for primitive in PRIMITIVES {
        let cal_pairs = pairs(&cal_records, primitive);
        let val_pairs = pairs(&val_records, primitive);
        if cal_pairs.is_empty() || val_pairs.is_empty() {
            println!("{primitive}: skipped (no decided examples)");
            continue;
        }
        // Selection uses the validation partition, which is disjoint from the
        // fitting data. In-sample ECE would always favour isotonic.
        let fitted = candidates(&cal_pairs);
        let mut best = (f64::INFINITY, 0usize);
        for (index, candidate) in fitted.iter().enumerate() {
            let score = ece_of(&val_pairs, candidate);
            if score < best.0 - 1e-12 {
                best = (score, index);
            }
        }
        let chosen = fitted[best.1].clone();
        let before_cal = metrics_of(&cal_pairs, &Calibrator::Identity);
        let after_cal = metrics_of(&cal_pairs, &chosen);
        let before_val = metrics_of(&val_pairs, &Calibrator::Identity);
        let after_val = metrics_of(&val_pairs, &chosen);
        let artifact = CalibrationArtifact::new(
            FitSpec {
                primitive: primitive.to_string(),
                dataset: "kit-jev-v2/calibration".to_string(),
                data_sha256: dataset_sha.clone(),
                created: "2026-11-27".to_string(),
            },
            chosen.clone(),
            before_cal.clone(),
            after_cal.clone(),
            vec![
                format!(
                    "selected on {} validation examples, refit never re-run on validation",
                    val_pairs.len()
                ),
                "score primitive: no calibrator improves ordinal error; only confidence moves"
                    .to_string(),
            ],
        );
        let file = format!("{primitive}-v1.json");
        std::fs::write(
            Path::new(CALIBRATION_DIR).join(&file),
            serde_json::to_string_pretty(&artifact).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let raw = std::fs::read_to_string(Path::new(CALIBRATION_DIR).join(&file))
            .map_err(|e| e.to_string())?;
        manifest_entries.push(json!({
            "primitive": primitive,
            "path": file,
            "method": artifact.method,
            "sha256": sha256_hex(raw.as_bytes()),
            "examples_fit": cal_pairs.len(),
            "examples_validated": val_pairs.len(),
        }));
        report.insert(
            primitive.to_string(),
            json!({
                "method": artifact.method,
                "fit_examples": cal_pairs.len(),
                "validation_examples": val_pairs.len(),
                "ece_before_validation": before_val.ece,
                "ece_after_validation": after_val.ece,
                "brier_before_validation": before_val.brier,
                "brier_after_validation": after_val.brier,
                "nll_before_validation": before_val.nll,
                "nll_after_validation": after_val.nll,
                "high_confidence_errors_before": before_val.high_confidence_errors,
                "high_confidence_errors_after": after_val.high_confidence_errors,
                "in_sample_ece_before": before_cal.ece,
                "in_sample_ece_after": after_cal.ece,
            }),
        );
        println!(
            "{primitive:>7}: {} · validation ECE {:.1}% → {:.1}% · HC errors {} → {}",
            artifact.method,
            before_val.ece * 100.0,
            after_val.ece * 100.0,
            before_val.high_confidence_errors,
            after_val.high_confidence_errors
        );
    }

    let manifest = json!({
        "schema": 1,
        "engine_version": ENGINE_SEMANTIC_VERSION,
        "created": "2026-11-27",
        "git_sha": git_sha(),
        "dataset_sha256": dataset_sha,
        "calibration_partition": "kit-jev-v2/calibration",
        "validation_partition": "kit-jev-v2/validation",
        "artifacts": manifest_entries,
        "selection": "lowest validation ECE among identity/temperature/platt/beta/isotonic",
        "results": report,
    });
    std::fs::write(
        Path::new(CALIBRATION_DIR).join("manifest.json"),
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("wrote {CALIBRATION_DIR}/manifest.json");
    Ok(())
}

fn evaluate(partition: Partition, output: Option<PathBuf>) -> Result<(), String> {
    if partition == Partition::SealedFinal {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("data/audit/sealed-access.log")
            .map_err(|e| e.to_string())?;
        let _ = writeln!(
            log,
            "attempt partition=sealed_final allowed={} sha={}",
            partition.is_readable(),
            git_sha()
        );
        if !partition.is_readable() {
            return Err(format!(
                "sealed_final is not readable without {SEALED_ENV}=1; the maintainer runs this"
            ));
        }
    }
    let (bytes, catalog) = load_catalog_bytes()?;
    let engine = JevTypedJudgeEngine::new();
    let (raw_report, mut records) =
        evaluate_partition(&catalog, &engine, partition.as_str(), |id| {
            partition.includes(id)
        });
    raw_report.check_invariants()?;

    let calibrators = load_or_default_calibrators(Path::new(CALIBRATION_DIR))?;
    let mut calibrated_report: Option<SplitEvaluation> = None;
    if !calibrators.is_empty() {
        apply_calibration(&mut records, &calibrators);
        let report = aggregate_records(
            partition.as_str(),
            raw_report.apps,
            raw_report.questions,
            &records,
        );
        report.check_invariants()?;
        // Calibration must not move accuracy or coverage.
        if report.summary.correct != raw_report.summary.correct
            || report.summary.abstained != raw_report.summary.abstained
        {
            return Err("calibration changed accuracy or coverage".to_string());
        }
        calibrated_report = Some(report);
    }

    let artifact = json!({
        "schema": 1,
        "run_id": sha256_hex(
            format!("{}|{}|{}|{}", git_sha(), sha256_hex(bytes.as_slice()), partition.as_str(),
                calibrators.values().map(|c| c.method_name()).collect::<Vec<_>>().join(","))
            .as_bytes()
        ),
        "git_sha": git_sha(),
        "toolchain": toolchain(),
        "hardware": hardware(),
        "dataset_sha256": sha256_hex(bytes.as_slice()),
        "engine_version": ENGINE_SEMANTIC_VERSION,
        "calibration_methods": calibrators.iter().map(|(k, v)| (k.clone(), v.method_name())).collect::<BTreeMap<_, _>>(),
        "partition": partition.as_str(),
        "raw": raw_report.to_json(&records),
        "calibrated": calibrated_report.as_ref().map(|r| r.to_json(&records)),
        "invariants": "ok",
    });
    let text = serde_json::to_string_pretty(&artifact).map_err(|e| e.to_string())?;
    match output {
        Some(path) => {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, text).map_err(|e| e.to_string())?;
            println!("wrote {}", path.display());
        }
        None => println!("{text}"),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let result = if has("--freeze-v2") {
        freeze()
    } else if has("--verify-v2") {
        verify()
    } else if has("--fit") {
        fit()
    } else {
        let partition = value("--partition")
            .and_then(|raw| Partition::parse(&raw))
            .unwrap_or(Partition::Validation);
        evaluate(partition, value("--out").map(PathBuf::from))
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
