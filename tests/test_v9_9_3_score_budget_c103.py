"""C103 evidence selection split, metrics and gate regressions."""
import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
import v9_9_3_score_budget_c103 as c103


class ScoreBudgetTests(unittest.TestCase):
    def test_rubric_and_text_splits_are_disjoint(self):
        rows=[dict(text=f"sample {i} {j}",levels=[f"low {i}",f"high {i}"],gold_level=j%2)
              for i in range(16) for j in range(6)]
        parts,groups,removed=c103.split_rows(rows)
        self.assertEqual(groups,[8,4,4])
        self.assertEqual(removed,0)
        for i in range(3):
            for j in range(i):
                self.assertFalse({tuple(r["levels"]) for r in parts[i]} & {tuple(r["levels"]) for r in parts[j]})
                self.assertFalse({r["text"] for r in parts[i]} & {r["text"] for r in parts[j]})

    def test_synthetic_target_and_no_cross_partition_distractors(self):
        rows=[dict(text=f"text {i}",levels=[f"low {i}",f"high {i}"],gold_level=i%2) for i in range(6)]
        eps=c103.episodes(rows)
        self.assertEqual(len(eps),12)
        known={tuple(r["levels"]):r for r in rows}
        for e in eps:
            self.assertEqual(e["documents"][e["target"]],known[tuple(e["levels"])]["text"])
            self.assertEqual(len(set(e["documents"])),5)
            self.assertTrue(set(e["documents"])<={r["text"] for r in rows})

    def test_screen_rejects_coverage_or_exact_regression(self):
        base=dict(episodes=20,accepted=20,modal_correct=8,exact_correct=3,accepted_mae=1.,overflow=20,target_retained=None)
        good=dict(base,modal_correct=9,accepted_mae=.9,overflow=0,target_retained=18)
        self.assertTrue(c103.qualifies(base,good))
        for k,v in (("accepted",19),("exact_correct",2),("overflow",1),("target_retained",17),("accepted_mae",1.1)):
            with self.subTest(k=k):
                self.assertFalse(c103.qualifies(base,dict(good,**{k:v})))

    def test_empty_packed_input_is_not_a_correct_answer(self):
        rows=[dict(gold=0,target=0)]
        cap=dict(budget=32,rows=[dict(research=dict(selected=[],tokens=0,outcome=None))])
        result=c103.summarize(rows,cap,True)
        self.assertEqual(result["accepted"],0)
        self.assertEqual(result["exact_correct"],0)
        self.assertIsNone(result["accepted_mae"])


if __name__=="__main__":
    unittest.main()
