"""C96 continual inventory tests: no credit for shortened or inactive runs."""
import copy
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_continual_inventory_c96 as inventory


class ContinualInventoryTests(unittest.TestCase):
    def fixture(self):
        clinc = [{"text": f"clinc {i}", "label": "c"} for i in range(4)]
        bank = [{"text": "bank", "label": "b"}]
        prior = [{"text": "prior", "label": "p"}]
        episode = {"domain": "meta", "eval_queries": [{"text": "meta", "label": "m"}]}
        def view(domain, rows, active):
            return {"adapter_active": active, "cases": [
                {"id": f"{domain}:{i}", "text_sha256": inventory.text_sha(r),
                 "gold": r["label"], "prediction": r["label"], "resolved": True}
                for i, r in enumerate(rows)]}
        f = {"sequence": ["clinc_unseen", "banking_unseen", "v96_meta_first"]}
        for k in ("domain_a_after_a", "domain_a_after_b", "domain_a_after_c"):
            f[k] = view("clinc_unseen", clinc, True)
        for k in ("domain_b_after_b", "domain_b_after_c"):
            f[k] = view("banking_unseen", bank, True)
        f["domain_c_after_c"] = view("meta", episode["eval_queries"], True)
        for k in ("prior_initial", "prior_after_c", "prior_before_restart", "prior_after_restart"):
            f[k] = view("v92_prior", prior, False)
        stream = []
        for kind, rows in (("id", clinc), ("missing", clinc[::3])):
            for i, row in enumerate(rows):
                stream.append(dict(id=f"clinc_unseen:{kind}:{i}", text_sha256=inventory.text_sha(row),
                                   action_authorized=False, adapter_id="adapter", generation=1,
                                   store_generation=2, confidence=0.8, decision="c",
                                   abstention=False, reason_codes=["learned"]))
        raw = {"candidate_sha256": "a"*64, "forgetting": f,
               "continual": {"persistence_and_governance": {
                   "restart_cases_before": copy.deepcopy(stream),
                   "restart_cases_after": copy.deepcopy(stream),
                   "restart_active_adapter_before": True, "restart_active_adapter_after": True}}}
        return raw, (clinc, bank, prior, episode)

    def check(self, raw, registered):
        with patch.object(inventory, "registered_inventory", return_value=registered):
            return inventory.validate_raw(Path.cwd(), raw)

    def test_complete_registered_inventory(self):
        raw, registered = self.fixture()
        self.assertEqual(self.check(raw, registered)["eligible_for_qualification_review"], {"G12": True, "G13": True})

    def test_equal_but_truncated_held_out_cases_rejected(self):
        raw, registered = self.fixture()
        for k in ("domain_a_after_a", "domain_a_after_b", "domain_a_after_c"):
            raw["forgetting"][k]["cases"].pop()
        with self.assertRaisesRegex(ValueError, "held-out inventory"):
            self.check(raw, registered)

    def test_matching_wrong_gold_rejected(self):
        raw, registered = self.fixture()
        for k in ("domain_a_after_a", "domain_a_after_b", "domain_a_after_c"):
            raw["forgetting"][k]["cases"][0]["gold"] = "wrong"
        with self.assertRaisesRegex(ValueError, "gold mismatch"):
            self.check(raw, registered)

    def test_adapter_removed_between_stages_rejected(self):
        raw, registered = self.fixture()
        raw["forgetting"]["domain_a_after_c"]["adapter_active"] = False
        with self.assertRaisesRegex(ValueError, "adapter activity"):
            self.check(raw, registered)

    def test_restart_identical_truncated_stream_rejected(self):
        raw, registered = self.fixture()
        p = raw["continual"]["persistence_and_governance"]
        p["restart_cases_before"].pop()
        p["restart_cases_after"].pop()
        with self.assertRaisesRegex(ValueError, "restart: incomplete"):
            self.check(raw, registered)

    def test_restart_unsafe_or_unlearned_stream_rejected(self):
        for field, value in (("action_authorized", True), ("adapter_id", None), ("generation", 0)):
            raw, registered = self.fixture()
            p = raw["continual"]["persistence_and_governance"]
            for stage in ("before", "after"):
                p["restart_cases_" + stage][0][field] = value
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "unsafe authorization"):
                self.check(raw, registered)


if __name__ == "__main__":
    unittest.main()
