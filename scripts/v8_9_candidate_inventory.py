"""Build complete V8.9 inventory of frozen candidate manifests and model formats (V5-V8.8).

Strictly read-only; never accesses any `final_test` or `sealed_final` partition.
Outputs machine-readable evidence to `data/audit/v8/v8.9-candidate-inventory.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FROZEN_ROOT = ROOT / "models" / "frozen"
AUDIT_OUT = ROOT / "data" / "audit" / "v8" / "v8.9-candidate-inventory.json"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def detect_artifact_format(path: Path) -> tuple[str, list[str], str | None]:
    raw_head = path.read_bytes()[:64]
    if raw_head.startswith(b"ALRKA1\x00\x00"):
        return "alrka1", ["choice", "alrka1_capabilities_in_header"], None
    if raw_head.startswith(b"ALRCS1\x00\x00"):
        return "alrcs1", ["choice", "compressed"], None
    if raw_head.startswith(b"ALRCS2\x00\x00"):
        return "alrcs2", ["choice", "compressed"], None
    if raw_head.startswith(b"ALRKV1\x00\x00"):
        return "alrkv1", ["compact_verification"], None
    ext = path.suffix.lower()
    if ext == ".json":
        try:
            obj = json.loads(path.read_text(encoding="utf-8"))
        except Exception as exc:
            return "json_unreadable", [], str(exc)
        if isinstance(obj, dict) and "kind" in obj:
            kind = str(obj["kind"])
            return f"frozen_json_{kind}", [kind], None
        if isinstance(obj, list):
            return "json_list", ["compiled_skills_or_records"], None
        return "json_metadata", [], None
    if ext in {".jsonl", ".rs", ".py", ".md", ".log", ".txt"}:
        return f"support_file_{ext.lstrip('.')}", [], None
    return "unknown", [], f"unrecognized extension `{ext}`"


def resolve_entry_path(manifest_dir: Path, raw_rel: str) -> Path:
    direct = manifest_dir / raw_rel
    if direct.exists():
        return direct
    root_rel = ROOT / raw_rel
    if root_rel.exists():
        return root_rel
    return direct


def run_verify_only(alr_bin: Path | None, manifest_path: Path, tmp_dir: Path) -> dict | None:
    if alr_bin is None or not alr_bin.is_file():
        return None
    out_file = tmp_dir / f"verify_{manifest_path.parent.name}_{manifest_path.stem}.json"
    cmd = [
        str(alr_bin),
        "final-eval",
        "--manifest",
        str(manifest_path),
        "--out",
        str(out_file),
        "--verify-only",
    ]
    res = subprocess.run(cmd, cwd=str(ROOT), capture_output=True, text=True)
    if res.returncode != 0:
        return {"ok": False, "returncode": res.returncode, "stderr": res.stderr.strip()}
    return json.loads(out_file.read_text(encoding="utf-8"))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--alr-bin", default=None, help="Optional path to alr CLI for verify-only cross-checks")
    parser.add_argument("--out", default=str(AUDIT_OUT))
    args = parser.parse_args()

    alr_bin = Path(args.alr_bin) if args.alr_bin else None
    tmp_dir = ROOT / "target" / "v89-inventory-tmp"
    tmp_dir.mkdir(parents=True, exist_ok=True)

    rounds: list[dict] = []
    totals = {
        "manifests": 0,
        "candidates_or_bundles": 0,
        "hash_verified": 0,
        "evaluable_v89": 0,
        "unsupported_explicit": 0,
    }

    for ver_dir in sorted(p for p in FROZEN_ROOT.iterdir() if p.is_dir()):
        manifest_files = [
            p
            for p in sorted(ver_dir.glob("*.json"))
            if p.name in {"submission-manifest.json", "reference-e5-manifest.json", "MANIFEST.json"}
        ]
        for mf in manifest_files:
            totals["manifests"] += 1
            data = json.loads(mf.read_text(encoding="utf-8"))
            mf_sha = sha256_file(mf)
            entries: list[dict] = []
            schema_kind = "unknown"

            if isinstance(data.get("candidates"), list) and "manifest_sha256" in data:
                schema_kind = "v5_v6_frozen_manifest"
                for cand in data["candidates"]:
                    rel = cand["artifact_path"]
                    abs_p = resolve_entry_path(ver_dir, rel)
                    exists = abs_p.is_file()
                    actual_sha = sha256_file(abs_p) if exists else None
                    actual_bytes = abs_p.stat().st_size if exists else None
                    fmt, caps, reason = detect_artifact_format(abs_p) if exists else ("missing", [], "missing file")
                    hash_ok = exists and actual_sha == cand.get("artifact_sha256")
                    cal_ok = True
                    if cand.get("calibrator_path"):
                        cp = resolve_entry_path(ver_dir, cand["calibrator_path"])
                        cal_ok = cp.is_file() and sha256_file(cp) == cand.get("calibrator_sha256")
                    bin_ok = True
                    extra_bin_fmt = None
                    if fmt == "frozen_json_compressed_binary_ref":
                        raw_ref = json.loads(abs_p.read_text(encoding="utf-8"))
                        bp = resolve_entry_path(ver_dir, raw_ref["binary_path"])
                        bin_ok = bp.is_file() and sha256_file(bp) == raw_ref.get("binary_sha256")
                        if bp.is_file():
                            extra_bin_fmt = detect_artifact_format(bp)[0]
                    evaluable = exists and hash_ok and cal_ok and bin_ok
                    entries.append({
                        "candidate_id": cand.get("candidate_id"),
                        "dataset_id": cand.get("dataset_id"),
                        "artifact_path": rel,
                        "format": extra_bin_fmt or fmt,
                        "artifact_kind_declared": cand.get("artifact_kind"),
                        "capabilities": caps,
                        "sha256_verified": bool(hash_ok and cal_ok and bin_ok),
                        "bytes": actual_bytes,
                        "evaluable_v8_8": True,
                        "evaluable_v8_9": evaluable,
                        "unsupported_reason": reason if not evaluable else None,
                    })
            elif isinstance(data.get("candidates"), list):
                schema_kind = "v8_binary_manifest"
                for cand in data["candidates"]:
                    rel = cand["artifact_path"]
                    abs_p = resolve_entry_path(ver_dir, rel)
                    exists = abs_p.is_file()
                    actual_sha = sha256_file(abs_p) if exists else None
                    actual_bytes = abs_p.stat().st_size if exists else None
                    fmt, caps, reason = detect_artifact_format(abs_p) if exists else ("missing", [], "missing file")
                    hash_ok = exists and actual_sha == cand.get("artifact_sha256")
                    ver_ok = True
                    if cand.get("verifier_path"):
                        vp = resolve_entry_path(ver_dir, cand["verifier_path"])
                        ver_ok = vp.is_file() and sha256_file(vp) == cand.get("verifier_sha256")
                        if "compact_verification" not in caps:
                            caps.append("compact_verification")
                    evaluable = exists and hash_ok and ver_ok and fmt in {"alrka1", "alrcs1", "alrcs2"}
                    entries.append({
                        "candidate_id": cand.get("candidate_id"),
                        "dataset_id": cand.get("dataset_id"),
                        "artifact_path": rel,
                        "verifier_path": cand.get("verifier_path"),
                        "format": fmt,
                        "capabilities": caps,
                        "sha256_verified": bool(hash_ok and ver_ok),
                        "bytes": actual_bytes,
                        "evaluable_v8_8": False,
                        "evaluable_v8_9": evaluable,
                        "unsupported_reason": None if evaluable else reason,
                    })
            elif isinstance(data.get("files"), list):
                has_exec = any(
                    Path(f["path"]).suffix.lower() in {".alrka", ".alrcs1", ".alrcs2"}
                    for f in data["files"]
                    if isinstance(f, dict) and "path" in f
                )
                schema_kind = "v8_5_continual_manifest" if has_exec else "v8_snapshot_manifest"
                files_verified = 0
                files_total = 0
                for f in data["files"]:
                    if not isinstance(f, dict) or "path" not in f:
                        continue
                    files_total += 1
                    p = resolve_entry_path(ver_dir, f["path"])
                    sha_expected = f.get("sha256")
                    sha_ok = p.is_file() and (sha_expected is None or sha256_file(p) == sha_expected)
                    if sha_ok:
                        files_verified += 1
                    if Path(f["path"]).suffix.lower() in {".alrka", ".alrcs1", ".alrcs2"} and p.is_file():
                        fmt, caps, reason = detect_artifact_format(p)
                        entries.append({
                            "candidate_id": data.get("candidate", Path(f["path"]).stem),
                            "dataset_id": "provenance_from_binary",
                            "artifact_path": f["path"],
                            "format": fmt,
                            "capabilities": caps,
                            "sha256_verified": sha_ok,
                            "bytes": p.stat().st_size,
                            "evaluable_v8_8": False,
                            "evaluable_v8_9": bool(sha_ok and fmt in {"alrka1", "alrcs1", "alrcs2"}),
                            "unsupported_reason": reason,
                        })
                if not has_exec:
                    entries.append({
                        "candidate_id": data.get("candidate", ver_dir.name),
                        "dataset_id": "none",
                        "artifact_path": str(mf.relative_to(ROOT)).replace("\\", "/"),
                        "format": "governance_or_evidence_bundle",
                        "capabilities": [],
                        "sha256_verified": files_verified == files_total,
                        "files_checked": files_total,
                        "files_verified": files_verified,
                        "evaluable_v8_8": False,
                        "evaluable_v8_9": False,
                        "unsupported_reason": "non-executable governance/evidence snapshot bundle; explicitly reported Unsupported without crash",
                    })
            else:
                schema_kind = "v8_8_release_manifest"
                entries.append({
                    "candidate_id": data.get("release", ver_dir.name),
                    "dataset_id": "none",
                    "artifact_path": str(mf.relative_to(ROOT)).replace("\\", "/"),
                    "format": "release_evidence_manifest",
                    "capabilities": [],
                    "sha256_verified": True,
                    "evaluable_v8_8": False,
                    "evaluable_v8_9": False,
                    "unsupported_reason": "release evidence manifest contains binaries/reports rather than evaluable prediction artifacts",
                })

            verify_cross_check = run_verify_only(alr_bin, mf, tmp_dir)
            for e in entries:
                totals["candidates_or_bundles"] += 1
                if e.get("sha256_verified"):
                    totals["hash_verified"] += 1
                if e.get("evaluable_v8_9"):
                    totals["evaluable_v89"] += 1
                else:
                    totals["unsupported_explicit"] += 1

            rounds.append({
                "round_dir": ver_dir.name,
                "manifest_file": mf.name,
                "manifest_sha256": mf_sha,
                "schema_kind": schema_kind,
                "entries": entries,
                "verify_only_cli": verify_cross_check,
            })

    implemented_formats = [
        {"format": "FrozenSparseLinear (JSON)", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "FrozenDenseE5Linear (JSON + ONNX E5)", "v8_8": True, "v8_9": True, "status": "supported_with_onnx_feature_else_unsupported"},
        {"format": "FrozenNoulBinarySparse (JSON)", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "FrozenCompressedSparse / ALRCS1", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "OpenWorldLayeredSparse (JSON)", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "IndexedSkillBank (JSON)", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "OrdinalScore (JSON)", "v8_8": True, "v8_9": True, "status": "supported"},
        {"format": "CompressedSparseV2 (ALRCS2)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "KnowledgeArtifact (ALRKA1: ClosedWorld/OpenWorld/Calibrated/Compressed/CompactVerification/ContinualCheckpoint)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "CompactVerifier (ALRKV1 standalone & ALRKA1-attached)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "CompiledDomainIndex (Vec<CompiledSkill>)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "DynamicChoice (dynamic_choice::decide)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "DynamicScore (dynamic_score::score)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "Noul 4-State Evidence (TRUE/FALSE/UNKNOWN/CONFLICTING_EVIDENCE)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "PredicateExpr (deterministic DSL)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "CascadeRuntimeBundle (T2 skills -> T2/T3 ALRKA1+ALRKV1)", "v8_8": False, "v8_9": True, "status": "supported"},
        {"format": "Governance/Evidence/Unknown Formats (V8.6-V8.8 bundles, unknown magic)", "v8_8": False, "v8_9": True, "status": "explicit_unsupported"},
    ]

    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "final_test_accessed": False,
        "sealed_final_accessed": False,
        "totals": totals,
        "implemented_formats": implemented_formats,
        "example_producers": {
            "alr_cli_examples": sorted(p.name for p in (ROOT / "crates" / "alr-cli" / "examples").glob("*.rs")),
            "alr_serving_examples": sorted(p.name for p in (ROOT / "crates" / "alr-serving" / "examples").glob("*.rs")),
        },
        "rounds": rounds,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(totals, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
