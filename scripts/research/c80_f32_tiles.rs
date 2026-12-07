// Rejected F32 tile prototypes. Appended to the pinned simd.rs by the C80 runner.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn matmul_f32_seq_add_2x3_c80_avx2(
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
        while r + 2 <= rows / 4 * 4 {
            let wr0 = unsafe { wp.add(r * cols) };
            let wr1 = unsafe { wp.add((r + 1) * cols) };

            let mut a00 = _mm256_setzero_ps();
            let mut a01 = _mm256_setzero_ps();
            let mut a02 = _mm256_setzero_ps();
            let mut a10 = _mm256_setzero_ps();
            let mut a11 = _mm256_setzero_ps();
            let mut a12 = _mm256_setzero_ps();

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
                }
                k += 8;
            }

            let mut s00 = unsafe { hsum_ps_avx2(a00) };
            let mut s01 = unsafe { hsum_ps_avx2(a01) };
            let mut s02 = unsafe { hsum_ps_avx2(a02) };
            let mut s10 = unsafe { hsum_ps_avx2(a10) };
            let mut s11 = unsafe { hsum_ps_avx2(a11) };
            let mut s12 = unsafe { hsum_ps_avx2(a12) };

            while k < cols {
                unsafe {
                    let x0 = *xt0.add(k);
                    let x1 = *xt1.add(k);
                    let x2 = *xt2.add(k);
                    let w0 = *wr0.add(k);
                    let w1 = *wr1.add(k);
                    s00 += w0 * x0;
                    s01 += w0 * x1;
                    s02 += w0 * x2;
                    s10 += w1 * x0;
                    s11 += w1 * x1;
                    s12 += w1 * x2;
                }
                k += 1;
            }

            let (b0, b1) = match bias {
                Some(b) => (b[r], b[r + 1]),
                None => (0.0, 0.0),
            };
            out_seq[out_base0 + r] = s00 + b0;
            out_seq[out_base1 + r] = s01 + b0;
            out_seq[out_base2 + r] = s02 + b0;
            out_seq[out_base0 + r + 1] = s10 + b1;
            out_seq[out_base1 + r + 1] = s11 + b1;
            out_seq[out_base2 + r + 1] = s12 + b1;
            r += 2;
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
unsafe fn matmul_f32_seq_add_2x4_c80_avx2(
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
    while t + 4 <= seq_len {
        let xt0 = unsafe { xp.add(t * cols) };
        let xt1 = unsafe { xp.add((t + 1) * cols) };
        let xt2 = unsafe { xp.add((t + 2) * cols) };
        let xt3 = unsafe { xp.add((t + 3) * cols) };
        let out_base3 = (t + 3) * rows;
        let out_base0 = t * rows;
        let out_base1 = (t + 1) * rows;
        let out_base2 = (t + 2) * rows;

        let mut r = 0usize;
        while r + 2 <= rows / 4 * 4 {
            let wr0 = unsafe { wp.add(r * cols) };
            let wr1 = unsafe { wp.add((r + 1) * cols) };

            let mut a00 = _mm256_setzero_ps();
            let mut a01 = _mm256_setzero_ps();
            let mut a02 = _mm256_setzero_ps();
            let mut a03 = _mm256_setzero_ps();
            let mut a10 = _mm256_setzero_ps();
            let mut a11 = _mm256_setzero_ps();
            let mut a12 = _mm256_setzero_ps();
            let mut a13 = _mm256_setzero_ps();

            let mut k = 0usize;
            while k + 8 <= cols {
                unsafe {
                    let vx0 = _mm256_loadu_ps(xt0.add(k));
                    let vx1 = _mm256_loadu_ps(xt1.add(k));
                    let vx2 = _mm256_loadu_ps(xt2.add(k));
                    let vx3 = _mm256_loadu_ps(xt3.add(k));

                    let vw0 = _mm256_loadu_ps(wr0.add(k));
                    a00 = _mm256_fmadd_ps(vw0, vx0, a00);
                    a01 = _mm256_fmadd_ps(vw0, vx1, a01);
                    a02 = _mm256_fmadd_ps(vw0, vx2, a02);
                    a03 = _mm256_fmadd_ps(vw0, vx3, a03);

                    let vw1 = _mm256_loadu_ps(wr1.add(k));
                    a10 = _mm256_fmadd_ps(vw1, vx0, a10);
                    a11 = _mm256_fmadd_ps(vw1, vx1, a11);
                    a12 = _mm256_fmadd_ps(vw1, vx2, a12);
                    a13 = _mm256_fmadd_ps(vw1, vx3, a13);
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
                    let x0 = *xt0.add(k);
                    let x1 = *xt1.add(k);
                    let x2 = *xt2.add(k);
                    let x3 = *xt3.add(k);
                    let w0 = *wr0.add(k);
                    let w1 = *wr1.add(k);
                    s00 += w0 * x0;
                    s01 += w0 * x1;
                    s02 += w0 * x2;
                    s03 += w0 * x3;
                    s10 += w1 * x0;
                    s11 += w1 * x1;
                    s12 += w1 * x2;
                    s13 += w1 * x3;
                }
                k += 1;
            }

            let (b0, b1) = match bias {
                Some(b) => (b[r], b[r + 1]),
                None => (0.0, 0.0),
            };
            out_seq[out_base0 + r] = s00 + b0;
            out_seq[out_base1 + r] = s01 + b0;
            out_seq[out_base2 + r] = s02 + b0;
            out_seq[out_base3 + r] = s03 + b0;
            out_seq[out_base0 + r + 1] = s10 + b1;
            out_seq[out_base1 + r + 1] = s11 + b1;
            out_seq[out_base2 + r + 1] = s12 + b1;
            out_seq[out_base3 + r + 1] = s13 + b1;
            r += 2;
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
            out_seq[out_base3 + r] =
                unsafe { dot_f32_avx2(row, &x_seq[(t + 3) * cols..(t + 4) * cols]) } + b_val;
            r += 1;
        }
        t += 4;
    }
    while t < seq_len {
        let xt = &x_seq[t * cols..(t + 1) * cols];
        let out_t = &mut out_seq[t * rows..(t + 1) * rows];
        unsafe { matvec_f32_add_avx2(w, rows, cols, xt, bias, out_t) };
        t += 1;
    }
}

fn run_tile(tile: &str) {
    use std::{hint::black_box, time::Instant};
    assert!(has_avx2_fma());
    let candidate = match tile {
        "2x3" => matmul_f32_seq_add_2x3_c80_avx2,
        "2x4" => matmul_f32_seq_add_2x4_c80_avx2,
        _ => panic!("unsupported tile"),
    };
    let mut cases = 0;
    for rows in [1, 2, 3, 4, 5, 7, 8, 9, 16, 96] {
        for cols in [1, 7, 8, 9, 15, 16, 17, 32, 33, 64, 128] {
            for tokens in [1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 31, 64] {
                let w: Vec<f32> = (0..rows * cols)
                    .map(|i| ((i * 37 % 251) as f32 - 125.0) * 0.013)
                    .collect();
                let x: Vec<f32> = (0..tokens * cols)
                    .map(|i| ((i * 19 % 97) as f32 - 48.0) * 0.073)
                    .collect();
                let b: Vec<f32> = (0..rows)
                    .map(|i| if i % 3 == 0 { -0.0 } else { i as f32 * 0.003 })
                    .collect();
                for bias in [None, Some(b.as_slice())] {
                    let mut a = vec![f32::NAN; rows * tokens];
                    let mut c = a.clone();
                    unsafe {
                        matmul_f32_seq_add_avx2(&w, rows, cols, &x, tokens, bias, &mut a);
                        candidate(&w, rows, cols, &x, tokens, bias, &mut c);
                    }
                    assert!(
                        a.iter().zip(&c).all(|(a, b)| a.to_bits() == b.to_bits()),
                        "{rows} {cols} {tokens}"
                    );
                    cases += 1;
                }
            }
        }
    }
    println!("parity cases {cases}");
    for (rows, cols) in [
        (768, 192),
        (192, 768),
        (768, 256),
        (256, 768),
        (768, 384),
        (384, 768),
    ] {
        for tokens in [8, 16, 32, 64] {
            let w: Vec<f32> = (0..rows * cols)
                .map(|i| ((i * 37 % 251) as f32 - 125.0) * 0.013)
                .collect();
            let x: Vec<f32> = (0..tokens * cols)
                .map(|i| ((i * 19 % 97) as f32 - 48.0) * 0.073)
                .collect();
            let b = vec![0.123; rows];
            let mut a = vec![0.0; rows * tokens];
            let mut times = [Vec::new(), Vec::new()];
            for i in 0..6 {
                for k in [i % 2, 1 - i % 2] {
                    let start = Instant::now();
                    for _ in 0..40 {
                        unsafe {
                            if k == 0 {
                                matmul_f32_seq_add_avx2(
                                    black_box(&w),
                                    rows,
                                    cols,
                                    black_box(&x),
                                    tokens,
                                    Some(&b),
                                    black_box(&mut a),
                                );
                            } else {
                                candidate(
                                    black_box(&w),
                                    rows,
                                    cols,
                                    black_box(&x),
                                    tokens,
                                    Some(&b),
                                    black_box(&mut a),
                                );
                            }
                        }
                        black_box(&a);
                    }
                    times[k].push(start.elapsed().as_secs_f64() * 1e6 / 40.0);
                }
            }
            for t in &mut times {
                t.sort_by(f64::total_cmp);
            }
            println!(
                "{rows},{cols},{tokens},{:.3},{:.3}",
                (times[0][2] + times[0][3]) / 2.0,
                (times[1][2] + times[1][3]) / 2.0
            );
        }
    }
}

fn main() {
    let tile = std::env::args().nth(1).expect("tile required");
    run_tile(&tile);
}
