//! Measure map-localisation accuracy on synthetic maps across several cases.
//!
//! Each scenario takes random crops of a synthetic map, applies one kind of
//! change (marker overlay, brightness shift, rotation, half-resolution crop or
//! pixel noise) and runs the localiser.
//! Usage: cargo run -p alr-cli --example map_localizer_bench -- [cases-per-scenario]

use alr_perception::image::RawImage;
use alr_perception::map_localizer::{locate_map_region, MapLocalizerConfig};

fn pseudo_noise(seed: u64, count: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push((state >> 24) as u8);
    }
    out
}

fn synthetic_map(width: u32, height: u32, seed: u64) -> RawImage {
    let w = width as usize;
    let h = height as usize;
    let raw = pseudo_noise(seed, w * h);
    let mut grey: Vec<f32> = raw.iter().map(|value| f32::from(*value)).collect();
    for _ in 0..2 {
        let mut blurred = grey.clone();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let mut sum = 0.0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        sum += grey[(y + dy - 1) * w + (x + dx - 1)];
                    }
                }
                blurred[y * w + x] = sum / 9.0;
            }
        }
        grey = blurred;
    }
    let mut data = Vec::with_capacity(w * h * 4);
    for value in grey.iter() {
        let level = value.round() as u8;
        data.extend_from_slice(&[level, level, level, 255]);
    }
    let mut map = RawImage::new(width, height, data);
    // Non-periodic dark blocks and a blue lake, so every area is unique.
    let mut rng = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for _ in 0..16 {
        let block_x = (next() % u64::from(width - 40)) as u32;
        let block_y = (next() % u64::from(height - 30)) as u32;
        let block_w = 12 + (next() % 28) as u32;
        let block_h = 8 + (next() % 18) as u32;
        let level = 20 + (next() % 40) as u8;
        for py in block_y..block_y + block_h {
            for px in block_x..block_x + block_w {
                let index = ((py * width + px) * 4) as usize;
                map.data[index] = level;
                map.data[index + 1] = level;
                map.data[index + 2] = level;
            }
        }
    }
    for y in 0..80u32 {
        for x in 0..100u32 {
            let dx = x as i32 - 50;
            let dy = y as i32 - 40;
            if dx * dx + dy * dy < 38 * 38 {
                let index = (((40 + y) * width + (width - 100 + x)) * 4) as usize;
                map.data[index] = 70;
                map.data[index + 1] = 110;
                map.data[index + 2] = 160;
            }
        }
    }
    map
}

fn crop(map: &RawImage, x: u32, y: u32, width: u32, height: u32) -> RawImage {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for row in y..y + height {
        let start = ((row * map.width + x) * 4) as usize;
        data.extend_from_slice(&map.data[start..start + (width * 4) as usize]);
    }
    RawImage::new(width, height, data)
}

fn paint_marker(image: &mut RawImage, size: u32) {
    let x0 = image.width / 2 - size / 2;
    let y0 = image.height / 2 - size / 2;
    for py in y0..y0 + size {
        for px in x0..x0 + size {
            let index = ((py * image.width + px) * 4) as usize;
            image.data[index] = 255;
            image.data[index + 1] = 214;
            image.data[index + 2] = 0;
            image.data[index + 3] = 255;
        }
    }
}

fn adjust_brightness(image: &mut RawImage, gain: f32, offset: f32) {
    let (pixels, _) = image.data.as_chunks_mut::<4>();
    for pixel in pixels.iter_mut() {
        for channel in &mut pixel[..3] {
            *channel = (f32::from(*channel) * gain + offset)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
}

fn add_noise(image: &mut RawImage, seed: u64, amplitude: i32) {
    let (pixels, _) = image.data.as_chunks_mut::<4>();
    let noise = pseudo_noise(seed, pixels.len());
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let delta = i32::from(noise[index] % (2 * amplitude as u8 + 1)) - amplitude;
        for channel in &mut pixel[..3] {
            *channel = (i32::from(*channel) + delta).clamp(0, 255) as u8;
        }
    }
}

fn luma_variance(image: &RawImage) -> f32 {
    let (pixels, _) = image.data.as_chunks::<4>();
    if pixels.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut sum_sq = 0.0f32;
    for pixel in pixels.iter() {
        let luma =
            0.299 * f32::from(pixel[0]) + 0.587 * f32::from(pixel[1]) + 0.114 * f32::from(pixel[2]);
        sum += luma;
        sum_sq += luma * luma;
    }
    let count = pixels.len() as f32;
    sum_sq / count - (sum / count) * (sum / count)
}

fn rotate_pixels(image: &RawImage, degrees: f32) -> RawImage {
    let width = image.width as usize;
    let height = image.height as usize;
    let center_x = (width as f32 - 1.0) / 2.0;
    let center_y = (height as f32 - 1.0) / 2.0;
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    let mut data = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 - center_x;
            let dy = y as f32 - center_y;
            let source_x = dx * cos + dy * sin + center_x;
            let source_y = -dx * sin + dy * cos + center_y;
            if source_x < 0.0
                || source_y < 0.0
                || source_x > (width - 1) as f32
                || source_y > (height - 1) as f32
            {
                continue;
            }
            let sx = source_x.round() as usize;
            let sy = source_y.round() as usize;
            let source = (sy * width + sx) * 4;
            let target = (y * width + x) * 4;
            data[target..target + 4].copy_from_slice(&image.data[source..source + 4]);
        }
    }
    RawImage::new(image.width, image.height, data)
}

fn shrink_half(image: &RawImage) -> RawImage {
    let width = image.width / 2;
    let height = image.height / 2;
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in (0..image.height).step_by(2) {
        for x in (0..image.width).step_by(2) {
            let index = ((y * image.width + x) * 4) as usize;
            data.extend_from_slice(&image.data[index..index + 4]);
        }
    }
    RawImage::new(width, height, data)
}

struct Score {
    exact: u32,
    near: u32,
    wrong: u32,
    abstained: u32,
    score_sum: f32,
    min_margin: f32,
    min_variance: f32,
}

fn run_scenario<F>(name: &str, cases: u32, map: &RawImage, crop_w: u32, crop_h: u32, mut prepare: F)
where
    F: FnMut(&mut RawImage, MapLocalizerConfig) -> MapLocalizerConfig,
{
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let started = std::time::Instant::now();
    let mut stats = Score {
        exact: 0,
        near: 0,
        wrong: 0,
        abstained: 0,
        score_sum: 0.0,
        min_margin: 1.0,
        min_variance: f32::MAX,
    };
    for _ in 0..cases {
        let max_x = map.width - crop_w;
        let max_y = map.height - crop_h;
        let x = (next() % u64::from(max_x)) as u32;
        let y = (next() % u64::from(max_y)) as u32;
        let mut piece = crop(map, x, y, crop_w, crop_h);
        let mut config = MapLocalizerConfig::default();
        config = prepare(&mut piece, config);
        match locate_map_region(map, &piece, &config) {
            Some(found) if (found.x - x as i32).abs() <= 1 && (found.y - y as i32).abs() <= 1 => {
                if found.x == x as i32 && found.y == y as i32 {
                    stats.exact += 1;
                } else {
                    stats.near += 1;
                }
                stats.score_sum += found.score;
                stats.min_margin = stats.min_margin.min(found.margin);
                stats.min_variance = stats.min_variance.min(luma_variance(&piece));
            }
            Some(found) => {
                stats.wrong += 1;
                println!(
                    "  WRONG {name} expected=({x},{y}) got=({},{}) score={:.3}",
                    found.x, found.y, found.score
                );
            }
            None => {
                stats.abstained += 1;
                println!(
                    "  ABSTAIN {name} at ({x},{y}) variance={:.1}",
                    luma_variance(&piece)
                );
                let mut probe = config.clone();
                probe.min_margin = -1.0;
                probe.min_score = -1.0;
                match locate_map_region(map, &piece, &probe) {
                    Some(found) => println!(
                        "    probe got=({},{}) score={:.3} margin={:.3}",
                        found.x, found.y, found.score, found.margin
                    ),
                    None => println!("    probe returned None"),
                }
            }
        }
    }
    let resolved = stats.exact + stats.near;
    let mean_score = if resolved > 0 {
        stats.score_sum / resolved as f32
    } else {
        0.0
    };
    let average_ms = started.elapsed().as_secs_f64() * 1000.0 / f64::from(cases.max(1));
    println!(
        "{name:<14} cases={cases} exact={} near={} wrong={} abstained={} accuracy={:.1}% mean_score={mean_score:.3} min_margin={:.3} min_variance={:.1} avg_ms={average_ms:.1}",
        stats.exact,
        stats.near,
        stats.wrong,
        stats.abstained,
        100.0 * f64::from(resolved) / f64::from(cases),
        stats.min_margin,
        stats.min_variance
    );
}

fn main() {
    let cases: u32 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(50);
    let map = synthetic_map(420, 300, 41);
    let crop_w = 96u32;
    let crop_h = 72u32;

    run_scenario("plain", cases, &map, crop_w, crop_h, |_, config| config);
    run_scenario("marker", cases, &map, crop_w, crop_h, |piece, config| {
        paint_marker(piece, 20);
        MapLocalizerConfig {
            ignore_boxes: vec![(crop_w / 2 - 12, crop_h / 2 - 12, 24, 24)],
            ..config
        }
    });
    run_scenario(
        "brightness",
        cases,
        &map,
        crop_w,
        crop_h,
        |piece, config| {
            adjust_brightness(piece, 0.75, 18.0);
            config
        },
    );
    run_scenario("noise", cases, &map, crop_w, crop_h, |piece, config| {
        add_noise(piece, 0xABCD, 8);
        config
    });
    run_scenario("rotation90", cases, &map, 96, 96, |piece, config| {
        *piece = rotate_pixels(piece, 90.0);
        MapLocalizerConfig {
            rotations: vec![0.0, -90.0],
            ..config
        }
    });
    run_scenario("scale2x", cases, &map, 128, 96, |piece, config| {
        *piece = shrink_half(piece);
        MapLocalizerConfig {
            scales: vec![2.0],
            min_score: 0.5,
            min_margin: 0.05,
            ..config
        }
    });

    run_scenario("overlay20", cases, &map, 96, 72, |piece, config| {
        // Paint a solid marker over about 20 percent of the crop.
        let (bx, by, bw, bh) = (28u32, 18u32, 40u32, 36u32);
        for oy in by..(by + bh) {
            for ox in bx..(bx + bw) {
                let index = ((oy * piece.width + ox) * 4) as usize;
                piece.data[index..index + 4].copy_from_slice(&[250, 204, 21, 255]);
            }
        }
        MapLocalizerConfig {
            ignore_boxes: vec![(bx, by, bw, bh)],
            ..config
        }
    });

    let large = synthetic_map(1600, 1200, 53);
    run_scenario("large_map", cases.min(8), &large, 240, 180, |_, config| {
        config
    });
}
