"""Capture repeated synthetic model-free Decisions benchmarks; no qualification credit."""
import argparse
import hashlib
import json
import math
import statistics
import subprocess
from pathlib import Path

EXPECTED = {
    "direct_true": "TRUE", "direct_false": "FALSE",
    "joint_entailment": "TRUE", "joint_inconsistency": "UNKNOWN",
    "ambiguous": "UNKNOWN", "mixed_context": "TRUE",
}
METRICS = ("p50_us", "p95_us", "p99_us")
ROUNDS = 3
SAMPLES = 1000


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def strict_json(raw):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, "Duplicate JSON key")
            result[key] = value
        return result

    def invalid(value):
        raise ValueError(f"Invalid JSON constant: {value}")

    return json.loads(raw, object_pairs_hook=unique, parse_constant=invalid)


def validate(raw):
    report = strict_json(raw)
    for key, expected in {"synthetic_only": True, "model_free": True,
                          "profile": "fast", "debug_assertions": False,
                          "warmup_per_case": 50, "action_authorized": False}.items():
        value = report.get(key)
        require(type(value) is type(expected) and value == expected, f"Invalid {key}")
    rows = report["cases"]
    require(len(rows) == len(EXPECTED), "Unexpected case count")
    result = {}
    for row in rows:
        name = row["case"]
        require(name in EXPECTED and name not in result, "Unexpected or repeated case")
        require(row["expected"] == EXPECTED[name], "Gold state mismatch")
        require(all(type(row[k]) is int and row[k] == SAMPLES for k in ("correct", "samples")),
                "Incomplete or incorrect predictions")
        times = [row[k] for k in METRICS]
        require(all(type(t) in (int, float) and math.isfinite(t) and t > 0 for t in times),
                "Invalid timing")
        require(times == sorted(times), "Nonmonotonic percentiles")
        result[name] = row
    return result


def summarize(captures):
    require(len(captures) == ROUNDS, "Unexpected round count")
    runs = [validate(raw) for raw in captures]
    return {name: {**{k: statistics.median(run[name][k] for run in runs) for k in METRICS},
                   "correct": ROUNDS * SAMPLES, "samples": ROUNDS * SAMPLES}
            for name in EXPECTED}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    require(not args.output.exists(), "Output already exists")
    pin = digest(binary)
    captures = []
    for _ in range(ROUNDS):
        require(digest(binary) == pin, "Executable changed before run")
        raw = subprocess.check_output([str(binary)], timeout=120)
        validate(raw)
        require(digest(binary) == pin, "Executable changed during run")
        captures.append(raw)
    report = {"schema": 1, "development_only": True, "formal_qualification": False,
              "promotion_eligible": False, "compiled_source_verified": False,
              "binary_sha256": pin, "binary_bytes": binary.stat().st_size,
              "capture_script_sha256": digest(Path(__file__)), "rounds": ROUNDS,
              "runs": [strict_json(raw) for raw in captures], "medians": summarize(captures),
              "limitations": ["Six synthetic Noul fixtures, repeated warm sequential requests; no model or transport.",
                              "No compiled-source attestation, independent accuracy test, or JEV comparison."]}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(report, output, indent=2, allow_nan=False)
        output.write("\n")
    print(json.dumps({"binary_sha256": pin, "medians": report["medians"]}, indent=2))


if __name__ == "__main__":
    main()
