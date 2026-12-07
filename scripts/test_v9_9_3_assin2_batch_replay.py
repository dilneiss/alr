import json
import unittest

from v9_9_3_assin2_batch_replay import encode_batches, flatten_batches, MAX_TEXT_BYTES


class BatchReplayTests(unittest.TestCase):
    def test_preserves_order_and_partial_final_frame(self):
        rows=[dict(premise=str(i),hypothesis='ação',label=1) for i in range(5)]
        payload,counts=encode_batches(rows,2)
        frames=[json.loads(line) for line in payload.splitlines()]
        self.assertEqual(counts,[2,2,1])
        self.assertEqual(flatten_batches(frames,counts),[{k:r[k] for k in ('premise','hypothesis')} for r in rows])

    def test_budget_counts_utf8_bytes(self):
        row=dict(premise='á'*(MAX_TEXT_BYTES//4),hypothesis='a')
        _,counts=encode_batches([row,row],256)
        self.assertEqual(counts,[1,1])

    def test_rejects_invalid_sizes_and_oversized_pairs(self):
        for size in (0,257,True):
            with self.assertRaises(ValueError):encode_batches([],size)
        with self.assertRaises(ValueError):encode_batches([dict(premise='a'*(MAX_TEXT_BYTES+1),hypothesis='b')],1)

    def test_rejects_partial_or_unexpected_output(self):
        for records,counts in (([[1]],[2]),([], [1]),([{'decision':0}],[1]),([[1],[2]],[1])):
            with self.assertRaises(ValueError):flatten_batches(records,counts)


if __name__=='__main__':
    unittest.main()
