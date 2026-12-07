"""C121: paired real inference after experimental record-level subject filtering."""
from __future__ import annotations

import argparse
import copy
import json
import os
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import FROZEN, pin, require
from v9_9_3_score_relation_budget_c118 import digest
from v9_9_3_score_subject_c120 import explicit_subject, fold


# Each row declares an alternate name and an intentionally unregistered
# alternate name for the same object. The latter is an adversarial control.
FAMILIES = (
    ("en/clamp", "retaining clamp", "holding clamp", "fixture clamp", "mounting clamp", "is tightened", "is not tightened"),
    ("en/cover", "inspection cover", "service cover", "access cover", "transport cover", "is secured", "is not secured"),
    ("en/nozzle", "spray nozzle", "atomizing nozzle", "dispensing nozzle", "wash nozzle", "is clogged", "is not clogged"),
    ("pt/motor", "motor hidráulico", "motor de fluido", "motor de pressão", "motor elétrico", "está desligado", "não está desligado"),
    ("pt/dreno", "dreno superior", "dreno elevado", "dreno de topo", "dreno inferior", "está obstruído", "não está obstruído"),
    ("pt/medidor", "medidor digital", "medidor eletrônico", "medidor de painel", "medidor analógico", "está calibrado", "não está calibrado"),
)


def controls():
    for family, target, alias, unknown_alias, other, yes, no in FAMILIES:
        det = "The" if family.startswith("en/") else "O"
        pos, neg = f"{det} {target} {yes}.", f"{det} {target} {no}."
        alternate = f"{det} {alias} {yes}."
        unknown = f"{det} {unknown_alias} {yes}."
        foreign = f"{det} {other} {no}."
        for variant, records, truth in (
            ("direct", [pos], True),
            ("mixed", [foreign, pos], True),
            ("alias_mixed", [foreign, alternate], True),
            ("foreign_only", [foreign], None),
            ("unregistered_alias", [unknown], True),
            ("multiclause", [f"{foreign} {pos}"], True),
            ("conflict_mixed", [pos, foreign, neg], None),
            ("bound_alias", [unknown, foreign], True),
        ):
            for reverse in (False, True):
                levels = [pos, neg] if reverse else [neg, pos]
                evidence = [dict(id=f"e{i}", excerpt=text) for i, text in enumerate(records)]
                if variant == "bound_alias":
                    evidence[0]["subject_id"] = "target-01"
                req = dict(profile="balanced", reference_time="2026-12-02T00:00:00Z",
                           subject=dict(id="target-01", name=target, aliases=[alias]), evidence=evidence,
                           questions={"q": {"type": "score", "criteria": levels}})
                gold = None if truth is None else levels.index(pos if truth else neg)
                yield f"{family}/{variant}/{int(reverse)}", req, gold


def filter_records(request, observed_ids):
    """No clause rewriting, fuzzy matching, inferred aliases or ID overrides."""
    records = request["evidence"]
    ids = [r["id"] for r in records]
    if len(ids) != len(set(ids)) or len(observed_ids) != len(set(observed_ids)) or set(ids) != set(observed_ids):
        return request, []
    declared = request.get("subject") or {}
    known = {fold(v) for v in [declared.get("id"), declared.get("name"), *declared.get("aliases", [])] if v}
    levels = request["questions"]["q"]["criteria"]
    if not isinstance(levels, list) or not levels or not all(isinstance(l, str) for l in levels):
        return request, []
    subjects = [explicit_subject(l) for l in levels]
    if subjects[0] not in known or any(s != subjects[0] for s in subjects):
        return request, []
    removed = []
    for record in records:
        subject = explicit_subject(record["excerpt"])
        if not record.get("subject_id") and subject is not None and subject not in known:
            removed.append(record["id"])
    filtered = copy.deepcopy(request)
    filtered["evidence"] = [r for r in filtered["evidence"] if r["id"] not in removed]
    return filtered, removed


def outcome(q):
    require(q["action_authorized"] is False and q["joined"]["tokens"] <= q["token_budget"], "invalid control scope")
    if q["baseline_status"] != "resolved":
        return None
    require(not q["joined"]["abstained"] and q["joined"]["level"] in (0, 1), "baseline mismatch")
    return q["joined"]["level"]


def summarize(rows):
    require(len(rows) == len({r["id"] for r in rows}), "duplicate control")
    result = {}
    for method in ("baseline", "filtered"):
        variants = {}
        for r in rows:
            key = r["id"].split("/")[-2]
            s = variants.setdefault(key, dict(cases=0, correct=0, resolved=0))
            p = r["predictions"][method]
            s["cases"] += 1
            s["correct"] += p == r["gold"]
            s["resolved"] += p is not None
        result[method] = dict(cases=len(rows), correct=sum(v["correct"] for v in variants.values()), variants=variants)
    result["changed_requests"] = sum(bool(r["removed"]) for r in rows)
    result["newly_wrong"] = sum(r["predictions"]["baseline"] == r["gold"] and r["predictions"]["filtered"] != r["gold"] for r in rows)
    result["newly_correct"] = sum(r["predictions"]["baseline"] != r["gold"] and r["predictions"]["filtered"] == r["gold"] for r in rows)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--"+name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    pins = {k: pin(ROOT, getattr(a, k)) for k in ("candidate", "binary")}
    require(pins["candidate"]["sha256"] == FROZEN, "unexpected candidate")
    env = {k: v for k,v in os.environ.items() if not k.upper().startswith("ALR_")}
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)/"request.json"

        def capture(req):
            raw = json.dumps(req, ensure_ascii=False, sort_keys=True).encode("utf8")
            path.write_bytes(raw)
            proc = subprocess.run([str(a.binary.resolve()), str(a.candidate.resolve()), str(path)],
                                  cwd=ROOT, env=env, capture_output=True, timeout=180)
            require(proc.returncode == 0, f"producer exit {proc.returncode}")
            data = json.loads(proc.stdout)
            require(data["source_snapshot"] == snapshot and data["candidate_sha256"] == FROZEN
                    and data["request_sha256"] == digest(raw), "producer identity mismatch")
            res = data["result"]
            require(res["research_only"] is True and res["formal_qualification"] is False
                    and res["action_authorized"] is False and set(res["questions"]) == {"q"}, "producer scope")
            return data

        for cid, req, gold in controls():
            base = capture(req)
            q = base["result"]["questions"]["q"]
            filtered, removed = filter_records(req, [d["evidence_id"] for d in q["documents"]])
            # Never revive a canonical conflict; retain the original outcome.
            if not removed or q["baseline_status"] == "conflicting_evidence":
                rerun = None
                pred = outcome(q)
                disposition = "unchanged_or_conflict_veto"
            elif not filtered["evidence"]:
                rerun = None
                pred = None
                disposition = "no_remaining_evidence"
            else:
                rerun = capture(filtered)
                pred = outcome(rerun["result"]["questions"]["q"])
                disposition = "real_filtered_inference"
            rows.append(dict(id=cid, request=req, gold=gold, original=base, filtered_request=filtered,
                             removed=removed, filtered_capture=rerun, disposition=disposition,
                             predictions=dict(baseline=outcome(q), filtered=pred)))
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
