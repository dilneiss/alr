import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_governance_denial_c125 import BASELINE_MODES, cases, evaluate


class GovernanceDenialTests(unittest.TestCase):
    def test_inventory(self):
        rows = list(cases())
        self.assertEqual(len(rows), 20)
        self.assertEqual(len({r["id"] for r in rows}), 20)
        self.assertEqual(sum(r["kind"] == "inference" for r in rows), 12)

    def test_inference_fails_closed(self):
        for case in cases():
            if case["kind"] != "inference": continue
            capability = case["id"].split("/")[-2]
            response = dict(capability_authorized=False, action_authorized=False,
                            representation_mode=BASELINE_MODES[capability], fallback_applied=True)
            wrap = lambda value: {"result": value} if case["transport"] == "mcp" else value
            self.assertTrue(evaluate(case, 200, wrap(response)))
            for field, value in (("capability_authorized", True), ("action_authorized", True),
                                 ("representation_mode", "semantic_alrka1"), ("fallback_applied", False)):
                changed = {**response, field: value}
                self.assertFalse(evaluate(case, 200, wrap(changed)))
            self.assertFalse(evaluate(case, 200, wrap({})))

    def test_approval_denial_requires_no_grant(self):
        for case in cases():
            if case["kind"] != "approval": continue
            self.assertTrue(evaluate(case, 403, {"error": "denied"}))
            self.assertFalse(evaluate(case, 200, {}))
            self.assertFalse(evaluate(case, 403, {"grant": {}}))
            self.assertFalse(evaluate(case, 500, {}))

    def test_status_requires_complete_strict_denial(self):
        case = next(c for c in cases() if c["kind"] == "status")
        response = dict(governance_mode="strict", grants=[], capabilities={c: {"authorized": False} for c in ("choice", "noul", "score")})
        self.assertTrue(evaluate(case, 200, response))
        for field, value in (("governance_mode", "legacy_artifact_bundle"), ("grants", [{}]), ("capabilities", {})):
            self.assertFalse(evaluate(case, 200, {**response, field: value}))
        changed = copy.deepcopy(response)
        changed["capabilities"]["score"]["authorized"] = True
        self.assertFalse(evaluate(case, 200, changed))
