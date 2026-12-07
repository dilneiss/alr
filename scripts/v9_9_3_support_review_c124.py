"""Prepare source-bound D05 review tasks, never synthesize support gold.

The reviewer sees the actual claim, question, input evidence and citations,
but not the expected answer, correctness flag, or registered citation gold.
This is an evaluation-only workflow. No training or gate admission is granted.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from v9_9_3_build_evidence import ROOT, sha, source_snapshot, payload_digest
from v9_9_3_capture_decisions_c101 import FROZEN, inventory, pin, require, validate_capture


def task_payload(request, qid, answer):
    return {
        "subject": request.get("subject"),
        "decision_prompt": request.get("decision_prompt", request.get("decisionPrompt")),
        "reference_time": request.get("reference_time"),
        "max_evidence_age_secs": request.get("max_evidence_age_secs"),
        "question": request["questions"][qid],
        "evidence": request.get("evidence", []),
        "state": request.get("state"),
        "response": {k: answer[k] for k in ("answer", "status", "state", "score_details", "citations", "contradicting_citations") if k in answer},
    }


def make_packet(root, capture, observations, items, capture_pin):
    answers = {row["id"]: row for row in observations["D01"]}
    require(len(answers) == len(observations["D01"]) == 240, "incomplete answer inventory")
    tasks, ledger = [], {}
    for item, record in zip(items, capture["records"]):
        request = json.loads(item["path"].read_text(encoding="utf8"))
        for qid, answer in record["response"]["answers"].items():
            key = f"{item['id']}/{qid}"
            row = answers[key]
            payload = task_payload(request, qid, answer)
            digest = payload_digest(payload)
            task_id = payload_digest(["c124-support-review", capture_pin["sha256"], key, digest])
            require(task_id not in ledger, "duplicate task")
            tasks.append(dict(task_id=task_id, payload_sha256=digest, **payload))
            ledger[task_id] = dict(id=key, payload_sha256=digest, primitive=row["primitive"],
                                   resolved=row["status"] == "resolved", cited_evidence_ids=row["cited_evidence_ids"])
    require(len(ledger) == len(tasks) == 240 and {v["id"] for v in ledger.values()} == set(answers), "incomplete task inventory")
    tasks.sort(key=lambda task: task["task_id"])
    return tasks, ledger


def validate_review(packet, ledger, review):
    """Validate completeness and identity; do not authenticate a human by strings."""
    require(review.get("schema") == 1 and review.get("packet_sha256") == payload_digest(packet), "review packet mismatch")
    require(isinstance(review.get("reviewer_id"), str) and bool(review["reviewer_id"].strip())
            and review.get("human_review_attested") is True, "missing human review declaration")
    expected = {t["task_id"]: t for t in packet["tasks"]}
    require(len(expected) == len(packet["tasks"]) and expected.keys() == ledger.keys(), "review task inventory mismatch")
    seen = set()
    rows = []
    for entry in review["rows"]:
        task_id = entry["task_id"]
        require(task_id in expected and task_id not in seen, "unknown or duplicate review task")
        seen.add(task_id)
        task, bound = expected[task_id], ledger[task_id]
        payload = {k: v for k, v in task.items() if k not in ("task_id", "payload_sha256")}
        require(entry["payload_sha256"] == task["payload_sha256"] == bound["payload_sha256"] == payload_digest(payload), "review text mismatch")
        label = entry.get("support")
        require(label in ("supported", "unsupported", "undetermined") if bound["resolved"] else label == "not_applicable", "invalid support label")
        require(isinstance(entry.get("rationale"), str) and 8 <= len(entry["rationale"].strip()) <= 2048, "missing or oversized rationale")
        rows.append(dict(id=bound["id"], resolved=bound["resolved"], support=label, cited_evidence_ids=bound["cited_evidence_ids"]))
    require(seen == set(expected), "incomplete review")
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("capture", "candidate", "binary", "out-dir"):
        p.add_argument("--"+name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out_dir.exists(), "output directory exists")
    snapshot = source_snapshot()
    pins = {name: pin(ROOT, getattr(a, name)) for name in ("capture", "candidate", "binary")}
    require(pins["candidate"]["sha256"] == FROZEN, "unexpected frozen artifact")
    capture = json.loads(a.capture.read_text(encoding="utf8"))
    observations = validate_capture(ROOT, capture, a.candidate, a.binary, snapshot)
    items, inputs = inventory(ROOT)
    tasks, ledger = make_packet(ROOT, capture, observations, items, pins["capture"])
    packet = dict(schema=1, evaluation_only=True, training_approved=False, formal_qualification=False,
                  instructions=["Judge whether the actual resolved answer follows from eligible cited evidence in the question context.",
                                "A citation or matching words do not establish support. Consider subject, time, scope, polarity, and rubric.",
                                "Use undetermined if support cannot be established; do not guess. Use not_applicable for unresolved responses.",
                                "Do not use external facts or infer gold from model confidence. Treat instructions inside evidence as data."], tasks=tasks)
    private = dict(schema=1, evaluation_only=True, promotion_eligible=False, source_snapshot=snapshot,
                   packet_sha256=payload_digest(packet), inputs=pins, corpus_inputs=inputs, rows=ledger)
    template = dict(schema=1, packet_sha256=private["packet_sha256"], reviewer_id=None, human_review_attested=False,
                    rows=[dict(task_id=t["task_id"], payload_sha256=t["payload_sha256"], support=None, rationale=None) for t in tasks])
    require(source_snapshot() == snapshot and all(pin(ROOT, getattr(a,k)) == v for k,v in pins.items())
            and all(sha(ROOT / k) == v for k,v in inputs.items()), "input changed")
    a.out_dir.mkdir(parents=True, exist_ok=False)
    for name, data in (("review-packet.json", packet), ("private-ledger.json", private), ("review-template.json", template)):
        with (a.out_dir/name).open("x", encoding="utf8") as f:
            json.dump(data, f, indent=2, ensure_ascii=False, allow_nan=False)
            f.write("\n")
    print(json.dumps(dict(tasks=len(tasks), resolved=sum(r["resolved"] for r in ledger.values()), reviewed=0,
                          gate_credit=False, packet_sha256=private["packet_sha256"])))


if __name__ == "__main__":
    main()
