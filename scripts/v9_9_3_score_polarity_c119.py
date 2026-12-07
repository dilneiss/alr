"""C119: fixed, research-only polarity ranking on fresh authored controls."""
from __future__ import annotations

import argparse
import json
import math
import os
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import FROZEN, pin, require
from v9_9_3_score_relation_budget_c118 import digest


# Fixed before capture. No model fitting, threshold search or registered evaluation labels.
FAMILIES = (
    ("en/bearing", "The spindle bearing is worn", "The spindle bearing is not worn", "The gearbox bearing is worn"),
    ("en/panel", "The solar panel is connected", "The solar panel is not connected", "The control panel is connected"),
    ("en/capsule", "The specimen capsule is intact", "The specimen capsule is not intact", "The shipping capsule is intact"),
    ("pt/antena", "A antena está instalada", "A antena não está instalada", "A câmera está instalada"),
    ("pt/porta", "A porta está bloqueada", "A porta não está bloqueada", "A janela está bloqueada"),
    ("pt/bomba", "A bomba está ligada", "A bomba não está ligada", "A lâmpada está ligada"),
)


def controls():
    for family, yes, no, other in FAMILIES:
        for variant, documents, target in (
            ("affirmative", [yes], yes), ("negative", [no], no),
            ("foreign_subject", [other], None), ("conflict", [yes, no], None),
        ):
            for reverse in (False, True):
                levels = [yes, no] if reverse else [no, yes]
                request = dict(profile="balanced", reference_time="2026-12-02T00:00:00Z",
                               evidence=[dict(id=f"e{i}", excerpt=t + ".") for i, t in enumerate(documents)],
                               questions={"q": {"type": "score", "criteria": levels}})
                yield f"{family}/{variant}/{int(reverse)}", request, None if target is None else levels.index(target)


def winner(values):
    best = max(values)
    candidates = [i for i, value in enumerate(values) if abs(best - value) <= 1e-12]
    return candidates[0] if len(candidates) == 1 else None


def rank(q):
    out = q["joined"]
    features = out["ordinal_pair_features"]
    require(len(features) == 2 and all(len(f) == 45 and all(math.isfinite(v) for v in f) for f in features),
            "invalid feature matrix")
    for f in features:
        for p in (f[7:10], f[10:13]):
            require(all(0 <= x <= 1 for x in p) and abs(sum(p)-1) <= 1e-5, "invalid relation probabilities")
    require(q["action_authorized"] is False and out["tokens"] <= q["token_budget"], "invalid control scope")
    if q["baseline_status"] != "resolved":
        return {k: None for k in ("baseline", "directional", "bidirectional", "agreement_only")}
    require(not out["abstained"] and out["level"] in (0, 1), "baseline mismatch")
    forward = winner([f[7]-f[9] for f in features])
    reverse = winner([f[10]-f[12] for f in features])
    symmetric = winner([(f[7]-f[9]+f[10]-f[12])/2 for f in features])
    agreement = forward if forward is not None and forward == reverse and all(
        winner(features[forward][start:start+3]) == 0 for start in (7, 10)) else None
    return dict(baseline=out["level"], directional=forward, bidirectional=symmetric, agreement_only=agreement)


def summarize(rows):
    methods = ("baseline", "directional", "bidirectional", "agreement_only")
    summary = {m: dict(positive=0, resolved=0, correct=0, negative=0, negative_resolved=0, order_pairs=0, order_consistent=0) for m in methods}
    require(len(rows) == len({r["id"] for r in rows}), "duplicate control")
    for row in rows:
        expected = row["gold"]
        for m, s in summary.items():
            prediction = row["predictions"][m]
            if expected is None:
                s["negative"] += 1
                s["negative_resolved"] += prediction is not None
            else:
                s["positive"] += 1
                s["resolved"] += prediction is not None
                s["correct"] += prediction == expected
    by_id = {r["id"]: r for r in rows}
    for row in rows:
        if not row["id"].endswith("/0"):
            continue
        other = by_id[row["id"][:-1]+"1"]
        for m, s in summary.items():
            a, b = row["predictions"][m], other["predictions"][m]
            s["order_pairs"] += 1
            s["order_consistent"] += (a is None and b is None) or (a is not None and b is not None and a == 1-b)
    return summary


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--"+name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    pins = {name: pin(ROOT, getattr(a, name)) for name in ("candidate", "binary")}
    require(pins["candidate"]["sha256"] == FROZEN, "unexpected candidate")
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)/"request.json"
        for cid, request, gold in controls():
            raw = json.dumps(request, ensure_ascii=False, sort_keys=True).encode("utf8")
            path.write_bytes(raw)
            proc = subprocess.run([str(a.binary.resolve()), str(a.candidate.resolve()), str(path)], cwd=ROOT,
                                  env=env, capture_output=True, timeout=180)
            require(proc.returncode == 0, f"{cid}: producer exit {proc.returncode}")
            data = json.loads(proc.stdout)
            require(data["source_snapshot"] == snapshot and data["request_sha256"] == digest(raw)
                    and data["candidate_sha256"] == FROZEN, "producer identity mismatch")
            result = data["result"]
            require(result["research_only"] is True and result["formal_qualification"] is False
                    and result["action_authorized"] is False and set(result["questions"]) == {"q"}, "producer scope")
            rows.append(dict(id=cid, request=request, request_sha256=digest(raw), gold=gold,
                             predictions=rank(result["questions"]["q"]), result=result))
    summary = summarize(rows)
    require(source_snapshot() == snapshot and all(pin(ROOT, getattr(a,k)) == v for k,v in pins.items()), "input changed")
    report = dict(schema=1, development_only=True, promotion_eligible=False, source_snapshot=snapshot,
                  inputs=pins, protocol_sha256=digest(Path(__file__).read_bytes()), summary=summary, rows=rows)
    with a.out.open("x", encoding="utf8") as f:
        json.dump(report, f, indent=2, ensure_ascii=False, allow_nan=False)
        f.write("\n")
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
