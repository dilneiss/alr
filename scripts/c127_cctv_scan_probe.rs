//! Standalone development probe; no production integration or gate credit.
//! Mirrors the existing scan kernel, then compares an exact block-skip variant.
use std::{hint::black_box, time::Instant};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Cell {
    count: u16,
    min_x: u16,
    max_x: u16,
    min_y: u16,
    max_y: u16,
}

fn baseline(
    curr: &[u8],
    prev: &[u8],
    w: usize,
    h: usize,
    threshold: u8,
    cells: &mut [Cell],
) -> usize {
    let grid_w = w.div_ceil(4);
    assert_eq!(cells.len(), grid_w * h.div_ceil(4));
    cells.fill(Cell::default());
    let thresh_sum = threshold as i16 * 3;
    let (mut count, mut x, mut y, mut gy_offset) = (0, 0, 0, 0);
    let (curr_chunks, _) = curr.as_chunks::<4>();
    let (prev_chunks, _) = prev.as_chunks::<4>();
    for (a, b) in curr_chunks.iter().zip(prev_chunks.iter()) {
        let dr = (a[0] as i16 - b[0] as i16).abs();
        let dg = (a[1] as i16 - b[1] as i16).abs();
        let db = (a[2] as i16 - b[2] as i16).abs();
        if dr + dg + db >= thresh_sum {
            let idx = gy_offset + (x >> 2);
            if idx < cells.len() {
                let cell = &mut cells[idx];
                if cell.count == 0 {
                    cell.min_x = x as u16;
                    cell.max_x = x as u16;
                    cell.min_y = y as u16;
                    cell.max_y = y as u16;
                } else {
                    cell.min_x = cell.min_x.min(x as u16);
                    cell.max_x = cell.max_x.max(x as u16);
                    cell.min_y = cell.min_y.min(y as u16);
                    cell.max_y = cell.max_y.max(y as u16);
                }
                cell.count += 1;
                count += 1;
            }
        }
        x += 1;
        if x == w {
            x = 0;
            y += 1;
            gy_offset = (y >> 2) * grid_w;
        }
    }
    count
}

fn block_scan(
    curr: &[u8],
    prev: &[u8],
    w: usize,
    h: usize,
    threshold: u8,
    cells: &mut [Cell],
) -> usize {
    let grid_w = w.div_ceil(4);
    assert_eq!(cells.len(), grid_w * h.div_ceil(4));
    cells.fill(Cell::default());
    let thresh_sum = threshold as i16 * 3;
    let mut count = 0;
    for (y, (a_row, b_row)) in curr.chunks(w * 4).zip(prev.chunks(w * 4)).enumerate() {
        let gy_offset = (y >> 2) * grid_w;
        for (block, (a, b)) in a_row.chunks(64).zip(b_row.chunks(64)).enumerate() {
            // Identical bytes prove zero RGB distance, but only a positive
            // threshold permits skipping. Alpha-only changes use exact RGB.
            if threshold != 0 && a == b {
                continue;
            }
            let (a_pixels, _) = a.as_chunks::<4>();
            let (b_pixels, _) = b.as_chunks::<4>();
            for (offset, (a, b)) in a_pixels.iter().zip(b_pixels).enumerate() {
                let dr = (a[0] as i16 - b[0] as i16).abs();
                let dg = (a[1] as i16 - b[1] as i16).abs();
                let db = (a[2] as i16 - b[2] as i16).abs();
                if dr + dg + db >= thresh_sum {
                    let x = block * 16 + offset;
                    let idx = gy_offset + (x >> 2);
                    if idx < cells.len() {
                        let cell = &mut cells[idx];
                        if cell.count == 0 {
                            cell.min_x = x as u16;
                            cell.max_x = x as u16;
                            cell.min_y = y as u16;
                            cell.max_y = y as u16;
                        } else {
                            cell.min_x = cell.min_x.min(x as u16);
                            cell.max_x = cell.max_x.max(x as u16);
                            cell.min_y = cell.min_y.min(y as u16);
                            cell.max_y = cell.max_y.max(y as u16);
                        }
                        cell.count += 1;
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

fn row_scan(
    curr: &[u8],
    prev: &[u8],
    w: usize,
    h: usize,
    threshold: u8,
    cells: &mut [Cell],
) -> usize {
    let grid_w = w.div_ceil(4);
    assert_eq!(cells.len(), grid_w * h.div_ceil(4));
    cells.fill(Cell::default());
    let thresh_sum = threshold as i16 * 3;
    let mut count = 0;
    for (y, (a_row, b_row)) in curr.chunks(w * 4).zip(prev.chunks(w * 4)).enumerate() {
        let gy_offset = (y >> 2) * grid_w;
        {
            let (a, b) = (a_row, b_row);
            // Identical bytes prove zero RGB distance, but only a positive
            // threshold permits skipping. Alpha-only changes use exact RGB.
            if threshold != 0 && a == b {
                continue;
            }
            let (a_pixels, _) = a.as_chunks::<4>();
            let (b_pixels, _) = b.as_chunks::<4>();
            for (offset, (a, b)) in a_pixels.iter().zip(b_pixels).enumerate() {
                let dr = (a[0] as i16 - b[0] as i16).abs();
                let dg = (a[1] as i16 - b[1] as i16).abs();
                let db = (a[2] as i16 - b[2] as i16).abs();
                if dr + dg + db >= thresh_sum {
                    let x = offset;
                    let idx = gy_offset + (x >> 2);
                    if idx < cells.len() {
                        let cell = &mut cells[idx];
                        if cell.count == 0 {
                            cell.min_x = x as u16;
                            cell.max_x = x as u16;
                            cell.min_y = y as u16;
                            cell.max_y = y as u16;
                        } else {
                            cell.min_x = cell.min_x.min(x as u16);
                            cell.max_x = cell.max_x.max(x as u16);
                            cell.min_y = cell.min_y.min(y as u16);
                            cell.max_y = cell.max_y.max(y as u16);
                        }
                        cell.count += 1;
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

fn input(w: usize, h: usize, mode: usize) -> (Vec<u8>, Vec<u8>) {
    let prev = vec![20; w * h * 4];
    let mut curr = prev.clone();
    let mut state = 7u32;
    for (i, pixel) in curr.chunks_exact_mut(4).enumerate() {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        match mode {
            0 => {}
            1 if i % w >= w / 4 && i % w < w / 2 && i / w >= h / 4 && i / w < h / 2 => {
                pixel[..3].fill(200)
            }
            2 => {
                for (j, v) in pixel.iter_mut().enumerate() {
                    *v = (state >> (j * 8)) as u8;
                }
            }
            3 => pixel[3] = 255,
            4 => {
                pixel[0] = 80;
            } // exact threshold boundary for 20
            5 if state % 19 == 0 => pixel[..3].fill(255),
            _ => {}
        }
    }
    (curr, prev)
}

fn main() {
    let mut checked = 0;
    for (w, h) in [
        (1, 1),
        (3, 7),
        (4, 4),
        (15, 9),
        (16, 16),
        (17, 13),
        (63, 31),
        (320, 240),
        (321, 241),
    ] {
        for mode in 0..6 {
            let (a, b) = input(w, h, mode);
            for threshold in [0, 1, 19, 20, 21, 127, 255] {
                let mut x = vec![Cell::default(); w.div_ceil(4) * h.div_ceil(4)];
                let mut y = x.clone();
                let mut z = x.clone();
                let old = baseline(&a, &b, w, h, threshold, &mut x);
                let row = row_scan(&a, &b, w, h, threshold, &mut z);
                assert_eq!((old, &x), (row, &z));
                let new = block_scan(&a, &b, w, h, threshold, &mut y);
                assert_eq!(
                    (old, x),
                    (new, y),
                    "{w}x{h} mode={mode} threshold={threshold}"
                );
                checked += 1;
            }
        }
    }
    println!("parity_cases={checked}");
    for mode in [0, 1, 2, 3, 5] {
        let (w, h) = (320usize, 240usize);
        let (a, b) = input(w, h, mode);
        let mut cells = vec![Cell::default(); w.div_ceil(4) * h.div_ceil(4)];
        let mut old = Vec::new();
        let mut new = Vec::new();
        let mut rows = Vec::new();
        // Alternating paired order; report medians, not fastest samples.
        for pair in 0..11 {
            for variant in if pair % 2 == 0 { [0, 1, 2] } else { [2, 1, 0] } {
                let start = Instant::now();
                for _ in 0..20 {
                    let n = if variant == 0 {
                        baseline(
                            black_box(&a),
                            black_box(&b),
                            w,
                            h,
                            20,
                            black_box(&mut cells),
                        )
                    } else if variant == 1 {
                        block_scan(
                            black_box(&a),
                            black_box(&b),
                            w,
                            h,
                            20,
                            black_box(&mut cells),
                        )
                    } else {
                        row_scan(
                            black_box(&a),
                            black_box(&b),
                            w,
                            h,
                            20,
                            black_box(&mut cells),
                        )
                    };
                    black_box(n);
                    black_box(&cells);
                }
                let us = start.elapsed().as_secs_f64() * 1e6 / 20.0;
                if variant == 0 {
                    old.push(us)
                } else if variant == 1 {
                    new.push(us)
                } else {
                    rows.push(us)
                }
            }
        }
        old.sort_by(f64::total_cmp);
        new.sort_by(f64::total_cmp);
        rows.sort_by(f64::total_cmp);
        println!(
            "mode={mode} baseline_us={:.3} block_us={:.3} ratio={:.3} row_us={:.3} row_ratio={:.3}",
            old[5],
            new[5],
            new[5] / old[5],
            rows[5],
            rows[5] / old[5]
        );
    }
}
