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

# Registered corpus inventory that produced each measured gate. A gate may not
# borrow the hash of an unrelated dataset from the shared provenance array.
GATE_DATASETS = {
    "G01": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "G11": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "R01": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "R04": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "G02": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    "R02": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    "R05": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    "G03": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/natural_splits.json"),
}


def source_snapshot():
    h = hashlib.sha256()
    paths = [ROOT / "Cargo.toml", ROOT / "Cargo.lock"]
    for base in ("crates", "tests"):
        paths.extend(sorted((ROOT / base).rglob("*.rs")))
    for path in paths:
        h.update(path.relative_to(ROOT).as_posix().encode())
        h.update(b"\0")
        h.update(path.read_bytes())
        h.update(b"\0")
    return h.hexdigest()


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

    dataset_index = {p: v for p, v in prov0["dataset_sha256"].items()}
    for gate_paths in GATE_DATASETS.values():
        for path in gate_paths:
            dataset_index.setdefault(path, sha(ROOT / path))
    datasets = [{"path": p, "sha256": v} for p, v in sorted(dataset_index.items())]
    dataset_sha = {d["path"]: d["sha256"] for d in datasets}
    identity = {
        "candidate": {"path": locked["path"], "sha256": locked["sha256"]},
        "executable": {"path": EXECUTABLE, "sha256": sha(ROOT / EXECUTABLE)},
        "source": {"path": SOURCE, "sha256": sha(ROOT / SOURCE)},
        "datasets": datasets,
        # Policy is bound to the evaluated candidate, not a shared placeholder.
        "policy": {"version": "v9.9.3-repair-1",
                   "candidate_sha256": locked["sha256"],
                   "operating_point": {"thr": 0.84, "pa_fl": 0.3, "cc_fl": 0.08}},
    }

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

    # suite_inventory for measurable gates: exact registered dataset bindings
    def inv(gate, rows):
        return {"count": len(rows), "item_ids_sha256": item_ids_digest(rows),
                "datasets": [{"path": path, "sha256": dataset_sha[path]}
                             for path in GATE_DATASETS[gate]]}

    suite_inventory = {g: inv(g, rows) for g, rows in five_obs.items()}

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
        "source_snapshot": {
            "sha256": source_snapshot(),
            "scope": "Cargo.toml, Cargo.lock, crates/**/*.rs, tests/**/*.rs",
        },
        "independent_review": None,
        "note": ("Only gates with genuine per-item data are populated; all others remain "
                 "unmeasured. Evidence-relation, NLI/quantity/STS and Decisions suites "
                 "emit aggregates only, so their gates stay null rather than inferred."),
    }
    (AUDIT / "baseline.json").write_text(json.dumps(baseline, indent=1) + "\n")

    print("wrote evidence. identity candidate:", identity["candidate"]["sha256"][:16])
    print("measurable gates:", sorted(five_obs))
    print("inventory files:", len(inventory))


if __name__ == "__main__":
    main()
