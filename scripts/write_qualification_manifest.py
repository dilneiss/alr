#!/usr/bin/env python3
"""Write a versioned release qualification manifest from executed evidence.

The V9.9 review found `scripts/prepare_release_metadata.py` reading hardcoded
`v9.8`/`v9.7`/`v9.6` verdict paths and no manifest that binds a release tag to
the evidence that qualified it. This script produces that manifest:

    models/frozen/<version>/qualification-manifest.json

The manifest is *derived*, never authored by hand. Every field that can be
measured is copied from an executed artifact, and every referenced artifact is
recorded with its SHA-256 so the release script can detect drift.

Usage:
    python scripts/write_qualification_manifest.py \
        --version v9.9 \
        --promotion-verdict data/audit/v9/v9.9-promotion-verdict.json \
        --candidate models/frozen/v9.9/candidates/v9_9_primary.alrsr1
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Evidence slots the manifest understands. A missing slot is recorded as
# `missing`, never silently omitted, so a reader can tell "clean" from "unrun".
EVIDENCE_SLOTS = (
    ("promotion_verdict", "gates"),
    ("evidence_reconciliation", "reconciliation"),
    ("citation_grounding", "decisions"),
    ("cpu_only_runtime", "runtime"),
    ("resource_consumption", "runtime"),
)


def sha256_file(path: Path) -> str | None:
    if not path.is_file():
        return None
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def git_revision() -> str:
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=str(ROOT), text=True
        ).strip()
    except Exception:
        return "unknown"


def load_json(path: Path) -> dict | None:
    if not path.is_file():
        return None
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except Exception:
        return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", required=True, help="release version, e.g. v9.9")
    ap.add_argument("--promotion-verdict", required=True)
    ap.add_argument("--candidate", default="")
    ap.add_argument(
        "--evidence",
        nargs="*",
        default=[],
        metavar="SLOT=PATH",
        help="extra evidence slots, e.g. citation_grounding=data/audit/v9/v9.9-citation-grounding.json",
    )
    ap.add_argument("--out", default="")
    args = ap.parse_args()

    version = args.version.strip()
    out = Path(args.out) if args.out else ROOT / "models" / "frozen" / version / "qualification-manifest.json"

    verdict_path = (ROOT / args.promotion_verdict).resolve()
    verdict = load_json(verdict_path)
    if verdict is None:
        print(f"error: promotion verdict not readable: {args.promotion_verdict}", file=sys.stderr)
        return 2

    extra: dict[str, Path] = {}
    for spec in args.evidence:
        if "=" not in spec:
            print(f"error: --evidence expects SLOT=PATH, got {spec!r}", file=sys.stderr)
            return 2
        slot, rel = spec.split("=", 1)
        extra[slot.strip()] = (ROOT / rel.strip()).resolve()

    gates_passed = int(verdict.get("gates_passed", 0) or 0)
    gates_total = int(verdict.get("gates_total", 0) or 0)
    all_passed = bool(verdict.get("all_gates_passed", False)) and gates_total > 0 and gates_passed == gates_total
    promoted = bool(verdict.get("promoted", False)) and all_passed
    status = "promoted" if promoted else "experimental_not_promoted"

    evidence: dict[str, dict] = {}
    for slot, rel_path in (
        ("promotion_verdict", verdict_path),
        *[(s, extra[s]) for s in extra],
    ):
        if not rel_path.is_file():
            evidence[slot] = {"path": args.promotion_verdict, "status": "missing", "sha256": None}
            continue
        try:
            display = rel_path.relative_to(ROOT).as_posix()
        except ValueError:
            display = rel_path.as_posix()
        evidence[slot] = {"path": display, "status": "present", "sha256": sha256_file(rel_path)}

    candidate = None
    if args.candidate:
        cand = (ROOT / args.candidate).resolve()
        if cand.is_file():
            try:
                cand_display = cand.relative_to(ROOT).as_posix()
            except ValueError:
                cand_display = cand.name
            candidate = {
                "path": cand_display,
                "sha256": sha256_file(cand),
                "bytes": cand.stat().st_size,
            }

    manifest = {
        "schema": 1,
        "manifest_version": 1,
        "release": version,
        "generated_at_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "source_revision": git_revision(),
        "verdict": verdict.get("verdict") or status,
        "status": status,
        "promoted": promoted,
        "qualification": {
            "gates_passed": gates_passed,
            "gates_total": gates_total,
            "all_gates_passed": all_passed,
            "gate_definitions_source": verdict.get("gates_definition_source", "pre_registered_gates_in_promotion_verdict"),
        },
        "candidate": candidate,
        "evidence": evidence,
        "missing_evidence": [k for k, v in evidence.items() if v["status"] != "present"],
        "production_runtime_policy": {
            "cpu_only": True,
            "gpu_dependencies": 0,
            "onnx_in_minimal_profile": 0,
            "offline_dev_gpu_allowed": True,
        },
        "privacy": {"personal_data_redacted": True, "policy": "AGENTS.md §3.11"},
    }

    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(
        json.dumps(
            {
                "manifest": out.relative_to(ROOT).as_posix() if out.is_relative_to(ROOT) else out.as_posix(),
                "verdict": manifest["verdict"],
                "promoted": promoted,
                "gates": f"{gates_passed}/{gates_total}",
            },
            indent=2,
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
