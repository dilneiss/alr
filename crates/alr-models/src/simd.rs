//! Vectorized Tensor Math, Packed INT8 Matmul, Cache-Friendly Layouts & Safe Pruning.
//!
//! Pure-Rust CPU-only kernels with runtime-dispatched AVX2+FMA (`x86_64`), NEON (`aarch64`),
//! and verified portable scalar fallbacks. Zero GPU or ONNX dependencies.

use std::sync::OnceLock;

/// Runtime CPU AVX2+FMA feature flag cached once per process.
#[inline]
pub fn has_avx2_fma() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        #[cfg(target_arch = "x86_64")]
        {
            std::arch::is_x86_feature_detected!("avx2")
                && std::arch::is_x86_feature_detected!("fma")
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            false
        }
    })
}

/// Compile-time/runtime ARM NEON availability check.
#[inline]
pub const fn has_neon() -> bool {
    cfg!(all(target_arch = "aarch64", target_feature = "neon"))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn hsum_ps_avx2(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let hi = _mm256_extractf128_ps::<1>(v);
    let lo = _mm256_castps256_ps128(v);
    let sum4 = _mm_add_ps(lo, hi);
    let shuf = _mm_movehdup_ps(sum4);
    let sums = _mm_add_ps(sum4, shuf);
    let shuf2 = _mm_movehl_ps(sums, sums);
    let scalar = _mm_add_ss(sums, shuf2);
    _mm_cvtss_f32(scalar)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_f32_avx2(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len());
    let ap = a.as_ptr();
    let bp = b.as_ptr();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut i = 0usize;
    while i + 16 <= n {
        unsafe {
            let va0 = _mm256_loadu_ps(ap.add(i));
            let vb0 = _mm256_loadu_ps(bp.add(i));
            let va1 = _mm256_loadu_ps(ap.add(i + 8));
            let vb1 = _mm256_loadu_ps(bp.add(i + 8));
            acc0 = _mm256_fmadd_ps(va0, vb0, acc0);
            acc1 = _mm256_fmadd_ps(va1, vb1, acc1);
        }
        i += 16;
    }
    while i + 8 <= n {
        unsafe {
            let va = _mm256_loadu_ps(ap.add(i));
            let vb = _mm256_loadu_ps(bp.add(i));
            acc0 = _mm256_fmadd_ps(va, vb, acc0);
        }
        i += 8;
    }
    let mut total = unsafe { hsum_ps_avx2(_mm256_add_ps(acc0, acc1)) };
    while i < n {
        total += a[i] * b[i];
        i += 1;
    }
    total
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn dot_f32_neon(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::aarch64::*;
    let n = a.len().min(b.len());
    let ap = a.as_ptr();
    let bp = b.as_ptr();
    let mut acc0 = vdupq_n_f32(0.0);
    let mut acc1 = vdupq_n_f32(0.0);
    let mut i = 0usize;
    while i + 8 <= n {
        unsafe {
            let va0 = vld1q_f32(ap.add(i));
            let vb0 = vld1q_f32(bp.add(i));
            let va1 = vld1q_f32(ap.add(i + 4));
            let vb1 = vld1q_f32(bp.add(i + 4));
            acc0 = vfmaq_f32(acc0, va0, vb0);
            acc1 = vfmaq_f32(acc1, va1, vb1);
        }
        i += 8;
    }
    while i + 4 <= n {
        unsafe {
            let va = vld1q_f32(ap.add(i));
            let vb = vld1q_f32(bp.add(i));
            acc0 = vfmaq_f32(acc0, va, vb);
        }
        i += 4;
    }
    let mut total = vaddvq_f32(vaddq_f32(acc0, acc1));
    while i < n {
        total += a[i] * b[i];
        i += 1;
    }
    total
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_i8_f32_avx2(q: &[i8], x: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = q.len().min(x.len());
    let qp = q.as_ptr();
    let xp = x.as_ptr();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut i = 0usize;
    while i + 16 <= n {
        unsafe {
            let vq16 = _mm_loadu_si128(qp.add(i).cast::<__m128i>());
            let vq_hi = _mm_bsrli_si128::<8>(vq16);
            let vqf0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(vq16));
            let vqf1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(vq_hi));
            let vx0 = _mm256_loadu_ps(xp.add(i));
            let vx1 = _mm256_loadu_ps(xp.add(i + 8));
            acc0 = _mm256_fmadd_ps(vqf0, vx0, acc0);
            acc1 = _mm256_fmadd_ps(vqf1, vx1, acc1);
        }
        i += 16;
    }
    while i + 8 <= n {
        unsafe {
            let vq8 = _mm_loadl_epi64(qp.add(i).cast::<__m128i>());
            let vqf = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(vq8));
            let vx = _mm256_loadu_ps(xp.add(i));
            acc0 = _mm256_fmadd_ps(vqf, vx, acc0);
        }
        i += 8;
    }
    let mut total = unsafe { hsum_ps_avx2(_mm256_add_ps(acc0, acc1)) };
    while i < n {
        total += f32::from(q[i]) * x[i];
        i += 1;
    }
    total
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn dot_i8_f32_neon(q: &[i8], x: &[f32]) -> f32 {
    use std::arch::aarch64::*;
    let n = q.len().min(x.len());
    let qp = q.as_ptr();
    let xp = x.as_ptr();
    let mut acc0 = vdupq_n_f32(0.0);
    let mut acc1 = vdupq_n_f32(0.0);
    let mut i = 0usize;
    while i + 8 <= n {
        unsafe {
            let vq8 = vld1_s8(qp.add(i));
            let vq16 = vmovl_s8(vq8);
            let vqf0 = vcvtq_f32_s32(vmovl_s16(vget_low_s16(vq16)));
            let vqf1 = vcvtq_f32_s32(vmovl_s16(vget_high_s16(vq16)));
            let vx0 = vld1q_f32(xp.add(i));
            let vx1 = vld1q_f32(xp.add(i + 4));
            acc0 = vfmaq_f32(acc0, vqf0, vx0);
            acc1 = vfmaq_f32(acc1, vqf1, vx1);
        }
        i += 8;
    }
    let mut total = vaddvq_f32(vaddq_f32(acc0, acc1));
    while i < n {
        total += f32::from(q[i]) * x[i];
        i += 1;
    }
    total
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_i8_i8_avx2(a: &[i8], b: &[i8]) -> i32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len());
    let ap = a.as_ptr();
    let bp = b.as_ptr();
    let mut acc = _mm256_setzero_si256();
    let mut i = 0usize;
    while i + 16 <= n {
        unsafe {
            let va8 = _mm_loadu_si128(ap.add(i).cast::<__m128i>());
            let vb8 = _mm_loadu_si128(bp.add(i).cast::<__m128i>());
            let va16 = _mm256_cvtepi8_epi16(va8);
            let vb16 = _mm256_cvtepi8_epi16(vb8);
            let prod = _mm256_madd_epi16(va16, vb16);
            acc = _mm256_add_epi32(acc, prod);
        }
        i += 16;
    }
    let mut buf = [0i32; 8];
    unsafe {
        _mm256_storeu_si256(buf.as_mut_ptr().cast::<__m256i>(), acc);
    }
    let mut total: i32 = buf.iter().sum();
    while i < n {
        total += i32::from(a[i]) * i32::from(b[i]);
        i += 1;
    }
    total
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn dot_i8_i8_neon(a: &[i8], b: &[i8]) -> i32 {
    use std::arch::aarch64::*;
    let n = a.len().min(b.len());
    let ap = a.as_ptr();
    let bp = b.as_ptr();
    let mut acc = vdupq_n_s32(0);
    let mut i = 0usize;
    while i + 16 <= n {
        unsafe {
            let va = vld1q_s8(ap.add(i));
            let vb = vld1q_s8(bp.add(i));
            let p_lo = vmull_s8(vget_low_s8(va), vget_low_s8(vb));
            let p_hi = vmull_s8(vget_high_s8(va), vget_high_s8(vb));
            acc = vaddq_s32(acc, vpaddlq_s16(p_lo));
            acc = vaddq_s32(acc, vpaddlq_s16(p_hi));
        }
        i += 16;
    }
    let mut total = vaddvq_s32(acc);
    while i < n {
        total += i32::from(a[i]) * i32::from(b[i]);
        i += 1;
    }
    total
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn axpy_f32_avx2(dst: &mut [f32], scale: f32, src: &[f32]) {
    use std::arch::x86_64::*;
    let n = dst.len().min(src.len());
    let vs = _mm256_set1_ps(scale);
    let dp = dst.as_mut_ptr();
    let sp = src.as_ptr();
    let mut i = 0usize;
    while i + 16 <= n {
        unsafe {
            let vd0 = _mm256_loadu_ps(dp.add(i));
            let vx0 = _mm256_loadu_ps(sp.add(i));
            let vd1 = _mm256_loadu_ps(dp.add(i + 8));
            let vx1 = _mm256_loadu_ps(sp.add(i + 8));
            _mm256_storeu_ps(dp.add(i), _mm256_fmadd_ps(vx0, vs, vd0));
            _mm256_storeu_ps(dp.add(i + 8), _mm256_fmadd_ps(vx1, vs, vd1));
        }
        i += 16;
    }
    while i + 8 <= n {
        unsafe {
            let vd = _mm256_loadu_ps(dp.add(i));
            let vx = _mm256_loadu_ps(sp.add(i));
            _mm256_storeu_ps(dp.add(i), _mm256_fmadd_ps(vx, vs, vd));
        }
        i += 8;
    }
    while i < n {
        dst[i] += scale * src[i];
        i += 1;
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn axpy_f32_neon(dst: &mut [f32], scale: f32, src: &[f32]) {
    use std::arch::aarch64::*;
    let n = dst.len().min(src.len());
    let vs = vdupq_n_f32(scale);
    let dp = dst.as_mut_ptr();
    let sp = src.as_ptr();
    let mut i = 0usize;
    while i + 8 <= n {
        unsafe {
            let vd0 = vld1q_f32(dp.add(i));
            let vx0 = vld1q_f32(sp.add(i));
            let vd1 = vld1q_f32(dp.add(i + 4));
            let vx1 = vld1q_f32(sp.add(i + 4));
            vst1q_f32(dp.add(i), vfmaq_f32(vd0, vx0, vs));
            vst1q_f32(dp.add(i + 4), vfmaq_f32(vd1, vx1, vs));
        }
        i += 8;
    }
    while i + 4 <= n {
        unsafe {
            let vd = vld1q_f32(dp.add(i));
            let vx = vld1q_f32(sp.add(i));
            vst1q_f32(dp.add(i), vfmaq_f32(vd, vx, vs));
        }
        i += 4;
    }
    while i < n {
        dst[i] += scale * src[i];
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn scale_i8_add_f32_avx2(dst: &mut [f32], q: &[i8], scale: f32, bias: &[f32]) {
    use std::arch::x86_64::*;
    let n = dst.len().min(q.len()).min(bias.len());
    let vs = _mm256_set1_ps(scale);
    let dp = dst.as_mut_ptr();
    let qp = q.as_ptr();
    let bp = bias.as_ptr();
    let mut i = 0usize;
    while i + 8 <= n {
        unsafe {
            let vq8 = _mm_loadl_epi64(qp.add(i).cast::<__m128i>());
            let vqf = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(vq8));
            let vb = _mm256_loadu_ps(bp.add(i));
            _mm256_storeu_ps(dp.add(i), _mm256_fmadd_ps(vqf, vs, vb));
        }
        i += 8;
    }
    while i < n {
        dst[i] = f32::from(q[i]) * scale + bias[i];
        i += 1;
    }
}

/// Portable scalar INT8-F32 dot product.
#[inline]
pub fn dot_i8_f32_scalar(q: &[i8], x: &[f32]) -> f32 {
    let n = q.len().min(x.len());
    let chunks = n / 8;
    let mut s0 = 0.0_f32;
    let mut s1 = 0.0_f32;
    let mut s2 = 0.0_f32;
    let mut s3 = 0.0_f32;
    let mut s4 = 0.0_f32;
    let mut s5 = 0.0_f32;
    let mut s6 = 0.0_f32;
    let mut s7 = 0.0_f32;
    for c in 0..chunks {
        let i = c * 8;
        s0 += f32::from(q[i]) * x[i];
        s1 += f32::from(q[i + 1]) * x[i + 1];
        s2 += f32::from(q[i + 2]) * x[i + 2];
        s3 += f32::from(q[i + 3]) * x[i + 3];
        s4 += f32::from(q[i + 4]) * x[i + 4];
        s5 += f32::from(q[i + 5]) * x[i + 5];
        s6 += f32::from(q[i + 6]) * x[i + 6];
        s7 += f32::from(q[i + 7]) * x[i + 7];
    }
    let mut acc = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    for (&qi, &xi) in q[chunks * 8..n].iter().zip(x[chunks * 8..n].iter()) {
        acc += f32::from(qi) * xi;
    }
    acc
}

/// Portable scalar F32-F32 dot product.
#[inline]
pub fn dot_f32_scalar(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let chunks = n / 8;
    let mut s0 = 0.0_f32;
    let mut s1 = 0.0_f32;
    let mut s2 = 0.0_f32;
    let mut s3 = 0.0_f32;
    let mut s4 = 0.0_f32;
    let mut s5 = 0.0_f32;
    let mut s6 = 0.0_f32;
    let mut s7 = 0.0_f32;
    for c in 0..chunks {
        let i = c * 8;
        s0 += a[i] * b[i];
        s1 += a[i + 1] * b[i + 1];
        s2 += a[i + 2] * b[i + 2];
        s3 += a[i + 3] * b[i + 3];
        s4 += a[i + 4] * b[i + 4];
        s5 += a[i + 5] * b[i + 5];
        s6 += a[i + 6] * b[i + 6];
        s7 += a[i + 7] * b[i + 7];
    }
    let mut acc = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    for (&ai, &bi) in a[chunks * 8..n].iter().zip(b[chunks * 8..n].iter()) {
        acc += ai * bi;
    }
    acc
}

/// Portable scalar INT8-INT8 dot product returning exact `i32` sum.
#[inline]
pub fn dot_i8_i8_scalar(a: &[i8], b: &[i8]) -> i32 {
    let n = a.len().min(b.len());
    a[..n]
        .iter()
        .zip(b[..n].iter())
        .map(|(&x, &y)| i32::from(x) * i32::from(y))
        .sum()
}

/// Portable scalar `dst[i] += scale * src[i]`.
#[inline]
pub fn axpy_f32_scalar(dst: &mut [f32], scale: f32, src: &[f32]) {
    let n = dst.len().min(src.len());
    for (d, &s) in dst[..n].iter_mut().zip(src[..n].iter()) {
        *d += scale * s;
    }
}

/// Portable scalar `dst[i] = f32::from(q[i]) * scale + bias[i]`.
#[inline]
pub fn scale_i8_add_f32_scalar(dst: &mut [f32], q: &[i8], scale: f32, bias: &[f32]) {
    let n = dst.len().min(q.len()).min(bias.len());
    for i in 0..n {
        dst[i] = f32::from(q[i]) * scale + bias[i];
    }
}

#[inline]
pub fn dot_i8_f32(q: &[i8], x: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            return unsafe { dot_i8_f32_avx2(q, x) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if has_neon() {
            return unsafe { dot_i8_f32_neon(q, x) };
        }
    }
    dot_i8_f32_scalar(q, x)
}

#[inline]
pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            return unsafe { dot_f32_avx2(a, b) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if has_neon() {
            return unsafe { dot_f32_neon(a, b) };
        }
    }
    dot_f32_scalar(a, b)
}

#[inline]
pub fn dot_i8_i8(a: &[i8], b: &[i8]) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            return unsafe { dot_i8_i8_avx2(a, b) };
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if has_neon() {
            return unsafe { dot_i8_i8_neon(a, b) };
        }
    }
    dot_i8_i8_scalar(a, b)
}

#[inline]
pub fn axpy_f32(dst: &mut [f32], scale: f32, src: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { axpy_f32_avx2(dst, scale, src) };
            return;
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if has_neon() {
            unsafe { axpy_f32_neon(dst, scale, src) };
            return;
        }
    }
    axpy_f32_scalar(dst, scale, src);
}

#[inline]
pub fn scale_i8_add_f32(dst: &mut [f32], q: &[i8], scale: f32, bias: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { scale_i8_add_f32_avx2(dst, q, scale, bias) };
            return;
        }
    }
    scale_i8_add_f32_scalar(dst, q, scale, bias);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn matvec_f32_add_avx2(
    w: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let wp = w.as_ptr();
    let xp = x.as_ptr();
    let mut r = 0usize;
    while r + 4 <= rows {
        let row0 = unsafe { wp.add(r * cols) };
        let row1 = unsafe { wp.add((r + 1) * cols) };
        let row2 = unsafe { wp.add((r + 2) * cols) };
        let row3 = unsafe { wp.add((r + 3) * cols) };
        let mut a0 = _mm256_setzero_ps();
        let mut a1 = _mm256_setzero_ps();
        let mut a2 = _mm256_setzero_ps();
        let mut a3 = _mm256_setzero_ps();
        let mut k = 0usize;
        while k + 8 <= cols {
            unsafe {
                let vx = _mm256_loadu_ps(xp.add(k));
                a0 = _mm256_fmadd_ps(_mm256_loadu_ps(row0.add(k)), vx, a0);
                a1 = _mm256_fmadd_ps(_mm256_loadu_ps(row1.add(k)), vx, a1);
                a2 = _mm256_fmadd_ps(_mm256_loadu_ps(row2.add(k)), vx, a2);
                a3 = _mm256_fmadd_ps(_mm256_loadu_ps(row3.add(k)), vx, a3);
            }
            k += 8;
        }
        let mut s0 = unsafe { hsum_ps_avx2(a0) };
        let mut s1 = unsafe { hsum_ps_avx2(a1) };
        let mut s2 = unsafe { hsum_ps_avx2(a2) };
        let mut s3 = unsafe { hsum_ps_avx2(a3) };
        while k < cols {
            let xv = x[k];
            unsafe {
                s0 += *row0.add(k) * xv;
                s1 += *row1.add(k) * xv;
                s2 += *row2.add(k) * xv;
                s3 += *row3.add(k) * xv;
            }
            k += 1;
        }
        if let Some(b) = bias {
            s0 += b[r];
            s1 += b[r + 1];
            s2 += b[r + 2];
            s3 += b[r + 3];
        }
        out[r] = s0;
        out[r + 1] = s1;
        out[r + 2] = s2;
        out[r + 3] = s3;
        r += 4;
    }
    while r < rows {
        let row = &w[r * cols..(r + 1) * cols];
        out[r] = unsafe { dot_f32_avx2(row, x) } + bias.map_or(0.0, |b| b[r]);
        r += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn matvec_i8_f32_add_avx2(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let qp = q.as_ptr();
    let xp = x.as_ptr();
    let mut r = 0usize;
    while r + 4 <= rows {
        let row0 = unsafe { qp.add(r * cols) };
        let row1 = unsafe { qp.add((r + 1) * cols) };
        let row2 = unsafe { qp.add((r + 2) * cols) };
        let row3 = unsafe { qp.add((r + 3) * cols) };
        let mut a0 = _mm256_setzero_ps();
        let mut a1 = _mm256_setzero_ps();
        let mut a2 = _mm256_setzero_ps();
        let mut a3 = _mm256_setzero_ps();
        let mut k = 0usize;
        while k + 16 <= cols {
            unsafe {
                let vx_a = _mm256_loadu_ps(xp.add(k));
                let vx_b = _mm256_loadu_ps(xp.add(k + 8));
                let q0 = _mm_loadu_si128(row0.add(k).cast::<__m128i>());
                a0 = _mm256_fmadd_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q0)), vx_a, a0);
                a0 = _mm256_fmadd_ps(
                    _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q0))),
                    vx_b,
                    a0,
                );
                let q1 = _mm_loadu_si128(row1.add(k).cast::<__m128i>());
                a1 = _mm256_fmadd_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q1)), vx_a, a1);
                a1 = _mm256_fmadd_ps(
                    _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q1))),
                    vx_b,
                    a1,
                );
                let q2 = _mm_loadu_si128(row2.add(k).cast::<__m128i>());
                a2 = _mm256_fmadd_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q2)), vx_a, a2);
                a2 = _mm256_fmadd_ps(
                    _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q2))),
                    vx_b,
                    a2,
                );
                let q3 = _mm_loadu_si128(row3.add(k).cast::<__m128i>());
                a3 = _mm256_fmadd_ps(_mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q3)), vx_a, a3);
                a3 = _mm256_fmadd_ps(
                    _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q3))),
                    vx_b,
                    a3,
                );
            }
            k += 16;
        }
        while k + 8 <= cols {
            unsafe {
                let vx = _mm256_loadu_ps(xp.add(k));
                let w0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                    row0.add(k).cast::<__m128i>(),
                )));
                let w1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                    row1.add(k).cast::<__m128i>(),
                )));
                let w2 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                    row2.add(k).cast::<__m128i>(),
                )));
                let w3 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                    row3.add(k).cast::<__m128i>(),
                )));
                a0 = _mm256_fmadd_ps(w0, vx, a0);
                a1 = _mm256_fmadd_ps(w1, vx, a1);
                a2 = _mm256_fmadd_ps(w2, vx, a2);
                a3 = _mm256_fmadd_ps(w3, vx, a3);
            }
            k += 8;
        }
        let mut s0 = unsafe { hsum_ps_avx2(a0) };
        let mut s1 = unsafe { hsum_ps_avx2(a1) };
        let mut s2 = unsafe { hsum_ps_avx2(a2) };
        let mut s3 = unsafe { hsum_ps_avx2(a3) };
        while k < cols {
            let xv = x[k];
            unsafe {
                s0 += f32::from(*row0.add(k)) * xv;
                s1 += f32::from(*row1.add(k)) * xv;
                s2 += f32::from(*row2.add(k)) * xv;
                s3 += f32::from(*row3.add(k)) * xv;
            }
            k += 1;
        }
        let (b0, b1, b2, b3) = match bias {
            Some(b) => (b[r], b[r + 1], b[r + 2], b[r + 3]),
            None => (0.0, 0.0, 0.0, 0.0),
        };
        let (sc0, sc1, sc2, sc3) = (scales[r], scales[r + 1], scales[r + 2], scales[r + 3]);
        out[r] = if sc0 == 0.0 { 0.0 } else { s0 * sc0 } + b0;
        out[r + 1] = if sc1 == 0.0 { 0.0 } else { s1 * sc1 } + b1;
        out[r + 2] = if sc2 == 0.0 { 0.0 } else { s2 * sc2 } + b2;
        out[r + 3] = if sc3 == 0.0 { 0.0 } else { s3 * sc3 } + b3;
        r += 4;
    }
    while r < rows {
        let s = scales[r];
        let b_val = bias.map_or(0.0, |b| b[r]);
        out[r] = if s == 0.0 {
            b_val
        } else {
            (unsafe { dot_i8_f32_avx2(&q[r * cols..(r + 1) * cols], x) }) * s + b_val
        };
        r += 1;
    }
}

/// Scalar `out = W * x + bias`.
#[inline]
pub fn matvec_f32_add_scalar(
    w: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    debug_assert_eq!(w.len(), rows * cols);
    debug_assert_eq!(x.len(), cols);
    debug_assert_eq!(out.len(), rows);
    for (r, dst) in out.iter_mut().enumerate() {
        let row = &w[r * cols..(r + 1) * cols];
        *dst = dot_f32_scalar(row, x) + bias.map_or(0.0, |b| b[r]);
    }
}

/// Scalar `out = diag(scales) * Q * x + bias` with exact zero-scale skip.
#[inline]
pub fn matvec_i8_f32_add_scalar(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    debug_assert_eq!(q.len(), rows * cols);
    debug_assert_eq!(scales.len(), rows);
    debug_assert_eq!(x.len(), cols);
    debug_assert_eq!(out.len(), rows);
    for (r, dst) in out.iter_mut().enumerate() {
        let s = scales[r];
        let b_val = bias.map_or(0.0, |b| b[r]);
        *dst = if s == 0.0 {
            b_val
        } else {
            dot_i8_f32_scalar(&q[r * cols..(r + 1) * cols], x) * s + b_val
        };
    }
}

/// Cache-friendly 4-row tiled `out = W * x + bias`.
#[inline]
pub fn matvec_f32_add(
    w: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    debug_assert_eq!(w.len(), rows * cols);
    debug_assert_eq!(x.len(), cols);
    debug_assert_eq!(out.len(), rows);
    if rows == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { matvec_f32_add_avx2(w, rows, cols, x, bias, out) };
            return;
        }
    }
    for (r, dst) in out.iter_mut().enumerate() {
        let row = &w[r * cols..(r + 1) * cols];
        *dst = dot_f32(row, x) + bias.map_or(0.0, |b| b[r]);
    }
}

/// Cache-friendly 4-row tiled `out = diag(scales) * Q * x + bias` with zero-scale row skip.
#[inline]
pub fn matvec_i8_f32_add(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x: &[f32],
    bias: Option<&[f32]>,
    out: &mut [f32],
) {
    debug_assert_eq!(q.len(), rows * cols);
    debug_assert_eq!(scales.len(), rows);
    debug_assert_eq!(x.len(), cols);
    debug_assert_eq!(out.len(), rows);
    if rows == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { matvec_i8_f32_add_avx2(q, scales, rows, cols, x, bias, out) };
            return;
        }
    }
    for (r, dst) in out.iter_mut().enumerate() {
        let s = scales[r];
        let b_val = bias.map_or(0.0, |b| b[r]);
        *dst = if s == 0.0 {
            b_val
        } else {
            dot_i8_f32(&q[r * cols..(r + 1) * cols], x) * s + b_val
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn matmul_f32_seq_add_avx2(
    w: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    use std::arch::x86_64::*;
    let wp = w.as_ptr();
    let xp = x_seq.as_ptr();
    let mut t = 0usize;
    while t + 3 <= seq_len {
        let xt0 = unsafe { xp.add(t * cols) };
        let xt1 = unsafe { xp.add((t + 1) * cols) };
        let xt2 = unsafe { xp.add((t + 2) * cols) };
        let out_base0 = t * rows;
        let out_base1 = (t + 1) * rows;
        let out_base2 = (t + 2) * rows;

        let mut r = 0usize;
        while r + 4 <= rows {
            let wr0 = unsafe { wp.add(r * cols) };
            let wr1 = unsafe { wp.add((r + 1) * cols) };
            let wr2 = unsafe { wp.add((r + 2) * cols) };
            let wr3 = unsafe { wp.add((r + 3) * cols) };

            let mut a00 = _mm256_setzero_ps();
            let mut a01 = _mm256_setzero_ps();
            let mut a02 = _mm256_setzero_ps();
            let mut a10 = _mm256_setzero_ps();
            let mut a11 = _mm256_setzero_ps();
            let mut a12 = _mm256_setzero_ps();
            let mut a20 = _mm256_setzero_ps();
            let mut a21 = _mm256_setzero_ps();
            let mut a22 = _mm256_setzero_ps();
            let mut a30 = _mm256_setzero_ps();
            let mut a31 = _mm256_setzero_ps();
            let mut a32 = _mm256_setzero_ps();

            let mut k = 0usize;
            while k + 8 <= cols {
                unsafe {
                    let vx0 = _mm256_loadu_ps(xt0.add(k));
                    let vx1 = _mm256_loadu_ps(xt1.add(k));
                    let vx2 = _mm256_loadu_ps(xt2.add(k));

                    let vw0 = _mm256_loadu_ps(wr0.add(k));
                    a00 = _mm256_fmadd_ps(vw0, vx0, a00);
                    a01 = _mm256_fmadd_ps(vw0, vx1, a01);
                    a02 = _mm256_fmadd_ps(vw0, vx2, a02);

                    let vw1 = _mm256_loadu_ps(wr1.add(k));
                    a10 = _mm256_fmadd_ps(vw1, vx0, a10);
                    a11 = _mm256_fmadd_ps(vw1, vx1, a11);
                    a12 = _mm256_fmadd_ps(vw1, vx2, a12);

                    let vw2 = _mm256_loadu_ps(wr2.add(k));
                    a20 = _mm256_fmadd_ps(vw2, vx0, a20);
                    a21 = _mm256_fmadd_ps(vw2, vx1, a21);
                    a22 = _mm256_fmadd_ps(vw2, vx2, a22);

                    let vw3 = _mm256_loadu_ps(wr3.add(k));
                    a30 = _mm256_fmadd_ps(vw3, vx0, a30);
                    a31 = _mm256_fmadd_ps(vw3, vx1, a31);
                    a32 = _mm256_fmadd_ps(vw3, vx2, a32);
                }
                k += 8;
            }

            let mut s00 = unsafe { hsum_ps_avx2(a00) };
            let mut s01 = unsafe { hsum_ps_avx2(a01) };
            let mut s02 = unsafe { hsum_ps_avx2(a02) };
            let mut s10 = unsafe { hsum_ps_avx2(a10) };
            let mut s11 = unsafe { hsum_ps_avx2(a11) };
            let mut s12 = unsafe { hsum_ps_avx2(a12) };
            let mut s20 = unsafe { hsum_ps_avx2(a20) };
            let mut s21 = unsafe { hsum_ps_avx2(a21) };
            let mut s22 = unsafe { hsum_ps_avx2(a22) };
            let mut s30 = unsafe { hsum_ps_avx2(a30) };
            let mut s31 = unsafe { hsum_ps_avx2(a31) };
            let mut s32 = unsafe { hsum_ps_avx2(a32) };

            while k < cols {
                unsafe {
                    let x0 = *xt0.add(k);
                    let x1 = *xt1.add(k);
                    let x2 = *xt2.add(k);
                    let w0 = *wr0.add(k);
                    let w1 = *wr1.add(k);
                    let w2 = *wr2.add(k);
                    let w3 = *wr3.add(k);
                    s00 += w0 * x0;
                    s01 += w0 * x1;
                    s02 += w0 * x2;
                    s10 += w1 * x0;
                    s11 += w1 * x1;
                    s12 += w1 * x2;
                    s20 += w2 * x0;
                    s21 += w2 * x1;
                    s22 += w2 * x2;
                    s30 += w3 * x0;
                    s31 += w3 * x1;
                    s32 += w3 * x2;
                }
                k += 1;
            }

            let (b0, b1, b2, b3) = match bias {
                Some(b) => (b[r], b[r + 1], b[r + 2], b[r + 3]),
                None => (0.0, 0.0, 0.0, 0.0),
            };
            out_seq[out_base0 + r] = s00 + b0;
            out_seq[out_base1 + r] = s01 + b0;
            out_seq[out_base2 + r] = s02 + b0;
            out_seq[out_base0 + r + 1] = s10 + b1;
            out_seq[out_base1 + r + 1] = s11 + b1;
            out_seq[out_base2 + r + 1] = s12 + b1;
            out_seq[out_base0 + r + 2] = s20 + b2;
            out_seq[out_base1 + r + 2] = s21 + b2;
            out_seq[out_base2 + r + 2] = s22 + b2;
            out_seq[out_base0 + r + 3] = s30 + b3;
            out_seq[out_base1 + r + 3] = s31 + b3;
            out_seq[out_base2 + r + 3] = s32 + b3;
            r += 4;
        }
        while r < rows {
            let row = &w[r * cols..(r + 1) * cols];
            let b_val = bias.map_or(0.0, |bv| bv[r]);
            out_seq[out_base0 + r] =
                unsafe { dot_f32_avx2(row, &x_seq[t * cols..(t + 1) * cols]) } + b_val;
            out_seq[out_base1 + r] =
                unsafe { dot_f32_avx2(row, &x_seq[(t + 1) * cols..(t + 2) * cols]) } + b_val;
            out_seq[out_base2 + r] =
                unsafe { dot_f32_avx2(row, &x_seq[(t + 2) * cols..(t + 3) * cols]) } + b_val;
            r += 1;
        }
        t += 3;
    }
    while t < seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let out_t = &mut out_seq[t * rows..(t + 1) * rows];
        unsafe { matvec_f32_add_avx2(w, rows, cols, xt, bias, out_t) };
        t += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn matmul_i8_f32_seq_add_avx2(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    use std::arch::x86_64::*;
    let qp = q.as_ptr();
    let xp = x_seq.as_ptr();
    let mut t = 0usize;
    // 2x2 register-blocked micro-kernel: 4 accumulators + 2 X + 2 W = 8 YMM registers (zero spill).
    while t + 2 <= seq_len {
        let xt0 = unsafe { xp.add(t * cols) };
        let xt1 = unsafe { xp.add((t + 1) * cols) };
        let out_base0 = t * rows;
        let out_base1 = (t + 1) * rows;

        let mut r = 0usize;
        while r + 2 <= rows {
            let (sc0, sc1) = (scales[r], scales[r + 1]);
            if sc0 == 0.0 && sc1 == 0.0 {
                let (b0, b1) = match bias {
                    Some(b) => (b[r], b[r + 1]),
                    None => (0.0, 0.0),
                };
                out_seq[out_base0 + r] = b0;
                out_seq[out_base1 + r] = b0;
                out_seq[out_base0 + r + 1] = b1;
                out_seq[out_base1 + r + 1] = b1;
                r += 2;
                continue;
            }
            let wr0 = unsafe { qp.add(r * cols) };
            let wr1 = unsafe { qp.add((r + 1) * cols) };

            let mut a00 = _mm256_setzero_ps();
            let mut a01 = _mm256_setzero_ps();
            let mut a10 = _mm256_setzero_ps();
            let mut a11 = _mm256_setzero_ps();

            let mut k = 0usize;
            while k + 16 <= cols {
                unsafe {
                    let vx0_a = _mm256_loadu_ps(xt0.add(k));
                    let vx1_a = _mm256_loadu_ps(xt1.add(k));
                    let vx0_b = _mm256_loadu_ps(xt0.add(k + 8));
                    let vx1_b = _mm256_loadu_ps(xt1.add(k + 8));

                    let q0 = _mm_loadu_si128(wr0.add(k).cast::<__m128i>());
                    let w0a = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q0));
                    let w0b = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q0)));
                    a00 = _mm256_fmadd_ps(w0a, vx0_a, a00);
                    a01 = _mm256_fmadd_ps(w0a, vx1_a, a01);
                    a00 = _mm256_fmadd_ps(w0b, vx0_b, a00);
                    a01 = _mm256_fmadd_ps(w0b, vx1_b, a01);

                    let q1 = _mm_loadu_si128(wr1.add(k).cast::<__m128i>());
                    let w1a = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(q1));
                    let w1b = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128::<8>(q1)));
                    a10 = _mm256_fmadd_ps(w1a, vx0_a, a10);
                    a11 = _mm256_fmadd_ps(w1a, vx1_a, a11);
                    a10 = _mm256_fmadd_ps(w1b, vx0_b, a10);
                    a11 = _mm256_fmadd_ps(w1b, vx1_b, a11);
                }
                k += 16;
            }
            while k + 8 <= cols {
                unsafe {
                    let vx0 = _mm256_loadu_ps(xt0.add(k));
                    let vx1 = _mm256_loadu_ps(xt1.add(k));

                    let vw0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                        wr0.add(k).cast::<__m128i>(),
                    )));
                    a00 = _mm256_fmadd_ps(vw0, vx0, a00);
                    a01 = _mm256_fmadd_ps(vw0, vx1, a01);

                    let vw1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                        wr1.add(k).cast::<__m128i>(),
                    )));
                    a10 = _mm256_fmadd_ps(vw1, vx0, a10);
                    a11 = _mm256_fmadd_ps(vw1, vx1, a11);
                }
                k += 8;
            }

            let mut s00 = unsafe { hsum_ps_avx2(a00) };
            let mut s01 = unsafe { hsum_ps_avx2(a01) };
            let mut s10 = unsafe { hsum_ps_avx2(a10) };
            let mut s11 = unsafe { hsum_ps_avx2(a11) };

            while k < cols {
                unsafe {
                    let x0 = *xt0.add(k);
                    let x1 = *xt1.add(k);
                    let w0 = f32::from(*wr0.add(k));
                    let w1 = f32::from(*wr1.add(k));
                    s00 += w0 * x0;
                    s01 += w0 * x1;
                    s10 += w1 * x0;
                    s11 += w1 * x1;
                }
                k += 1;
            }

            let (b0, b1) = match bias {
                Some(b) => (b[r], b[r + 1]),
                None => (0.0, 0.0),
            };
            out_seq[out_base0 + r] = if sc0 == 0.0 { 0.0 } else { s00 * sc0 } + b0;
            out_seq[out_base1 + r] = if sc0 == 0.0 { 0.0 } else { s01 * sc0 } + b0;
            out_seq[out_base0 + r + 1] = if sc1 == 0.0 { 0.0 } else { s10 * sc1 } + b1;
            out_seq[out_base1 + r + 1] = if sc1 == 0.0 { 0.0 } else { s11 * sc1 } + b1;
            r += 2;
        }
        while r < rows {
            let s = scales[r];
            let b_val = bias.map_or(0.0, |b| b[r]);
            if s == 0.0 {
                out_seq[out_base0 + r] = b_val;
                out_seq[out_base1 + r] = b_val;
            } else {
                let row = &q[r * cols..(r + 1) * cols];
                out_seq[out_base0 + r] =
                    (unsafe { dot_i8_f32_avx2(row, &x_seq[t * cols..(t + 1) * cols]) }) * s + b_val;
                out_seq[out_base1 + r] =
                    (unsafe { dot_i8_f32_avx2(row, &x_seq[(t + 1) * cols..(t + 2) * cols]) }) * s
                        + b_val;
            }
            r += 1;
        }
        t += 2;
    }
    while t < seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let out_t = &mut out_seq[t * rows..(t + 1) * rows];
        unsafe { matvec_i8_f32_add_avx2(q, scales, rows, cols, xt, bias, out_t) };
        t += 1;
    }
}

/// Four-token tile reuses each converted row across four independent inputs.
/// The two-row grouping and per-lane accumulation order match the old 2x2
/// kernel. Odd rows and the remaining 0..3 tokens retain its exact path.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn matmul_i8_f32_seq_add_2x4_avx2(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    use std::arch::x86_64::*;
    let mut t = 0;
    while t + 4 <= seq_len {
        let x0 = unsafe { x_seq.as_ptr().add(t * cols) };
        let x1 = unsafe { x_seq.as_ptr().add((t + 1) * cols) };
        let x2 = unsafe { x_seq.as_ptr().add((t + 2) * cols) };
        let x3 = unsafe { x_seq.as_ptr().add((t + 3) * cols) };
        let mut r = 0;
        while r + 2 <= rows {
            let (sc0, sc1) = (scales[r], scales[r + 1]);
            let (b0, b1) = bias.map_or((0.0, 0.0), |b| (b[r], b[r + 1]));
            if sc0 == 0.0 && sc1 == 0.0 {
                for j in 0..4 {
                    out_seq[(t + j) * rows + r] = b0;
                    out_seq[(t + j) * rows + r + 1] = b1;
                }
                r += 2;
                continue;
            }
            let w0 = unsafe { q.as_ptr().add(r * cols) };
            let w1 = unsafe { q.as_ptr().add((r + 1) * cols) };
            let mut a00 = _mm256_setzero_ps();
            let mut a01 = _mm256_setzero_ps();
            let mut a02 = _mm256_setzero_ps();
            let mut a03 = _mm256_setzero_ps();
            let mut a10 = _mm256_setzero_ps();
            let mut a11 = _mm256_setzero_ps();
            let mut a12 = _mm256_setzero_ps();
            let mut a13 = _mm256_setzero_ps();
            let mut k = 0;
            while k + 8 <= cols {
                unsafe {
                    let v0 = _mm256_loadu_ps(x0.add(k));
                    let v1 = _mm256_loadu_ps(x1.add(k));
                    let v2 = _mm256_loadu_ps(x2.add(k));
                    let v3 = _mm256_loadu_ps(x3.add(k));
                    let w = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                        w0.add(k).cast::<__m128i>(),
                    )));
                    a00 = _mm256_fmadd_ps(w, v0, a00);
                    a01 = _mm256_fmadd_ps(w, v1, a01);
                    a02 = _mm256_fmadd_ps(w, v2, a02);
                    a03 = _mm256_fmadd_ps(w, v3, a03);
                    let w = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                        w1.add(k).cast::<__m128i>(),
                    )));
                    a10 = _mm256_fmadd_ps(w, v0, a10);
                    a11 = _mm256_fmadd_ps(w, v1, a11);
                    a12 = _mm256_fmadd_ps(w, v2, a12);
                    a13 = _mm256_fmadd_ps(w, v3, a13);
                }
                k += 8;
            }
            let mut s00 = unsafe { hsum_ps_avx2(a00) };
            let mut s01 = unsafe { hsum_ps_avx2(a01) };
            let mut s02 = unsafe { hsum_ps_avx2(a02) };
            let mut s03 = unsafe { hsum_ps_avx2(a03) };
            let mut s10 = unsafe { hsum_ps_avx2(a10) };
            let mut s11 = unsafe { hsum_ps_avx2(a11) };
            let mut s12 = unsafe { hsum_ps_avx2(a12) };
            let mut s13 = unsafe { hsum_ps_avx2(a13) };
            while k < cols {
                unsafe {
                    let w0 = f32::from(*w0.add(k));
                    let w1 = f32::from(*w1.add(k));
                    let x = *x0.add(k);
                    s00 += w0 * x;
                    s10 += w1 * x;
                    let x = *x1.add(k);
                    s01 += w0 * x;
                    s11 += w1 * x;
                    let x = *x2.add(k);
                    s02 += w0 * x;
                    s12 += w1 * x;
                    let x = *x3.add(k);
                    s03 += w0 * x;
                    s13 += w1 * x;
                }
                k += 1;
            }
            out_seq[t * rows + r] = if sc0 == 0.0 { 0.0 } else { s00 * sc0 } + b0;
            out_seq[(t + 1) * rows + r] = if sc0 == 0.0 { 0.0 } else { s01 * sc0 } + b0;
            out_seq[(t + 2) * rows + r] = if sc0 == 0.0 { 0.0 } else { s02 * sc0 } + b0;
            out_seq[(t + 3) * rows + r] = if sc0 == 0.0 { 0.0 } else { s03 * sc0 } + b0;
            out_seq[t * rows + r + 1] = if sc1 == 0.0 { 0.0 } else { s10 * sc1 } + b1;
            out_seq[(t + 1) * rows + r + 1] = if sc1 == 0.0 { 0.0 } else { s11 * sc1 } + b1;
            out_seq[(t + 2) * rows + r + 1] = if sc1 == 0.0 { 0.0 } else { s12 * sc1 } + b1;
            out_seq[(t + 3) * rows + r + 1] = if sc1 == 0.0 { 0.0 } else { s13 * sc1 } + b1;
            r += 2;
        }
        // The legacy odd-row path uses a different reduction order. Keep it.
        if r < rows {
            let s = scales[r];
            let b = bias.map_or(0.0, |bv| bv[r]);
            let row = &q[r * cols..(r + 1) * cols];
            for j in 0..4 {
                out_seq[(t + j) * rows + r] = if s == 0.0 {
                    b
                } else {
                    (unsafe { dot_i8_f32_avx2(row, &x_seq[(t + j) * cols..(t + j + 1) * cols]) })
                        * s
                        + b
                };
            }
        }
        t += 4;
    }
    if t < seq_len {
        unsafe {
            matmul_i8_f32_seq_add_avx2(
                q,
                scales,
                rows,
                cols,
                &x_seq[t * cols..],
                seq_len - t,
                bias,
                &mut out_seq[t * rows..],
            )
        };
    }
}

/// Portable scalar batched matrix-sequence multiply `out_seq[t] = W * x_seq[t] + bias`.
#[inline]
pub fn matmul_f32_seq_add_scalar(
    w: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    debug_assert_eq!(w.len(), rows * cols);
    debug_assert_eq!(x_seq.len(), seq_len * cols);
    debug_assert_eq!(out_seq.len(), seq_len * rows);
    for t in 0..seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let ot = &mut out_seq[t * rows..(t + 1) * rows];
        matvec_f32_add_scalar(w, rows, cols, xt, bias, ot);
    }
}

/// Portable scalar batched INT8 matrix-sequence multiply `out_seq[t] = diag(scales) * Q * x_seq[t] + bias`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn matmul_i8_f32_seq_add_scalar(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    debug_assert_eq!(q.len(), rows * cols);
    debug_assert_eq!(scales.len(), rows);
    debug_assert_eq!(x_seq.len(), seq_len * cols);
    debug_assert_eq!(out_seq.len(), seq_len * rows);
    for t in 0..seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let ot = &mut out_seq[t * rows..(t + 1) * rows];
        matvec_i8_f32_add_scalar(q, scales, rows, cols, xt, bias, ot);
    }
}

/// Register-blocked 4x2 batched matrix-sequence multiply `out_seq[t] = W * x_seq[t] + bias`.
#[inline]
pub fn matmul_f32_seq_add(
    w: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    debug_assert_eq!(w.len(), rows * cols);
    debug_assert_eq!(x_seq.len(), seq_len * cols);
    debug_assert_eq!(out_seq.len(), seq_len * rows);
    if rows == 0 || seq_len == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { matmul_f32_seq_add_avx2(w, rows, cols, x_seq, seq_len, bias, out_seq) };
            return;
        }
    }
    for t in 0..seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let ot = &mut out_seq[t * rows..(t + 1) * rows];
        matvec_f32_add(w, rows, cols, xt, bias, ot);
    }
}

/// Register-blocked 4x2 batched INT8 matrix-sequence multiply `out_seq[t] = diag(scales) * Q * x_seq[t] + bias`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn matmul_i8_f32_seq_add(
    q: &[i8],
    scales: &[f32],
    rows: usize,
    cols: usize,
    x_seq: &[f32],
    seq_len: usize,
    bias: Option<&[f32]>,
    out_seq: &mut [f32],
) {
    debug_assert_eq!(q.len(), rows * cols);
    debug_assert_eq!(scales.len(), rows);
    debug_assert_eq!(x_seq.len(), seq_len * cols);
    debug_assert_eq!(out_seq.len(), seq_len * rows);
    if rows == 0 || seq_len == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe {
                matmul_i8_f32_seq_add_2x4_avx2(q, scales, rows, cols, x_seq, seq_len, bias, out_seq)
            };
            return;
        }
    }
    for t in 0..seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let ot = &mut out_seq[t * rows..(t + 1) * rows];
        matvec_i8_f32_add(q, scales, rows, cols, xt, bias, ot);
    }
}

/// Portable scalar pairwise dot product `out[i * lb + j] = dot(a[i], b[j]) * scale`.
#[inline]
pub fn matmul_nt_f32_scaled_scalar(
    a: &[f32],
    la: usize,
    b: &[f32],
    lb: usize,
    dim: usize,
    scale: f32,
    out: &mut [f32],
) {
    debug_assert_eq!(a.len(), la * dim);
    debug_assert_eq!(b.len(), lb * dim);
    debug_assert_eq!(out.len(), la * lb);
    for i in 0..la {
        let va = &a[i * dim..(i + 1) * dim];
        for j in 0..lb {
            let vb = &b[j * dim..(j + 1) * dim];
            out[i * lb + j] = dot_f32_scalar(va, vb) * scale;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn matmul_nt_f32_scaled_avx2(
    a: &[f32],
    la: usize,
    b: &[f32],
    lb: usize,
    dim: usize,
    scale: f32,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;
    let ap = a.as_ptr();
    let bp = b.as_ptr();
    let mut i = 0usize;
    while i + 2 <= la {
        let a0 = unsafe { ap.add(i * dim) };
        let a1 = unsafe { ap.add((i + 1) * dim) };
        let mut j = 0usize;
        while j + 4 <= lb {
            let b0 = unsafe { bp.add(j * dim) };
            let b1 = unsafe { bp.add((j + 1) * dim) };
            let b2 = unsafe { bp.add((j + 2) * dim) };
            let b3 = unsafe { bp.add((j + 3) * dim) };
            let mut c00 = _mm256_setzero_ps();
            let mut c01 = _mm256_setzero_ps();
            let mut c02 = _mm256_setzero_ps();
            let mut c03 = _mm256_setzero_ps();
            let mut c10 = _mm256_setzero_ps();
            let mut c11 = _mm256_setzero_ps();
            let mut c12 = _mm256_setzero_ps();
            let mut c13 = _mm256_setzero_ps();
            let mut k = 0usize;
            while k + 8 <= dim {
                unsafe {
                    let va0 = _mm256_loadu_ps(a0.add(k));
                    let va1 = _mm256_loadu_ps(a1.add(k));
                    let vb0 = _mm256_loadu_ps(b0.add(k));
                    let vb1 = _mm256_loadu_ps(b1.add(k));
                    let vb2 = _mm256_loadu_ps(b2.add(k));
                    let vb3 = _mm256_loadu_ps(b3.add(k));
                    c00 = _mm256_fmadd_ps(va0, vb0, c00);
                    c01 = _mm256_fmadd_ps(va0, vb1, c01);
                    c02 = _mm256_fmadd_ps(va0, vb2, c02);
                    c03 = _mm256_fmadd_ps(va0, vb3, c03);
                    c10 = _mm256_fmadd_ps(va1, vb0, c10);
                    c11 = _mm256_fmadd_ps(va1, vb1, c11);
                    c12 = _mm256_fmadd_ps(va1, vb2, c12);
                    c13 = _mm256_fmadd_ps(va1, vb3, c13);
                }
                k += 8;
            }
            let mut s00 = unsafe { hsum_ps_avx2(c00) };
            let mut s01 = unsafe { hsum_ps_avx2(c01) };
            let mut s02 = unsafe { hsum_ps_avx2(c02) };
            let mut s03 = unsafe { hsum_ps_avx2(c03) };
            let mut s10 = unsafe { hsum_ps_avx2(c10) };
            let mut s11 = unsafe { hsum_ps_avx2(c11) };
            let mut s12 = unsafe { hsum_ps_avx2(c12) };
            let mut s13 = unsafe { hsum_ps_avx2(c13) };
            while k < dim {
                unsafe {
                    let va0 = *a0.add(k);
                    let va1 = *a1.add(k);
                    let vb0 = *b0.add(k);
                    let vb1 = *b1.add(k);
                    let vb2 = *b2.add(k);
                    let vb3 = *b3.add(k);
                    s00 += va0 * vb0;
                    s01 += va0 * vb1;
                    s02 += va0 * vb2;
                    s03 += va0 * vb3;
                    s10 += va1 * vb0;
                    s11 += va1 * vb1;
                    s12 += va1 * vb2;
                    s13 += va1 * vb3;
                }
                k += 1;
            }
            out[i * lb + j] = s00 * scale;
            out[i * lb + j + 1] = s01 * scale;
            out[i * lb + j + 2] = s02 * scale;
            out[i * lb + j + 3] = s03 * scale;
            out[(i + 1) * lb + j] = s10 * scale;
            out[(i + 1) * lb + j + 1] = s11 * scale;
            out[(i + 1) * lb + j + 2] = s12 * scale;
            out[(i + 1) * lb + j + 3] = s13 * scale;
            j += 4;
        }
        while j < lb {
            let vb = &b[j * dim..(j + 1) * dim];
            out[i * lb + j] = unsafe { dot_f32_avx2(&a[i * dim..(i + 1) * dim], vb) } * scale;
            out[(i + 1) * lb + j] =
                unsafe { dot_f32_avx2(&a[(i + 1) * dim..(i + 2) * dim], vb) } * scale;
            j += 1;
        }
        i += 2;
    }
    while i < la {
        let va = &a[i * dim..(i + 1) * dim];
        for j in 0..lb {
            out[i * lb + j] = unsafe { dot_f32_avx2(va, &b[j * dim..(j + 1) * dim]) } * scale;
        }
        i += 1;
    }
}

/// Cache-friendly 2x4 tiled pairwise similarity matrix `out[i * lb + j] = dot(a[i], b[j]) * scale`.
#[inline]
pub fn matmul_nt_f32_scaled(
    a: &[f32],
    la: usize,
    b: &[f32],
    lb: usize,
    dim: usize,
    scale: f32,
    out: &mut [f32],
) {
    debug_assert_eq!(a.len(), la * dim);
    debug_assert_eq!(b.len(), lb * dim);
    debug_assert_eq!(out.len(), la * lb);
    if la == 0 || lb == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if has_avx2_fma() {
            unsafe { matmul_nt_f32_scaled_avx2(a, la, b, lb, dim, scale, out) };
            return;
        }
    }
    for i in 0..la {
        let va = &a[i * dim..(i + 1) * dim];
        for j in 0..lb {
            let vb = &b[j * dim..(j + 1) * dim];
            out[i * lb + j] = dot_f32(va, vb) * scale;
        }
    }
}

/// Cache-friendly 4-row interleaved panel-packed INT8 weight matrix.
///
/// Groups of 4 rows (`NR = 4`) are stored in contiguous 8-column interleaved micro-panels
/// (`[r0[0..8], r1[0..8], r2[0..8], r3[0..8], ...]`) so SIMD `4x3` matmul streams weights
/// sequentially through L1 cache with zero multi-row stride misses.
#[derive(Debug, Clone)]
pub struct PackedInt8Matrix {
    pub rows: usize,
    pub cols: usize,
    pub scales: Vec<f32>,
    packed_panels: Vec<i8>,
    tail_rows: Vec<i8>,
    panel_count: usize,
    panel_stride_bytes: usize,
}

impl PackedInt8Matrix {
    /// Pack a row-major `rows x cols` INT8 matrix with per-row scales into 4-row cache-friendly panels.
    pub fn from_row_major(rows: usize, cols: usize, scales: &[f32], data: &[i8]) -> Self {
        assert_eq!(scales.len(), rows);
        assert_eq!(data.len(), rows * cols);
        let panel_count = rows / 4;
        let rem_rows = rows % 4;
        let full_chunks = cols / 8;
        let rem_cols = cols % 8;
        let panel_stride_bytes = full_chunks * 32 + rem_cols * 4;
        let mut packed_panels = vec![0i8; panel_count * panel_stride_bytes];

        for p in 0..panel_count {
            let r_base = p * 4;
            let dst = &mut packed_panels[p * panel_stride_bytes..(p + 1) * panel_stride_bytes];
            for c in 0..full_chunks {
                let k_off = c * 8;
                let p_off = c * 32;
                for ri in 0..4 {
                    let src = &data[(r_base + ri) * cols + k_off..(r_base + ri) * cols + k_off + 8];
                    dst[p_off + ri * 8..p_off + (ri + 1) * 8].copy_from_slice(src);
                }
            }
            if rem_cols > 0 {
                let k_off = full_chunks * 8;
                let p_off = full_chunks * 32;
                for ri in 0..4 {
                    let src = &data
                        [(r_base + ri) * cols + k_off..(r_base + ri) * cols + k_off + rem_cols];
                    dst[p_off + ri * rem_cols..p_off + (ri + 1) * rem_cols].copy_from_slice(src);
                }
            }
        }

        let tail_start = panel_count * 4;
        let tail_rows = if rem_rows > 0 {
            data[tail_start * cols..].to_vec()
        } else {
            Vec::new()
        };

        Self {
            rows,
            cols,
            scales: scales.to_vec(),
            packed_panels,
            tail_rows,
            panel_count,
            panel_stride_bytes,
        }
    }

    pub fn weight_bytes(&self) -> usize {
        self.packed_panels.len()
            + self.tail_rows.len()
            + self.scales.len() * std::mem::size_of::<f32>()
    }

    /// Scalar reference execution over the packed panels (used on non-SIMD targets and parity tests).
    pub fn matmul_f32_seq_add_scalar(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        assert_eq!(x_seq.len(), seq_len * self.cols);
        assert_eq!(out_seq.len(), seq_len * self.rows);
        let full_chunks = self.cols / 8;
        let rem_cols = self.cols % 8;

        for t in 0..seq_len {
            let xt = &x_seq[t * self.cols..(t + 1) * self.cols];
            let ot = &mut out_seq[t * self.rows..(t + 1) * self.rows];

            for p in 0..self.panel_count {
                let r_base = p * 4;
                let panel = &self.packed_panels
                    [p * self.panel_stride_bytes..(p + 1) * self.panel_stride_bytes];
                let mut acc = [0.0_f32; 4];
                for c in 0..full_chunks {
                    let k_off = c * 8;
                    let p_off = c * 32;
                    for ri in 0..4 {
                        acc[ri] += dot_i8_f32_scalar(
                            &panel[p_off + ri * 8..p_off + (ri + 1) * 8],
                            &xt[k_off..k_off + 8],
                        );
                    }
                }
                if rem_cols > 0 {
                    let k_off = full_chunks * 8;
                    let p_off = full_chunks * 32;
                    for ri in 0..4 {
                        acc[ri] += dot_i8_f32_scalar(
                            &panel[p_off + ri * rem_cols..p_off + (ri + 1) * rem_cols],
                            &xt[k_off..k_off + rem_cols],
                        );
                    }
                }
                for (ri, &a) in acc.iter().enumerate() {
                    let r = r_base + ri;
                    ot[r] = a * self.scales[r] + bias.map_or(0.0, |b| b[r]);
                }
            }

            let tail_base = self.panel_count * 4;
            let rem_rows = self.rows - tail_base;
            for ti in 0..rem_rows {
                let r = tail_base + ti;
                let row = &self.tail_rows[ti * self.cols..(ti + 1) * self.cols];
                ot[r] = dot_i8_f32_scalar(row, xt) * self.scales[r] + bias.map_or(0.0, |b| b[r]);
            }
        }
    }

    /// Cache-friendly SIMD packed INT8 matmul (`out_seq[t] = diag(scales) * W * x_seq[t] + bias`).
    pub fn matmul_f32_seq_add(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        assert_eq!(x_seq.len(), seq_len * self.cols);
        assert_eq!(out_seq.len(), seq_len * self.rows);
        if self.rows == 0 || seq_len == 0 {
            return;
        }
        #[cfg(target_arch = "x86_64")]
        {
            if has_avx2_fma() {
                unsafe { self.matmul_f32_seq_add_avx2(x_seq, seq_len, bias, out_seq) };
                return;
            }
        }
        self.matmul_f32_seq_add_scalar(x_seq, seq_len, bias, out_seq);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn matmul_f32_seq_add_avx2(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        use std::arch::x86_64::*;
        let full_chunks = self.cols / 8;
        let rem_cols = self.cols % 8;
        let xp = x_seq.as_ptr();
        let pp = self.packed_panels.as_ptr();
        let tail_base = self.panel_count * 4;
        let rem_rows = self.rows - tail_base;

        let mut t = 0usize;
        while t + 3 <= seq_len {
            let xt0 = unsafe { xp.add(t * self.cols) };
            let xt1 = unsafe { xp.add((t + 1) * self.cols) };
            let xt2 = unsafe { xp.add((t + 2) * self.cols) };
            let ob0 = t * self.rows;
            let ob1 = (t + 1) * self.rows;
            let ob2 = (t + 2) * self.rows;

            for p in 0..self.panel_count {
                let r = p * 4;
                let panel_ptr = unsafe { pp.add(p * self.panel_stride_bytes) };
                let mut a00 = _mm256_setzero_ps();
                let mut a01 = _mm256_setzero_ps();
                let mut a02 = _mm256_setzero_ps();
                let mut a10 = _mm256_setzero_ps();
                let mut a11 = _mm256_setzero_ps();
                let mut a12 = _mm256_setzero_ps();
                let mut a20 = _mm256_setzero_ps();
                let mut a21 = _mm256_setzero_ps();
                let mut a22 = _mm256_setzero_ps();
                let mut a30 = _mm256_setzero_ps();
                let mut a31 = _mm256_setzero_ps();
                let mut a32 = _mm256_setzero_ps();

                for c in 0..full_chunks {
                    let k_off = c * 8;
                    let p_off = c * 32;
                    unsafe {
                        let vx0 = _mm256_loadu_ps(xt0.add(k_off));
                        let vx1 = _mm256_loadu_ps(xt1.add(k_off));
                        let vx2 = _mm256_loadu_ps(xt2.add(k_off));

                        let vw0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                            panel_ptr.add(p_off).cast::<__m128i>(),
                        )));
                        a00 = _mm256_fmadd_ps(vw0, vx0, a00);
                        a01 = _mm256_fmadd_ps(vw0, vx1, a01);
                        a02 = _mm256_fmadd_ps(vw0, vx2, a02);

                        let vw1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                            panel_ptr.add(p_off + 8).cast::<__m128i>(),
                        )));
                        a10 = _mm256_fmadd_ps(vw1, vx0, a10);
                        a11 = _mm256_fmadd_ps(vw1, vx1, a11);
                        a12 = _mm256_fmadd_ps(vw1, vx2, a12);

                        let vw2 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                            panel_ptr.add(p_off + 16).cast::<__m128i>(),
                        )));
                        a20 = _mm256_fmadd_ps(vw2, vx0, a20);
                        a21 = _mm256_fmadd_ps(vw2, vx1, a21);
                        a22 = _mm256_fmadd_ps(vw2, vx2, a22);

                        let vw3 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(
                            panel_ptr.add(p_off + 24).cast::<__m128i>(),
                        )));
                        a30 = _mm256_fmadd_ps(vw3, vx0, a30);
                        a31 = _mm256_fmadd_ps(vw3, vx1, a31);
                        a32 = _mm256_fmadd_ps(vw3, vx2, a32);
                    }
                }

                let mut s00 = unsafe { hsum_ps_avx2(a00) };
                let mut s01 = unsafe { hsum_ps_avx2(a01) };
                let mut s02 = unsafe { hsum_ps_avx2(a02) };
                let mut s10 = unsafe { hsum_ps_avx2(a10) };
                let mut s11 = unsafe { hsum_ps_avx2(a11) };
                let mut s12 = unsafe { hsum_ps_avx2(a12) };
                let mut s20 = unsafe { hsum_ps_avx2(a20) };
                let mut s21 = unsafe { hsum_ps_avx2(a21) };
                let mut s22 = unsafe { hsum_ps_avx2(a22) };
                let mut s30 = unsafe { hsum_ps_avx2(a30) };
                let mut s31 = unsafe { hsum_ps_avx2(a31) };
                let mut s32 = unsafe { hsum_ps_avx2(a32) };

                if rem_cols > 0 {
                    let k_base = full_chunks * 8;
                    let p_base = full_chunks * 32;
                    for kk in 0..rem_cols {
                        unsafe {
                            let x0 = *xt0.add(k_base + kk);
                            let x1 = *xt1.add(k_base + kk);
                            let x2 = *xt2.add(k_base + kk);
                            let w0 = f32::from(*panel_ptr.add(p_base + kk));
                            let w1 = f32::from(*panel_ptr.add(p_base + rem_cols + kk));
                            let w2 = f32::from(*panel_ptr.add(p_base + 2 * rem_cols + kk));
                            let w3 = f32::from(*panel_ptr.add(p_base + 3 * rem_cols + kk));
                            s00 += w0 * x0;
                            s01 += w0 * x1;
                            s02 += w0 * x2;
                            s10 += w1 * x0;
                            s11 += w1 * x1;
                            s12 += w1 * x2;
                            s20 += w2 * x0;
                            s21 += w2 * x1;
                            s22 += w2 * x2;
                            s30 += w3 * x0;
                            s31 += w3 * x1;
                            s32 += w3 * x2;
                        }
                    }
                }

                let (sc0, sc1, sc2, sc3) = (
                    self.scales[r],
                    self.scales[r + 1],
                    self.scales[r + 2],
                    self.scales[r + 3],
                );
                let (b0, b1, b2, b3) = match bias {
                    Some(b) => (b[r], b[r + 1], b[r + 2], b[r + 3]),
                    None => (0.0, 0.0, 0.0, 0.0),
                };
                out_seq[ob0 + r] = s00 * sc0 + b0;
                out_seq[ob1 + r] = s01 * sc0 + b0;
                out_seq[ob2 + r] = s02 * sc0 + b0;
                out_seq[ob0 + r + 1] = s10 * sc1 + b1;
                out_seq[ob1 + r + 1] = s11 * sc1 + b1;
                out_seq[ob2 + r + 1] = s12 * sc1 + b1;
                out_seq[ob0 + r + 2] = s20 * sc2 + b2;
                out_seq[ob1 + r + 2] = s21 * sc2 + b2;
                out_seq[ob2 + r + 2] = s22 * sc2 + b2;
                out_seq[ob0 + r + 3] = s30 * sc3 + b3;
                out_seq[ob1 + r + 3] = s31 * sc3 + b3;
                out_seq[ob2 + r + 3] = s32 * sc3 + b3;
            }

            for ti in 0..rem_rows {
                let r = tail_base + ti;
                let row = &self.tail_rows[ti * self.cols..(ti + 1) * self.cols];
                let s = self.scales[r];
                let b_val = bias.map_or(0.0, |b| b[r]);
                out_seq[ob0 + r] =
                    unsafe { dot_i8_f32_avx2(row, &x_seq[t * self.cols..(t + 1) * self.cols]) } * s
                        + b_val;
                out_seq[ob1 + r] = unsafe {
                    dot_i8_f32_avx2(row, &x_seq[(t + 1) * self.cols..(t + 2) * self.cols])
                } * s
                    + b_val;
                out_seq[ob2 + r] = unsafe {
                    dot_i8_f32_avx2(row, &x_seq[(t + 2) * self.cols..(t + 3) * self.cols])
                } * s
                    + b_val;
            }
            t += 3;
        }
        if t < seq_len {
            let rem_seq = seq_len - t;
            self.matmul_f32_seq_add_scalar(
                &x_seq[t * self.cols..],
                rem_seq,
                bias,
                &mut out_seq[t * self.rows..],
            );
        }
    }
}

/// Safe exact Cauchy-Schwarz upper-bound pruning for Top-K `(cos + w_q2c * ms_q2c + w_c2q * ms_c2q)`.
///
/// Because `tok_vecs` are L2 unit-normalized (`|maxsim| <= 1.0`), any candidate whose upper bound
/// `base_cos_term + |w_q2c| + |w_c2q|` is strictly below the current `top_k`-th exact score cannot
/// enter the top-K shortlist and skips late-interaction `maxsim` evaluation with **zero recall loss**.
pub fn topk_cosine_maxsim_pruned<F>(
    cand_cos_terms: &[f64],
    w_q2c: f64,
    w_c2q: f64,
    top_k: usize,
    mut eval_maxsim: F,
) -> (Vec<(usize, f64)>, usize)
where
    F: FnMut(usize) -> (f64, f64),
{
    let n = cand_cos_terms.len();
    if n == 0 || top_k == 0 {
        return (Vec::new(), 0);
    }
    let k = top_k.min(n);
    let max_ms_bonus = w_q2c.abs() + w_c2q.abs();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        cand_cos_terms[b]
            .total_cmp(&cand_cos_terms[a])
            .then_with(|| a.cmp(&b))
    });

    let mut top: Vec<(usize, f64)> = Vec::with_capacity(k + 1);
    let mut pruned = 0usize;
    for idx in order {
        let upper = cand_cos_terms[idx] + max_ms_bonus;
        if top.len() == k && upper < top[k - 1].1 - 1e-12 {
            pruned += 1;
            continue;
        }
        let (q2c, c2q) = eval_maxsim(idx);
        let exact = cand_cos_terms[idx] + w_q2c * q2c + w_c2q * c2q;
        top.push((idx, exact));
        top.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if top.len() > k {
            top.pop();
        }
    }
    (top, pruned)
}

/// Vectorized Tensor Math & Feature Processing
/// Uses 8-wide unrolled chunks and AVX2+FMA / NEON dispatch.
pub struct SimdFeatureVectorizer;

impl SimdFeatureVectorizer {
    /// Normalizes a feature vector in-place to L2 unit norm.
    pub fn normalize_l2(features: &mut [f32]) {
        if features.is_empty() {
            return;
        }
        let norm = dot_f32(features, features).sqrt();
        if norm > 1e-8 {
            let inv_norm = 1.0 / norm;
            let (chunks_mut, remainder_mut) = features.as_chunks_mut::<8>();
            for chunk in chunks_mut {
                chunk[0] *= inv_norm;
                chunk[1] *= inv_norm;
                chunk[2] *= inv_norm;
                chunk[3] *= inv_norm;
                chunk[4] *= inv_norm;
                chunk[5] *= inv_norm;
                chunk[6] *= inv_norm;
                chunk[7] *= inv_norm;
            }
            for val in remainder_mut {
                *val *= inv_norm;
            }
        }
    }

    /// Computes L2 Euclidean distance between two vectors with 8-wide SIMD unrolling (< 100 ns)
    pub fn distance_l2(a: &[f32], b: &[f32]) -> f32 {
        let len = a.len().min(b.len());
        if len == 0 {
            return f32::MAX;
        }

        let (a_chunks, a_rem) = a[..len].as_chunks::<8>();
        let (b_chunks, b_rem) = b[..len].as_chunks::<8>();

        let mut acc0 = 0.0f32;
        let mut acc1 = 0.0f32;
        let mut acc2 = 0.0f32;
        let mut acc3 = 0.0f32;
        let mut acc4 = 0.0f32;
        let mut acc5 = 0.0f32;
        let mut acc6 = 0.0f32;
        let mut acc7 = 0.0f32;

        for (ac, bc) in a_chunks.iter().zip(b_chunks.iter()) {
            let d0 = ac[0] - bc[0];
            let d1 = ac[1] - bc[1];
            let d2 = ac[2] - bc[2];
            let d3 = ac[3] - bc[3];
            let d4 = ac[4] - bc[4];
            let d5 = ac[5] - bc[5];
            let d6 = ac[6] - bc[6];
            let d7 = ac[7] - bc[7];

            acc0 += d0 * d0;
            acc1 += d1 * d1;
            acc2 += d2 * d2;
            acc3 += d3 * d3;
            acc4 += d4 * d4;
            acc5 += d5 * d5;
            acc6 += d6 * d6;
            acc7 += d7 * d7;
        }

        let mut sum_sq = acc0 + acc1 + acc2 + acc3 + acc4 + acc5 + acc6 + acc7;
        for (&x, &y) in a_rem.iter().zip(b_rem.iter()) {
            let diff = x - y;
            sum_sq += diff * diff;
        }

        sum_sq.sqrt()
    }

    /// Computes dot product between two vectors using AVX2+FMA / NEON with scalar fallback.
    #[inline]
    pub fn dot_product(a: &[f32], b: &[f32]) -> f32 {
        dot_f32(a, b)
    }

    /// Computes cosine similarity in-place without dynamic allocations
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        let dot = Self::dot_product(a, b);
        let norm_a = Self::dot_product(a, a).sqrt();
        let norm_b = Self::dot_product(b, b).sqrt();

        if norm_a > 1e-8 && norm_b > 1e-8 {
            (dot / (norm_a * norm_b)).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }

    /// Scalar baseline implementation for exact mathematical verification
    pub fn scalar_distance_l2(a: &[f32], b: &[f32]) -> f32 {
        let len = a.len().min(b.len());
        let sum_sq: f32 = a[..len]
            .iter()
            .zip(&b[..len])
            .map(|(x, y)| (x - y) * (x - y))
            .sum();
        sum_sq.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_l2_empty_and_zero() {
        let mut empty: [f32; 0] = [];
        SimdFeatureVectorizer::normalize_l2(&mut empty);
        assert!(empty.is_empty());

        let mut zero = [0.0f32; 16];
        SimdFeatureVectorizer::normalize_l2(&mut zero);
        for val in zero {
            assert_eq!(val, 0.0);
        }
    }

    #[test]
    fn test_normalize_l2_various_lengths() {
        for len in [1, 2, 7, 8, 9, 15, 16, 23, 64, 128, 1536] {
            let mut v: Vec<f32> = (1..=len).map(|i| i as f32).collect();
            SimdFeatureVectorizer::normalize_l2(&mut v);

            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-4,
                "Vector of len {} should have unit norm, got {}",
                len,
                norm
            );
        }
    }

    #[test]
    fn test_distance_l2_matches_scalar_exact() {
        for len in [0, 1, 5, 8, 12, 16, 31, 64, 128] {
            let a: Vec<f32> = (0..len).map(|i| (i as f32 * 1.5).sin()).collect();
            let b: Vec<f32> = (0..len).map(|i| (i as f32 * 2.3).cos()).collect();

            let d_simd = SimdFeatureVectorizer::distance_l2(&a, &b);
            let d_scalar = SimdFeatureVectorizer::scalar_distance_l2(&a, &b);

            if len == 0 {
                assert_eq!(d_simd, f32::MAX);
            } else {
                assert!(
                    (d_simd - d_scalar).abs() < 1e-4,
                    "SIMD ({}) vs scalar ({}) for len {}",
                    d_simd,
                    d_scalar,
                    len
                );
            }
        }
    }

    #[test]
    fn test_dot_product_properties() {
        assert_eq!(SimdFeatureVectorizer::dot_product(&[], &[]), 0.0);

        let a = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let b = [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        assert_eq!(SimdFeatureVectorizer::dot_product(&a, &b), 0.0);

        let c = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        let expected: f32 = (1..=9).map(|i| (i * i) as f32).sum();
        assert!((SimdFeatureVectorizer::dot_product(&c, &c) - expected).abs() < 1e-4);
    }

    #[test]
    fn test_cosine_similarity() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let b = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0];
        let cos_same = SimdFeatureVectorizer::cosine_similarity(&a, &b);
        assert!((cos_same - 1.0).abs() < 1e-4);

        let opposite = [-1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, -8.0];
        let cos_opp = SimdFeatureVectorizer::cosine_similarity(&a, &opposite);
        assert!((cos_opp - (-1.0)).abs() < 1e-4);

        let zero = [0.0; 8];
        assert_eq!(SimdFeatureVectorizer::cosine_similarity(&a, &zero), 0.0);
    }

    #[test]
    fn simd_kernels_match_scalar_on_adversarial_inputs() {
        // Odd/unaligned lengths, i8::MIN/MAX extremes, alternating cancellation, zero scales
        for len in [
            0usize, 1, 3, 7, 8, 9, 15, 16, 17, 31, 33, 63, 64, 127, 192, 384,
        ] {
            let a: Vec<f32> = (0..len)
                .map(|i| {
                    let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                    sign * (((i * 13) % 41) as f32 * 0.037 - 0.5)
                })
                .collect();
            let b: Vec<f32> = (0..len)
                .map(|i| (((i * 17) % 37) as f32 - 18.0) * 0.043)
                .collect();
            let qa: Vec<i8> = (0..len)
                .map(|i| match i % 5 {
                    0 => i8::MIN,
                    1 => i8::MAX,
                    2 => 0,
                    _ => (((i * 7) % 25) as i8) - 12,
                })
                .collect();
            let qb: Vec<i8> = (0..len)
                .map(|i| match i % 4 {
                    0 => i8::MIN,
                    1 => i8::MAX,
                    _ => (((i * 11) % 23) as i8) - 11,
                })
                .collect();

            assert!((dot_f32(&a, &b) - dot_f32_scalar(&a, &b)).abs() < 1e-4);
            assert!((dot_i8_f32(&qa, &a) - dot_i8_f32_scalar(&qa, &a)).abs() < 1e-3);
            assert_eq!(dot_i8_i8(&qa, &qb), dot_i8_i8_scalar(&qa, &qb));

            let mut d_simd = a.clone();
            let mut d_ref = a.clone();
            axpy_f32(&mut d_simd, -0.625, &b);
            axpy_f32_scalar(&mut d_ref, -0.625, &b);
            for (x, y) in d_simd.iter().zip(d_ref.iter()) {
                assert!((x - y).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn packed_int8_and_tiled_matmul_match_scalar_reference() {
        for (rows, cols, seq_len) in [(1, 1, 1), (7, 13, 5), (17, 64, 8), (32, 192, 11)] {
            let q: Vec<i8> = (0..rows * cols)
                .map(|i| match i % 11 {
                    0 => i8::MIN,
                    1 => i8::MAX,
                    _ => (((i * 19) % 101) as i8) - 50,
                })
                .collect();
            let scales: Vec<f32> = (0..rows)
                .map(|r| {
                    if r % 5 == 0 {
                        0.0
                    } else {
                        0.01 * (r as f32 + 1.0)
                    }
                })
                .collect();
            let wf32: Vec<f32> = (0..rows)
                .flat_map(|r| {
                    let s = scales[r];
                    q[r * cols..(r + 1) * cols]
                        .iter()
                        .map(move |&qv| f32::from(qv) * s)
                })
                .collect();
            let bias: Vec<f32> = (0..rows).map(|r| (r as f32) * 0.05 - 0.2).collect();
            let x_seq: Vec<f32> = (0..seq_len * cols)
                .map(|i| ((i % 29) as f32 - 14.0) * 0.07)
                .collect();

            let mut out_f32_simd = vec![0.0_f32; seq_len * rows];
            let mut out_f32_scalar = vec![0.0_f32; seq_len * rows];
            matmul_f32_seq_add(
                &wf32,
                rows,
                cols,
                &x_seq,
                seq_len,
                Some(&bias),
                &mut out_f32_simd,
            );
            matmul_f32_seq_add_scalar(
                &wf32,
                rows,
                cols,
                &x_seq,
                seq_len,
                Some(&bias),
                &mut out_f32_scalar,
            );

            let mut out_i8_simd = vec![0.0_f32; seq_len * rows];
            let mut out_i8_scalar = vec![0.0_f32; seq_len * rows];
            matmul_i8_f32_seq_add(
                &q,
                &scales,
                rows,
                cols,
                &x_seq,
                seq_len,
                Some(&bias),
                &mut out_i8_simd,
            );
            matmul_i8_f32_seq_add_scalar(
                &q,
                &scales,
                rows,
                cols,
                &x_seq,
                seq_len,
                Some(&bias),
                &mut out_i8_scalar,
            );

            let packed = PackedInt8Matrix::from_row_major(rows, cols, &scales, &q);
            let mut out_packed = vec![0.0_f32; seq_len * rows];
            let mut out_packed_scalar = vec![0.0_f32; seq_len * rows];
            packed.matmul_f32_seq_add(&x_seq, seq_len, Some(&bias), &mut out_packed);
            packed.matmul_f32_seq_add_scalar(&x_seq, seq_len, Some(&bias), &mut out_packed_scalar);

            for i in 0..seq_len * rows {
                assert!(
                    (out_f32_simd[i] - out_f32_scalar[i]).abs() < 1e-3,
                    "f32 mismatch at {i}: {} vs {}",
                    out_f32_simd[i],
                    out_f32_scalar[i]
                );
                assert!(
                    (out_i8_simd[i] - out_i8_scalar[i]).abs() < 1e-3,
                    "i8 mismatch at {i}: {} vs {}",
                    out_i8_simd[i],
                    out_i8_scalar[i]
                );
                assert!(
                    (out_packed[i] - out_packed_scalar[i]).abs() < 1e-3,
                    "packed simd vs scalar mismatch at {i}: {} vs {}",
                    out_packed[i],
                    out_packed_scalar[i]
                );
                assert!(
                    (out_packed[i] - out_i8_scalar[i]).abs() < 1e-3,
                    "packed vs row-major mismatch at {i}: {} vs {}",
                    out_packed[i],
                    out_i8_scalar[i]
                );
            }
        }
    }

    #[test]
    fn exact_upper_bound_topk_pruning_preserves_100pct_recall() {
        let k = 150usize;
        let top_k = 14usize;
        let cos_terms: Vec<f64> = (0..k).map(|i| ((i * 37) % 150) as f64 / 150.0).collect();
        let ms_pairs: Vec<(f64, f64)> = (0..k)
            .map(|i| {
                let a = ((i * 19) % 100) as f64 / 100.0;
                let b = ((i * 23) % 100) as f64 / 100.0;
                (a, b)
            })
            .collect();
        let w_q2c = 0.25;
        let w_c2q = 0.25;

        let mut brute: Vec<(usize, f64)> = (0..k)
            .map(|i| {
                (
                    i,
                    cos_terms[i] + w_q2c * ms_pairs[i].0 + w_c2q * ms_pairs[i].1,
                )
            })
            .collect();
        brute.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        brute.truncate(top_k);

        let (pruned_top, pruned_count) =
            topk_cosine_maxsim_pruned(&cos_terms, w_q2c, w_c2q, top_k, |idx| ms_pairs[idx]);
        assert!(
            pruned_count > 50,
            "expected high-recall pruning savings, got {pruned_count}"
        );
        assert_eq!(pruned_top.len(), brute.len());
        for (a, b) in pruned_top.iter().zip(brute.iter()) {
            assert_eq!(a.0, b.0);
            assert!((a.1 - b.1).abs() < 1e-12);
        }
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
#[test]
fn c77_two_by_four_preserves_every_legacy_output_bit() {
    if !has_avx2_fma() {
        return;
    }
    let mut cases = 0;
    for rows in [1, 2, 3, 4, 5, 7, 8, 9, 64, 96] {
        for cols in [1, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 96, 128] {
            for tokens in [1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 31, 64] {
                let q: Vec<i8> = (0..rows * cols)
                    .map(|i| ((i * 37 + 11) % 256) as u8 as i8)
                    .collect();
                let scales: Vec<f32> = (0..rows)
                    .map(|r| {
                        if r % 5 < 2 {
                            0.0
                        } else {
                            0.003 * (r + 1) as f32
                        }
                    })
                    .collect();
                let x: Vec<f32> = (0..tokens * cols)
                    .map(|i| (((i * 29 + 17) % 97) as f32 - 48.0) * 0.073)
                    .collect();
                let b: Vec<f32> = (0..rows)
                    .map(|r| {
                        if r % 5 < 2 {
                            -0.0
                        } else {
                            r as f32 * 0.019 - 0.17
                        }
                    })
                    .collect();
                for bias in [None, Some(b.as_slice())] {
                    let mut before = vec![f32::NAN; tokens * rows];
                    let mut after = before.clone();
                    unsafe {
                        matmul_i8_f32_seq_add_avx2(
                            &q,
                            &scales,
                            rows,
                            cols,
                            &x,
                            tokens,
                            bias,
                            &mut before,
                        );
                        matmul_i8_f32_seq_add_2x4_avx2(
                            &q, &scales, rows, cols, &x, tokens, bias, &mut after,
                        );
                    }
                    assert!(
                        before
                            .iter()
                            .zip(&after)
                            .all(|(a, b)| a.to_bits() == b.to_bits()),
                        "rows={rows} cols={cols} tokens={tokens}"
                    );
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 3120);
}
