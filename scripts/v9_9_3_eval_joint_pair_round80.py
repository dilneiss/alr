#!/usr/bin/env python3
"""Evaluate the frozen joint operation/argument-pair decoder."""
import json
import v9_9_3_eval_native_program_round74 as ev
ev.OUT=ev.ROOT/"target/round80"
ev.EXE=ev.OUT/"native-program-v4.exe"
ev.WEIGHT=ev.OUT/"verifier.json"
f=json.loads((ev.OUT/"freeze.json").read_bytes())
assert f["train_only"] is True and f["graph_sha256"]==ev.GRAPH_SHA
ev.WEIGHT_SHA=f["export_sha256"]
if __name__=="__main__":ev.main()
