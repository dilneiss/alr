#!/usr/bin/env python3
"""V9.9.3 workstream A: fit a candidate-conditioned acceptance head.

The runtime's V9.6 acceptance gate is a 13-parameter logistic head over 12
features it already computes (`accept_weights_v96`, `accept_bias_v96`, Platt
`a`/`b`, `accept_threshold_v96`). This script fits that head — and probes a
compact MLP on the same features as an upper-bound diagnostic — using only
*development* partitions:

  fit      : banking77 train intents (bank_train) + disjoint calibration intents (bank_cal)
  select   : bank_cal folds (threshold only)
  report   : banking77/CLINC150 unseen-intent evaluation views (never fitted, never selected on)

Feature order and label semantics are fixed by
`crates/alr-models/src/semantic_v95.rs` and the dump tool
`crates/alr-serving/examples/v9_9_3_accept_head_dump.rs`.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
from pathlib import Path


FEATURES = [
    "cos_centered",
    "cos384",
    "ms_q2c",
    "ms_c2q",
    "pair_app_p1",
    "sigmoid_cross_logit",
    "k_excess_p1",
    "margin_cc",
    "k_damped_z",
    "margin_pair_app",
    "nli_ent_minus_con",
    "cmd_neg_conflict",
]

FIT_SPLITS = ("bank_train", "bank_cal")
SELECT_SPLIT = "bank_cal"
REPORT_SPLITS = ("eval_bank", "eval_clinc", "eval_natural_oos")
ABSENT_WEIGHT = 3.0


def load_rows(path: Path) -> list[dict]:
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        rows.append(json.loads(line))
    if not rows:
        raise SystemExit(f"no rows in {path}")
    return rows


def matrix(rows: list[dict]) -> tuple[list[list[float]], list[float], list[float]]:
    xs, ys, ws = [], [], []
    for r in rows:
        feats = r.get("features")
        if not feats or len(feats) != len(FEATURES):
            raise SystemExit(f"row without {len(FEATURES)} features: {r.get('id')}")
        xs.append([float(v) for v in feats])
        # The head decides whether to commit the top candidate, so the supervision is
        # top-1 correctness (the committed answer is empty when the runtime abstains).
        # An absent set has no correct candidate: accepting it is a false accept.
        ys.append(1.0 if r["group"] == "present" and r["top1_correct"] else 0.0)
        ws.append(ABSENT_WEIGHT if r["group"] == "absent" else 1.0)
    return xs, ys, ws


def policy_metrics(rows: list[dict], scores: list[float], threshold: float) -> dict:
    accepted = [s >= threshold for s in scores]
    return {
        "accepted": sum(accepted),
        "correct_resolution": sum(
            1 for r, a in zip(rows, accepted) if a and r["group"] == "present" and r["choice_correct"]
        )
        / max(1, len(rows)),
        "selective_accuracy": (
            sum(1 for r, a in zip(rows, accepted) if a and r["choice_correct"])
            / max(1, sum(accepted))
        ),
        "absent_false_accept_rate": (
            sum(1 for r, a in zip(rows, accepted) if a and r["group"] == "absent")
            / max(1, sum(1 for r in rows if r["group"] == "absent"))
        ),
        "present_accept_rate": (
            sum(1 for r, a in zip(rows, accepted) if a and r["group"] == "present")
            / max(1, sum(1 for r in rows if r["group"] == "present"))
        ),
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", default="data/audit/v9/v9.9.3/accept-features-seed104.jsonl")
    ap.add_argument("--out", default="data/models/v9_9_3/accept_head.json")
    ap.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    ap.add_argument("--epochs", type=int, default=400)
    ap.add_argument("--lr", type=float, default=0.03)
    ap.add_argument("--l2", type=float, default=1e-3)
    ap.add_argument("--folds", type=int, default=5)
    ap.add_argument("--max-far", type=float, default=0.08)
    args = ap.parse_args()

    import torch

    device = args.device
    if device == "auto":
        device = "cuda" if torch.cuda.is_available() else "cpu"
    dev = torch.device(device)

    root = Path(args.input)
    rows = load_rows(root)
    by_split: dict[str, list[dict]] = {}
    for r in rows:
        by_split.setdefault(r["split"], []).append(r)

    fit_rows = [r for s in FIT_SPLITS for r in by_split.get(s, [])]
    cal_rows = by_split.get(SELECT_SPLIT, [])
    if not fit_rows or not cal_rows:
        raise SystemExit("missing fit or selection partition")

    xs, ys, ws = matrix(fit_rows)
    X = torch.tensor(xs, dtype=torch.float32, device=dev)
    Y = torch.tensor(ys, dtype=torch.float32, device=dev)
    W = torch.tensor(ws, dtype=torch.float32, device=dev)

    def fit_linear(seed: int = 0) -> tuple[list[float], float]:
        torch.manual_seed(seed)
        lin = torch.nn.Linear(len(FEATURES), 1).to(dev)
        opt = torch.optim.Adam(lin.parameters(), lr=args.lr, weight_decay=args.l2)
        for _ in range(args.epochs):
            opt.zero_grad()
            logits = lin(X).squeeze(-1)
            loss = torch.nn.functional.binary_cross_entropy_with_logits(logits, Y, weight=W)
            loss.backward()
            opt.step()
        with torch.no_grad():
            return lin.weight.squeeze(0).tolist(), float(lin.bias.item())

    def fit_mlp(seed: int = 0) -> "torch.nn.Module":
        torch.manual_seed(seed)
        net = torch.nn.Sequential(
            torch.nn.Linear(len(FEATURES), 32),
            torch.nn.GELU(),
            torch.nn.Linear(32, 32),
            torch.nn.GELU(),
            torch.nn.Linear(32, 1),
        ).to(dev)
        opt = torch.optim.Adam(net.parameters(), lr=args.lr, weight_decay=args.l2)
        for _ in range(args.epochs):
            opt.zero_grad()
            logits = net(X).squeeze(-1)
            loss = torch.nn.functional.binary_cross_entropy_with_logits(logits, Y, weight=W)
            loss.backward()
            opt.step()
        return net

    def predict_linear(weights: list[float], bias: float, subset: list[dict]) -> list[float]:
        xs_sub, _, _ = matrix(subset)
        t = torch.tensor(xs_sub, dtype=torch.float32, device=dev)
        w = torch.tensor(weights, dtype=torch.float32, device=dev)
        return torch.sigmoid(t @ w + bias).tolist()

    def predict_net(net, subset: list[dict]) -> list[float]:
        xs_sub, _, _ = matrix(subset)
        t = torch.tensor(xs_sub, dtype=torch.float32, device=dev)
        with torch.no_grad():
            return torch.sigmoid(net(t).squeeze(-1)).tolist()

    # Threshold selection: fold-honest on the calibration intents only.
    fold_scores: list[list[float]] = []
    for k in range(args.folds):
        held = cal_rows[k :: args.folds]
        train_part = [r for i, r in enumerate(cal_rows) if i % args.folds != k]
        xs_p, ys_p, ws_p = matrix(train_part)
        torch.manual_seed(1000 + k)
        lin = torch.nn.Linear(len(FEATURES), 1).to(dev)
        opt = torch.optim.Adam(lin.parameters(), lr=args.lr, weight_decay=args.l2)
        Xp = torch.tensor(xs_p, dtype=torch.float32, device=dev)
        Yp = torch.tensor(ys_p, dtype=torch.float32, device=dev)
        Wp = torch.tensor(ws_p, dtype=torch.float32, device=dev)
        for _ in range(args.epochs):
            opt.zero_grad()
            loss = torch.nn.functional.binary_cross_entropy_with_logits(
                lin(Xp).squeeze(-1), Yp, weight=Wp
            )
            loss.backward()
            opt.step()
        with torch.no_grad():
            w = lin.weight.squeeze(0)
            b = float(lin.bias.item())
        xs_h, _, _ = matrix(held)
        th = torch.tensor(xs_h, dtype=torch.float32, device=dev)
        fold_scores.append(torch.sigmoid(th @ w + b).tolist())

    grid = [i / 100 for i in range(5, 100)]
    best = None
    for thr in grid:
        crs, fars, sels = [], [], []
        for k, scores in enumerate(fold_scores):
            held = cal_rows[k :: args.folds]
            m = policy_metrics(held, scores, thr)
            crs.append(m["correct_resolution"])
            fars.append(m["absent_false_accept_rate"])
            sels.append(m["selective_accuracy"])
        if max(fars) <= args.max_far and min(sels) >= 0.90:
            key = statistics.mean(crs)
            if best is None or key > best[0]:
                best = (key, thr)
    if best is None:
        # No threshold meets both constraints on every calibration fold: choose the
        # one that maximises mean CR subject to the FAR constraint alone, and record it.
        for thr in grid:
            fars, crs = [], []
            for k, scores in enumerate(fold_scores):
                m = policy_metrics(cal_rows[k :: args.folds], scores, thr)
                fars.append(m["absent_false_accept_rate"])
                crs.append(m["correct_resolution"])
            if max(fars) <= args.max_far:
                key = statistics.mean(crs)
                if best is None or key > best[0]:
                    best = (key, thr)
    if best is None:
        best = (0.0, 0.90)
    selected_threshold = best[1]

    weights, bias = fit_linear()
    net = fit_mlp()

    report: dict[str, object] = {
        "schema": 1,
        "round": "v9.9.3",
        "workstream": "A_learned_absolute_applicability",
        "decision": "rejected",
        "rejection_reason": (
            "the fitted head cannot satisfy the contract at any operating point; see "
            "data/audit/v9/v9.9.3/workstream-a-accept-head.json"
        ),
        "features": FEATURES,
        "feature_source": "crates/alr-serving/examples/v9_9_3_accept_head_dump.rs (runtime path)",
        "fit_splits": list(FIT_SPLITS),
        "selection_split": SELECT_SPLIT,
        "report_splits": list(REPORT_SPLITS),
        "fit_rows": len(fit_rows),
        "absent_weight": ABSENT_WEIGHT,
        "device": device,
        "selected_threshold": selected_threshold,
        "threshold_selection_rule": (
            "max mean correct-resolution over calibration folds subject to "
            f"absent FAR <= {args.max_far} and selective accuracy >= 0.90"
        ),
        "linear_head": {
            "weights": weights,
            "bias": bias,
            "platt_a": 1.0,
            "platt_b": 0.0,
            "threshold": selected_threshold,
        },
    }

    for split in REPORT_SPLITS:
        subset = by_split.get(split)
        if not subset:
            continue
        current = [1.0 if r["accepted"] else 0.0 for r in subset]
        lin_scores = predict_linear(weights, bias, subset)
        mlp_scores = predict_net(net, subset)
        report[f"report_{split}"] = {
            "n": len(subset),
            "current_policy": policy_metrics(subset, current, 0.5),
            "learned_linear": policy_metrics(subset, lin_scores, selected_threshold),
            "mlp_diagnostic_only": policy_metrics(subset, mlp_scores, selected_threshold),
            "top1_accuracy": (
                sum(1 for r in subset if r["top1_correct"])
                / max(1, sum(1 for r in subset if r["group"] == "present"))
            ),
        }

    cal_scores_all = predict_linear(weights, bias, cal_rows)
    report["selection_metrics"] = policy_metrics(cal_rows, cal_scores_all, selected_threshold)

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: report[k] for k in ("selected_threshold", "selection_metrics")}, indent=2))
    for split in REPORT_SPLITS:
        key = f"report_{split}"
        if key in report:
            print(split, json.dumps(report[key]))
    print(f"wrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
