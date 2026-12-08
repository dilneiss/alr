"""Compare two optimized symbolic Decisions executables in balanced paired rounds."""
import argparse
import json
import statistics
import subprocess
from pathlib import Path

from v9_9_3_symbolic_benchmark_capture import (
    EXPECTED, METRICS, SAMPLES, digest, require, strict_json, validate,
)

ORDERS = (("baseline", "candidate"), ("candidate", "baseline"),
          ("candidate", "baseline"), ("baseline", "candidate"))


def summarize_pairs(rounds):
    require(len(rounds) == len(ORDERS), "Incomplete paired rounds")
    parsed = []
    for row, order in zip(rounds, ORDERS):
        require(row["order"] == list(order), "Unbalanced execution order")
        require(set(row["runs"]) == set(order), "Missing paired result")
        parsed.append({name: validate(json.dumps(row["runs"][name], allow_nan=False))
                       for name in order})
    results = {}
    for case in EXPECTED:
        results[case] = {}
        for metric in METRICS:
            baseline = [row["baseline"][case][metric] for row in parsed]
            candidate = [row["candidate"][case][metric] for row in parsed]
            results[case][metric] = {
                "baseline_median": statistics.median(baseline),
                "candidate_median": statistics.median(candidate),
                "paired_candidate_over_baseline_median": statistics.median(
                    b / a for a, b in zip(baseline, candidate)),
                "candidate_faster_pairs": sum(b < a for a, b in zip(baseline, candidate)),
            }
    return results


def capture(binaries, pins):
    rounds = []
    for order in ORDERS:
        runs = {}
        for name in order:
            require(all(digest(path) == pins[key] for key, path in binaries.items()),
                    "Executable identity changed")
            raw = subprocess.check_output([str(binaries[name])], timeout=120)
            validate(raw)
            require(all(digest(path) == pins[key] for key, path in binaries.items()),
                    "Executable identity changed during run")
            runs[name] = strict_json(raw)
        rounds.append({"order": list(order), "runs": runs})
    return rounds


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline", "candidate", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    binaries = {name: getattr(args, name).resolve(strict=True)
                for name in ("baseline", "candidate")}
    pins = {name: digest(path) for name, path in binaries.items()}
    require(pins["baseline"] != pins["candidate"], "Identical executables; comparison refused")
    require(not args.output.exists(), "Output already exists")
    rounds = capture(binaries, pins)
    summary = summarize_pairs(rounds)
    report = {"schema": 1, "development_only": True, "formal_qualification": False,
              "promotion_eligible": False, "compiled_source_verified": False,
              "binary_sha256": pins, "capture_script_sha256": digest(Path(__file__)),
              "validator_sha256": digest(Path(__file__).with_name("v9_9_3_symbolic_benchmark_capture.py")),
              "exact_predictions": len(ORDERS) * 2 * len(EXPECTED) * SAMPLES,
              "rounds": rounds, "summary": summary,
              "limitations": ["Six authored fixtures; repeated sequential model-free Noul evaluations.",
                              "Process order balanced; host load not isolated; no compiled-source attestation.",
                              "Ratios use paired process percentiles, not pooled per-request samples."]}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(report, output, indent=2, allow_nan=False)
        output.write("\n")
    print(json.dumps({"binary_sha256": pins, "exact_predictions": report["exact_predictions"],
                      "summary": summary}, indent=2))


if __name__ == "__main__":
    main()
