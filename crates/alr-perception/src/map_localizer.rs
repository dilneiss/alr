//! Map localisation: find where a crop of a map sits inside the full map.
//!
//! The input is a full map image and a smaller photo of a region (for example
//! an in-game mini-map with the player marker). The matcher is a coarse-to-fine
//! masked normalized cross-correlation over grayscale luma. The correlation is
//! invariant to brightness and contrast changes, the optional mask ignores
//! overlay pixels (a marker, an hourglass icon), and the result abstains when
//! the region has no unique match.

use crate::image::RawImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapLocalizerConfig {
    /// Scale factors applied to the crop (1.0 = same zoom as the map).
    pub scales: Vec<f32>,
    /// Rotation angles in degrees applied to the crop (0 = same axis as the map).
    pub rotations: Vec<f32>,
    /// Coarse search factor. 0 picks the factor automatically from the crop size.
    pub coarse_factor: u32,
    /// Minimum normalized cross-correlation accepted as a match.
    pub min_score: f32,
    /// Minimum score gap over the second best candidate. Measured: true
    /// matches keep a gap above 0.2, unrelated crops stay below 0.06.
    pub min_margin: f32,
    /// Minimum brightness variance of the crop. Flat crops carry no texture
    /// to align and abstain before searching.
    pub min_texture: f32,
    /// Boxes in crop pixels to ignore, as (x, y, width, height).
    pub ignore_boxes: Vec<(u32, u32, u32, u32)>,
    /// Refine the best rotation angle by a local hill climb around the winner.
    /// Use it with a coarse sweep (for example every 15 degrees) to recover the
    /// exact angle without listing it in `rotations`.
    #[serde(default)]
    pub refine_rotation: bool,
}

impl Default for MapLocalizerConfig {
    fn default() -> Self {
        Self {
            scales: vec![1.0],
            rotations: vec![0.0],
            coarse_factor: 0,
            min_score: 0.6,
            min_margin: 0.10,
            min_texture: 4.0,
            ignore_boxes: Vec::new(),
            refine_rotation: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapMatch {
    /// Top-left pixel of the crop inside the full map.
    pub x: i32,
    pub y: i32,
    /// Centre of the crop inside the full map.
    pub center_x: i32,
    pub center_y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub rotation: f32,
    pub score: f32,
    pub margin: f32,
}

#[derive(Clone)]
struct LumaPlane {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl LumaPlane {
    fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x]
    }
}

fn to_luma(image: &RawImage) -> Option<LumaPlane> {
    let width = image.width as usize;
    let height = image.height as usize;
    if width == 0 || height == 0 || image.data.len() < width * height * 4 {
        return None;
    }
    let mut data = Vec::with_capacity(width * height);
    let (pixels, _) = image.data.as_chunks::<4>();
    for pixel in pixels.iter().take(width * height) {
        let luma =
            0.299 * f32::from(pixel[0]) + 0.587 * f32::from(pixel[1]) + 0.114 * f32::from(pixel[2]);
        data.push(luma);
    }
    Some(LumaPlane {
        width,
        height,
        data,
    })
}

/// Average the pixels of every `factor x factor` cell.
fn downscale(plane: &LumaPlane, factor: usize) -> LumaPlane {
    if factor <= 1 {
        return plane.clone();
    }
    let width = plane.width / factor;
    let height = plane.height / factor;
    let mut data = Vec::with_capacity(width * height);
    let area = (factor * factor) as f32;
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for dy in 0..factor {
                let row = (y * factor + dy) * plane.width + x * factor;
                for dx in 0..factor {
                    sum += plane.data[row + dx];
                }
            }
            data.push(sum / area);
        }
    }
    LumaPlane {
        width,
        height,
        data,
    }
}

/// Bilinear resample used for multi-scale crops and masks.
fn resample(plane: &LumaPlane, new_width: usize, new_height: usize) -> LumaPlane {
    let mut data = Vec::with_capacity(new_width * new_height);
    let step_x = plane.width as f32 / new_width as f32;
    let step_y = plane.height as f32 / new_height as f32;
    let max_x = (plane.width - 1) as f32;
    let max_y = (plane.height - 1) as f32;
    for y in 0..new_height {
        let src_y = ((y as f32 + 0.5) * step_y - 0.5).clamp(0.0, max_y);
        let y0 = src_y.floor() as usize;
        let y1 = (y0 + 1).min(plane.height - 1);
        let fy = src_y - y0 as f32;
        for x in 0..new_width {
            let src_x = ((x as f32 + 0.5) * step_x - 0.5).clamp(0.0, max_x);
            let x0 = src_x.floor() as usize;
            let x1 = (x0 + 1).min(plane.width - 1);
            let fx = src_x - x0 as f32;
            let top = plane.at(x0, y0) * (1.0 - fx) + plane.at(x1, y0) * fx;
            let bottom = plane.at(x0, y1) * (1.0 - fx) + plane.at(x1, y1) * fx;
            data.push(top * (1.0 - fy) + bottom * fy);
        }
    }
    LumaPlane {
        width: new_width,
        height: new_height,
        data,
    }
}

fn build_mask(width: usize, height: usize, boxes: &[(u32, u32, u32, u32)]) -> Vec<f32> {
    let mut mask = vec![1.0f32; width * height];
    for &(bx, by, bw, bh) in boxes {
        let x_end = (bx as usize + bw as usize).min(width);
        let y_end = (by as usize + bh as usize).min(height);
        for y in (by as usize).min(height)..y_end {
            for x in (bx as usize).min(width)..x_end {
                mask[y * width + x] = 0.0;
            }
        }
    }
    mask
}

struct Template {
    width: usize,
    height: usize,
    zero_mean: Vec<f32>,
    weights: Vec<f32>,
    weight_sum: f32,
    zero_sq: f32,
    masked: bool,
}

impl Template {
    fn new(plane: &LumaPlane, mask: &[f32], min_texture: f32) -> Option<Self> {
        let count = plane.width * plane.height;
        if count == 0 || mask.len() != count {
            return None;
        }
        let mut weight_sum = 0.0f32;
        let mut weighted_sum = 0.0f32;
        for (value, weight) in plane.data.iter().zip(mask.iter()) {
            weight_sum += *weight;
            weighted_sum += *value * *weight;
        }
        if weight_sum < 4.0 {
            return None;
        }
        let mean = weighted_sum / weight_sum;
        let zero_mean: Vec<f32> = plane.data.iter().map(|value| *value - mean).collect();
        let zero_sq: f32 = zero_mean
            .iter()
            .zip(mask.iter())
            .map(|(value, weight)| weight * value * value)
            .sum();
        if zero_sq / weight_sum < min_texture.max(1e-6) {
            return None;
        }
        Some(Self {
            width: plane.width,
            height: plane.height,
            zero_mean,
            masked: mask.iter().any(|weight| (*weight - 1.0).abs() > 1e-6),
            weights: mask.to_vec(),
            weight_sum,
            zero_sq,
        })
    }

    /// Normalized cross-correlation of this template at (ox, oy).
    fn score(&self, plane: &LumaPlane, ox: usize, oy: usize) -> f32 {
        let mut cross = 0.0f32;
        let mut window_sum = 0.0f32;
        let mut window_sq = 0.0f32;
        if !self.masked {
            for ty in 0..self.height {
                let start = (oy + ty) * plane.width + ox;
                let row = &plane.data[start..start + self.width];
                let template_row = &self.zero_mean[ty * self.width..ty * self.width + self.width];
                for (value, zero_mean) in row.iter().zip(template_row.iter()) {
                    cross += zero_mean * value;
                    window_sum += value;
                    window_sq += value * value;
                }
            }
        } else {
            for ty in 0..self.height {
                let row = (oy + ty) * plane.width + ox;
                let template_row = ty * self.width;
                for tx in 0..self.width {
                    let weight = self.weights[template_row + tx];
                    if weight == 0.0 {
                        continue;
                    }
                    let value = plane.data[row + tx];
                    cross += weight * self.zero_mean[template_row + tx] * value;
                    window_sum += weight * value;
                    window_sq += weight * value * value;
                }
            }
        }
        let variance = window_sq - (window_sum * window_sum) / self.weight_sum;
        if variance <= 1e-6 {
            return 0.0;
        }
        (cross / (self.zero_sq * variance).sqrt()).clamp(-1.0, 1.0)
    }
}

type Peak = (usize, usize, f32);

fn search(map: &LumaPlane, template: &Template) -> Option<(Vec<Peak>, f32)> {
    if map.width < template.width || map.height < template.height {
        return None;
    }
    let max_x = map.width - template.width;
    let max_y = map.height - template.height;
    let far = (template.width / 2).max(1);
    let mut peaks: Vec<Peak> = Vec::new();
    for oy in 0..=max_y {
        for ox in 0..=max_x {
            let score = template.score(map, ox, oy);
            if let Some(peak) = peaks
                .iter_mut()
                .find(|peak| peak.0.abs_diff(ox) < far && peak.1.abs_diff(oy) < far)
            {
                if score > peak.2 {
                    peak.0 = ox;
                    peak.1 = oy;
                    peak.2 = score;
                }
            } else if peaks.len() < 3 {
                peaks.push((ox, oy, score));
            } else if let Some(index) = peaks
                .iter()
                .enumerate()
                .min_by(|a, b| a.1 .2.total_cmp(&b.1 .2))
                .map(|(index, _)| index)
            {
                if score > peaks[index].2 {
                    peaks[index] = (ox, oy, score);
                }
            }
        }
    }
    if peaks.is_empty() {
        return None;
    }
    peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
    let second = peaks.get(1).map(|peak| peak.2).unwrap_or(f32::MIN);
    Some((peaks, second))
}

fn auto_coarse_factor(crop_width: usize, crop_height: usize) -> usize {
    let min_dim = crop_width.min(crop_height);
    let mut factor = 1usize;
    while factor < 4 && min_dim / (factor * 2) >= 16 {
        factor *= 2;
    }
    factor
}

/// Find the best full-resolution offset around one coarse candidate by
/// walking downhill on the correlation with halving step sizes.
fn refine_peak(
    map: &LumaPlane,
    template: &Template,
    base_x: i32,
    base_y: i32,
    radius: i32,
) -> (i32, i32, f32) {
    let max_x = (map.width - template.width) as i32;
    let max_y = (map.height - template.height) as i32;
    let mut x = base_x.clamp(0, max_x);
    let mut y = base_y.clamp(0, max_y);
    let mut score = template.score(map, x as usize, y as usize);
    let mut step = radius.max(1);
    loop {
        let mut moved = true;
        while moved {
            moved = false;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let next_x = (x + dx * step).clamp(0, max_x);
                    let next_y = (y + dy * step).clamp(0, max_y);
                    if next_x == x && next_y == y {
                        continue;
                    }
                    let candidate = template.score(map, next_x as usize, next_y as usize);
                    if candidate > score + 1e-6 {
                        x = next_x;
                        y = next_y;
                        score = candidate;
                        moved = true;
                    }
                }
            }
        }
        if step == 1 {
            break;
        }
        step = (step / 2).max(1);
    }
    (x, y, score)
}

fn locate_at_scale(
    map: &LumaPlane,
    crop: &LumaPlane,
    mask: &[f32],
    scale: f32,
    rotation: f32,
    config: &MapLocalizerConfig,
    gate: bool,
) -> Option<MapMatch> {
    if map.width < crop.width || map.height < crop.height {
        return None;
    }
    let factor = if config.coarse_factor > 0 {
        (config.coarse_factor as usize)
            .min(crop.width.max(1))
            .min(crop.height.max(1))
            .max(1)
    } else {
        auto_coarse_factor(crop.width, crop.height)
    };

    let coarse_map = downscale(map, factor);
    let coarse_crop = downscale(crop, factor);
    if coarse_crop.width == 0 || coarse_crop.height == 0 {
        return None;
    }
    let coarse_mask = if mask.iter().all(|weight| *weight > 0.0) {
        vec![1.0f32; coarse_crop.width * coarse_crop.height]
    } else {
        let mut values = Vec::with_capacity(coarse_crop.width * coarse_crop.height);
        for cy in 0..coarse_crop.height {
            for cx in 0..coarse_crop.width {
                let mut sum = 0.0;
                for dy in 0..factor {
                    for dx in 0..factor {
                        sum += mask[(cy * factor + dy) * crop.width + cx * factor + dx];
                    }
                }
                values.push(if sum * 2.0 >= (factor * factor) as f32 {
                    1.0
                } else {
                    0.0
                });
            }
        }
        values
    };
    let coarse_template = Template::new(&coarse_crop, &coarse_mask, config.min_texture)?;
    let (peaks, coarse_second) = search(&coarse_map, &coarse_template)?;

    // Refine every coarse candidate at full resolution inside the coarse
    // uncertainty window. A crop that is not aligned to the coarse grid can
    // score lower on its own coarse cell, so the second candidate must also be
    // checked before the winner is declared.
    let full_template = Template::new(crop, mask, config.min_texture)?;
    let radius = (factor * 2) as i32;
    let mut refined: Vec<(i32, i32, f32)> = Vec::with_capacity(peaks.len());
    for (peak_x, peak_y, _) in &peaks {
        let base_x = *peak_x as i32 * factor as i32;
        let base_y = *peak_y as i32 * factor as i32;
        refined.push(refine_peak(map, &full_template, base_x, base_y, radius));
    }
    refined.sort_by(|a, b| b.2.total_cmp(&a.2));
    // Distinct coarse peaks can walk downhill into the same full-resolution
    // maximum. A repeated position is the same match, not a rival candidate.
    let mut distinct: Vec<(i32, i32, f32)> = Vec::with_capacity(refined.len());
    for candidate in refined {
        let repeated = distinct
            .iter()
            .any(|kept| (kept.0 - candidate.0).abs() <= 2 && (kept.1 - candidate.1).abs() <= 2);
        if !repeated {
            distinct.push(candidate);
        }
    }
    let refined = distinct;
    let (best_x, best_y, best_score) = *refined.first()?;
    let refined_second = refined.get(1).map(|entry| entry.2).unwrap_or(f32::MIN);
    let second = refined_second.max(coarse_second);
    let margin = if second == f32::MIN {
        1.0
    } else {
        (best_score - second).clamp(-1.0, 1.0)
    };
    if gate && (best_score < config.min_score || margin < config.min_margin) {
        return None;
    }
    Some(MapMatch {
        x: best_x,
        y: best_y,
        center_x: best_x + (crop.width as i32) / 2,
        center_y: best_y + (crop.height as i32) / 2,
        width: crop.width as u32,
        height: crop.height as u32,
        scale,
        rotation,
        score: best_score,
        margin,
    })
}

/// Rotate the crop and its mask around the centre. Pixels whose source falls
/// outside the crop get weight 0, so the empty corners never score.
fn rotate_inputs(crop: &LumaPlane, mask: &[f32], degrees: f32) -> (LumaPlane, Vec<f32>) {
    let width = crop.width;
    let height = crop.height;
    let center_x = (width as f32 - 1.0) / 2.0;
    let center_y = (height as f32 - 1.0) / 2.0;
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    let mut data = vec![0.0f32; width * height];
    let mut rotated_mask = vec![0.0f32; width * height];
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
            let x0 = source_x.floor() as usize;
            let y0 = source_y.floor() as usize;
            let x1 = (x0 + 1).min(width - 1);
            let y1 = (y0 + 1).min(height - 1);
            let weight = mask[y0 * width + x0];
            if weight <= 0.0 {
                continue;
            }
            let fx = source_x - x0 as f32;
            let fy = source_y - y0 as f32;
            let value = crop.at(x0, y0) * (1.0 - fx) * (1.0 - fy)
                + crop.at(x1, y0) * fx * (1.0 - fy)
                + crop.at(x0, y1) * (1.0 - fx) * fy
                + crop.at(x1, y1) * fx * fy;
            data[y * width + x] = value;
            rotated_mask[y * width + x] = weight;
        }
    }
    (
        LumaPlane {
            width,
            height,
            data,
        },
        rotated_mask,
    )
}

fn scaled_inputs(crop: &LumaPlane, mask: &[f32], scale: f32) -> Option<(LumaPlane, Vec<f32>)> {
    if (scale - 1.0).abs() < 1e-3 {
        return Some((crop.clone(), mask.to_vec()));
    }
    let width = (crop.width as f32 * scale).round() as usize;
    let height = (crop.height as f32 * scale).round() as usize;
    if width < 8 || height < 8 {
        return None;
    }
    let scaled = resample(crop, width, height);
    let mask_plane = LumaPlane {
        width: crop.width,
        height: crop.height,
        data: mask.to_vec(),
    };
    let scaled_mask = resample(&mask_plane, width, height);
    let threshold = scaled_mask
        .data
        .iter()
        .map(|weight| if *weight >= 0.5 { 1.0 } else { 0.0 })
        .collect();
    Some((scaled, threshold))
}

/// Walk the rotation angle downhill on the score around the best match.
/// The step halves three times (4, 1.5, 0.5 degrees), so a coarse sweep
/// converges to the exact angle between its steps.
fn refine_rotation(
    map: &LumaPlane,
    crop: &LumaPlane,
    mask: &[f32],
    initial: MapMatch,
    config: &MapLocalizerConfig,
) -> MapMatch {
    let Some((scaled_crop, scaled_mask)) = scaled_inputs(crop, mask, initial.scale) else {
        return initial;
    };
    let mut best = initial;
    for step in [4.0f32, 1.5, 0.5] {
        let mut improved = true;
        let mut guard = 0;
        while improved && guard < 16 {
            improved = false;
            guard += 1;
            for direction in [-1.0f32, 1.0] {
                let angle = best.rotation + direction * step;
                if !angle.is_finite() || angle.abs() > 360.0 {
                    continue;
                }
                let (rotated, rotated_mask) = if angle.abs() < 1e-3 {
                    (scaled_crop.clone(), scaled_mask.clone())
                } else {
                    rotate_inputs(&scaled_crop, &scaled_mask, angle)
                };
                if let Some(found) = locate_at_scale(
                    map,
                    &rotated,
                    &rotated_mask,
                    best.scale,
                    angle,
                    config,
                    false,
                ) {
                    if found.score > best.score + 1e-4 {
                        best = found;
                        improved = true;
                    }
                }
            }
        }
    }
    best
}

/// Build a list of rotation angles from `start` to `end` (inclusive) with a
/// positive `step`, for example `rotation_sweep(-180.0, 180.0, 15.0)`.
/// Returns an empty list for a non-positive step or when `start > end`.
pub fn rotation_sweep(start: f32, end: f32, step: f32) -> Vec<f32> {
    if !start.is_finite() || !end.is_finite() || !step.is_finite() || step <= 0.0 || start > end {
        return Vec::new();
    }
    let mut angles = Vec::new();
    let mut current = start;
    while current <= end + 1e-4 && angles.len() < 3600 {
        angles.push(current);
        current += step;
    }
    angles
}

/// Find where the crop sits inside the map. Returns `None` when the crop does
/// not fit, has no texture, or has no unique match above the configured score.
pub fn locate_map_region(
    map: &RawImage,
    crop: &RawImage,
    config: &MapLocalizerConfig,
) -> Option<MapMatch> {
    let map_luma = to_luma(map)?;
    let crop_luma = to_luma(crop)?;
    if crop_luma.width < 8 || crop_luma.height < 8 {
        return None;
    }
    let mask = build_mask(crop_luma.width, crop_luma.height, &config.ignore_boxes);
    let covered: f32 = mask.iter().sum::<f32>() / mask.len() as f32;
    if covered < 0.2 {
        return None;
    }
    let scales = if config.scales.is_empty() {
        vec![1.0]
    } else {
        config.scales.clone()
    };
    let rotations = if config.rotations.is_empty() {
        vec![0.0]
    } else {
        config.rotations.clone()
    };
    let mut best: Option<MapMatch> = None;
    for scale in scales {
        if !(scale.is_finite() && scale > 0.05) {
            continue;
        }
        for rotation in &rotations {
            if !rotation.is_finite() {
                continue;
            }
            let Some((scaled_crop, scaled_mask)) = scaled_inputs(&crop_luma, &mask, scale) else {
                continue;
            };
            let (candidate_crop, candidate_mask) = if rotation.abs() < 1e-3 {
                (scaled_crop, scaled_mask)
            } else {
                rotate_inputs(&scaled_crop, &scaled_mask, *rotation)
            };
            let Some(found) = locate_at_scale(
                &map_luma,
                &candidate_crop,
                &candidate_mask,
                scale,
                *rotation,
                config,
                !config.refine_rotation,
            ) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|current| found.score > current.score)
            {
                best = Some(found);
            }
        }
    }
    let best = best?;
    if !config.refine_rotation {
        return Some(best);
    }
    let refined = refine_rotation(&map_luma, &crop_luma, &mask, best, config);
    if refined.score < config.min_score || refined.margin < config.min_margin {
        return None;
    }
    Some(refined)
}
