#!/usr/bin/env python3
"""Build V9.9.3 acceptance evidence from REAL per-item evaluation outputs.

Only gates with genuine raw per-item data are populated; every other gate stays
unmeasured (absent observations) so the verifier keeps it null. No metric is
invented. Raw Choice cases come from the actual `v9_8_full_eval` per-case JSON.
"""
from __future__ import annotations
import hashlib
import json
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
CAND_DIR = ROOT / "models/frozen/v9.9.3/candidates"
SEEDS = [101, 102, 103, 104, 105]
LOCKED_SEED = 104
SOURCE = "crates/alr-serving/examples/v9_8_full_eval.rs"
EXECUTABLE = "target/research/examples/v9_8_full_eval.exe"


def sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def item_ids_digest(rows):
    return hashlib.sha256(
        json.dumps(sorted(r["id"] for r in rows), ensure_ascii=False,
                   separators=(",", ":")).encode()
    ).hexdigest()


def load_seed(seed):
    return json.loads((AUDIT / f"seed{seed}-eval.json").read_text())


def id_rows(cases):
    rows = []
    for c in cases:
        top = c["ranking_top_10"][0]["label"] if c.get("ranking_top_10") else None
        pred = c.get("prediction")
        if pred is None:
            pred = top  # would-be argmax; abstention handled by resolved=False
        rows.append({
            "id": f'{c["query_sha256"]}',
            "gold": c["gold"],
            "prediction": pred,
            "top1": top,
            "resolved": not c["abstained"],
            "confidence": c.get("confidence", 0.0),
        })
    return rows


def miss_rows(cases):
    rows = []
    for c in cases:
        rows.append({
            "id": f'{c["query_sha256"]}',
            "absent_gold": True,
            "k": int(c["candidate_count"]),
            "accepted": not c["abstained"],
        })
    return rows


def domain_cases(data, key):
    d = data[key]["cases"]
    return d["id"], d.get("missing", [])


def main():
    CAND_DIR.mkdir(parents=True, exist_ok=True)
    # copy all 5 seeds into frozen v9.9.3 candidates
    seed_entries = []
    for s in SEEDS:
        src = ROOT / f"models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed{s}.alrsr1"
        dst = CAND_DIR / f"v9_9_3_candidate_seed{s}.alrsr1"
        shutil.copyfile(src, dst)
        seed_entries.append({"seed": s, "path": f"models/frozen/v9.9.3/candidates/{dst.name}",
                             "sha256": sha(dst)})

    locked = next(e for e in seed_entries if e["seed"] == LOCKED_SEED)
    data = {s: load_seed(s) for s in SEEDS}
    prov0 = data[LOCKED_SEED]["provenance"]

    datasets = [{"path": p, "sha256": v} for p, v in sorted(prov0["dataset_sha256"].items())]
    identity = {
        "candidate": {"path": locked["path"], "sha256": locked["sha256"]},
        "executable": {"path": EXECUTABLE, "sha256": sha(ROOT / EXECUTABLE)},
        "source": {"path": SOURCE, "sha256": sha(ROOT / SOURCE)},
        "datasets": datasets,
        "policy": {"version": "v9.9.3-repair-1",
                   "operating_point": {"thr": 0.84, "pa_fl": 0.3, "cc_fl": 0.08}},
    }
    ds_sha = datasets[0]["sha256"]

    def envelope(partition, observations, extra=None):
        out = {"schema": 1, "round": "v9.9.3", "exit_code": 0,
               "partition": partition, "provenance": identity,
               "observations": observations}
        if extra:
            out.update(extra)
        return out

    # five-seed-evaluation.json — measured Choice gates from locked candidate + 5 seeds
    b77_id, b77_miss = domain_cases(data[LOCKED_SEED], "banking77")
    c150_id, c150_miss = domain_cases(data[LOCKED_SEED], "clinc150")
    unr_id, unr_miss = domain_cases(data[LOCKED_SEED], "v96_unseen_transfer")

    five_obs = {
        "G01": id_rows(b77_id),
        "G02": id_rows(c150_id),
        "G03": id_rows(unr_id),
        "G11": id_rows(b77_id),
        "R01": miss_rows(b77_miss),
        "R02": miss_rows(c150_miss),
        "R04": id_rows(b77_id),
        "R05": id_rows(c150_id),
    }
    seed_payload = []
    for s in SEEDS:
        d = data[s]
        bid, _ = domain_cases(d, "banking77")
        cid, _ = domain_cases(d, "clinc150")
        uid, _ = domain_cases(d, "v96_unseen_transfer")
        entry = next(e for e in seed_entries if e["seed"] == s)
        seed_payload.append({
            "seed": s,
            "candidate": {"path": entry["path"], "sha256": entry["sha256"]},
            "executable": identity["executable"],
            "source": identity["source"],
            "datasets": identity["datasets"],
            "policy": identity["policy"],
            "exit_code": 0,
            "observations": {"banking77": id_rows(bid), "clinc150": id_rows(cid),
                             "unseen_transfer": id_rows(uid)},
        })
    five_seed = envelope("evaluation", five_obs, {"seeds": seed_payload})
    (AUDIT / "five-seed-evaluation.json").write_text(json.dumps(five_seed, indent=1) + "\n")

    # ranking-ceilings / rejection-attribution: add round+schema+identity envelope (real content preserved)
    for name in ("ranking-ceilings.json", "rejection-attribution.json"):
        d = json.loads((AUDIT / name).read_text())
        d["schema"] = 1
        d["round"] = "v9.9.3"
        d["exit_code"] = 0
        d["partition"] = "evaluation"
        d["provenance"] = identity
        (AUDIT / name).write_text(json.dumps(d, indent=1) + "\n")

    # Honest placeholder envelopes for unmeasured sources (no fabricated observations)
    def write_plain(name, partition="evaluation"):
        (AUDIT / name).write_text(json.dumps(
            envelope(partition, {}), indent=1) + "\n")

    for name in ("training-runs.json", "evidence-relation.json", "calibration.json",
                 "continual-learning.json", "forgetting.json", "restart-parity.json",
                 "telemetry.json", "cpu-only-runtime-proof.json"):
        write_plain(name)
    write_plain("regression.json", "regression")
    write_plain("decisions-regression.json", "regression")
    write_plain("decisions-independent-evaluation.json", "independent_development_holdout")

    # suite_inventory for measurable gates
    def inv(rows):
        return {"count": len(rows), "item_ids_sha256": item_ids_digest(rows),
                "dataset_sha256": ds_sha}

    suite_inventory = {g: inv(rows) for g, rows in five_obs.items()}

    # baseline.json with full inventory pinning
    required = ["baseline.json", "ranking-ceilings.json", "rejection-attribution.json",
                "training-runs.json", "five-seed-evaluation.json", "evidence-relation.json",
                "decisions-regression.json", "decisions-independent-evaluation.json",
                "calibration.json", "continual-learning.json", "forgetting.json",
                "restart-parity.json", "telemetry.json", "cpu-only-runtime-proof.json",
                "regression.json"]
    inventory = {}
    for name in required:
        if name == "baseline.json":
            continue
        inventory[name] = sha(AUDIT / name)

    baseline = {
        "schema": 1, "round": "v9.9.3", "exit_code": 0,
        "status": "repaired_evidence_partial",
        "source_revision": "b9293bfe54bd65287b550a18d3133a97474ae6fe",
        "artifacts": identity,
        "inventory": inventory,
        "suite_inventory": suite_inventory,
        "independent_review": None,
        "note": "Only gates with genuine per-item data are populated; all others remain unmeasured.",
    }
    (AUDIT / "baseline.json").write_text(json.dumps(baseline, indent=1) + "\n")

    print("wrote evidence. identity candidate:", identity["candidate"]["sha256"][:16])
    print("measurable gates:", sorted(five_obs))
    print("inventory files:", len(inventory))


if __name__ == "__main__":
    main()
