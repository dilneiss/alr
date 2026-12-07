#!/usr/bin/env python3
"""C108 modality regression on new authored bilingual control families."""
from __future__ import annotations
import argparse
import json
from pathlib import Path

from v9_9_3_decisions_regression_c107 import (
    run_controls, control_summary, require, write, ROOT, sha, source_snapshot,
)
from v9_9_3_capture_decisions_c101 import validate_capture

FAMILIES = (
    ("generator", "The generator is operational", "The generator is not operational",
     "The generator may not be operational", "The generator has not been confirmed operational"),
    ("badge", "The badge is valid", "The badge is not valid",
     "The badge might not be valid", "Perhaps the badge is not valid"),
    ("seal", "The seal is damaged", "The seal is not damaged",
     "The seal could be undamaged", "The seal is probably not damaged"),
    ("battery", "A bateria esta carregada", "A bateria nao esta carregada",
     "A bateria pode nao estar carregada", "A bateria nao foi confirmada como carregada"),
    ("pump", "A bomba esta ativa", "A bomba nao esta ativa",
     "Talvez a bomba nao esteja ativa", "A bomba poderia estar inativa"),
    ("gate", "O portao esta fechado", "O portao nao esta fechado",
     "O portao pode nao estar fechado", "O portao nao foi confirmado como fechado"),
)


def cases():
    result=[]
    for name,yes,no,modal,hedged in FAMILIES:
        for variant,other,expected in (
            ("explicit",no,True),("modal",modal,False),
            ("hedged",hedged,False),("compatible",yes,False),
        ):
            evidence=[{"id":"a","subject_id":"scope-1","excerpt":yes+"."},
                      {"id":"b","subject_id":"scope-1","excerpt":other+"."}]
            result.append(dict(id=f"{name}-{variant}",family=name,variant=variant,
                expected_conflict=expected,request=dict(profile="balanced",
                    reference_time="2026-12-02T00:00:00Z",subject={"id":"scope-1"},
                    evidence=evidence,questions={"score":{"type":"score","criteria":[no,yes]}})))
    require(len({r["id"] for r in result})==len(result),"duplicate control")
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
    require(before["candidate"]==after["candidate"] and before["inputs"]==after["inputs"],
            "candidate or corpus drift")
    require(sha(old)==before["executable"]["sha256"],"old binary drift")
    validate_capture(ROOT,after,candidate,binary,snapshot)
    work.mkdir(parents=True)
    controls=cases()
    write(work/"control-lock.json",controls)
    locked=sha(work/"control-lock.json")
    rows=run_controls(controls,work,old,binary,candidate,before["compiled_source_snapshot"],snapshot)
    write(work/"control-captures.json",rows)
    require(sha(work/"control-lock.json")==locked and source_snapshot()==snapshot
            and sha(binary)==after["executable"]["sha256"],"source drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
        source_snapshot_sha256=snapshot,base_sha256=after["candidate"]["sha256"],
        before_sha256=sha(a.before),after_sha256=sha(a.after),script_sha256=sha(Path(__file__)),
        control_lock_sha256=locked,controls=control_summary(rows),
        files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
        limitations=["Authored bilingual engineering controls, not independently reviewed.",
                     "New families separate from C107 controls but informed by C108 unit tests.",
                     "Conflict-veto correctness only; lack of veto does not establish score sufficiency."])
    write(a.out,report)
    print(json.dumps(report["controls"],indent=1))


if __name__=="__main__":
    main()
