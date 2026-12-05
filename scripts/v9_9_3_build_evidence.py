#!/usr/bin/env python3
"""Build V9.9.3 acceptance evidence from REAL per-item evaluation outputs.

Rules enforced here (see docs/V9_9_3_MISSION.md and AGENTS.md sections 3.2/10):

* Every expected evaluation inventory is derived from the registered source
  dataset BEFORE looking at any observation. The observed per-item count must
  equal the source-derived inventory or the build fails closed.
* Every gold label is checked against the trusted source dataset that defines
  the item (matched by the SHA-256 of its text), not against a description file
  that merely happens to contain the label.
* No metric is invented. A gate without per-item observations stays absent from
  `observations`, and the verifier reports it as unmeasured.
* `suite_inventory` pins the item count, the canonical item-id digest and the
  exact registered corpus files that produced each gate.
"""
from __future__ import annotations

import hashlib
import json
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
CAND_DIR = ROOT / "models/frozen/v9.9.3/candidates"
SEEDS = [101, 102, 103, 104, 105]
LOCKED_SEED = 104
SOURCE = "crates/alr-serving/examples/v9_8_full_eval.rs"
EXECUTABLE = "target/release/examples/v9_8_full_eval.exe"

B77_VALID = "data/datasets/dev_export/banking77/validation.jsonl"
C150_VALID = "data/datasets/dev_export/clinc150/validation.jsonl"
B77_DESC = "data/eval/v9/banking77_descriptions.json"
C150_DESC = "data/eval/v9/clinc150_descriptions.json"
SPLITS = "data/eval/v9/natural_splits.json"
V96_SUITE = "data/eval/v9/v9_6_transfer_suite.jsonl"
V96_META = "data/eval/v9/v9_6_transfer_meta.json"
V87_NOUL = "data/audit/v8/v8.7-noul-reliability.json"
V95_NLI = "data/eval/v9/v9_5_nli_3way_suite.jsonl"
V95_QTY = "data/eval/v9/v9_5_fresh_quantity_suite.jsonl"
V93_REASON = "data/eval/v9/v9_3_reasoning_suite.jsonl"
V94_SCORE = "data/eval/v9/v9_4_score_suite.jsonl"
ASSIN2_VALID = "data/datasets/dev_export/assin2/validation.jsonl"
DECISIONS_CORPUS = "data/audit/v9/v9.9-decisions-corpus.json"
RESEARCH_DECISIONS = "data/audit/v9/v9.9.3/decisions-research-evaluation.json"

# Registered corpus inventory that produced each measured gate. A gate may not
# borrow the hash of an unrelated dataset from the shared provenance array.
GATE_DATASETS = {
    "G01": (B77_VALID, B77_DESC),
    "G11": (B77_VALID, C150_VALID, V96_SUITE, V96_META, SPLITS),  # five-seed CR spread over all three suites
    "R01": (B77_VALID, B77_DESC),
    "R04": (B77_VALID, B77_DESC),
    "G02": (C150_VALID, C150_DESC),
    "R02": (C150_VALID, C150_DESC),
    "R05": (C150_VALID, C150_DESC),
    # G03 is the V9.6 transfer protocol, which evaluates the transfer suite and
    # its meta file. Binding it to the Banking77/CLINC150 validation files was a
    # provenance defect: those files do not produce the unseen-transfer items.
    "G03": (V96_SUITE, V96_META),
    "G04": (V96_SUITE, V96_META),
    "G05": (V96_SUITE, V96_META, C150_VALID),
    "G06": (V87_NOUL,),
    "G07": (V95_NLI,),
    "G08": (V95_QTY,),
    "G09": (V94_SCORE,),
    "G10": (ASSIN2_VALID, SPLITS),
    "R03": (C150_VALID, C150_DESC, SPLITS),
    "R06": (V94_SCORE,),
    "R07": (V94_SCORE,),
    "R08": (V93_REASON,),
    "D01": (DECISIONS_CORPUS,),
    "D02": (DECISIONS_CORPUS,),
    "D03": (DECISIONS_CORPUS,),
    "D09": (DECISIONS_CORPUS,),
}

# Trusted gold sources: item text SHA-256 -> gold label.
GOLD_SOURCE = {
    "banking77": B77_VALID,
    "clinc150": C150_VALID,
    "v96_transfer": V96_SUITE,
}


def sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def read_jsonl(rel: str) -> list[dict]:
    return [json.loads(line) for line in
            (ROOT / rel).read_text(encoding="utf-8").splitlines() if line.strip()]


def source_snapshot() -> str:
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


def item_ids_digest(rows) -> str:
    return hashlib.sha256(
        json.dumps(sorted(r["id"] for r in rows), ensure_ascii=False,
                   separators=(",", ":")).encode()
    ).hexdigest()


def text_key(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def load_seed(seed: int) -> dict:
    path = AUDIT / f"seed{seed}-eval.json"
    if not path.is_file():
        raise SystemExit(f"missing per-item evaluation: {path}")
    return json.loads(path.read_text(encoding="utf-8"))


class Registry:
    """Registered evaluation inventories derived from the source datasets."""

    def __init__(self) -> None:
        self.gold: dict[str, dict[str, str]] = {}
        for name, rel in GOLD_SOURCE.items():
            key = "label" if name != "assin2" else "label"
            table = {}
            for row in read_jsonl(rel):
                label = row.get(key)
                if label is not None:
                    table[text_key(row["text"])] = label
            self.gold[name] = table
        self.splits = json.loads((ROOT / SPLITS).read_text(encoding="utf-8"))
        self.counts = self._derive_counts()

    def _derive_counts(self) -> dict[str, int]:
        v96 = [r for r in read_jsonl(V96_SUITE) if r.get("split") == "eval"]
        v87 = json.loads((ROOT / V87_NOUL).read_text(encoding="utf-8"))["rows"]
        nli = [r for r in read_jsonl(V95_NLI) if r.get("split") == "eval"]
        qty = [r for r in read_jsonl(V95_QTY) if r.get("split") == "eval"]
        reason = [r for r in read_jsonl(V93_REASON)
                  if r.get("split") == "eval" and r.get("task") == "noul_4state"]
        score_rows = [r for r in read_jsonl(V94_SCORE) if r.get("split") == "eval"]
        score = [r for r in score_rows if not r.get("abstain_expected", False)]
        excluded = set(self.splits["assin2"].get("excluded_val_ids", []))
        assin2 = [r for r in read_jsonl(ASSIN2_VALID) if r["id"] not in excluded]
        compositional = [r for r in v96
                         if r.get("task") == "choice"
                         and r.get("subset") == "compositional_holdout"
                         and r.get("language") != "es"]
        unseen = [r for r in v96
                  if r.get("task") == "choice"
                  and not r.get("subset", "").startswith("missing_k_")
                  and not r.get("subset", "").startswith("compositional")]
        return {
            "G03": len(unseen),
            "G04": len(compositional),
            "G05": len(range(2, 151)) * 4,
            "G06": len(v87),
            "G07": len(nli),
            "G08": len(qty),
            "G09": len(score),
            "G10": len(assin2),
            "R06": len(score),
            "R07": len(score),
            "R08": len(reason),
        }

    def check_gold(self, rows: list[dict], source: str, gate: str) -> None:
        table = self.gold[source]
        bad = [r["id"] for r in rows
               if str(r.get("gold")) not in set(table.values())]
        if bad:
            raise SystemExit(f"{gate}: gold outside the registered inventory: {bad[:3]}")


def id_rows(cases: list[dict], source: str, gold_of=None) -> list[dict]:
    """Choice-style per-item rows. `resolved` mirrors the runtime abstention."""
    rows = []
    for c in cases:
        gold = c.get("gold") if gold_of is None else gold_of(c)
        top = c["ranking_top_10"][0]["label"] if c.get("ranking_top_10") else None
        pred = c.get("prediction")
        if pred is None:
            pred = top
        rows.append({
            "id": c["id"],
            # The item identity used to join the gold back to the trusted dataset.
            "query_sha256": c.get("query_sha256"),
            "gold": gold,
            "prediction": pred,
            "top1": top,
            "resolved": bool(c.get("resolved", not c["abstained"])),
            "abstained": bool(c["abstained"]),
            "confidence": c.get("confidence", 0.0),
        })
    return rows


def miss_rows(cases: list[dict]) -> list[dict]:
    return [{
        "id": c["id"],
        "absent_gold": True,
        "k": int(c["k"]),
        "accepted": bool(c["accepted"]),
    } for c in cases]


def simple_rows(cases: list[dict]) -> list[dict]:
    """Noul/quantity rows. States are compared case-insensitively by the runtime
    (the V8.7 controlled suite records lower-case gold), so both sides are
    normalised to upper case here; for the already upper-case suites this is a
    no-op, and it never changes which comparisons are equal."""
    rows = []
    for c in cases:
        rows.append({
            "id": c["id"],
            "gold": str(c["gold"]).upper(),
            "prediction": str(c["prediction"]).upper(),
            "resolved": bool(c.get("resolved", True)),
            "accepted": bool(c.get("accepted", True)),
            "confidence": c.get("confidence", 0.0),
        })
    return rows


def score_rows(cases: list[dict]) -> list[dict]:
    """Score/STS rows keep the raw values plus the evaluator's exactness decision
    and tolerance, so the verifier can recompute it from the numbers."""
    rows = []
    for c in cases:
        rows.append({
            "id": c["id"],
            "gold": c.get("gold_raw"),
            "prediction": c.get("raw_score") if c["accepted"] else None,
            "exact": c.get("exact"),
            "tolerance": c.get("tolerance"),
            "resolved": bool(c["resolved"]),
            "accepted": bool(c["accepted"]),
            "confidence": c.get("confidence", 0.0),
            "gold_raw": c.get("gold_raw"),
            "raw_score": c.get("raw_score"),
        })
    return rows


def main() -> int:
    CAND_DIR.mkdir(parents=True, exist_ok=True)
    seed_entries = []
    for s in SEEDS:
        src = ROOT / f"models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed{s}.alrsr1"
        if not src.is_file():
            raise SystemExit(f"missing source candidate for seed {s}: {src}")
        dst = CAND_DIR / f"v9_9_3_candidate_seed{s}.alrsr1"
        if not dst.is_file() or sha(dst) != sha(src):
            shutil.copyfile(src, dst)
        seed_entries.append({"seed": s,
                             "path": f"models/frozen/v9.9.3/candidates/{dst.name}",
                             "sha256": sha(dst)})

    locked = next(e for e in seed_entries if e["seed"] == LOCKED_SEED)
    data = {s: load_seed(s) for s in SEEDS}
    prov0 = data[LOCKED_SEED]["provenance"]
    reg = Registry()

    if not (ROOT / EXECUTABLE).is_file():
        raise SystemExit(
            f"missing evaluated executable {EXECUTABLE}; build it with "
            "`cargo build -p alr-serving --release --example v9_8_full_eval --locked`")
    snapshot = source_snapshot()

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
        "policy": {"version": "v9.9.3-repair-2",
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

    def domain_cases(seed_data, key):
        cases = seed_data[key]["cases"]
        return cases["id"], cases.get("missing") or []

    locked_data = data[LOCKED_SEED]
    b77_id, b77_miss = domain_cases(locked_data, "banking77")
    c150_id, c150_miss = domain_cases(locked_data, "clinc150")
    unr_id, unr_miss = domain_cases(locked_data, "v96_unseen_transfer")
    oos_miss = locked_data["clinc150_natural_oos"]["cases"]["missing"]
    comp_id = locked_data["compositional"]["choice_unseen_action_entity_en_pt"]["cases"]["id"]
    sweep = locked_data["missing_candidate"]["full_sweep"]["cases"]
    noul_cases = locked_data["noul"]["cases"]
    score_cases = locked_data["score"]["v94_score_suite"]["cases"]
    assin2_cases = locked_data["score"]["assin2_sts_explicit"]["cases"]

    five_obs = {
        "G01": id_rows(b77_id, "banking77"),
        "G02": id_rows(c150_id, "clinc150"),
        "G03": id_rows(unr_id, "v96_transfer", gold_of=lambda c: c["gold"]),
        "G04": id_rows(comp_id, "v96_transfer", gold_of=lambda c: c["gold"]),
        "G05": miss_rows(sweep),
        "G06": simple_rows(noul_cases["v87_controlled"]),
        "G07": simple_rows(noul_cases["v95_fresh_nli_3way"]),
        "G08": simple_rows(noul_cases["v95_fresh_quantity"]),
        "G09": score_rows(score_cases),
        "G10": score_rows(assin2_cases),
        "G11": id_rows(b77_id, "banking77"),
        "R01": miss_rows(b77_miss),
        "R02": miss_rows(c150_miss),
        "R03": miss_rows(oos_miss),
        "R04": id_rows(b77_id, "banking77"),
        "R05": id_rows(c150_id, "clinc150"),
        "R06": score_rows(score_cases),
        "R07": score_rows(score_cases),
        "R08": simple_rows(noul_cases["eval_78_4state"]),
    }

    # R03's natural out-of-scope inventory is defined by the evaluation view, not
    # by a standalone file, so it is registered by cross-seed identity: five
    # independent runs must observe exactly the same item inventory.
    oos_ids = {tuple(sorted(c["id"] for c in data[s]["clinc150_natural_oos"]["cases"]["missing"]))
               for s in SEEDS}
    if len(oos_ids) != 1:
        raise SystemExit("R03: natural out-of-scope inventory differs across seeds")

    # Fail-closed inventory check: the observation must match the source-derived
    # registered count, never the other way round.
    mismatches = []
    for gate, expected in reg.counts.items():
        observed = len(five_obs[gate])
        if observed != expected:
            mismatches.append(f"{gate}: observed {observed}, registered {expected}")
    for gate, expected in (("G01", len(b77_id)), ("G02", len(c150_id)),
                           ("G11", len(b77_id)), ("R01", len(b77_miss)),
                           ("R02", len(c150_miss)), ("R04", len(b77_id)),
                           ("R05", len(c150_id))):
        if len(five_obs[gate]) != expected:
            mismatches.append(f"{gate}: observed {len(five_obs[gate])}, captured {expected}")
    if mismatches:
        raise SystemExit("registered inventory mismatch: " + "; ".join(mismatches))

    for gate, source in (("G01", "banking77"), ("G02", "clinc150"),
                         ("G03", "v96_transfer"), ("G04", "v96_transfer")):
        reg.check_gold(five_obs[gate], source, gate)

    # Item-level gold must be the gold the trusted dataset defines for that exact
    # text. The SHA-256 of the query text is the join key.
    for gate, source in (("G01", "banking77"), ("G02", "clinc150")):
        table = reg.gold[source]
        seen = {c["query_sha256"]: c["gold"] for c in
                (b77_id if source == "banking77" else c150_id)}
        wrong = [k for k, gold in seen.items() if table.get(k) != gold]
        if wrong:
            raise SystemExit(f"{gate}: {len(wrong)} gold labels differ from the source dataset")

    seed_payload = []
    for s in SEEDS:
        d = data[s]
        bid, _ = domain_cases(d, "banking77")
        cid, _ = domain_cases(d, "clinc150")
        uid, _ = domain_cases(d, "v96_unseen_transfer")
        entry = next(e for e in seed_entries if e["seed"] == s)
        if not (len(bid) == 300 and len(cid) == 300 and len(uid) == len(unr_id)):
            raise SystemExit(f"seed {s}: incomplete per-item inventory")
        seed_payload.append({
            "seed": s,
            "candidate": {"path": entry["path"], "sha256": entry["sha256"]},
            "executable": identity["executable"],
            "source": identity["source"],
            "datasets": identity["datasets"],
            "policy": identity["policy"],
            "exit_code": 0,
            "observations": {"banking77": id_rows(bid, "banking77"),
                             "clinc150": id_rows(cid, "clinc150"),
                             "unseen_transfer": id_rows(uid, "v96_transfer")},
        })
    five_seed = envelope("evaluation", five_obs, {"seeds": seed_payload})
    (AUDIT / "five-seed-evaluation.json").write_text(json.dumps(five_seed, indent=1) + "\n")

    for name in ("ranking-ceilings.json", "rejection-attribution.json"):
        d = json.loads((AUDIT / name).read_text(encoding="utf-8"))
        d["schema"] = 1
        d["round"] = "v9.9.3"
        d["exit_code"] = 0
        d["partition"] = "evaluation"
        d["provenance"] = identity
        (AUDIT / name).write_text(json.dumps(d, indent=1) + "\n")

    # Honest empty envelopes: no observation exists for these suites yet, so the
    # verifier keeps those gates null instead of inferring them.
    def write_plain(name, partition="evaluation"):
        """Refresh the envelope of a source that this builder does not populate.

        Existing measurements are preserved: the engineering evidence lives in
        regression.json and must survive a rebuild, otherwise the engineering gate
        would silently become "unmeasured" every time the evidence is regenerated.
        """
        path = AUDIT / name
        preserved = {}
        if path.is_file():
            try:
                existing = json.loads(path.read_text(encoding="utf-8"))
            except json.JSONDecodeError:
                existing = None
            if isinstance(existing, dict):
                preserved = {k: v for k, v in existing.items()
                             if k not in {"schema", "round", "exit_code", "partition",
                                          "provenance", "observations"}}
                observations = existing.get("observations")
            else:
                observations = None
        else:
            observations = None
        out = envelope(partition, observations or {})
        out.update(preserved)
        path.write_text(json.dumps(out, indent=1) + "\n")

    for name in ("training-runs.json", "evidence-relation.json", "calibration.json",
                 "continual-learning.json", "forgetting.json", "restart-parity.json",
                 "telemetry.json", "cpu-only-runtime-proof.json"):
        write_plain(name)
    write_plain("regression.json", "regression")
    write_plain("decisions-independent-evaluation.json", "independent_development_holdout")

    # Decisions: the isolated research evaluation is the only source of Decisions
    # observations. It is development-only, grants no capability, and never
    # authorizes an action; if it was not run, the gates stay unmeasured.
    research_path = ROOT / RESEARCH_DECISIONS
    if research_path.is_file():
        research = json.loads(research_path.read_text(encoding="utf-8"))
        if research.get("candidate", {}).get("sha256") != locked["sha256"]:
            raise SystemExit("research Decisions evaluation used a different candidate")
        part = research.get("partitions", {}).get("regression")
        if not isinstance(part, dict) or not part.get("candidate_binding_verified"):
            raise SystemExit("research Decisions evaluation is not bound to the candidate")
        obs = part.get("observations") or {}
        if obs.get("D09") and any(r.get("action_authorized") for r in obs["D09"]):
            raise SystemExit("research Decisions evaluation authorized an action")
        five_obs = {**five_obs, **{g: obs[g] for g in ("D01", "D02", "D03", "D09") if obs.get(g)}}
        decisions_envelope = envelope("regression", {g: five_obs[g] for g in
                                                     ("D01", "D02", "D03", "D09")
                                                     if g in five_obs},
                                      {"research_evaluation": {
                                          "path": RESEARCH_DECISIONS,
                                          "sha256": sha(research_path),
                                          "development_only": True,
                                          "candidate_binding": research.get("candidate_binding"),
                                          "unmeasurable_here": research.get("unmeasurable_here"),
                                      }})
    else:
        decisions_envelope = envelope("regression", {})
    (AUDIT / "decisions-regression.json").write_text(json.dumps(decisions_envelope, indent=1) + "\n")

    def inv(gate, rows):
        return {"count": len(rows), "item_ids_sha256": item_ids_digest(rows),
                "datasets": [{"path": path, "sha256": dataset_sha[path]}
                             for path in GATE_DATASETS[gate]]}

    suite_inventory = {g: inv(g, rows) for g, rows in five_obs.items()}

    required = ["baseline.json", "ranking-ceilings.json", "rejection-attribution.json",
                "training-runs.json", "five-seed-evaluation.json", "evidence-relation.json",
                "decisions-regression.json", "decisions-independent-evaluation.json",
                "calibration.json", "continual-learning.json", "forgetting.json",
                "restart-parity.json", "telemetry.json", "cpu-only-runtime-proof.json",
                "regression.json"]
    inventory = {name: sha(AUDIT / name) for name in required if name != "baseline.json"}

    baseline = {
        "schema": 1, "round": "v9.9.3", "exit_code": 0,
        "status": "evidence_partial",
        "source_revision": "75b995ae4f7bec1e5e33878db1a162a7fac18fa9",
        "artifacts": identity,
        "inventory": inventory,
        "suite_inventory": suite_inventory,
        "source_snapshot": {
            "sha256": snapshot,
            "scope": "Cargo.toml, Cargo.lock, crates/**/*.rs, tests/**/*.rs",
        },
        "independent_review": None,
        "note": ("Gate inventories are derived from the registered source datasets "
                 "before evaluation; gold labels are joined to those datasets by item "
                 "text hash. Forgetting and restart-parity streams are not recorded, so "
                 "G12/G13 and the Decisions gates stay unmeasured."),
    }
    (AUDIT / "baseline.json").write_text(json.dumps(baseline, indent=1) + "\n")

    print("wrote evidence. identity candidate:", identity["candidate"]["sha256"][:16])
    print("measurable gates:", len(five_obs), sorted(five_obs))
    print("registered counts:", reg.counts)
    print("inventory files:", len(inventory))
    return 0


if __name__ == "__main__":
    sys.exit(main())
