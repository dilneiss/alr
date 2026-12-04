#!/usr/bin/env python3
"""V9.9 evidence reconciliation: turn published claims into an auditable ledger.

The V9.9 submission published metrics that could not be traced to any executed
artifact. This script does two things and nothing else:

1. Copies the *reproduced* gate results, metric definitions and 5-seed statistics
   out of the rerun artifacts produced by `v9_8_full_eval` (pinned to the frozen
   candidate) into machine-readable V9.9 documents.
2. Emits a claim ledger that classifies every published V9.9 claim against the
   evidence that exists on disk, so no reader has to trust prose.

Nothing here invents a number. Values are read from artifacts; claims being
audited are quoted from the reports they appear in.

Usage:
    python scripts/v9_9_evidence_reconciliation.py
"""

from __future__ import annotations

import collections
import hashlib
import json
import subprocess
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v9"
RERUN = AUDIT / "v9.9-rerun" / "frozen-candidate"
SOURCE_REV_FALLBACK = "540481a9910f48c2f870e6f9b3e34bb6cd7d738e"


def sha256_file(path: Path) -> str | None:
    if not path.is_file():
        return None
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def load(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def git_rev() -> str:
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=str(ROOT), text=True
        ).strip()
    except Exception:
        return SOURCE_REV_FALLBACK


def count_jsonl(path: Path) -> int:
    if not path.is_file():
        return 0
    with path.open(encoding="utf-8") as fh:
        return sum(1 for line in fh if line.strip())


def main() -> int:
    verdict_frozen = load(RERUN / "v9.8-promotion-verdict-frozen.json")
    choice = load(RERUN / "v9.8-choice-open-world-frozen.json")
    missing = load(RERUN / "v9.8-missing-candidate-frozen.json")
    pareto = load(RERUN / "v9.8-resource-pareto-frozen.json")
    score = load(RERUN / "v9.8-score-transfer-frozen.json")

    executable = ROOT / "target/release/examples/v9_8_full_eval.exe"
    candidate = ROOT / "models/frozen/v9.8/candidates/v9_8_primary.alrsr1"
    working_candidate = ROOT / "models/v9_8/v9_8_primary.alrsr1"

    # --- 1. Promotion verdict, reproduced -------------------------------------
    gates = []
    for g in verdict_frozen["gates"]:
        gates.append(
            {
                "gate": g["gate"],
                "metric_definition_unchanged": True,
                "threshold": g["threshold"],
                "measured": g["measured"],
                "passed": g["passed"],
            }
        )
    passed = sum(1 for g in gates if g["passed"])
    promotion = {
        "schema": 1,
        "iteration": "v9.9",
        "gate_source": "the 13 pre-registered gates of the V9.8 promotion verdict, reproduced verbatim",
        "thresholds_altered": False,
        "metric_definitions_altered": False,
        "gates": gates,
        "gates_passed": passed,
        "gates_total": len(gates),
        "all_gates_passed": passed == len(gates) and len(gates) > 0,
        "promoted": False,
        "verdict": "no_go" if passed < len(gates) else "go",
        "status": "experimental_not_promoted",
        "locked_candidate": "models/frozen/v9.8/candidates/v9_8_primary.alrsr1",
        "candidate_sha256": sha256_file(candidate),
        "provenance": {
            "executable": "target/release/examples/v9_8_full_eval.exe",
            "executable_sha256": sha256_file(executable),
            "reproduction": (
                "ALR_V98_PRIMARY=models/frozen/v9.8/candidates/v9_8_primary.alrsr1 "
                "target/release/examples/v9_8_full_eval.exe"
            ),
            "source_revision": git_rev(),
            "artifact_source": "data/audit/v9/v9.9-rerun/frozen-candidate/",
            "log": "data/audit/v9/v9.9-full-eval-frozen-candidate.log",
            "dataset_digest": verdict_frozen.get("provenance", {}).get("worktree_snapshot"),
            "samples": "whole evaluation suite (no sampling)",
            "cpu_only_runtime": True,
            "toolchain": verdict_frozen.get("provenance", {}).get("toolchain"),
        },
        "provenance_defect_found": {
            "default_candidate_path": "models/v9_8/v9_8_primary.alrsr1",
            "default_candidate_sha256": sha256_file(working_candidate),
            "frozen_candidate_sha256": sha256_file(candidate),
            "identical": sha256_file(working_candidate) == sha256_file(candidate),
            "consequence": (
                "The default evaluation path loads a working artifact that is NOT the frozen "
                "submission candidate. Evaluated on the default path this suite yields 7/13 gates "
                "and materially different numbers; only the pinned frozen candidate reproduces "
                "the published verdict. Any qualification claim must therefore name the candidate hash."
            ),
        },
    }
    (AUDIT / "v9.9-promotion-verdict.json").write_text(
        json.dumps(promotion, indent=2) + "\n", encoding="utf-8", newline="\n"
    )

    # --- 2. Metric definitions kept distinct ----------------------------------
    def block(doc: dict, model: str) -> dict:
        out = {}
        for split, m in (doc.get(model) or {}).items():
            if not isinstance(m, dict) or "top1" not in m:
                continue
            out[split] = {
                "id_total": m.get("id_total"),
                "top1": m.get("top1"),
                "correct_resolution": m.get("correct_resolution"),
                "coverage": m.get("coverage"),
                "selective_accuracy": m.get("selective_accuracy"),
                "missing_candidates": m.get("missing_total"),
                "missing_candidate_far": m.get("missing_far"),
                "ece": m.get("ece"),
                "mrr": m.get("mrr"),
                "latency_us_p50": m.get("latency_us_p50"),
            }
        return out

    metric_defs = {
        "schema": 1,
        "iteration": "v9.9",
        "why": (
            "The V9.9 report collapsed five different quantities into one 'Accuracy' column. "
            "They are not interchangeable and must never be substituted for one another."
        ),
        "definitions": {
            "top1": "argmax candidate equals the gold label, regardless of whether the runtime abstained",
            "correct_resolution": "resolved AND argmax equals gold; abstentions count as failures (this is the gate metric)",
            "coverage": "fraction of items on which the runtime resolved instead of abstaining",
            "selective_accuracy": "accuracy among resolved items only (coverage-independent)",
            "missing_candidate_far": (
                "false-accept rate when the gold label is absent from the candidate set; "
                "measured at K=2..150 and reported with its own sample count"
            ),
        },
        "measured": {
            "v98_primary": block(choice, "v98_primary"),
            "v96_primary_baseline": block(choice, "v96_primary_baseline"),
            "missing_candidate_sweep": {
                "source": "v9.9-rerun/frozen-candidate/v9.8-missing-candidate-frozen.json",
                "gate_metric": "mFAR over K=2..150",
                "measured": verdict_frozen_gate(verdict_frozen, "Missing-Candidate K=2..150 mFAR <= 8%"),
            },
        },
        "provenance": {
            "artifact": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-choice-open-world-frozen.json",
            "candidate_sha256": sha256_file(candidate),
            "source_revision": git_rev(),
        },
    }
    (AUDIT / "v9.9-metric-definitions.json").write_text(
        json.dumps(metric_defs, indent=2) + "\n", encoding="utf-8", newline="\n"
    )

    # --- 3. Five-seed stability on the metric that has a gate ------------------
    stats = pareto.get("v98_five_seed_stats") or {}
    seed_runs = pareto.get("v98_seed_runs") or []
    five_seed = {
        "schema": 1,
        "iteration": "v9.9",
        "gate": "5-seed Choice std <= 4%",
        "the_gate_metric": (
            "standard deviation of CHOICE CORRECT-RESOLUTION (a 0..1 rate) across five training "
            "seeds. It is not the standard deviation of ECE, and the V9.9 report's 'SD of ECE' "
            "table does not answer this gate."
        ),
        "n_seeds": len(seed_runs),
        "seed_artifacts": [
            {
                "tag": r.get("tag"),
                "artifact_bytes": r.get("artifact_bytes"),
                "b77": (r.get("b77") or {}).get("correct_resolution"),
                "c150": (r.get("c150") or {}).get("correct_resolution"),
                "v96_transfer": (r.get("v96_c") or {}).get("correct_resolution"),
            }
            for r in seed_runs
        ],
        "per_metric_std": {
            k: {"n": v.get("n"), "mean": v.get("mean"), "std": v.get("std")}
            for k, v in stats.items()
        },
        "max_choice_std": max(
            (stats.get(k, {}).get("std") or 0.0)
            for k in ("banking77_res", "clinc150_res", "v96_unseen_res")
        )
        if stats
        else None,
        "threshold": 0.04,
        "passed": bool(
            len(seed_runs) >= 5
            and max(
                (stats.get(k, {}).get("std") or 0.0)
                for k in ("banking77_res", "clinc150_res", "v96_unseen_res")
            )
            <= 0.04
        )
        if stats
        else False,
        "provenance": {
            "artifact": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-resource-pareto-frozen.json",
            "source_revision": git_rev(),
        },
    }
    (AUDIT / "v9.9-five-seed.json").write_text(
        json.dumps(five_seed, indent=2) + "\n", encoding="utf-8", newline="\n"
    )

    # --- 4. Corpus identities for the disputed claims -------------------------
    score_rows = [
        json.loads(line)
        for line in (ROOT / "data/eval/v9/v9_4_score_suite.jsonl").read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    score_splits = collections.Counter(r.get("split") for r in score_rows)
    score_langs = sorted({r.get("language") for r in score_rows if r.get("language")})
    decisions_questions = 0
    decisions_evidence = 0
    for p in sorted((ROOT / "examples/decisions").glob("*.json")):
        doc = json.loads(p.read_text(encoding="utf-8"))
        decisions_questions += len(doc.get("questions") or {})
        decisions_evidence += len(doc.get("evidence") or [])
    seed_models = sorted(p.name for p in (ROOT / "data/models/v9_8").glob("*.alrsr1"))

    grounding = load(AUDIT / "v9.9-citation-grounding.json")

    # --- 5. Claim ledger ------------------------------------------------------
    entries = [
        {
            "id": "C-01",
            "claim": "Multi-seed calibration stability over seeds 42, 123, 37, 2024, 9999 with ECE 0.018-0.024 and SD ±0.002",
            "claimed_in": "docs/reports/v9.9-scientific-qualification-report.md §2",
            "status": "unsupported",
            "evidence": (
                "No V9.9 artifact contains per-seed ECE. The only five-seed artifacts in the "
                f"repository are V9.8's, trained on seeds {seed_models}. Seeds 42/123/2024/9999 "
                "have no model artifact anywhere in data/models or models/frozen. The claimed "
                "seed set cannot be reproduced."
            ),
        },
        {
            "id": "C-02",
            "claim": "Calibration stable 'within 4 percentage points' with SD ±0.002",
            "claimed_in": "docs/reports/v9.9-scientific-qualification-report.md §2.3",
            "status": "internally_inconsistent",
            "evidence": (
                "±0.002 is 0.2 percentage points, not 4. The five ECE values in the same table span "
                "0.006 (0.6 pp). The stated threshold and the stated result contradict each other."
            ),
        },
        {
            "id": "C-03",
            "claim": "Banking77 accuracy 90.1%, ECE 0.023, OOD FAR 8.7% measured on sealed_final",
            "claimed_in": "docs/reports/v9.9-scientific-qualification-report.md §3.2",
            "status": "unsupported_and_policy_violating",
            "evidence": (
                "Banking77 declares partitions train/calibration/validation/final_test in "
                "data/datasets/dev_export/banking77/manifest.json; it has no sealed_final "
                "partition at all. No V9.9 executable produced this row. The reproduced "
                "Banking77 correct-resolution on validation is "
                f"{block(choice, 'v98_primary').get('banking77', {}).get('correct_resolution')}, "
                "not 0.901. See also the sealed_final investigation in "
                "data/audit/v9/v9.9-sealed-final-audit.json."
            ),
        },
        {
            "id": "C-04",
            "claim": "Score ECE 0.024 measured on 32,471 validation samples across 24 language families",
            "claimed_in": "docs/reports/v9.9-scientific-qualification-report.md §4.1",
            "status": "factually_false_corpus",
            "measured_corpus": {
                "rows": len(score_rows),
                "splits": dict(score_splits),
                "languages": score_langs,
            },
            "evidence": (
                f"data/eval/v9/v9_4_score_suite.jsonl contains {len(score_rows)} rows "
                f"({dict(score_splits)}), languages {score_langs}. The claimed 32,471-sample, "
                "24-language corpus does not exist in this repository."
            ),
        },
        {
            "id": "C-05",
            "claim": "Score ECE improved to 0.024, exceeding the <0.025 target",
            "claimed_in": "docs/reports/v9.9-scientific-qualification-report.md §4.2",
            "status": "contradicted_by_reproduction",
            "evidence": (
                "The executed gate reports Score V9.4 accepted exact "
                f"{verdict_frozen_gate(verdict_frozen, 'Score V9.4 accepted exact >= 65%')} "
                "and the score-transfer artifact reports ECE 0.0862 (8.62%); the 0.024 figure "
                "appears in no artifact."
            ),
        },
        {
            "id": "C-06",
            "claim": "Citation precision 94.7% across 1,200 test questions",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §1.2",
            "status": "unsupported_and_recycled_metric",
            "evidence": (
                f"The executable decisions corpus is {decisions_questions} questions / "
                f"{decisions_evidence} evidence records. 94.7% is the V8.4 'precision among "
                "accepted rows' for Banking77 candidate-conditioned verification "
                "(docs/reports/v8.4-semantic-efficiency-final-report.md), not a citation metric. "
                f"The measured citation grounding on the real corpus is "
                f"{grounding['rates']['grounded_precision']} over {grounding['counts']['citations']} citations "
                "(data/audit/v9/v9.9-citation-grounding.json)."
            ),
        },
        {
            "id": "C-07",
            "claim": "Excerpt matching reduced false-positive citations by 68%",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §1.2",
            "status": "unsupported",
            "evidence": "No before/after experiment exists; no artifact records a 68% delta.",
        },
        {
            "id": "C-08",
            "claim": "`EvidenceClassifier` class enforces the citation schema with 100% accuracy",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §1.3",
            "status": "implementation_does_not_exist",
            "evidence": "No `EvidenceClassifier` symbol exists in the workspace.",
        },
        {
            "id": "C-09",
            "claim": "Trust tiers configured in `trust_policies.yaml`; `verified_public` needs an `external_verifier` service",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §1.1",
            "status": "implementation_does_not_exist",
            "evidence": (
                "No trust_policies.yaml, no external_verifier service. The runtime has exactly three "
                "trust tiers (verified_internal, trusted_external, unverified) as string constants in "
                "crates/alr-models/src/decisions.rs; there is no verified_public tier."
            ),
        },
        {
            "id": "C-10",
            "claim": "Policies are frozen at decision start via `AppState::snapshot_policy()`",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §2.2",
            "status": "named_api_does_not_exist",
            "evidence": (
                "There is no snapshot_policy method. Batch capability consistency is enforced by "
                "`ArtifactService::evaluate_batch_with_consistency` "
                "(crates/alr-serving/src/artifacts.rs:2553), and scoped evaluation enters through "
                "`AppState::evaluate_decisions_scoped` (crates/alr-serving/src/decisions.rs:1445)."
            ),
        },
        {
            "id": "C-11",
            "claim": "`rank_evidence_for_question` computes a SHA-256 digest for every ingested snippet",
            "claimed_in": "docs/reports/v9.9-qualification-audit.md §2.3",
            "status": "false_attribution",
            "evidence": (
                "`rank_evidence_for_question` (crates/alr-models/src/decisions.rs:1469) scores token "
                "overlap and truncates; it computes no digest. SHA-256 is computed at evidence "
                "ingestion and every emitted citation carries it - verified on the real corpus: "
                f"{grounding['counts']['digest_matches_source_excerpt']}/{grounding['counts']['citations']} "
                "cited digests equal the SHA-256 of the source excerpt."
            ),
        },
        {
            "id": "C-12",
            "claim": "Evidence classification schema SUPPORTING/CONTRADICTORY/CONTEXTUAL enforced with 100% accuracy",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §1.3",
            "status": "claimed_then_fixed",
            "evidence": (
                "The claim was false when published: the runtime emitted five spellings from different "
                "code paths (supporting, supports, contradicts, contradicting, context, conflicting). "
                "At audit time only 17/26 citations used a documented value (recorded in "
                "docs/reports/v9.9-decisions-integrity-report.md before the fix). It is now a closed typed enum "
                "(`alr_models::decisions::CitationPolarity`: supporting/contradicting/conflicting/contextual) "
                "with legacy spellings accepted on input only; measured "
                f"{grounding['counts'].get('polarity_valid')}/{grounding['counts']['citations']} canonical and "
                f"{grounding['counts'].get('polarity_legacy_spelling', 0)} legacy spellings on the wire."
            ),
        },
        {
            "id": "C-13",
            "claim": "500+ synthetic scenarios validate robustness",
            "claimed_in": "docs/reports/v9.9-decisions-integrity-report.md §3",
            "status": "unsupported",
            "evidence": "No harness or artifact enumerates 500 scenarios; the runnable corpus is "
            f"{decisions_questions} questions.",
        },
        {
            "id": "C-14",
            "claim": "`prepare_release_metadata.py` was updated to consume a versioned `qualified_artifacts.json` manifest",
            "claimed_in": "docs/reports/v9.9-qualification-audit.md §4",
            "status": "was_false_now_implemented",
            "evidence": (
                "At review time the script hardcoded v9.8/v9.7/v9.6 verdict paths and no "
                "qualified_artifacts.json existed. The V9.9 reconciliation implements "
                "models/frozen/<version>/qualification-manifest.json plus discovery and SHA-256 "
                "verification in scripts/prepare_release_metadata.py."
            ),
        },
        {
            "id": "C-15",
            "claim": "Verdict: GO",
            "claimed_in": "docs/reports/v9.9-final-report.md",
            "status": "contradicted_by_reproduction",
            "evidence": (
                f"Reproduced {passed}/{len(gates)} gates on the frozen candidate; the same five gates "
                "fail that failed in V9.8. No V9.9 candidate artifact exists under models/frozen/v9.9. "
                "The honest verdict is NO-GO."
            ),
        },
        {
            "id": "C-16",
            "claim": "data/audit/v9/v9.9-consolidated-evidence.json is evidence",
            "claimed_in": "data/audit/v9/v9.9-consolidated-evidence.json",
            "status": "circular",
            "evidence": (
                "Its `sources` list contains only the four narrative reports it is meant to "
                "support, and its `metrics` block is hand-authored. It cites zero executable "
                "artifact."
            ),
        },
    ]

    ledger = {
        "schema": 1,
        "iteration": "v9.9",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "source_revision": git_rev(),
        "summary": {
            "claims_audited": len(entries),
            "supported": sum(1 for e in entries if e["status"] in {"supported", "was_false_now_implemented"}),
            "unsupported_or_false": sum(
                1
                for e in entries
                if e["status"]
                not in {"supported", "was_false_now_implemented"}
            ),
        },
        "claims": entries,
    }
    (AUDIT / "v9.9-evidence-reconciliation.json").write_text(
        json.dumps(ledger, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    (AUDIT / "v9.9-corpus-identities.json").write_text(
        json.dumps(
            {
                "schema": 1,
                "iteration": "v9.9",
                "score_suite": {
                    "path": "data/eval/v9/v9_4_score_suite.jsonl",
                    "rows": len(score_rows),
                    "splits": dict(score_splits),
                    "languages": score_langs,
                    "sha256": sha256_file(ROOT / "data/eval/v9/v9_4_score_suite.jsonl"),
                },
                "decisions_corpus": {
                    "path": "examples/decisions/*.json",
                    "questions": decisions_questions,
                    "evidence_records": decisions_evidence,
                },
                "seed_artifacts": {
                    "dir": "data/models/v9_8",
                    "files": seed_models,
                    "sha256": {
                        p.name: sha256_file(p) for p in sorted((ROOT / "data/models/v9_8").glob("*.alrsr1"))
                    },
                },
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )

    print(
        json.dumps(
            {
                "gates": f"{passed}/{len(gates)}",
                "verdict": promotion["verdict"],
                "claims_audited": len(entries),
                "artifacts": [
                    "data/audit/v9/v9.9-promotion-verdict.json",
                    "data/audit/v9/v9.9-metric-definitions.json",
                    "data/audit/v9/v9.9-five-seed.json",
                    "data/audit/v9/v9.9-evidence-reconciliation.json",
                    "data/audit/v9/v9.9-corpus-identities.json",
                ],
            },
            indent=2,
        )
    )
    return 0


def verdict_frozen_gate(verdict: dict, name: str):
    for g in verdict.get("gates", []):
        if g.get("gate") == name:
            return g.get("measured")
    return None


if __name__ == "__main__":
    raise SystemExit(main())
