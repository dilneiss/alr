#!/usr/bin/env python3
"""Verify every frozen submission manifest read-only, across manifest schemas.

Historical manifests are not uniform:

* v5/v6/v9.x use a `candidates` array with ``*_path`` / ``*_sha256`` pairs;
* v8.5/v8.6 use a legacy ``files`` array whose paths are repository-root relative;
* v8.7 stores Windows separators (``models\\frozen\\v8.7\\...``) - they must be
  normalized to ``/`` before resolution (AGENTS.md §3.8);
* several artifacts live in ``.gitignore``d directories (``models/frozen/*/candidates/``),
  so absence on a clean checkout is expected and is reported separately from a
  genuine loss.

The script never writes to a frozen directory. Output:

    data/audit/v9/v9.9-frozen-candidates.json
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "audit" / "v9" / "v9.9-frozen-candidates.json"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def normalize(rel: str) -> str:
    return rel.replace("\\", "/").lstrip("./")


def resolve(base: Path, rel: str) -> tuple[Path, str]:
    """Try manifest-relative first, then repository-root relative (legacy v8.x)."""
    norm = normalize(rel)
    for candidate, where in ((base / norm, "manifest_relative"), (ROOT / norm, "repo_root_relative")):
        if candidate.is_file():
            return candidate, where
    return base / norm, "unresolved"


def is_gitignored(path: Path) -> bool:
    try:
        proc = subprocess.run(
            ["git", "check-ignore", "-q", str(path.relative_to(ROOT).as_posix())],
            cwd=str(ROOT),
        )
        return proc.returncode == 0
    except Exception:
        return False


def collect_refs(doc: dict) -> list[tuple[str, str | None]]:
    refs: list[tuple[str, str | None]] = []
    for cand in doc.get("candidates") or []:
        for key in ("artifact_path", "calibrator_path", "teacher_artifact_path"):
            rel = cand.get(key)
            if rel:
                refs.append((rel, cand.get(key.replace("_path", "_sha256"))))
    for entry in doc.get("files") or []:
        if isinstance(entry, dict):
            refs.append((entry.get("path"), entry.get("sha256")))
        elif isinstance(entry, str):
            refs.append((entry, None))
    active = doc.get("active_artifact")
    if isinstance(active, dict) and active.get("path"):
        refs.append((active["path"], active.get("sha256")))
    return refs


def main() -> int:
    manifests = sorted(ROOT.glob("models/frozen/*/submission-manifest.json"))
    out = {
        "schema": 1,
        "iteration": "v9.9",
        "check": "frozen_candidates_read_only_integrity",
        "method": (
            "recompute sha256 of every artifact referenced by models/frozen/*/submission-manifest.json, "
            "normalizing legacy Windows separators and legacy repo-root-relative paths"
        ),
        "releases": [],
        "summary": {
            "manifests": 0,
            "refs": 0,
            "verified": 0,
            "drift": 0,
            "missing_gitignored": 0,
            "missing_absent": 0,
        },
    }
    for mf in manifests:
        try:
            doc = json.loads(mf.read_text(encoding="utf-8"))
        except Exception as exc:  # noqa: BLE001 - reported, not swallowed
            out["releases"].append(
                {"release": mf.parent.name, "manifest": mf.relative_to(ROOT).as_posix(), "error": str(exc)}
            )
            continue
        base = mf.parent
        rec = {
            "release": mf.parent.name,
            "manifest": mf.relative_to(ROOT).as_posix(),
            "git_revision": doc.get("git_revision")
            or doc.get("git_revision_at_measurement")
            or doc.get("source_revision_at_measurement"),
            "refs": 0,
            "verified": 0,
            "drift": [],
            "missing_gitignored": [],
            "missing_absent": [],
            "unchecked_without_recorded_hash": [],
        }
        for rel, expected in collect_refs(doc):
            if not rel:
                continue
            rec["refs"] += 1
            path, where = resolve(base, rel)
            if not path.is_file():
                entry = {"path": normalize(rel), "resolved_via": where}
                (rec["missing_gitignored"] if is_gitignored(path) else rec["missing_absent"]).append(entry)
                continue
            actual = sha256_file(path)
            if not expected:
                rec["unchecked_without_recorded_hash"].append(normalize(rel))
                continue
            if actual != expected:
                rec["drift"].append({"path": normalize(rel), "recorded": expected, "actual": actual})
            else:
                rec["verified"] += 1
        out["releases"].append(rec)
        s = out["summary"]
        s["manifests"] += 1
        s["refs"] += rec["refs"]
        s["verified"] += rec["verified"]
        s["drift"] += len(rec["drift"])
        s["missing_gitignored"] += len(rec["missing_gitignored"])
        s["missing_absent"] += len(rec["missing_absent"])

    out["summary"]["clean"] = (
        out["summary"]["drift"] == 0 and out["summary"]["missing_absent"] == 0
    )
    OUT.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(json.dumps(out["summary"], indent=2))
    for rec in out["releases"]:
        if rec.get("drift") or rec.get("missing_absent"):
            print(
                f"  {rec['release']}: drift={len(rec.get('drift') or [])} "
                f"absent={len(rec.get('missing_absent') or [])} "
                f"gitignored={len(rec.get('missing_gitignored') or [])}"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
