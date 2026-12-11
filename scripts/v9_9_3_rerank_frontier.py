#!/usr/bin/env python3
"""V9.9.3 workstream B (B1) screening: how much ranking headroom does the artifact's
candidate-conditioned Cross-Attention reranker have, and does retraining it help?

The runtime ranks candidates as

    fast   = w0 * cos_centered + w1 * ms_q2c + w2 * ms_c2q - 0.65 * cmd_neg
    short  = top-k(fast)
    final  = fast + w3 * sigmoid(cross_logit - mean_cross(short))
                  + w4 * sigmoid(pair_app_logit) - 0.75 * cmd_neg

`crates/alr-serving/examples/v9_9_3_shortlist_dump.rs` records every candidate's
components (including the Cross-Attention logit of candidates production does not
rerank), so the same pools can be re-scored for any weight vector and shortlist size.

Protocol (mandate section 2): weights and K are selected **only** on the disjoint
calibration intents (`bank_cal`, `clinc_cal`); the unseen-intent evaluation partitions
are scored as a fixed policy and, separately, as a clearly-labelled retrospective
frontier. Everything here is exposed development evidence; protected final data is
never read.
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
CAL_SPLITS = ["bank_cal", "clinc_cal"]
EVAL_SPLITS = [
    "eval_bank",
    "eval_bank_paraphrase",
    "eval_clinc",
    "eval_clinc_paraphrase",
]


def load(path: Path) -> dict[str, list[dict]]:
    out: dict[str, list[dict]] = {}
    with path.open(encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            out.setdefault(row["split"], []).append(row)
    return out


def sigmoid(x: np.ndarray) -> np.ndarray:
    x = np.clip(x, -30.0, 30.0)
    return 1.0 / (1.0 + np.exp(-x))


def adaptive_k(k: int) -> int:
    return max(3, min(k, int(math.ceil(2.0 * math.sqrt(k)))))


def prep(rows: list[dict]) -> dict | None:
    present = [r for r in rows if r["group"] == "present" and r.get("gold")]
    if not present:
        return None
    if any(not r["candidates"] for r in present):
        raise ValueError("present split contains a record without any candidates")
    k = max(len(r["candidates"]) for r in present)
    n = len(present)
    keys = ("cc", "cos384", "mq", "mc", "cross", "pair", "ent", "con", "cmdneg")
    arr = {key: np.zeros((n, k), dtype=np.float64) for key in keys}
    gold_idx = np.full(n, -1, dtype=np.int64)
    gold_mask = np.zeros((n, k), dtype=bool)
    labels = [[""] * k for _ in range(n)]
    valid = np.zeros((n, k), dtype=bool)
    for i, r in enumerate(present):
        cands = r["candidates"]
        for j, c in enumerate(cands):
            for key in keys:
                arr[key][i, j] = c[key]
            labels[i][j] = c["label"]
            valid[i, j] = True
            if c["label"] == r["gold"]:
                gold_idx[i] = j
                gold_mask[i, j] = True
    for key in ("cmdneg",):
        arr[key][~valid] = 1.0
    arr["valid"] = valid
    arr["gold_idx"] = gold_idx
    arr["gold_mask"] = gold_mask
    arr["labels"] = labels
    arr["n_present"] = n
    return arr


def evaluate(d: dict, weights: tuple[float, float, float, float], top_k: int) -> dict:
    w0, w12, w3, w4 = weights
    n, k = d["cc"].shape
    kk = k if top_k <= 0 else min(top_k, k)
    fast = w0 * d["cc"] + w12 * d["mq"] + (w12 * 0.65) * d["mc"] - 0.65 * d["cmdneg"]
    fast = np.where(d["valid"], fast, -1e9)
    order = np.argsort(-fast, axis=1, kind="stable")
    short = order[:, :kk]
    rows = np.arange(n)[:, None]
    cross_s = d["cross"][rows, short]
    # Split pools can have different candidate counts. Padded columns are
    # never real candidates and must not alter the cross-logit centering.
    valid_s = d["valid"][rows, short]
    mean_cross = (cross_s * valid_s).sum(axis=1, keepdims=True) / valid_s.sum(
        axis=1, keepdims=True
    )
    final = fast.copy()
    final[rows, short] = (
        fast[rows, short]
        + w3 * sigmoid(cross_s - mean_cross)
        + w4 * sigmoid(d["pair"][rows, short])
        - 0.75 * d["cmdneg"][rows, short]
    )
    # The runtime keeps every shortlisted candidate above the non-shortlisted ones, so
    # top-1 is the argmax of the reranked shortlist.
    # Never let a padding column win, even when all real logits are negative.
    shortlisted_scores = np.where(valid_s, final[rows, short], -np.inf)
    best = short[np.arange(n), np.argmax(shortlisted_scores, axis=1)]
    hits = d["gold_mask"][np.arange(n), best]
    in_short = (d["gold_mask"][rows, short] & valid_s).any(axis=1)
    gold_in_pool = d["gold_mask"].any(axis=1)
    return {
        "n_present": int(n),
        "top1": round(float(hits.mean()), 6),
        "gold_in_shortlist": round(float(in_short.mean()), 6),
        "gold_in_pool": round(float(gold_in_pool.mean()), 6),
        "missing_gold_count": int((~gold_in_pool).sum()),
    }


def kk_for(d: dict, name: str) -> int:
    k = d["cc"].shape[1]
    if name == "adaptive":
        return adaptive_k(k)
    if name == "full_pool":
        return 0
    return int(name.split("_")[1])


def evaluate_cross_only(d: dict) -> dict:
    # Missing candidates have zero-filled logits in the source dump, which
    # cannot be compared to real negative scores without a validity mask.
    best = np.argmax(np.where(d["valid"], d["cross"], -np.inf), axis=1)
    hits = d["gold_mask"][np.arange(d["n_present"]), best]
    return {"n_present": d["n_present"], "top1": round(float(hits.mean()), 6)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", default="data/audit/v9/v9.9.3/shortlists-seed104.jsonl")
    ap.add_argument("--artifact", default="models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1")
    ap.add_argument("--out", default="data/audit/v9/v9.9.3/workstream-b-ranking-headroom.json")
    ap.add_argument("--label", default="committed candidate seed104")
    args = ap.parse_args()

    splits = load(ROOT / args.input)
    prepped = {s: prep(rows) for s, rows in splits.items()}
    prepped = {s: d for s, d in prepped.items() if d is not None}
    raw = (ROOT / args.artifact).read_bytes()
    spec_len = int.from_bytes(raw[14:18], "little")
    spec = json.loads(raw[18 : 18 + spec_len].decode("utf-8"))
    gate = spec["v95"]["choice_gate"]
    art = [float(x) for x in gate["rank_weights"]]
    art_k = int(gate["rerank_top_k"])

    grid_w0 = (0.9, 1.15, 1.25, 1.4)
    grid_w12 = (0.04, 0.08, 0.12, 0.24)
    grid_w3 = (0.0, 0.3, 0.65, 1.0, 2.0, 4.0, 8.0, 16.0)
    grid_w4 = (0.0, 0.25, 0.55)
    shortlists = ("full_pool", "top_14", "top_10", "top_5", "top_3", "adaptive")

    def cal_macro(w, name) -> float:
        vals = [evaluate(prepped[s], w, kk_for(prepped[s], name))["top1"] for s in CAL_SPLITS if s in prepped]
        return float(np.mean(vals)) if vals else 0.0

    # Selection strictly on calibration intents.
    best = None
    for name in shortlists:
        for w0 in grid_w0:
            for w12 in grid_w12:
                for w3 in grid_w3:
                    for w4 in grid_w4:
                        w = (w0, w12, w3, w4)
                        m = cal_macro(w, name)
                        if best is None or m > best["cal_macro_top1"] + 1e-9:
                            best = {"weights": w, "shortlist": name, "cal_macro_top1": m}
    sel = tuple(best["weights"])

    def run(w, name) -> dict:
        return {
            s: evaluate(prepped[s], w, kk_for(prepped[s], name))
            for s in CAL_SPLITS + EVAL_SPLITS
            if s in prepped
        }

    fixed = run(sel, best["shortlist"])
    current = run((art[0], art[1], art[3], art[4]), f"top_{art_k}")

    # Retrospective frontier on the evaluation partitions (diagnostic upper bound only).
    retro = None
    for name in shortlists:
        for w0 in grid_w0:
            for w12 in grid_w12:
                for w3 in grid_w3:
                    for w4 in grid_w4:
                        w = (w0, w12, w3, w4)
                        vals = [
                            evaluate(prepped[s], w, kk_for(prepped[s], name))["top1"]
                            for s in EVAL_SPLITS
                            if s in prepped
                        ]
                        if not vals:
                            continue
                        m = float(np.mean(vals))
                        if retro is None or m > retro["macro_top1"] + 1e-9:
                            retro = {"weights": w, "shortlist": name, "macro_top1": m}
    retro_run = run(tuple(retro["weights"]), retro["shortlist"])

    # The reranker alone: rank the whole pool by the Cross-Attention logit.
    cross_only = {}
    for s, d in prepped.items():
        cross_only[s] = evaluate_cross_only(d)

    curve = {
        s: {name: evaluate(prepped[s], sel, kk_for(prepped[s], name))["top1"] for name in shortlists}
        for s in ["bank_cal", "eval_bank", "clinc_cal", "eval_clinc"]
        if s in prepped
    }

    eb = fixed.get("eval_bank", {})
    ce = fixed.get("eval_clinc", {})
    out = {
        "schema": 1,
        "round": "v9.9.3",
        "workstream": "B1_reranker_ranking_headroom",
        "artifact_under_test": {"label": args.label, "path": args.artifact, "rank_weights": art, "rerank_top_k": art_k},
        "question": (
            "Is the learned candidate-conditioned Cross-Attention reranker a better discriminator "
            "than the bi-encoder term it is added to, and what unseen-intent top-1 does it reach "
            "when it is allowed to drive the ranking?"
        ),
        "evidence_class": {
            "exposed_development_evidence": True,
            "protected_final_data_used": False,
            "selection_partitions": CAL_SPLITS,
            "report_partitions": EVAL_SPLITS,
            "fixed_policy_vs_frontier": (
                "`fixed_policy` re-scores the evaluation partitions with weights and K selected on "
                "the calibration intents only. `retrospective_frontier` is the best weight vector on "
                "the evaluation partitions themselves -- a diagnostic upper bound, never a candidate."
            ),
        },
        "selection": best,
        "fixed_policy": fixed,
        "retrospective_frontier": {**retro, "scores": retro_run},
        "current_artifact_policy": current,
        "cross_logit_only_full_pool": cross_only,
        "shortlist_curve_selected_weights": curve,
        "interpretation": (
            f"Selected on the calibration intents only ({best['cal_macro_top1']:.4f} macro top-1, "
            f"{best['shortlist']}, weights {sel}), the reranker reaches {eb.get('top1')} Banking77 "
            f"top-1 and {ce.get('top1')} CLINC150 top-1, versus {current.get('eval_bank', {}).get('top1')} "
            f"/ {current.get('eval_clinc', {}).get('top1')} for the artifact's own policy. Ranking by the "
            f"Cross-Attention logit alone reaches {cross_only.get('eval_bank', {}).get('top1')} / "
            f"{cross_only.get('eval_clinc', {}).get('top1')}. The retrospective evaluation frontier is "
            f"{retro['macro_top1']:.4f} macro top-1 ({retro['shortlist']}, {retro['weights']})."
        ),
    }
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: out[k] for k in ("selection", "current_artifact_policy", "cross_logit_only_full_pool")}, indent=2))
    print(out["interpretation"])
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
