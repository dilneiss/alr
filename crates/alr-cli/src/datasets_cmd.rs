//! CLI handler for `alr datasets` (list, inspect, download, import, verify).
//!
//! Never downloads datasets implicitly. `download` is the only command that
//! touches the network, streaming files into `.part` temporaries, verifying
//! byte length and SHA-256 against the pinned manifest, and materializing
//! capability-isolated `dev_export` and external `final_eval` splits.

use alr_models::external_datasets::{sha256_file, DatasetStore};
use anyhow::{bail, Result};
use clap::Subcommand;
use std::io::Write;
use std::path::PathBuf;

#[derive(Subcommand, Debug, Clone)]
pub enum DatasetCommands {
    /// List available external dataset manifests and their isolation state.
    List,
    /// Print full metadata, license, provenance, and contamination notes for a dataset.
    Inspect { id: String },
    /// Explicitly download pinned upstream files, verify SHA-256, and build isolated splits.
    Download { id: String },
    /// Import upstream files from a local directory (offline / air-gapped) and build isolated splits.
    Import {
        id: String,
        #[arg(long)]
        source: Option<String>,
    },
    /// Verify raw file SHA-256 digests, byte sizes, and split isolation status.
    Verify {
        /// Optional dataset ID; verifies all declared datasets when omitted.
        id: Option<String>,
    },
}

pub async fn run_datasets_command(action: DatasetCommands) -> Result<()> {
    let store = DatasetStore::from_env();
    match action {
        DatasetCommands::List => {
            println!("dataset root: {}", store.root().display());
            println!(
                "final eval root (isolated): {}",
                store.final_eval_root().display()
            );
            let manifests = store.list_manifests()?;
            if manifests.is_empty() {
                println!(
                    "no dataset manifests found in {}",
                    store.manifests_dir().display()
                );
                return Ok(());
            }
            println!(
                "{:<14} {:<10} {:<14} {:<12} {:<12}",
                "ID", "LANG", "LICENSE", "DEV_EXPORT", "FINAL_EVAL"
            );
            for m in manifests {
                let verif = store.verify(&m.dataset_id)?;
                println!(
                    "{:<14} {:<10} {:<14} {:<12} {:<12}",
                    m.dataset_id,
                    m.language,
                    m.license.split_whitespace().next().unwrap_or(&m.license),
                    if verif.dev_export_ready {
                        "ready"
                    } else {
                        "absent"
                    },
                    if verif.final_eval_ready {
                        "isolated"
                    } else {
                        "absent"
                    },
                );
            }
        }
        DatasetCommands::Inspect { id } => {
            let manifest = store.manifest(&id)?;
            let verif = store.verify(&id)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "manifest": manifest,
                    "manifest_sha256": manifest.canonical_sha256(),
                    "verification": verif,
                }))?
            );
        }
        DatasetCommands::Download { id } => {
            let manifest = store.manifest(&id)?;
            let raw_dir = store.raw_dir(&id);
            std::fs::create_dir_all(&raw_dir)?;
            let client = reqwest::Client::builder()
                .user_agent(concat!("alr-datasets/", env!("CARGO_PKG_VERSION")))
                .build()?;

            for spec in &manifest.files {
                let target = raw_dir.join(&spec.path);
                if target.is_file() {
                    if let Ok((digest, bytes)) = sha256_file(&target) {
                        if digest == spec.sha256 && bytes == spec.bytes {
                            println!("  [cached] {} ({} bytes, sha256 ok)", spec.path, bytes);
                            continue;
                        }
                    }
                }
                println!("  [fetch]  {} <- {}", spec.path, spec.url);
                let mut resp = client.get(&spec.url).send().await?;
                if !resp.status().is_success() {
                    bail!("failed to download {}: HTTP {}", spec.url, resp.status());
                }
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let part = raw_dir.join(format!("{}.part", spec.path));
                let mut written = 0u64;
                {
                    let mut out = std::fs::File::create(&part)?;
                    while let Some(chunk) = resp.chunk().await? {
                        out.write_all(&chunk)?;
                        written += chunk.len() as u64;
                    }
                    out.flush()?;
                }
                if written != spec.bytes {
                    let _ = std::fs::remove_file(&part);
                    bail!(
                        "byte size mismatch for {}: expected {}, downloaded {}",
                        spec.path,
                        spec.bytes,
                        written
                    );
                }
                let (digest, _) = sha256_file(&part)?;
                if digest != spec.sha256 {
                    let _ = std::fs::remove_file(&part);
                    bail!(
                        "sha256 mismatch for {}: expected {}, got {}",
                        spec.path,
                        spec.sha256,
                        digest
                    );
                }
                std::fs::rename(&part, &target)?;
            }
            let verif = store.import_and_split(&id, None)?;
            println!("{}", verif.summary);
            if !verif.ok || !verif.dev_export_ready {
                bail!("dataset verification failed after download");
            }
        }
        DatasetCommands::Import { id, source } => {
            let src_path = source.map(PathBuf::from);
            let verif = store.import_and_split(&id, src_path.as_deref())?;
            println!("{}", verif.summary);
            if !verif.ok || !verif.dev_export_ready {
                bail!("dataset import failed verification");
            }
        }
        DatasetCommands::Verify { id } => {
            let ids = match id {
                Some(id) => vec![id],
                None => store
                    .list_manifests()?
                    .into_iter()
                    .map(|m| m.dataset_id)
                    .collect(),
            };
            if ids.is_empty() {
                println!("no dataset manifests configured");
                return Ok(());
            }
            let mut failed = Vec::new();
            for item in ids {
                let verif = store.verify(&item)?;
                println!("{}", verif.summary);
                for f in &verif.files {
                    println!(
                        "  {:<20} {:>10} bytes  {}",
                        f.path,
                        f.actual_bytes.unwrap_or(0),
                        f.detail
                    );
                }
                if !verif.ok || !verif.dev_export_ready {
                    failed.push(item);
                }
            }
            if !failed.is_empty() {
                bail!("dataset verification failed for: {}", failed.join(", "));
            }
        }
    }
    Ok(())
}
