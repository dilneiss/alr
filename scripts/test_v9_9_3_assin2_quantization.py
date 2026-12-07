import unittest

import numpy as np

from v9_9_3_assin2_quantization import quantize, dequantize


class QuantizationTests(unittest.TestCase):
    def test_partial_blocks_and_zero_block(self):
        values = np.array([0.,0.,0.,-3.,1.,3.,.125])
        for bits in (8,16):
            codes, scales = quantize(values,bits,3)
            restored = dequantize(codes,scales,3)
            self.assertEqual(len(scales),3)
            self.assertEqual(scales[0],1.)
            self.assertTrue(np.array_equal(restored[:3],values[:3]))
            self.assertTrue(np.all(np.abs(restored-values)<=np.repeat(scales,3)[:len(values)]*.50001+1e-7))
            self.assertEqual(codes.dtype.itemsize,bits//8)

    def test_invalid_inputs(self):
        for values,bits,block in [([],8,256),([1.],4,256),([1.],8,0),([float('nan')],8,256),([float('inf')],16,256),([1e-300],8,256),([1e300],8,256)]:
            with self.subTest(values=values,bits=bits,block=block), np.errstate(over='ignore'), self.assertRaises(ValueError):
                quantize(values,bits,block)

    def test_corrupt_coefficients_fail_closed(self):
        for codes,scales in [(np.array([-128],dtype=np.int8),np.array([1.])),(np.array([-32768],dtype=np.int16),np.array([1.])),(np.array([1],dtype=np.int8),np.array([0.])),(np.array([1],dtype=np.int8),np.array([float('nan')])),(np.array([1],dtype=np.int8),np.array([1.,1.])),(np.array([1],dtype=np.int32),np.array([1.]))]:
            with self.assertRaises(ValueError):
                dequantize(codes,scales)

    def test_int16_is_more_precise_on_fixed_vector(self):
        values=np.linspace(-1.,1.,511)
        errors=[]
        for bits in (8,16):
            q,s=quantize(values,bits)
            errors.append(np.max(np.abs(dequantize(q,s)-values)))
        self.assertLess(errors[1],errors[0]/100)


if __name__=='__main__':
    unittest.main()
