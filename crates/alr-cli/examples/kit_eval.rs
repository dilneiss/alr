//! Kit-JEV evaluation harness over the frozen dev/holdout split.
//!
//! Usage:
//!   cargo run -p alr-cli --example kit_eval -- --freeze
//!   cargo run -p alr-cli --example kit_eval -- --verify
//!   cargo run -p alr-cli --example kit_eval -- --split dev  > data/audit/kit-dev.json
//!   cargo run -p alr-cli --example kit_eval -- --split holdout > data/audit/kit-holdout.json
//!
//! `--freeze` writes `data/splits/kit-jev-v1.json`. It must be run once, before
//! any semantic change, and the file must be kept under version control.

use alr_cli::kit_eval::evaluate_split;
use alr_cli::kit_split::{load_catalog_bytes, load_manifest, Split, SplitManifest, MANIFEST_PATH};
use alr_models::jev_playground::JevTypedJudgeEngine;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = "eval".to_string();
    let mut split = Split::All;
    let mut compact = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--freeze" => mode = "freeze".to_string(),
            "--verify" => mode = "verify".to_string(),
            "--split" => {
                let raw = args.get(i + 1).expect("--split needs dev|holdout|all");
                split = Split::parse(raw).unwrap_or_else(|| {
                    panic!("unknown split '{raw}' (expected dev, holdout or all)")
                });
                i += 1;
            }
            "--compact" => compact = true,
            other => panic!("unknown argument '{other}'"),
        }
        i += 1;
    }

    let (bytes, catalog) = load_catalog_bytes().expect("Kit-JEV catalog must load");

    match mode.as_str() {
        "freeze" => {
            let created = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string();
            let manifest =
                SplitManifest::build(&catalog, "data/kit_jev_100.json", &bytes, &created);
            std::fs::create_dir_all("data/splits").expect("create data/splits");
            std::fs::write(
                MANIFEST_PATH,
                serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
            )
            .expect("write manifest");
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "written": MANIFEST_PATH,
                    "dev_apps": manifest.dev.apps.len(),
                    "dev_checks": manifest.dev.checks,
                    "holdout_apps": manifest.holdout.apps.len(),
                    "holdout_checks": manifest.holdout.checks,
                    "integrity": manifest.integrity,
                    "source_sha256": manifest.source_sha256,
                }))
                .unwrap()
            );
        }
        "verify" => {
            let manifest = load_manifest().expect("manifest must load");
            match manifest.verify(&catalog, &bytes) {
                Ok(()) => println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "status": "ok",
                        "integrity": manifest.integrity,
                        "source_sha256": manifest.source_sha256,
                        "dev_apps": manifest.dev.apps.len(),
                        "holdout_apps": manifest.holdout.apps.len(),
                    }))
                    .unwrap()
                ),
                Err(err) => {
                    eprintln!("split verification failed: {err}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            let manifest = load_manifest().expect("manifest must load (run --freeze first)");
            manifest
                .verify(&catalog, &bytes)
                .expect("frozen split must verify before any measurement");
            let engine = JevTypedJudgeEngine::new();
            let (report, records) = evaluate_split(&catalog, &engine, split);
            report
                .check_invariants()
                .expect("every labeled decision must reconcile with the reported totals");
            let payload = if compact {
                json!({
                    "split": report.split,
                    "summary": report.summary,
                    "by_primitive": report.by_primitive,
                    "by_error_kind": report.by_error_kind,
                    "ece": report.ece,
                    "aurc": report.aurc,
                    "high_confidence_errors": report.high_confidence_errors,
                    "high_confidence_total": report.high_confidence_total,
                    "records_sha256": report.records_sha256,
                })
            } else {
                report.to_json(&records)
            };
            println!("{}", serde_json::to_string_pretty(&payload).unwrap());
        }
    }
}
