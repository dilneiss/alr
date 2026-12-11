#!/usr/bin/env python3
"""Fresh axes planner fit with company-disjoint native checkpoint selection.

The fit and selection sets come only from the pinned training-source cache.
Previously observed development outcomes never select a checkpoint. GPU use is
offline only; exported float32 weights run in the source-bound Rust evaluator.
"""
from __future__ import annotations

import argparse
from collections import Counter
from copy import deepcopy
import json
import os
from pathlib import Path
import random
import subprocess
import time

os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG", ":4096:8")

import numpy as np
import torch

from v9_9_3_build_table_round91 import sources as runtime_sources
from v9_9_3_build_table_training_round92 import (
    CACHE_SCHEMA, FEATURE_SCHEMA, GRAPH_SHA, INVENTORY_SCHEMA, SOURCE_MANIFEST_SHA, TRAIN_SHA,
    partition,
)
from v9_9_3_eval_table_round91 import (
    BASE, GRAPH, PINS, ROOT, check_file, encoded, file_sha, jsonl, reject_gold,
    safety_errors, score_result, supported, table_input, verify_build_manifest,
    write_json,
)
from v9_9_3_train_numeric_templates_round88 import (
    CONSTANTS, OPS, bound_program, live, template,
)
from v9_9_3_train_program_tree_round67 import exact_result, negatives
from v9_9_3_table_planner_round92 import BatchTemplatePlan, self_test


SCHEMA = "ALR-TABLE-TRAINING-92"
SELECTION_RULE = "maximize_correct_with_annotated_support_then_correct_then_earliest_step"
SOURCE_PATTERN = "v9_9_3_*.py"
MAX_SLOTS = 12
CONTRAST_WIDTH = 5


def source_hashes():
    return {path.relative_to(ROOT).as_posix(): file_sha(path)
            for path in sorted((ROOT / "scripts").glob(SOURCE_PATTERN))}


def checked_relative(value):
    path = (ROOT / str(value).replace("\\", "/")).resolve()
    if ROOT not in path.parents or not path.is_file():
        raise ValueError("Artifact is not an existing repository file")
    return path


def load_cache(path, expected):
    check_file(path, expected)
    manifest = json.loads(path.read_bytes())
    if (manifest.get("schema") != CACHE_SCHEMA or manifest.get("feature_schema") != FEATURE_SCHEMA
            or manifest.get("mode") != "axes"
            or manifest.get("training_source_sha256") != TRAIN_SHA
            or manifest.get("source_manifest_sha256") != SOURCE_MANIFEST_SHA
            or manifest.get("extractor", {}).get("graph_sha256") != GRAPH_SHA
            or not manifest.get("fresh_planner_required")
            or not manifest.get("templates_from_fit_only")
            or manifest.get("old_planner_weights_used") is not False
            or manifest.get("old_feature_cache_used") is not False):
        raise ValueError("Unsupported or contaminated training cache")
    for name in ("primary_read", "protected_final_read", "official_validation_read", "official_test_read"):
        if manifest.get(name) is not False:
            raise ValueError("Cache opened an excluded partition")
    result = {"fit": [], "selection": []}
    seen = set()
    for shard in manifest["shards"]:
        source = (path.parent / shard["path"]).resolve()
        if path.parent not in source.parents:
            raise ValueError("Cache shard escapes its manifest directory")
        check_file(source, shard["sha256"])
        entries = torch.load(source, map_location="cpu", weights_only=True)
        if (len(entries) != shard["rows"]
                or [entry["row"]["id"] for entry in entries] != shard["ids"]):
            raise ValueError("Cache shard inventory mismatch")
        for entry in entries:
            label = entry["partition"]
            row = entry["row"]
            if (label != shard["partition"] or label != partition(entry["company"])
                    or entry["company"] != row["company"] or row["id"] in seen):
                raise ValueError("Overlapping or inconsistent cache case")
            seen.add(row["id"])
            count = len(row["numbers"])
            for key, shape in (("q", (128,)), ("n", (count, 518)),
                               ("ql", (256,)), ("nl", (count, 512))):
                value = entry[key]
                if value.dtype != torch.float32 or tuple(value.shape) != shape or not torch.isfinite(value).all():
                    raise ValueError("Cache tensor schema mismatch")
            if not 1 <= count <= 96:
                raise ValueError("Cache mention budget mismatch")
            result[label].append(entry)
    for label, entries in result.items():
        group = manifest["partitions"][label]
        if ([entry["row"]["id"] for entry in entries] != group["ids"]
                or sorted({entry["company"] for entry in entries}) != group["companies"]):
            raise ValueError("Cache partition inventory mismatch")
    if (not all(result.values())
            or {entry["company"] for entry in result["fit"]}
            & {entry["company"] for entry in result["selection"]}):
        raise ValueError("Empty or overlapping company partition")
    return manifest, result


def distinct_assignment(targets):
    """Deterministic bipartite matching; equal numeric values are not identities."""
    matched = {}

    def augment(slot, visited):
        for source in targets[slot]:
            if source in visited:
                continue
            visited.add(source)
            previous = matched.get(source)
            if previous is None or augment(previous, visited):
                matched[source] = slot
                return True
        return False

    for slot in sorted(range(len(targets)), key=lambda i: (len(targets[i]), i)):
        if not augment(slot, set()):
            return None
    result = [0] * len(targets)
    for source, slot in matched.items():
        result[slot] = source
    return result


def annotated_program(shape, assignment):
    return tuple((OPS[op], tuple(("pointer", assignment[value]) if kind == 0
                                else ("constant", CONSTANTS[value]) if kind == 1
                                else ("step", value) for kind, value in (left, right)))
                 for op, left, right in shape)


def answer_matches(value, gold):
    """The frozen R66/R88 answer rule, applied only to training annotations."""
    if value is None:
        return False
    if isinstance(value, bool):
        return (isinstance(gold, str) and gold.casefold() in ("yes", "no")
                and value == (gold.casefold() == "yes"))
    return isinstance(gold, (int, float)) and abs(float(value) - gold) <= 5.000001e-6


def has_unsupported_blank_table_cell(row):
    """Exclude non-corner blank cells the native Rust layout rejects.

    The frozen source may contain an empty placeholder for an absent table
    value. A placeholder is not a numeric observation and must not be used
    to supervise a candidate whose native runtime rejects that layout.
    Preserve the row in the explicit exclusion inventory; do not silently
    remove or fabricate a cell in the frozen source.
    """
    return any(
        not cell["cell"].strip()
        and (cell["row"], cell["column"]) != (0, 0)
        for record in row["records"]
        for cell in record.get("cells", ())
    )


def prepare_cases(partitions):
    accepted = {"fit": [], "selection": []}
    excluded = []
    for label, entries in partitions.items():
        for entry in entries:
            reason = None
            if has_unsupported_blank_table_cell(entry["row"]):
                excluded.append({
                    "id": entry["row"]["id"],
                    "partition": label,
                    "reason": "unsupported blank table cell outside structural corner",
                })
                continue
            try:
                shape, targets = template(entry["row"])
                targets = [tuple(sorted(set(group))) for group in targets]
                assignment = distinct_assignment(targets)
                if (not 1 <= len(shape) <= 6 or not live(shape)
                        or not 1 <= len(targets) <= MAX_SLOTS):
                    reason = "unsupported live shape or slot budget"
                elif assignment is None:
                    reason = "no distinct assignment satisfies annotated source alternatives"
                else:
                    result = exact_result(entry["row"], annotated_program(shape, assignment))
                    consistent = answer_matches(result, entry["row"]["gold_answer"])
                    if result is None:
                        reason = "annotated program is not exactly executable"
                    elif label == "fit" and not consistent:
                        reason = "fit annotation disagrees with the frozen answer criterion"
                    elif label == "fit" and all(
                            entry["row"]["records"][entry["row"]["numbers"][i]["record"]]["id"] == "question"
                            for i in assignment):
                        reason = "fit annotation uses only question source operands"
                    else:
                        entry.update(shape=shape, targets=targets, positive=assignment,
                                     annotation_answer_consistent=consistent)
            except (ValueError, KeyError, IndexError, TypeError) as error:
                reason = f"annotation structure: {type(error).__name__}"
            if reason is not None:
                excluded.append({"id": entry["row"]["id"], "partition": label, "reason": reason})
            else:
                accepted[label].append(entry)
    counts = Counter(entry["shape"] for entry in accepted["fit"])
    shapes = sorted(counts, key=lambda shape: (-counts[shape], shape))
    if not 1 <= len(shapes) <= 1024 or not all(accepted.values()):
        raise ValueError("Invalid fit-derived template inventory or empty partition")
    lookup = {shape: index for index, shape in enumerate(shapes)}
    for entries in accepted.values():
        for entry in entries:
            entry["template_id"] = lookup.get(entry["shape"], -1)
    return accepted, shapes, lookup, counts, excluded


def prepare_negatives(entries, lookup, seed):
    rng = np.random.default_rng(seed + 101)
    count = Counter()
    for index, entry in enumerate(entries):
        program = annotated_program(entry["shape"], entry["positive"])
        pool = negatives(entry["row"], program, rng)
        selected = []
        seen = set()
        for position in rng.permutation(len(pool)):
            if answer_matches(exact_result(entry["row"], pool[position]), entry["row"]["gold_answer"]):
                count["answer_equivalent_negatives_rejected"] += 1
                continue
            shape, assignment = bound_program(pool[position])
            key = (shape, tuple(assignment))
            if (shape not in lookup or key in seen or not live(shape)
                    or not 1 <= len(assignment) <= MAX_SLOTS
                    or len(set(assignment)) != len(assignment)):
                continue
            # The independent exact arithmetic filter in negatives() rejects
            # equivalent answers and commutative reorderings.
            seen.add(key)
            selected.append((lookup[shape], tuple(assignment)))
            if len(selected) == 12:
                break
        entry["negative_pool"] = selected
        count.update(rows=1, negative_candidates=len(selected), rows_with_negatives=bool(selected))
        if (index + 1) % 500 == 0:
            print(json.dumps({"status": "preparing_training_negatives", "rows": index + 1}), flush=True)
    return dict(count)


def collate(entries, device, rng=None, contrast=False):
    count = len(entries)
    width = max(len(entry["n"]) for entry in entries)
    batch = {
        "q": torch.stack([entry["q"] for entry in entries]),
        "ql": torch.stack([entry["ql"] for entry in entries]),
        "n": torch.zeros(count, width, 518),
        "nl": torch.zeros(count, width, 512),
        "mention_mask": torch.zeros(count, width, dtype=torch.bool),
    }
    targets = torch.zeros(count, MAX_SLOTS, width, dtype=torch.bool)
    ids = torch.tensor([entry["template_id"] for entry in entries], dtype=torch.long)
    candidate_ids = torch.zeros(count, CONTRAST_WIDTH, dtype=torch.long)
    assignments = torch.zeros(count, CONTRAST_WIDTH, MAX_SLOTS, dtype=torch.long)
    candidate_mask = torch.zeros(count, CONTRAST_WIDTH, dtype=torch.bool)
    for i, entry in enumerate(entries):
        n = len(entry["n"])
        batch["n"][i, :n] = entry["n"]
        batch["nl"][i, :n] = entry["nl"]
        batch["mention_mask"][i, :n] = True
        for j, allowed in enumerate(entry["targets"]):
            targets[i, j, list(allowed)] = True
        if contrast:
            if rng is None or entry["template_id"] < 0:
                raise ValueError("Training contrast requires a fit case and RNG")
            candidates = [(entry["template_id"], entry["positive"])]
            pool = entry["negative_pool"]
            candidates.extend(pool[j] for j in rng.choice(len(pool), min(CONTRAST_WIDTH - 1, len(pool)),
                                                         replace=False))
            for j, (template_id, assignment) in enumerate(candidates):
                candidate_ids[i, j] = template_id
                assignments[i, j, :len(assignment)] = torch.tensor(assignment)
                candidate_mask[i, j] = True
    batch = {key: value.to(device) for key, value in batch.items()}
    return (batch, ids.to(device), targets.to(device), candidate_ids.to(device),
            assignments.to(device), candidate_mask.to(device))


def synchronize(device):
    if device == "cuda":
        torch.cuda.synchronize()


def choose_device(shapes, entries, requested, requested_batch, seed):
    candidates = ["cpu"]
    if torch.cuda.is_available():
        candidates.append("cuda")
    if requested != "auto":
        if requested not in candidates:
            raise ValueError("Requested training device is unavailable")
        candidates = [requested]
    probes = []
    best = None
    for device in candidates:
        batches = [requested_batch] if requested_batch else ([32, 64, 128] if device == "cuda" else [32])
        for size in batches:
            size = min(size, len(entries))
            if device == "cuda":
                free, total = torch.cuda.mem_get_info()
                # Reserve space for the desktop and other work. The actual
                # forward/backward probe remains authoritative for feasibility.
                if free < 512 * 1024 * 1024:
                    probes.append({"device": device, "batch": size, "status": "insufficient_free_vram"})
                    continue
            torch.manual_seed(seed)
            probe = None
            try:
                probe = BatchTemplatePlan(shapes).to(device)
                args = collate(entries[:size], device, np.random.default_rng(seed), contrast=True)
                for _ in range(2):
                    probe.zero_grad(set_to_none=True)
                    probe.loss_batch(*args).backward()
                synchronize(device)
                start = time.monotonic()
                for _ in range(3):
                    probe.zero_grad(set_to_none=True)
                    value = probe.loss_batch(*args)
                    if not torch.isfinite(value):
                        raise ValueError("Nonfinite device-probe objective")
                    value.backward()
                synchronize(device)
                elapsed = time.monotonic() - start
                throughput = 3 * size / elapsed
                observation = {"device": device, "batch": size, "status": "passed",
                               "elapsed_seconds": elapsed, "samples_per_second": throughput}
                probes.append(observation)
                if best is None or throughput > best[0]:
                    best = throughput, device, size
            except torch.cuda.OutOfMemoryError:
                if device != "cuda":
                    raise
                probes.append({"device": device, "batch": size, "status": "out_of_memory"})
            finally:
                del probe
                if device == "cuda":
                    torch.cuda.empty_cache()
    if best is None:
        raise ValueError("No training device passed its bounded computation probe")
    return best[1], best[2], probes


def export_model(model, shapes, directory):
    directory.mkdir(parents=True, exist_ok=False)
    weights = directory / "weights.pt"
    state = {name: value.detach().cpu() for name, value in model.state_dict().items()}
    if not all(torch.isfinite(value).all() for value in state.values()):
        raise ValueError("Nonfinite export tensor")
    with weights.open("xb") as stream:
        torch.save(state, stream)
    planner = directory / "planner.json"
    write_json(planner, {
        "schema": "ALR-NATIVE-NUMERIC-TEMPLATE-1", "graph_sha256": GRAPH_SHA,
        "representation": {"schema": INVENTORY_SCHEMA, "mode": "axes"},
        "templates": shapes,
        "tensors": {name: {"shape": list(value.shape), "values": value.flatten().tolist()}
                    for name, value in state.items()},
    })
    return {"weights_path": weights.relative_to(ROOT).as_posix(), "weights_sha256": file_sha(weights),
            "planner_path": planner.relative_to(ROOT).as_posix(), "planner_sha256": file_sha(planner)}


def native_run(candidate, build_binding, model_binding, requests, directory, purpose):
    directory.mkdir(parents=True, exist_ok=False)
    source = directory / "inputs.jsonl"
    with source.open("xb") as stream:
        for request in requests:
            reject_gold(request)
            stream.write(encoded(request) + b"\n")
    planner = checked_relative(model_binding["planner_path"])
    check_file(planner, model_binding["planner_sha256"])
    binary_sha = file_sha(candidate)
    freeze = {
        "purpose": purpose, "rows": len(requests), "binary_sha256": binary_sha,
        "build_manifest": build_binding, **model_binding,
        "inputs_sha256": file_sha(source), "outcome_labels_sent_to_executable": False,
        "annotated_programs_supplied": purpose == "training_feature_and_score_parity",
        "graph_sha256": PINS[GRAPH], "loaded_base_sha256": PINS[BASE],
        "semantic_verified": False, "action_authorized": False,
    }
    write_json(directory / "freeze.json", freeze)
    command = [str(candidate), str(ROOT / GRAPH), PINS[GRAPH],
               str(ROOT / BASE), PINS[BASE], str(planner), model_binding["planner_sha256"]]
    start = time.monotonic()
    with source.open("rb") as stdin, (directory / "outputs.jsonl").open("xb") as stdout, (
            directory / "stderr.txt").open("xb") as stderr:
        process = subprocess.Popen(command, stdin=stdin, stdout=stdout, stderr=stderr, cwd=ROOT)
        while True:
            try:
                code = process.wait(timeout=30)
                break
            except subprocess.TimeoutExpired:
                print(json.dumps({"status": purpose, "elapsed_seconds": round(time.monotonic() - start, 1)}),
                      flush=True)
    prediction = {
        "binary_sha256": binary_sha, "planner_sha256": model_binding["planner_sha256"],
        "inputs_sha256": freeze["inputs_sha256"],
        "outputs_sha256": file_sha(directory / "outputs.jsonl"),
        "return_code": code, "elapsed_seconds": time.monotonic() - start,
        "outcomes_scored": False,
        "gold_sent_to_executable": purpose == "training_feature_and_score_parity",
        "outcome_labels_sent_to_executable": False,
        "annotated_programs_supplied": purpose == "training_feature_and_score_parity",
    }
    write_json(directory / "prediction-freeze.json", prediction)
    if code:
        raise RuntimeError(f"Native {purpose} failed with exit {code}; outputs retained")
    check_file(candidate, binary_sha)
    check_file(planner, model_binding["planner_sha256"])
    check_file(source, freeze["inputs_sha256"])
    check_file(ROOT / GRAPH, PINS[GRAPH])
    check_file(ROOT / BASE, PINS[BASE])
    check_file(ROOT / build_binding["path"], build_binding["sha256"])
    responses = list(jsonl(directory / "outputs.jsonl"))
    if len(responses) != len(requests) or any(safety_errors(row) for row in responses):
        raise ValueError("Native response inventory or authorization flags changed")
    return responses, prediction


@torch.no_grad()
def head_diagnostics(model, entries, device):
    metrics = Counter(rows=len(entries))
    observations = []
    for offset in range(0, len(entries), 64):
        rows = entries[offset:offset + 64]
        batch = collate(rows, device)[0]
        encoded_batch = model.encode_batch(batch)
        ranks = encoded_batch["rank"].topk(min(16, encoded_batch["rank"].shape[1]), dim=-1).indices.cpu()
        known = [i for i, entry in enumerate(rows) if entry["template_id"] >= 0]
        binding_rows = {}
        if known:
            selected = [rows[i] for i in known]
            args = collate(selected, device)
            enc = model.encode_batch(args[0])
            binding = model.bind_batch(enc, args[1])
            chosen = binding["probability"].argmax(-1).cpu().tolist()
            for original, assignment in zip(known, chosen, strict=True):
                binding_rows[original] = assignment
        for i, entry in enumerate(rows):
            tid = entry["template_id"]
            shape_known = tid >= 0
            shape_top1 = shape_known and int(ranks[i, 0]) == tid
            shape_top16 = shape_known and tid in ranks[i].tolist()
            assignment = binding_rows.get(i, [])[:len(entry["targets"])]
            matches = [value in allowed for value, allowed in zip(assignment, entry["targets"])]
            binding_exact = (shape_known and len(matches) == len(entry["targets"])
                             and all(matches) and len(set(assignment)) == len(assignment))
            ambiguous = any(len(allowed) > 1 for allowed in entry["targets"])
            stratum = "ambiguous" if ambiguous else "singleton"
            metrics.update(shape_known=shape_known, shape_top1=shape_top1, shape_top16=shape_top16,
                           supplied_shape_binding_exact=binding_exact,
                           weak_shape_and_binding_exact=shape_top1 and binding_exact)
            metrics[f"{stratum}_rows"] += 1
            metrics[f"{stratum}_supplied_shape_binding_exact"] += binding_exact
            observations.append({
                "id": entry["row"]["id"], "shape_known": shape_known,
                "shape_top1": shape_top1, "shape_top16": shape_top16,
                "supplied_shape_binding_exact": binding_exact, "stratum": stratum,
            })
    return {"metrics": dict(metrics), "observations": observations,
            "diagnostic_only": True, "binding_uses_annotated_shape": True,
            "weak_annotation_agreement_is_not_semantic_proof": True}


def select_checkpoint(candidate, build_binding, model_binding, entries, directory):
    requests = [table_input(entry["row"], "axes") for entry in entries]
    responses, prediction = native_run(candidate, build_binding, model_binding, requests,
                                       directory, "native_checkpoint_selection")
    metrics = Counter(rows=len(entries))
    errors = Counter()
    observations = []
    for entry, response in zip(entries, responses, strict=True):
        row = entry["row"]
        candidates = response.get("candidates", [])
        first = candidates[0] if candidates else None
        correct = bool(first and score_result(first["replay"], row["gold_answer"]))
        grounded = bool(correct and supported(row, first["replay"]))
        oracle = any(score_result(value["replay"], row["gold_answer"]) for value in candidates)
        metrics.update(correct=correct, correct_with_gold_support=grounded,
                       executed=first is not None, numeric_beam_oracle=oracle)
        if response.get("error"):
            errors[response["error"]] += 1
        observations.append({"id": row["id"], "correct": correct,
                             "correct_with_gold_support": grounded,
                             "executed": first is not None, "oracle": oracle,
                             "selected": first, "error": response.get("error")})
    result = {"metrics": dict(metrics), "errors": dict(errors), "observations": observations,
              "prediction_freeze_sha256": file_sha(directory / "prediction-freeze.json"),
              "outputs_sha256": prediction["outputs_sha256"],
              "selection_only": True, "promotion_eligible": False}
    write_json(directory / "results.json", result)
    return result


def native_program(entry):
    output = []
    for op, args in annotated_program(entry["shape"], entry["positive"]):
        operands = []
        for kind, value in args:
            if kind == "pointer":
                number = entry["row"]["numbers"][value]
                operands.append({key: number[key] for key in ("record", "start", "end")} | {"kind": "source"})
            elif kind == "constant":
                operands.append({"kind": "constant", "value": value})
            else:
                operands.append({"kind": "step", "index": value})
        output.append({"op": op, "args": operands})
    return output


@torch.no_grad()
def feature_parity(model, candidate, build_binding, model_binding, entries, directory):
    selected = []
    for tables in (False, True):
        group = [entry for entry in entries
                 if any("cells" in record for record in entry["row"]["records"]) == tables]
        selected.extend(group[:8])
    if not selected:
        raise ValueError("No training cases available for source-bound parity")
    requests = []
    for entry in selected:
        feature = table_input(entry["row"], "axes")
        feature["kind"] = "table_features"
        rank = table_input(entry["row"], "axes")
        rank["programs"] = [native_program(entry)]
        requests.extend((feature, rank))
    responses, prediction = native_run(candidate, build_binding, model_binding, requests,
                                       directory, "training_feature_and_score_parity")
    observations = []
    for i, entry in enumerate(selected):
        feature, ranking = responses[2 * i:2 * i + 2]
        if "features" not in feature or len(ranking.get("candidates", [])) != 1:
            raise ValueError("Native parity did not produce the requested features and program")
        errors = []
        for key in ("q", "n"):
            actual = torch.tensor(feature["features"][key], dtype=torch.float32)
            if tuple(actual.shape) != tuple(entry[key].shape):
                raise ValueError("Native feature parity shape mismatch")
            errors.append(float((actual - entry[key]).abs().max()))
        enc = model.encode(entry)
        binding = model.binding(enc, entry["template_id"], len(entry["targets"]))
        expected = float(model.score(enc, entry["template_id"], entry["shape"], binding, entry["positive"]))
        actual_score = float(ranking["candidates"][0]["proposal"]["score"])
        error = abs(expected - actual_score)
        tolerance = 2e-4 + 2e-5 * abs(expected)
        passed = max(errors) <= 1e-7 and error <= tolerance
        observations.append({"id": entry["row"]["id"], "feature_max_abs_error": max(errors),
                             "python_score": expected, "native_score": actual_score,
                             "score_abs_error": error, "score_tolerance": tolerance, "passed": passed})
    report = {
        "schema": "ALR-TABLE-NATIVE-PARITY-92", "passed": all(row["passed"] for row in observations),
        "training_fit_cases_only": True, "rows": len(observations),
        "features_checked": ["q", "n"],
        "score_checks_lexical_encoding_binding_and_composition": True,
        "binary_sha256": prediction["binary_sha256"], **model_binding,
        "observations": observations, "promotion_eligible": False,
    }
    write_json(directory / "results.json", report)
    if not report["passed"]:
        raise ValueError("Native feature or scorer parity failed; outputs retained")
    return directory / "results.json"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache-manifest", type=Path, required=True)
    parser.add_argument("--cache-manifest-sha", required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--build-manifest", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--device", choices=("auto", "cpu", "cuda"), default="auto")
    parser.add_argument("--batch-size", type=int, default=0)
    parser.add_argument("--steps", type=int, default=1600)
    parser.add_argument("--checkpoint-every", type=int, default=400)
    parser.add_argument("--seed", type=int, default=120)
    args = parser.parse_args()
    if (not 1 <= args.steps <= 10000 or not 1 <= args.checkpoint_every <= args.steps
            or args.steps % args.checkpoint_every or not 0 <= args.batch_size <= 256):
        raise ValueError("Invalid predeclared training schedule")
    output = args.output.resolve()
    if ROOT not in output.parents or "target" not in output.relative_to(ROOT).parts:
        raise ValueError("Training output must remain inside repository target")
    candidate = args.candidate.resolve()
    cache_path = args.cache_manifest.resolve()
    build_path = args.build_manifest.resolve()
    build_binding = verify_build_manifest(candidate, build_path)
    build = json.loads(build_path.read_bytes())
    if runtime_sources() != build["runtime_source_after"]:
        raise ValueError("Runtime source differs from the chosen native build")
    for name in (GRAPH, BASE):
        check_file(ROOT / name, PINS[name])
    torch.set_num_threads(min(4, max(1, (os.cpu_count() or 1) // 2)))
    torch.use_deterministic_algorithms(True)
    torch.backends.cuda.matmul.allow_tf32 = False
    torch.set_float32_matmul_precision("highest")
    cache, partitions = load_cache(cache_path, args.cache_manifest_sha)
    cases, shapes, lookup, counts, excluded = prepare_cases(partitions)
    cache_ids = {entry["row"]["id"] for rows in partitions.values() for entry in rows}
    accepted_ids = {entry["row"]["id"] for rows in cases.values() for entry in rows}
    excluded_ids = {row["id"] for row in excluded}
    if (accepted_ids & excluded_ids or accepted_ids | excluded_ids != cache_ids
            or len(excluded_ids) != len(excluded)):
        raise ValueError("Incomplete or overlapping training exclusion accounting")
    output.mkdir(parents=True, exist_ok=False)
    initial_sources = source_hashes()
    write_json(output / "training-exclusions.json", excluded)
    inventory = {
        "schema": "ALR-NATIVE-NUMERIC-TEMPLATES-92", "templates": shapes,
        "counts": [counts[shape] for shape in shapes],
        "fit_ids": [entry["row"]["id"] for entry in cases["fit"]],
        "selection_ids": [entry["row"]["id"] for entry in cases["selection"]],
        "fit_companies": sorted({entry["company"] for entry in cases["fit"]}),
        "selection_companies": sorted({entry["company"] for entry in cases["selection"]}),
        "selection_unknown_shapes": sum(entry["template_id"] < 0 for entry in cases["selection"]),
        "selection_inconsistent_annotations_retained": sum(
            not entry["annotation_answer_consistent"] for entry in cases["selection"]),
        "templates_fit_only": True, "initialization": "fresh",
        "cache_manifest_sha256": args.cache_manifest_sha,
    }
    write_json(output / "inventory.json", inventory)
    protocol = {
        "schema": SCHEMA, "seed": args.seed, "steps": args.steps,
        "checkpoint_steps": list(range(args.checkpoint_every, args.steps + 1, args.checkpoint_every)),
        "selection_rule": SELECTION_RULE, "initialization": "fresh",
        "templates_fit_only": True, "representation_schema": INVENTORY_SCHEMA, "mode": "axes",
        "optimizer": {"type": "AdamW", "learning_rate": 0.001, "weight_decay": 0.01,
                      "gradient_norm_limit": 2.0},
        "objective": ["template_cross_entropy", "alternative_set_binding_nll",
                      "wrong_result_complete_program_contrast"],
        "batch_rule": "explicit override or highest measured feasible device-probe throughput",
        "requested_device": args.device, "requested_batch": args.batch_size,
        "cache_manifest_path": cache_path.relative_to(ROOT).as_posix(),
        "cache_manifest_sha256": args.cache_manifest_sha,
        "inventory_sha256": file_sha(output / "inventory.json"),
        "training_exclusions_path": (output / "training-exclusions.json").relative_to(ROOT).as_posix(),
        "training_exclusions_sha256": file_sha(output / "training-exclusions.json"),
        "training_exclusion_counts": dict(Counter(row["partition"] + ": " + row["reason"] for row in excluded)),
        "accepted_and_excluded_ids_account_for_cache": True,
        "candidate_sha256": file_sha(candidate), "build_manifest": build_binding,
        "training_source_hashes": initial_sources,
        "development_used_for_selection": False, "primary_read": False,
        "protected_final_read": False, "official_validation_read": False, "official_test_read": False,
        "native_score_parity_absolute_tolerance": 0.0002,
        "native_score_parity_relative_tolerance": 0.00002,
        "native_feature_parity_absolute_tolerance": 0.0000001,
        "promotion_eligible": False,
    }
    write_json(output / "protocol.json", protocol)
    print(json.dumps({"status": "protocol_frozen", "fit": len(cases["fit"]),
                      "selection": len(cases["selection"]), "templates": len(shapes),
                      "unknown_selection_shapes": inventory["selection_unknown_shapes"]}), flush=True)
    scalar_parity = self_test("cpu")
    write_json(output / "batch-parity-cpu.json", scalar_parity)
    negative_metrics = prepare_negatives(cases["fit"], lookup, args.seed)
    device, batch_size, probes = choose_device(shapes, cases["fit"], args.device, args.batch_size, args.seed)
    if device == "cuda":
        write_json(output / "batch-parity-cuda.json", self_test("cuda"))
    hardware = {"device": device, "batch_size": batch_size, "probes": probes,
                "torch_version": torch.__version__, "cpu_threads": torch.get_num_threads(),
                "logical_cpu_count": os.cpu_count(), "cuda_available": torch.cuda.is_available()}
    if device == "cuda":
        properties = torch.cuda.get_device_properties(0)
        hardware.update(gpu_name=properties.name, vram_bytes=properties.total_memory,
                        compute_capability=[properties.major, properties.minor])
    write_json(output / "hardware.json", hardware)
    torch.manual_seed(args.seed)
    random.seed(args.seed)
    rng = np.random.default_rng(args.seed)
    model = BatchTemplatePlan(shapes).to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.001, weight_decay=0.01)
    # Validate exported arithmetic scoring before spending the training budget.
    initial_binding = export_model(model, shapes, output / "initial")
    feature_parity(deepcopy(model).cpu(), candidate, build_binding, initial_binding,
                   cases["fit"], output / "initial-parity")
    checkpoints = []
    training_seconds = 0.0
    seen = set()
    started = time.monotonic()
    print(json.dumps({"status": "training", "device": device, "batch_size": batch_size}), flush=True)
    with (output / "training-log.jsonl").open("xb") as log:
        for step in range(1, args.steps + 1):
            start = time.monotonic()
            model.train()
            indices = rng.choice(len(cases["fit"]), batch_size, replace=False)
            entries = [cases["fit"][index] for index in indices]
            seen.update(entry["row"]["id"] for entry in entries)
            batch = collate(entries, device, rng, contrast=True)
            optimizer.zero_grad(set_to_none=True)
            loss = model.loss_batch(*batch)
            if not torch.isfinite(loss):
                raise ValueError("Nonfinite source-bound training objective")
            loss.backward()
            norm = torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0, error_if_nonfinite=True)
            optimizer.step()
            synchronize(device)
            elapsed = time.monotonic() - start
            training_seconds += elapsed
            observation = {"step": step, "loss": float(loss.detach()), "gradient_norm": float(norm),
                           "training_seconds": elapsed}
            log.write(encoded(observation) + b"\n")
            if step % 100 == 0:
                log.flush()
                print(json.dumps({"status": "training", **observation}), flush=True)
            if step % args.checkpoint_every:
                continue
            model.eval()
            folder = output / "checkpoints" / f"step-{step:05}"
            binding = export_model(model, shapes, folder)
            with (folder / "resume-state.pt").open("xb") as stream:
                torch.save({"optimizer": optimizer.state_dict(), "step": step,
                            "numpy_rng": rng.bit_generator.state,
                            "torch_rng": torch.get_rng_state(),
                            "cuda_rng": torch.cuda.get_rng_state_all() if device == "cuda" else [],
                            "fit_ids_sampled": sorted(seen)}, stream)
            diagnostics = head_diagnostics(model, cases["selection"], device)
            write_json(folder / "head-diagnostics.json", diagnostics)
            measured = select_checkpoint(candidate, build_binding, binding, cases["selection"],
                                         folder / "selection")
            item = {"step": step, **binding, "selection_metrics": measured["metrics"],
                    "selection_results_path": (folder / "selection/results.json").relative_to(ROOT).as_posix(),
                    "selection_results_sha256": file_sha(folder / "selection/results.json"),
                    "head_diagnostics_sha256": file_sha(folder / "head-diagnostics.json")}
            checkpoints.append(item)
            print(json.dumps({"status": "checkpoint_measured", **item}), flush=True)
    chosen = max(checkpoints, key=lambda item: (item["selection_metrics"]["correct_with_gold_support"],
                                               item["selection_metrics"]["correct"], -item["step"]))
    final_model = BatchTemplatePlan(shapes)
    final_model.load_state_dict(torch.load(checked_relative(chosen["weights_path"]),
                                          map_location="cpu", weights_only=True))
    final_model.eval()
    parity_path = feature_parity(final_model, candidate, build_binding, chosen,
                                 cases["fit"], output / "selected-parity")
    if initial_sources != source_hashes() or runtime_sources() != build["runtime_source_after"]:
        raise ValueError("Source changed during training; candidate cannot be evaluated")
    check_file(cache_path, args.cache_manifest_sha)
    check_file(candidate, protocol["candidate_sha256"])
    freeze = {
        **protocol, **chosen, "schema": SCHEMA,
        "graph_sha256": GRAPH_SHA, "weights_path": chosen["weights_path"],
        "selected_before_development": True, "development_used_for_selection": False,
        "training_source_hashes": initial_sources,
        "fit_ids": inventory["fit_ids"], "selection_ids": inventory["selection_ids"],
        "fit_companies": inventory["fit_companies"], "selection_companies": inventory["selection_companies"],
        "optimization_seen_fit_ids": sorted(seen), "selected_checkpoint": chosen["step"],
        "feature_parity_path": parity_path.relative_to(ROOT).as_posix(),
        "feature_parity_sha256": file_sha(parity_path),
        "checkpoints": checkpoints, "negative_metrics": negative_metrics,
        "training_seconds_total": training_seconds,
        "elapsed_seconds": time.monotonic() - started,
        "protocol_sha256": file_sha(output / "protocol.json"),
        "hardware_sha256": file_sha(output / "hardware.json"),
        "training_log_sha256": file_sha(output / "training-log.jsonl"),
        "semantic_verified": False, "action_authorized": False, "promoted": False,
        "limitations": [
            "Source alternatives and record support are weak human annotations, not semantic proof.",
            "Company selection is newly reserved inside an older training-source corpus.",
            "The external R77 development comparison was observed previously and is not a blind holdout.",
            "Changed representation, fresh partition, supervision and training schedule are a combined intervention.",
        ],
    }
    write_json(output / "training-freeze.json", freeze)
    print(json.dumps({"status": "training_frozen", "selected_step": chosen["step"],
                      "selection_metrics": chosen["selection_metrics"],
                      "training_freeze": (output / "training-freeze.json").relative_to(ROOT).as_posix(),
                      "training_freeze_sha256": file_sha(output / "training-freeze.json"),
                      "planner_sha256": chosen["planner_sha256"]}), flush=True)


if __name__ == "__main__":
    main()
