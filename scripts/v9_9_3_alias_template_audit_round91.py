#!/usr/bin/env python3
"""Audit frozen R88 candidate shapes after explicit header alias collapse.

This explanatory diagnostic reads the existing R88 candidate programs, the
frozen 268-template planner, and only ID/source/layout fields from R77 rows.
It never uses answer, support or correctness fields, runs a model, trains,
selects a candidate, or creates an acceptance gate. A retained template shape
does not establish that a program answers the natural-language question.
"""
from __future__ import annotations

from collections import Counter
from hashlib import sha256
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/round91/alias-template-audit.json"
MANIFEST = "target/round77/finqa-expanded-v2/manifest.json"
DATA = "target/round77/finqa-expanded-v2/dev-tables.jsonl"
PLANNER = "target/round88/planner.json"
INPUTS = "target/round88/native-tables/inputs.jsonl"
OUTPUTS = "target/round88/native-tables/outputs.jsonl"
REFERENCES = {
    MANIFEST: "2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89",
    DATA: "7bcef14045d1ea31cde830b7ff5084fbc5f40902ebed5aa78b9aa16f5efecd0e",
    PLANNER: "d8c65db62cfe140cecb7b5581ac17faecdce06c74f93d7e811d55b3136796f6c",
    INPUTS: "00072d7e2daa87dcb2a7cce03941edb7048fd3f89a824ef7c1ef43feede59bf1",
    OUTPUTS: "e3262341a91eb6c16c66460e5f2161b9ba784a9d74fbbdc3ecf6797f4dc65fb2",
    "target/round88/freeze.json":
        "d90a54b9d6b9cc716745a164c3403eac5422bf84c2cbc3940c41e4e63aa3a1e7",
    "scripts/v9_9_3_train_numeric_templates_round88.py":
        "15a89bb28f0b331877c5d96b2e6c561618f1fc7303c95c943f53e000d443f089",
}
OPS = ("add", "subtract", "multiply", "divide", "greater")
CONSTANTS = (0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, -1, 100, 1000, 100000, 1000000)


def digest(raw):
    return sha256(raw).hexdigest()


def checked(path):
    raw = (ROOT / path).read_bytes()
    if digest(raw) != REFERENCES[path]:
        raise ValueError(f"Frozen identity mismatch: {path}")
    return raw


def require(condition, message):
    if not condition:
        raise ValueError(message)


def index(value):
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def surface(raw, start, end, *, nonempty=False):
    require(index(start) and index(end) and start <= end <= len(raw), "source bounds")
    require(not nonempty or start < end, "empty source operand")
    raw[:start].decode("utf-8")
    raw[end:].decode("utf-8")
    return raw[start:end].decode("utf-8")


class SourceAliases:
    """Validate one explicit R77 table and bind only literal source identity."""

    def __init__(self, records, layouts):
        require(1 <= len(records) <= 128, "record budget")
        self.raw = [record["text"].encode("utf-8") for record in records]
        ids = set()
        for record, raw in zip(records, self.raw, strict=True):
            identifier = record["id"]
            require(isinstance(identifier, str) and 0 < len(identifier.encode()) <= 128
                    and identifier not in ids, "record identity")
            require(len(raw) <= 16384 and digest(raw) == record["sha256"], "record digest or size")
            ids.add(identifier)
        require(len(layouts) <= len(records), "layout budget")
        require(sum(len(layout["cells"]) for layout in layouts) <= 8192, "cell budget")
        self.layouts = {}
        self.headers = {}
        data_coordinates = set()
        header_record = None
        for layout in layouts:
            record = layout["record"]
            require(index(record) and record < len(records) and record not in self.layouts,
                    "duplicate or unknown layout record")
            cells = layout["cells"]
            require(bool(cells), "empty table layout")
            own_rows = set()
            ranges = []
            for cell in cells:
                row, column = cell["row"], cell["column"]
                require(index(row) and index(column) and row <= 1024 and column <= 1024,
                        "coordinate budget")
                span = cell["utf8_range"]
                require(isinstance(span, list) and len(span) == 2, "cell range shape")
                start, end = span
                require(surface(self.raw[record], start, end) == cell["cell"], "cell surface")
                ranges.append((start, end))
                if row:
                    own_rows.add(row)
            require(len(own_rows) <= 1, "multiple data rows in one record")
            ranges.sort()
            require(all(a[1] <= b[0] and a != b for a, b in zip(ranges, ranges[1:])),
                    "overlapping or duplicate cell ranges")
            if not own_rows:
                require(header_record is None, "multiple canonical header records")
                header_record = record
                for cell in cells:
                    column = cell["column"]
                    require(column not in self.headers, "duplicate canonical header column")
                    self.headers[column] = (record, *cell["utf8_range"])
            else:
                row = next(iter(own_rows))
                require(any(cell["row"] == row and cell["column"] == 0 for cell in cells),
                        "missing data row label")
                for cell in cells:
                    if cell["row"]:
                        coordinate = cell["row"], cell["column"]
                        require(coordinate not in data_coordinates, "duplicate data coordinate")
                        data_coordinates.add(coordinate)
            self.layouts[record] = cells
        require(header_record is not None, "missing original header record")
        for row, column in data_coordinates:
            require((row, 0) in data_coordinates and column in self.headers,
                    "missing row or column label")
        for record, cells in self.layouts.items():
            for cell in cells:
                if cell["row"] == 0:
                    require(cell["column"] in self.headers, "unknown header column")
                    original, start, end = self.headers[cell["column"]]
                    require(surface(self.raw[original], start, end) == cell["cell"],
                            "header alias surface mismatch")

    def bind(self, key):
        record, start, end = key
        require(index(record) and record < len(self.raw), "unknown operand record")
        literal = surface(self.raw[record], start, end, nonempty=True)
        for cell in self.layouts.get(record, []):
            lo, hi = cell["utf8_range"]
            if lo == hi or end <= lo or hi <= start:
                continue
            require(lo <= start and end <= hi, "partial cell overlap")
            if cell["row"]:
                return key
            canonical_record, canonical_start, _ = self.headers[cell["column"]]
            canonical = (canonical_record, canonical_start + start - lo,
                         canonical_start + end - lo)
            require(surface(self.raw[canonical[0]], *canonical[1:], nonempty=True) == literal,
                    "canonical operand bytes changed")
            return canonical
        return key


def shape(program, remap=None):
    """Same first-occurrence pointer-slot identity as frozen bound_program."""
    slots = {}
    steps = []
    moved = 0
    source_occurrences = 0
    original_sources = set()
    for position, instruction in enumerate(program):
        require(instruction["op"] in OPS, "unknown frozen operation")
        require(len(instruction["args"]) == 2, "nonbinary frozen instruction")
        args = []
        for operand in instruction["args"]:
            kind = operand["kind"]
            if kind == "source":
                key = operand["record"], operand["start"], operand["end"]
                require(all(index(value) for value in key), "invalid source identity")
                original_sources.add(key)
                canonical = remap(key) if remap is not None else key
                moved += int(canonical != key)
                source_occurrences += 1
                args.append((0, slots.setdefault(canonical, len(slots))))
            elif kind == "constant":
                value = operand["value"]
                require(isinstance(value, int) and not isinstance(value, bool)
                        and value in CONSTANTS, "unknown frozen constant")
                args.append((1, CONSTANTS.index(value)))
            elif kind == "step":
                value = operand["index"]
                require(index(value) and value < position, "forward or invalid prior step")
                args.append((2, value))
            else:
                raise ValueError("unknown frozen operand kind")
        steps.append((OPS.index(instruction["op"]), *args))
    require(1 <= len(steps) <= 6, "frozen program length")
    return tuple(steps), {
        "source_occurrences": source_occurrences,
        "remapped_source_occurrences": moved,
        "original_unique_sources": len(original_sources),
        "canonical_unique_sources": len(slots),
    }


def frozen_shape(value):
    return tuple((op, tuple(left), tuple(right)) for op, left, right in value)


def input_projection(row):
    # No gold, support, annotated program, numeric pointer or answer field is
    # accessed. The source records and their already serialized cells suffice.
    return {
        "id": row["id"],
        "records": [{key: record[key] for key in ("id", "text", "sha256")}
                    for record in row["records"]],
        "layouts": [{"record": i, "cells": record["cells"]}
                    for i, record in enumerate(row["records"]) if "cells" in record],
    }


def main():
    if OUT.exists():
        raise FileExistsError("Frozen alias template audit already exists; do not overwrite")
    manifest = json.loads(checked(MANIFEST))
    require(manifest["partitions"]["dev-tables"]["sha256"] == REFERENCES[DATA],
            "manifest development partition changed")
    freeze = json.loads(checked("target/round88/freeze.json"))
    require(freeze["export_sha256"] == REFERENCES[PLANNER]
            and freeze["manifest_sha256"] == REFERENCES[MANIFEST]
            and freeze["templates"] == 268, "planner freeze changed")
    checked("scripts/v9_9_3_train_numeric_templates_round88.py")
    planner = json.loads(checked(PLANNER))
    require(planner["schema"] == "ALR-NATIVE-NUMERIC-TEMPLATE-1"
            and planner["graph_sha256"] == freeze["graph_sha256"], "planner schema changed")
    templates = {frozen_shape(value): i for i, value in enumerate(planner["templates"])}
    require(len(templates) == len(planner["templates"]) == 268, "template inventory changed")
    del planner
    rows = [input_projection(json.loads(line)) for line in checked(DATA).splitlines()]
    inputs = checked(INPUTS).splitlines()
    outputs = checked(OUTPUTS).splitlines()
    require(len(rows) == len(inputs) == len(outputs) == manifest["partitions"]["dev-tables"]["rows"],
            "frozen row alignment changed")
    totals = Counter({key: 0 for key in (
        "questions", "questions_with_candidates", "candidate_programs",
        "layout_rejected_questions", "candidates_unassessed_due_to_layout",
        "candidate_mapping_rejections", "assessed_candidates",
        "original_supported_candidates", "original_unsupported_candidates",
        "canonical_supported_candidates", "canonical_unsupported_candidates",
        "candidates_with_remapped_sources", "shape_changed_candidates",
        "shape_preserved_candidates", "template_candidates_eliminated",
        "template_candidates_recovered", "questions_with_changed_shapes",
        "questions_with_eliminated_candidates", "questions_with_all_candidates_eliminated",
        "top1_shape_changed", "top1_template_eliminated", "top1_template_recovered",
        "remapped_source_occurrences", "unique_source_slots_collapsed",
    )})
    layout_errors = Counter()
    mapping_errors = Counter()
    transitions = Counter()
    observations = []
    for row, input_line, output_line in zip(rows, inputs, outputs, strict=True):
        original_input = json.loads(input_line)
        require(original_input["kind"] == "raw"
                and original_input["records"] == row["records"], "input source alignment changed")
        original_output = json.loads(output_line)
        require(original_output["semantic_verified"] is False
                and original_output["action_authorized"] is False, "frozen output safety flags changed")
        # Only candidate program structures are extracted. Scores, arithmetic
        # replay values and any prior evaluation result are never consulted.
        programs = [candidate["proposal"]["program"]
                    for candidate in original_output.get("candidates", [])]
        counts = Counter({"candidate_programs": len(programs)})
        totals["questions"] += 1
        totals["candidate_programs"] += len(programs)
        if not programs:
            observations.append({"id": row["id"], "candidate_programs": 0})
            continue
        totals["questions_with_candidates"] += 1
        try:
            aliases = SourceAliases(row["records"], row["layouts"])
        except (ValueError, UnicodeDecodeError) as error:
            message = str(error)
            layout_errors[message] += 1
            totals["layout_rejected_questions"] += 1
            totals["candidates_unassessed_due_to_layout"] += len(programs)
            observations.append({"id": row["id"], **dict(counts), "layout_error": message})
            continue
        changed = []
        rejected = []
        for candidate_index, program in enumerate(programs):
            original_shape, original_counts = shape(program)
            try:
                canonical_shape, remapped = shape(program, aliases.bind)
            except (ValueError, UnicodeDecodeError) as error:
                message = str(error)
                mapping_errors[message] += 1
                counts["candidate_mapping_rejections"] += 1
                rejected.append({"candidate_index": candidate_index, "error": message})
                continue
            before = original_shape in templates
            after = canonical_shape in templates
            differs = original_shape != canonical_shape
            eliminated = before and not after
            recovered = not before and after
            collapsed = original_counts["original_unique_sources"] - remapped["canonical_unique_sources"]
            require(collapsed >= 0, "canonicalization introduced a source")
            counts["assessed_candidates"] += 1
            counts["original_supported_candidates" if before else "original_unsupported_candidates"] += 1
            counts["canonical_supported_candidates" if after else "canonical_unsupported_candidates"] += 1
            counts["shape_changed_candidates" if differs else "shape_preserved_candidates"] += 1
            counts["candidates_with_remapped_sources"] += int(remapped["remapped_source_occurrences"] > 0)
            counts["template_candidates_eliminated"] += int(eliminated)
            counts["template_candidates_recovered"] += int(recovered)
            counts["remapped_source_occurrences"] += remapped["remapped_source_occurrences"]
            counts["unique_source_slots_collapsed"] += collapsed
            if candidate_index == 0:
                counts["top1_shape_changed"] += int(differs)
                counts["top1_template_eliminated"] += int(eliminated)
                counts["top1_template_recovered"] += int(recovered)
            if differs:
                before_id = templates.get(original_shape)
                after_id = templates.get(canonical_shape)
                transitions[(before_id, after_id)] += 1
                changed.append({
                    "candidate_index": candidate_index,
                    "original_template_index": before_id,
                    "canonical_template_index": after_id,
                    "original_shape": original_shape,
                    "canonical_shape": canonical_shape,
                    "original_slots": original_counts["original_unique_sources"],
                    "canonical_slots": remapped["canonical_unique_sources"],
                    "eliminated_by_template_membership": eliminated,
                })
        counts["questions_with_changed_shapes"] = int(bool(changed))
        counts["questions_with_eliminated_candidates"] = int(counts["template_candidates_eliminated"] > 0)
        counts["questions_with_all_candidates_eliminated"] = int(
            counts["template_candidates_eliminated"] == len(programs))
        totals.update({key: value for key, value in counts.items() if key != "candidate_programs"})
        observation = {"id": row["id"], **dict(counts), "changed_candidates": changed}
        if rejected:
            observation["mapping_rejections"] = rejected
        observations.append(observation)
    require(totals["candidate_programs"] == totals["assessed_candidates"]
            + totals["candidates_unassessed_due_to_layout"] + totals["candidate_mapping_rejections"],
            "candidate accounting mismatch")
    report = {
        "schema": "ALR-HEADER-ALIAS-TEMPLATE-AUDIT-1",
        "development_only": True, "promotion_eligible": False,
        "explanatory_diagnostic_only": True, "acceptance_gate": False,
        "frozen_r88_candidates_only": True, "new_predictions_read": False,
        "answer_fields_used": False, "support_fields_used": False,
        "gold_programs_used": False, "prior_correctness_used": False,
        "model_inference_run": False, "training_run": False,
        "primary_read": False, "official_validation_read": False,
        "official_test_read": False, "protected_final_read": False,
        "source_sha256": digest(Path(__file__).read_bytes()),
        "references": REFERENCES, "templates": len(templates),
        "metrics": dict(totals), "layout_errors": dict(layout_errors),
        "mapping_errors": dict(mapping_errors),
        "shape_transitions": [
            {"original_template_index": before, "canonical_template_index": after, "candidates": count}
            for (before, after), count in sorted(transitions.items(), key=lambda item: str(item[0]))
        ],
        "observations": observations,
        "limitations": [
            "Frozen R88 candidate coverage is not an exhaustive search over possible programs.",
            "A retained shape does not guarantee the same score, rank, answer or source semantics.",
            "This audit does not execute the R91 candidate or evaluate numeric-budget admission.",
            "Layout and operand-binding rejections are reported separately from template-shape loss.",
            "The development file is projected to ID, source and layout fields; gold fields are unused.",
            "Caller layout consistency does not independently authenticate semantic coordinates.",
        ],
    }
    raw = json.dumps(report, ensure_ascii=False, sort_keys=True, indent=2,
                     allow_nan=False).encode("utf-8") + b"\n"
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("xb") as stream:
        stream.write(raw)
    print(json.dumps({"path": str(OUT.relative_to(ROOT)), "sha256": digest(raw),
                      "bytes": len(raw), "metrics": dict(totals),
                      "layout_errors": dict(layout_errors), "mapping_errors": dict(mapping_errors)},
                     sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
