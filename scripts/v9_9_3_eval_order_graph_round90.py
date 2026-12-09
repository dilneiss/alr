#!/usr/bin/env python3
"""Compare R90 with the byte-identified R89 runtime, without protected gold."""
import argparse
import json
from pathlib import Path

from v9_9_3_compare_event_candidates_round50e import (
    DIR as EVENTS_DIR, MODEL, MODEL_SHA, SUITES as EVENTS,
)
from v9_9_3_eval_composition_round44 import evaluate
from v9_9_3_eval_decisions_research import sha256_file
from v9_9_3_retain_round47_suites_round50 import (
    ROOT, SUITES as STRUCTURED, INVENTORY_HASHES, checked, paired,
)


R89 = ROOT / "target/round89"
R90 = ROOT / "target/round90"
R89_BINARY = R89 / "89a-alr.exe"
R89_SHA = "540fef5a4271c7728a9672c4c822cb8618c7eb60c41fe1a79f4c381f54e4e638"
R89_MANIFEST = "cf3c223df349081881b165d2cd48f80713ade704f82b86c907ae0eacd38a88ab"
R90_INVENTORY = "62e60f2c66e9f52e88f6d7bbf99b20644da63a869adc382ee8a61d7e77670aae"


def write_new(path, data):
    with path.open("x", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, ensure_ascii=False, sort_keys=True)


def summary(rows):
    result = {}
    for kind in ("noul", "choice", "score"):
        items = [r for r in rows if r["primitive"] == kind]
        resolved = [r for r in items if r["status"] == "resolved"]
        conflicts = [r for r in items if r["gold_conflict"]]
        result[kind] = dict(
            n=len(items), correct=sum(r["correct"] for r in items),
            resolved=len(resolved), correct_resolved=sum(r["correct"] for r in resolved),
            conflict_expected=len(conflicts), conflict_detected=sum(r["explicit_conflict"] for r in conflicts),
            false_conflicts=sum(r["explicit_conflict"] and not r["gold_conflict"] for r in items),
            joint_expected=sum(bool(r["expected_joint_premises"]) for r in items),
            joint_correct=sum(bool(r["expected_joint_premises"]) and r["proof_correct"] for r in items),
            polarity_errors=sum(len(r["incorrect_polarity_ids"]) for r in items),
            ungrounded=sum(not r["grounded"] for r in items),
            excluded=sum(len(r["excluded"]) for r in items),
            authorized=sum(r["action_authorized"] for r in items),
        )
    return result


def check_binding(observations, binary_sha):
    if observations["binary_sha256"] != binary_sha or observations["model_sha256"] != MODEL_SHA:
        raise ValueError("Executable/model binding mismatch")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--group", choices=("new", "comparisons", "structured", "events"), default="new")
    args = parser.parse_args()
    if args.baseline == bool(args.candidate):
        parser.error("Specify exactly one of --baseline or --candidate")
    if sha256_file(MODEL) != MODEL_SHA or sha256_file(R89_BINARY) != R89_SHA:
        raise ValueError("Frozen reference mismatch")
    manifest = checked(R89 / "source-89a/manifest.json", R89_MANIFEST)
    new_inventory = R90 / "order-graph.json"
    rows = checked(new_inventory, R90_INVENTORY)
    if args.baseline:
        before = evaluate(rows, R89_BINARY, MODEL)
        check_binding(before, R89_SHA)
        write_new(R90 / "baseline.json", dict(inventory_sha256=R90_INVENTORY, observations=before))
        print("baseline", summary(before["rows"]), flush=True)
        return

    candidate_sha = sha256_file(args.candidate)
    if args.group == "new":
        baseline = json.loads((R90 / "baseline.json").read_bytes())
        if baseline["inventory_sha256"] != R90_INVENTORY:
            raise ValueError("Baseline inventory changed")
        before = baseline["observations"]
        check_binding(before, R89_SHA)
        after = evaluate(rows, args.candidate, MODEL)
        check_binding(after, candidate_sha)
        result = dict(development_only=True, independently_human_reviewed=False,
                      inventory_sha256=R90_INVENTORY, before=before, after=after,
                      baseline_sha256=sha256_file(R90 / "baseline.json"),
                      summary_before=summary(before["rows"]), summary_after=summary(after["rows"]),
                      paired=paired(before["rows"], after["rows"]))
        write_new(R90 / "89a-90a-order-graph.json", result)
        print("new", result["summary_after"], {k: v for k, v in result["paired"].items() if k != "details"}, flush=True)
        return

    if args.group == "comparisons":
        suites = {
            "point": ("target/round87/comparison.json", "6ea0ada715c2f845596654938bbc8d230a88116088906a669927766b95e92ee3", "target/round89/87a-89a-comparison.json", "after"),
            "interval": ("target/round89/interval-comparison.json", "c0dbb94b847168c82b11e80745fada40011a816df6c62a2af486401e68e88e91", "target/round89/87a-89a-interval.json", "after"),
        }
    elif args.group == "structured":
        suites = {name: (path, INVENTORY_HASHES[name], f"target/round89/retention-structured/{name}.json", "candidate")
                  for name, (path, _) in STRUCTURED.items()}
    else:
        suites = {name: ((EVENTS_DIR / path).relative_to(ROOT).as_posix(), digest, f"target/round89/retention-events/{name}.json", "candidate")
                  for name, (path, digest) in EVENTS.items()}
    out = R90 / f"retention-{args.group}"
    out.mkdir(exist_ok=False)
    results = {}
    for name, (path, digest, old_path, key) in suites.items():
        inventory = checked(ROOT / path, digest)
        old_digest = manifest["artifacts"][old_path]["sha256"]
        prior = checked(ROOT / old_path, old_digest)
        if prior["inventory_sha256"] != digest:
            raise ValueError("Retention inventory mismatch")
        before = prior[key]
        check_binding(before, R89_SHA)
        after = evaluate(inventory, args.candidate, MODEL)
        check_binding(after, candidate_sha)
        comparison = paired(before["rows"], after["rows"])
        report = dict(development_only=True, inventory_sha256=digest, prior_report_sha256=old_digest,
                      candidate=after, paired=comparison)
        write_new(out / f"{name}.json", report)
        results[name] = {k: v for k, v in comparison.items() if k != "details"}
        print(name, results[name], flush=True)
    write_new(out / "summary.json", dict(development_only=True, binary_sha256=candidate_sha,
                                        model_sha256=MODEL_SHA, results=results))


if __name__ == "__main__":
    main()
