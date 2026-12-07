"""C98 shared acceptance policy safety regressions."""
import sys
import unittest
from pathlib import Path
from unittest.mock import patch
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_shared_accept_c98 as c98


def gate():
    return dict(weights=[0.]*12,bias=0.,a=1.,b=0.,threshold=.5,
                pair_floor=.4,cos_floor=.1,maxsim_floor=.3)


def row(group="present", split="bank_cal", correct=True, reason="v96_multilingual_accepted"):
    x=[.2,.2,.4,.2,.8,.8,.2,.1,.3,.1,0.,0.]
    return dict(features=x,group=group,split=split,top1_correct=correct,
                reason=reason,accepted=True,applicability_prob=.5)


class SharedAcceptanceTests(unittest.TestCase):
    def test_replay_retains_structural_and_ambiguity_guards(self):
        a=row()
        b=row(reason="ambiguous_top_candidates"); b["accepted"]=False
        c=row(); c["features"][11]=.5; c["accepted"]=False
        d=row(); d["features"][4]=.3; d["accepted"]=False
        _, eligible=c98.replay([a,b,c,d],gate())
        self.assertEqual(eligible.tolist(),[True,False,False,False])

    def test_inconsistent_runtime_output_is_rejected(self):
        a=row(); a["accepted"]=False
        with self.assertRaisesRegex(ValueError,"replay mismatch"):
            c98.replay([a],gate())
        a=row(); a["applicability_prob"]=.7
        with self.assertRaisesRegex(ValueError,"probability mismatch"):
            c98.replay([a],gate())

    def test_nonfinite_feature_rejected(self):
        a=row(); a["features"][0]=float("nan")
        with self.assertRaisesRegex(ValueError,"invalid features"):
            c98.replay([a],gate())

    def test_balanced_training_does_not_include_forbidden_text(self):
        rows=[dict(id=f"{label}{i}",label=label,text=f"{label} {i}",is_oos=False)
              for label in ("a","b") for i in range(5)]
        result=c98.balanced_train(rows,["a","b"],{"a 0"},count=3)
        self.assertEqual([r["label"] for r in result],["a","b"]*3)
        self.assertNotIn("a 0",[r["text"] for r in result])

    def test_far_is_not_averaged_between_negative_types(self):
        rows=[row() for _ in range(10)]+[row("absent","eval_bank",False) for _ in range(100)]
        rows += [row("absent","eval_natural_oos",False)]
        accepted=np.array([True]*10+[False]*100+[True])
        m=c98.metrics(rows,accepted)
        self.assertEqual(m["selective_accuracy"],1.)
        self.assertFalse(c98.feasible(m))

    def test_shared_policy_refuses_identical_positive_negative_features(self):
        # Both classes have the same feature vectors, so no threshold can
        # accept positives while rejecting negatives, even with shared fit.
        with patch.object(c98,"SEEDS",[101,102]):
            fit={s:[row(split="bank_train") for _ in range(12)]+
                 [row("absent","bank_train",False) for _ in range(12)] for s in (101,102)}
            cal={s:[row(split=d+"_cal") for d in c98.DOMAINS for _ in range(12)]+
                 [row("absent",d+"_cal",False) for d in c98.DOMAINS for _ in range(12)]
                 for s in (101,102)}
            p=c98.select_policy(fit,cal,{s:gate() for s in (101,102)})
            self.assertEqual(p["feasible_policies"],0)
            self.assertIsNone(p["selected"])


if __name__=="__main__":
    unittest.main()
