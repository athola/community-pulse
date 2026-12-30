//! Force-directed layout for small graphs.

use std::f64::consts::TAU;

const STEPS: usize = 300;
/// Pull toward the centre, which keeps unconnected nodes in view.
const GRAVITY: f64 = 0.6;

/// Places `count` nodes in a `width` by `height` box, `margin` from its edges.
///
/// The result depends only on the arguments, so a graph looks the same each
/// time it is drawn.
pub fn layout(
    count: usize,
    edges: &[(usize, usize)],
    (width, height): (f64, f64),
    margin: f64,
) -> Vec<(f64, f64)> {
    let mut at: Vec<(f64, f64)> = (0..count)
        .map(|i| {
            // A spiral. On a circle, groups of equal size can balance each other
            // and stay entangled.
            let turn = i as f64 / count as f64;
            let (x, y) = (turn * TAU).sin_cos();
            (x * (1.0 + turn), y * (1.0 + turn))
        })
        .collect();
    let spacing = (1.0 / count.max(1) as f64).sqrt();

    for step in 0..STEPS {
        let mut push: Vec<(f64, f64)> = at
            .iter()
            .map(|&(x, y)| (-x * GRAVITY, -y * GRAVITY))
            .collect();
        for a in 0..count {
            for b in a + 1..count {
                let (dx, dy, distance) = offset(at[a], at[b]);
                let force = spacing * spacing / distance;
                nudge(&mut push, a, b, dx * force, dy * force);
            }
        }
        for &(a, b) in edges {
            let (dx, dy, distance) = offset(at[a], at[b]);
            let force = -distance * distance / spacing;
            nudge(&mut push, a, b, dx * force, dy * force);
        }
        let max_move = 0.1 * (1.0 - step as f64 / STEPS as f64);
        for (p, (dx, dy)) in at.iter_mut().zip(push) {
            let length = dx.hypot(dy).max(1e-9);
            let scale = length.min(max_move) / length;
            p.0 += dx * scale;
            p.1 += dy * scale;
        }
    }

    let xs = fit(at.iter().map(|p| p.0), width, margin);
    let ys = fit(at.iter().map(|p| p.1), height, margin);
    xs.into_iter().zip(ys).collect()
}

/// Unit vector from `b` to `a`, and the distance between them.
fn offset(a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64) {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    let distance = dx.hypot(dy).max(0.01);
    (dx / distance, dy / distance, distance)
}

fn nudge(push: &mut [(f64, f64)], a: usize, b: usize, dx: f64, dy: f64) {
    push[a].0 += dx;
    push[a].1 += dy;
    push[b].0 -= dx;
    push[b].1 -= dy;
}

/// Stretches values to span `size` less the margins, or centres them if equal.
fn fit(values: impl Iterator<Item = f64> + Clone, size: f64, margin: f64) -> Vec<f64> {
    let min = values.clone().fold(f64::INFINITY, f64::min);
    let span = values.clone().fold(f64::NEG_INFINITY, f64::max) - min;
    values
        .map(|v| {
            if span < 1e-6 {
                size / 2.0
            } else {
                margin + (v - min) / span * (size - 2.0 * margin)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: (f64, f64) = (360.0, 440.0);

    fn assert_readable(points: &[(f64, f64)], (width, height): (f64, f64)) {
        for (i, a) in points.iter().enumerate() {
            assert!((0.0..=width).contains(&a.0) && (0.0..=height).contains(&a.1));
            for b in &points[i + 1..] {
                let gap = (a.0 - b.0).hypot(a.1 - b.1);
                assert!(gap > 44.0, "nodes {gap:.0} apart are too close to tap");
            }
        }
    }

    #[test]
    fn handles_tiny_graphs() {
        assert!(layout(0, &[], PHONE, 40.0).is_empty());
        assert_eq!(layout(1, &[], PHONE, 40.0), [(180.0, 220.0)]);
        assert_readable(&layout(2, &[(0, 1)], PHONE, 40.0), PHONE);
    }

    #[test]
    fn linked_topics_are_closer_than_others() {
        // Two groups of three. A square box, so that no direction is stretched.
        let edges = [(0, 2), (2, 4), (0, 4), (1, 3), (3, 5), (1, 5)];
        let at = layout(6, &edges, (400.0, 400.0), 40.0);
        let gap = |a: usize, b: usize| (at[a].0 - at[b].0).hypot(at[a].1 - at[b].1);
        let farthest_linked = edges.iter().map(|&(a, b)| gap(a, b)).fold(0.0, f64::max);
        for a in [0, 2, 4] {
            for b in [1, 3, 5] {
                assert!(gap(a, b) > farthest_linked, "{a} and {b} are not linked");
            }
        }
    }

    #[test]
    fn ten_topics_stay_tappable_on_a_phone() {
        let star: Vec<_> = (1..10).map(|i| (0, i)).collect();
        let complete: Vec<_> = (0..10)
            .flat_map(|a| (a + 1..10).map(move |b| (a, b)))
            .collect();
        let sparse = [(0, 1), (1, 2), (2, 3), (5, 6)];
        for edges in [&star[..], &complete, &sparse, &[]] {
            assert_readable(&layout(10, edges, PHONE, 40.0), PHONE);
        }
    }
}
