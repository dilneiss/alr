// Appended to the exact two GELU functions by the C81 diagnostic runner.
use std::{hint::black_box, time::Instant};

fn verify(x: f32) {
    let a = gelu_tanh(black_box(x));
    let b = gelu_saturation_c81(black_box(x));
    assert!(
        a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
        "mismatch {:08x}: {:08x} {:08x}",
        x.to_bits(),
        a.to_bits(),
        b.to_bits()
    );
}

fn next(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

fn main() {
    // Exhaust every representable magnitude near the proposed cutoff, and
    // sample finite/nonfinite bit patterns throughout the entire f32 domain.
    let mut checked = 0_u64;
    for bits in 5.0_f32.to_bits()..=8.0_f32.to_bits() {
        verify(f32::from_bits(bits));
        verify(f32::from_bits(bits | 0x8000_0000));
        checked += 2;
    }
    let mut rng = 0x31415926_u32;
    for _ in 0..1_000_000 {
        verify(f32::from_bits(next(&mut rng)));
        checked += 1;
    }
    for x in [
        0.0,
        -0.0,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::MAX,
        -f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ] {
        verify(x);
        checked += 1;
    }
    println!("parity,{checked}");
    // Independent synthetic workloads. The saturated fraction is exact;
    // actual activation values never leave the frozen-model process.
    for permille in [0_usize, 1, 10, 100, 500, 1000] {
        let len = 200_000;
        let mut values: Vec<f32> = (0..len)
            .map(|i| {
                let u = (next(&mut rng) % 1_000_000) as f32 / 1_000_000.0;
                let sign = if next(&mut rng) & 1 == 0 { 1.0 } else { -1.0 };
                sign * if i < len * permille / 1000 {
                    5.5 + u * 4.0
                } else {
                    u * 5.49
                }
            })
            .collect();
        for i in (1..len).rev() {
            let j = (next(&mut rng) as usize) % (i + 1);
            values.swap(i, j);
        }
        let mut out = vec![0.0_f32; len];
        let mut timing = [Vec::new(), Vec::new()];
        for round in 0..7 {
            for variant in [round % 2, 1 - round % 2] {
                let start = Instant::now();
                for _ in 0..12 {
                    if variant == 0 {
                        for (dst, x) in out.iter_mut().zip(black_box(&values)) {
                            *dst = gelu_tanh(*x);
                        }
                    } else {
                        for (dst, x) in out.iter_mut().zip(black_box(&values)) {
                            *dst = gelu_saturation_c81(*x);
                        }
                    }
                    black_box(&out);
                }
                timing[variant].push(start.elapsed().as_secs_f64() * 1e9 / (12 * len) as f64);
            }
        }
        for t in &mut timing {
            t.sort_by(f64::total_cmp);
        }
        for x in values {
            verify(x);
        }
        println!("{permille},{:.6},{:.6}", timing[0][3], timing[1][3]);
    }
}
