"""Pair two independently captured evaluator runs without transferring gate credit."""
from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

from v9_9_3_build_evidence import (
    ROOT, CAND_DIR, SEEDS, SEED_INPUTS, sha, source_snapshot,
    validate_seed_capture, validate_capture_log,
)
from v9_9_3_capture_decisions_c101 import pin, require

SUITES = ("banking77", "clinc150", "v96_unseen_transfer")
DEFAULT_OLD_SOURCE = "ef7e5c2c4f331944c857d087a2fb023165666ccdad6f9adc002a896fcb642b1e"


def distinct_sources(old, current):
    require(isinstance(old, str) and re.fullmatch(r"[0-9a-f]{64}", old) is not None,
            "invalid historical source digest")
    require(old != current, "not a distinct source recapture")
    return old


def pair(before, after):
    def index(rows):
        result = {r["id"]: r for r in rows}
        require(bool(result) and len(result) == len(rows), "empty or duplicate inventory")
        return result
    a, b = index(before), index(after)
    require(a.keys() == b.keys(), "case inventory changed")
    changed = []
    for key in sorted(a):
        x, y = a[key], b[key]
        require(x["gold"] == y["gold"] and x["query_sha256"] == y["query_sha256"], "case identity changed")
        for r in (x, y):
            require(type(r["abstained"]) is bool, "invalid abstention")
        if (x.get("prediction"), x["abstained"]) != (y.get("prediction"), y["abstained"]):
            changed.append(dict(id=key, before=x.get("prediction"), after=y.get("prediction"),
                                before_abstained=x["abstained"], after_abstained=y["abstained"]))
    return dict(cases=len(a), changed=len(changed), changes=changed)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("old-dir", "new-dir", "old-binary", "binary", "out"):
        p.add_argument("--"+name, required=True, type=Path)
    p.add_argument("--old-source", default=DEFAULT_OLD_SOURCE,
                   help="Explicit independently recorded historical source SHA-256")
    p.add_argument("--old-command-binary", type=Path,
                   help="Original executable path recorded in historical argv (defaults to --binary)")
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    old_snapshot = distinct_sources(a.old_source, snapshot)
    paths = [a.old_binary, a.binary]
    inputs = {rel: sha(ROOT / rel) for rel in sorted(SEED_INPUTS)}
    hashes = (sha(a.old_binary), sha(a.binary))
    require(hashes[0] != hashes[1] and snapshot != old_snapshot, "not a distinct source recapture")
    summaries = {}
    for seed in SEEDS:
        candidate = CAND_DIR / f"v9_9_3_candidate_seed{seed}.alrsr1"
        paths.append(candidate)
        captures = []
        for directory, identity, source, command_binary in (
            (a.old_dir, hashes[0], old_snapshot, a.old_command_binary or a.binary),
            (a.new_dir, hashes[1], snapshot, a.binary),
        ):
            report, log = directory/f"seed{seed}-eval.json", directory/f"seed{seed}-process.log"
            paths.extend((report, log))
            raw = json.loads(report.read_text(encoding="utf8"))
            validate_seed_capture(raw, sha(candidate), identity, source, inputs)
            # Archived bytes are checked by their hash independently of the
            # original executable location, which must match the captured argv.
            validate_capture_log(raw, log, command_binary, candidate)
            captures.append(raw)
        before, after = captures
        summaries[str(seed)] = {suite: pair(before["individual_outcomes"][suite]["id"], after["individual_outcomes"][suite]["id"]) for suite in SUITES}
    pins = [pin(ROOT, path) for path in paths]
    require(source_snapshot() == snapshot and all(sha(ROOT / x["path"]) == x["sha256"] for x in pins)
            and all(sha(ROOT / rel) == h for rel, h in inputs.items()), "input changed")
    aggregate = dict(cases=sum(s["cases"] for seed in summaries.values() for s in seed.values()),
                     changed=sum(s["changed"] for seed in summaries.values() for s in seed.values()))
    report = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                  old_source=old_snapshot, source_snapshot=snapshot, inputs=pins, datasets=inputs,
                  summary=aggregate, seeds=summaries)
    with a.out.open("x", encoding="utf8") as f:
        json.dump(report, f, indent=2, allow_nan=False)
        f.write("\n")
    print(json.dumps(aggregate))


if __name__ == "__main__":
    main()
