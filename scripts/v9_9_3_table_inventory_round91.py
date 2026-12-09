#!/usr/bin/env python3
"""Freeze table-representation controls and audit the original training split.

Only the pinned R77 training file is opened. Existing development, primary,
official validation/test and protected partitions are never read. The reference
algorithm uses source coordinates and exact strings, not a runtime prediction,
learned score, answer value or gold retrieval mask, to canonicalize aliases.
Training annotations are inspected afterwards only to check operand preservation.
No training, candidate inference or scientific promotion occurs here.
"""
from __future__ import annotations

import argparse
from collections import Counter
from copy import deepcopy
from fractions import Fraction
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/round91"
DATA = ROOT / "target/round77/finqa-expanded-v2"
MANIFEST_SHA = "2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89"
TRAIN_SHA = "b78e9504667ccd99f15d6b1c9817b4d1219da0054635fd8a68a6b4b8bc5f03b6"
NUMERIC_BUDGET = 96
SCHEMA = "ALR-NUMERIC-TABLE-REPRESENTATION-1"
REFERENCE_FREEZE_V1 = "cbb6494ac55483aa69cf2f9aa324e3000c0ab6dcea286be4aa4c00db0681b818"
# Independent English numeral recognition. Unicode word boundaries prevent a
# numeral embedded in a word from becoming an apparently complete operand.
NUMBER = re.compile(
    r"(?<![\w.,+\-])[-+]?(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)"
    r"(?:\.[0-9]+)?%?(?![\w%+\-]|\.[0-9]|,[0-9])"
)
REFERENCES = {
    "target/round88/freeze.json":
        "d90a54b9d6b9cc716745a164c3403eac5422bf84c2cbc3940c41e4e63aa3a1e7",
    "target/round88/native-parity/freeze.json":
        "cd81e1d6a6050f481928c8a60eb700f5dcb48f07000f68a935f9c1550bc336b1",
    "target/round88/native-numeric-template.exe":
        "4a919b2c93c39c9fe3a07e40da241388dafc45d353a40c85ff04f933aba1019d",
    "target/round88/planner.json":
        "d8c65db62cfe140cecb7b5581ac17faecdce06c74f93d7e811d55b3136796f6c",
    "target/round88/inventory.json":
        "a3faecdb2b7ddf5cdb62174f564b866de6c0a29e35c1b695b9839f4285701e41",
    "target/round88/weights.pt":
        "ef0b8c0b1c3fa56d5bc3a41095afce8c6f48eac4af35deaa1229f55f89f682f1",
    "target/round80/verifier.json":
        "54a57e4a453350b6d9c5735645bdd874534ff8ce3b57e1bd126a7466962f528d",
    "target/round73/graph.json":
        "996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29",
}


def digest(raw):
    return sha256(raw).hexdigest()


def checked(path, expected):
    raw = path.read_bytes()
    if digest(raw) != expected:
        raise ValueError(f"Frozen identity mismatch: {path.relative_to(ROOT)}")
    return raw


def encoded(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def write_new(path, value, *, lines=False):
    raw = (b"".join(encoded(row) + b"\n" for row in value) if lines
           else encoded(value) + b"\n")
    with path.open("xb") as stream:
        stream.write(raw)
    return {"sha256": digest(raw), "bytes": len(raw)}


def integer(value):
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def source(record, start, end):
    return {"record": record, "start": start, "end": end}


def source_key(value):
    return value["record"], value["start"], value["end"]


def numeric_value(surface):
    percent = surface.endswith("%")
    value = Fraction(surface.rstrip("%").replace(",", ""))
    return value / 100 if percent else value


def scan(records):
    result = []
    for index, record in enumerate(records):
        text = record["text"]
        offsets = [0]
        for char in text:
            offsets.append(offsets[-1] + len(char.encode("utf-8")))
        for match in NUMBER.finditer(text):
            surface = match.group()
            if len(surface) > 48:
                continue
            numeric_value(surface)
            result.append(source(index, offsets[match.start()], offsets[match.end()]))
    return result


def layout_index(payload, *, enforce_record_limits=True):
    records = payload["records"]
    if not records or enforce_record_limits and len(records) > 128:
        raise ValueError("record inventory")
    ids = set()
    raw_records = []
    for record in records:
        raw = record["text"].encode("utf-8")
        if (not record["id"] or len(record["id"].encode()) > 128
                or record["id"] in ids or digest(raw) != record["sha256"]
                or enforce_record_limits and len(raw) > 16384):
            raise ValueError("record identity")
        ids.add(record["id"])
        raw_records.append(raw)
    by_record = {}
    coordinates = {}
    coordinate_occurrences = Counter()
    header_records = {}
    for layout in payload.get("tables", []):
        index = layout["record"]
        table = layout["table_id"]
        if (not integer(index) or index >= len(records) or index in by_record
                or not isinstance(table, str) or not table or len(table.encode()) > 128):
            raise ValueError("table identity")
        cells = layout["cells"]
        if not cells:
            raise ValueError("empty table layout")
        if all(cell["row"] == 0 for cell in cells):
            if table in header_records:
                raise ValueError("multiple original header records")
            header_records[table] = index
        ranges = []
        seen = set()
        for cell in cells:
            row, column = cell["row"], cell["column"]
            span = cell["utf8_range"]
            if (not integer(row) or not integer(column) or len(span) != 2
                    or not all(integer(v) for v in span)):
                raise ValueError("cell coordinates")
            start, end = span
            if start > end or end > len(raw_records[index]):
                raise ValueError("cell bounds")
            try:
                original = raw_records[index][start:end].decode("utf-8")
                raw_records[index][:start].decode("utf-8")
                raw_records[index][end:].decode("utf-8")
            except UnicodeDecodeError as error:
                raise ValueError("cell utf8") from error
            if original != cell["cell"]:
                raise ValueError("cell surface")
            key = table, row, column
            if key in seen or key in coordinates and coordinates[key] != original:
                raise ValueError("conflicting cell")
            if row > 0 and coordinate_occurrences[key]:
                raise ValueError("repeated data cell")
            seen.add(key)
            coordinates[key] = original
            coordinate_occurrences[key] += 1
            ranges.append((start, end))
        ordered = sorted(ranges)
        if any(a[1] > b[0] for a, b in zip(ordered, ordered[1:])):
            raise ValueError("overlapping cells")
        by_record[index] = layout
    for table, row, column in coordinates:
        if table not in header_records:
            raise ValueError("missing original header record")
        if row > 0 and (table, row, 0) not in coordinates:
            raise ValueError("missing row label")
        if (table, 0, column) not in coordinates:
            raise ValueError("missing column label")
    return raw_records, by_record, coordinates, header_records


def reference_inventory(payload, numeric_spans=None, *, enforce_record_limits=True):
    """Source-coordinate oracle, independent of Rust or learned model outputs."""
    raw_records, layouts, coordinates, header_records = layout_index(
        payload, enforce_record_limits=enforce_record_limits)
    spans = scan(payload["records"]) if numeric_spans is None else numeric_spans
    groups = {}
    for item in spans:
        index, start, end = source_key(item)
        raw = raw_records[index]
        if not 0 <= start < end <= len(raw):
            raise ValueError("numeric source bounds")
        surface = raw[start:end].decode("utf-8")
        numeric_value(surface)
        layout = layouts.get(index)
        cell = next((c for c in layout["cells"]
                     if c["utf8_range"][0] <= start
                     and end <= c["utf8_range"][1]), None) if layout else None
        context = None
        key = ("source", index, start, end)
        if cell is not None:
            table, row, column = layout["table_id"], cell["row"], cell["column"]
            lo, hi = cell["utf8_range"]
            context = {
                "table_id": table, "row": row, "column": column,
                "row_label": coordinates[table, row, 0] if row else "",
                "column_label": coordinates[table, 0, column],
                "cell_prefix": raw[lo:start].decode("utf-8"),
                "cell_suffix": raw[end:hi].decode("utf-8"),
            }
            if row == 0:
                key = ("header", table, row, column, start - lo, end - lo, surface)
        groups.setdefault(key, []).append((source(index, start, end), context))
    mentions = []
    for key, group in groups.items():
        group.sort(key=lambda pair: source_key(pair[0]))
        # Header aliases refer to the explicitly original header record. Its
        # physical position in the record list cannot redefine canonical source
        # identity. Ordinary sources still have a single original occurrence.
        if key[0] == "header":
            original_record = header_records[key[1]]
            original = [pair for pair in group if pair[0]["record"] == original_record]
            if len(original) != 1:
                raise ValueError("missing or ambiguous original header numeric span")
            canonical, context = original[0]
        else:
            canonical, context = group[0]
        mentions.append({**canonical, "aliases": [item for item, _ in group],
                         "table": context})
    mentions.sort(key=source_key)
    return {
        "schema": SCHEMA, "raw_mentions": len(spans),
        "canonical_mentions": len(mentions), "numeric_budget": NUMERIC_BUDGET,
        "within_budget": len(mentions) <= NUMERIC_BUDGET, "mentions": mentions,
    }


def observed(payload):
    try:
        inventory = reference_inventory(payload)
        return {"status": "table_inventory", "inventory": inventory,
                "semantic_verified": False, "action_authorized": False}
    except (ValueError, KeyError, TypeError, IndexError) as error:
        return {"status": "unsupported", "error": str(error),
                "semantic_verified": False, "action_authorized": False}


def record(identifier, text):
    return {"id": identifier, "text": text, "sha256": digest(text.encode("utf-8"))}


def table(headers, rows, *, table_id="t", prefix=""):
    """Independently authored controls in the existing all-cells serialization."""
    records, layouts = [], []
    for i, cells in enumerate([headers, *rows]):
        parts, locations = [], []
        offset = len(prefix.encode("utf-8"))
        for j, cell in enumerate(cells):
            name = headers[j]
            label = f"{name}: " if i > 0 and j > 0 else ("row: " if i else "header: ")
            if parts:
                offset += 3
            if i > 0 and j > 0:
                locations.append({"row": 0, "column": j,
                                  "utf8_range": [offset, offset + len(name.encode())],
                                  "cell": name})
            start = offset + len(label.encode("utf-8"))
            end = start + len(cell.encode("utf-8"))
            locations.append({"row": i, "column": j,
                              "utf8_range": [start, end], "cell": cell})
            parts.append(label + cell)
            offset = end
        records.append(record(f"{table_id}_{i}", prefix + " ; ".join(parts)))
        layouts.append({"record": i, "table_id": table_id, "cells": locations})
    return {"kind": "table_inventory", "records": records, "tables": layouts}


def reorder(payload, permutation):
    result = deepcopy(payload)
    result["records"] = [payload["records"][i] for i in permutation]
    inverse = {old: new for new, old in enumerate(permutation)}
    for layout in result["tables"]:
        layout["record"] = inverse[layout["record"]]
    return result


def controls():
    cases = []

    def add(name, payload, *, valid=True, rationale):
        expected = observed(payload)
        if (expected["status"] == "table_inventory") != valid:
            raise AssertionError(f"Incorrect authored expectation: {name}: {expected}")
        cases.append({"id": name, "input": payload, "expected": expected,
                      "rationale": rationale, "independently_human_reviewed": False})

    add("ordinary_text", {"kind": "table_inventory",
                         "records": [record("text", "The initial value is 6 and the final value is 9.")],
                         "tables": []},
        rationale="Ordinary numeric source spans are preserved without table interpretation.")
    base = table(["Metric", "2013", "2012"], [["noninterest income", "286", "272"],
                                           ["operating income", "40", "30"]])
    add("axes_and_repeated_years", base,
        rationale="Only repeated renderings of the same header cell are aliases.")
    equal = table(["Metric", "2024", "2023"], [["cost", "100", "100"], ["income", "100", "100"]])
    add("same_value_distinct_data_cells", equal,
        rationale="Equal values in distinct data cells remain different source operands.")
    add("same_value_distinct_headers",
        table(["Metric", "2024", "2024"], [["cost", "100", "100"]]),
        rationale="Header coordinates are part of identity; equal surfaces do not merge columns.")
    question = deepcopy(base)
    question["question"] = "What is the difference between 2013 and 2012?"
    question["records"].append(record("question", question["question"]))
    add("header_year_operands_and_question", question,
        rationale="Header years remain available; equal question numerals are distinct sources.")
    add("signed_and_percent_values",
        table(["Measure", "current", "prior"],
              [["change", "-1,200.50", "+12.5%"], ["rate", "-0.25%", "0.25%"]]),
        rationale="Source spans preserve sign, grouping, decimal point and percentage suffix.")
    add("unicode_context",
        table(["Métrica", "Período atual", "Período anterior"],
              [["produção líquida", "café 12 kg", "óleo 9 kg"]],
              prefix="Δonnées úteis — "),
        rationale="Axes and cell fragments use original UTF-8 boundaries and source bytes.")
    add("numeric_row_labels",
        table(["Segment", "2024", "2023"], [["Segment 1", "10", "20"], ["Segment 2", "30", "40"]]),
        rationale="Numerals in different row labels are retained as distinct cell sources.")
    long_label = "the total consolidated recurring revenue after returns discounts rebates taxes and fees"
    add("long_row_label_and_late_columns",
        table(["Metric", *[f"period {i}" for i in range(1, 13)]],
              [[long_label, *[str(100 + i) for i in range(12)]]]),
        rationale="Every value retains both axes even when a local token window loses the row label.")
    for order in ([0, 2, 1], [1, 0, 2], [2, 1, 0]):
        add("record_permutation_" + "".join(map(str, order)), reorder(base, order),
            rationale="Alias identity is independent of record order; source coordinates remain exact.")
    headers = ["Metric", "2022", "2023", "2024"]
    data = [["sales", "11", "12", "13"], ["returns", "1", "2", "3"]]
    for order in ([0, 1, 2, 3], [0, 3, 1, 2], [0, 2, 3, 1]):
        add("column_permutation_" + "".join(map(str, order)),
            table([headers[i] for i in order], [[row[i] for i in order] for row in data]),
            rationale="Explicit column coordinates preserve value-to-header binding under permutation.")
    first = table(["Metric", "2024"], [["revenue", "10"]], table_id="a")
    second = table(["Metric", "2024"], [["revenue", "10"]], table_id="b")
    offset = len(first["records"])
    first["records"].extend(second["records"])
    first["tables"].extend({**layout, "record": layout["record"] + offset}
                           for layout in second["tables"])
    add("separate_table_identity", first,
        rationale="Equal headers in different tables do not alias.")
    labels = [chr(97 + i) for i in range(24)]
    rescued = table(["Metric", "2019", "2020", "2021"],
                    [[name, "2", "3", "4"] for name in labels])
    add("header_alias_budget_recovery", rescued,
        rationale="147 raw mentions become 75 canonical mentions without changing the 96-operand cap.")
    distinct = table(["Metric", "2018", "2019", "2020", "2021"],
                     [[name, "2", "3", "4", "5"] for name in labels])
    add("distinct_mentions_still_over_budget", distinct,
        rationale="Diagnostics retain all 100 unique mentions and mark within_budget=false.")
    bad = deepcopy(base)
    bad["records"][1]["sha256"] = "0" * 64
    add("reject_changed_hash", bad, valid=False, rationale="Source hash mismatch must reject.")
    bad = deepcopy(base)
    bad["records"][1]["text"] += " changed"
    add("reject_changed_source", bad, valid=False, rationale="Source mutation cannot reuse a prior hash.")
    bad = deepcopy(base)
    bad["tables"][1]["cells"][-1]["utf8_range"][1] += 10000
    add("reject_out_of_bounds", bad, valid=False, rationale="All byte ranges must fit their original record.")
    bad = deepcopy(base)
    bad["tables"][1]["cells"][-1]["utf8_range"][0] = -1
    add("reject_negative_range", bad, valid=False, rationale="Negative source offsets are invalid.")
    bad = deepcopy(base)
    bad["tables"][1]["cells"][-1]["cell"] = "different"
    add("reject_changed_cell_surface", bad, valid=False, rationale="Declared cell text must equal its source bytes.")
    bad = table(["Métrica", "atual"], [["produção", "12"]])
    bad["tables"][0]["cells"][0]["utf8_range"][0] += 2
    add("reject_utf8_boundary", bad, valid=False, rationale="A source range may not begin inside a UTF-8 code point.")
    bad = deepcopy(base)
    duplicate = deepcopy(bad["tables"][1]["cells"][-1])
    duplicate["column"] = 99
    bad["tables"][1]["cells"].append(duplicate)
    add("reject_overlapping_cells", bad, valid=False, rationale="Different cells cannot claim overlapping source bytes.")
    bad = deepcopy(base)
    for layout in bad["tables"]:
        layout["cells"] = [cell for cell in layout["cells"]
                           if not (cell["row"] == 0 and cell["column"] == 1)]
    add("reject_missing_column_header", bad, valid=False, rationale="Each data column needs an original header cell.")
    bad = deepcopy(base)
    bad["tables"][1]["cells"] = [cell for cell in bad["tables"][1]["cells"]
                                if not (cell["row"] == 1 and cell["column"] == 0)]
    add("reject_missing_row_label", bad, valid=False, rationale="Each data row needs its original row-label cell.")
    bad = deepcopy(base)
    cell = next(cell for cell in bad["tables"][1]["cells"]
                if cell["row"] == 0 and cell["column"] == 1)
    lo, hi = cell["utf8_range"]
    raw = bad["records"][1]["text"].encode()
    replacement = "2014"
    bad["records"][1] = record(bad["records"][1]["id"],
                              (raw[:lo] + replacement.encode() + raw[hi:]).decode())
    cell["cell"] = replacement
    add("reject_conflicting_header_alias", bad, valid=False,
        rationale="Aliases with the same coordinate require exactly matching original cell text.")
    bad = deepcopy(base)
    bad["tables"].append(deepcopy(bad["tables"][1]))
    add("reject_duplicate_layout", bad, valid=False, rationale="A source record cannot have two competing table layouts.")
    bad = deepcopy(base)
    bad["records"][1]["id"] = bad["records"][0]["id"]
    add("reject_duplicate_record_id", bad, valid=False, rationale="Source record IDs must be unique.")
    bad = deepcopy(base)
    bad["tables"][0]["table_id"] = ""
    add("reject_empty_table_id", bad, valid=False, rationale="Table identities cannot be empty.")
    bad = deepcopy(base)
    bad["tables"][1]["cells"][0]["row"] = 2
    add("reject_repeated_data_coordinate", bad, valid=False,
        rationale="Only repeated header renderings, not distinct data rows, may become aliases.")
    expected = next(row["expected"]["inventory"] for row in cases
                    if row["id"] == "header_alias_budget_recovery")
    if (expected["raw_mentions"], expected["canonical_mentions"]) != (147, 75):
        raise AssertionError("Authored budget recovery changed")
    return cases


def training_audit(rows):
    total = Counter()
    observations = []
    for row in rows:
        if not any("cells" in rec for rec in row["records"]):
            continue
        # The candidate input has no gold fields. Original training annotations
        # are consulted only after the complete input representation is frozen.
        payload = {"kind": "table_inventory",
                   "records": [{key: rec[key] for key in ("id", "text", "sha256")}
                               for rec in row["records"]],
                   "tables": [{"record": i, "table_id": "finqa", "cells": rec["cells"]}
                              for i, rec in enumerate(row["records"]) if "cells" in rec]}
        original = [source(n["record"], n["start"], n["end"]) for n in row["numbers"]]
        inventory = reference_inventory(payload, original, enforce_record_limits=False)
        mapping = {source_key(alias): i for i, mention in enumerate(inventory["mentions"])
                   for alias in mention["aliases"]}
        if len(mapping) != len(original):
            raise ValueError("Original numeric source lost during alias canonicalization")
        raw_count, canonical = len(original), inventory["canonical_mentions"]
        counts = Counter({
            "table_rows": 1, "raw_numeric_mentions": raw_count,
            "canonical_numeric_mentions": canonical,
            "header_aliases_removed": raw_count - canonical,
            "over_budget_before": int(raw_count > NUMERIC_BUDGET),
            "over_budget_after": int(canonical > NUMERIC_BUDGET),
            "recovered_budget_inputs": int(raw_count > NUMERIC_BUDGET >= canonical),
            "eligible_table_rows": int(bool(row["eligible"])),
        })
        for mention in inventory["mentions"]:
            context = mention["table"]
            if context and context["row"] > 0 and context["column"] > 0:
                counts["data_mentions_with_both_axes"] += len(mention["aliases"])
            if context and context["row"] == 0:
                counts["raw_header_mentions"] += len(mention["aliases"])
        ambiguous = False
        for step in row.get("program") or []:
            for operand in step["args"]:
                if operand["kind"] != "number":
                    continue
                counts["operand_groups"] += 1
                pointers = operand["pointers"]
                remapped = {mapping[source_key(original[i])] for i in pointers}
                counts["original_operand_alternatives"] += len(pointers)
                counts["canonical_operand_alternatives"] += len(remapped)
                counts["ambiguous_operand_groups"] += len(pointers) > 1
                ambiguous |= len(pointers) > 1
                if not remapped:
                    raise ValueError("Annotated operand group lost every source")
                for index in remapped:
                    mention = inventory["mentions"][index]
                    record_raw = payload["records"][mention["record"]]["text"].encode()
                    surface = record_raw[mention["start"]:mention["end"]].decode()
                    if numeric_value(surface) != Fraction(operand["value"]):
                        raise ValueError("Canonicalization changed an annotated operand value")
                counts["operand_groups_preserved"] += 1
        counts["rows_with_ambiguous_pointers"] += ambiguous
        total.update(counts)
        observations.append({"id": row["id"], **dict(counts),
                             "input_sha256": digest(encoded(payload)),
                             "reference_inventory_sha256": digest(encoded(inventory))})
    expected = {"table_rows": 3351, "raw_numeric_mentions": 228422,
                "raw_header_mentions": 50691, "header_aliases_removed": 41017,
                "over_budget_before": 655, "over_budget_after": 288,
                "recovered_budget_inputs": 367, "data_mentions_with_both_axes": 53983,
                "operand_groups": 6099, "operand_groups_preserved": 6099,
                "ambiguous_operand_groups": 380, "rows_with_ambiguous_pointers": 252}
    for key, value in expected.items():
        if total[key] != value:
            raise AssertionError(f"Frozen training diagnostic changed: {key}: {total[key]} != {value}")
    return {"schema": "ALR-TABLE-TRAINING-AUDIT-1", "train_only": True,
            "development_only": True, "promotion_eligible": False,
            "numeric_budget": NUMERIC_BUDGET, "all_training_rows": len(rows),
            "frozen_numeric_spans_used": True, "runtime_predictions_read": False,
            "gold_sent_to_inference": False,
            "diagnostic_ignores_other_record_budgets": True,
            "metrics": dict(total), "observations": observations,
            "limitations": [
                "Representation coverage is not answer correctness or independent semantic validation.",
                "Training operand alternatives are weak annotations, not independently reviewed roles.",
                "Header aliases preserve every distinct header coordinate and every data-cell source.",
                "This diagnostic does not evaluate the learned planner or authorize production promotion.",
            ]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=OUT)
    args = parser.parse_args()
    out = args.output.resolve()
    if ROOT not in out.parents or "target" not in out.relative_to(ROOT).parts:
        raise ValueError("Research output must remain in the repository target directory")
    names = ("controls.jsonl", "python-control-observations.jsonl",
             "training-audit.json", "freeze.json")
    if any((out / name).exists() for name in names):
        raise FileExistsError("Frozen R91 files already exist; do not overwrite or regenerate")
    manifest = json.loads(checked(DATA / "manifest.json", MANIFEST_SHA))
    if manifest["partitions"]["train"]["sha256"] != TRAIN_SHA:
        raise ValueError("Training partition changed")
    raw = checked(DATA / "train.jsonl", TRAIN_SHA)
    for path, expected in REFERENCES.items():
        checked(ROOT / path, expected)
    rows = [json.loads(line) for line in raw.splitlines()]
    cases = controls()
    # The first reference freeze used earliest physical occurrence instead of
    # the explicit original header on permutations. Preserve that evidence and
    # verify that this pre-inference correction changes no questions or inputs.
    previous = json.loads(checked(OUT / "freeze.json", REFERENCE_FREEZE_V1))
    previous_controls = [json.loads(line) for line in checked(
        OUT / "controls.jsonl", previous["artifacts"]["controls.jsonl"]["sha256"]).splitlines()]
    if [(c["id"], c["input"]) for c in cases] != [
            (c["id"], c["input"]) for c in previous_controls]:
        raise AssertionError("A reference correction must not alter authored inputs")
    audit = training_audit(rows)
    predictions = [{"id": case["id"], "observation": observed(case["input"])}
                   for case in cases]
    if any(row["observation"] != case["expected"]
           for row, case in zip(predictions, cases, strict=True)):
        raise AssertionError("Independent reference is nondeterministic")
    out.mkdir(parents=True, exist_ok=True)
    artifacts = {
        "controls.jsonl": write_new(out / "controls.jsonl", cases, lines=True),
        "python-control-observations.jsonl": write_new(
            out / "python-control-observations.jsonl", predictions, lines=True),
        "training-audit.json": write_new(out / "training-audit.json", audit),
    }
    freeze = {
        "schema": "ALR-TABLE-REPRESENTATION-FREEZE-1",
        "source_sha256": digest(Path(__file__).read_bytes()),
        "head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip(),
        "references": REFERENCES, "training_manifest_sha256": MANIFEST_SHA,
        "training_partition_sha256": TRAIN_SHA, "artifacts": artifacts,
        "control_cases": len(cases),
        "valid_controls": sum(case["expected"]["status"] == "table_inventory" for case in cases),
        "independently_human_reviewed": False, "train_only": True,
        "candidate_predictions_read": False, "primary_read": False,
        "development_partition_read": False, "official_validation_read": False,
        "official_test_read": False, "protected_final_read": False,
        "gold_sent_to_inference": False, "promotion_eligible": False,
        "reference_correction": {
            "prior_freeze_sha256": REFERENCE_FREEZE_V1,
            "prior_path": "target/round91/freeze.json",
            "reason": "Use the explicitly original header record for aliases under record permutations.",
            "candidate_predictions_inspected": False,
            "authored_inputs_changed": False,
            "prior_artifacts_preserved": True,
        },
    }
    identity = write_new(out / "freeze.json", freeze)
    print(json.dumps({"freeze": identity, "controls": len(cases),
                      "training_metrics": audit["metrics"], "artifacts": artifacts},
                     sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
