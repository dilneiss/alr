"""Tests for C111 independent reassembly comparison."""
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_reproduce_bundle_c111 as c111


class ReproductionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.staged = self.root / "stage"
        self.reproduced = self.root / "reproduced"
        self.staged.mkdir()
        self.reproduced.mkdir()
        self.names = ["baseline.json", "regression.json", "five-seed-evaluation.json"]
        for directory in (self.staged,self.reproduced):
            self.write(directory,"baseline.json",{"inventory":{"regression.json":"a","five-seed-evaluation.json":"b"},"source_snapshot":{"sha256":"c"}})
            self.write(directory,"regression.json",{"observations":{},"engineering_checks":{}})
            self.write(directory,"five-seed-evaluation.json",{"observations":{"G01":[{"id":"q","prediction":"x"}]}})

    def write(self,directory,name,value):
        (directory/name).write_text(json.dumps(value),encoding="utf8")

    def test_engineering_append_only_differences_allowed(self):
        baseline=c111.load(self.staged/"baseline.json")
        baseline["inventory"]["regression.json"]="new"
        self.write(self.staged,"baseline.json",baseline)
        self.write(self.staged,"regression.json",{"observations":{},"engineering_checks":{"fmt":{"exit_code":0}}})
        self.assertEqual(c111.compare(self.staged,self.reproduced,self.names),3)

    def test_rejects_changed_seed_observation_even_with_same_inventory(self):
        self.write(self.staged,"five-seed-evaluation.json",{"observations":{"G01":[{"id":"q","prediction":"y"}]}})
        with self.assertRaisesRegex(ValueError,"differs from fresh assembly"):
            c111.compare(self.staged,self.reproduced,self.names)

    def test_rejects_modified_regression_observations(self):
        self.write(self.staged,"regression.json",{"observations":{"R09":[{"id":"q"}]},"engineering_checks":{}})
        with self.assertRaisesRegex(ValueError,"regression.json"):
            c111.compare(self.staged,self.reproduced,self.names)

    def test_rejects_missing_or_extra_inventory(self):
        self.write(self.reproduced,"extra.json",{})
        with self.assertRaisesRegex(ValueError,"inventory mismatch"):
            c111.compare(self.staged,self.reproduced,self.names)


if __name__=="__main__":
    unittest.main()
