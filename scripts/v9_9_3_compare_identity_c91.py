#!/usr/bin/env python3
"""Compare the exact C90 binary and a source-bound C91 candidate, offline only."""
import argparse
import json
import statistics
import subprocess
from pathlib import Path

from v9_9_3_bench_identity_c90 import BASE, require, sha, validate
from v9_9_3_build_evidence import source_snapshot

MODES = ("f32", "int8")
IDENTITY_KEYS = ("content_identity", "encoder_identity", "output_digests")


def compare_outputs(reference, observed):
    require(all(reference[k] == observed[k] for k in IDENTITY_KEYS),
            "Frozen output or identity changed")


def summarize(baseline, candidate):
    require(len(baseline) == len(candidate) == 3, "Expected three paired runs")
    a = statistics.median(row["encoder_warm_ns_per_call"] for row in baseline)
    b = statistics.median(row["encoder_warm_ns_per_call"] for row in candidate)
    require(a > 0 and b > 0, "Nonpositive encoder latency")
    return {"baseline_encoder_ns": a, "candidate_encoder_ns": b,
            "speedup": a / b, "reduction_fraction": 1 - b / a}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ("baseline", "baseline-report", "candidate", "base", "output"):
        p.add_argument("--" + key, type=Path, required=True)
    a = p.parse_args()
    src = source_snapshot()
    require(not a.output.exists() and sha(a.base) == BASE, "Invalid output or frozen artifact")
    baseline_report_pin = sha(a.baseline_report)
    baseline = json.loads(a.baseline_report.read_text(encoding="utf-8"))
    require(baseline["base_sha256"] == BASE and baseline["development_only"] is True
            and baseline["formal_qualification"] is False
            and baseline["promotion_eligible"] is False, "Invalid C90 reference")
    binaries = {"baseline": a.baseline.resolve(), "candidate": a.candidate.resolve()}
    pins = {k: sha(v) for k, v in binaries.items()}
    sources = {"baseline": baseline["source_snapshot_sha256"], "candidate": src}
    require(pins["baseline"] == baseline["binary_sha256"]
            and pins["baseline"] != pins["candidate"], "Invalid binary binding")
    modes = {}
    for mode in MODES:
        reference = baseline["modes"][mode]["raw"]
        validate(reference, sources["baseline"], mode)
        runs = {k: [] for k in binaries}
        for i in range(3):
            order = ("baseline", "candidate") if i % 2 == 0 else ("candidate", "baseline")
            for key in order:
                raw = json.loads(subprocess.check_output(
                    [str(binaries[key]), str(a.base.resolve()), mode], timeout=120))
                median = validate(raw, sources[key], mode)
                compare_outputs(reference["rows"][0], raw["rows"][0])
                runs[key].append({"raw": raw, "median": median})
        result = summarize(*[[r["median"] for r in runs[k]] for k in ("baseline", "candidate")])
        modes[mode] = {"runs": runs, "comparison": result}
    require(source_snapshot() == src and sha(a.base) == BASE
            and sha(a.baseline_report) == baseline_report_pin
            and all(sha(binaries[k]) == v for k, v in pins.items()), "Inputs changed")
    report = dict(development_only=True, formal_qualification=False, promotion_eligible=False,
                  source_snapshot_sha256=src, base_sha256=BASE,
                  baseline_report_sha256=baseline_report_pin, binary_sha256=pins,
                  binary_sources=sources, modes=modes,
                  limitations=["Three interleaved process pairs per mode, research profile, single host.",
                               "Fixed four authored inputs and exact C90 output hashes, not broad semantic qualification.",
                               "No HTTP latency or production activation measured."])
    with a.output.open("x", encoding="utf-8") as out:
        json.dump(report, out, indent=2, allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
