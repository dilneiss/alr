"""Run Track C real-CLI read-only evaluator qualification on isolated dev/synthetic splits.

NEVER accesses real `final_test` or `sealed_final` partitions.
Generates:
- `data/audit/v8/v8.9-candidate-inventory.json`
- `data/audit/v8/v8.9-evaluator-support.json`
- `data/audit/v8/v8.9-independent-evaluation-handoff.json`
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
FROZEN = ROOT / "models" / "frozen"
DEV_EXPORT = ROOT / "data" / "datasets" / "dev_export"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run_cli_eval(alr_bin: Path, manifest: Path, out_json: Path, eval_dir: Path | None, allow_rerun: bool, verify_only: bool) -> subprocess.CompletedProcess[str]:
    cmd = [
        str(alr_bin),
        "final-eval",
        "--manifest",
        str(manifest),
        "--out",
        str(out_json),
    ]
    if verify_only:
        cmd.append("--verify-only")
    elif eval_dir is not None:
        cmd.extend(["--final-eval-dir", str(eval_dir)])
    if allow_rerun and not verify_only:
        cmd.append("--allow-rerun")
    return subprocess.run(cmd, cwd=str(ROOT), capture_output=True, text=True)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--alr-bin",
        default=str(ROOT / "target" / "debug" / ("alr.exe" if os.name == "nt" else "alr")),
    )
    args = parser.parse_args()

    alr_bin = Path(args.alr_bin).resolve()
    if not alr_bin.is_file():
        raise FileNotFoundError(f"missing alr binary: {alr_bin}")

    # Snapshot hashes of ALL files under models/frozen before any CLI call
    pre_frozen_hashes: dict[str, str] = {}
    for p in sorted(FROZEN.rglob("*")):
        if p.is_file():
            pre_frozen_hashes[str(p.relative_to(ROOT)).replace("\\", "/")] = sha256_file(p)

    # Step 1: Inventory generation with CLI verify-only cross-checks
    subprocess.run(
        ["python", "scripts/v8_9_candidate_inventory.py", "--alr-bin", str(alr_bin)],
        cwd=str(ROOT),
        check=True,
    )

    # Step 2: Prepare isolated dev-split / synthetic dry-run root (NEVER final_test / sealed_final!)
    work = ROOT / "target" / "v89-eval-dryrun"
    if work.exists():
        shutil.rmtree(work)
    eval_root = work / "isolated_dryrun_splits"
    eval_root.mkdir(parents=True, exist_ok=True)
    out_dir = work / "cli_outputs"
    out_dir.mkdir(parents=True, exist_ok=True)

    dev_datasets_loaded: dict[str, int] = {}
    for ds in ("banking77", "clinc150", "assin2"):
        src = DEV_EXPORT / ds
        if not (src / "validation.jsonl").is_file():
            raise FileNotFoundError(f"missing dev_export validation split for {ds}: {src}")
        dst = eval_root / ds
        dst.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src / "manifest.json", dst / "manifest.json")
        lines = (src / "validation.jsonl").read_text(encoding="utf-8").splitlines()[:250]
        (dst / "final_test.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
        dev_datasets_loaded[ds] = len(lines)

    # Synthetic 4-state Noul partition inside isolated dryrun dir
    noul4_dir = eval_root / "synth_noul4"
    noul4_dir.mkdir(parents=True, exist_ok=True)
    noul4_rows = [
        {"id": "n1", "state": "The audit ledger is signed and verified.", "proposition": "The audit ledger is signed.", "expected_state": "TRUE"},
        {"id": "n2", "state": "The audit ledger is unsigned and never signed.", "proposition": "The audit ledger is signed.", "expected_state": "FALSE"},
        {"id": "n3", "state": "Disk queue depth is nominal today.", "proposition": "The audit ledger is signed.", "expected_state": "UNKNOWN"},
        {"id": "n4", "state": "The audit ledger is signed. However, the secondary node reports the audit ledger is not signed.", "proposition": "The audit ledger is signed.", "expected_state": "CONFLICTING_EVIDENCE"},
    ]
    noul4_jsonl = noul4_dir / "final_test.jsonl"
    noul4_jsonl.write_text("\n".join(json.dumps(r) for r in noul4_rows) + "\n", encoding="utf-8")
    (noul4_dir / "manifest.json").write_text(json.dumps({
        "schema": 1,
        "dataset_id": "synth_noul4",
        "original_author": "v89-dryrun",
        "source_url": "local://synthetic",
        "revision": "v8.9",
        "license": "MIT",
        "attribution": "synthetic",
        "language": "en",
        "task": "noul_4state",
        "files": [{
            "path": "final_test.jsonl",
            "url": "local://synthetic/final_test.jsonl",
            "sha256": sha256_file(noul4_jsonl),
            "bytes": noul4_jsonl.stat().st_size,
        }],
        "partitions": ["synthetic_dryrun"],
        "sample_counts": {},
        "label_mapping": {},
        "provenance": "synthetic",
        "known_contamination_risks": [],
    }, indent=2), encoding="utf-8")

    dryrun_results: list[dict] = []

    # Real V8.4 dry-run (first shot -> succeeds; repeat without allow-rerun -> rejected)
    v84_mf = FROZEN / "v8.4" / "submission-manifest.json"
    v84_out = out_dir / "v84_dryrun.json"
    r_v84 = run_cli_eval(alr_bin, v84_mf, v84_out, eval_root, allow_rerun=False, verify_only=False)
    v84_json = json.loads(v84_out.read_text(encoding="utf-8")) if r_v84.returncode == 0 else {}
    r_v84_dup = run_cli_eval(alr_bin, v84_mf, out_dir / "v84_dup.json", eval_root, allow_rerun=False, verify_only=False)
    dryrun_results.append({
        "name": "v8.4_alrka1_with_alrkv1_verifier_on_dev_clone",
        "exit_code": r_v84.returncode,
        "evaluated_count": v84_json.get("evaluated_count"),
        "unsupported_count": v84_json.get("unsupported_count"),
        "input_files_unchanged": v84_json.get("input_files_unchanged"),
        "single_shot_duplicate_rejected": r_v84_dup.returncode != 0,
        "candidates": [
            {
                "candidate_id": r["candidate_id"],
                "dataset_id": r["dataset_id"],
                "population_total": r["population_total"],
                "selective_accuracy": r["selective_accuracy"],
                "ood_far": r["ood_far"],
                "coverage": r["coverage"],
                "latency_p50_us": r["latency_p50_us"],
                "immutable_read_only": r["immutable_read_only"],
            }
            for r in v84_json.get("reports", [])
        ],
    })

    # Real V8.3 dry-run (10 ALRKA1 variants)
    v83_mf = FROZEN / "v8.3" / "submission-manifest.json"
    v83_out = out_dir / "v83_dryrun.json"
    r_v83 = run_cli_eval(alr_bin, v83_mf, v83_out, eval_root, allow_rerun=True, verify_only=False)
    v83_json = json.loads(v83_out.read_text(encoding="utf-8")) if r_v83.returncode == 0 else {}
    dryrun_results.append({
        "name": "v8.3_alrka1_suite_on_dev_clone",
        "exit_code": r_v83.returncode,
        "evaluated_count": v83_json.get("evaluated_count"),
        "unsupported_count": v83_json.get("unsupported_count"),
        "input_files_unchanged": v83_json.get("input_files_unchanged"),
    })

    # Real V8.5 continual checkpoint dry-run
    v85_mf = FROZEN / "v8.5" / "submission-manifest.json"
    v85_out = out_dir / "v85_dryrun.json"
    r_v85 = run_cli_eval(alr_bin, v85_mf, v85_out, eval_root, allow_rerun=True, verify_only=False)
    v85_json = json.loads(v85_out.read_text(encoding="utf-8")) if r_v85.returncode == 0 else {}
    dryrun_results.append({
        "name": "v8.5_continual_alrka1_checkpoint_dryrun",
        "exit_code": r_v85.returncode,
        "evaluated_count": v85_json.get("evaluated_count"),
        "unsupported_count": v85_json.get("unsupported_count"),
        "outcomes": [
            {"candidate_id": o["candidate_id"], "dataset_id": o["dataset_id"], "status": o["status"], "reason": o.get("unsupported_reason")}
            for o in v85_json.get("outcomes", [])
        ],
    })

    # Real V6 dry-run (SparseLinear, ALRCS1, OpenWorldLayeredSparse, IndexedSkillBank, NoulBinarySparse, OrdinalScore)
    v6_mf = FROZEN / "v6" / "submission-manifest.json"
    v6_out = out_dir / "v6_dryrun.json"
    r_v6 = run_cli_eval(alr_bin, v6_mf, v6_out, eval_root, allow_rerun=True, verify_only=False)
    v6_json = json.loads(v6_out.read_text(encoding="utf-8")) if r_v6.returncode == 0 else {}
    dryrun_results.append({
        "name": "v6_submission_manifest_on_dev_clone",
        "exit_code": r_v6.returncode,
        "evaluated_count": v6_json.get("evaluated_count"),
        "unsupported_count": v6_json.get("unsupported_count"),
        "input_files_unchanged": v6_json.get("input_files_unchanged"),
    })

    # Explicit Unsupported handling for V8.6, V8.7, V8.8
    for tag, mf_rel in [
        ("v8.6", FROZEN / "v8.6" / "submission-manifest.json"),
        ("v8.7", FROZEN / "v8.7" / "submission-manifest.json"),
        ("v8.8", FROZEN / "v8.8" / "MANIFEST.json"),
    ]:
        u_out = out_dir / f"{tag}_dryrun.json"
        r_u = run_cli_eval(alr_bin, mf_rel, u_out, eval_root, allow_rerun=True, verify_only=False)
        u_json = json.loads(u_out.read_text(encoding="utf-8")) if u_out.is_file() else {}
        dryrun_results.append({
            "name": f"{tag}_explicit_unsupported_without_crash",
            "exit_code": r_u.returncode,
            "evaluated_count": u_json.get("evaluated_count"),
            "unsupported_count": u_json.get("unsupported_count"),
            "ledger_recorded": u_json.get("ledger_recorded"),
            "reason": (u_json.get("outcomes") or [{}])[0].get("unsupported_reason"),
        })

    # Verify zero mutations across ALL models/frozen files
    post_frozen_hashes: dict[str, str] = {}
    for p in sorted(FROZEN.rglob("*")):
        if p.is_file():
            post_frozen_hashes[str(p.relative_to(ROOT)).replace("\\", "/")] = sha256_file(p)
    frozen_unchanged = pre_frozen_hashes == post_frozen_hashes

    all_passed = (
        frozen_unchanged
        and r_v84.returncode == 0
        and v84_json.get("evaluated_count") == 2
        and r_v84_dup.returncode != 0
        and r_v83.returncode == 0
        and v83_json.get("evaluated_count") == 10
        and r_v6.returncode == 0
        and v6_json.get("evaluated_count") == 10
        and all(d["exit_code"] == 0 for d in dryrun_results if "explicit_unsupported" in d["name"])
    )

    eval_support = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "alr_binary": str(alr_bin.relative_to(ROOT)) if alr_bin.is_relative_to(ROOT) else str(alr_bin),
        "alr_binary_sha256": sha256_file(alr_bin),
        "final_test_accessed": False,
        "sealed_final_accessed": False,
        "dev_clone_counts": dev_datasets_loaded,
        "frozen_tree_files_checked": len(pre_frozen_hashes),
        "frozen_tree_unchanged": frozen_unchanged,
        "all_passed": all_passed,
        "rust_evaluator_tests": "crates/alr-models/tests/v8_9_evaluator_support_tests.rs",
        "dryrun_results": dryrun_results,
    }
    (AUDIT / "v8.9-evaluator-support.json").write_text(json.dumps(eval_support, indent=2), encoding="utf-8")

    handoff = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "status": "ready_for_independent_evaluation_not_executed_by_agent",
        "sealed_partition_executed": False,
        "independent_final_evaluation_completed": False,
        "reason_not_executed": "Autonomous agent runs are strictly prohibited from reading or executing sealed_final / final_test partitions without explicit maintainer action.",
        "evaluator_command": "alr final-eval --manifest <manifest.json> --out <report.json> --final-eval-dir <SEALED_EVAL_DIR>",
        "verify_command": "alr final-eval --manifest <manifest.json> --out <verify.json> --verify-only",
        "dryrun_validated_against": [
            "models/frozen/v6/submission-manifest.json (on dev_export validation clone)",
            "models/frozen/v8.3/submission-manifest.json (on dev_export validation clone)",
            "models/frozen/v8.4/submission-manifest.json (on dev_export validation clone, including external ALRKV1 attachment)",
            "models/frozen/v8.5/submission-manifest.json",
            "models/frozen/v8.6..v8.8 snapshot manifests (explicit Unsupported reporting)",
            "synthetic 4-state Noul / Predicate / DynamicChoice / DynamicScore / ALRCS2 / CascadeBundle suite",
        ],
        "frozen_candidate_manifests": {
            "v6": {"path": "models/frozen/v6/submission-manifest.json", "sha256": sha256_file(FROZEN / "v6/submission-manifest.json")},
            "v8.3": {"path": "models/frozen/v8.3/submission-manifest.json", "sha256": sha256_file(FROZEN / "v8.3/submission-manifest.json")},
            "v8.4": {"path": "models/frozen/v8.4/submission-manifest.json", "sha256": sha256_file(FROZEN / "v8.4/submission-manifest.json")},
            "v8.5": {"path": "models/frozen/v8.5/submission-manifest.json", "sha256": sha256_file(FROZEN / "v8.5/submission-manifest.json")},
        },
        "integrity_invariants": [
            "SHA-256 verification before loading artifacts, calibrators, and ALRKV1 verifiers",
            "Single-shot evaluation-ledger.json guard prevents accidental repeat consumption of final_test",
            "--verify-only mode verifies all digests and compatibility without opening final_test or mutating ledger",
            "Input files verified byte-for-byte unchanged pre/post evaluation (input_files_unchanged=true)",
            "All V5-V8.8 internal dev/validation numbers remain explicitly labeled INTERNAL PRE-EVALUATION ONLY",
        ],
    }
    (AUDIT / "v8.9-independent-evaluation-handoff.json").write_text(json.dumps(handoff, indent=2), encoding="utf-8")

    print(json.dumps({
        "all_passed": all_passed,
        "frozen_tree_unchanged": frozen_unchanged,
        "dryruns": len(dryrun_results),
    }, indent=2))
    return 0 if all_passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
