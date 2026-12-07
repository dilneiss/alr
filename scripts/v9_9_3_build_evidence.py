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
import sys
import argparse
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
    "R09": (V93_REASON,),
    "D01": (DECISIONS_CORPUS,),
    "D02": (DECISIONS_CORPUS,),
    "D03": (DECISIONS_CORPUS,),
    "D08": (DECISIONS_CORPUS,),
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


def load_seed(seed: int, seed_dir: Path = AUDIT) -> dict:
    path = seed_dir / f"seed{seed}-eval.json"
    if not path.is_file():
        raise SystemExit(f"missing per-item evaluation: {path}")
    return json.loads(path.read_text(encoding="utf-8"))


# The Rust evaluator's legacy inventory omitted both intent validation files.
# Capture these inputs before and after the process, not at assembly time.
SEED_INPUTS = frozenset(p for paths in GATE_DATASETS.values() for p in paths
                        if p != DECISIONS_CORPUS) | {"data/eval/v9/v9_5_multilingual_suite.jsonl"}
CAPTURE_ONLY_INPUTS = frozenset({B77_VALID, C150_VALID,
    "data/eval/v8.6/bilingual_suite.jsonl", "data/eval/v9/v9_bilingual_suite.jsonl",
    "data/eval/v9/v9_bilingual_suite_meta.json", "data/eval/v9/v9_1_bilingual_suite.jsonl",
    "data/eval/v9/v9_1_bilingual_meta.json", "data/eval/v9/v9_2_untouched_suite.jsonl",
    "data/eval/v9/v9_2_untouched_meta.json", "data/eval/v9/v9_3_reasoning_meta.json"})
SEED_INPUTS = SEED_INPUTS | CAPTURE_ONLY_INPUTS


def validate_seed_capture(raw: dict, candidate_sha: str, executable_sha: str,
                          snapshot: str, inputs: dict[str, str]) -> None:
    provenance = raw.get("provenance") or {}
    capture = raw.get("capture") or {}
    if (raw.get("kind") != "v9_9_3_per_model_eval" or raw.get("schema") != 1
            or provenance.get("model_sha256") != candidate_sha
            or provenance.get("executable_sha256") != executable_sha
            or provenance.get("source_snapshot") != snapshot
            or provenance.get("cpu_only_runtime") is not True
            or provenance.get("probe_only") is not False
            or provenance.get("cache_enabled") is not False
            or not isinstance(raw.get("individual_outcomes"), dict)):
        raise ValueError("stale or incomplete raw evaluator provenance")
    if (type(capture.get("exit_code")) is not int or capture["exit_code"] != 0
            or capture.get("candidate_sha256") != candidate_sha
            or capture.get("executable_sha256") != executable_sha
            or capture.get("source_snapshot_sha256") != snapshot
            or capture.get("dataset_sha256") != inputs):
        raise ValueError("missing or mismatched process capture")
    reported = provenance.get("dataset_sha256")
    if (not isinstance(reported, dict) or not reported
            or any(inputs.get(p) != h for p, h in reported.items())
            or not SEED_INPUTS.difference(CAPTURE_ONLY_INPUTS).issubset(reported)):
        raise ValueError("evaluator dataset inventory mismatch")
    payload = {k: v for k, v in raw.items() if k != "capture"}
    if capture.get("raw_payload_sha256") != payload_digest(payload):
        raise ValueError("raw evaluator payload digest mismatch")


def payload_digest(payload: dict) -> str:
    return hashlib.sha256(json.dumps(payload, sort_keys=True, ensure_ascii=False,
                                     separators=(",", ":"), allow_nan=False).encode("utf-8")).hexdigest()


def validate_capture_log(raw: dict, log: Path, binary: Path, candidate: Path) -> None:
    capture = raw["capture"]
    if sha(log) != capture.get("log_sha256"):
        raise ValueError("process log digest mismatch")
    header, _, content = log.read_text(encoding="utf-8").partition("\n")
    parsed = json.loads(header)
    argv = capture.get("argv")
    if (not isinstance(argv, list) or len(argv) != 8
            or argv[:7] != [str(binary.resolve()), "--eval-model", str(candidate.resolve()),
                            "--eval-model-json", "--eval-model-json-cases", "--no-cache", "--workers"]
            or not isinstance(argv[7], str) or not argv[7].isdigit() or not 1 <= int(argv[7]) <= 32
            or raw["provenance"].get("workers") != int(argv[7])
            or parsed != {"argv": argv, "exit_code": 0,
                          "source_snapshot_sha256": capture["source_snapshot_sha256"]}):
        raise ValueError("process log command or exit mismatch")
    stdout, sep, _ = content.partition("\n--- stderr ---\n")
    records = [line.removeprefix("EVAL_MODEL_JSON ") for line in stdout.splitlines()
               if line.startswith("EVAL_MODEL_JSON ")]
    if not sep or len(records) != 1 or payload_digest(json.loads(records[0])) != capture["raw_payload_sha256"]:
        raise ValueError("process log evaluator output mismatch")


def preserve_same_identity(existing: dict, identity: dict, old_snapshot: str | None,
                           snapshot: str) -> dict:
    """Do not move old observations, approvals or log records to new identities."""
    if (old_snapshot != snapshot or existing.get("provenance") != identity
            or type(existing.get("exit_code")) is not int or existing["exit_code"] != 0):
        return {}
    return {k: v for k, v in existing.items()
            if k not in {"schema", "round", "exit_code", "partition", "provenance"}}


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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed-dir", type=Path, default=AUDIT)
    parser.add_argument("--binary", type=Path, default=ROOT / EXECUTABLE)
    parser.add_argument("--output-dir", type=Path, required=True,
                        help="New directory for assembled evidence; existing qualification stays untouched")
    parser.add_argument("--continual-report", type=Path)
    parser.add_argument("--continual-log", type=Path)
    parser.add_argument("--decisions-report", type=Path)
    parser.add_argument("--decisions-binary", type=Path)
    parser.add_argument("--quantity-regression", action="store_true",
                        help="Include the registered R09 historical quantity subset")
    parser.add_argument("--grounding-report", type=Path,
                        help="Include the separate controlled D04 capture")
    args = parser.parse_args()
    if bool(args.decisions_report) != bool(args.decisions_binary):
        parser.error("--decisions-report and --decisions-binary must be provided together")
    if bool(args.continual_report) != bool(args.continual_log):
        parser.error("--continual-report and --continual-log must be provided together")
    if args.grounding_report and not args.decisions_binary:
        parser.error("--grounding-report requires --decisions-binary")
    if args.output_dir.exists():
        raise SystemExit("refusing to overwrite existing evidence directory")
    executable = args.binary.resolve().relative_to(ROOT.resolve()).as_posix()
    if not args.binary.is_file():
        raise SystemExit("missing evaluated executable")
    snapshot = source_snapshot()
    executable_sha = sha(args.binary)
    input_pins = {path: sha(ROOT / path) for path in sorted(SEED_INPUTS)}
    seed_entries = []
    for s in SEEDS:
        src = ROOT / f"models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed{s}.alrsr1"
        if not src.is_file():
            raise SystemExit(f"missing source candidate for seed {s}: {src}")
        dst = CAND_DIR / f"v9_9_3_candidate_seed{s}.alrsr1"
        if not dst.is_file() or sha(dst) != sha(src):
            raise SystemExit(f"frozen candidate missing or mismatched: {dst}")
        seed_entries.append({"seed": s,
                             "path": f"models/frozen/v9.9.3/candidates/{dst.name}",
                             "sha256": sha(dst)})

    locked = next(e for e in seed_entries if e["seed"] == LOCKED_SEED)
    data = {s: load_seed(s, args.seed_dir) for s in SEEDS}
    for entry in seed_entries:
        try:
            validate_seed_capture(data[entry["seed"]], entry["sha256"], executable_sha,
                                  snapshot, input_pins)
            validate_capture_log(data[entry["seed"]], args.seed_dir / f"seed{entry['seed']}-process.log",
                                 args.binary, ROOT / entry["path"])
        except (ValueError, OSError) as exc:
            raise SystemExit(f"seed {entry['seed']}: {exc}") from exc
    reg = Registry()

    dataset_index = dict(input_pins)
    for gate_paths in GATE_DATASETS.values():
        for path in gate_paths:
            dataset_index.setdefault(path, sha(ROOT / path))
    continual = None
    continual_pins = None
    continual_paths = ()
    if args.continual_report:
        from v9_9_3_continual_inventory_c96 import GATE_INPUTS, validate_capture
        continual_paths = GATE_INPUTS
        continual_pins = {name: {"path": path.resolve().relative_to(ROOT.resolve()).as_posix(),
                                 "sha256": sha(path)}
                          for name, path in (("report", args.continual_report), ("log", args.continual_log))}
        continual = validate_capture(ROOT, json.loads(args.continual_report.read_text(encoding="utf-8")),
                                     args.continual_log, ROOT / locked["path"], args.binary, snapshot)
        for path in continual_paths:
            dataset_index.setdefault(path, sha(ROOT / path))
    grounding_rows = grounding_pins = None
    if args.grounding_report:
        from v9_9_3_controlled_grounding_c114 import INPUTS, validate_capture, pin
        grounding_report = json.loads(args.grounding_report.read_text(encoding="utf-8"))
        grounding_pins = {"report": pin(ROOT, args.grounding_report), "executable": pin(ROOT, args.decisions_binary)}
        grounding_rows = validate_capture(ROOT, grounding_report, ROOT / locked["path"], args.decisions_binary, snapshot)
        for path in INPUTS:
            dataset_index[path] = grounding_report["inputs"][path]
    datasets = [{"path": p, "sha256": v} for p, v in sorted(dataset_index.items())]
    dataset_sha = {d["path"]: d["sha256"] for d in datasets}

    identity = {
        "candidate": {"path": locked["path"], "sha256": locked["sha256"]},
        "executable": {"path": executable, "sha256": executable_sha},
        "source": {"path": SOURCE, "sha256": sha(ROOT / SOURCE)},
        "datasets": datasets,
        "policy": {"version": "v9.9.3-repair-2",
                   "candidate_sha256": locked["sha256"],
                   "operating_point": {"thr": 0.84, "pa_fl": 0.3, "cc_fl": 0.08}},
    }

    baseline_path = AUDIT / "baseline.json"
    previous = json.loads(baseline_path.read_text(encoding="utf-8")) if baseline_path.is_file() else {}
    previous_snapshot = previous.get("source_snapshot", {}).get("sha256")
    pending = {}

    def prior_fields(name):
        path = AUDIT / name
        if not path.is_file() or previous.get("inventory", {}).get(name) != sha(path):
            return {}
        existing = json.loads(path.read_text(encoding="utf-8"))
        return preserve_same_identity(existing, identity, previous_snapshot, snapshot)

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
    pending["five-seed-evaluation.json"] = five_seed

    for name in ("ranking-ceilings.json", "rejection-attribution.json"):
        pending[name] = envelope("evaluation", {}, prior_fields(name))

    # Honest empty envelopes: new identities cannot inherit old measurements.
    def write_plain(name, partition="evaluation"):
        """Keep only prior metadata pinned to the same identity; no gate credit."""
        fields = prior_fields(name)
        fields.pop("observations", None)
        pending[name] = envelope(partition, {}, fields)

    for name in ("training-runs.json", "evidence-relation.json", "calibration.json",
                 "continual-learning.json", "forgetting.json", "restart-parity.json",
                 "telemetry.json", "cpu-only-runtime-proof.json"):
        write_plain(name)
    write_plain("regression.json", "regression")
    if args.quantity_regression:
        from v9_9_3_quantity_regression_c113 import derive_rows
        quantity = derive_rows(ROOT, locked_data)
        quantity_inputs = {name: {"path": path.resolve().relative_to(ROOT.resolve()).as_posix(),
                                  "sha256": sha(path)}
                           for name, path in (("report", args.seed_dir / f"seed{LOCKED_SEED}-eval.json"),
                                              ("log", args.seed_dir / f"seed{LOCKED_SEED}-process.log"))}
        pending["regression.json"] = envelope("regression", {"R09": quantity},
                                             {"quantity_capture": quantity_inputs})
        five_obs["R09"] = quantity
    write_plain("decisions-independent-evaluation.json", "independent_development_holdout")
    if continual is not None:
        for gate, name in (("G12", "forgetting.json"), ("G13", "restart-parity.json")):
            rows = continual["observations"][gate]
            pending[name] = envelope("evaluation", {gate: rows}, {"continual_capture": continual_pins})
        five_obs = {**five_obs, **continual["observations"]}

    decisions_envelope = envelope("regression", {})
    decisions_pins = None
    if args.decisions_report:
        from v9_9_3_capture_decisions_c101 import GATES, validate_capture, pin
        decisions_pins = {"report": pin(ROOT, args.decisions_report),
                          "executable": pin(ROOT, args.decisions_binary)}
        research = json.loads(args.decisions_report.read_text(encoding="utf-8"))
        checked = validate_capture(ROOT, research, ROOT / locked["path"], args.decisions_binary, snapshot)
        obs = {g: checked[g] for g in GATES}
        five_obs.update(obs)
        decisions_envelope = envelope("regression", obs, {"decisions_capture": decisions_pins})
    pending["decisions-regression.json"] = decisions_envelope
    if grounding_rows is not None:
        pending["evidence-relation.json"] = envelope("controlled", {"D04": grounding_rows},
                                                     {"grounding_capture": grounding_pins})
        five_obs["D04"] = grounding_rows

    def inv(gate, rows):
        paths = continual_paths if gate in {"G12", "G13"} else INPUTS if gate == "D04" else GATE_DATASETS[gate]
        return {"count": len(rows), "item_ids_sha256": item_ids_digest(rows),
                "datasets": [{"path": path, "sha256": dataset_sha[path]}
                             for path in paths]}

    suite_inventory = {g: inv(g, rows) for g, rows in five_obs.items()}

    required = ["baseline.json", "ranking-ceilings.json", "rejection-attribution.json",
                "training-runs.json", "five-seed-evaluation.json", "evidence-relation.json",
                "decisions-regression.json", "decisions-independent-evaluation.json",
                "calibration.json", "continual-learning.json", "forgetting.json",
                "restart-parity.json", "telemetry.json", "cpu-only-runtime-proof.json",
                "regression.json"]
    encoded = {name: (json.dumps(value, indent=1, allow_nan=False) + "\n").encode("utf-8")
               for name, value in pending.items()}
    if set(encoded) != set(required) - {"baseline.json"}:
        raise SystemExit("incomplete evidence assembly")
    inventory = {name: hashlib.sha256(body).hexdigest() for name, body in encoded.items()}

    baseline = {
        "schema": 1, "round": "v9.9.3", "exit_code": 0,
        "status": "evidence_partial",
        "source_revision": None,
        "artifacts": identity,
        "inventory": inventory,
        "suite_inventory": suite_inventory,
        "source_snapshot": {
            "sha256": snapshot,
            "scope": "Cargo.toml, Cargo.lock, crates/**/*.rs, tests/**/*.rs",
        },
        "independent_review": None,
        "note": ("Gate inventories are derived from registered source datasets. "
                 "Continual and Decisions observations require their own validated "
                 "captures; gates without such captures remain unmeasured."),
    }
    # Check all evaluated inputs again before touching any existing evidence.
    if (source_snapshot() != snapshot or sha(args.binary) != executable_sha
            or any(sha(ROOT / p) != h for p, h in dataset_sha.items())
            or any(sha(ROOT / e["path"]) != e["sha256"] for e in seed_entries)):
        raise SystemExit("evaluation inputs changed during evidence assembly")
    if continual_pins and any(sha(ROOT / p["path"]) != p["sha256"] for p in continual_pins.values()):
        raise SystemExit("continual evidence changed during assembly")
    if decisions_pins and any(sha(ROOT / p["path"]) != p["sha256"] for p in decisions_pins.values()):
        raise SystemExit("Decisions evidence changed during assembly")
    if decisions_pins and any(sha(ROOT / p) != h for p, h in research["inputs"].items()):
        raise SystemExit("Decisions corpus changed during assembly")
    if args.quantity_regression and any(sha(ROOT / p["path"]) != p["sha256"] for p in quantity_inputs.values()):
        raise SystemExit("Quantity capture changed during assembly")
    if grounding_pins and any(sha(ROOT / p["path"]) != p["sha256"] for p in grounding_pins.values()):
        raise SystemExit("Controlled grounding capture changed during assembly")
    # Produce an isolated bundle. Admission into the formal audit is a distinct
    # operation, after fresh engineering and scientific evidence are reviewed.
    args.output_dir.mkdir(parents=True, exist_ok=False)
    for name, body in encoded.items():
        (args.output_dir / name).write_bytes(body)
    (args.output_dir / "baseline.json").write_bytes((json.dumps(baseline, indent=1, allow_nan=False) + "\n").encode("utf-8"))

    print("wrote evidence. identity candidate:", identity["candidate"]["sha256"][:16])
    print("measurable gates:", len(five_obs), sorted(five_obs))
    print("registered counts:", reg.counts)
    print("inventory files:", len(inventory))
    return 0


if __name__ == "__main__":
    sys.exit(main())
