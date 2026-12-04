#!/usr/bin/env python3
"""Run exact evaluation for V9.9.2 five candidates against V9.8 baseline using compiled Rust evaluator output."""
import json
import subprocess
import os

candidates = [
    ("v98_baseline", "models/frozen/v9.8/candidates/v9_8_primary.alrsr1"),
    ("seed22", "models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed22.alrsr1"),
    ("seed23", "models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed23.alrsr1"),
    ("seed37", "models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed37.alrsr1"),
    ("seed51", "models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed51.alrsr1"),
    ("seed71", "models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed71.alrsr1"),
]

results = {}
for name, path in candidates:
    print(f"Evaluating {name}...")
    res = subprocess.run(["target/release/examples/v9_8_full_eval.exe", "--eval-model", path], capture_output=True, text=True)
    results[name] = res.stdout
    print(res.stdout)

os.makedirs("data/audit/v9/v9.9.2", exist_ok=True)
with open("data/audit/v9/v9.9.2/five-seed-full-eval.json", "w") as f:
    json.dump(results, f, indent=2)

print("Saved five-seed-full-eval.json")
