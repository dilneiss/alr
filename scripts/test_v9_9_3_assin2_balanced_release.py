import json
import unittest
from pathlib import Path

from v9_9_3_assin2_balanced_release import CONFIGS, MODES, NAMES, WORKLOADS, estimated_load, key, permutation, verify_report


class BalancedReleaseTests(unittest.TestCase):
    def test_clustering_preserves_membership_and_stable_ties(self):
        costs=[2,8,3,8,1,4,2]
        self.assertEqual(permutation(costs,4,'natural'),list(range(7)))
        self.assertEqual(permutation(costs,4,'clustered'),[1,3,2,0,5,6,4])
        for bad in ([0],[True],[]):
            with self.assertRaises(ValueError):permutation(bad,4,'natural')

    def test_estimated_load_skew(self):
        costs=[100,1,100,1,100,1,100,1]
        a=estimated_load(costs,(8,4),'natural');b=estimated_load(costs,(8,4),'clustered')
        self.assertEqual((a['contiguous_peak_sum'],a['balanced_peak_sum']),(101,101))
        self.assertEqual((b['contiguous_peak_sum'],b['balanced_peak_sum']),(200,101))
        self.assertNotEqual(a['order_sha256'],b['order_sha256'])

    def test_committed_matrix_and_mutations(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        raw=(audit/'assin2-balanced-release-v1.json').read_bytes();pins=[(audit/n).read_bytes() for n in (NAMES[0],NAMES[6],NAMES[7])]
        result=verify_report(raw,*pins)
        self.assertEqual(result['runs'],96);self.assertEqual(result['exact_predictions'],528000);self.assertFalse(result['formal_qualification'])
        for mutation in ('cost','load','timing','summary','inventory','partition','qualification'):
            report=json.loads(raw);w=report['variants']['int8']['workloads']['clustered']
            if mutation=='cost':report['row_costs'][0]=0
            elif mutation=='load':report['estimated_loads']['clustered']['64-4']['balanced_peak_sum']+=1
            elif mutation=='timing':w['runs']['64-4']['balanced'][0]['timing']['exact_predictions']-=1
            elif mutation=='summary':w['medians']['64-4']['balanced']['batch_p99_ns']+=1
            elif mutation=='inventory':w['runs']['64-4']['balanced'].pop()
            elif mutation=='partition':report['partition_sha256']='0'*64
            else:report['promotion_eligible']=True
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),*pins)


if __name__=='__main__':
    unittest.main()
