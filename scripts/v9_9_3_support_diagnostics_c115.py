"""Source-bound support diagnostics; never substitutes for registered D05 gold."""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import pin, require, validate_capture


def diagnostics(observations):
    answers = observations["D01"]
    decisive = {row["id"]: row for row in observations["D03"]}
    require(len(answers) == len(decisive) == len({r["id"] for r in answers}) == 240
            and set(decisive) == {r["id"] for r in answers}, "incomplete question inventory")
    totals = Counter()
    by_type = {}
    cases = []
    for row in answers:
        require(row["status"] in {"resolved", "abstained", "uncertain", "refused", "stale_evidence",
                                  "out_of_scope", "conflicting_evidence"}, "unknown decision status")
        cited = row["cited_evidence_ids"]
        expected = decisive[row["id"]]
        require(set(cited) == set(expected["cited_evidence_ids"]), "citation inventory mismatch")
        if row["status"] != "resolved":
            continue
        require(type(row["correct"]) is bool, "missing exact-answer comparison")
        gold_ids = set(expected["decisive_evidence_ids"])
        missing = sorted(gold_ids - set(cited))
        c = by_type.setdefault(row["primitive"], Counter())
        flags = {"resolved": True, "uncited": not cited, "wrong_exact_answer": not row["correct"],
                 "missing_decisive_evidence": bool(missing), "no_registered_decisive_evidence": not gold_ids}
        for key, value in flags.items():
            totals[key] += int(value)
            c[key] += int(value)
        if any(value for key, value in flags.items() if key != "resolved"):
            cases.append(dict(id=row["id"], primitive=row["primitive"], gold_answer=row["gold_answer"],
                              answer=row["answer"], cited_evidence_ids=cited,
                              missing_decisive_evidence_ids=missing, flags=flags))
    require(totals["resolved"] > 0, "no resolved answers")
    return dict(questions=len(answers), totals=dict(totals), by_primitive={k: dict(v) for k, v in by_type.items()},
                uncited_resolved_lower_bound=totals["uncited"] / totals["resolved"], review_cases=cases,
                D05=dict(measured=None, passed=None, reason="No registered per-answer support gold; exact answer agreement and evidence recall are not support labels."))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("capture", "candidate", "binary", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    pins = {name: pin(ROOT, getattr(a, name)) for name in ("capture", "candidate", "binary")}
    capture = json.loads(a.capture.read_text(encoding="utf-8"))
    observations = validate_capture(ROOT, capture, a.candidate, a.binary, snapshot)
    report = dict(schema=1, development_only=True, promotion_eligible=False, source_snapshot=snapshot,
                  inputs=pins, diagnostics=diagnostics(observations))
    require(source_snapshot() == snapshot and all(pin(ROOT, getattr(a, k)) == v for k, v in pins.items()),
            "input changed during analysis")
    with a.out.open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=2, ensure_ascii=False, allow_nan=False)
        f.write("\n")
    print(report["diagnostics"]["totals"])
    print(report["diagnostics"]["by_primitive"])


if __name__ == "__main__":
    main()
