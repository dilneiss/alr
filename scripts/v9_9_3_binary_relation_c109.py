#!/usr/bin/env python3
"""C109: paired operational-state relation controls; engineering only."""
from __future__ import annotations
import argparse
import json
from pathlib import Path

from v9_9_3_decisions_regression_c107 import (
    run_controls, control_summary, require, write, ROOT, sha, source_snapshot,
)
from v9_9_3_capture_decisions_c101 import validate_capture

FAMILIES = (
    ("gateway", "gateway", "online", "offline"),
    ("policy", "policy", "enabled", "disabled"),
    ("column", "column", "included", "excluded"),
    ("credential", "credential", "valid", "invalid"),
    ("workspace", "workspace", "open", "closed"),
    ("terminal", "terminal", "active", "inactive"),
)


def cases():
    result = []
    for family, subject, positive, negative in FAMILIES:
        yes = f"The {subject} is {positive}"
        no = f"The {subject} is not {positive}"
        variants = (
            ("explicit", no, True),
            ("complement", f"The {subject} remains {negative}", True),
            ("negated_complement", f"The {subject} is not {negative}", False),
            ("different_subject", f"The backup {subject} is {negative}", False),
            ("hypothetical", f"The {subject} might be {negative}", False),
            ("compatible", yes, False),
        )
        for variant, other, expected in variants:
            result.append(dict(id=f"{family}-{variant}", family=family,
                variant=variant, expected_conflict=expected,
                request={"profile":"balanced","reference_time":"2026-12-02T00:00:00Z",
                    "subject":{"id":"scope-1"},
                    "evidence":[{"id":"a","subject_id":"scope-1","excerpt":yes+"."},
                                {"id":"b","subject_id":"scope-1","excerpt":other+"."}],
                    "questions":{"score":{"type":"score","criteria":[no,yes]}}}))
    require(len({r["id"] for r in result})==len(result),"duplicate controls")
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("before","after","archived-binary","work","out"):
        p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args(); work=a.work.resolve()
    require(not work.exists() and not a.out.exists(),"output exists")
    before,after=[json.loads(f.read_bytes()) for f in (a.before,a.after)]
    old=a.archived_binary.resolve()
    candidate=(ROOT/after["candidate"]["path"]).resolve()
    binary=(ROOT/after["executable"]["path"]).resolve()
    snapshot=source_snapshot()
    require(before["candidate"]==after["candidate"] and before["inputs"]==after["inputs"],"corpus/model drift")
    require(sha(old)==before["executable"]["sha256"],"archive drift")
    validate_capture(ROOT,after,candidate,binary,snapshot)
    work.mkdir(parents=True)
    controls=cases()
    lock=work/"control-lock.json";write(lock,controls);locked=sha(lock)
    records=run_controls(controls,work,old,binary,candidate,before["compiled_source_snapshot"],snapshot)
    write(work/"control-captures.json",records)
    require(sha(lock)==locked and source_snapshot()==snapshot and sha(binary)==after["executable"]["sha256"]
        and sha(candidate)==after["candidate"]["sha256"],"source drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
        source_snapshot_sha256=snapshot,base_sha256=after["candidate"]["sha256"],
        before_sha256=sha(a.before),after_sha256=sha(a.after),archived_binary_sha256=sha(old),
        script_sha256=sha(Path(__file__)),control_lock_sha256=locked,controls=control_summary(records),
        files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
        limitations=["Authored controls informed by the closed operational-state inventory; not independent labels.",
            "Tests explicit subject equality and complement composition, not unrestricted paraphrase recognition.",
            "No conflict does not imply that a numerical Score is supported."])
    write(a.out,report)
    print(json.dumps(report["controls"],indent=1))


if __name__=="__main__":
    main()
