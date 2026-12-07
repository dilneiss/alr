"""C120: suppression-only subject applicability experiment, never serving policy."""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import tempfile
import unicodedata
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import FROZEN, pin, require
from v9_9_3_score_relation_budget_c118 import digest


# Each family defines a controlled identity and a declared alternate name.
# Fixed before execution; no protected evaluation data or learned thresholds.
FAMILIES = (
    ("en/valve", "exhaust valve", "outlet valve", "inlet valve", "is open", "is not open", "is in the open position"),
    ("en/relay", "control relay", "switching relay", "alarm relay", "is enabled", "is not enabled", "is in an enabled state"),
    ("en/piston", "lift piston", "lifting piston", "brake piston", "is extended", "is not extended", "is in the extended position"),
    ("pt/registro", "registro principal", "registro de entrada", "registro auxiliar", "está aberto", "não está aberto", "está na posição aberta"),
    ("pt/sensor", "sensor térmico", "sensor de temperatura", "sensor óptico", "está ativo", "não está ativo", "está em estado ativo"),
    ("pt/atuador", "atuador central", "atuador mestre", "atuador lateral", "está conectado", "não está conectado", "está em estado conectado"),
)


def controls():
    for family, target, alias, foreign, yes, no, paraphrase in FAMILIES:
        en = family.startswith("en/")
        det = "The" if en else "O"
        pronoun = "It" if en else "Ele"
        claim = f"{det} {target} {yes}"
        negation = f"{det} {target} {no}"
        for variant, texts, truth in (
            ("direct", [claim], True),
            ("negative", [negation], False),
            ("alias", [f"{det} {alias} {yes}"], True),
            ("implicit", [f"{pronoun} {yes}"], True),
            ("paraphrase", [f"{det} {target} {paraphrase}"], True),
            ("foreign", [f"{det} {foreign} {yes}"], None),
            ("mixed", [f"{det} {foreign} {no}", claim], True),
            ("conflict", [claim, negation], None),
        ):
            for reverse in (False, True):
                levels = [claim, negation] if reverse else [negation, claim]
                evidence = [dict(id=f"e{i}", excerpt=text + ".") for i, text in enumerate(texts)]
                # Bind the pronoun-only record to the declared subject. Other
                # records omit subject_id so the text-only problem is exercised.
                if variant == "implicit":
                    evidence[0]["subject_id"] = "target-01"
                request = dict(profile="balanced", reference_time="2026-12-02T00:00:00Z",
                               subject=dict(id="target-01", name=target, aliases=[alias]),
                               evidence=evidence, questions={"q": {"type": "score", "criteria": levels}})
                gold = None if truth is None else levels.index(claim if truth else negation)
                yield f"{family}/{variant}/{int(reverse)}", request, gold


def fold(text):
    return "".join(c for c in unicodedata.normalize("NFD", text.casefold()) if not unicodedata.combining(c))


# Closed grammar: a single explicit determiner-led copular assertion.
# Unsupported syntax is UNKNOWN, not a mismatch. Names are compared as
# complete normalized phrases; there is no substring or fuzzy alias match.
COPULAR = re.compile(r"^(?:the|o|a|os|as) ([a-z0-9-]+(?: [a-z0-9-]+){0,4}?) (?:is|are|remains|remain|(?:nao )?esta|(?:nao )?estao|permanece|permanecem) (?:not |nao )?[a-z0-9-]+$")


def explicit_subject(text):
    normalized = fold(text.strip()).removesuffix(".")
    match = COPULAR.fullmatch(normalized)
    if not match:
        return None
    subject = match.group(1)
    if set(subject.split()) & {"and", "or", "but", "e", "ou", "mas", "if", "se", "not", "nao", "is", "are", "esta", "estao"}:
        return None
    return subject


def explicit_mismatch(request, question):
    levels = request["questions"]["q"]["criteria"]
    subjects = [explicit_subject(level) for level in levels]
    if not subjects or subjects[0] is None or any(s != subjects[0] for s in subjects):
        return False
    declared = request.get("subject") or {}
    known = {fold(v) for v in [declared.get("id"), declared.get("name"), *declared.get("aliases", [])] if v}
    # Only use aliases when the rubric itself names the declared subject.
    target = subjects[0]
    if target not in known:
        return False
    records = {e["id"]: e for e in request["evidence"]}
    observed = [d["evidence_id"] for d in question["documents"]]
    # Refuse to make a scope assertion from an incomplete or ambiguous pool.
    if not observed or len(observed) != len(set(observed)) or set(observed) != set(records):
        return False
    for eid in observed:
        record = records[eid]
        if record.get("subject_id"):
            return False
        subject = explicit_subject(record["excerpt"])
        if subject is None or subject in known:
            return False
    return True


def predictions(request, q):
    require(q["action_authorized"] is False and q["joined"]["tokens"] <= q["token_budget"], "unexpected control scope")
    baseline = None
    if q["baseline_status"] == "resolved":
        require(not q["joined"]["abstained"] and q["joined"]["level"] in (0, 1), "baseline mismatch")
        baseline = q["joined"]["level"]
    # Both policies only suppress; neither can change a resolved score,
    # revive abstentions, or alter conflict handling.
    support = None if q["relation_budget"]["status"] == "no_full_supporting_relation" else baseline
    subject = None if explicit_mismatch(request, q) else baseline
    return dict(baseline=baseline, full_support=support, explicit_subject=subject)


def summarize(rows):
    require(len(rows) == len({r["id"] for r in rows}), "duplicate control")
    methods = ("baseline", "full_support", "explicit_subject")
    totals = {}
    for method in methods:
        variants = {}
        for r in rows:
            variant = r["id"].split("/")[-2]
            v = variants.setdefault(variant, dict(cases=0, resolved=0, correct=0, suppressed=0))
            p = r["predictions"][method]
            b = r["predictions"]["baseline"]
            require(p is None or p == b, "suppression policy changed prediction")
            v["cases"] += 1
            v["resolved"] += p is not None
            v["correct"] += p == r["gold"]
            v["suppressed"] += b is not None and p is None
        positive = [v for k, v in variants.items() if k not in ("foreign", "conflict")]
        totals[method] = dict(positive=sum(v["cases"] for v in positive), positive_resolved=sum(v["resolved"] for v in positive),
                              positive_correct=sum(v["correct"] for v in positive), foreign_resolved=variants["foreign"]["resolved"],
                              conflict_resolved=variants["conflict"]["resolved"], variants=variants)
    return totals


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "binary", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot = source_snapshot()
    pins = {k: pin(ROOT, getattr(a, k)) for k in ("candidate", "binary")}
    require(pins["candidate"]["sha256"] == FROZEN, "unexpected candidate")
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "request.json"
        for cid, req, gold in controls():
            raw = json.dumps(req, ensure_ascii=False, sort_keys=True).encode("utf8")
            path.write_bytes(raw)
            proc = subprocess.run([str(a.binary.resolve()), str(a.candidate.resolve()), str(path)],
                                  cwd=ROOT, env=env, capture_output=True, timeout=180)
            require(proc.returncode == 0, f"{cid}: producer exit {proc.returncode}")
            data = json.loads(proc.stdout)
            require(data["source_snapshot"] == snapshot and data["candidate_sha256"] == FROZEN
                    and data["request_sha256"] == digest(raw), "producer identity mismatch")
            result = data["result"]
            require(result["research_only"] is True and result["formal_qualification"] is False
                    and result["action_authorized"] is False and set(result["questions"]) == {"q"}, "producer scope")
            rows.append(dict(id=cid, request=req, request_sha256=digest(raw), gold=gold,
                             predictions=predictions(req, result["questions"]["q"]), result=result))
    summary = summarize(rows)
    require(source_snapshot() == snapshot and all(pin(ROOT, getattr(a, k)) == v for k, v in pins.items()), "input changed")
    report = dict(schema=1, development_only=True, promotion_eligible=False, source_snapshot=snapshot,
                  inputs=pins, protocol_sha256=digest(Path(__file__).read_bytes()), summary=summary, rows=rows)
    with a.out.open("x", encoding="utf8") as f:
        json.dump(report, f, indent=2, ensure_ascii=False, allow_nan=False)
        f.write("\n")
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
