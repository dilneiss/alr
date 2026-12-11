#!/usr/bin/env python3
"""Capture a source-identified, company-disjoint numeric table training cache.

Only the pinned R77 training partition supplies cases. Missing programs may be
recovered from the original pinned FinQA training file after the case allowlist
and company split are fixed. No development, primary, official validation/test,
or protected labels are read. Native requests contain source text and layout,
never answers, retrieval labels, annotated programs, or operand pointers.

The frozen R91 Rust extractor supplies canonical inventories and axes features.
Lexical residuals match its explicit row/column/cell representation. Previous
R77/R88 features, template dictionaries and learned planner weights are not used.
"""
from __future__ import annotations

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, as_completed
from copy import deepcopy
from decimal import Decimal, InvalidOperation, localcontext
from fractions import Fraction
import gzip
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import time

import numpy as np
import torch

from v9_9_3_freeze_numeric_programs_round65 import program as parse_program


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/round92/training-cache"
DATA = ROOT / "target/round77/finqa-expanded-v2"
SOURCE_MANIFEST_SHA = "2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89"
TRAIN_SHA = "b78e9504667ccd99f15d6b1c9817b4d1219da0054635fd8a68a6b4b8bc5f03b6"
ANNOTATIONS = ROOT / "target/round65/finqa/train.json"
ANNOTATIONS_SHA = "49f237eb9779b569473b26b08048867d04635a7cc39ad6a7a5664c55bb428db6"
PARSER = ROOT / "scripts/v9_9_3_freeze_numeric_programs_round65.py"
PARSER_SHA = "a02d39c542e46a7a6796ff13cc8eaef7c85de0e8268cee2fb47c2e5b3c16dedf"
NATIVE = ROOT / "target/round91/build-91a/native-table.exe"
NATIVE_SHA = "17c27768afe5958e270a05fb949603523a2721c5def4a5bb15b59b506e5f3dd5"
BUILD = ROOT / "target/round91/build-91a/build.json"
BUILD_SHA = "1ad613e16e4b54c7eeef9fbe0576e379eb9e65d760074fff9c3350b59f798220"
GRAPH = ROOT / "target/round73/graph.json"
GRAPH_SHA = "996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29"
BASE = ROOT / "target/round80/verifier.json"
BASE_SHA = "54a57e4a453350b6d9c5735645bdd874534ff8ce3b57e1bd126a7466962f528d"
CACHE_SCHEMA = "ALR-NUMERIC-TABLE-TRAINING-CACHE-1"
FEATURE_SCHEMA = "ALR-NUMERIC-TABLE-AXES-FEATURES-1"
INVENTORY_SCHEMA = "ALR-NUMERIC-TABLE-REPRESENTATION-1"
SPLIT_PREFIX = "r92-selection:"
MAX_RESPONSE_BYTES = 4_000_000
LEX = 256
WORD = re.compile(rb"[a-z]+|[0-9]+")


def digest(raw):
    return sha256(raw).hexdigest()


def encoded(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def file_sha(path):
    with path.open("rb") as stream:
        h = sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def checked(path, expected):
    raw = path.read_bytes()
    if digest(raw) != expected:
        raise ValueError(f"Frozen source identity mismatch: {path.relative_to(ROOT)}")
    return raw


def write_json(path, value):
    with path.open("xb") as stream:
        stream.write(encoded(value) + b"\n")


def partition(company):
    return "selection" if int(digest((SPLIT_PREFIX + company).encode())[:8], 16) % 5 == 0 else "fit"


def duplicate_key(row):
    return digest(encoded({"question": row["question"],
                           "record_texts": [record["text"] for record in row["records"]]}))


def source_key(value):
    return value["record"], value["start"], value["end"]


def numeric_value(surface):
    return Fraction(surface.rstrip("%").replace(",", "")) / (100 if surface.endswith("%") else 1)


def plain_records(row):
    return [{key: record[key] for key in ("id", "text", "sha256")}
            for record in row["records"]]


def payload(row, *, features=False):
    result = {
        "kind": "table_features" if features else "table_inventory",
        "records": plain_records(row),
        "tables": [{"record": index, "table_id": "finqa", "cells": record["cells"]}
                   for index, record in enumerate(row["records"]) if "cells" in record],
    }
    if features:
        result.update(question=row["question"], mode="axes")
    return result


def reject_gold(value):
    if isinstance(value, dict):
        if any(key.startswith("gold") or key in ("expected", "program", "pointers")
               for key in value):
            raise ValueError("Supervision entered a native feature request")
        for item in value.values():
            reject_gold(item)
    elif isinstance(value, list):
        for item in value:
            reject_gold(item)


def hash_token(raw):
    value = 2166136261
    for byte in raw:
        value = ((value ^ byte) * 16777619) & 0xffffffff
    return value


def lexical_norm(vector):
    # Match Rust's ordered f32 dot product, including the fractional sum of
    # separately normalized table axes. A BLAS reduction can reorder the sum.
    squared = np.add.accumulate(vector * vector, dtype=np.float32)[-1]
    return max(np.float32(1.0), np.sqrt(squared))


def lexical(raw, limit, tail=False):
    words = WORD.findall(raw.lower())
    words = words[-limit:] if tail else words[:limit]
    words = [b"#" if word[0] in b"0123456789" else word for word in words]
    output = np.zeros(LEX, dtype=np.float32)

    def add(token):
        value = hash_token(token)
        output[value % LEX] += 1 if value & 0x80000000 else -1

    for word in words:
        add(b"u:" + word)
        padded = b"^" + word + b"$"
        for i in range(len(padded) - 2):
            add(b"g:" + padded[i:i + 3])
    for left, right in zip(words, words[1:]):
        add(b"b:" + left + b":" + right)
    output /= lexical_norm(output)
    return output


def lexical_features(row, inventory):
    records = [record["text"].encode() for record in row["records"]]
    context = []
    for mention in inventory["mentions"]:
        table = mention["table"]
        if table is None:
            text = records[mention["record"]]
            before = lexical(text[:mention["start"]], 24, True)
            after = lexical(text[mention["end"]:], 24)
        else:
            before = np.zeros(LEX, dtype=np.float32)
            for name, tail in (("row_label", False), ("column_label", False), ("cell_prefix", True)):
                before += lexical(table[name].encode(), 8, tail)
            before /= lexical_norm(before)
            after = lexical(table["cell_suffix"].encode(), 24)
        context.append(np.concatenate((before, after)))
    return (torch.from_numpy(lexical(row["question"].encode(), 64)),
            torch.from_numpy(np.stack(context)))


def original_programs(rows, excluded):
    """Recover only allowlisted training annotations, after the split is frozen."""
    needed = {row["id"] for row in rows if row["id"] not in excluded and row.get("program") is None}
    raw = checked(ANNOTATIONS, ANNOTATIONS_SHA)
    recovered = {}
    for source in json.loads(raw):
        identifier = source["id"]
        if identifier not in needed:
            continue
        # The allowlist check precedes access to QA annotations. Cases assigned
        # to the original R77 development partition cannot enter this mapping.
        qa = source["qa"]
        if identifier in recovered:
            raise ValueError("Duplicate allowlisted annotation source")
        recovered[identifier] = {
            "question": qa["question"], "program": qa["program"],
            "support": sorted(qa["gold_inds"]),
        }
    if set(recovered) != needed:
        raise ValueError("Missing allowlisted training annotation")
    return recovered


def supervision(row, recovered):
    if row.get("program") is not None:
        return deepcopy(row["program"]), "frozen_r77", digest(encoded(row["program"]))
    source = recovered[row["id"]]
    if source["question"] != row["question"] or source["support"] != sorted(row["gold_support"]):
        raise ValueError("Original annotation does not match the frozen training row")
    steps = parse_program(source["program"])
    allowed = set(row["gold_support"]) | {"question"}
    for step in steps:
        for argument in step["args"]:
            if argument["kind"] != "number":
                continue
            target = Fraction(argument["value"])
            alternatives = [
                i for i, number in enumerate(row["numbers"])
                if Fraction(number["value"]) == target
                and row["records"][number["record"]]["id"] in allowed
            ]
            if not alternatives:
                raise ValueError("unbound recovered operand")
            argument["pointers"] = alternatives
    return steps, "recovered_finqa_train", digest(source["program"].encode())


def canonical_row(row, inventory, program, origin, annotation_sha):
    if inventory.get("schema") != INVENTORY_SCHEMA:
        raise ValueError("Unsupported native inventory schema")
    mentions = inventory["mentions"]
    if not mentions or inventory["canonical_mentions"] != len(mentions):
        raise ValueError("Invalid native canonical inventory")
    keys = [source_key(mention) for mention in mentions]
    if keys != sorted(set(keys)):
        raise ValueError("Canonical source order is not unique and sorted")
    raw_records = [record["text"].encode() for record in row["records"]]
    aliases = {}
    numbers = []
    for i, mention in enumerate(mentions):
        record, start, end = source_key(mention)
        raw = raw_records[record]
        surface = raw[start:end].decode()
        value = numeric_value(surface)
        observed_aliases = mention["aliases"]
        if source_key(mention) not in {source_key(a) for a in observed_aliases}:
            raise ValueError("Canonical source is absent from its own alias set")
        for alias in observed_aliases:
            key = source_key(alias)
            if key in aliases:
                raise ValueError("A source occurrence belongs to multiple canonical operands")
            ar, lo, hi = key
            if raw_records[ar][lo:hi] != raw[start:end]:
                raise ValueError("Header alias changed its exact numeric surface")
            aliases[key] = i
        # Fractions parsed from decimal source tokens always have a finite
        # decimal representation. Preserve the original decimal spelling for
        # compatibility with existing training program helpers.
        with localcontext() as context:
            context.prec = 100
            decimal_value = str(Decimal(value.numerator) / Decimal(value.denominator))
        numbers.append({
            "record": record, "start": start, "end": end, "surface": surface,
            "value": decimal_value,
            "char_start": len(raw[:start].decode()), "char_end": len(raw[:end].decode()),
            "aliases": deepcopy(observed_aliases), "table": deepcopy(mention["table"]),
        })
    original_keys = [source_key(number) for number in row["numbers"]]
    if len(set(original_keys)) != len(original_keys) or set(original_keys) != set(aliases):
        raise ValueError("source scanner differs from frozen numeric annotations")
    mapping = [aliases[key] for key in original_keys]
    result = deepcopy(row)
    result["numbers"] = numbers
    result["program"] = deepcopy(program)
    alternatives_seen = Counter()
    groups = 0
    for step in result["program"]:
        for argument in step["args"]:
            if argument["kind"] != "number":
                continue
            original = argument["pointers"]
            if not original:
                raise ValueError("Empty annotated operand alternative set")
            if any(type(index) is not int or not 0 <= index < len(mapping) for index in original):
                raise ValueError("Annotated operand pointer is outside the frozen source inventory")
            remapped = sorted({mapping[index] for index in original})
            if not remapped or any(Fraction(numbers[i]["value"]) != Fraction(argument["value"])
                                   for i in remapped):
                raise ValueError("Canonical remapping changed an annotated operand value")
            argument["pointers"] = remapped
            alternatives_seen[tuple(remapped)] += 1
            groups += 1
    if any(len(alternatives) > 1 and uses > 1 for alternatives, uses in alternatives_seen.items()):
        raise ValueError("ambiguous repeated operand identity")
    result["source_eligible"] = bool(row.get("eligible"))
    result["eligible"] = True
    result["canonicalization"] = {
        "schema": INVENTORY_SCHEMA,
        "source_row_sha256": digest(encoded(row)),
        "input_sha256": digest(encoded(payload(row))),
        "inventory_sha256": digest(encoded(inventory)),
        "original_numeric_mentions": len(original_keys),
        "original_to_canonical": mapping,
        "annotation_origin": origin,
        "annotation_sha256": annotation_sha,
        "operand_groups_preserved": groups,
        "ambiguous_operand_groups": sum(uses for alternatives, uses in alternatives_seen.items()
                                        if len(alternatives) > 1),
        "template_supervision_identity_checked": True,
    }
    return result


def safe_response(result):
    return result.get("semantic_verified") is False and result.get("action_authorized") is False


def exclusion(row, reason, phase, origin=None):
    return {
        "id": row["id"], "company": row["company"], "partition": partition(row["company"]),
        "reason": reason, "phase": phase, "annotation_origin": origin,
        "source_eligible": bool(row.get("eligible")),
        "source_row_sha256": digest(encoded(row)),
    }


def capture_shard(output, label, index, items):
    folder = output / label / f"capture-{index:05}"
    folder.mkdir(parents=True, exist_ok=False)
    input_path = folder / "inputs.jsonl"
    with input_path.open("xb") as stream:
        for row, _, _, _ in items:
            for features in (False, True):
                request = payload(row, features=features)
                reject_gold(request)
                stream.write(encoded(request) + b"\n")
    entries, excluded = [], []
    command = [str(NATIVE), str(GRAPH), GRAPH_SHA, str(BASE), BASE_SHA]
    output_digest = sha256()
    frames = 0
    process = None
    started = time.monotonic()
    with input_path.open("rb") as native_input, (folder / "stderr.txt").open("xb") as stderr, (
            folder / "outputs.jsonl.gz").open("xb") as raw_output:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw_output, mtime=0, compresslevel=3) as trace:
            process = subprocess.Popen(command, cwd=ROOT, stdin=native_input,
                                       stdout=subprocess.PIPE, stderr=stderr)
            try:
                inventory_result = None
                while True:
                    line = process.stdout.readline(MAX_RESPONSE_BYTES + 1)
                    if not line:
                        break
                    if len(line) > MAX_RESPONSE_BYTES or not line.endswith(b"\n"):
                        raise ValueError("Native feature response exceeds the frame budget")
                    trace.write(line)
                    output_digest.update(line)
                    if frames >= len(items) * 2:
                        raise ValueError("Unexpected extra native feature response")
                    result = json.loads(line)
                    if not safe_response(result):
                        raise ValueError("Native feature response changed safety flags")
                    if frames % 2 == 0:
                        inventory_result = result
                    else:
                        row, program, origin, annotation_sha = items[frames // 2]
                        if inventory_result.get("status") != "table_inventory":
                            excluded.append(exclusion(row, inventory_result.get("error", "inventory missing"),
                                                      "native_inventory", origin))
                        else:
                            try:
                                remapped = canonical_row(row, inventory_result["inventory"], program,
                                                         origin, annotation_sha)
                            except (ValueError, InvalidOperation, KeyError, IndexError, ZeroDivisionError) as error:
                                excluded.append(exclusion(row, str(error), "canonical_supervision", origin))
                            else:
                                if "features" not in result:
                                    excluded.append(exclusion(row, result.get("error", "features missing"),
                                                              "native_features", origin))
                                else:
                                    if (result.get("representation_schema") != INVENTORY_SCHEMA
                                            or result.get("mode") != "axes"):
                                        raise ValueError("Native feature representation mismatch")
                                    feature = result["features"]
                                    q = torch.tensor(feature["q"], dtype=torch.float32)
                                    n = torch.tensor(feature["n"], dtype=torch.float32)
                                    count = len(remapped["numbers"])
                                    ql, nl = lexical_features(row, inventory_result["inventory"])
                                    if (tuple(q.shape) != (128,) or tuple(n.shape) != (count, 518)
                                            or tuple(ql.shape) != (256,) or tuple(nl.shape) != (count, 512)
                                            or not 1 <= count <= 96
                                            or not all(torch.isfinite(tensor).all().item()
                                                       for tensor in (q, n, ql, nl))):
                                        raise ValueError("Invalid captured feature dimensions or values")
                                    remapped["canonicalization"]["feature_response_sha256"] = digest(line)
                                    entries.append({
                                        "row": remapped, "q": q, "n": n, "nl": nl, "ql": ql,
                                        "partition": label, "company": row["company"],
                                    })
                    frames += 1
                code = process.wait(timeout=30)
                if code or frames != len(items) * 2:
                    raise RuntimeError(f"Native capture failed: code={code}, frames={frames}")
            except BaseException:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=30)
                raise
            finally:
                process.stdout.close()
    trace = {
        "inputs": input_path.relative_to(output).as_posix(),
        "inputs_sha256": file_sha(input_path),
        "outputs": (folder / "outputs.jsonl.gz").relative_to(output).as_posix(),
        "outputs_sha256": file_sha(folder / "outputs.jsonl.gz"),
        "uncompressed_outputs_sha256": output_digest.hexdigest(),
        "stderr_sha256": file_sha(folder / "stderr.txt"),
        "frames": frames, "source_rows": len(items), "captured_rows": len(entries),
        "elapsed_seconds": time.monotonic() - started, "return_code": 0,
    }
    write_json(folder / "trace.json", trace)
    write_json(folder / "exclusions.json", excluded)
    shard = None
    if entries:
        path = folder / "features.pt"
        with path.open("xb") as stream:
            torch.save(entries, stream)
        shard = {
            "path": path.relative_to(output).as_posix(), "sha256": file_sha(path),
            "rows": len(entries), "partition": label,
            "ids": [entry["row"]["id"] for entry in entries],
            "companies": sorted({entry["company"] for entry in entries}),
            "trace": (folder / "trace.json").relative_to(output).as_posix(),
            "trace_sha256": file_sha(folder / "trace.json"),
        }
    summary = Counter()
    for entry in entries:
        row = entry["row"]
        provenance = row["canonicalization"]
        summary.update(
            rows=1, table_rows=int(bool(payload(row)["tables"])),
            original_numeric_mentions=provenance["original_numeric_mentions"],
            canonical_numeric_mentions=len(row["numbers"]),
            recovered_annotations=int(provenance["annotation_origin"] == "recovered_finqa_train"),
            previously_source_eligible=int(row["source_eligible"]),
            operand_groups_preserved=provenance["operand_groups_preserved"],
            ambiguous_operand_groups=provenance["ambiguous_operand_groups"],
        )
    return {"partition": label, "index": index, "shard": shard,
            "exclusions": excluded, "metrics": dict(summary), "trace": trace}


def verify_extractor():
    build = json.loads(checked(BUILD, BUILD_SHA))
    if (build.get("schema") != "ALR-TABLE-NATIVE-BUILD-1"
            or build.get("binary_sha256") != NATIVE_SHA
            or build.get("runtime_source_before") != build.get("runtime_source_after")
            or not build.get("source_stable") or build.get("return_code") != 0):
        raise ValueError("Invalid frozen native extractor build")
    for path, expected in ((NATIVE, NATIVE_SHA), (GRAPH, GRAPH_SHA), (BASE, BASE_SHA), (PARSER, PARSER_SHA)):
        checked(path, expected)
    # The historical build is intentional: current runtime edits cannot change
    # this extractor. Its own complete source map remains bound by BUILD_SHA.
    return {
        "binary": NATIVE.relative_to(ROOT).as_posix(), "binary_sha256": NATIVE_SHA,
        "build_manifest": BUILD.relative_to(ROOT).as_posix(), "build_manifest_sha256": BUILD_SHA,
        "graph": GRAPH.relative_to(ROOT).as_posix(), "graph_sha256": GRAPH_SHA,
        "loaded_base": BASE.relative_to(ROOT).as_posix(), "loaded_base_sha256": BASE_SHA,
        "loaded_base_used_for_features": False,
        "template_planner_loaded": False, "mode": "axes",
        "historical_source_sha256": digest(encoded(build["runtime_source_before"])),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=OUT)
    parser.add_argument("--workers", type=int)
    parser.add_argument("--shard-size", type=int, default=128)
    args = parser.parse_args()
    output = args.output.resolve()
    if ROOT not in output.parents or "target" not in output.relative_to(ROOT).parts:
        raise ValueError("Training cache must remain inside the repository target directory")
    workers = args.workers if args.workers is not None else min(4, max(1, (os.cpu_count() or 1) // 4))
    if not 1 <= workers <= 4 or not 1 <= args.shard_size <= 256:
        raise ValueError("Invalid bounded capture worker or shard setting")
    torch.set_num_threads(1)
    source_sha = file_sha(Path(__file__))
    extractor = verify_extractor()
    manifest = json.loads(checked(DATA / "manifest.json", SOURCE_MANIFEST_SHA))
    if manifest["partitions"]["train"]["sha256"] != TRAIN_SHA:
        raise ValueError("Training partition identity changed")
    rows = [json.loads(line) for line in checked(DATA / "train.jsonl", TRAIN_SHA).splitlines()]
    if len(rows) != 4379 or len({row["id"] for row in rows}) != len(rows):
        raise ValueError("Training source inventory changed")
    if any(partition(row["company"]) not in ("fit", "selection") or
           int(digest(("company:" + row["company"]).encode())[:8], 16) % 5 == 0 for row in rows):
        raise ValueError("A reserved R77 company entered the training source")
    output.mkdir(parents=True, exist_ok=False)
    split = {
        "schema": "ALR-NUMERIC-TABLE-COMPANY-SPLIT-1",
        "rule": "selection iff first 8 hex digits of sha256('r92-selection:' + company) modulo 5 equal 0",
        "training_source_sha256": TRAIN_SHA, "source_manifest_sha256": SOURCE_MANIFEST_SHA,
        "partitions": {
            label: {"ids": [row["id"] for row in rows if partition(row["company"]) == label],
                    "companies": sorted({row["company"] for row in rows if partition(row["company"]) == label})}
            for label in ("fit", "selection")
        },
        "supervision_consulted_for_split": False,
        "original_development_read": False, "primary_read": False, "protected_final_read": False,
    }
    write_json(output / "split.json", split)
    selection_keys = {duplicate_key(row) for row in rows if partition(row["company"]) == "selection"}
    excluded = {
        row["id"]: exclusion(row, "exact input duplicate of selection", "cross_partition_duplicate")
        for row in rows if partition(row["company"]) == "fit" and duplicate_key(row) in selection_keys
    }
    recovered = original_programs(rows, excluded)
    items = {"fit": [], "selection": []}
    preparation = Counter()
    for row in rows:
        if row["id"] in excluded:
            continue
        try:
            program, origin, annotation_sha = supervision(row, recovered)
        except (ValueError, InvalidOperation, KeyError, IndexError, ZeroDivisionError) as error:
            excluded[row["id"]] = exclusion(row, str(error), "annotation")
            continue
        preparation[origin] += 1
        items[partition(row["company"])].append((row, program, origin, annotation_sha))
    freeze = {
        "schema": CACHE_SCHEMA, "feature_schema": FEATURE_SCHEMA, "mode": "axes",
        "training_source_sha256": TRAIN_SHA, "source_manifest_sha256": SOURCE_MANIFEST_SHA,
        "original_annotation_source_sha256": ANNOTATIONS_SHA, "program_parser_sha256": PARSER_SHA,
        "extractor": extractor, "split_sha256": file_sha(output / "split.json"),
        "builder_sha256": source_sha,
        "head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip(),
        "numeric_budget": 96, "features": {"q": [128], "n": [None, 518], "ql": [256], "nl": [None, 512]},
        "dtype": "float32", "tensor_device": "cpu", "workers": workers,
        "logical_cpu_count": os.cpu_count(), "shard_size": args.shard_size,
        "preparation": dict(preparation),
        "source_rows": len(rows), "capture_rows": {label: len(value) for label, value in items.items()},
        "duplicate_policy": "exclude fit exact question/all-record-text collisions with selection",
        "identity_policy": "exclude repeated identical multi-pointer sets; retain repeated singletons and other alternatives",
        "fresh_planner_required": True, "templates_from_fit_only": True,
        "old_feature_cache_used": False, "old_planner_weights_used": False,
        "train_source_only": True, "development_only": True, "promotion_eligible": False,
        "gold_sent_to_extractor": False, "official_validation_read": False,
        "official_test_read": False, "primary_read": False, "protected_final_read": False,
    }
    write_json(output / "capture-freeze.json", freeze)
    write_json(output / "pre-capture-exclusions.json", list(excluded.values()))
    jobs = [
        (label, index, value[start:start + args.shard_size])
        for label, value in items.items()
        for index, start in enumerate(range(0, len(value), args.shard_size))
    ]
    results = []
    started = time.monotonic()
    print(json.dumps({"status": "capturing", "workers": workers, "shards": len(jobs),
                      "capture_rows": freeze["capture_rows"], "preparation": dict(preparation)}), flush=True)
    with ThreadPoolExecutor(max_workers=workers) as pool:
        futures = {pool.submit(capture_shard, output, label, index, values): (label, index)
                   for label, index, values in jobs}
        for future in as_completed(futures):
            result = future.result()
            results.append(result)
            print(json.dumps({"status": "captured", "partition": result["partition"],
                              "shard": result["index"], "rows": result["metrics"].get("rows", 0),
                              "excluded": len(result["exclusions"]),
                              "completed_shards": len(results), "total_shards": len(jobs)}), flush=True)
    results.sort(key=lambda result: (result["partition"], result["index"]))
    shards = [result["shard"] for result in results if result["shard"] is not None]
    for result in results:
        for row in result["exclusions"]:
            if row["id"] in excluded:
                raise ValueError("Duplicate exclusion record")
            excluded[row["id"]] = row
    partitions = {
        label: {"ids": [identifier for shard in shards if shard["partition"] == label for identifier in shard["ids"]],
                "companies": sorted({company for shard in shards if shard["partition"] == label for company in shard["companies"]}),
                "rows": sum(shard["rows"] for shard in shards if shard["partition"] == label)}
        for label in ("fit", "selection")
    }
    captured_ids = {identifier for group in partitions.values() for identifier in group["ids"]}
    if (len(captured_ids) + len(excluded) != len(rows) or captured_ids & excluded.keys()
            or set(partitions["fit"]["companies"]) & set(partitions["selection"]["companies"])
            or not all(group["rows"] > 0 for group in partitions.values())):
        raise ValueError("Incomplete or overlapping training cache accounting")
    metrics = Counter()
    for result in results:
        metrics.update(result["metrics"])
    exclusion_counts = Counter(f"{row['phase']}: {row['reason']}" for row in excluded.values())
    write_json(output / "exclusions.json", [excluded[row["id"]] for row in rows if row["id"] in excluded])
    if file_sha(Path(__file__)) != source_sha:
        raise ValueError("Cache builder source changed during capture")
    verify_extractor()
    final = {
        **freeze, "partitions": partitions, "shards": shards, "metrics": dict(metrics),
        "excluded_rows": len(excluded), "exclusion_counts": dict(exclusion_counts),
        "exclusions_sha256": file_sha(output / "exclusions.json"),
        "capture_freeze_sha256": file_sha(output / "capture-freeze.json"),
        "elapsed_seconds": time.monotonic() - started,
        "limitations": [
            "Human program and record annotations provide weak alternative operand roles.",
            "Company selection is inside the former training source and is not final qualification.",
            "Program identity ambiguity is excluded rather than resolved by numerical equality.",
            "Correct representation and arithmetic do not certify semantic truth or authorize action.",
        ],
    }
    write_json(output / "manifest.json", final)
    print(json.dumps({"status": "complete", "manifest_sha256": file_sha(output / "manifest.json"),
                      "partitions": {label: group["rows"] for label, group in partitions.items()},
                      "metrics": dict(metrics), "exclusions": dict(exclusion_counts)}, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
