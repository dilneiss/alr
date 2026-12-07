//! Full-engine parity and latency on isolated baseline and candidate sources.
#![allow(dead_code)]
#[path = "../target/c128-cctv-engine/baseline.rs"]
mod baseline;
#[path = "../target/c128-cctv-engine/candidate.rs"]
mod candidate;
#[path = "../crates/alr-perception/src/image.rs"]
mod image;
use image::{RawImage, RgbaColor};
use std::time::Instant;

macro_rules! signature {
    ($events:expr) => {{
        $events
            .iter()
            .map(|e| {
                format!(
                    "{:?}|{:?}|{:?}|{}|{}|{}|{}",
                    e.entity_kind,
                    e.threat_level,
                    e.bbox,
                    e.confidence.to_bits(),
                    e.motion_intensity.to_bits(),
                    e.tripwire_breached,
                    e.summary
                )
            })
            .collect::<Vec<_>>()
    }};
}

fn frame(w: u32, h: u32, mode: u32, step: u32) -> RawImage {
    let mut img = RawImage::new(w, h, vec![20; (w * h * 4) as usize]);
    match mode {
        0 => {}
        1 => img.draw_rect(
            step % w,
            step % h,
            22,
            50,
            RgbaColor::new(200, 200, 200, 255),
        ),
        2 => {
            img.draw_rect(0, 0, 9, 9, RgbaColor::new(240, 80, 80, 255));
            img.draw_rect(w / 2, h / 2, 7, 7, RgbaColor::new(80, 240, 80, 255));
        }
        3 => {
            for (i, p) in img.data.chunks_exact_mut(4).enumerate() {
                p[3] = (step as usize + i) as u8;
            }
        }
        4 => {
            for (i, p) in img.data.chunks_exact_mut(4).enumerate() {
                let n = (i as u32)
                    .wrapping_mul(1664525)
                    .wrapping_add(step.wrapping_mul(1013904223));
                p.copy_from_slice(&n.to_le_bytes());
            }
        }
        5 => {
            for p in img.data.chunks_exact_mut(4) {
                p[0] = 20 + ((step % 2) * 60) as u8;
            }
        }
        _ => unreachable!(),
    }
    img
}

fn parity() {
    let mut count = 0;
    for threshold in [0, 1, 19, 20, 21, 127, 255] {
        for mode in 0..6 {
            let mut a = baseline::CctvSurveillanceEngine::new();
            let mut b = candidate::CctvSurveillanceEngine::new();
            a.set_motion_threshold(threshold);
            b.set_motion_threshold(threshold);
            a.add_zone(baseline::PerimeterZone::new(
                "restricted",
                1,
                1,
                20,
                20,
                true,
            ));
            b.add_zone(candidate::PerimeterZone::new(
                "restricted",
                1,
                1,
                20,
                20,
                true,
            ));
            for (w, h) in [(1, 1), (3, 7), (17, 19), (63, 31), (320, 240), (321, 241)] {
                for step in 0..5 {
                    let img = frame(w, h, mode, step);
                    if step == 3 {
                        a.reset_background();
                        b.reset_background();
                    }
                    let x = a.process_frame(&img);
                    let y = b.process_frame(&img);
                    assert_eq!(
                        signature!(x),
                        signature!(y),
                        "mode={mode} threshold={threshold} size={w}x{h} step={step}"
                    );
                    count += 1;
                }
            }
        }
    }
    println!("full_event_parity_frames={count}");
    let mut a = baseline::CctvSurveillanceEngine::new();
    let mut b = candidate::CctvSurveillanceEngine::new();
    let initial = frame(31, 29, 0, 0);
    a.process_frame(&initial);
    b.process_frame(&initial);
    for len in [0, 1, 31 * 29 * 4 - 1, 31 * 29 * 4 + 1, 31 * 29 * 4 + 4] {
        assert!(b
            .process_frame(&RawImage::new(31, 29, vec![255; len]))
            .is_empty());
    }
    let next = frame(31, 29, 1, 0);
    assert_eq!(
        signature!(a.process_frame(&next)),
        signature!(b.process_frame(&next))
    );
    println!("malformed_buffers_rejected=5; reference_preserved=true");
}

fn latency() {
    let mut old = Vec::new();
    let mut new = Vec::new();
    for pair in 0..9 {
        for variant in if pair % 2 == 0 { [0, 1] } else { [1, 0] } {
            let mut a = baseline::CctvSurveillanceEngine::new();
            let mut b = candidate::CctvSurveillanceEngine::new();
            let mut initial = RawImage::new(320, 240, vec![0; 320 * 240 * 4]);
            initial.fill(RgbaColor::new(20, 20, 20, 255));
            a.process_frame(&initial);
            b.process_frame(&initial);
            let mut total = std::time::Duration::ZERO;
            for i in 0..50 {
                let mut img = initial.clone();
                img.draw_rect(
                    50 + i % 80,
                    60 + i % 40,
                    22,
                    50,
                    RgbaColor::new(200, 200, 200, 255),
                );
                let start = Instant::now();
                let count = if variant == 0 {
                    a.process_frame(&img).len()
                } else {
                    b.process_frame(&img).len()
                };
                total += start.elapsed();
                assert_eq!(count, 1);
            }
            let us = total.as_secs_f64() * 1e6 / 50.;
            if variant == 0 {
                old.push(us)
            } else {
                new.push(us)
            }
        }
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    println!(
        "full_engine_baseline_us={:.3} candidate_us={:.3} ratio={:.3}",
        old[4],
        new[4],
        new[4] / old[4]
    );
    println!("baseline_samples_us={old:?}\ncandidate_samples_us={new:?}");
}

fn main() {
    parity();
    latency();
}
