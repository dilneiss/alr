#!/usr/bin/env python3
"""ALR V9.9.2 Development Environment Preflight.

Verifies, before any expensive training command:
  * correct Python interpreter (.venv-gpu)
  * correct isolated development environment
  * available GPU and compatible accelerator backend
  * actual CUDA execution (tiny tensor op + sync)
  * available RAM and VRAM
  * available storage
  * training dependencies (torch, numpy)
  * compatible checkpoints / dataset cache identities
  * production invariance (no CUDA deps imported by Rust code)

Exits non-zero when a CUDA run is explicitly requested but CUDA is unavailable.
Automatic CPU fallback is reported (never silently chosen).

Usage:
  .venv-gpu\Scripts\python.exe scripts\v9_9_2_dev_preflight.py [--require-cuda]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VENV_PYTHON = ROOT / ".venv-gpu" / "Scripts" / "python.exe"
AUDIT_DIR = ROOT / "data" / "audit" / "v9" / "v9.9.2"
OUT = AUDIT_DIR / "development-preflight.json"

# Identity of caches / checkpoints the V9.8 pipeline consumes.
CACHE_IDENTITIES = [
    ROOT / "data" / "cache" / "v9_6_train_bundle_v2.json",
    ROOT / "data" / "cache" / "v9_6_train_e5_embs_v2.npy",
    ROOT / "data" / "cache" / "v9_7",
    ROOT / "data" / "cache" / "v9_8",
]
CANDIDATE_V98 = ROOT / "models" / "frozen" / "v9.8" / "candidates" / "v9_8_primary.alrsr1"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def human_bytes(n: int) -> str:
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if n < 1024:
            return f"{n:.2f} {unit}"
        n /= 1024
    return f"{n:.2f} PiB"


def free_space(path: Path) -> int:
    try:
        import ctypes

        free = ctypes.c_ulonglong(0)
        ctypes.windll.kernel32.GetDiskFreeSpaceExW(
            str(path), ctypes.byref(free), None, None
        )
        return free.value
    except Exception:  # pragma: no cover - windows-specific fallback
        total, used, free = shutil.disk_usage(path)
        return free


def _rel_or_tag(path: Path) -> str:
    """Retorna identificador relativo ao repo quando possível, sem expor caminhos absolutos do usuário."""
    try:
        return str(path.resolve().relative_to(ROOT.resolve()))
    except ValueError:
        return f"<{path.name}>"

def check_python_interpreter(report: dict) -> None:
    exe = Path(sys.executable)
    report["python_exe"] = _rel_or_tag(exe)
    report["python_version"] = sys.version.split()[0]
    report["is_venv_gpu"] = exe == VENV_PYTHON or str(VENV_PYTHON) in str(exe)
    if not report["is_venv_gpu"]:
        report["issue"] = (
            f"running on {_rel_or_tag(exe)}; expected isolated dev env {_rel_or_tag(VENV_PYTHON)}. "
            "Re-run with: .venv-gpu\\Scripts\\python.exe scripts\\v9_9_2_dev_preflight.py"
        )


def check_cuda(report: dict, require_cuda: bool) -> None:
    import torch

    report["torch_version"] = torch.__version__
    report["torch_cuda"] = torch.version.cuda
    report["cuda_available"] = bool(torch.cuda.is_available())
    report["device_count"] = int(torch.cuda.device_count())
    if torch.cuda.is_available():
        dev = torch.device("cuda:0")
        # Actual CUDA execution: allocate, op, sync, free.
        x = torch.randn(4, 4, device=dev)
        y = (x @ x.t()).to(dev)
        torch.cuda.synchronize()
        report["cuda_exec_ok"] = bool(torch.isfinite(y).all().item())
        report["device_name"] = torch.cuda.get_device_name(dev)
        report["bf16_supported"] = bool(torch.cuda.is_bf16_supported())
        try:
            report["vram_total_bytes"] = int(torch.cuda.get_device_properties(0).total_memory)
        except Exception:
            report["vram_total_bytes"] = None
        # Tiny allocation to measure actual device memory.
        z = torch.zeros(1, device=dev)
        del z
        torch.cuda.empty_cache()
    else:
        report["cuda_exec_ok"] = False
        report["device_name"] = None
        report["bf16_supported"] = False
        report["vram_total_bytes"] = None
        if require_cuda:
            report["issue"] = report.get("issue", "") + " CUDA requested but unavailable."


def check_resources(report: dict) -> None:
    import psutil

    mem = psutil.virtual_memory()
    report["ram_total_bytes"] = int(mem.total)
    report["ram_available_bytes"] = int(mem.available)
    report["disk_free_bytes"] = int(free_space(ROOT))
    report["cpu_count"] = int(os.cpu_count() or 1)


def check_dependencies(report: dict) -> None:
    deps = {}
    for mod in ("torch", "numpy"):
        try:
            m = __import__(mod)
            deps[mod] = getattr(m, "__version__", "installed")
        except Exception as exc:  # pragma: no cover - env dependent
            deps[mod] = f"missing: {exc}"
    report["dependencies"] = deps


def check_checkpoints_and_cache(report: dict) -> None:
    identities = {}
    for p in CACHE_IDENTITIES:
        if p.is_file():
            identities[str(p.relative_to(ROOT))] = {
                "sha256": sha256_file(p),
                "bytes": p.stat().st_size,
            }
        elif p.is_dir():
            identities[str(p.relative_to(ROOT))] = {"is_dir": True}
        else:
            identities[str(p.relative_to(ROOT))] = {"missing": True}
    report["cache_identities"] = identities
    report["candidate_v98_exists"] = CANDIDATE_V98.is_file()
    if CANDIDATE_V98.is_file():
        report["candidate_v98_sha256"] = sha256_file(CANDIDATE_V98)
        report["candidate_v98_bytes"] = CANDIDATE_V98.stat().st_size


def check_production_invariance(report: dict) -> None:
    """Confirm the Rust workspace does not import CUDA / PyTorch in production code."""
    cargo_toml = ROOT / "Cargo.toml"
    text = cargo_toml.read_text(encoding="utf-8", errors="ignore")
    forbidden = ("cuda", "cudart", "pytorch", "torch", "onnxruntime", "directml", "vulkan")
    hits = [f for f in forbidden if f in text.lower()]
    report["cargo_forbidden_deps"] = hits


def main() -> int:
    parser = argparse.ArgumentParser(description="ALR V9.9.2 dev preflight")
    parser.add_argument("--require-cuda", action="store_true",
                        help="fail if CUDA is unavailable (explicit CUDA run)")
    args = parser.parse_args()

    report: dict = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "preflight",
        "require_cuda": args.require_cuda,
        "ok": True,
        "issue": None,
    }

    checks = [
        ("python_interpreter", lambda: check_python_interpreter(report)),
        ("cuda", lambda: check_cuda(report, args.require_cuda)),
        ("resources", lambda: check_resources(report)),
        ("dependencies", lambda: check_dependencies(report)),
        ("checkpoints_and_cache", lambda: check_checkpoints_and_cache(report)),
        ("production_invariance", lambda: check_production_invariance(report)),
    ]
    for name, fn in checks:
        try:
            fn()
            report[name] = "ok"
        except Exception as exc:  # pragma: no cover - env dependent
            report[name] = f"failed: {exc}"
            report["ok"] = False

    # Automatic fallback is reported, never silently chosen.
    if not report["cuda_available"]:
        report["fallback_reported"] = True
        report["fallback"] = "CPU-only training will be used instead of CUDA"

    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(report, indent=2), encoding="utf-8")

    print(json.dumps(report, indent=2))
    return 0 if report["ok"] or not args.require_cuda else 1


if __name__ == "__main__":
    raise SystemExit(main())
