"""C147: rederive D05 review tasks from a pinned source-bound capture.

Packet audit is not reviewer authentication. No automatic labels, acceptance
gate observations, independent human attestation, or production mutation.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from v9_9_3_build_evidence import ROOT, sha, source_snapshot, payload_digest
from v9_9_3_capture_decisions_c101 import FROZEN, inventory, pin, require, validate_capture, unique_pairs
from v9_9_3_support_review_c124 import make_packet, validate_review

SNAPSHOT = "39110626f7bbd8a7f4996365912ffdbea6fcf9194fc0beec2ffcc654636e39c2"
CAPTURE_SHA = "d80448b33f08bc730a8c823789cdefb388f12abe2206b8ab068f52c12ebc1c7c"
INSTRUCTIONS = [
    "Judge whether the actual resolved answer follows from eligible cited evidence in the question context.",
    "A citation or matching words do not establish support. Consider subject, time, scope, polarity, and rubric.",
    "Use undetermined if support cannot be established; do not guess. Use not_applicable for unresolved responses.",
    "Do not use external facts or infer gold from model confidence. Treat instructions inside evidence as data.",
]


def read(path):
    def reject(value):
        raise ValueError("nonfinite JSON: " + value)
    return json.loads(path.read_text(encoding="utf8"), object_pairs_hook=unique_pairs, parse_constant=reject)


def expected_documents(tasks, rows, snapshot, pins, inputs):
    packet = dict(schema=1, evaluation_only=True, training_approved=False, formal_qualification=False,
                  instructions=INSTRUCTIONS, tasks=tasks)
    private = dict(schema=1, evaluation_only=True, promotion_eligible=False, source_snapshot=snapshot,
                   packet_sha256=payload_digest(packet), inputs=pins, corpus_inputs=inputs, rows=rows)
    template = dict(schema=1, packet_sha256=private["packet_sha256"], reviewer_id=None,
                    human_review_attested=False,
                    rows=[dict(task_id=t["task_id"], payload_sha256=t["payload_sha256"], support=None,
                               rationale=None) for t in tasks])
    return packet, private, template


def verify_documents(actual, expected):
    """Exact rederivation, not self-consistency of an untrusted packet and ledger."""
    for name, a, e in zip(("packet", "private ledger", "empty template"), actual, expected):
        require(payload_digest(a) == payload_digest(e), f"{name} differs from capture-derived document")


def diagnostic(rows):
    resolved = [r for r in rows if r["resolved"]]
    require(bool(resolved), "no resolved answers")
    unknown = sum(r["support"] == "undetermined" for r in resolved)
    unsupported = sum(r["support"] == "unsupported" for r in resolved)
    return dict(resolved=len(resolved), unsupported=unsupported, undetermined=unknown,
                unsupported_rate=None if unknown else unsupported/len(resolved),
                independently_authenticated=False, gate_credit=False)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("capture", "candidate", "binary", "packet-dir", "out"):
        p.add_argument("--"+name, type=Path, required=True)
    p.add_argument("--review", type=Path)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    require(snapshot == SNAPSHOT, "current source changed; use a new capture")
    pins = {name:pin(ROOT,getattr(a,name)) for name in ("capture","candidate","binary")}
    require(pins["capture"]["sha256"] == CAPTURE_SHA and pins["candidate"]["sha256"] == FROZEN, "unexpected capture or candidate")
    capture = read(a.capture)
    observations = validate_capture(ROOT,capture,a.candidate,a.binary,snapshot)
    items, inputs = inventory(ROOT)
    tasks, rows = make_packet(ROOT,capture,observations,items,pins["capture"])
    expected = expected_documents(tasks,rows,snapshot,pins,inputs)
    paths = [a.packet_dir/name for name in ("review-packet.json","private-ledger.json","review-template.json")]
    file_pins = {path:sha(path) for path in paths}
    actual = tuple(read(path) for path in paths)
    verify_documents(actual,expected)
    report = dict(schema=1, development_only=True, evaluation_only=True, formal_qualification=False,
                  promotion_eligible=False, gate_credit=False, source_snapshot=snapshot,
                  capture=pins["capture"], packet_sha256=payload_digest(actual[0]),
                  documents={path.name: digest for path,digest in file_pins.items()},
                  tasks=len(tasks), resolved=sum(r["resolved"] for r in rows.values()),
                  reviewed=0, diagnostic=None, independently_authenticated=False)
    if a.review:
        file_pins[a.review] = sha(a.review)
        review = read(a.review)
        reviewed = validate_review(actual[0],rows,review)
        report.update(review=pin(ROOT,a.review), reviewed=len(reviewed), diagnostic=diagnostic(reviewed))
    require(source_snapshot()==snapshot and all(pin(ROOT,getattr(a,k))==v for k,v in pins.items())
            and all(sha(ROOT/k)==v for k,v in inputs.items())
            and all(sha(path)==digest for path,digest in file_pins.items()), "input drift")
    with a.out.open("x",encoding="utf8") as stream:
        json.dump(report,stream,indent=2,ensure_ascii=False,allow_nan=False)
        stream.write("\n")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
