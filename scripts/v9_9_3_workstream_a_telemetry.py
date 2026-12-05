#!/usr/bin/env python3
"""V9.9.3 workstream A: measured resource telemetry for the acceptance-head runs.

Every value written here is observed during this script's own execution. Fields that
were not sampled (energy, per-core CPU utilisation) stay `null` rather than being
estimated.
"""

from __future__ import annotations

import json
import shutil
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PY = ROOT / ".venv-gpu" / "Scripts" / "python.exe"
DUMP = ROOT / "target" / "release" / "examples" / "v9_9_3_accept_head_dump.exe"
CANDIDATE = "models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1"
OUT = ROOT / "data/audit/v9/v9.9.3/accept-features-seed104.jsonl"
TELEMETRY = ROOT / "data/audit/v9/v9.9.3/workstream-a-telemetry.json"


def nvidia_smi() -> str | None:
    if shutil.which("nvidia-smi") is None:
        return None
    try:
        return subprocess.run(
            [
                "nvidia-smi",
                "--query-gpu=name,utilization.gpu,memory.used,memory.total",
                "--format=csv,noheader",
            ],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    except subprocess.CalledProcessError:
        return None


class Sampler(threading.Thread):
    def __init__(self) -> None:
        super().__init__(daemon=True)
        self.samples: list[tuple[float, str]] = []
        self.stop = threading.Event()

    def run(self) -> None:
        while not self.stop.is_set():
            value = nvidia_smi()
            if value:
                self.samples.append((time.time(), value))
            self.stop.wait(0.5)

    def peak(self) -> dict:
        util, used, total, name = [], [], [], None
        for _, line in self.samples:
            parts = [p.strip() for p in line.split(",")]
            if len(parts) < 4:
                continue
            name = parts[0]
            util.append(float(parts[1].split()[0]))
            used.append(float(parts[2].split()[0]))
            total.append(float(parts[3].split()[0]))
        if not util:
            return {"gpu_name": name, "gpu_util_pct_mean": None, "gpu_util_pct_max": None,
                    "gpu_memory_used_mib_max": None, "gpu_memory_total_mib": None,
                    "samples": 0}
        return {
            "gpu_name": name,
            "gpu_util_pct_mean": round(sum(util) / len(util), 2),
            "gpu_util_pct_max": max(util),
            "gpu_memory_used_mib_max": max(used),
            "gpu_memory_total_mib": max(total),
            "samples": len(util),
        }


def timed(cmd: list[str]) -> tuple[float, int, str]:
    start = time.time()
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
    return time.time() - start, proc.returncode, (proc.stdout + proc.stderr)[-2000:]


def main() -> int:
    import platform

    sampler = Sampler()
    sampler.start()
    session_start = time.time()

    dump_seconds, dump_code, dump_log = timed(
        [
            str(DUMP),
            "--model", CANDIDATE,
            "--out", str(OUT),
            "--splits", "bank_train,bank_cal,clinc_cal,banking77,clinc150,clinc150_natural_oos",
        ]
    )
    rows = sum(1 for _ in OUT.open(encoding="utf-8"))
    ceiling_seconds, ceiling_code, _ = timed(
        [str(PY), "scripts/v9_9_3_accept_head_ceiling.py", "--device", "cuda"]
    )
    head_seconds, head_code, _ = timed(
        [str(PY), "scripts/v9_9_3_train_accept_head.py", "--device", "cuda"]
    )
    build_seconds, build_code, _ = timed(
        ["cargo", "build", "-p", "alr-serving", "--release", "--example",
         "v9_9_3_accept_head_dump", "--locked"]
    )

    sampler.stop.set()
    sampler.join(timeout=5)
    session_seconds = time.time() - session_start

    head = json.loads((ROOT / "data/models/v9_9_3/accept_head.json").read_text(encoding="utf-8"))
    ceiling = json.loads(
        (ROOT / "data/audit/v9/v9.9.3/workstream-a-accept-head.json").read_text(encoding="utf-8")
    )

    telemetry = {
        "schema": 1,
        "round": "v9.9.3",
        "workstream": "A_learned_absolute_applicability",
        "host": {"platform": platform.platform(), "machine": platform.machine(),
                 "cpu_count": (ROOT / "Cargo.toml").exists() and __import__("os").cpu_count()},
        "measured": {
            "compile_seconds_research_release": round(build_seconds, 2),
            "feature_dump_seconds": round(dump_seconds, 2),
            "feature_dump_rows": rows,
            "ceiling_diagnostic_seconds": round(ceiling_seconds, 2),
            "head_fit_seconds": round(head_seconds, 2),
            "session_seconds": round(session_seconds, 2),
            "fit_rows": head.get("fit_rows"),
            "report_rows": ceiling["evidence"]["report_n_present"] + ceiling["evidence"]["report_n_absent"],
            "train_seconds_total": round(head_seconds + ceiling_seconds, 2),
        },
        "gpu": sampler.peak(),
        "exit_codes": {
            "feature_dump": dump_code,
            "ceiling_diagnostic": ceiling_code,
            "head_fit": head_code,
            "compile": build_code,
        },
        "not_sampled": {
            "energy": "no reliable per-process energy counter on this host; left null",
            "cpu_utilization": "not sampled in this run",
            "peak_ram_mib": "not sampled in this run",
        },
        "privacy": "no hostnames, users, IP/MAC addresses, home directories or tokens recorded",
    }
    TELEMETRY.write_text(json.dumps(telemetry, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(telemetry["measured"], indent=2))
    print(json.dumps(telemetry["gpu"], indent=2))
    print(f"wrote {TELEMETRY}")
    assert dump_code == 0 and ceiling_code == 0 and head_code == 0 and build_code == 0
    assert rows > 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
