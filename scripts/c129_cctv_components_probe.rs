//! Compare complete events and timings of bounded component traversal.
#![allow(dead_code)]
#[path = "../target/c129-cctv-components/baseline.rs"]
mod baseline;
#[path = "../target/c129-cctv-components/candidate.rs"]
mod candidate;
#[path = "../crates/alr-perception/src/image.rs"]
mod image;
use image::RawImage;
use std::time::Instant;

macro_rules! sig {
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

fn frame(w: u32, h: u32, pattern: u32, step: u32) -> RawImage {
    let mut img = RawImage::new(w, h, vec![20; (w * h * 4) as usize]);
    for (i, p) in img.data.chunks_exact_mut(4).enumerate() {
        let x = i as u32 % w;
        let y = i as u32 / w;
        let active = match pattern {
            0 => false,
            1 => x >= step % w && x < step % w + 22 && y >= step % h && y < step % h + 50,
            2 => (x / 4 + y / 4 + step) % 2 == 0,
            3 => (x / 4 + step) % 3 == 0 && y / 4 % 3 == 0,
            4 => step % 2 == 0,
            5 => (x == 0 || y == 0 || x == w - 1 || y == h - 1) && step % 2 == 0,
            _ => unreachable!(),
        };
        if active {
            p[..3].fill(220);
        }
    }
    img
}

fn main() {
    let mut count = 0;
    for (w, h) in [
        (1, 1),
        (1, 17),
        (17, 1),
        (3, 7),
        (4, 4),
        (17, 19),
        (63, 31),
        (320, 240),
        (321, 241),
    ] {
        for threshold in [0, 20, 255] {
            for area in [0, 1, 16, 64] {
                for pattern in 0..6 {
                    let mut a = baseline::CctvSurveillanceEngine::new();
                    let mut b = candidate::CctvSurveillanceEngine::new();
                    a.set_motion_threshold(threshold);
                    b.set_motion_threshold(threshold);
                    a.set_min_blob_area(area);
                    b.set_min_blob_area(area);
                    a.add_zone(baseline::PerimeterZone::new(
                        "restricted",
                        0,
                        0,
                        16,
                        16,
                        true,
                    ));
                    b.add_zone(candidate::PerimeterZone::new(
                        "restricted",
                        0,
                        0,
                        16,
                        16,
                        true,
                    ));
                    for step in 0..4 {
                        let img = frame(w, h, pattern, step);
                        assert_eq!(
                            sig!(a.process_frame(&img)),
                            sig!(b.process_frame(&img)),
                            "{w}x{h}, {threshold}, {area}, {pattern}, {step}"
                        );
                        count += 1;
                    }
                }
            }
        }
    }
    println!("event_parity_frames={count}");
    for pattern in 0..6 {
        let frames: Vec<_> = (0..21).map(|step| frame(320, 240, pattern, step)).collect();
        let mut old = Vec::new();
        let mut new = Vec::new();
        for pair in 0..9 {
            for variant in if pair % 2 == 0 { [0, 1] } else { [1, 0] } {
                let mut a = baseline::CctvSurveillanceEngine::new();
                let mut b = candidate::CctvSurveillanceEngine::new();
                a.process_frame(&frames[0]);
                b.process_frame(&frames[0]);
                let t = Instant::now();
                for frame in &frames[1..] {
                    if variant == 0 {
                        std::hint::black_box(a.process_frame(frame));
                    } else {
                        std::hint::black_box(b.process_frame(frame));
                    }
                }
                let us = t.elapsed().as_secs_f64() * 1e6 / 20.;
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
            "pattern={pattern} baseline_us={:.3} candidate_us={:.3} ratio={:.3}",
            old[4],
            new[4],
            new[4] / old[4]
        );
        println!("baseline_samples_us={old:?}; candidate_samples_us={new:?}");
    }
}
