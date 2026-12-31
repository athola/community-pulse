//! Force-directed layout for small graphs.

use std::f64::consts::TAU;

const STEPS: usize = 300;
/// Pull toward the centre, which keeps unconnected nodes near the others.
const GRAVITY: f64 = 0.6;
/// Space between the nodes and the edges of the drawing, for circles and labels.
const MARGIN: f64 = 48.0;
/// Least distance between two nodes. On a phone 360 px wide the drawing is 328 px
/// wide, so this is just over 44 px, the smallest target that is easy to tap.
pub const MIN_GAP: f64 = 49.0;
/// More than enough for 20 nodes on a phone. More nodes may not fit at all.
const SEPARATION_STEPS: usize = 500;

/// Places `count` nodes in a `width` by `height` box.
///
/// The result depends only on the arguments, so a graph looks the same each
/// time it is drawn.
pub fn layout(
    count: usize,
    edges: &[(usize, usize)],
    (width, height): (f64, f64),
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

    let xs = fit(at.iter().map(|p| p.0), width);
    let ys = fit(at.iter().map(|p| p.1), height);
    let mut at: Vec<_> = xs.into_iter().zip(ys).collect();
    separate(&mut at, (width, height));
    at
}

/// Moves nodes that are too close away from each other.
fn separate(at: &mut [(f64, f64)], (width, height): (f64, f64)) {
    for _ in 0..SEPARATION_STEPS {
        let mut settled = true;
        for a in 0..at.len() {
            for b in a + 1..at.len() {
                let (dx, dy, distance) = offset(at[a], at[b]);
                if distance < MIN_GAP {
                    settled = false;
                    // A little more, or the last steps would take forever.
                    let push = (MIN_GAP - distance) / 2.0 + 0.1;
                    nudge(at, a, b, dx * push, dy * push);
                }
            }
        }
        if settled {
            return;
        }
        for (x, y) in at.iter_mut() {
            *x = x.clamp(MARGIN, width - MARGIN);
            *y = y.clamp(MARGIN, height - MARGIN);
        }
    }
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
///
/// This is what keeps nodes in view. Each axis is stretched by itself.
fn fit(values: impl Iterator<Item = f64> + Clone, size: f64) -> Vec<f64> {
    let min = values.clone().fold(f64::INFINITY, f64::min);
    let span = values.clone().fold(f64::NEG_INFINITY, f64::max) - min;
    values
        .map(|v| {
            if span < 1e-6 {
                size / 2.0
            } else {
                MARGIN + (v - min) / span * (size - 2.0 * MARGIN)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: (f64, f64) = (360.0, 440.0);

    fn assert_readable(edges: &[(usize, usize)], points: &[(f64, f64)]) {
        let (width, height) = PHONE;
        for (i, a) in points.iter().enumerate() {
            let inside = (MARGIN..=width - MARGIN).contains(&a.0)
                && (MARGIN..=height - MARGIN).contains(&a.1);
            assert!(inside, "node {i} is outside with the links {edges:?}");
            for (j, b) in points.iter().enumerate().skip(i + 1) {
                let gap = (a.0 - b.0).hypot(a.1 - b.1);
                assert!(
                    gap >= MIN_GAP,
                    "nodes {i} and {j} are {gap:.1} apart with the links {edges:?}"
                );
            }
        }
    }

    #[test]
    fn handles_tiny_graphs() {
        assert!(layout(0, &[], PHONE).is_empty());
        assert_eq!(layout(1, &[], PHONE), [(180.0, 220.0)]);
        assert_readable(&[(0, 1)], &layout(2, &[(0, 1)], PHONE));
    }

    #[test]
    fn linked_topics_are_closer_than_others() {
        // Two groups of three. A square box, so that no direction is stretched.
        let edges = [(0, 2), (2, 4), (0, 4), (1, 3), (3, 5), (1, 5)];
        let at = layout(6, &edges, (400.0, 400.0));
        let gap = |a: usize, b: usize| (at[a].0 - at[b].0).hypot(at[a].1 - at[b].1);
        let farthest_linked = edges.iter().map(|&(a, b)| gap(a, b)).fold(0.0, f64::max);
        for a in [0, 2, 4] {
            for b in [1, 3, 5] {
                assert!(gap(a, b) > farthest_linked, "{a} and {b} are not linked");
            }
        }
    }

    #[test]
    fn topics_stay_tappable_on_a_phone() {
        // Shrunk to a screen of 360 px, less the padding of the page.
        assert!(MIN_GAP * (360.0 - 32.0) / PHONE.0 >= 44.0);
        for count in 2..=20 {
            let pairs: Vec<_> = (0..count)
                .flat_map(|a| (a + 1..count).map(move |b| (a, b)))
                .collect();
            let star: Vec<_> = (1..count).map(|i| (0, i)).collect();
            let chain: Vec<_> = (1..count).map(|i| (i - 1, i)).collect();
            for edges in [&[][..], &star, &chain, &pairs] {
                assert_readable(edges, &layout(count, edges, PHONE));
            }
        }
        // The built-in topics with each possible link between two of them.
        for pair in (0..10).flat_map(|a| (a + 1..10).map(move |b| (a, b))) {
            assert_readable(&[pair], &layout(10, &[pair], PHONE));
        }
    }
}
