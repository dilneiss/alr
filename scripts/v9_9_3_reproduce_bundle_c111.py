#!/usr/bin/env python3
"""C111 reproduce staged scientific evidence from its raw producer captures."""
from __future__ import annotations

import argparse
import copy
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import ROOT, SEEDS, sha, source_snapshot
from verify_v9_9_3_acceptance import AUDIT, CONTRACT_SHA256

BUILDER = ROOT / "scripts/v9_9_3_build_evidence.py"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def load(path):
    return json.loads(path.read_text(encoding="utf8"))


def pin(path):
    path = path.resolve()
    return {"path": path.relative_to(ROOT.resolve()).as_posix(), "sha256": sha(path)}


def normalized(name, data):
    """Only engineering evidence added after scientific assembly may differ."""
    value = copy.deepcopy(data)
    if name == "baseline.json":
        value["inventory"].pop("regression.json")
    elif name == "regression.json":
        value.pop("engineering_checks", None)
    return value


def compare(staged, reproduced, names):
    require(len(names) == len(set(names)), "duplicate evidence names")
    require(set(names) == {p.name for p in reproduced.glob("*.json")}, "reproduced inventory mismatch")
    for name in names:
        left, right = load(staged / name), load(reproduced / name)
        require(normalized(name, left) == normalized(name, right),
                f"{name}: differs from fresh assembly of raw captures")
    return len(names)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("seed-dir", "binary", "continual-report", "continual-log",
                 "decisions-report", "decisions-binary", "evidence-dir", "out"):
        p.add_argument("--"+name, type=Path, required=True)
    p.add_argument("--quantity-regression", action="store_true")
    p.add_argument("--grounding-report", type=Path)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    contract = ROOT / AUDIT / "acceptance-contract.json"
    require(sha(contract) == CONTRACT_SHA256, "contract drift")
    names = load(contract)["inventory"]["required_inputs"]
    stage = a.evidence_dir.resolve()
    require(stage.is_relative_to(ROOT.resolve()), "staged bundle outside repository")
    baseline = load(stage / "baseline.json")
    require(baseline["source_snapshot"]["sha256"] == snapshot, "stale staged source")
    inputs = [BUILDER, contract, a.binary, a.continual_report, a.continual_log,
              a.decisions_report, a.decisions_binary]
    if a.grounding_report:
        inputs.append(a.grounding_report)
        from v9_9_3_controlled_grounding_c114 import INPUTS
        inputs.extend(ROOT / path for path in INPUTS)
    for seed in SEEDS:
        inputs.extend([a.seed_dir / f"seed{seed}-eval.json", a.seed_dir / f"seed{seed}-process.log"])
    raw_pins = [pin(path) for path in inputs]
    staged_pins = [pin(stage/name) for name in names]
    # Also pin the historical assembly inputs. They cannot be changed during
    # replay to introduce same-identity metadata into the rebuilt envelopes.
    historical = [pin(ROOT/AUDIT/name) for name in names]
    with tempfile.TemporaryDirectory(prefix="c111-reproduce-", dir=ROOT/"target") as tmp:
        rebuilt = Path(tmp)/"bundle"
        argv = [sys.executable, str(BUILDER)]
        for name in ("seed-dir", "binary", "continual-report", "continual-log",
                     "decisions-report", "decisions-binary"):
            argv += ["--"+name, str(getattr(a,name.replace("-","_")).resolve())]
        argv += ["--output-dir", str(rebuilt)]
        if a.quantity_regression:
            argv.append("--quantity-regression")
        if a.grounding_report:
            argv += ["--grounding-report", str(a.grounding_report.resolve())]
        proc = subprocess.run(argv,cwd=ROOT,capture_output=True,encoding="utf8",errors="strict",timeout=300)
        require(proc.returncode == 0,"reassembly failed: "+proc.stderr[-1200:])
        count = compare(stage,rebuilt,names)
        require(source_snapshot()==snapshot, "source drift")
        require(all(sha(ROOT/item["path"]) == item["sha256"] for item in raw_pins+staged_pins+historical),
                "input changed during reassembly")
        report = dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                      source_snapshot_sha256=snapshot,contract_sha256=CONTRACT_SHA256,
                      checked_documents=count,raw_inputs=raw_pins,staged_inputs=staged_pins,
                      historical_inputs=historical,assembly_exit_code=proc.returncode,
                      assembly_stdout=proc.stdout,
                      exclusions=["baseline inventory hash for regression.json",
                                  "regression.json engineering_checks"],
                      limitations=["Re-executes the registered assembler, not the models.",
                                   "Only local process/hash provenance, not an independent signed attestation.",
                                   "Engineering checks still require the acceptance verifier."])
    with a.out.open("x",encoding="utf8") as f:
        json.dump(report,f,indent=2,allow_nan=False);f.write("\n")
    print(f"Reproduced {count} staged evidence documents from original raw captures.")


if __name__ == "__main__":
    main()
