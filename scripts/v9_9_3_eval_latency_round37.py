#!/usr/bin/env python3
"""Interleaved, hash-bound round33/round36 CLI latency diagnostic.

One process at a time, balanced AB/BA pairs, seeded case order, two passes
with opposite within-pair ordering. Prewrite all inputs before measurement.
CLI wall time includes spawn, model load, inference, JSON and process exit.
decisions --help is a startup/exit proxy only, not model-load time. No subtraction
is used to fabricate warm inference. The CLI has no persistent research
request loop; warm inference is unmeasured. No network calls.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from v9_9_3_eval_atomic_possession_round36 import inventory, score_inventory, inventory_digest
from v9_9_3_eval_decisions_research import research_binding, run_scenario, sha256_file, ROOT

EXPECTED = {
    "round33": "61a1b70b066cd9da6575e5abb80fb921a41d330b603fae9e385e34ddb298e2cd",
    "round36": "845f943aab442a9d746e76bc9fee1c5cfb21e32c65b2de71adf1c9f220ec1ea5",
    "candidate": "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8",
    "inventory": "c3edc91390bc053dcbe8e7b989afb27a8e3d95b2798317f2f8298f619b291005",
}
ROLES = ("round33", "round36")


def describe(values: list[float]) -> dict:
    ordered = sorted(values)
    return {
        "n": len(ordered), "min": ordered[0], "p50": statistics.median(ordered),
        "p95_nearest_rank": ordered[math.ceil(.95 * len(ordered)) - 1],
        "max": ordered[-1], "mean": statistics.mean(ordered),
    }


def paired_summary(rows: list[dict]) -> dict:
    a = [r["round33_ms"] for r in rows]
    b = [r["round36_ms"] for r in rows]
    return {
        "round33_ms": describe(a), "round36_ms": describe(b),
        "paired_delta_ms": describe([y - x for x, y in zip(a, b)]),
        "paired_ratio_round36_over_round33": describe([y / x for x, y in zip(a, b)]),
        "round36_faster": sum(y < x for x, y in zip(a, b)),
        "round36_first": sum(r["first"] == "round36" for r in rows),
    }


def startup(binary: Path) -> float:
    t0 = time.perf_counter_ns()
    proc = subprocess.run([str(binary), "decisions", "--help"], cwd=ROOT,
                          capture_output=True, timeout=30, check=True)
    dt = (time.perf_counter_ns() - t0) / 1e6
    if not proc.stdout.strip():
        raise ValueError("Missing CLI help output")
    return dt


def measure(binary: Path, scenario: dict, candidate: Path, expected_sha: str) -> dict:
    result = run_scenario(binary, scenario, candidate)
    if not result["ok"]:
        raise RuntimeError(f"{scenario['id']}: {result.get('error')}")
    response = result["response"]
    bound, reasons = research_binding(response, expected_sha, scenario["questions"])
    if not bound:
        raise ValueError(f"{scenario['id']}: {reasons}")
    answer = response["answers"]["choice"]
    return {"ms": result["dt_ms"], "answer": answer.get("answer"),
            "status": answer.get("status"), "strategy": answer.get("decision_strategy")}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, default=ROOT / "target/round33-control-alr.exe")
    parser.add_argument("--after", type=Path, default=ROOT / "target/round36-control-alr.exe")
    parser.add_argument("--candidate", type=Path, default=ROOT / "models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--passes", type=int, default=2)
    args = parser.parse_args()
    if args.passes < 2 or args.passes % 2:
        parser.error("Use an even number of passes >= 2 for order balance.")
    if args.output.exists():
        parser.error("Refusing to overwrite output.")
    binaries = dict(zip(ROLES, (args.before.resolve(), args.after.resolve())))
    candidate = args.candidate.resolve()
    choice = inventory()
    inventories = {"choice": choice, "score": score_inventory(choice)}
    identities = {role: sha256_file(path) for role, path in binaries.items()}
    identities.update(candidate=sha256_file(candidate), inventory=inventory_digest(inventories))
    if identities != EXPECTED:
        raise ValueError(f"Frozen identity mismatch: {identities}")
    rng = random.Random(37036)
    startup_rows = []
    pairs = []
    warmup = []
    with tempfile.TemporaryDirectory(prefix="alr-round37-latency-") as directory:
        scenarios = []
        for primitive, cases in inventories.items():
            for case in cases:
                sid = f"{primitive}/{case['id']}"
                path = Path(directory) / f"{primitive}_{case['id']}.json"
                path.write_text(json.dumps(case["request"], ensure_ascii=False), encoding="utf-8")
                scenarios.append({"id": sid, "primitive": primitive, "path": path,
                                  "questions": case["request"]["questions"]})
        rng.shuffle(scenarios)
        # Warm OS executable/model file cache for both arms; each timed
        # decision still starts a fresh process. No warmup result is scored.
        for role in ROLES:
            warmup.append({"role": role, **measure(binaries[role], scenarios[0],
                                                    candidate, identities["candidate"])})
        for i in range(12):
            order = ROLES if i % 2 == 0 else ROLES[::-1]
            vals = {role: startup(binaries[role]) for role in order}
            startup_rows.append({"pair": i, "first": order[0],
                                 **{f"{role}_ms": vals[role] for role in ROLES}})
        for p in range(args.passes):
            # Each case has opposite arm ordering on the next pass, with
            # identical input and the same seeded case order.
            for i, scenario in enumerate(scenarios):
                order = ROLES if (i + p) % 2 == 0 else ROLES[::-1]
                vals = {role: measure(binaries[role], scenario, candidate,
                                      identities["candidate"]) for role in order}
                pairs.append({"pass": p, "id": scenario["id"], "primitive": scenario["primitive"],
                              "first": order[0], **{f"{role}_ms": vals[role]["ms"] for role in ROLES},
                              "outcomes": vals})
            print(f"Completed pass {p + 1}/{args.passes}, {len(pairs)} pairs", flush=True)
    if any(sha256_file(path) != identities[role] for role, path in binaries.items()) or \
            sha256_file(candidate) != identities["candidate"]:
        raise ValueError("Runtime or candidate bytes changed during measurement.")
    summaries = {"all": paired_summary(pairs)}
    for primitive in inventories:
        summaries[primitive] = paired_summary([r for r in pairs if r["primitive"] == primitive])
    summaries["by_first"] = {
        role: paired_summary([r for r in pairs if r["first"] == role]) for role in ROLES
    }
    report = {
        "development_only": True, "formal_qualification": False,
        "identities": identities, "script_sha256": sha256_file(Path(__file__)),
        "round36_script_sha256": sha256_file(Path(__file__).with_name(
            "v9_9_3_eval_atomic_possession_round36.py")),
        "passes": args.passes, "random_seed": 37036, "serial": True,
        "warmup_unscored": warmup, "startup_proxy": {
            "method": "CLI decisions --help process wall time; no model load",
            "summary": paired_summary(startup_rows), "pairs": startup_rows,
        },
        "fresh_process_decisions": {"summary": summaries, "pairs": pairs},
        "warm_inference": None,
        "warm_inference_blocker": "Research CLI is single-shot; no persistent request loop or separately timed in-process inference exposed by this measurement.",
    }
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, allow_nan=False)
        stream.write("\n")
    print(json.dumps({"startup_proxy": report["startup_proxy"]["summary"],
                      "fresh_process_decisions": summaries}, indent=2))


if __name__ == "__main__":
    main()

