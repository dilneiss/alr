#!/usr/bin/env python3
"""Measure monotonic evidence expansion on exposed development data only.

Annotation coverage is not entailment. Never infer answer retention from
retained source ranges. No new training or external evaluation is performed.
"""
import json
from pathlib import Path

from v9_9_3_relation_round43 import checked, json_bytes, read_jsonl, sha
from v9_9_3_train_evidence_set_round46 import (
    ROUND45, OUT, MANIFEST, rationale_sets, complete_set, merge_ranges,
)

REPORT_SHA = "09e608442f4e07169394f9596c6f9cb9c696040730ebed0aa4b076cf855d2b7e"


def main():
    report = json.loads(checked(OUT/"results.json", REPORT_SHA).read_bytes())
    manifest = json.loads(checked(ROUND45/"document/manifest.json", MANIFEST).read_bytes())
    identity = report["identities"]["dev"]
    rows = read_jsonl(checked(ROUND45/"document/dev.jsonl", identity["inventory_sha256"]))
    captures = read_jsonl(checked(ROUND45/"document-training/dev-capture.jsonl", identity["capture_sha256"]))
    archive = checked(ROUND45/"document/scifact.tar.gz", manifest["sources"]["scifact"]["sha256"])
    alternatives = rationale_sets(rows, archive)
    observations = {key: {r["id"]:r for r in value}
                    for key,value in report["observations"].items()}
    if len(rows) != len(captures) or set(observations["native"]) != {r["id"] for r in rows}:
        raise ValueError("Inventory mismatch")
    results = []
    for r,o in zip(rows,captures,strict=True):
        identifier = r["id"]
        if identifier != o["id"]:
            raise ValueError("Capture row mismatch")
        windows = o["windows"]
        ranking = sorted(range(len(windows)), key=lambda i: (
            -.5*(windows[i]["base"][0]+windows[i]["base"][2]), i))
        native = set(ranking[:3])
        if native != set(observations["native"][identifier]["selected"]):
            raise ValueError("Native ranking mismatch")
        sets = {"native3":native, "native6":set(ranking[:6]), "all_windows":set(ranking)}
        for seed in ("101","104","107"):
            sets["union"+seed] = native | set(observations[seed][identifier]["selected"])
        eligible = o["complete"] and not o["claim_truncated"]
        item = dict(id=identifier, language=r["language"], eligible=eligible, methods={})
        for name,indices in sets.items():
            if not native.issubset(indices):
                raise ValueError("Expansion removed native windows")
            if name != "all_windows" and len(indices) > 6:
                raise ValueError("Evidence budget exceeded")
            ranges = [(windows[i]["start"],windows[i]["end"]) for i in sorted(indices)]
            item["methods"][name] = dict(indices=sorted(indices),
                covered=bool(eligible and complete_set(ranges, alternatives[identifier])),
                unique_bytes=sum(b-a for a,b in merge_ranges(ranges)))
        if item["methods"]["native3"]["covered"] != observations["native"][identifier]["coverage"]:
            raise ValueError("Native coverage mismatch")
        results.append(item)
    metrics = {}
    for method in results[0]["methods"]:
        data = [r["methods"][method] for r in results]
        native = [r["methods"]["native3"] for r in results]
        metrics[method] = dict(n=len(data),coverage=sum(r["covered"] for r in data),
            recovered=sum(a["covered"] and not b["covered"] for a,b in zip(data,native)),
            regressed=sum(b["covered"] and not a["covered"] for a,b in zip(data,native)),
            windows_total=sum(len(r["indices"]) for r in data),
            unique_bytes_total=sum(r["unique_bytes"] for r in data))
        if metrics[method]["regressed"]:
            raise ValueError("Monotonic coverage violated")
        print(method,metrics[method],flush=True)
    result = dict(development_only=True,promotion_eligible=False,
        source_sha256=sha(Path(__file__)),previous_sha256=REPORT_SHA,
        identities=identity,metrics=metrics,observations=results,
        limitations=["Exposed development inventory.",
          "The union preserves source ranges, not semantic correctness.",
          "Native6 is a comparable maximum budget, not an equal average cost.",
          "No relation inference on extended sets or runtime activation."])
    path=OUT/"expansion-results.json"
    with path.open("xb") as f:
        f.write(json_bytes(result)+b"\n")
    print("results",sha(path),flush=True)


if __name__=="__main__":
    main()
