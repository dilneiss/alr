#!/usr/bin/env python3
"""Freeze independent round-42 NLI and evidence-selection blind inventories.

This builder reads only the pinned external data artifacts. It does not read
ALR model outputs, the main benchmark, or sealed/final data. Run once before
evaluating any round-42 candidate; the output is immutable by default.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

import sys
sys.path.insert(0, str(ROOT / "scripts"))
from v9_9_3_train_external_criterion_round42 import (  # noqa: E402
    digest,
    hotpot_groups,
    inferbr_groups,
    read_jsonl,
)


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read_hans(path: Path) -> list[dict]:
    groups = []
    with path.open("r", encoding="utf-8") as stream:
        for index, line in enumerate(stream):
            row = json.loads(line)
            label = row["gold_label"]
            expected = label == "entailment"
            hypothesis = row["sentence2"].strip()
            premise = row["sentence1"].strip()
            if not premise or not hypothesis:
                continue
            levels = [
                f"The premise contradicts the hypothesis: {hypothesis}",
                f"The premise is neutral with respect to the hypothesis: {hypothesis}",
                f"The premise entails the hypothesis: {hypothesis}",
            ]
            pair_id = str(row.get("pairID", index))
            groups.append({
                "id": f"hans:test:{pair_id}",
                "part": "hans_test",
                "mode": "single",
                "family": "hans",
                "language": "en",
                "levels": levels,
                "records": [premise],
                "record_gold_levels": [2 if expected else -1],
                "target": 0,
                "gold": 2 if expected else -1,
                "target_sha256": digest(f"hans:{pair_id}:{premise}:{hypothesis}"),
                "rubric_id": "hans-entailment-v1",
                "metadata": {
                    "pair_id": pair_id,
                    "expected_entailment": expected,
                    "gold_label": label,
                    "heuristic": row.get("heuristic"),
                    "subcase": row.get("subcase"),
                    "template": row.get("template"),
                },
            })
    return groups


def write_jsonl(path: Path, rows: list[dict]) -> dict:
    payload = b"".join(
        json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8") + b"\n"
        for row in rows
    )
    path.write_bytes(payload)
    return {"path": str(path.resolve().relative_to(ROOT)), "rows": len(rows),
            "bytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=Path, default=ROOT / "target/round42/data")
    parser.add_argument("--output", type=Path, default=ROOT / "target/round42/blind")
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() and any(output.iterdir()):
        raise FileExistsError(f"blind inventory output is frozen and already exists: {output}")
    output.mkdir(parents=True, exist_ok=True)
    data_manifest = args.data.resolve() / "manifest.json"
    manifest = json.loads(data_manifest.read_text(encoding="utf-8"))
    data_manifest_sha = sha(data_manifest)

    hans_path = args.data / "hans/heuristics_evaluation_set.jsonl"
    inferbr_test_path = args.data / "inferbr/test.csv"
    hotpot_val_path = args.data / "hotpotqa/distractor_validation.jsonl"
    hotpot_train_path = args.data / "hotpotqa/distractor_train_sample.jsonl"

    hans = read_hans(hans_path)
    inferbr_test = inferbr_groups(inferbr_test_path, "inferbr_test", limit_per_label=None, seed=44)
    hotpot_val_rows = read_jsonl(hotpot_val_path)
    hotpot_train_rows = read_jsonl(hotpot_train_path)
    train_titles = set().union(*(
        set(row.get("supporting_facts", {}).get("title", [])) for row in hotpot_train_rows
    ))
    disjoint_rows = [
        row for row in hotpot_val_rows
        if not (set(row.get("supporting_facts", {}).get("title", [])) & train_titles)
    ]
    hotpot_all = hotpot_groups(hotpot_val_rows, "hotpot_validation")
    hotpot_disjoint = hotpot_groups(disjoint_rows, "hotpot_validation_disjoint")

    artifacts = {
        "hans_test": write_jsonl(output / "hans_test.jsonl", hans),
        "inferbr_test": write_jsonl(output / "inferbr_test.jsonl", inferbr_test),
        "hotpot_validation": write_jsonl(output / "hotpot_validation_groups.jsonl", hotpot_all),
        "hotpot_validation_document_disjoint": write_jsonl(output / "hotpot_validation_document_disjoint_groups.jsonl", hotpot_disjoint),
    }
    title_overlap = train_titles & set().union(*(
        set(row.get("supporting_facts", {}).get("title", [])) for row in hotpot_val_rows
    ))
    blind_manifest = {
        "schema": "alr.round42.blind-inventory.v1",
        "frozen_before_candidate_predictions": True,
        "main_benchmark_used": False,
        "sealed_final_data_accessed": False,
        "training_split_used_for_predictions": False,
        "data_manifest_sha256": data_manifest_sha,
        "builder_sha256": sha(Path(__file__)),
        "sources": {
            "hans_file_sha256": sha(hans_path),
            "inferbr_test_file_sha256": sha(inferbr_test_path),
            "hotpotqa_validation_file_sha256": sha(hotpot_val_path),
            "hotpotqa_train_sample_sha256": sha(hotpot_train_path),
        },
        "hotpotqa": {
            "validation_questions": len(hotpot_val_rows),
            "document_disjoint_questions": len(disjoint_rows),
            "training_support_titles": len(train_titles),
            "validation_support_titles": len(set().union(*(
                set(row.get("supporting_facts", {}).get("title", [])) for row in hotpot_val_rows
            ))),
            "support_title_overlap": len(title_overlap),
            "disjointness_rule": "no supporting-fact title appears in the frozen HotpotQA training sample",
        },
        "artifacts": artifacts,
    }
    manifest_path = output / "manifest.json"
    manifest_bytes = json.dumps(blind_manifest, ensure_ascii=False, sort_keys=True, indent=2).encode("utf-8") + b"\n"
    manifest_path.write_bytes(manifest_bytes)
    print(json.dumps({"manifest": str(manifest_path.resolve().relative_to(ROOT)),
                      "manifest_sha256": hashlib.sha256(manifest_bytes).hexdigest(),
                      "artifacts": artifacts, "hotpotqa": blind_manifest["hotpotqa"]}, indent=2))


if __name__ == "__main__":
    main()
