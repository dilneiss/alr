use alr_perception::image::RawImage;
use alr_perception::map_localizer::{locate_map_region, rotation_sweep, MapLocalizerConfig};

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

/// Build a textured synthetic map so every window has a distinct pattern.
fn synthetic_map(width: u32, height: u32, seed: u64) -> RawImage {
    let w = width as usize;
    let h = height as usize;
    let raw = pseudo_noise(seed, w * h);
    let mut grey: Vec<f32> = raw.iter().map(|value| f32::from(*value)).collect();
    // Two box-blur passes remove high-frequency noise and keep large blobs.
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
    for (index, value) in grey.iter().enumerate() {
        let x = index % w;
        let y = index / w;
        // Dark road grid gives the map structure the localiser can align.
        let road = x % 61 < 2 || y % 47 < 2;
        let level = if road { 30 } else { value.round() as u8 };
        data.extend_from_slice(&[level, level, level, 255]);
    }
    RawImage::new(width, height, data)
}

fn crop(map: &RawImage, x: u32, y: u32, width: u32, height: u32) -> RawImage {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for row in y..y + height {
        let start = ((row * map.width + x) * 4) as usize;
        data.extend_from_slice(&map.data[start..start + (width * 4) as usize]);
    }
    RawImage::new(width, height, data)
}

fn paint_square(image: &mut RawImage, x: u32, y: u32, size: u32, rgb: [u8; 3]) {
    for py in y..y + size {
        for px in x..x + size {
            let index = ((py * image.width + px) * 4) as usize;
            image.data[index] = rgb[0];
            image.data[index + 1] = rgb[1];
            image.data[index + 2] = rgb[2];
            image.data[index + 3] = 255;
        }
    }
}

#[test]
fn locates_an_exact_crop_to_the_pixel() {
    let map = synthetic_map(420, 300, 7);
    let piece = crop(&map, 137, 55, 96, 72);
    let found = locate_map_region(&map, &piece, &MapLocalizerConfig::default())
        .expect("exact crop must match");
    assert_eq!((found.x, found.y), (137, 55));
    assert_eq!((found.center_x, found.center_y), (137 + 48, 55 + 36));
    assert_eq!((found.width, found.height), (96, 72));
    assert!(found.score > 0.99, "score {}", found.score);
}

#[test]
fn ignores_a_marker_overlay_such_as_the_hourglass() {
    let map = synthetic_map(420, 300, 11);
    let mut piece = crop(&map, 210, 90, 96, 72);
    // Bright marker painted over the middle of the photo (not present on the map).
    paint_square(&mut piece, 38, 26, 20, [255, 214, 0]);
    let config = MapLocalizerConfig {
        ignore_boxes: vec![(36, 24, 24, 24)],
        ..MapLocalizerConfig::default()
    };
    let found = locate_map_region(&map, &piece, &config).expect("masked crop must still match");
    assert_eq!((found.x, found.y), (210, 90));
    assert!(found.score > 0.95, "score {}", found.score);
}

#[test]
fn tolerates_brightness_and_contrast_changes() {
    let map = synthetic_map(420, 300, 13);
    let mut piece = crop(&map, 24, 180, 96, 72);
    let (pixels, _) = piece.data.as_chunks_mut::<4>();
    for pixel in pixels.iter_mut() {
        for channel in &mut pixel[..3] {
            let adjusted = (f32::from(*channel) * 0.6 + 25.0).round().clamp(0.0, 255.0) as u8;
            *channel = adjusted;
        }
    }
    let found = locate_map_region(&map, &piece, &MapLocalizerConfig::default())
        .expect("brightness change must not break the match");
    assert!((found.x - 24).abs() <= 1, "x {}", found.x);
    assert!((found.y - 180).abs() <= 1, "y {}", found.y);
    assert!(found.score > 0.9, "score {}", found.score);
}

#[test]
fn abstains_when_the_crop_is_not_on_the_map() {
    let map = synthetic_map(420, 300, 17);
    let other = synthetic_map(420, 300, 29);
    let piece = crop(&other, 100, 80, 96, 72);
    let found = locate_map_region(&map, &piece, &MapLocalizerConfig::default());
    assert!(
        found.is_none(),
        "unrelated crop must abstain, got {found:?}"
    );
}

#[test]
fn rejects_crops_that_do_not_fit_or_have_no_texture() {
    let map = synthetic_map(420, 300, 19);
    let huge = synthetic_map(500, 400, 23);
    assert!(locate_map_region(&map, &huge, &MapLocalizerConfig::default()).is_none());
    let tiny = crop(&map, 10, 10, 4, 4);
    assert!(locate_map_region(&map, &tiny, &MapLocalizerConfig::default()).is_none());
    let flat = RawImage::new(64, 48, vec![128u8; 64 * 48 * 4]);
    assert!(locate_map_region(&map, &flat, &MapLocalizerConfig::default()).is_none());
}

#[test]
fn finds_downscaled_crops_with_the_scale_list() {
    let map = synthetic_map(420, 300, 31);
    let full = crop(&map, 128, 96, 128, 96);
    // Halve the crop by dropping every second pixel.
    let mut half = RawImage::new(64, 48, Vec::with_capacity(64 * 48 * 4));
    for y in (0..96).step_by(2) {
        for x in (0..128).step_by(2) {
            let index = ((y * 128 + x) * 4) as usize;
            half.data.extend_from_slice(&full.data[index..index + 4]);
        }
    }
    // The synthetic half-size crop lost detail when its pixels were dropped,
    // so this case accepts a lower score while still requiring the position.
    let config = MapLocalizerConfig {
        scales: vec![2.0],
        min_score: 0.5,
        min_margin: 0.05,
        ..MapLocalizerConfig::default()
    };
    let found = locate_map_region(&map, &half, &config).expect("downscaled crop must match");
    assert!((found.x - 128).abs() <= 2, "x {}", found.x);
    assert!((found.y - 96).abs() <= 2, "y {}", found.y);
    assert!((found.scale - 2.0).abs() < 1e-3);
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

#[test]
fn finds_a_rotated_crop_when_the_rotation_is_listed() {
    let map = synthetic_map(420, 300, 37);
    // The crop is a square so rotating it keeps the same footprint.
    let piece = rotate_pixels(&crop(&map, 140, 100, 96, 96), 90.0);
    let config = MapLocalizerConfig {
        rotations: vec![0.0, -90.0],
        ..MapLocalizerConfig::default()
    };
    let found = locate_map_region(&map, &piece, &config).expect("rotated crop must match");
    assert!((found.x - 140).abs() <= 2, "x {}", found.x);
    assert!((found.y - 100).abs() <= 2, "y {}", found.y);
    assert!(
        (found.rotation + 90.0).abs() < 1e-3,
        "rotation {}",
        found.rotation
    );
    assert!(found.score > 0.9, "score {}", found.score);
}

#[test]
fn abstains_on_a_flat_crop() {
    let map = solid_image(200, 160, 120);
    let piece = solid_image(40, 40, 120);
    assert!(locate_map_region(&map, &piece, &MapLocalizerConfig::default()).is_none());
}

#[test]
fn finds_a_crop_off_the_coarse_grid_on_a_larger_map() {
    let map = synthetic_map(640, 480, 71);
    // Both offsets are not multiples of the coarse factor.
    let piece = crop(&map, 70, 133, 160, 120);
    let found = locate_map_region(&map, &piece, &MapLocalizerConfig::default())
        .expect("off-grid crop must match");
    assert_eq!(found.x, 70);
    assert_eq!(found.y, 133);
    assert!(found.score > 0.95, "score {}", found.score);
}

fn solid_image(width: u32, height: u32, luma: u8) -> RawImage {
    let data = vec![luma; (width * height * 4) as usize];
    RawImage::new(width, height, data)
}

#[test]
fn finds_a_crop_rotated_by_an_arbitrary_angle() {
    let map = synthetic_map(360, 360, 83);
    // Simulate a minimap that shows the world rotated by 30 degrees: rotate
    // the whole map, take a square window around the centre, then ask the
    // engine to find it in the upright map.
    let rotated = rotate_pixels(&map, 30.0);
    // Window centred on the map centre, so the upright match shares the centre.
    let piece = crop(&rotated, 132, 132, 96, 96);
    let config = MapLocalizerConfig {
        rotations: vec![0.0, -30.0],
        ..MapLocalizerConfig::default()
    };
    let found = locate_map_region(&map, &piece, &config).expect("rotated map crop must match");
    assert!((found.x - 132).abs() <= 2, "x {}", found.x);
    assert!((found.y - 132).abs() <= 2, "y {}", found.y);
    assert!(
        (found.rotation + 30.0).abs() < 1.5,
        "rotation {}",
        found.rotation
    );
    assert!(found.score > 0.7, "score {}", found.score);
}

#[test]
fn rotation_sweep_lists_angles_inclusively() {
    let angles = rotation_sweep(-30.0, 30.0, 15.0);
    assert_eq!(angles.len(), 5, "angles {angles:?}");
    assert!((angles[0] + 30.0).abs() < 1e-4);
    assert!(angles[2].abs() < 1e-4);
    assert!((angles[4] - 30.0).abs() < 1e-4);
    assert!(rotation_sweep(0.0, 10.0, 0.0).is_empty());
    assert!(rotation_sweep(10.0, 0.0, 5.0).is_empty());
}

#[test]
fn refine_rotation_converges_between_sweep_steps() {
    let map = synthetic_map(360, 360, 97);
    // The map is rotated by 37 degrees. A 15-degree sweep never contains -37,
    // so only the rotation refinement can reach the true angle.
    let rotated = rotate_pixels(&map, 37.0);
    let piece = crop(&rotated, 132, 132, 96, 96);
    let config = MapLocalizerConfig {
        rotations: rotation_sweep(-60.0, -15.0, 15.0),
        refine_rotation: true,
        ..MapLocalizerConfig::default()
    };
    let found = locate_map_region(&map, &piece, &config).expect("rotated map crop must match");
    assert!((found.x - 132).abs() <= 2, "x {}", found.x);
    assert!((found.y - 132).abs() <= 2, "y {}", found.y);
    assert!(
        (found.rotation + 37.0).abs() < 1.0,
        "rotation {}",
        found.rotation
    );
    assert!(found.score > 0.75, "score {}", found.score);
}
