import copy
import hashlib
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from v9_9_3_controlled_grounding_c114 import INPUTS, inventory, derive_rows
from verify_v9_9_3_acceptance import measure


class ControlledGroundingTests(unittest.TestCase):
    def test_registered_inventory(self):
        self.assertEqual(len(INPUTS), 8)
        self.assertEqual(sum(len(q) for _, q, _ in inventory(ROOT)), 21)

    def test_missing_processes_rejected(self):
        with self.assertRaisesRegex(ValueError, "incomplete controlled capture"):
            derive_rows(ROOT, [], ROOT / "candidate", ROOT / "binary", "snapshot")

    def test_exact_grounding_not_normalized_match(self):
        source = "Certificate valid until June."
        row = dict(id="example", source_excerpt=source, matched_excerpt="Certificate valid",
                   source_sha256=hashlib.sha256(source.encode()).hexdigest())
        self.assertEqual(measure("D04", [row], {}), 1.0)
        for excerpt in ("certificate valid", "Certificate  valid", ""):
            with self.subTest(excerpt=excerpt):
                self.assertEqual(measure("D04", [{**row, "matched_excerpt": excerpt}], {}), 0.0)

    def test_wrong_source_digest_rejected(self):
        row = dict(id="example", source_excerpt="valid", matched_excerpt="valid", source_sha256="0" * 64)
        with self.assertRaisesRegex(ValueError, "source excerpt SHA mismatch"):
            measure("D04", [row], {})

    def test_real_capture_mutations_when_local_artifacts_exist(self):
        from v9_9_3_controlled_grounding_c114 import validate_capture
        from v9_9_3_build_evidence import sha, source_snapshot
        paths = sorted((ROOT / "data/audit/v9/v9.9.3").glob("controlled-grounding-c*.json"))
        if not paths:
            self.skipTest("local controlled capture absent")
        matching = []
        for path in paths:
            report = json.loads(path.read_text(encoding="utf-8"))
            candidate = ROOT / report["candidate"]["path"]
            binary = ROOT / report["executable"]["path"]
            if not candidate.exists() or not binary.exists():
                continue
            if sha(binary) != report["executable"]["sha256"] or report["source_snapshot"] != source_snapshot():
                # Historical evidence must fail against the current producer.
                with self.assertRaises(ValueError):
                    validate_capture(ROOT, report, candidate, binary, source_snapshot())
                continue
            matching.append(report)
        if not matching:
            self.skipTest("no current-source controlled capture; stale captures rejected")
        report = matching[-1]
        candidate = ROOT / report["candidate"]["path"]
        binary = ROOT / report["executable"]["path"]
        if not candidate.exists() or not binary.exists():
            self.skipTest("local research binary or candidate absent")
        snapshot = report["source_snapshot"]
        self.assertEqual(len(validate_capture(ROOT, report, candidate, binary, snapshot)), 22)
        for mutation in ("omit", "excerpt", "request", "question"):
            altered = copy.deepcopy(report)
            if mutation == "omit":
                altered["records"].pop()
            elif mutation == "excerpt":
                altered["observations"][0]["matched_excerpt"] = "invented"
            else:
                response = json.loads(altered["records"][0]["stdout"])
                if mutation == "request":
                    response["research_request_sha256"] = "0" * 64
                else:
                    response["answers"].pop(next(iter(response["answers"])))
                altered["records"][0]["stdout"] = json.dumps(response)
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                validate_capture(ROOT, altered, candidate, binary, snapshot)
