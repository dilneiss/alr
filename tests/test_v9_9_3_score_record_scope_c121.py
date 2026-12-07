import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_score_record_scope_c121 import controls, filter_records, outcome, summarize


class RecordScopeTests(unittest.TestCase):
    def test_inventory_and_rubric_order(self):
        cases = list(controls())
        self.assertEqual(len(cases), 96)
        self.assertEqual(len({c[0] for c in cases}), 96)
        for a, b in zip(cases[::2], cases[1::2]):
            self.assertEqual(a[1]["evidence"], b[1]["evidence"])
            self.assertEqual(a[2], None if b[2] is None else 1-b[2])

    def test_filter_preserves_records_and_declared_aliases(self):
        expected = {"direct": [], "mixed": ["e0"], "alias_mixed": ["e0"], "foreign_only": ["e0"],
                    "unregistered_alias": ["e0"], "multiclause": [], "conflict_mixed": ["e1"], "bound_alias": ["e1"]}
        for cid, req, _ in controls():
            before = copy.deepcopy(req)
            filtered, removed = filter_records(req, [r["id"] for r in req["evidence"]])
            self.assertEqual(removed, expected[cid.split("/")[-2]], cid)
            self.assertEqual(req, before)
            self.assertEqual(filtered["evidence"], [r for r in req["evidence"] if r["id"] not in removed])

    def test_incomplete_or_multicriteria_scope_not_filtered(self):
        _, req, _ = next(c for c in controls() if "/mixed/" in c[0])
        self.assertEqual(filter_records(req, ["e0"]), (req, []))
        self.assertEqual(filter_records(req, ["e0", "e1", "e1"]), (req, []))
        req["questions"]["q"]["criteria"] = {"criteria": []}
        self.assertEqual(filter_records(req, ["e0", "e1"]), (req, []))

    def test_canonical_conflict_not_numeric(self):
        q = dict(action_authorized=False, token_budget=62, baseline_status="conflicting_evidence",
                 joined=dict(tokens=8, level=1, abstained=False))
        self.assertIsNone(outcome(q))
        q["baseline_status"] = "resolved"
        self.assertEqual(outcome(q), 1)
        q["action_authorized"] = True
        with self.assertRaisesRegex(ValueError, "scope"):
            outcome(q)

    def test_summary_counts_regressions_separately(self):
        rows = [dict(id="x/mixed/0", gold=1, removed=["e0"], predictions=dict(baseline=0, filtered=1)),
                dict(id="x/alias/0", gold=1, removed=["e0"], predictions=dict(baseline=1, filtered=None))]
        result = summarize(rows)
        self.assertEqual(result["newly_wrong"], 1)
        self.assertEqual(result["newly_correct"], 1)
        self.assertEqual(result["changed_requests"], 2)
