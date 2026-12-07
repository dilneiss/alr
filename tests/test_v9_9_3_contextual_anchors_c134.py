import sys
import tempfile
import unittest
from pathlib import Path
import numpy as np

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_contextual_anchors_c134 import fit_anchors, score_views, tally, select, validate_role, VARIANTS, sha, verify_pins


class ContextualAnchorsTests(unittest.TestCase):
    def test_locked_artifacts_cannot_be_silently_repinned(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            artifacts = [root/name for name in ('protocol.json', 'selection-lock.json', 'teacher.onnx', 'producer.py')]
            for path in artifacts:
                path.write_bytes(b'original')
            pins = {path: sha(path) for path in artifacts}
            verify_pins(pins)
            for path in artifacts:
                path.write_bytes(b'changed')
                with self.assertRaisesRegex(ValueError, 'input drift'):
                    verify_pins(pins)
                path.write_bytes(b'original')
            artifacts[1].unlink()
            with self.assertRaisesRegex(ValueError, 'selection-lock.json'):
                verify_pins(pins)

    def test_paired_anchors_recover_cross_surface_coordinates(self):
        eye = np.eye(3)
        swapped = eye[[1,2,0]]
        a,b = fit_anchors([(np.stack([eye[i]]*2),np.stack([swapped[i]]*2)) for i in range(3)])
        scores = score_views(eye,swapped,a,b)
        result = tally(scores,np.arange(3))
        self.assertEqual(result['direct']['correct'],0)
        self.assertEqual(result['anchors']['correct'],3)

    def test_degenerate_coordinates_preserve_direct(self):
        eye = np.eye(3)
        a = np.stack([eye[0]]*3)
        scores = score_views(eye,eye,a,a)
        np.testing.assert_allclose(scores['anchors'],scores['direct'])
        np.testing.assert_allclose(scores['equal_blend'],scores['direct'])

    def test_ties_are_unresolved(self):
        result = tally({v:np.ones((2,2)) for v in VARIANTS},np.array([0,1]))
        self.assertTrue(all(r['tied']==2 and r['correct']==0 for r in result.values()))

    def test_candidate_pools_must_match_across_variants(self):
        scores={v:np.eye(2) for v in VARIANTS}
        scores['anchors']=np.ones((2,3))
        with self.assertRaisesRegex(ValueError,'invalid score inventory'):
            tally(scores,np.array([0,1]))
        del scores['anchors']
        with self.assertRaisesRegex(ValueError,'incomplete score variants'):
            tally(scores,np.array([0,1]))

    def test_invalid_vectors_fail_closed(self):
        with self.assertRaisesRegex(ValueError,'zero'):
            fit_anchors([(np.zeros((2,3)),np.eye(3)[:2])])
        with self.assertRaisesRegex(ValueError,'invalid vectors'):
            score_views(np.array([[np.nan,1]]),np.eye(2),np.eye(2),np.eye(2))

    def test_no_aggregate_gain_can_hide_view_regression(self):
        views = ['a:p','a:a','b:p','b:a']
        metrics = {v:{n:dict(total=100,correct=70,tied=0) for n in VARIANTS} for v in views}
        for r in metrics.values():
            r['anchors']['correct']=80
            r['equal_blend']['correct']=71
        metrics[views[0]]['anchors']['correct']=69
        choice = select(metrics,views)
        self.assertEqual(choice['selected'],'equal_blend')
        self.assertFalse(choice['teacher_eligible'])
        self.assertFalse(choice['promotion_eligible'])
        del metrics[views[0]]
        with self.assertRaisesRegex(ValueError,'incomplete'):
            select(metrics,views)

    def test_role_and_class_inventory_checked(self):
        doc = dict(schema=1,role='inner-fit',classes=[dict(domain='d',label='a',queries=[{}],descriptions=dict(primary='p',paraphrase='q'))])
        self.assertEqual(len(validate_role(doc,'inner-fit',{('d','a')},1)),1)
        with self.assertRaisesRegex(ValueError,'role'):
            validate_role(doc,'inner-selection',{('d','a')},1)
        with self.assertRaisesRegex(ValueError,'class inventory'):
            validate_role(doc,'inner-fit',{('d','b')},1)


if __name__ == '__main__': unittest.main()
