#!/usr/bin/env python3
"""
Deterministic, transparent GitHub release metadata & release-notes generator.

Computes:
- Semantic tag name:
  * Tagged pushes (`refs/tags/v*`): exact tag name.
  * Automatic `main` builds / manual dispatch: `v<pkg_version>-dev.<run_number>.<short_sha>`.
- Pre-release classification:
  * Forced `prerelease = true` whenever tag has a pre-release suffix (`-dev`, `-rc`, `-alpha`, `-beta`, `-exp`),
    OR `force_channel == "prerelease"`, OR when the frozen candidate promotion verdict is not promoted.
- Release notes disclosing CPU-only runtime proof, minimal ONNX-free binaries, SBOMs,
  checksum verification, and experimental qualification status when applicable.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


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


def inspect_qualification_status() -> tuple[str, bool, str]:
    """Inspect latest frozen verdict JSON to disclose production promotion status honestly."""
    candidates = [
        ROOT / "data" / "audit" / "v9" / "v9.8-promotion-verdict.json",
        ROOT / "data" / "audit" / "v9" / "v9.7-promotion-verdict.json",
        ROOT / "data" / "audit" / "v9" / "v9.6-promotion-verdict.json",
    ]
    for path in candidates:
        if path.exists():
            try:
                data = json.loads(path.read_text(encoding="utf-8"))
                verdict = str(data.get("verdict") or data.get("status") or "experimental")
                promoted = bool(data.get("promoted", False)) or verdict.lower() in {"promoted", "production_promoted"}
                return verdict, promoted, path.relative_to(ROOT).as_posix()
            except Exception:
                pass
    return "experimental_unverified", False, "none"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--event-name", default=os.environ.get("GITHUB_EVENT_NAME", "push"))
    parser.add_argument("--ref", default=os.environ.get("GITHUB_REF", "refs/heads/main"))
    parser.add_argument("--ref-name", default=os.environ.get("GITHUB_REF_NAME", "main"))
    parser.add_argument("--sha", default=os.environ.get("GITHUB_SHA", ""))
    parser.add_argument("--run-number", default=os.environ.get("GITHUB_RUN_NUMBER", "1"))
    parser.add_argument("--channel", default=os.environ.get("RELEASE_CHANNEL", "auto"))
    parser.add_argument("--tag-override", default=os.environ.get("TAG_OVERRIDE", ""))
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

    verdict, promoted, verdict_src = inspect_qualification_status()
    has_prerelease_suffix = "-" in tag
    if args.channel == "prerelease":
        prerelease = True
    elif args.channel == "stable" and promoted and not has_prerelease_suffix:
        prerelease = False
    else:
        prerelease = has_prerelease_suffix or not promoted

    status_badge = "Promoted Production Release" if not prerelease else "Automated Pre-Release (Experimental Qualification)"
    notes = f"""# ALR `{tag}` — {status_badge}

- **Commit**: `{args.sha or 'local'}` (`{args.ref_name}`)
- **Production Runtime Policy**: **100% pure-Rust CPU-only** (`0` GPU, CUDA, ROCm, DirectML, PyTorch, or graphics dependencies).
- **Minimal Binaries (`*-minimal`)**: Compiled with `--no-default-features` (**0 ONNX Runtime / tokenizer / ndarray dependencies**).
- **Qualification Verdict**: `{verdict}` (`promoted={str(promoted).lower()}`, source: `{verdict_src}`).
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
        "verdict_source": verdict_src,
        "notes_file": str(notes_path),
    }
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as fh:
            fh.write(f"tag={tag}\n")
            fh.write(f"prerelease={'true' if prerelease else 'false'}\n")
            fh.write(f"pkg_version={pkg_ver}\n")
            fh.write(f"verdict={verdict}\n")
            fh.write(f"notes_file={notes_path.as_posix()}\n")

    print(json.dumps(payload, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
