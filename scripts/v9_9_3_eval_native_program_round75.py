#!/usr/bin/env python3
"""Frozen v2 native evaluation with the unchanged round74 scoring protocol."""
import json
import v9_9_3_eval_native_program_round74 as ev

ev.OUT=ev.ROOT/"target/round75"
ev.EXE=ev.OUT/"native-program-v2.exe"
ev.WEIGHT=ev.OUT/"joint-hard/verifier.json"
ev.WEIGHT_SHA="19f9ff6c19676e5e6de52e7f1779d7ead3e14c9760337935b8048c819e135332"
f=json.loads((ev.OUT/"joint-hard/freeze.json").read_bytes())
assert f["export_sha256"]==ev.WEIGHT_SHA and f["train_only"] is True
if __name__=="__main__":ev.main()
