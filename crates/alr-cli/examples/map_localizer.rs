//! Locate a crop of a map (for example a mini-map with the player marker)
//! inside the full map image.
//!
//! Usage:
//!   cargo run -p alr-cli --example map_localizer -- <full-map.png> <crop.png> [options]
//!
//! Options:
//!   --scales 1,0.5,2      zoom factors to try for the crop (default: 1)
//!   --rotations 0,-90,90  rotation angles in degrees to try (default: 0);
//!                         or a sweep like -180..180..15
//!   --ignore x,y,w,h      ignore this box in crop pixels (marker overlay); repeatable
//!   --min-score 0.6       minimum correlation accepted as a match
//!   --refine-rotation     refine the best angle around the winner

use alr_perception::image::RawImage;
use alr_perception::map_localizer::{locate_map_region, rotation_sweep, MapLocalizerConfig};
use anyhow::{bail, Context, Result};
use image::GenericImageView;
use std::path::Path;

fn load(path: &Path) -> Result<RawImage> {
    let opened = image::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let (width, height) = opened.dimensions();
    let rgba = opened.to_rgba8().into_raw();
    Ok(RawImage::new(width, height, rgba))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        bail!("usage: map_localizer <full-map> <crop> [--scales 1,0.5] [--ignore x,y,w,h]");
    }
    let map = load(Path::new(&args[0]))?;
    let crop = load(Path::new(&args[1]))?;
    let mut config = MapLocalizerConfig::default();
    let mut index = 2;
    while index < args.len() {
        let value = args.get(index + 1);
        match args[index].as_str() {
            "--scales" => {
                let list = value.context("--scales needs a value")?;
                config.scales = list
                    .split(',')
                    .filter(|item| !item.trim().is_empty())
                    .map(|item| item.trim().parse::<f32>())
                    .collect::<Result<Vec<_>, _>>()
                    .context("--scales must be comma separated numbers")?;
            }
            "--rotations" => {
                let list = value.context("--rotations needs a value")?;
                config.rotations = if list.contains("..") {
                    let parts: Vec<&str> = list.split("..").collect();
                    if parts.len() != 3 {
                        bail!("--rotations range must be start..end..step");
                    }
                    let start: f32 = parts[0].trim().parse().context("bad range start")?;
                    let end: f32 = parts[1].trim().parse().context("bad range end")?;
                    let step: f32 = parts[2].trim().parse().context("bad range step")?;
                    let angles = rotation_sweep(start, end, step);
                    if angles.is_empty() {
                        bail!("--rotations range is empty");
                    }
                    angles
                } else {
                    list.split(',')
                        .filter(|item| !item.trim().is_empty())
                        .map(|item| item.trim().parse::<f32>())
                        .collect::<Result<Vec<_>, _>>()
                        .context("--rotations must be comma separated degrees")?
                };
            }
            "--ignore" => {
                let list = value.context("--ignore needs a value")?;
                let parts: Vec<u32> = list
                    .split(',')
                    .map(|item| item.trim().parse::<u32>())
                    .collect::<Result<Vec<_>, _>>()
                    .context("--ignore must be x,y,w,h")?;
                if parts.len() != 4 {
                    bail!("--ignore must be x,y,w,h");
                }
                config
                    .ignore_boxes
                    .push((parts[0], parts[1], parts[2], parts[3]));
            }
            "--refine-rotation" => {
                config.refine_rotation = true;
            }
            "--min-score" => {
                let list = value.context("--min-score needs a value")?;
                config.min_score = list
                    .parse::<f32>()
                    .context("--min-score must be a number")?;
            }
            other => bail!("unknown option {other}"),
        }
        index += 2;
    }

    match locate_map_region(&map, &crop, &config) {
        Some(found) => {
            println!(
                "match x={} y={} width={} height={} center=({}, {}) scale={} score={:.3} margin={:.3}",
                found.x,
                found.y,
                found.width,
                found.height,
                found.center_x,
                found.center_y,
                found.scale,
                found.score,
                found.margin
            );
            Ok(())
        }
        None => {
            println!("no match");
            Ok(())
        }
    }
}
