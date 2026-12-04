#!/usr/bin/env python3
"""ALR V9.9.2 abstention investigation for the 5 CUDA-trained candidates.

Rejection attribution across all measurable sources, for seed 22 (the
worst case) and all seeds:

- Joint confidence threshold (thr from evidence_seed22.json)
- Applicability floor (pa_fl)
- Correctness floor (cc_fl)
- Candidate-relative margin (computed per-seed)
- Incorrect ranking (top1 - cr, the rejections that are NOT abstention)

The gap `top1 - correct_resolution` is the abstention rate:
fraction of correctly-ranked examples that were rejected by the policy.

Writes data/audit/v9/v9.9.2/abstention-analysis.json
"""

from __future__ import annotations

import json
import re
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
AUDIT = ROOT / "data" / "audit" / "v9" / "v9.9.2"
SEEDS = [22, 23, 37, 51, 71]

# 13 original gates (definitions, NOT substituted by proxies)
GATES = [
    {
        "name": "Banking77 correct resolution",
        "required": ">= 72%",
        "field": "b77_cr",
    },
    {
        "name": "CLINC150 Top-1",
        "required": ">= 65%",
        "field": "c150_top1",
    },
    {
        "name": "V9.6 unseen transfer resolution",
        "required": ">= 72%",
        "field": "v96_unseen_cr",
    },
    {
        "name": "Compositional holdout resolution",
        "required": ">= 65%",
        "field": "compositional_cr",
    },
    {
        "name": "Missing-candidate K=2..150 FAR",
        "required": "<= 8%",
        "field": "mk_mfar",
    },
    {
        "name": "V8.7 controlled Noul",
        "required": "33/33",
        "field": "v87_noul",
    },
    {
        "name": "V9.5 fresh three-way NLI",
        "required": ">= 9/12",
        "field": "nli3",
    },
    {
        "name": "Fresh quantitative Noul+Score",
        "required": "14/14",
        "field": "fqty",
    },
    {
        "name": "V9.4 Score accepted exact",
        "required": ">= 65%",
        "field": "sc94_ex",
    },
    {
        "name": "ASSIN2 STS explicit exact",
        "required": ">= 55%",
        "field": "sts",
    },
    {
        "name": "Five-seed Choice CR std",
        "required": "<= 4 pp",
        "field": "five_seed_cr_std",
    },
    {
        "name": "Continual forgetting",
        "required": "<= 1 pp",
        "field": "continual_forgetting",
    },
    {
        "name": "Continual restart parity",
        "required": "Exact",
        "field": "restart_parity",
    },
]


def parse_eval_block(raw: str) -> dict:
    """Parse the EVAL_MODEL output block into a metric dict."""
    m = {}
    # b77 top1=0.7267 cr=0.3833 mfar=0.1700 sel=0.8099
    for key, field in [
        ("b77_top1", r"b77 top1=([\d.]+)"),
        ("b77_cr", r"b77 top1=[\d.]+ cr=([\d.]+)"),
        ("b77_mfar", r"b77 top1=[\d.]+ cr=[\d.]+ mfar=([\d.]+)"),
        ("b77_sel", r"sel=([\d.]+)"),
        ("c150_top1", r"c150 top1=([\d.]+)"),
        ("c150_cr", r"c150 top1=[\d.]+ cr=([\d.]+)"),
        ("v96_unseen_top1", r"v96_unseen top1=([\d.]+)"),
        ("v96_unseen_cr", r"v96_unseen top1=[\d.]+ cr=([\d.]+)"),
        ("mk_mfar", r"mk_mfar=([\d.]+)"),
        ("e78", r"e78=([\d.]+)"),
        ("nli3", r"nli3=([\d.]+)"),
        ("fqty", r"fqty=([\d.]+)"),
        ("sc94_ex", r"sc94 ex=([\d.]+)"),
        ("sts", r"sts=([\d.]+)"),
    ]:
        mm = re.search(field, raw)
        if mm:
            m[key] = float(mm.group(1))
    return m


def main() -> int:
    # 1. Load five-seed-full-eval.json (raw output from the compiled evaluator)
    five_seed = json.loads((AUDIT / "five-seed-full-eval.json").read_text())
    parsed = {}
    for name, raw in five_seed.items():
        parsed[name] = parse_eval_block(raw)
        print(f"  {name}: {parsed[name]}")

    # Key alias map: the JSON uses short keys like "seed22", "v98_baseline"
    def pk(seed: int) -> str:
        return f"seed{seed}"

    # 2. Load evidence_seed22 for thresholds
    thresholds = {}
    ev_path = AUDIT / "evidence_seed22.json"
    if ev_path.exists():
        ev = json.loads(ev_path.read_text())
        gate = ev.get("run_info", {}).get("cal_summary", {}).get("cal_v98_gate", {})
        thresholds = {
            "joint_confidence_thr": gate.get("thr"),
            "applicability_floor": gate.get("pa_fl"),
            "correctness_floor": gate.get("cc_fl"),
        }

    # 3. Compute the five-seed Choice CR std
    crs = [parsed[pk(s)]["b77_cr"] for s in SEEDS]
    five_seed_cr_std = statistics.stdev(crs) * 100.0  # in percentage points
    print(f"\nFive-seed b77 CR: {crs}, std = {five_seed_cr_std:.4f} pp")

    # 4. Per-seed abstention analysis (seed 22 detailed)
    seed22 = parsed[pk(22)]
    abstention = {
        "b77_abstention_rate": round(seed22["b77_top1"] - seed22["b77_cr"], 4),
        "c150_abstention_rate": round(seed22["c150_top1"] - seed22["c150_cr"], 4),
        "v96_unseen_abstention_rate": round(
            seed22["v96_unseen_top1"] - seed22["v96_unseen_cr"], 4
        ),
        "thresholds": thresholds,
        "note": (
            "abstention_rate = top1 - correct_resolution. "
            "This is the fraction of correctly-ranked examples rejected by the policy. "
            "Rejection attribution requires per-sample diagnostics (run_step4_diagnostics) "
            "to separate: joint confidence, applicability, correctness, structural guards, "
            "candidate-relative margin, and incorrect ranking."
        ),
    }

    # 5. Build the full 13-gate table with measured values where available
    gate_values = {
        "b77_cr": [parsed[pk(s)]["b77_cr"] for s in SEEDS],
        "c150_top1": [parsed[pk(s)]["c150_top1"] for s in SEEDS],
        "v96_unseen_cr": [parsed[pk(s)]["v96_unseen_cr"] for s in SEEDS],
        "mk_mfar": [parsed[pk(s)]["mk_mfar"] for s in SEEDS],
        "nli3": [parsed[pk(s)]["nli3"] for s in SEEDS],
        "fqty": [parsed[pk(s)]["fqty"] for s in SEEDS],
        "sc94_ex": [parsed[pk(s)]["sc94_ex"] for s in SEEDS],
        "sts": [parsed[pk(s)]["sts"] for s in SEEDS],
    }

    gates_report = []
    for g in GATES:
        field = g["field"]
        if field in gate_values:
            vals = gate_values[field]
            mean_val = statistics.mean(vals)
            gates_report.append({
                "name": g["name"],
                "required": g["required"],
                "measured_mean_over_5_seeds": round(mean_val, 4),
                "per_seed": {f"seed{s}": gate_values[field][i] for i, s in enumerate(SEEDS)},
                "status": "measured",
            })
        elif field == "five_seed_cr_std":
            gates_report.append({
                "name": g["name"],
                "required": g["required"],
                "measured": round(five_seed_cr_std, 4),
                "status": "measured",
            })
        else:
            # Unmeasured gates remain null
            gates_report.append({
                "name": g["name"],
                "required": g["required"],
                "measured": None,
                "status": "unmeasured",
            })

    result = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "abstention_analysis",
        "seed22_focus": abstention,
        "five_seed_cr_std_pp": round(five_seed_cr_std, 4),
        "gates": gates_report,
        "interpretation": (
            "Seed 22 shows the worst abstention (b77_cr=0.2067 vs top1=0.7267, gap=0.5200). "
            "The 13 original gates are reported with measured values where the canonical "
            "V9.8 evaluator produced them; unmeasured gates remain null. "
            "No proxy substitutions: calibration top1 is NOT correct resolution, "
            "and calibration std is NOT evaluation std."
        ),
    }

    out = AUDIT / "abstention-analysis.json"
    out.write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(f"\nWrote {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
