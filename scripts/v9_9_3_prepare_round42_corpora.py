#!/usr/bin/env python3
"""Fetch and freeze external round-42 corpora with pinned provenance.

The script never reads ALR predictions, benchmark manifests, or model files.
HotpotQA/InferBR training splits are kept separate from their held-out splits;
HANS is evaluation-only. Downloaded data is written under target/round42/data.
"""
from __future__ import annotations

import csv
import hashlib
import json
import time
import urllib.parse
import urllib.request
from urllib.error import HTTPError, URLError
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "round42" / "data"
HANS_COMMIT = "7299f6f657089ce06a0f98e7e81f8d0f5b7741ce"
INFERBR_COMMIT = "b6c5e0b27e52477bbc5433d130b0a0e825cf74dc"
HOTPOT_REVISION = "1908d6afbbead072334abe2965f91bd2709910ab"
HOTPOT_TRAIN_ROWS = 90_447
HOTPOT_VALIDATION_ROWS = 7_405
HOTPOT_TRAIN_PAGES = 50
HOTPOT_VALIDATION_PAGES = 20
PAGE_SIZE = 100


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def get(url: str, timeout: int = 60) -> bytes:
    request = urllib.request.Request(
        url,
        headers={"User-Agent": "ALR-round42-research/1.0", "Accept": "application/json,*/*"},
    )
    for attempt in range(7):
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                if response.status != 200:
                    raise RuntimeError(f"HTTP {response.status}: {url}")
                return response.read()
        except HTTPError as error:
            if error.code not in (429, 500, 502, 503, 504) or attempt == 6:
                raise
            time.sleep(min(45, 2 ** (attempt + 1)))
        except URLError:
            if attempt == 6:
                raise
            time.sleep(min(30, 2 ** attempt))
    raise RuntimeError(f"retry budget exhausted: {url}")


def fetch_file(url: str, path: Path) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    resumed = path.exists()
    payload = path.read_bytes() if resumed else get(url, timeout=120)
    if not resumed:
        path.write_bytes(payload)
    return {"url": url, "path": str(path.relative_to(ROOT)), "bytes": len(payload), "sha256": sha256(payload), "resumed": resumed}


def hotpot_page(split: str, offset: int) -> tuple[int, list[dict]]:
    params = urllib.parse.urlencode({
        "dataset": "hotpotqa/hotpot_qa",
        "config": "distractor",
        "split": split,
        "offset": offset,
        "length": PAGE_SIZE,
        "revision": HOTPOT_REVISION,
    })
    payload = json.loads(get(f"https://datasets-server.huggingface.co/rows?{params}"))
    rows = [item["row"] for item in payload.get("rows", [])]
    return offset, rows


def hotpot_split(split: str, offsets: list[int], path: Path) -> dict:
    if path.exists():
        existing = path.read_bytes()
        existing_rows = [json.loads(line) for line in existing.splitlines() if line]
        if len(existing_rows) == len(offsets) * PAGE_SIZE:
            return {
                "split": split,
                "requested_offsets": offsets,
                "page_size": PAGE_SIZE,
                "rows": len(existing_rows),
                "path": str(path.relative_to(ROOT)),
                "bytes": len(existing),
                "sha256": sha256(existing),
                "deduplicated": 0,
                "resumed_from_frozen_file": True,
            }
    pages: dict[int, list[dict]] = {}
    for offset in offsets:
        page_offset, rows = hotpot_page(split, offset)
        pages[page_offset] = rows
        time.sleep(0.35)
    ordered = [row for offset in sorted(pages) for row in pages[offset]]
    seen = set()
    deduped = []
    for row in ordered:
        row_id = row.get("id")
        if not isinstance(row_id, str) or not row_id or row_id in seen:
            continue
        seen.add(row_id)
        deduped.append(row)
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = b"".join(
        json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8") + b"\n"
        for row in deduped
    )
    path.write_bytes(payload)
    return {
        "split": split,
        "requested_offsets": offsets,
        "page_size": PAGE_SIZE,
        "rows": len(deduped),
        "path": str(path.relative_to(ROOT)),
        "bytes": len(payload),
        "sha256": sha256(payload),
        "deduplicated": len(ordered) - len(deduped),
    }


def validate_hans(path: Path) -> dict:
    counts = Counter()
    heuristics = Counter()
    total = 0
    with path.open("r", encoding="utf-8") as stream:
        for line in stream:
            row = json.loads(line)
            if not all(isinstance(row.get(key), str) and row[key] for key in ("sentence1", "sentence2", "gold_label")):
                raise ValueError(f"invalid HANS row {total}")
            if row["gold_label"] not in ("entailment", "non-entailment"):
                raise ValueError(f"unknown HANS label {row['gold_label']!r}")
            total += 1
            counts[row["gold_label"]] += 1
            heuristics[row.get("heuristic", "unknown")] += 1
    if total != 30_000:
        raise ValueError(f"expected 30000 HANS rows, got {total}")
    return {"rows": total, "labels": dict(counts), "heuristics": dict(heuristics)}


def validate_inferbr(paths: dict[str, Path]) -> dict:
    summary = {}
    for split, path in paths.items():
        with path.open("r", encoding="utf-8-sig", newline="") as stream:
            rows = list(csv.DictReader(stream))
        if not rows:
            raise ValueError(f"empty InferBR {split}")
        required = {"premise", "hypothesis", "label", "reviwers_output", "low_quality"}
        if not required.issubset(rows[0]):
            raise ValueError(f"InferBR {split} schema mismatch: {list(rows[0])}")
        summary[split] = {
            "rows": len(rows),
            "generated_labels": dict(Counter(row["label"] for row in rows)),
            "reviewer_labels": dict(Counter(row["reviwers_output"] for row in rows)),
            "quality": dict(Counter(row["low_quality"] for row in rows)),
            "high_quality_reviewed": sum(
                row["low_quality"] == "N" and row["reviwers_output"] in ("Contradiction", "Entailment", "Neutral")
                for row in rows
            ),
        }
    expected = {"train": 8399, "val": 646, "test": 1758}
    for split, count in expected.items():
        if summary[split]["rows"] != count:
            raise ValueError(f"InferBR {split}: expected {count}, got {summary[split]['rows']}")
    return summary


def validate_hotpot(path: Path, expected: int) -> dict:
    total = 0
    question_types = Counter()
    levels = Counter()
    support_count = Counter()
    with path.open("r", encoding="utf-8") as stream:
        for line in stream:
            row = json.loads(line)
            context = row.get("context", {})
            titles = context.get("title", [])
            sentences = context.get("sentences", [])
            if not row.get("id") or not row.get("question") or not row.get("answer"):
                raise ValueError(f"invalid HotpotQA row {total}")
            if len(titles) != len(sentences):
                raise ValueError(f"context shape mismatch for {row['id']}")
            valid = 0
            for title, sent_id in zip(row.get("supporting_facts", {}).get("title", []), row.get("supporting_facts", {}).get("sent_id", [])):
                if title in titles:
                    index = titles.index(title)
                    if 0 <= sent_id < len(sentences[index]):
                        valid += 1
            if valid == 0:
                raise ValueError(f"no valid supporting facts for {row['id']}")
            total += 1
            question_types[row.get("type", "unknown")] += 1
            levels[row.get("level", "unknown")] += 1
            support_count[str(valid)] += 1
    if total != expected:
        raise ValueError(f"expected {expected} HotpotQA rows, got {total}")
    return {"rows": total, "types": dict(question_types), "levels": dict(levels), "valid_supporting_facts": dict(support_count)}


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    hans = OUT / "hans" / "heuristics_evaluation_set.jsonl"
    hans_license = OUT / "hans" / "LICENSE.md"
    inferbr_dir = OUT / "inferbr"
    inferbr_paths = {split: inferbr_dir / f"{split}.csv" for split in ("train", "val", "test")}
    inferbr_license = inferbr_dir / "LICENSE"
    inferbr_readme = inferbr_dir / "README.md"
    hotpot_dir = OUT / "hotpotqa"
    hotpot_train = hotpot_dir / "distractor_train_sample.jsonl"
    hotpot_validation = hotpot_dir / "distractor_validation.jsonl"
    hotpot_readme = hotpot_dir / "README.md"

    artifacts = {
        "hans": {
            "repository": "https://github.com/tommccoy1/hans",
            "commit": HANS_COMMIT,
            "license": "MIT",
            "evaluation_only": True,
            "dataset": fetch_file(
                f"https://raw.githubusercontent.com/tommccoy1/hans/{HANS_COMMIT}/heuristics_evaluation_set.jsonl", hans
            ),
            "license_file": fetch_file(
                f"https://raw.githubusercontent.com/tommccoy1/hans/{HANS_COMMIT}/LICENSE.md", hans_license
            ),
        },
        "inferbr": {
            "repository": "https://github.com/lbencke/InferBR",
            "commit": INFERBR_COMMIT,
            "license": "MIT",
            "citation": "Bencke et al. (2024), InferBR, LREC-COLING 2024, https://aclanthology.org/2024.lrec-main.793",
            "splits": {
                split: fetch_file(
                    f"https://raw.githubusercontent.com/lbencke/InferBR/{INFERBR_COMMIT}/{split}.csv", path
                )
                for split, path in inferbr_paths.items()
            },
            "license_file": fetch_file(
                f"https://raw.githubusercontent.com/lbencke/InferBR/{INFERBR_COMMIT}/LICENSE", inferbr_license
            ),
            "readme": fetch_file(
                f"https://raw.githubusercontent.com/lbencke/InferBR/{INFERBR_COMMIT}/README.md", inferbr_readme
            ),
        },
        "hotpotqa": {
            "repository": "https://huggingface.co/datasets/hotpotqa/hotpot_qa",
            "revision": HOTPOT_REVISION,
            "config": "distractor",
            "license": "CC-BY-SA-4.0",
            "citation": "Yang et al. (2018), HotpotQA: A Dataset for Diverse, Explainable Multi-hop Question Answering, EMNLP 2018, https://aclanthology.org/D18-1259/",
            "dataset_card": fetch_file(
                f"https://huggingface.co/datasets/hotpotqa/hotpot_qa/resolve/{HOTPOT_REVISION}/README.md",
                hotpot_readme,
            ),
            "training": hotpot_split(
                "train",
                [round(i * (HOTPOT_TRAIN_ROWS - PAGE_SIZE) / (HOTPOT_TRAIN_PAGES - 1)) for i in range(HOTPOT_TRAIN_PAGES)],
                hotpot_train,
            ),
            "validation": hotpot_split(
                "validation",
                [
                    round(i * (HOTPOT_VALIDATION_ROWS - PAGE_SIZE) / (HOTPOT_VALIDATION_PAGES - 1))
                    for i in range(HOTPOT_VALIDATION_PAGES)
                ],
                hotpot_validation,
            ),
        },
    }

    artifacts["hans"]["validation"] = validate_hans(hans)
    artifacts["inferbr"]["validation"] = validate_inferbr(inferbr_paths)
    artifacts["hotpotqa"]["training_validation"] = validate_hotpot(
        hotpot_train, artifacts["hotpotqa"]["training"]["rows"]
    )
    artifacts["hotpotqa"]["heldout_validation"] = validate_hotpot(
        hotpot_validation, artifacts["hotpotqa"]["validation"]["rows"]
    )
    manifest = {
        "schema": "alr.round42.external-corpora.v1",
        "blind_frozen_before_alr_predictions": True,
        "main_benchmark_used": False,
        "sealed_final_data_accessed": False,
        "training_splits": ["InferBR/train.csv", "HotpotQA/distractor/train sample"],
        "calibration_splits": ["InferBR/val.csv"],
        "blind_evaluation_splits": ["HANS/heuristics_evaluation_set.jsonl", "InferBR/test.csv", "HotpotQA/distractor/validation"],
        "sources": artifacts,
    }
    manifest_path = OUT / "manifest.json"
    manifest_bytes = json.dumps(manifest, ensure_ascii=False, sort_keys=True, indent=2).encode("utf-8") + b"\n"
    manifest_path.write_bytes(manifest_bytes)
    print(json.dumps({"manifest": str(manifest_path.relative_to(ROOT)), "manifest_sha256": sha256(manifest_bytes), "sources": artifacts}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
