import json
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_bench_transport_c93 import validate_result, request


def fixture():
    return dict(action_authorized=False, capability_authorized=False, fallback_applied=True,
                primitive="choice", dynamic=True, tenant="default", consistency="strong",
                representation_mode="lexical_r0", generation=0, commit_epoch=0,
                revocation_seq=0, restore_generation=0, choice="duplicate_charge")


class TransportEvidenceTests(unittest.TestCase):
    def test_fail_closed_provenance(self):
        base = fixture()
        validate_result(base, "choice")
        for key, value in (("action_authorized", True), ("capability_authorized", True),
                           ("fallback_applied", False), ("tenant", "other"), ("consistency", "eventual"),
                           ("representation_mode", "semantic_alrka1"), ("generation", True),
                           ("artifact_sha256", "unexpected"), ("action_authorized", None)):
            result = dict(base)
            result[key] = value
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                validate_result(result, "choice")

    def test_mcp_parity_rejects_changed_decision_and_rpc_error(self):
        base = fixture()
        ref = validate_result(base, "choice")
        envelope = dict(jsonrpc="2.0", id=93, result=base)
        with patch("v9_9_3_bench_transport_c93.fetch", return_value=(200, envelope, 1.0)):
            self.assertEqual(request(None, "", "choice", "mcp", {}, ref), (1.0, ref))
        envelope["result"] = dict(base, choice="other")
        with patch("v9_9_3_bench_transport_c93.fetch", return_value=(200, envelope, 1.0)):
            with self.assertRaises(RuntimeError):
                request(None, "", "choice", "mcp", {}, ref)
        envelope["error"] = {"code": -32603}
        with patch("v9_9_3_bench_transport_c93.fetch", return_value=(200, envelope, 1.0)):
            with self.assertRaises(RuntimeError):
                request(None, "", "choice", "mcp", {}, ref)


if __name__ == "__main__":
    unittest.main()
