#!/usr/bin/env python3
"""C103 locked selector: target-removed controls, not natural OOD FAR."""
import argparse
import json
from pathlib import Path

from v9_9_3_score_budget_c103 import (
    ROOT, BUNDLE, FROZEN, capture, episodes, split_rows,
    clean_score_rows, require, sha, source_snapshot, write,
)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for name in ("base","probe","experiment","report","work","out"):
        ap.add_argument("--"+name,type=Path,required=True)
    a=ap.parse_args()
    base,probe,work=a.base.resolve(),a.probe.resolve(),a.work.resolve()
    require(not work.exists() and not a.out.exists(),"output exists")
    r=json.loads(a.report.read_bytes())
    snapshot=source_snapshot()
    require(r["source_snapshot_sha256"]==snapshot and r["probe_sha256"]==sha(probe)
            and r["base_sha256"]==sha(base)==FROZEN and r["bundle_sha256"]==sha(ROOT/BUNDLE),
            "experiment provenance mismatch")
    require(r["calibration"]["selected"]["passed"] is True and r["evaluation"] is not None,
            "no selected policy")
    require(all(sha(a.experiment/name)==h for name,h in r["files"].items()),"experiment files changed")
    policy=(a.experiment/r["calibration"]["selected"]["policy"]).resolve()
    require(policy.name in ("packed.json","top-one.json"),"unexpected policy")
    rows,_,_=clean_score_rows(json.loads((ROOT/BUNDLE).read_bytes())["score_train"])
    parts,_,_=split_rows(rows)
    held=episodes(parts[2])
    require(len(held)==r["evaluation"]["baseline"]["episodes"],"heldout inventory mismatch")
    controls=[dict(id=e["id"]+":target-removed",levels=e["levels"],
                  documents=[doc for i,doc in enumerate(e["documents"]) if i!=e["target"]]) for e in held]
    work.mkdir(parents=True)
    result=capture(probe,base,work,"target-removed",controls,snapshot,policy)
    base_accept=sum(not x["baseline"]["abstained"] for x in result["rows"])
    selected_accept=sum(x["research"]["outcome"] is not None and not x["research"]["outcome"]["abstained"] for x in result["rows"])
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot_sha256=snapshot,base_sha256=FROZEN,probe_sha256=sha(probe),
                original_experiment_sha256=sha(a.report),policy_sha256=sha(policy),script_sha256=sha(Path(__file__)),
                controls=len(controls),baseline_accepted=base_accept,selected_accepted=selected_accept,
                files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
                limitations=["Synthetic target-record removal, not independently labeled natural OOD.",
                             "Other records may contain information relevant to the target scale; acceptance is diagnostic, not formal FAR.",
                             "Policy locked before this diagnostic; no refit or threshold changes."])
    write(a.out,report)
    print(json.dumps(report,indent=1))


if __name__=="__main__":
    main()
