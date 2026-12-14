//! Projected polygon area after subtracting the union of polygonal cutouts.

use crate::{polygon_area, Point2, Polygon2};

struct Edge {
    left: Point2,
    right: Point2,
    slab: bool,
    winding: i32,
}

impl Edge {
    fn y(&self, x: f64) -> f64 {
        let t = (x - self.left[0]) / (self.right[0] - self.left[0]);
        self.left[1] + t * (self.right[1] - self.left[1])
    }
}

/// Between successive vertex or crossing abscissae, the visible vertical
/// length is linear in x. Midpoint integration is exact on each such strip
/// for polygonal boundaries, including when several shafts overlap.
pub fn polygon_difference_area(slab: &Polygon2, shafts: &[Polygon2]) -> f64 {
    let area = polygon_area(slab);
    if shafts.is_empty() {
        return area;
    }

    polygon_difference_cells(slab, shafts, |_| {}).min(area)
}

/// Visit the non-overlapping CCW trapezoids of the remaining solid and
/// return their total area. A trapezoid can collapse to a triangle at one
/// end. The same sweep handles overlapping shafts, cutouts and inner rings.
pub fn polygon_difference_cells(
    slab: &Polygon2,
    shafts: &[Polygon2],
    mut visit: impl FnMut([Point2; 4]),
) -> f64 {
    let mut edges = Vec::new();
    let mut events = Vec::new();
    for (i, poly) in std::iter::once(slab).chain(shafts).enumerate() {
        for ring in std::iter::once(&poly.outer).chain(&poly.holes) {
            for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                events.push(a[0]);
                if a[0] == b[0] {
                    continue;
                }
                // Canonical outer rings are CCW and holes CW. Walking up
                // a vertical line, rightward edges enter and leftward exit.
                let (left, right, winding) = if a[0] < b[0] { (a, b, 1) } else { (b, a, -1) };
                edges.push(Edge {
                    left,
                    right,
                    slab: i == 0,
                    winding,
                });
            }
        }
    }

    edges.sort_by(|a, b| a.left[0].total_cmp(&b.left[0]));
    for (i, a) in edges.iter().enumerate() {
        for b in &edges[i + 1..] {
            let lo = b.left[0];
            if lo >= a.right[0] {
                break;
            }
            let hi = a.right[0].min(b.right[0]);
            let dl = a.y(lo) - b.y(lo);
            let dh = a.y(hi) - b.y(hi);
            if (dl < 0.0 && dh > 0.0) || (dl > 0.0 && dh < 0.0) {
                events.push(lo + (hi - lo) * (dl / (dl - dh)));
            }
        }
    }

    events.sort_by(f64::total_cmp);
    events.dedup();
    let mut active: Vec<&Edge> = Vec::new();
    let mut pending = edges.iter().peekable();
    let mut crossings = Vec::new();
    let mut result = 0.0;
    for strip in events.windows(2) {
        let width = strip[1] - strip[0];
        let x = strip[0] + width * 0.5;
        active.retain(|e| e.right[0] > strip[0]);
        while let Some(edge) = pending.next_if(|e| e.left[0] <= strip[0]) {
            active.push(edge);
        }
        crossings.clear();
        crossings.extend(active.iter().map(|edge| (edge.y(x), *edge)));
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));

        let (mut depth, mut voids) = (0, 0);
        let mut previous: Option<(f64, &Edge)> = None;
        for &(y, edge) in &crossings {
            if let Some((lower_y, lower)) = previous {
                if depth > 0 && voids == 0 && y > lower_y {
                    result += width * (y - lower_y);
                    let (l, r) = (strip[0], strip[1]);
                    visit([
                        [l, lower.y(l)],
                        [r, lower.y(r)],
                        [r, edge.y(r)],
                        [l, edge.y(l)],
                    ]);
                }
            }
            if edge.slab {
                depth += edge.winding;
            } else {
                voids += edge.winding;
            }
            previous = Some((y, edge));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(x: f64, y: f64, w: f64, h: f64) -> Polygon2 {
        Polygon2 {
            outer: vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
            holes: vec![],
        }
    }

    #[test]
    fn union_handles_holes_coincident_edges_and_touching_boundaries() {
        let mut slab = rectangle(0.0, 0.0, 10.0, 10.0);
        slab.holes.push(
            rectangle(2.0, 2.0, 2.0, 2.0)
                .outer
                .into_iter()
                .rev()
                .collect(),
        );
        let mut shaft = rectangle(0.0, 0.0, 6.0, 6.0);
        shaft.holes.push(
            rectangle(1.0, 1.0, 4.0, 4.0)
                .outer
                .into_iter()
                .rev()
                .collect(),
        );
        let cuts = [
            shaft.clone(),
            shaft,
            rectangle(5.0, 0.0, 7.0, 4.0),
            rectangle(10.0, 0.0, 1.0, 1.0),
        ];
        // 96 less a ring of area 20 and a further 4x4 strip.
        assert!((polygon_difference_area(&slab, &cuts) - 60.0).abs() < 1e-10);
        assert_eq!(
            polygon_difference_area(&slab, &[rectangle(-2.0, -2.0, 14.0, 14.0)]),
            0.0
        );
    }

    #[test]
    fn crossing_events_split_diagonals_between_vertices() {
        let slab = rectangle(0.0, 0.0, 10.0, 10.0);
        let a = Polygon2 {
            outer: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            holes: vec![],
        };
        let b = Polygon2 {
            outer: vec![[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]],
            holes: vec![],
        };
        assert!((polygon_difference_area(&slab, &[a, b]) - 25.0).abs() < 1e-10);
    }
}
