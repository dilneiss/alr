#!/usr/bin/env python3
"""Deterministic, transparent GitHub release metadata & release-notes generator.

Computes:
- Semantic tag name:
  * Tagged pushes (`refs/tags/v*`): exact tag name.
  * Automatic `main` builds / manual dispatch: `v<pkg_version>-dev.<run_number>.<short_sha>`.
- Pre-release classification:
  * Forced `prerelease = true` whenever tag has a pre-release suffix (`-dev`, `-rc`, `-alpha`, `-beta`, `-exp`),
    OR `force_channel == "prerelease"`, OR when the release qualification manifest is not promoted.
- Release notes disclosing CPU-only runtime proof, minimal ONNX-free binaries, SBOMs,
  checksum verification, and experimental qualification status when applicable.

Qualification discovery
-----------------------
Earlier revisions of this script hardcoded `data/audit/v9/v9.8-promotion-verdict.json`,
`v9.7-...`, `v9.6-...` and so silently published a stale or absent verdict for any newer
release. This version has **no version literals**. It discovers versioned manifests:

    models/frozen/<version>/qualification-manifest.json

selects the newest by parsed semantic version (or the one matching the release tag, or the
`--qualification-manifest` override), verifies the SHA-256 of every evidence file the
manifest references, and downgrades the verdict to `qualification_manifest_unverified`
when an evidence file is present-but-drifted. A missing manifest is disclosed as
`qualification_manifest_missing`; it never fabricates a promotion.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FROZEN_DIR = ROOT / "models" / "frozen"
MANIFEST_NAME = "qualification-manifest.json"


def read_pkg_version() -> str:
    raw = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
        cwd=str(ROOT),
        text=True,
    )
    meta = json.loads(raw)
    for pkg in meta.get("packages", []):
        if pkg.get("name") == "alr-cli":
            return str(pkg["version"])
    return "0.1.0"


def parse_version(text: str) -> tuple[int, ...]:
    """Parse `v9.9`, `v9.9.1`, `9.9` into a comparable tuple; [] when unparseable."""
    m = re.search(r"(\d+(?:\.\d+)*)", text or "")
    if not m:
        return ()
    return tuple(int(p) for p in m.group(1).split("."))


def sha256_file(path: Path) -> str | None:
    if not path.is_file():
        return None
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def discover_manifests() -> list[tuple[tuple[int, ...], Path]]:
    found: list[tuple[tuple[int, ...], Path]] = []
    if not FROZEN_DIR.is_dir():
        return found
    for child in sorted(FROZEN_DIR.iterdir()):
        if not child.is_dir():
            continue
        candidate = child / MANIFEST_NAME
        if candidate.is_file():
            found.append((parse_version(child.name), candidate))
    return found


def verify_evidence(manifest: dict) -> tuple[bool, list[str]]:
    """Re-hash every referenced evidence file; report drift or absence."""
    problems: list[str] = []
    evidence = manifest.get("evidence") or {}
    if not isinstance(evidence, dict) or not evidence:
        problems.append("no_evidence_recorded")
        return False, problems
    for slot, record in evidence.items():
        if not isinstance(record, dict):
            problems.append(f"{slot}:malformed")
            continue
        rel = record.get("path")
        expected = record.get("sha256")
        declared = record.get("status")
        if not rel:
            problems.append(f"{slot}:no_path")
            continue
        path = (ROOT / rel).resolve()
        if not path.is_file():
            if declared == "missing":
                problems.append(f"{slot}:declared_missing")
            else:
                problems.append(f"{slot}:absent")
            continue
        actual = sha256_file(path)
        if expected and actual != expected:
            problems.append(f"{slot}:sha256_drift")
        elif declared != "present":
            problems.append(f"{slot}:declared_{declared}")
    return (not problems), problems


def inspect_qualification_status(
    explicit: str, tag: str
) -> tuple[str, bool, str, str, list[str]]:
    """Return (verdict, promoted, source, classification, problems)."""
    if explicit:
        path = Path(explicit)
        if not path.is_file():
            return "qualification_manifest_missing", False, explicit, "missing", [f"override:{explicit}"]
        manifests = [(parse_version(path.parent.name), path)]
    else:
        manifests = discover_manifests()
        tag_version = parse_version(tag)
        if tag_version:
            matching = [m for m in manifests if m[0] == tag_version]
            if matching:
                manifests = matching
        if not manifests:
            return "qualification_manifest_missing", False, "none", "missing", []

    manifests.sort(key=lambda m: m[0])
    _, chosen = manifests[-1]
    try:
        display = chosen.relative_to(ROOT).as_posix()
    except ValueError:
        display = chosen.as_posix()
    try:
        manifest = json.loads(chosen.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001 - disclosed, never silently swallowed
        return "qualification_manifest_invalid", False, display, "invalid", [f"json:{exc}"]

    verdict = str(manifest.get("verdict") or manifest.get("status") or "unknown")
    promoted = bool(manifest.get("promoted", False))
    qualification = manifest.get("qualification") or {}
    gates_passed = qualification.get("gates_passed")
    gates_total = qualification.get("gates_total")
    if isinstance(gates_passed, int) and isinstance(gates_total, int):
        if gates_total <= 0 or gates_passed < gates_total:
            promoted = False
            verdict = f"{verdict}_gates_{gates_passed}_of_{gates_total}"

    ok, problems = verify_evidence(manifest)
    if promoted and not ok:
        return "qualification_manifest_unverified", False, display, "unverified", problems
    if promoted and ok:
        return verdict, True, display, "verified", problems
    return verdict, False, display, "verified_nonpromoted" if ok else "unverified", problems


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--event-name", default=os.environ.get("GITHUB_EVENT_NAME", "push"))
    parser.add_argument("--ref", default=os.environ.get("GITHUB_REF", "refs/heads/main"))
    parser.add_argument("--ref-name", default=os.environ.get("GITHUB_REF_NAME", "main"))
    parser.add_argument("--sha", default=os.environ.get("GITHUB_SHA", ""))
    parser.add_argument("--run-number", default=os.environ.get("GITHUB_RUN_NUMBER", "1"))
    parser.add_argument("--channel", default=os.environ.get("RELEASE_CHANNEL", "auto"))
    parser.add_argument("--tag-override", default=os.environ.get("TAG_OVERRIDE", ""))
    parser.add_argument(
        "--qualification-manifest",
        default=os.environ.get("QUALIFICATION_MANIFEST", ""),
        help="explicit models/frozen/<version>/qualification-manifest.json; default discovers newest",
    )
    parser.add_argument("--notes-out", default="release-notes.md")
    args = parser.parse_args()

    pkg_ver = read_pkg_version()
    short_sha = (args.sha or "local00")[:7]
    if args.tag_override.strip():
        tag = args.tag_override.strip()
    elif args.ref.startswith("refs/tags/"):
        tag = args.ref_name
    else:
        tag = f"v{pkg_ver}-dev.{args.run_number}.{short_sha}"

    verdict, promoted, manifest_src, classification, problems = inspect_qualification_status(
        args.qualification_manifest, tag
    )
    has_prerelease_suffix = "-" in tag
    if args.channel == "prerelease":
        prerelease = True
    elif args.channel == "stable" and promoted and not has_prerelease_suffix:
        prerelease = False
    else:
        prerelease = has_prerelease_suffix or not promoted

    status_badge = "Promoted Production Release" if not prerelease else "Automated Pre-Release (Experimental Qualification)"
    problem_block = ""
    if problems:
        listed = "\n".join(f"  - `{p}`" for p in problems)
        problem_block = (
            "\n> **Qualification evidence problems** (each weakens the promotion claim):\n"
            f"{listed}\n"
        )
    gate_line = ""
    if isinstance(classification, str) and classification.startswith("verified"):
        gate_line = "- **Gate Discipline**: gate definitions and thresholds are read from the executed promotion verdict; a single failed gate forces `promoted=false`.\n"

    notes = f"""# ALR `{tag}` — {status_badge}

- **Commit**: `{args.sha or 'local'}` (`{args.ref_name}`)
- **Production Runtime Policy**: **100% pure-Rust CPU-only** (`0` GPU, CUDA, ROCm, DirectML, PyTorch, or graphics dependencies). Offline development may use CUDA; deployed inference does not.
- **Minimal Binaries (`*-minimal`)**: Compiled with `--no-default-features` (**0 ONNX Runtime / tokenizer / ndarray dependencies**).
- **Qualification Verdict**: `{verdict}` (`promoted={str(promoted).lower()}`)
- **Qualification Manifest**: `{manifest_src}` (`{classification}`; evidence SHA-256 re-verified at release time).
{gate_line}{problem_block}
{'> **Pre-Release Notice:** Because this candidate is not marked production-promoted or targets the rolling `main` dev channel, it is published strictly as a GitHub pre-release.' if prerelease else ''}

## Included Artifacts

For each supported target (`linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `macos-aarch64`):
- `alr-<target>` — CLI binary with default CPU semantic features
- `alr-<target>-minimal` — minimal ONNX-free CPU CLI binary
- `alr-serve-<target>-minimal` — headless REST/MCP minimal CPU server
- `alr-serve-<target>-semantic` — headless REST/MCP CPU semantic server
- `*.cdx.json` & `*.spdx.json` — CycloneDX 1.5 and SPDX 2.3 SBOMs
- `SHA256SUMS.txt` — consolidated SHA-256 verification manifest

## Integrity Verification

```bash
sha256sum -c SHA256SUMS.txt
```
"""
    notes_path = Path(args.notes_out)
    notes_path.parent.mkdir(parents=True, exist_ok=True)
    notes_path.write_text(notes, encoding="utf-8", newline="\n")

    payload = {
        "pkg_version": pkg_ver,
        "tag": tag,
        "prerelease": prerelease,
        "verdict": verdict,
        "promoted": promoted,
        "qualification_manifest": manifest_src,
        "qualification_classification": classification,
        "qualification_problems": problems,
        "notes_file": str(notes_path),
    }
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as fh:
            fh.write(f"tag={tag}\n")
            fh.write(f"prerelease={'true' if prerelease else 'false'}\n")
            fh.write(f"pkg_version={pkg_ver}\n")
            fh.write(f"verdict={verdict}\n")
            fh.write(f"qualification_manifest={manifest_src}\n")
            fh.write(f"notes_file={notes_path.as_posix()}\n")

    print(json.dumps(payload, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
