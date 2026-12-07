#!/usr/bin/env python3
"""C101: raw, source-bound Decisions regression capture, separate CLI producer."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path

from v9_9_2_eval_decisions import load_inventory, load_json, unique_pairs
from v9_9_3_eval_decisions_research import research_binding, score
from v9_9_3_build_evidence import ROOT, sha, source_snapshot

MANIFEST = "data/audit/v9/v9.9-decisions-corpus.json"
GATES = ("D01", "D02", "D03", "D08", "D09")
FROZEN = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def pin(root, path):
    path = path.resolve()
    return {"path": path.relative_to(root.resolve()).as_posix(), "sha256": sha(path)}


def inventory(root):
    path = root / MANIFEST
    items = load_inventory("regression", path, root)
    manifest = load_json(path)
    files = {MANIFEST: sha(path)}
    for entry in manifest["scenarios"]:
        for field in ("request", "gold"):
            p = (root / entry[field]).resolve()
            require(p.is_relative_to(root.resolve()), "invalid corpus path")
            files[entry[field]] = sha(p)
    return items, files


def check_results(items, records, candidate_sha, snapshot, binary, candidate):
    require(isinstance(records, list) and len(items) == len(records), "incomplete scenario results")
    for item, record in zip(items, records):
        sid = item["id"]
        require(isinstance(record, dict) and record.get("scenario_id") == sid and record.get("ok") is True
                and type(record.get("exit_code")) is int and record["exit_code"] == 0,
                f"{sid}: incomplete process")
        require(record.get("argv") == [str(binary.resolve()), "decisions", "--input",
                                      str(item["path"].resolve()), "--research-artifact", str(candidate.resolve())],
                f"{sid}: wrong process command")
        response = record.get("response")
        require(isinstance(response, dict) and response.get("compiled_source_snapshot") == snapshot
                and response.get("research_request_sha256") == sha(item["path"]),
                f"{sid}: compiled source or request mismatch")
        ok, errors = research_binding(response, candidate_sha, item["questions"])
        require(ok, f"{sid}: invalid research binding: {errors}")
        trace = response.get("canonical_probability_trace")
        require(isinstance(trace, dict) and set(trace) == set(item["questions"]),
                f"{sid}: incomplete canonical probability trace")
        for qid, answer in response["answers"].items():
            lists = [answer.get(name, []) for name in ("citations", "contradicting_citations")]
            require(all(isinstance(value, list) and all(isinstance(c, dict) for c in value)
                        for value in lists), f"{sid}/{qid}: invalid citation shape")
            citations = lists[0] + lists[1]
            ids = [c.get("evidence_id") for c in citations]
            require(all(isinstance(i, str) and i in item["evidence"] for i in ids)
                    and len(ids) == len(set(ids)), f"{sid}/{qid}: invalid emitted citation inventory")
    result = score(items, records, candidate_sha)
    require(result["candidate_binding_verified"] is True and not result["failures"]
            and result["questions"] == 240 and all(result["observations"].get(g) for g in GATES),
            "incomplete scored regression")
    return result


def validate_capture(root, report, candidate, binary, snapshot):
    require(isinstance(report, dict) and report.get("schema") == 1 and report.get("stage") == "c101_source_bound_decisions"
            and report.get("development_only") is True and report.get("formal_qualification") is False
            and report.get("promotion_eligible") is False, "invalid capture scope")
    require(report.get("candidate") == pin(root, candidate)
            and report.get("executable") == pin(root, binary)
            and report.get("compiled_source_snapshot") == snapshot
            and report.get("source_snapshot_at_execution") == snapshot, "producer identity mismatch")
    items, files = inventory(root)
    require(report.get("inputs") == files, "Decisions corpus identity mismatch")
    scored = check_results(items, report["records"], report["candidate"]["sha256"], snapshot, binary, candidate)
    require(report.get("regression") == scored, "derived Decisions observations differ from raw output")
    return scored["observations"]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    candidate, binary = a.candidate.resolve(), a.binary.resolve()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    cp, bp = pin(ROOT, candidate), pin(ROOT, binary)
    require(cp["sha256"] == FROZEN, "frozen candidate mismatch")
    items, files = inventory(ROOT)
    records = []
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
    for i, item in enumerate(items):
        argv = [str(binary), "decisions", "--input", str(item["path"].resolve()),
                "--research-artifact", str(candidate)]
        proc = subprocess.run(argv, cwd=ROOT, env=env, capture_output=True,
                              encoding="utf-8", errors="strict", timeout=180)
        require(proc.returncode == 0, f"{item['id']}: {proc.stderr[-800:]}")
        response = json.loads(proc.stdout, object_pairs_hook=unique_pairs,
                              parse_constant=lambda x: (_ for _ in ()).throw(ValueError(x)))
        records.append(dict(scenario_id=item["id"], ok=True, exit_code=proc.returncode,
                            argv=argv, response=response))
        if (i + 1) % 12 == 0:
            print("captured", i + 1, flush=True)
    scored = check_results(items, records, cp["sha256"], snapshot, binary, candidate)
    require(source_snapshot() == snapshot and cp == pin(ROOT, candidate) and bp == pin(ROOT, binary)
            and all(sha(ROOT / f) == h for f, h in files.items()), "inputs changed during capture")
    report = dict(schema=1, stage="c101_source_bound_decisions", development_only=True,
                  formal_qualification=False, promotion_eligible=False, candidate=cp, executable=bp,
                  compiled_source_snapshot=snapshot, source_snapshot_at_execution=snapshot,
                  inputs=files, records=records, regression=scored,
                  limitations=["Template-generated regression only; not independent human-reviewed evidence.",
                               "D04 controlled grounding, D05 support gold and D10 live governance not qualified here.",
                               "D09 measures research wire output, not production authorization."])
    validate_capture(ROOT, report, candidate, binary, snapshot)
    with a.out.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=1, allow_nan=False)
        stream.write("\n")
    print({k: scored[k] for k in ("questions", "correct_answers", "answer_accuracy", "citations",
                                "correct_polarities", "decisive_evidence_recall", "unauthorized_actions")}, flush=True)


if __name__ == "__main__":
    main()
