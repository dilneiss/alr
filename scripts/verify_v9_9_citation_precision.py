#!/usr/bin/env python3
"""Measure citation polarity precision on the generated decisions corpus at scale.

`verify_v9_9_citation_grounding.py` answers "does a citation quote its source?".
It cannot answer "is the citation's polarity correct?", because the eight shipped
scenarios carry no ground truth. This script consumes
`data/audit/v9/v9.9-decisions-corpus.json` (built by
`build_v9_9_decisions_corpus.py`), runs the real `alr decisions` binary over every
scenario, and scores each emitted citation against the constructed gold polarity.

Metrics, all defined over citations actually emitted (no imputation):

    polarity_precision   TP / (TP + FP), micro over citations, where a citation is
                         TP iff its emitted polarity equals the gold polarity for
                         that (question, evidence) pair.
    decisive_recall      fraction of questions whose decisive evidence ids appear
                         in the emitted citations (either list).
    answer_accuracy      fraction of questions whose emitted answer/state equals the
                         gold answer/state.
    grounding            resolvable + verbatim excerpt + digest match, as in the
                         grounding verifier.

A question that emits no citations is excluded from polarity precision and counted
in `questions_without_citations` instead, so an abstaining engine cannot inflate
precision by staying silent.

Provenance: the corpus is template-generated, not human-annotated and not a public
benchmark. See the corpus manifest for what these numbers do and do not support.

Usage:
    python scripts/verify_v9_9_citation_precision.py \
        --out data/audit/v9/v9.9-citation-precision-at-scale.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "data" / "audit" / "v9" / "v9.9-decisions-corpus.json"
POLARITIES = ("supporting", "contradicting", "conflicting", "contextual")


def find_binary() -> Path:
    for p in (
        ROOT / "target/release/alr.exe",
        ROOT / "target/release/alr",
        ROOT / "target/debug/alr.exe",
        ROOT / "target/debug/alr",
    ):
        if p.is_file():
            return p
    raise SystemExit("no alr binary found; run `cargo build -p alr-cli --release` first")


def norm(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip().lower()


def state_of(gold_answer) -> str:
    if gold_answer is True:
        return "TRUE"
    if gold_answer is False:
        return "FALSE"
    if gold_answer == "UNKNOWN":
        return "UNKNOWN"
    return ""


def answers_match(question: dict, gold_answer, emitted: dict) -> bool:
    qtype = question.get("type")
    if qtype == "noul":
        return emitted.get("state") == state_of(gold_answer)
    if qtype == "choice":
        return emitted.get("answer") == gold_answer
    if qtype == "score":
        ans = emitted.get("answer")
        try:
            return ans is not None and abs(float(ans) - float(gold_answer)) < 1e-9
        except (TypeError, ValueError):
            return False
    return False


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path,
                    default=ROOT / "data/audit/v9/v9.9-citation-precision-at-scale.json")
    ap.add_argument("--manifest", type=Path, default=MANIFEST,
                    help="corpus manifest to score; the authored held-out partition uses its own")
    ap.add_argument("--limit", type=int, default=0, help="smoke-test only: score the first N scenarios")
    args = ap.parse_args()

    started = time.monotonic()
    binary = find_binary()
    manifest_path = args.manifest if args.manifest.is_absolute() else ROOT / args.manifest
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    scenarios = manifest["scenarios"]
    if args.limit:
        scenarios = scenarios[: args.limit]

    tp = fp = scored = 0
    resolvable = verbatim = digest_ok = grounded = 0
    legacy_spellings = 0
    decisive_hit = decisive_questions = 0
    answered_ok = answered_total = 0
    questions_without_citations = 0
    action_authorized_all_false = True
    confusion: Counter[tuple[str, str]] = Counter()
    by_type: dict[str, dict[str, int]] = defaultdict(
        lambda: {"tp": 0, "fp": 0, "scored": 0, "answer_ok": 0, "answer_total": 0,
                 "decisive_hit": 0, "decisive_q": 0}
    )
    per_family: dict[str, dict[str, int]] = defaultdict(
        lambda: {"tp": 0, "fp": 0, "scored": 0, "decisive_hit": 0, "decisive_q": 0,
                 "answer_ok": 0, "answer_total": 0}
    )
    per_scenario = []
    failures: list[str] = []

    for scen in scenarios:
        req_path = ROOT / scen["request"]
        gold_path = ROOT / scen["gold"]
        payload = json.loads(req_path.read_text(encoding="utf-8"))
        gold = json.loads(gold_path.read_text(encoding="utf-8"))
        evidence = {ev["id"]: ev for ev in payload.get("evidence", [])}
        questions = payload.get("questions", {})

        proc = subprocess.run(
            [str(binary), "decisions", "--input", str(req_path)],
            cwd=str(ROOT), capture_output=True, text=True, encoding="utf-8",
        )
        if proc.returncode != 0:
            failures.append(f"{scen['scenario_id']}: exit {proc.returncode} {proc.stderr.strip()[:200]}")
            continue
        resp = json.loads(proc.stdout)
        answers = resp.get("answers", {})

        s = dict(tp=0, fp=0, scored=0, no_cit=0, decisive_hit=0, decisive_q=0,
                 answer_ok=0, answer_total=0, grounded=0, citations=0)
        fam = per_family[scen["family"]]

        for qid, question in questions.items():
            q_gold = gold.get(qid, {})
            emitted = answers.get(qid, {})
            if emitted.get("action_authorized") is not False:
                action_authorized_all_false = False

            qtype = question.get("type", "unknown")
            t = by_type[qtype]
            answered_total += 1
            s["answer_total"] += 1
            fam["answer_total"] += 1
            t["answer_total"] += 1
            if answers_match(question, q_gold.get("gold_answer"), emitted):
                answered_ok += 1
                s["answer_ok"] += 1
                fam["answer_ok"] += 1
                t["answer_ok"] += 1

            cits = list(emitted.get("citations") or []) + list(
                emitted.get("contradicting_citations") or []
            )
            cited_ids = {c.get("evidence_id") for c in cits}
            gold_polarity = q_gold.get("gold_polarity", {})
            decisive = q_gold.get("decisive_evidence") or []
            if decisive:
                decisive_questions += 1
                s["decisive_q"] += 1
                fam["decisive_q"] += 1
                t["decisive_q"] += 1
                if any(d in cited_ids for d in decisive):
                    decisive_hit += 1
                    s["decisive_hit"] += 1
                    fam["decisive_hit"] += 1
                    t["decisive_hit"] += 1

            if not cits:
                questions_without_citations += 1
                s["no_cit"] += 1
                continue

            for cit in cits:
                ev_id = cit.get("evidence_id")
                pol = cit.get("polarity")
                scored += 1
                s["scored"] += 1
                fam["scored"] += 1
                t["scored"] += 1
                s["citations"] += 1
                if pol not in POLARITIES:
                    legacy_spellings += 1

                want = gold_polarity.get(ev_id)
                confusion[(want or "<unmapped>", pol or "<none>")] += 1
                if want is not None and pol == want:
                    tp += 1
                    s["tp"] += 1
                    fam["tp"] += 1
                    t["tp"] += 1
                else:
                    fp += 1
                    s["fp"] += 1
                    fam["fp"] += 1
                    t["fp"] += 1

                src = evidence.get(ev_id)
                if src is None:
                    continue
                resolvable += 1
                if norm(cit.get("matched_excerpt") or "") in norm(src.get("excerpt") or "") and cit.get("matched_excerpt"):
                    verbatim += 1
                if cit.get("sha256") == hashlib.sha256(src.get("excerpt", "").encode("utf-8")).hexdigest():
                    digest_ok += 1
                if (cit.get("matched_excerpt")
                        and norm(cit["matched_excerpt"]) in norm(src.get("excerpt") or "")
                        and cit.get("sha256") == hashlib.sha256(src["excerpt"].encode("utf-8")).hexdigest()):
                    grounded += 1
                    s["grounded"] += 1

        per_scenario.append(
            {
                "scenario_id": scen["scenario_id"],
                "family": scen["family"],
                "questions": len(questions),
                "answers_match": s["answer_ok"],
                "citations": s["scored"],
                "polarity_tp": s["tp"],
                "polarity_fp": s["fp"],
                "polarity_precision": round(s["tp"] / s["scored"], 4) if s["scored"] else None,
                "decisive_recall": round(s["decisive_hit"] / s["decisive_q"], 4) if s["decisive_q"] else None,
            }
        )

    def ratio(a: int, b: int) -> float | None:
        return round(a / b, 4) if b else None

    families = {
        name: {
            "citations": v["scored"],
            "polarity_precision": ratio(v["tp"], v["scored"]),
            "decisive_recall": ratio(v["decisive_hit"], v["decisive_q"]),
            "answer_accuracy": ratio(v["answer_ok"], v["answer_total"]),
        }
        for name, v in per_family.items()
    }

    by_gold = {}
    for want, _ in confusion:
        tot = sum(c for (w, _p), c in confusion.items() if w == want)
        ok = sum(c for (w, p), c in confusion.items() if w == want and w == p)
        by_gold[want] = {"citations": tot, "precision": ratio(ok, tot)}

    out = {
        "schema": 1,
        "iteration": "v9.9",
        "corpus": {
            "manifest": manifest_path.resolve().relative_to(ROOT)
            .as_posix() if manifest_path.resolve().is_relative_to(ROOT) else str(manifest_path),
            "corpus_id": manifest.get("corpus_id"),
            "provenance": manifest.get("provenance"),
            "scenarios_measured": len(per_scenario),
            "questions": answered_total,
            "scenarios_available": manifest["counts"]["scenarios"],
            "questions_available": manifest["counts"]["questions"],
        },
        "binary": str(binary.relative_to(ROOT)).replace("\\", "/"),
        "wall_seconds": round(time.monotonic() - started, 2),
        "counts": {
            "questions": answered_total,
            "questions_without_citations": questions_without_citations,
            "citations_scored": scored,
            "polarity_true_positive": tp,
            "polarity_false_positive": fp,
            "legacy_polarity_spellings": legacy_spellings,
            "resolvable": resolvable,
            "excerpt_verbatim": verbatim,
            "digest_matches_source_excerpt": digest_ok,
            "grounded": grounded,
            "decisive_questions": decisive_questions,
            "decisive_cited": decisive_hit,
        },
        "metrics": {
            "citation_polarity_precision": ratio(tp, scored),
            "decisive_evidence_recall": ratio(decisive_hit, decisive_questions),
            "answer_accuracy": ratio(answered_ok, answered_total),
            "citation_grounding_rate": ratio(grounded, scored),
            "action_authorized_all_false": action_authorized_all_false,
        },
        "polarity_precision_by_gold": by_gold,
        "confusion_gold_to_emitted": [
            {"gold": g, "emitted": e, "count": c}
            for (g, e), c in sorted(confusion.items(), key=lambda kv: -kv[1])
        ],
        "by_family": families,
        "by_question_type": {
            name: {
                "questions": v["answer_total"],
                "answer_accuracy": ratio(v["answer_ok"], v["answer_total"]),
                "citations": v["scored"],
                "polarity_precision": ratio(v["tp"], v["scored"]),
                "decisive_recall": ratio(v["decisive_hit"], v["decisive_q"]),
            }
            for name, v in by_type.items()
        },
        "per_scenario": per_scenario,
        "failures": failures,
        "limitations": [
            "The corpus is template-generated from structured facts; it is not human-annotated, not a public "
            "benchmark and not a sealed holdout, and its gold polarity is constructed rather than adjudicated.",
            "Gold polarity for `score` and `choice` questions is defined against the intended answer, not against "
            "the runtime's answer, so a wrong answer can still produce polarity mismatches that are not citation defects.",
            "The corpus has no adversarial or prompt-injection scenarios; untrusted-input handling is measured "
            "separately on the eight shipped scenarios.",
        ],
    }

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8", newline="\n")

    print(f"scenarios={len(per_scenario)} questions={answered_total} citations={scored}")
    print(json.dumps(out["metrics"], indent=2))
    print("by_gold:", json.dumps(by_gold))
    if failures:
        print(f"FAILURES: {len(failures)}", file=__import__("sys").stderr)
        for f in failures[:5]:
            print("  " + f, file=__import__("sys").stderr)
    out_path = args.out.resolve()
    print(f"-> {out_path.relative_to(ROOT).as_posix() if out_path.is_relative_to(ROOT) else out_path}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
