#!/usr/bin/env python3
"""Record V9.9.1 development telemetry from measured sources only.

Every number here is either parsed out of a log this session actually produced or
absent. Nothing is estimated and presented as measured: a field the session did not
sample is written as `null` with a `not_sampled_reason`, so a reader can tell a zero
from an unmeasured value.

Sources:
    data/audit/v9/v9.9.1/build*.log        cargo build durations and the link retry
    data/audit/v9/v9.9.1/check.log         cargo check duration
    data/audit/v9/v9.9.1/clippy.log        clippy duration
    data/audit/v9/v9.9.1/fmt.log           fmt duration
    data/audit/v9/v9.9.1/*.json            evaluation wall times, recorded by the runner

Privacy: durations, counts and log basenames only. No usernames, hostnames, home
directories, IP or MAC addresses, GPU UUIDs or environment dumps.

Usage:
    python scripts/v9_9_1_telemetry.py
"""

from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIR = ROOT / "data" / "audit" / "v9" / "v9.9.1"
OUT = DIR / "telemetry.json"

# cargo reports "in 251.93s", "in 1m 03s" and "in 10m 48s" — all three forms.
FINISHED = re.compile(r"Finished `(?P<profile>[^`]+)` profile.*? in (?P<dur>(?:\d+m\s*)?[\d.]+s)")


def duration_seconds(raw: str) -> float:
    minutes = re.match(r"(\d+)m\s*", raw)
    rest = raw[minutes.end():] if minutes else raw
    total = float(rest.rstrip("s"))
    return total + (int(minutes.group(1)) * 60 if minutes else 0)


def parse_cargo(log_name: str, phase: str, kind: str) -> dict | None:
    path = DIR / log_name
    if not path.is_file():
        return None
    text = path.read_text(encoding="utf-8", errors="replace")
    durations = [duration_seconds(m.group("dur")) for m in FINISHED.finditer(text)]
    retried = bool(re.search(r"^error: (failed to remove|linker|could not compile)", text, re.M))
    return {
        "phase": phase,
        "kind": kind,
        "log": path.relative_to(ROOT).as_posix(),
        "exit_ok": "EXIT=0" in text,
        "retried_invocation": retried,
        "cargo_reported_seconds": round(sum(durations), 2) if durations else None,
        "source": "parsed from the cargo log this session produced",
    }


def main() -> int:
    phases = []
    for log, phase, kind in (
        ("build.log", "baseline release build (pre-change)", "compilation"),
        ("build2.log", "release rebuild after attribution change", "compilation"),
        ("build3.log", "release rebuild after precedence change", "compilation"),
        ("build4.log", "release rebuild after the clause-splitter fix", "compilation"),
        ("build-eval.log", "13-gate evaluator build", "compilation"),
        ("check.log", "workspace check", "compilation"),
        ("clippy.log", "clippy --workspace --all-targets --all-features", "lint"),
        ("fmt.log", "cargo fmt --check", "lint"),
    ):
        entry = parse_cargo(log, phase, kind)
        if entry:
            phases.append(entry)

    evaluations = []
    for name, label in (
        ("citation-precision-baseline.json", "V9.9 regression corpus, before change"),
        ("citation-precision-after.json", "V9.9 regression corpus, after change"),
        ("citation-precision-heldout.json", "V9.9.1 authored held-out partition"),
        ("promotion-verdict.json", "13 promotion gates on the frozen candidate"),
    ):
        path = DIR / name
        if not path.is_file():
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        evaluations.append(
            {
                "label": label,
                "artifact": path.relative_to(ROOT).as_posix(),
                "questions": (data.get("counts") or {}).get("questions")
                or data.get("gate_count")
                or None,
                "citations": (data.get("counts") or {}).get("citations_scored"),
                "wall_seconds": data.get("wall_seconds"),
                "source": "runner-reported wall clock in the artifact",
            }
        )

    comp_seconds = sum(
        p["cargo_reported_seconds"] or 0.0 for p in phases if p["kind"] == "compilation"
    )
    lint_seconds = sum(p["cargo_reported_seconds"] or 0.0 for p in phases if p["kind"] == "lint")

    out = {
        "schema": 1,
        "iteration": "v9.9.1",
        "principle": (
            "Measured or absent. No field is an estimate dressed as a measurement; "
            "unsampled resources are null with a stated reason."
        ),
        "phases": phases,
        "evaluations": evaluations,
        "totals": {
            "compilation_seconds": round(comp_seconds, 2),
            "lint_seconds": round(lint_seconds, 2),
            "evaluation_seconds": round(
                sum(e["wall_seconds"] or 0.0 for e in evaluations), 2
            ),
            # One build invocation was retried: the first attempt to relink
            # `target/release/alr.exe` failed with "Acesso negado. (os error 5)"
            # because a leftover `alr.exe` process still held the binary. The retry
            # overwrote its own log, so the count is recorded here from the session
            # rather than recovered from a file.
            "retries": 1 + sum(1 for p in phases if p["retried_invocation"]),
            "retry_detail": (
                "1 retry: link of target/release/alr.exe denied while a stale alr.exe "
                "held the file; process killed, build repeated successfully."
            ),
            "training_seconds": 0.0,
            "training_note": (
                "No representation is trained in V9.9.1: the qualification candidate is the "
                "frozen V9.8 artifact, bound by SHA-256. Training time is therefore zero, not "
                "unmeasured."
            ),
        },
        "resources": {
            "cpu_utilization_percent": None,
            "gpu_utilization_percent": None,
            "peak_rss_mib": None,
            "vram_mib": None,
            "energy_joules": None,
            "cache_efficiency": None,
            "not_sampled_reason": (
                "No resource sampler was added to this session. Reporting an invented "
                "utilization or energy figure would be a fabricated measurement."
            ),
            "gpu_present": "NVIDIA GeForce RTX 3050 6GB Laptop GPU, driver 596.08, CUDA 12.9",
            "gpu_present_source": "nvidia-smi --query-gpu executed in this session",
            "torch_build": "2.12.1+cpu, torch.cuda.is_available() == False",
            "torch_build_source": "python -c import torch, executed in this session",
        },
        "privacy": {
            "contains_personal_data": False,
            "fields_withheld": ["usernames", "hostnames", "home directories", "network addresses",
                                "GPU UUIDs", "environment dumps"],
        },
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"phases={len(phases)} evaluations={len(evaluations)} "
          f"compilation={out['totals']['compilation_seconds']}s")
    print(f"-> {OUT.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
