import random
import unittest

from v9_9_3_score_training_data import isolated_score_replay, normalized_text, rubric_partition_key, split_score_groups


class ScorePartitionTests(unittest.TestCase):
    def test_reordering_numbering_and_unicode(self):
        a = ["Sem ação", "Ação concluída"]
        b = ["0:  AÇÃO CONCLUÍDA ", "1: sem ação"]
        self.assertEqual(rubric_partition_key(a), rubric_partition_key(b))
        self.assertNotEqual(rubric_partition_key(a), rubric_partition_key(["Sem ação", "Ação pendente"]))

    def test_split_preserves_labels_and_isolates_normalized_text(self):
        rows = []
        for i in range(8):
            levels = [f"pending task {i}", f"completed task {i}"]
            rows.extend([{"text": f"case {i}", "levels": levels, "gold_level": 0},
                         {"text": f"case {i} reversed", "levels": list(reversed(levels)), "gold_level": 1},
                         {"text": " Shared CASE ", "levels": levels, "gold_level": 0}])
        train, test, keys = split_score_groups(rows, random.Random(104))
        self.assertFalse({rubric_partition_key(r["levels"]) for r in train} & set(keys))
        self.assertFalse({normalized_text(r["text"]) for r in train} & {normalized_text(r["text"]) for r in test})
        self.assertTrue(all(r in rows for r in train + test))
        self.assertEqual((train, test, keys), split_score_groups(rows, random.Random(104)))

    def test_variants_cannot_inflate_group_count(self):
        rows = [{"text": str(i), "levels": [f"{i}: low", f"{i+1}: high"]} for i in range(5)]
        with self.assertRaises(ValueError):
            split_score_groups(rows, random.Random(104))

    def test_replay_excludes_normalized_holdout_in_either_position(self):
        rows = [{"premise": " CASO  A ", "hypothesis": "x"},
                {"premise": "x", "hypothesis": "caso a"},
                {"premise": "x", "hypothesis": "y"}]
        self.assertEqual(isolated_score_replay(rows, [{"text": "Caso A"}]), rows[2:])


if __name__ == "__main__":
    unittest.main()
