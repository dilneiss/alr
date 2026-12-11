#!/usr/bin/env python3
"""Deterministic R92 supervision tests using only in-memory synthetic fixtures.

No corpus, cache, native executable, model checkpoint, or external service is
opened. These tests cover annotation remapping and label integrity in addition
to the source-layout controls already frozen in R91.
"""
from copy import deepcopy
from fractions import Fraction
from hashlib import sha256
import unittest

import numpy as np

from v9_9_3_build_table_training_round92 import (
    INVENTORY_SCHEMA, canonical_row, encoded, supervision,
)
from v9_9_3_train_program_tree_round67 import exact_result, negatives, signature
from v9_9_3_train_table_round92 import (
    annotated_program, answer_matches, distinct_assignment, has_unsupported_blank_table_cell,
    prepare_cases,
    prepare_negatives,
)
from v9_9_3_train_numeric_templates_round88 import template


def record(identifier, text):
    return {"id": identifier, "text": text, "sha256": sha256(text.encode()).hexdigest()}


def number(records, source, start, end):
    surface = records[source]["text"][start:end]
    return {"record": source, "start": start, "end": end,
            "char_start": start, "char_end": end,
            "surface": surface, "value": surface}


def argument(value, pointers):
    return {"kind": "number", "value": str(value), "pointers": list(pointers)}


def table_fixture():
    records = [record("table_0", "Metric 2024 Other"),
               record("table_1", "Sales 2024 10 Other 10"),
               record("question", "Compare values.")]
    coordinates = [
        [(0, 0, 0, 6), (0, 1, 7, 11), (0, 2, 12, 17)],
        [(1, 0, 0, 5), (0, 1, 6, 10), (1, 1, 11, 13),
         (0, 2, 14, 19), (1, 2, 20, 22)],
    ]
    for source, cells in enumerate(coordinates):
        records[source]["cells"] = [
            {"row": row, "column": column, "utf8_range": [start, end],
             "cell": records[source]["text"][start:end]}
            for row, column, start, end in cells
        ]
    numbers = [number(records, *span) for span in
               ((0, 7, 11), (1, 6, 10), (1, 11, 13), (1, 20, 22))]
    spans = [{key: value[key] for key in ("record", "start", "end")}
             for value in numbers]

    def mention(index, aliases, row, column, label):
        return {**spans[index], "aliases": [deepcopy(spans[i]) for i in aliases],
                "table": {"table_id": "finqa", "row": row, "column": column,
                          "row_label": "Sales" if row else "", "column_label": label,
                          "cell_prefix": "", "cell_suffix": ""}}

    inventory = {
        "schema": INVENTORY_SCHEMA, "raw_mentions": 4, "canonical_mentions": 3,
        "numeric_budget": 96, "within_budget": True,
        "mentions": [mention(0, [0, 1], 0, 1, "2024"),
                     mention(2, [2], 1, 1, "2024"),
                     mention(3, [3], 1, 2, "Other")],
    }
    program = [{"op": "subtract", "args":
                [argument(2024, [1, 0, 1]), argument(10, [3, 2, 3])]}]
    row = {"id": "synthetic/table", "company": "synthetic", "question": "Compare values.",
           "records": records, "numbers": numbers, "program": deepcopy(program),
           "eligible": True, "gold_answer": 2014,
           "gold_support": ["table_0", "table_1"]}
    return row, inventory, program


def remap(row, inventory, program):
    return canonical_row(row, inventory, program, "frozen_r77",
                         sha256(encoded(program)).hexdigest())


def recovery_fixture():
    records = [record("text_0", "10 10"), record("text_1", "10"),
               record("question", "Add 10.")]
    numbers = [number(records, *span) for span in
               ((0, 0, 2), (0, 3, 5), (1, 0, 2), (2, 4, 6))]
    row = {"id": "synthetic/recovery", "company": "synthetic", "question": "Add 10.",
           "records": records, "numbers": numbers, "program": None, "eligible": False,
           "gold_answer": 11, "gold_support": ["text_0"]}
    recovered = {row["id"]: {"question": row["question"], "program": "add(10, const_1)",
                             "support": ["text_0"]}}
    return row, recovered


def simple_entry(identifier, gold=5):
    records = [record("text_0", "2 3")]
    return {"row": {"id": identifier, "company": identifier.split("/")[0],
                    "records": records,
                    "numbers": [number(records, 0, 0, 1), number(records, 0, 2, 3)],
                    "program": [{"op": "add", "args":
                                 [argument(2, [0]), argument(3, [1])]}],
                    "gold_answer": gold}}


class CanonicalSupervisionTests(unittest.TestCase):
    def test_empty_noncorner_table_placeholder_is_excluded_from_native_training(self):
        row, inventory, program = table_fixture()
        original = deepcopy(row)
        self.assertFalse(has_unsupported_blank_table_cell(row))
        header_corner = row["records"][0]["cells"][0]
        header_corner["cell"] = ""
        header_corner["utf8_range"][1] = header_corner["utf8_range"][0]
        self.assertFalse(has_unsupported_blank_table_cell(row))
        row = deepcopy(original)
        data = row["records"][1]["cells"]
        value = next(cell for cell in data if (cell["row"], cell["column"]) == (1, 2))
        value["cell"] = ""
        value["utf8_range"][1] = value["utf8_range"][0]
        self.assertTrue(has_unsupported_blank_table_cell(row))
        row_label = next(cell for cell in data if (cell["row"], cell["column"]) == (1, 0))
        row_label["cell"] = " "
        self.assertTrue(has_unsupported_blank_table_cell(row))
        self.assertEqual(original["records"][1]["cells"][-1]["cell"], "10")
        self.assertEqual(len(data), len(original["records"][1]["cells"]))

    def test_all_alternatives_are_remapped_without_merging_equal_cells(self):
        row, inventory, program = table_fixture()
        original = deepcopy((row, inventory, program))
        result = remap(row, inventory, program)
        self.assertEqual(result["canonicalization"]["original_to_canonical"], [0, 0, 1, 2])
        self.assertEqual([arg["pointers"] for arg in result["program"][0]["args"]], [[0], [1, 2]])
        self.assertEqual([value["value"] for value in result["numbers"]], ["2024", "10", "10"])
        self.assertNotEqual(result["numbers"][1]["start"], result["numbers"][2]["start"])
        self.assertEqual(result["numbers"][0]["aliases"], inventory["mentions"][0]["aliases"])
        self.assertEqual(result["canonicalization"]["operand_groups_preserved"], 2)
        self.assertEqual(result["canonicalization"]["ambiguous_operand_groups"], 1)
        self.assertEqual((row, inventory, program), original)

    def test_repeated_header_aliases_prove_singleton_source_reuse(self):
        row, inventory, _ = table_fixture()
        program = [{"op": "subtract", "args":
                    [argument(2024, [0, 1]), argument(2024, [1, 0])]}]
        result = remap(row, inventory, program)
        self.assertEqual([arg["pointers"] for arg in result["program"][0]["args"]], [[0], [0]])
        self.assertTrue(result["canonicalization"]["template_supervision_identity_checked"])
        self.assertEqual(result["canonicalization"]["ambiguous_operand_groups"], 0)

    def test_repeated_equal_value_alternatives_do_not_prove_source_reuse(self):
        row, inventory, _ = table_fixture()
        program = [{"op": "subtract", "args":
                    [argument(10, [2, 3]), argument(10, [3, 2])]}]
        with self.assertRaisesRegex(ValueError, "ambiguous repeated operand identity"):
            remap(row, inventory, program)

    def test_missing_source_alias_cannot_silently_drop_supervision(self):
        row, inventory, program = table_fixture()
        inventory["mentions"][0]["aliases"].pop()
        with self.assertRaisesRegex(ValueError, "source scanner differs"):
            remap(row, inventory, program)

    def test_invalid_pointer_indices_cannot_wrap_or_select_another_source(self):
        for invalid in (-1, 4, False):
            with self.subTest(pointer=invalid):
                row, inventory, program = table_fixture()
                program[0]["args"][1]["pointers"] = [invalid]
                with self.assertRaisesRegex(ValueError, "outside the frozen source inventory"):
                    remap(row, inventory, program)


class RecoveredAnnotationTests(unittest.TestCase):
    def test_recovery_retains_all_allowed_records_and_question_alternatives(self):
        row, recovered = recovery_fixture()
        original = deepcopy((row, recovered))
        program, origin, annotation_sha = supervision(row, recovered)
        self.assertEqual(program[0]["args"][0]["pointers"], [0, 1, 3])
        self.assertEqual(program[0]["args"][1], {"kind": "constant", "value": 1})
        self.assertEqual(origin, "recovered_finqa_train")
        self.assertEqual(annotation_sha, sha256(b"add(10, const_1)").hexdigest())
        self.assertEqual((row, recovered), original)

    def test_existing_frozen_program_has_precedence_and_is_copied(self):
        row, _ = recovery_fixture()
        saved = [{"op": "add", "args": [argument(10, [1]), {"kind": "constant", "value": 1}]}]
        row["program"] = deepcopy(saved)
        program, origin, annotation_sha = supervision(row, {})
        self.assertEqual(program, saved)
        self.assertEqual(origin, "frozen_r77")
        self.assertEqual(annotation_sha, sha256(encoded(saved)).hexdigest())
        program[0]["args"][0]["pointers"].append(0)
        self.assertEqual(row["program"], saved)

    def test_recovery_never_guesses_an_unbound_numeric_operand(self):
        row, recovered = recovery_fixture()
        recovered[row["id"]]["program"] = "add(99, const_1)"
        with self.assertRaisesRegex(ValueError, "unbound recovered operand"):
            supervision(row, recovered)

    def test_recovery_rejects_question_or_support_mismatch(self):
        for key, value in (("question", "Different question."), ("support", ["text_1"])):
            with self.subTest(field=key):
                row, recovered = recovery_fixture()
                recovered[row["id"]][key] = value
                with self.assertRaisesRegex(ValueError, "does not match the frozen training row"):
                    supervision(row, recovered)


class TrainingLabelTests(unittest.TestCase):
    def test_distinct_matching_reassigns_overlapping_alternatives(self):
        self.assertEqual(distinct_assignment([(0, 1), (0,)]), [1, 0])
        self.assertIsNone(distinct_assignment([(0,), (0,)]))
        self.assertIsNone(distinct_assignment([(0, 1), (0, 1), (0, 1)]))

    def test_equal_sources_and_commutative_reordering_are_not_negative_labels(self):
        row = {"numbers": [{"value": "5", "record": 0}, {"value": "5", "record": 1},
                           {"value": "2", "record": 0}]}
        positive = (("add", (("pointer", 0), ("pointer", 2))),)
        same_value = (("add", (("pointer", 1), ("pointer", 2))),)
        reordered = (("add", (("pointer", 2), ("pointer", 0))),)
        pool = negatives(row, positive, np.random.default_rng(9201))
        self.assertTrue(pool)
        self.assertNotIn(same_value, pool)
        self.assertNotIn(reordered, pool)
        self.assertEqual(signature(reordered), signature(positive))
        expected = exact_result(row, positive)
        for candidate in pool:
            answer = exact_result(row, candidate)
            self.assertFalse(type(answer) is type(expected) and answer == expected)

    def test_answer_matching_retains_frozen_numeric_and_boolean_tolerance(self):
        self.assertTrue(answer_matches(Fraction(1_000_001, 1_000_000), 1))
        self.assertTrue(answer_matches(Fraction(1_000_005, 1_000_000), 1))
        self.assertFalse(answer_matches(Fraction(1_000_006, 1_000_000), 1))
        self.assertTrue(answer_matches(True, "YES"))
        self.assertTrue(answer_matches(False, "no"))
        self.assertFalse(answer_matches(True, 1))
        self.assertFalse(answer_matches(Fraction(1), "yes"))
        self.assertFalse(answer_matches(None, 0))

    def test_near_equal_wrong_fraction_cannot_become_a_hard_negative(self):
        row = {"numbers": [{"value": "1", "record": 0},
                           {"value": "0.000001", "record": 0},
                           {"value": "0", "record": 0}], "gold_answer": 1,
               "program": [{"op": "add", "args": [argument(1, [0]), argument(0, [2])]}]}
        shape, _ = template(row)
        entry = {"row": row, "shape": shape, "positive": [0, 2]}
        metrics = prepare_negatives([entry], {shape: 0}, seed=9202)
        self.assertGreaterEqual(metrics["answer_equivalent_negatives_rejected"], 1)
        for template_id, assignment in entry["negative_pool"]:
            self.assertEqual(template_id, 0)
            candidate = annotated_program(shape, assignment)
            self.assertFalse(answer_matches(exact_result(row, candidate), row["gold_answer"]))

    def test_inconsistent_fit_label_is_excluded_without_filtering_selection_answer(self):
        partitions = {"fit": [simple_entry("fit/good"), simple_entry("fit/inconsistent", 6)],
                      "selection": [simple_entry("selection/inconsistent", 6)]}
        accepted, shapes, _, counts, excluded = prepare_cases(partitions)
        self.assertEqual([entry["row"]["id"] for entry in accepted["fit"]], ["fit/good"])
        self.assertEqual([entry["row"]["id"] for entry in accepted["selection"]],
                         ["selection/inconsistent"])
        self.assertFalse(accepted["selection"][0]["annotation_answer_consistent"])
        self.assertEqual(sum(counts.values()), 1)
        self.assertEqual(len(shapes), 1)
        self.assertEqual(excluded, [{"id": "fit/inconsistent", "partition": "fit",
                                     "reason": "fit annotation disagrees with the frozen answer criterion"}])


if __name__ == "__main__":
    unittest.main(verbosity=2)
