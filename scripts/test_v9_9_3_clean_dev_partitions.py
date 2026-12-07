import tempfile
import unittest
from pathlib import Path

from v9_9_3_clean_dev_partitions import DATASETS, PARTITIONS, VERSION, build, clean_rows, encode
from v9_9_3_verify_clean_dev_partitions import verify


def intent(identity, text, label="a"):
    return dict(id=identity, text=text, label=label, is_oos=False)


def relation(identity, premise, hypothesis):
    return dict(id=identity, premise=premise, hypothesis=hypothesis, entailment="Entailment", similarity=4)


class CleanDevelopmentTests(unittest.TestCase):
    def test_cross_partition_family_excludes_both_sides(self):
        source = {("banking77", "train"): [intent("1", " A ")],
                  ("banking77", "validation"): [intent("2", "a")]}
        result, exclusions = clean_rows(source)
        self.assertEqual(sum(map(len, result.values())), 0)
        self.assertEqual(set(exclusions.values()), {"cross_inventory_family"})

    def test_conflicts_quarantined_and_exact_targets_deduplicated(self):
        key = ("banking77", "train")
        result, exclusions = clean_rows({key: [intent("1", "a"), intent("2", "A", "b"),
                                                 intent("3", "x"), intent("4", "X")]})
        self.assertEqual([row["id"] for row in result[key]], ["3"])
        self.assertEqual(list(exclusions.values()).count("conflicting_targets"), 2)
        self.assertEqual(list(exclusions.values()).count("identical_target_repeat"), 1)

    def test_reversed_pairs_isolated_but_direction_preserved_within_split(self):
        train, valid = ("assin2", "train"), ("assin2", "validation")
        result, excluded = clean_rows({train: [relation("1", "a", "b"), relation("2", "x", "y"), relation("3", "y", "x")],
                                      valid: [relation("4", "b", "a")]})
        self.assertEqual(len(excluded), 2)
        self.assertEqual(len(result[train]), 2)
        self.assertEqual(result[valid], [])

    def test_cross_corpus_overlap_and_repeated_ids(self):
        a, b, c = ("banking77", "train"), ("clinc150", "train"), ("banking77", "validation")
        result, excluded = clean_rows({a: [intent("1", "a"), intent("2", "x")], b: [intent("1", "A")], c: [intent("2", "different")]})
        self.assertEqual(sum(map(len, result.values())), 0)
        self.assertEqual(list(excluded.values()).count("repeated_id"), 2)

    def test_exclusive_build_and_source_preservation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            dev = root / "data/datasets/dev_export"
            originals = {}
            for dataset in DATASETS:
                for partition in PARTITIONS:
                    path = dev / dataset / f"{partition}.jsonl"
                    path.parent.mkdir(parents=True, exist_ok=True)
                    token = f"{dataset}-{partition}"
                    raw = encode([relation(token, token, token+"-h") if dataset == "assin2" else intent(token, token)])
                    path.write_bytes(raw)
                    originals[path] = raw
            report = build(root)
            self.assertTrue(report["strict_clean"])
            self.assertFalse(report["formal_qualification"])
            self.assertEqual(len(report["partitions"]), 9)
            self.assertTrue((dev / VERSION / "manifest.json").is_file())
            self.assertTrue(all(p.read_bytes() == raw for p, raw in originals.items()))
            self.assertEqual(verify(root)["rows"], 9)
            with self.assertRaises(FileExistsError):
                build(root)
            path = dev / VERSION / "banking77/train.jsonl"
            path.write_bytes(path.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "digest mismatch"):
                verify(root)


if __name__ == "__main__":
    unittest.main()
