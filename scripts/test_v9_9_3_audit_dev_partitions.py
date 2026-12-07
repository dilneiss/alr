import json
import tempfile
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import DATASETS, PARTITIONS, audit, compare, inventory, summarize


def encode(*rows):
    return "\n".join(json.dumps(row) for row in rows).encode()


def intent(identity, text, label="a"):
    return dict(id=identity, text=text, label=label, is_oos=False)


def relation(identity, premise, hypothesis):
    return dict(id=identity, premise=premise, hypothesis=hypothesis, entailment="Entailment", similarity=4)


class PartitionAuditTests(unittest.TestCase):
    def test_normalized_duplicates_and_conflicts(self):
        part = inventory(encode(intent("1", " Café  X"), intent("2", "CAFE\u0301 x", "b"), intent("3", "Cafe x")), "banking77")
        self.assertEqual(summarize(part), dict(rows=3, unique_observations=2, repeated_rows=1, conflicting_observations=1))

    def test_cross_partition_overlap_ignores_ids_and_counts_rows(self):
        left = inventory(encode(intent("1", "a"), intent("2", "A")), "clinc150")
        right = inventory(encode(intent("3", "a", "b")), "clinc150")
        result = compare(left, right)
        self.assertEqual((result["shared_ids"], result["shared_observations"], result["left_overlap_rows"], result["right_overlap_rows"], result["conflicting_observations"]), (0, 1, 2, 1, 1))

    def test_reversed_direction_and_component_overlap_are_distinct(self):
        left = inventory(encode(relation("1", "A", "B")), "assin2")
        right = inventory(encode(relation("2", "B", "A"), relation("3", "A", "C")), "assin2")
        result = compare(left, right)
        self.assertEqual((result["shared_observations"], result["reversed_pair_observations"], result["shared_text_components"]), (0, 1, 2))

    def test_invalid_inventory_fails_closed(self):
        for raw in (b"", b'{"id":"1","id":"2"}', encode(intent("1", " ")), encode(intent("1", "a"), intent("1", "b")), encode(dict(id="1", text="a", label="b", is_oos="false"))):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                inventory(raw, "banking77")

    def test_complete_inventory_and_missing_partition(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for dataset in DATASETS:
                for partition in PARTITIONS:
                    path = root / "data/datasets/dev_export" / dataset / f"{partition}.jsonl"
                    path.parent.mkdir(parents=True, exist_ok=True)
                    token = f"{dataset}-{partition}"
                    path.write_bytes(encode(relation(token, token, token+"-h") if dataset == "assin2" else intent(token, token)))
            report = audit(root)
            self.assertTrue(report["strict_clean"])
            self.assertFalse(report["formal_qualification"])
            self.assertEqual(len(report["input_sha256"]), 9)
            path = root / "data/datasets/dev_export/banking77/validation.jsonl"
            path.write_bytes(encode(intent("different", "banking77-train")))
            self.assertFalse(audit(root)["strict_clean"])
            path.unlink()
            with self.assertRaises(FileNotFoundError):
                audit(root)


if __name__ == "__main__":
    unittest.main()
