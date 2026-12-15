# Map localizer

`alr_perception::map_localizer` finds where a photo of part of a map sits
inside the full map. Give it the full map image and a crop (for example a
mini-map with the player marker). It returns the top-left pixel, the centre
pixel, the zoom used and the correlation score.

## Try it

```sh
# Full map and crop at the same zoom
cargo run -p alr-cli --example map_localizer -- map.png crop.png

# Ignore the marker overlay inside the crop (x,y,w,h in crop pixels)
cargo run -p alr-cli --example map_localizer -- map.png crop.png --ignore 180,120,40,40

# Try several zoom levels of the map (crop enlarged 2x, or reduced 2x)
cargo run -p alr-cli --example map_localizer -- map.png crop.png --scales 0.5,1,2

# Try rotated crops (solid mini-map rotated by the game)
cargo run -p alr-cli --example map_localizer -- map.png crop.png --rotations 0,-90,90

# Sweep a full turn when the minimap angle is unknown (start..end..step)
cargo run -p alr-cli --example map_localizer -- map.png crop.png --rotations -180..180..15

# Measure accuracy on synthetic maps
cargo run -p alr-cli --example map_localizer_bench -- 200
```

Output example:

```
match x=120 y=60 width=64 height=48 center=(152, 84) scale=1 score=1.000 margin=0.798
no match
```

## How it works

1. Both images become grayscale brightness planes.
2. A coarse pass averages pixels in blocks and searches every position.
3. The best three coarse candidates are refined at full resolution.
4. Each score is a normalized cross-correlation, so brightness and contrast
   changes do not break the match.
5. Boxes listed in `ignore_boxes` get zero weight. A marker drawn on the crop
   (an hourglass or a player arrow) does not have to exist on the full map.
6. The result is `None` when the score is below `min_score` (0.6), when the
   gap to the second candidate is below `min_margin` (0.10), or when the crop
   does not fit, is too small or has no texture.

## Measured on synthetic maps

\`map_localizer_bench\` runs 50 random crops per scenario (8 for the large
map) on synthetic maps with non-periodic blocks and a lake. Times are from a
release build on a desktop CPU:

| Scenario | Exact | Near (±1 px) | Wrong | Abstained | Accuracy | Avg time |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| plain (420x300 map, 96x72 crop) | 50 | 0 | 0 | 0 | 100.0% | 5.3 ms |
| hourglass marker + ignore box | 50 | 0 | 0 | 0 | 100.0% | 10.2 ms |
| brightness shift (0.75x + 18) | 50 | 0 | 0 | 0 | 100.0% | 4.0 ms |
| pixel noise (±8) | 50 | 0 | 0 | 0 | 100.0% | 6.1 ms |
| rotation 90° (listed) | 50 | 0 | 0 | 0 | 100.0% | 11.8 ms |
| half-resolution crop, scale 2x | 13 | 37 | 0 | 0 | 100.0% | 6.1 ms |
| large marker overlay + ignore box (20% of crop) | 50 | 0 | 0 | 0 | 100.0% | 9.2 ms |
| plain, large map (1600x1200, 240x180 crop) | 8/8 | 0 | 0 | 0 | 100.0% | 293 ms |

Zero wrong answers in every scenario. Four engine rules keep this result:

- \`min_texture\` (default 4.0) abstains on flat crops that carry no pattern.
- Distinct coarse peaks that converge to the same full-resolution position are
  counted once, so a repeated route to one match is not a rival candidate.
- The coarse factor is capped at 4. Depth 8 lost the true peak when the crop
  offset was not a multiple of the coarse cell (up to 6 px of misalignment on
  fine texture), so large maps search at factor 4 and stay exact.
- Templates without an ignore box take a branch-free scoring path over row
  slices. This cut the time per crop by about 2.5 times (large map: 798 ms to
  293 ms; plain: 12.8 ms to 5.3 ms) with the same scores.

## Limits

- The crop must have the same zoom as the map, or list the zoom in `scales`.
- Rotation is searched only for the angles listed in `rotations`. Any angle works (tested at 30° in `map_localizer_tests.rs`); a 90° test also exists. The `rotation_sweep(start, end, step)` helper builds that list in code. With `refine_rotation: true` (CLI `--refine-rotation`), the engine walks the angle around the winner and recovers the exact angle between sweep steps.
- Very large maps cost memory and time: the coarse pass scans every coarse
  position and the refinement scans a small window per candidate.
- Tests only use synthetic maps. Validate on real map images before relying on
  the output.
