"""C118: source-bound, authored controls for conservative Score token budgeting."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import FROZEN, pin, require


FAMILIES = (
    ("kiln", "The ceramic kiln is operational", "The ceramic kiln is not operational"),
    ("hinge", "The access hinge is lubricated", "The access hinge is not lubricated"),
    ("filter", "The intake filter is installed", "The intake filter is not installed"),
)
BACKGROUND = "Monthly administrative inventory and archive scheduling information. " * 30


def controls():
    for family, yes, no in FAMILIES:
        for variant, documents, expected in (
            ("background", [("background", BACKGROUND), ("target", yes + ".")], "evaluated"),
            ("absent", [("background", BACKGROUND)], "no_full_supporting_relation"),
            ("oversize", [("target", BACKGROUND + yes + ".")], "decisive_records_exceed_budget"),
            ("conflict", [("target", yes + "."), ("opposing", BACKGROUND + no + ".")], "conflict_veto"),
        ):
            for reverse in (False, True):
                ordered = list(reversed(documents)) if reverse else documents
                request = dict(profile="balanced", reference_time="2026-12-02T00:00:00Z",
                               evidence=[dict(id=i, excerpt=t) for i, t in ordered],
                               questions={"q": {"type": "score", "criteria": [no, yes]}})
                yield f"{family}/{variant}/{int(reverse)}", request, expected


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def summarize(rows):
    totals = dict(cases=len(rows), matched_policy_status=0, legacy_overflow=0,
                  candidate_evaluated=0, candidate_overflow=0, candidate_resolved=0,
                  candidate_correct_anchor=0, baseline_resolved_on_positive=0,
                  baseline_correct_anchor_on_positive=0, negative_or_conflict_evaluated=0)
    for row in rows:
        q = row["result"]["questions"]["q"]
        candidate = q["relation_budget"]
        require(q["action_authorized"] is False and candidate["action_authorized"] is False,
                "unexpected authorization")
        totals["matched_policy_status"] += candidate["status"] == row["expected"]
        totals["legacy_overflow"] += q["joined"]["tokens"] > q["token_budget"]
        if row["expected"] == "evaluated":
            totals["baseline_resolved_on_positive"] += q["baseline_status"] == "resolved"
            totals["baseline_correct_anchor_on_positive"] += q["baseline_status"] == "resolved" and q["joined"]["level"] == 1
        if candidate["status"] == "evaluated":
            totals["candidate_evaluated"] += 1
            outcome = candidate["outcome"]
            totals["candidate_overflow"] += outcome["tokens"] > q["token_budget"]
            totals["candidate_resolved"] += not outcome["abstained"]
            if row["expected"] == "evaluated":
                require(candidate["selected"] == ["target"], "positive target inventory mismatch")
                totals["candidate_correct_anchor"] += not outcome["abstained"] and outcome["level"] == 1
            else:
                totals["negative_or_conflict_evaluated"] += 1
        else:
            require(candidate["outcome"] is None and candidate["selected"] == [], "refusal leaked inference")
    return totals


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    pins = {name: pin(ROOT, getattr(a, name)) for name in ("candidate", "binary")}
    require(pins["candidate"]["sha256"] == FROZEN, "unexpected candidate")
    rows = []
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "request.json"
        for cid, request, expected in controls():
            raw = json.dumps(request, ensure_ascii=False, sort_keys=True).encode("utf-8")
            path.write_bytes(raw)
            proc = subprocess.run([str(a.binary.resolve()), str(a.candidate.resolve()), str(path)],
                                  cwd=ROOT, env=env, capture_output=True, timeout=180)
            require(proc.returncode == 0, f"{cid}: producer exit {proc.returncode}")
            data = json.loads(proc.stdout)
            require(data["source_snapshot"] == snapshot and data["request_sha256"] == digest(raw)
                    and data["candidate_sha256"] == FROZEN, "producer identity mismatch")
            result = data["result"]
            require(result["research_only"] is True and result["formal_qualification"] is False
                    and result["action_authorized"] is False and set(result["questions"]) == {"q"},
                    "unexpected producer scope")
            rows.append(dict(id=cid, request=request, request_sha256=digest(raw), expected=expected, result=result))
    summary = summarize(rows)
    require(source_snapshot() == snapshot and all(pin(ROOT, getattr(a, k)) == v for k, v in pins.items()),
            "source or producer changed during capture")
    report = dict(schema=1, development_only=True, promotion_eligible=False, source_snapshot=snapshot,
                  inputs=pins, policy="full_relation_whole_record_budget", summary=summary, rows=rows)
    with a.out.open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=2, ensure_ascii=False, allow_nan=False)
        f.write("\n")
    print(json.dumps(summary))
    require(summary["matched_policy_status"] == summary["cases"] and summary["candidate_overflow"] == 0,
            "authored control policy failed; retained report for diagnosis")


if __name__ == "__main__":
    main()
