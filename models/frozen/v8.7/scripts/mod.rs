//! Shared provenance block for V8.7 evidence files.
//!
//! Every measurement must say which source, binary, machine, toolchain and
//! dataset produced it. This module collects that block once so no evidence file
//! invents a different shape.

use serde_json::{json, Value};
use std::process::Command;

pub fn capture(reproduction: &str, dataset: &str, samples: usize) -> Value {
    let git_revision = run("git", &["rev-parse", "HEAD"]);
    let worktree = run("git", &["status", "--porcelain"]);
    let worktree_clean = worktree.as_deref().map(str::trim).unwrap_or("").is_empty();
    let worktree_snapshot = worktree
        .as_deref()
        .map(|status| {
            if status.trim().is_empty() {
                "clean".to_string()
            } else {
                alr_models::knowledge_artifact::sha256_hex(status.as_bytes())[..16].to_string()
            }
        })
        .unwrap_or_else(|| "unknown".to_string());
    let executable = std::env::current_exe().ok();
    let executable_hash = executable
        .as_ref()
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| alr_models::knowledge_artifact::sha256_hex(&bytes))
        .unwrap_or_else(|| "unavailable".to_string());
    let executable_name = executable
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "unavailable".to_string());
    let rustc = run("rustc", &["--version"]).unwrap_or_else(|| "unavailable".to_string());
    let processor = std::env::var("PROCESSOR_IDENTIFIER")
        .or_else(|_| std::env::var("HARDWARE_MODEL"))
        .unwrap_or_else(|_| "unknown".to_string());
    let cpus = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(0);
    json!({
        "source_revision": git_revision.unwrap_or_else(|| "unavailable".to_string()),
        "worktree_clean": worktree_clean,
        "worktree_snapshot": worktree_snapshot,
        "executable": executable_name,
        "executable_sha256": executable_hash,
        "hardware": {
            "processor": processor,
            "logical_cpus": cpus,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        },
        "toolchain": rustc,
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "dataset": dataset,
        "reproduction": reproduction,
        "samples": samples,
    })
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
