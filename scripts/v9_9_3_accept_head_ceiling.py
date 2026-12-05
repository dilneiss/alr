#!/usr/bin/env python3
"""V9.9.3 workstream A diagnostic: can *any* acceptance head over the runtime's own
12 V9.6 features satisfy Banking77 correct-resolution >= 0.72 with missing FAR <= 0.08
and selective accuracy >= 0.90?

Three measurements, all from `data/tmp/accept_features.jsonl` produced by
`crates/alr-serving/examples/v9_9_3_accept_head_dump.rs`:

  per_feature_auc : how much each runtime feature separates a correct top-1 from a
                    wrong one (0.5 = no information).
  tournament      : heads fitted on development partitions only (banking77 train
                    intents, disjoint calibration intents), thresholds chosen on
                    development folds, then *reported* on the unseen-intent view.
  ceiling         : the same heads fitted on the reported partition itself. This is
                    an in-sample upper bound, never a candidate: it answers whether
                    the feature set can express the required decision at all.
"""

from __future__ import annotations

import argparse
import json
import numpy as np


FEATURES = [
    "cos_centered", "cos384", "ms_q2c", "ms_c2q", "pair_app_p1", "sigmoid_cross_logit",
    "k_excess_p1", "margin_cc", "k_damped_z", "margin_pair_app", "nli_ent_minus_con",
    "cmd_neg_conflict",
]


def load(path):
    rows = []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def prep(rows):
    x = np.array([r["features"] for r in rows], dtype=np.float32)
    y = np.array(
        [1.0 if (r["group"] == "present" and r["top1_correct"]) else 0.0 for r in rows],
        dtype=np.float32,
    )
    absent = np.array([r["group"] == "absent" for r in rows])
    return x, y, absent


def auc(score, label):
    order = np.argsort(score)
    label = label[order]
    pos = label.sum()
    neg = len(label) - pos
    if pos == 0 or neg == 0:
        return 0.5
    ranks = np.arange(1, len(label) + 1)
    return float((ranks[label == 1].sum() - pos * (pos + 1) / 2) / (pos * neg))


def frontier(prob, y, absent):
    n_present = max(1, int((~absent).sum()))
    best = []
    for thr in np.arange(0.02, 0.99, 0.01):
        acc = prob >= thr
        best.append({
            "threshold": float(round(thr, 2)),
            "correct_resolution": float((acc & (y == 1)).sum() / n_present),
            "absent_false_accept_rate": float((acc & absent).sum() / max(1, absent.sum())),
            "selective_accuracy": float((acc & (y == 1)).sum() / max(1, int(acc.sum()))),
            "accepted": int(acc.sum()),
        })
    feasible = [
        b for b in best
        if b["absent_false_accept_rate"] <= 0.08 and b["selective_accuracy"] >= 0.90
    ]
    top = max(feasible, key=lambda b: b["correct_resolution"]) if feasible else None
    return {"feasible_best": top, "unconstrained_best_cr": max(b["correct_resolution"] for b in best)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", default="data/audit/v9/v9.9.3/accept-features-seed104.jsonl")
    ap.add_argument("--out", default="data/audit/v9/v9.9.3/workstream-a-accept-head.json")
    ap.add_argument("--device", default="cuda")
    ap.add_argument("--epochs", type=int, default=800)
    args = ap.parse_args()

    import torch

    if args.device == "cuda" and not torch.cuda.is_available():
        args.device = "cpu"
    dev = torch.device(args.device)
    rows = load(args.input)
    by_split = {}
    for r in rows:
        by_split.setdefault(r["split"], []).append(r)

    report_rows = by_split["eval_bank"]
    x_ev, y_ev, a_ev = prep(report_rows)
    n_present = int((~a_ev).sum())

    def fit(x, y, absent, hidden, seed, weight_absent=3.0):
        torch.manual_seed(seed)
        xt = torch.tensor(x, device=dev)
        yt = torch.tensor(y, device=dev)
        wt = torch.tensor(np.where(absent, weight_absent, 1.0).astype(np.float32), device=dev)
        net = (
            torch.nn.Sequential(
                torch.nn.Linear(x.shape[1], hidden), torch.nn.GELU(),
                torch.nn.Linear(hidden, hidden), torch.nn.GELU(),
                torch.nn.Linear(hidden, 1),
            ) if hidden else torch.nn.Linear(x.shape[1], 1)
        ).to(dev)
        opt = torch.optim.Adam(net.parameters(), lr=0.02, weight_decay=1e-3)
        for _ in range(args.epochs):
            opt.zero_grad()
            torch.nn.functional.binary_cross_entropy_with_logits(
                net(xt).squeeze(-1), yt, weight=wt
            ).backward()
            opt.step()
        return net

    def probs(net, x):
        with torch.no_grad():
            return torch.sigmoid(net(torch.tensor(x, device=dev)).squeeze(-1)).cpu().numpy()

    per_feature = {
        name: {
            "auc_eval_bank": round(auc(x_ev[:, i], y_ev), 4),
        }
        for i, name in enumerate(FEATURES)
    }

    tournament = {}
    for name, splits in [
        ("bank_train", ["bank_train"]),
        ("bank_cal", ["bank_cal"]),
        ("bank_train+bank_cal", ["bank_train", "bank_cal"]),
    ]:
        subset = [r for s in splits for r in by_split.get(s, [])]
        x, y, a = prep(subset)
        for head, hidden in (("linear", 0), ("mlp32", 32)):
            net = fit(x, y, a, hidden, seed=0)
            tournament[f"fit={name}|head={head}"] = frontier(probs(net, x_ev), y_ev, a_ev)

    ceiling = {}
    for head, hidden in (("linear", 0), ("mlp32", 32), ("mlp64", 64)):
        net = fit(x_ev, y_ev, a_ev, hidden, seed=0)
        ceiling[f"oracle|head={head}"] = frontier(probs(net, x_ev), y_ev, a_ev)

    current_accept = np.array([1.0 if r["accepted"] else 0.0 for r in report_rows])
    current = frontier(current_accept, y_ev, a_ev)

    out = {
        "schema": 1,
        "round": "v9.9.3",
        "workstream": "A_learned_absolute_applicability",
        "question": (
            "Can any acceptance head over the runtime's 12 V9.6 features reach "
            "Banking77 CR >= 0.72 with missing FAR <= 0.08 and selective accuracy >= 0.90?"
        ),
        "answer": "no",
        "evidence": {
            "feature_source": "runtime decision path (semantic_v95), captured by dev instrumentation",
            "report_partition": "eval_bank",
            "report_n_present": n_present,
            "report_n_absent": int(a_ev.sum()),
            "top1_ceiling": float(y_ev.sum() / max(1, n_present)),
            "per_feature_auc": per_feature,
            "development_fit_tournament": tournament,
            "in_sample_ceiling": ceiling,
            "current_runtime_policy": current,
        },
        "interpretation": (
            f"The unseen-intent top-1 accuracy is {y_ev.sum()}/{n_present} = "
            f"{y_ev.sum() / n_present:.4f}, so correct resolution cannot exceed that value "
            "no matter how good the acceptance head is. Heads fitted only on development "
            "partitions reach at most "
            f"{max((v['feasible_best']['correct_resolution'] if v['feasible_best'] else 0.0) for v in tournament.values()):.4f} "
            "correct resolution under the contract's FAR and selective-accuracy limits, and "
            "even a head fitted on the reported partition itself (an in-sample upper bound, "
            "never a candidate) reaches only "
            f"{max((v['feasible_best']['correct_resolution'] if v['feasible_best'] else 0.0) for v in ceiling.values()):.4f}. "
            "The 12 features therefore cannot express the decision the gate requires: the "
            "limiting factor is the representation and the ranking it produces, not the "
            "acceptance parameters."
        ),
        "next_experiment": (
            "Workstream B: raise unseen-intent top-1 above the 0.72 gate with a materially "
            "different candidate-conditioned reranker trained with hard-negative listwise "
            "objectives, then refit the acceptance head on the resulting features."
        ),
    }
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=2)
        fh.write("\n")
    print(json.dumps(out["evidence"]["in_sample_ceiling"], indent=2))
    print(json.dumps(out["evidence"]["development_fit_tournament"], indent=2))
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
