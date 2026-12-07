import tempfile
import unittest
from pathlib import Path

from v9_9_3_group_assin2 import PARTITIONS, allocate, build, group_rows, verify_allocation, encode
from v9_9_3_verify_group_assin2 import verify


def row(i, a, b, label="entailment", score=4):
    return dict(id=str(i), premise=a, hypothesis=b, entailment=label, similarity=score)


class GroupAssinTests(unittest.TestCase):
    def test_transitive_components_include_excluded_edges(self):
        source = dict(train=[row(1,"A","B"),row(2,"B","C"),row(3,"C","D")],
                      calibration=[row(4,"B","C","none")], validation=[row(5,"D","E")])
        records, groups, excluded = group_rows(source)
        self.assertEqual(len(groups), 1)
        self.assertEqual(len(next(iter(groups.values()))), 3)
        self.assertEqual(set(excluded.values()), {"conflicting_targets"})

    def test_reversed_pairs_preserve_direction_and_identical_duplicates_removed(self):
        source = dict(train=[row(1,"A","B"),row(2,"B","A","none")],
                      calibration=[row(3,"a","b")], validation=[row(4,"X","Y")])
        _, groups, excluded = group_rows(source)
        self.assertEqual(sorted(map(len,groups.values())), [1,2])
        self.assertEqual(excluded, {("calibration",1):"identical_target_repeat"})

    def test_assignment_is_deterministic_and_balanced(self):
        source = dict(train=[row(i,f"a{i}",f"b{i}","entailment" if i%2 else "none", 1+i%5) for i in range(1000)], calibration=[], validation=[])
        records, groups, excluded = group_rows(source)
        assigned = allocate(records, groups)
        self.assertEqual(assigned, allocate(records, dict(reversed(list(groups.items())))))
        verify_allocation(records, groups, excluded, assigned, enforce_support=False)
        for p, n in zip(PARTITIONS, (780,140,80)):
            self.assertLessEqual(abs(len(assigned[p])-n), 3)
            self.assertGreaterEqual(len({records[ref][0]["entailment"] for ref in assigned[p]}),2)

    def test_split_family_is_rejected(self):
        source = dict(train=[row(1,"A","B"),row(2,"B","C")], calibration=[row(3,"X","Y")], validation=[row(4,"Z","W")])
        records, groups, excluded = group_rows(source)
        with self.assertRaisesRegex(ValueError,"component split"):
            verify_allocation(records, groups, excluded, dict(train=[("train",1)], calibration=[("train",2),("calibration",1)], validation=[("validation",1)]), enforce_support=False)

    def test_insufficient_support_does_not_publish_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            dev=root/"data/datasets/dev_export/assin2"
            dev.mkdir(parents=True)
            for i,p in enumerate(PARTITIONS):
                (dev/f"{p}.jsonl").write_bytes(encode([row(i,f"a{i}",f"b{i}")]))
            with self.assertRaises(ValueError):
                build(root)
            self.assertFalse((dev.parent/"clean-v2-assin2").exists())

    def test_reproduced_disk_allocation_and_tamper_detection(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            dev = root / "data/datasets/dev_export/assin2"
            dev.mkdir(parents=True)
            for offset, p in enumerate(PARTITIONS):
                rows = [row(i, f"a{i}", f"b{i}", "entailment" if i%2 else "none", 1+i%5)
                        for i in range(offset*2000, (offset+1)*2000)]
                (dev/f"{p}.jsonl").write_bytes(encode(rows))
            build(root)
            self.assertEqual(verify(root)["rows"], 6000)
            path = dev.parent / "clean-v2-assin2" / "validation.jsonl"
            path.write_bytes(path.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "output allocation mismatch"):
                verify(root)


if __name__ == "__main__":
    unittest.main()
