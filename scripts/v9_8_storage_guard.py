"""ALR V9.8 Storage Hygiene, Cache Accounting & Build-Target Inspector.

Never deletes frozen models, datasets, source files, or audit evidence.
Optionally cleans only strictly regenerable caches (`__pycache__`, `.pytest_cache`,
empty temporary artifacts) via `--clean-regenerable`, and writes
`data/audit/v9/v9.8-storage-efficiency.json`.
"""

import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def dir_size_bytes(path: Path) -> tuple[int, int]:
    total = 0
    files = 0
    if not path.exists():
        return 0, 0
    for dirpath, _, filenames in os.walk(path):
        for fn in filenames:
            fp = Path(dirpath) / fn
            try:
                st = fp.lstat()
                total += int(st.st_size)
                files += 1
            except OSError:
                pass
    return total, files


def clean_regenerable(root: Path) -> dict:
    removed_bytes = 0
    removed_items = 0
    for pattern in ("__pycache__", ".pytest_cache"):
        for p in root.rglob(pattern):
            if ".venv" in p.parts or "target" in p.parts:
                continue
            if p.is_dir():
                b, _ = dir_size_bytes(p)
                shutil.rmtree(p, ignore_errors=True)
                removed_bytes += b
                removed_items += 1
    for p in root.glob("tmp_*"):
        if p.is_file():
            removed_bytes += p.stat().st_size
            p.unlink(missing_ok=True)
            removed_items += 1
    return {"removed_bytes": removed_bytes, "removed_items": removed_items}


def git_head() -> str:
    p = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=False)
    return p.stdout.strip() if p.returncode == 0 else "unknown"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--clean-regenerable", action="store_true")
    parser.add_argument("--out", default="data/audit/v9/v9.8-storage-efficiency.json")
    args = parser.parse_args()

    cleanup_res = clean_regenerable(ROOT) if args.clean_regenerable else {"removed_bytes": 0, "removed_items": 0}
    usage = shutil.disk_usage(ROOT)

    tracked_dirs = {
        "target_debug": ROOT / "target" / "debug",
        "target_release": ROOT / "target" / "release",
        "target_minimal_release": ROOT / "target" / "minimal-release",
        "data_cache": ROOT / "data" / "cache",
        "data_models": ROOT / "data" / "models",
        "models_frozen": ROOT / "models" / "frozen",
        "data_audit_v9": ROOT / "data" / "audit" / "v9",
        "data_datasets": ROOT / "data" / "datasets",
    }

    breakdown = {}
    for key, p in tracked_dirs.items():
        b, fcnt = dir_size_bytes(p)
        breakdown[key] = {
            "exists": p.exists(),
            "bytes": b,
            "mib": round(b / (1024 * 1024), 2),
            "files": fcnt,
        }

    total_target_b, target_files = dir_size_bytes(ROOT / "target")
    report = {
        "schema": 1,
        "iteration": "v9.8",
        "source_commit": git_head(),
        "volume": {
            "total_gib": round(usage.total / (1024 ** 3), 2),
            "used_gib": round(usage.used / (1024 ** 3), 2),
            "free_gib": round(usage.free / (1024 ** 3), 2),
        },
        "target_total": {
            "bytes": total_target_b,
            "gib": round(total_target_b / (1024 ** 3), 3),
            "files": target_files,
        },
        "breakdown": breakdown,
        "regenerable_cleanup": cleanup_res,
        "policy": {
            "separate_target_profiles": ["target/debug", "target/release", "target/minimal-release"],
            "preserves_frozen_models_and_audit": True,
            "storage_guard_healthy": usage.free > 20 * (1024 ** 3),
        },
    }
    out_path = ROOT / args.out
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
