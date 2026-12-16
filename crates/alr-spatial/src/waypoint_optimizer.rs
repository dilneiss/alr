//! ALR deterministic multi-destination waypoint optimizer.
//!
//! This module solves an **open** point-to-point route from one origin
//! through all requested waypoints. Costs are Euclidean distances in the
//! caller's own coordinate plane. No streets, traffic, waterway access,
//! time or GPS are inferred. It never returns fictional travel times.
//!
//! Up to 15 waypoints: Held-Karp dynamic programming, exact optimum.
//! 16..=150 waypoints: deterministic multistart nearest-neighbour and
//! open-route 2-opt (adapted from ALR CityRouteOptimizer), always no worse
//! than the input order. No return journey to the origin is assumed.

/// Immutable outcome. Indices refer to the order supplied in `waypoints`.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizedWaypoints {
    pub order: Vec<usize>,
    pub total_distance: f64,
    pub input_distance: f64,
    pub exact: bool,
    pub algorithm: &'static str,
}

const MAX_STOPS: usize = 150;
const MAX_EXACT_STOPS: usize = 15;
const EPS: f64 = 1e-9;

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn length(order: &[usize], table: &[Vec<f64>], start: usize) -> f64 {
    let mut previous = start;
    let mut total = 0.0;
    for &next in order {
        total += table[previous][next];
        previous = next;
    }
    total
}

/// True shortest **open** path via Held-Karp. Memory O(n*2^n).
fn exact_order(table: &[Vec<f64>], n: usize) -> Vec<usize> {
    let states = 1usize << n;
    let mut costs = vec![f64::INFINITY; states * n];
    let mut previous = vec![u8::MAX; states * n];
    for i in 0..n {
        costs[(1usize << i) * n + i] = table[n][i];
    }
    for mask in 1..states {
        for last in 0..n {
            if mask & (1 << last) == 0 {
                continue;
            }
            let base = costs[mask * n + last];
            if !base.is_finite() {
                continue;
            }
            for (next, &distance_to_next) in table[last].iter().take(n).enumerate() {
                if mask & (1 << next) != 0 {
                    continue;
                }
                let new_mask = mask | (1 << next);
                let index = new_mask * n + next;
                let candidate = base + distance_to_next;
                if candidate + EPS < costs[index] {
                    costs[index] = candidate;
                    previous[index] = last as u8;
                }
            }
        }
    }
    let all = states - 1;
    let last = (0..n)
        .min_by(|&a, &b| costs[all * n + a].total_cmp(&costs[all * n + b]))
        .expect("validated nonempty waypoints");
    let mut order = Vec::with_capacity(n);
    let mut mask = all;
    let mut cursor = last;
    loop {
        order.push(cursor);
        let previous_stop = previous[mask * n + cursor];
        mask &= !(1 << cursor);
        if mask == 0 {
            break;
        }
        cursor = usize::from(previous_stop);
    }
    order.reverse();
    order
}

fn nearest_neighbor(table: &[Vec<f64>], n: usize, first: Option<usize>) -> Vec<usize> {
    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut current = n;
    if let Some(i) = first {
        visited[i] = true;
        order.push(i);
        current = i;
    }
    while order.len() < n {
        let next = (0..n)
            .filter(|&i| !visited[i])
            .min_by(|&a, &b| {
                table[current][a]
                    .total_cmp(&table[current][b])
                    .then_with(|| a.cmp(&b))
            })
            .expect("at least one stop remains");
        visited[next] = true;
        order.push(next);
        current = next;
    }
    order
}

/// Open-route 2-opt: only the two boundary edges change when a segment
/// is reversed, because the Euclidean cost matrix is symmetric.
fn improve_two_opt(route: &mut [usize], table: &[Vec<f64>], start: usize) {
    if route.len() < 3 {
        return;
    }
    for _ in 0..24 {
        let mut improved = false;
        for i in 0..route.len() - 1 {
            for j in i + 1..route.len() {
                let left = if i == 0 { start } else { route[i - 1] };
                let a = route[i];
                let b = route[j];
                let original = table[left][a]
                    + if j + 1 < route.len() {
                        table[b][route[j + 1]]
                    } else {
                        0.0
                    };
                let swapped = table[left][b]
                    + if j + 1 < route.len() {
                        table[a][route[j + 1]]
                    } else {
                        0.0
                    };
                if swapped + EPS < original {
                    route[i..=j].reverse();
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

/// Solve the shortest ordering from the given position through all points.
///
/// Returns an error for non-finite or out-of-range coordinates, an empty
/// list or more than 150 stops. The caller owns ID and entitlement checks.
pub fn optimize_open_waypoints(
    origin: (f64, f64),
    waypoints: &[(f64, f64)],
) -> Result<OptimizedWaypoints, &'static str> {
    let n = waypoints.len();
    if n == 0 || n > MAX_STOPS {
        return Err("waypoint count must be between 1 and 150");
    }
    let valid = |p: (f64, f64)| {
        p.0.is_finite() && p.1.is_finite() && p.0.abs() <= 16_384.0 && p.1.abs() <= 16_384.0
    };
    if !valid(origin) || waypoints.iter().any(|&point| !valid(point)) {
        return Err("waypoint coordinates outside the supported world");
    }
    let mut all = waypoints.to_vec();
    all.push(origin);
    let mut table = vec![vec![0.0; n + 1]; n + 1];
    for i in 0..=n {
        for j in i + 1..=n {
            let d = distance(all[i], all[j]);
            table[i][j] = d;
            table[j][i] = d;
        }
    }
    let original_order: Vec<usize> = (0..n).collect();
    let input_distance = length(&original_order, &table, n);
    let (order, exact, algorithm) = if n <= MAX_EXACT_STOPS {
        (exact_order(&table, n), true, "alr_held_karp_open_exact")
    } else {
        let mut best = original_order.clone();
        let mut best_distance = input_distance;
        let mut candidates = vec![None];
        // Try the closest, second, third, fifth and eighth starting points
        // as well as the user's original order.
        let mut nearest: Vec<usize> = (0..n).collect();
        nearest.sort_by(|&a, &b| table[n][a].total_cmp(&table[n][b]).then_with(|| a.cmp(&b)));
        for position in [0usize, 1, 2, 4, 7] {
            if position < n {
                candidates.push(Some(nearest[position]));
            }
        }
        for first in candidates {
            let mut route = nearest_neighbor(&table, n, first);
            improve_two_opt(&mut route, &table, n);
            let candidate_distance = length(&route, &table, n);
            if candidate_distance + EPS < best_distance {
                best_distance = candidate_distance;
                best = route;
            }
        }
        improve_two_opt(&mut best, &table, n);
        (best, false, "alr_multistart_nearest_2opt_open")
    };
    let total_distance = length(&order, &table, n);
    Ok(OptimizedWaypoints {
        order,
        total_distance,
        input_distance,
        exact,
        algorithm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute_force(origin: (f64, f64), items: &[(f64, f64)]) -> f64 {
        fn walk(previous: (f64, f64), items: &[(f64, f64)], used: u64, total: f64, best: &mut f64) {
            if used.count_ones() as usize == items.len() {
                *best = best.min(total);
                return;
            }
            for (index, &point) in items.iter().enumerate() {
                if used & (1 << index) == 0 {
                    walk(
                        point,
                        items,
                        used | (1 << index),
                        total + distance(previous, point),
                        best,
                    );
                }
            }
        }
        let mut best = f64::INFINITY;
        walk(origin, items, 0, 0.0, &mut best);
        best
    }

    #[test]
    fn exact_matches_brute_force_on_nontrivial_geometry() {
        let origin = (13.0, -7.0);
        for size in 1..=7 {
            let points: Vec<_> = (0..size)
                .map(|i| ((i * 47 % 83) as f64 - 34.0, (i * 31 % 91) as f64 - 45.0))
                .collect();
            let output = optimize_open_waypoints(origin, &points).unwrap();
            assert_eq!(output.order.len(), points.len());
            assert!(output.exact);
            assert!((output.total_distance - brute_force(origin, &points)).abs() < 1e-7);
            assert!(output.total_distance <= output.input_distance + 1e-7);
        }
    }

    #[test]
    fn one_stop_and_duplicate_positions_are_supported() {
        let single = optimize_open_waypoints((0.0, 0.0), &[(3.0, 4.0)]).unwrap();
        assert_eq!(single.order, vec![0]);
        assert_eq!(single.total_distance, 5.0);
        let duplicates = optimize_open_waypoints((0.0, 0.0), &[(5.0, 2.0), (5.0, 2.0)]).unwrap();
        assert_eq!(duplicates.order.len(), 2);
        assert_eq!(duplicates.total_distance, 29f64.sqrt());
    }

    #[test]
    fn heuristic_uses_every_stop_and_never_worsens_original() {
        let points: Vec<_> = (0..150)
            .map(|i| ((i * 47 % 293) as f64 - 146.0, (i * 73 % 311) as f64 - 155.0))
            .collect();
        let output = optimize_open_waypoints((-80.0, 40.0), &points).unwrap();
        assert!(!output.exact);
        assert_eq!(output.order.len(), points.len());
        let mut sorted = output.order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..points.len()).collect::<Vec<_>>());
        assert!(output.total_distance <= output.input_distance + 1e-7);
        assert_eq!(
            output,
            optimize_open_waypoints((-80.0, 40.0), &points).unwrap()
        );
    }

    #[test]
    fn input_is_bounded_and_finite() {
        assert!(optimize_open_waypoints((0.0, 0.0), &[]).is_err());
        assert!(optimize_open_waypoints((f64::NAN, 0.0), &[(1.0, 0.0)]).is_err());
        assert!(optimize_open_waypoints((0.0, 0.0), &[(f64::INFINITY, 0.0)]).is_err());
        assert!(optimize_open_waypoints((0.0, 0.0), &vec![(0.0, 0.0); 151]).is_err());
    }
}
