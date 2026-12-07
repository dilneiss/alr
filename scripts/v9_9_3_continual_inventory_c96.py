"""Continual evaluation inventory independent of model outputs (C96)."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

from v9_9_3_build_evidence import SEED_INPUTS, sha, payload_digest
from v9_9_3_eval_continual import extract_evidence

TRAIN = ("data/datasets/dev_export/banking77/train.jsonl",
         "data/datasets/dev_export/clinc150/train.jsonl")
INPUTS = SEED_INPUTS | set(TRAIN)
GATE_INPUTS = tuple(sorted(set(TRAIN) | {
    "data/datasets/dev_export/banking77/validation.jsonl",
    "data/datasets/dev_export/clinc150/validation.jsonl",
    "data/eval/v9/natural_splits.json",
    "data/eval/v9/banking77_descriptions.json",
    "data/eval/v9/clinc150_descriptions.json",
    "data/eval/v9/v9_2_untouched_suite.jsonl",
    "data/eval/v9/v9_2_untouched_meta.json",
    "data/eval/v9/v9_6_transfer_meta.json",
}))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_jsonl(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def text_sha(row):
    return hashlib.sha256(row["text"].encode()).hexdigest()


def registered_inventory(root: Path):
    splits = json.loads((root / "data/eval/v9/natural_splits.json").read_text(encoding="utf-8"))
    def intent(name):
        split = splits[name]
        labels, excluded = set(split["unseen_eval_intents"]), set(split["excluded_val_ids"])
        return [r for r in read_jsonl(root / f"data/datasets/dev_export/{name}/validation.jsonl")
                if not r["is_oos"] and r["label"] in labels and r["id"] not in excluded]
    clinc, bank = intent("clinc150"), intent("banking77")
    prior = [r for r in read_jsonl(root / "data/eval/v9/v9_2_untouched_suite.jsonl")
             if r["split"] == "eval" and r["language"] == "en" and r["label"] != "__missing__"]
    episode = json.loads((root / "data/eval/v9/v9_6_transfer_meta.json").read_text(encoding="utf-8"))["few_shot_episodes"][0]
    return clinc, bank, prior, episode


def verify_view(view, domain, rows, active):
    expected = [(f"{domain}:{i}", text_sha(row), row["label"]) for i, row in enumerate(rows)]
    actual = [(row["id"], row["text_sha256"], row["gold"]) for row in view["cases"]]
    require(bool(expected) and actual == expected, f"{domain}: held-out inventory or gold mismatch")
    require(view.get("adapter_active") is active, f"{domain}: unexpected adapter activity")
    require(all(type(row["resolved"]) is bool and (not row["resolved"] or row["prediction"] is not None)
                for row in view["cases"]), f"{domain}: invalid recorded outcome")


def verify_restart(stream, clinc):
    expected = [(f"clinc_unseen:id:{i}", text_sha(r)) for i, r in enumerate(clinc)]
    expected += [(f"clinc_unseen:missing:{i}", text_sha(r)) for i, r in enumerate(clinc[::3])]
    require([(r["id"], r["text_sha256"]) for r in stream] == expected,
            "restart: incomplete or changed input inventory")
    require(all(r.get("action_authorized") is False and isinstance(r.get("adapter_id"), str)
                and r["adapter_id"] and type(r.get("generation")) is int and r["generation"] > 0
                and type(r.get("store_generation")) is int and r["store_generation"] > 0
                for r in stream), "restart: missing active adapter or unsafe authorization")


def validate_raw(root, raw):
    clinc, bank, prior, episode = registered_inventory(root)
    forgetting = raw["forgetting"]
    require(forgetting["sequence"] == ["clinc_unseen", "banking_unseen", "v96_meta_first"],
            "unexpected sequential learning protocol")
    for stage in ("domain_a_after_a", "domain_a_after_b", "domain_a_after_c"):
        verify_view(forgetting[stage], "clinc_unseen", clinc, True)
    for stage in ("domain_b_after_b", "domain_b_after_c"):
        verify_view(forgetting[stage], "banking_unseen", bank, True)
    verify_view(forgetting["domain_c_after_c"], episode["domain"], episode["eval_queries"], True)
    for stage in ("prior_initial", "prior_after_c", "prior_before_restart", "prior_after_restart"):
        verify_view(forgetting[stage], "v92_prior", prior, False)
    persistence = raw["continual"]["persistence_and_governance"]
    for stage in ("before", "after"):
        require(persistence.get("restart_active_adapter_" + stage) is True, "restart without active adapter")
        verify_restart(persistence["restart_cases_" + stage], clinc)
    extracted = extract_evidence(raw)
    require(extracted["eligible_for_qualification_review"] == {"G12": True, "G13": True},
            "continual activation not demonstrated")
    return extracted


def validate_capture(root, report, log, candidate, binary, snapshot):
    raw = report["raw_runtime_report"]
    candidate_sha, binary_sha = sha(candidate), sha(binary)
    require(report.get("qualification_complete") is False and report.get("stage") == "research_only"
            and type(report.get("exit_code")) is int and report["exit_code"] == 0
            and report.get("source_snapshot_at_execution") == snapshot
            and report.get("compiled_source_snapshot") == snapshot == raw.get("source_snapshot")
            and report["candidate"]["sha256"] == candidate_sha == raw["candidate_sha256"]
            and report["executable"]["sha256"] == binary_sha == raw["executable_sha256"],
            "continual capture identity mismatch")
    require(report["candidate"]["path"] == candidate.resolve().relative_to(root.resolve()).as_posix()
            and report["executable"]["path"] == binary.resolve().relative_to(root.resolve()).as_posix(),
            "continual capture path mismatch")
    require(report["dataset_sha256"] == {p: sha(root / p) for p in sorted(INPUTS)},
            "continual dataset identity mismatch")
    require(report["process_log_sha256"] == sha(log), "continual process log digest mismatch")
    header, _, content = log.read_text(encoding="utf-8").partition("\n")
    argv = report["argv"]
    require(len(argv) == 7 and argv[:6] == [str(binary.resolve()), "--eval-model",
            str(candidate.resolve()), "--continual-only", "--no-cache", "--workers"]
            and isinstance(argv[6], str) and argv[6].isdigit() and 1 <= int(argv[6]) <= 32,
            "continual process command mismatch")
    require(json.loads(header) == {"argv": argv, "exit_code": 0, "source_snapshot_sha256": snapshot},
            "continual process header mismatch")
    stdout, sep, _ = content.partition("\n--- stderr ---\n")
    records = [line.removeprefix("CONTINUAL_MODEL_JSON ") for line in stdout.splitlines()
               if line.startswith("CONTINUAL_MODEL_JSON ")]
    require(sep and len(records) == 1 and payload_digest(json.loads(records[0])) == payload_digest(raw),
            "continual process payload mismatch")
    extracted = validate_raw(root, raw)
    require(all(report.get(k) == v for k, v in extracted.items()), "continual derived evidence mismatch")
    return extracted
