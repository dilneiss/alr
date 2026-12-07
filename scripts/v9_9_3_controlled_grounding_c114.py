"""Capture D04 on the eight previously registered controlled Decisions examples."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path

from verify_v9_9_citation_grounding import SCENARIOS
from v9_9_2_eval_decisions import load_json, unique_pairs
from v9_9_3_capture_decisions_c101 import FROZEN, pin, require
from v9_9_3_eval_decisions_research import research_binding
from v9_9_3_build_evidence import ROOT, sha, source_snapshot

INPUTS = tuple(sorted(f"examples/decisions/{name}" for name in SCENARIOS))


def inventory(root):
    require(len(INPUTS) == len(set(INPUTS)) == 8, "D04: controlled scenario inventory changed")
    items = []
    for path in INPUTS:
        request = load_json(root / path)
        evidence = request["evidence"]
        by_id = {e["id"]: e for e in evidence}
        require(len(by_id) == len(evidence) > 0 and all(isinstance(e["excerpt"], str) and e["excerpt"] for e in evidence),
                "D04: invalid source inventory")
        items.append((path, request["questions"], by_id))
    require(sum(len(questions) for _, questions, _ in items) == 21, "D04: controlled question inventory changed")
    return items


def derive_rows(root, records, candidate, binary, snapshot):
    items = inventory(root)
    require(isinstance(records, list) and len(records) == len(items), "D04: incomplete controlled capture")
    rows = []
    for (path, questions, evidence), record in zip(items, records):
        argv = [str(binary.resolve()), "decisions", "--input", str((root / path).resolve()),
                "--research-artifact", str(candidate.resolve())]
        require(record["path"] == path and record["argv"] == argv and type(record["exit_code"]) is int
                and record["exit_code"] == 0, "D04: incomplete or mismatched process")
        response = json.loads(record["stdout"], object_pairs_hook=unique_pairs)
        require(response.get("compiled_source_snapshot") == snapshot
                and response.get("research_request_sha256") == sha(root / path), "D04: source or request mismatch")
        ok, reasons = research_binding(response, sha(candidate), questions)
        require(ok, f"D04: invalid candidate binding: {reasons}")
        for qid, answer in response["answers"].items():
            seen = set()
            for name in ("citations", "contradicting_citations"):
                citations = answer.get(name, [])
                require(isinstance(citations, list), "D04: malformed citations")
                for citation in citations:
                    eid = citation["evidence_id"]
                    require(eid in evidence and eid not in seen, "D04: unknown or duplicate citation")
                    seen.add(eid)
                    rows.append(dict(id=f"{path}/{qid}/{eid}", question_id=f"{path}/{qid}", evidence_id=eid,
                                     source_excerpt=evidence[eid]["excerpt"], matched_excerpt=citation["matched_excerpt"],
                                     source_sha256=citation["sha256"]))
    require(bool(rows), "D04: zero emitted citations")
    return rows


def validate_capture(root, report, candidate, binary, snapshot):
    require(report.get("schema") == 1 and report.get("stage") == "c114_controlled_grounding"
            and report.get("development_only") is True and report.get("promotion_eligible") is False,
            "D04: wrong capture scope")
    require(report.get("candidate") == pin(root, candidate) and sha(candidate) == FROZEN
            and report.get("executable") == pin(root, binary) and report.get("source_snapshot") == snapshot,
            "D04: producer identity mismatch")
    require(report.get("inputs") == {path: sha(root / path) for path in INPUTS}, "D04: dataset digest mismatch")
    rows = derive_rows(root, report["records"], candidate, binary, snapshot)
    require(rows == report.get("observations"), "D04: observations differ from captured output")
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    candidate, binary = a.candidate.resolve(), a.binary.resolve()
    cp, bp, snapshot = pin(ROOT, candidate), pin(ROOT, binary), source_snapshot()
    require(cp["sha256"] == FROZEN, "frozen candidate mismatch")
    inputs = {path: sha(ROOT / path) for path in INPUTS}
    records = []
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
    for path, _, _ in inventory(ROOT):
        argv = [str(binary), "decisions", "--input", str((ROOT / path).resolve()), "--research-artifact", str(candidate)]
        proc = subprocess.run(argv, cwd=ROOT, env=env, capture_output=True, encoding="utf-8", errors="strict", timeout=180)
        require(proc.returncode == 0, f"{path}: process exited {proc.returncode}")
        records.append(dict(path=path, argv=argv, exit_code=proc.returncode, stdout=proc.stdout))
    rows = derive_rows(ROOT, records, candidate, binary, snapshot)
    report = dict(schema=1, stage="c114_controlled_grounding", development_only=True, promotion_eligible=False,
                  candidate=cp, executable=bp, source_snapshot=snapshot, inputs=inputs, records=records,
                  observations=rows)
    require(source_snapshot() == snapshot, "D04: source changed during capture")
    validate_capture(ROOT, report, candidate, binary, snapshot)
    with a.out.open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=1, ensure_ascii=False, allow_nan=False)
        f.write("\n")
    print(f"D04: captured {len(rows)} citations across 21 questions in 8 scenarios")


if __name__ == "__main__":
    main()
