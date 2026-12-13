use bimbo_schema::{
    dist2, point_in_polygon, point_on_ring_boundary, point_on_segment, point_strictly_in_ring,
    ring_signed_area, segments_properly_intersect, segments_touch_or_intersect, Aabb2, Point2,
    Polygon2, EPS, MIN_POLYGON_AREA,
};

pub(crate) fn ensure_ring_orientation(mut ring: Vec<Point2>, want_ccw: bool) -> Vec<Point2> {
    let area = ring_signed_area(&ring);
    if area.is_finite() && ((want_ccw && area < 0.0) || (!want_ccw && area > 0.0)) {
        ring.reverse();
    }
    ring
}

/// Triangulates a `Polygon2` (outer CCW + optional CW holes) into CCW 2D triangles.
pub(crate) fn triangulate_polygon(poly: &Polygon2) -> Vec<[Point2; 3]> {
    if poly.outer.len() < 3 {
        return Vec::new();
    }
    let total_pts = poly.outer.len() + poly.holes.iter().map(Vec::len).sum::<usize>();
    let mut flat_coords = Vec::with_capacity(total_pts * 2);
    let mut all_pts = Vec::with_capacity(total_pts);
    let mut hole_indices = Vec::with_capacity(poly.holes.len());

    let outer = ensure_ring_orientation(poly.outer.clone(), true);
    for &p in &outer {
        flat_coords.push(p[0]);
        flat_coords.push(p[1]);
        all_pts.push(p);
    }
    for hole in &poly.holes {
        if hole.len() < 3 {
            continue;
        }
        let cw_hole = ensure_ring_orientation(hole.clone(), false);
        hole_indices.push(all_pts.len());
        for &p in &cw_hole {
            flat_coords.push(p[0]);
            flat_coords.push(p[1]);
            all_pts.push(p);
        }
    }

    let Ok(tri_indices) = earcutr::earcut(&flat_coords, &hole_indices, 2) else {
        return Vec::new();
    };
    let mut tris = Vec::with_capacity(tri_indices.len() / 3);
    for tri in tri_indices.chunks_exact(3) {
        let (Some(&p0), Some(&p1), Some(&p2)) = (
            all_pts.get(tri[0]),
            all_pts.get(tri[1]),
            all_pts.get(tri[2]),
        ) else {
            continue;
        };
        let cross = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
        if cross.abs() <= 1e-12 {
            continue;
        }
        if cross > 0.0 {
            tris.push([p0, p1, p2]);
        } else {
            tris.push([p0, p2, p1]);
        }
    }
    tris
}

/// Clips a convex polygon against half-plane `a*x + b*y + c <= 0.0`.
pub(crate) fn clip_convex_by_halfplane(poly: &[Point2], a: f64, b: f64, c: f64) -> Vec<Point2> {
    if poly.len() < 3 {
        return Vec::new();
    }
    let eval = |p: Point2| a * p[0] + b * p[1] + c;
    let mut out = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let s = poly[i];
        let e = poly[(i + 1) % n];
        let ds = eval(s);
        let de = eval(e);
        let s_in = ds <= 1e-9;
        let e_in = de <= 1e-9;
        match (s_in, e_in) {
            (true, true) => out.push(e),
            (true, false) => {
                let denom = ds - de;
                if denom.abs() > 1e-12 {
                    let t = (ds / denom).clamp(0.0, 1.0);
                    out.push([s[0] + t * (e[0] - s[0]), s[1] + t * (e[1] - s[1])]);
                }
            }
            (false, true) => {
                let denom = ds - de;
                if denom.abs() > 1e-12 {
                    let t = (ds / denom).clamp(0.0, 1.0);
                    out.push([s[0] + t * (e[0] - s[0]), s[1] + t * (e[1] - s[1])]);
                }
                out.push(e);
            }
            (false, false) => {}
        }
    }
    // Deduplicate near-coincident consecutive vertices
    let mut clean: Vec<Point2> = Vec::with_capacity(out.len());
    for p in out {
        if clean.last().is_none_or(|&prev| dist2(prev, p) > 1e-9) {
            clean.push(p);
        }
    }
    if clean.len() >= 2 && dist2(clean[0], clean[clean.len() - 1]) <= 1e-9 {
        clean.pop();
    }
    if clean.len() < 3 || ring_signed_area(&clean).abs() <= 1e-11 {
        Vec::new()
    } else {
        clean
    }
}

pub(crate) struct SubtractedRegion2 {
    pub triangles: Vec<[Point2; 3]>,
    pub boundary_edges: Vec<(Point2, Point2)>,
}

fn ring_strictly_inside_ring(inner: &[Point2], outer: &[Point2]) -> bool {
    if inner.len() < 3 || outer.len() < 3 {
        return false;
    }
    if !inner.iter().all(|&p| point_strictly_in_ring(p, outer, EPS)) {
        return false;
    }
    for i in 0..inner.len() {
        let a1 = inner[i];
        let a2 = inner[(i + 1) % inner.len()];
        for j in 0..outer.len() {
            let b1 = outer[j];
            let b2 = outer[(j + 1) % outer.len()];
            if segments_touch_or_intersect(a1, a2, b1, b2, EPS) {
                return false;
            }
        }
    }
    true
}

fn rings_disjoint(a: &[Point2], b: &[Point2]) -> bool {
    let (Some(ba), Some(bb)) = (
        Aabb2::from_points(a.iter().copied()),
        Aabb2::from_points(b.iter().copied()),
    ) else {
        return true;
    };
    if !ba.intersects(&bb) {
        return true;
    }
    if a.iter().any(|&p| point_in_ring_or_boundary(p, b))
        || b.iter().any(|&p| point_in_ring_or_boundary(p, a))
    {
        return false;
    }
    for i in 0..a.len() {
        let a1 = a[i];
        let a2 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b1 = b[j];
            let b2 = b[(j + 1) % b.len()];
            if segments_touch_or_intersect(a1, a2, b1, b2, EPS) {
                return false;
            }
        }
    }
    true
}

fn point_in_ring_or_boundary(p: Point2, ring: &[Point2]) -> bool {
    point_on_ring_boundary(p, ring, EPS) || bimbo_schema::point_in_ring(p, ring)
}

struct BspEdge {
    a: f64,
    b: f64,
    c: f64,
}

enum BspNode {
    Leaf {
        inside: bool,
    },
    Split {
        line: BspEdge,
        front: Box<BspNode>,
        back: Box<BspNode>,
    },
}

fn make_edge_line(p: Point2, q: Point2) -> BspEdge {
    // Directed edge p -> q in CCW outer / CW hole:
    // Interior lies to the LEFT of (p -> q): (q-p) x (x-p) >= 0.
    // Halfplane `a*x + b*y + c <= 0` where interior is <= 0:
    // -(dx*(y - py) - dy*(x - px)) <= 0 => dy*x - dx*y + (dx*py - dy*px) <= 0
    let dx = q[0] - p[0];
    let dy = q[1] - p[1];
    let len = dx.hypot(dy).max(1e-12);
    BspEdge {
        a: dy / len,
        b: -dx / len,
        c: (dx * p[1] - dy * p[0]) / len,
    }
}

fn build_bsp(edges: Vec<(Point2, Point2)>) -> Box<BspNode> {
    if edges.is_empty() {
        return Box::new(BspNode::Leaf { inside: false });
    }
    let mut iter = edges.into_iter();
    let Some((p0, q0)) = iter.next() else {
        return Box::new(BspNode::Leaf { inside: false });
    };
    let line = make_edge_line(p0, q0);
    let eval = |pt: Point2| line.a * pt[0] + line.b * pt[1] + line.c;

    let mut front_edges = Vec::new();
    let mut back_edges = Vec::new();

    for (p, q) in iter {
        let dp = eval(p);
        let dq = eval(q);
        if dp <= 1e-9 && dq <= 1e-9 {
            front_edges.push((p, q));
        } else if dp >= -1e-9 && dq >= -1e-9 {
            back_edges.push((p, q));
        } else {
            let denom = dp - dq;
            if denom.abs() > 1e-12 {
                let t = (dp / denom).clamp(0.0, 1.0);
                let mid = [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])];
                if dp < 0.0 {
                    if dist2(p, mid) > 1e-9 {
                        front_edges.push((p, mid));
                    }
                    if dist2(mid, q) > 1e-9 {
                        back_edges.push((mid, q));
                    }
                } else {
                    if dist2(p, mid) > 1e-9 {
                        back_edges.push((p, mid));
                    }
                    if dist2(mid, q) > 1e-9 {
                        front_edges.push((mid, q));
                    }
                }
            }
        }
    }

    let front = if front_edges.is_empty() {
        Box::new(BspNode::Leaf { inside: true })
    } else {
        build_bsp(front_edges)
    };
    let back = if back_edges.is_empty() {
        Box::new(BspNode::Leaf { inside: false })
    } else {
        build_bsp(back_edges)
    };

    Box::new(BspNode::Split { line, front, back })
}

fn subtract_convex_by_bsp(poly: &[Point2], node: &BspNode, out: &mut Vec<Vec<Point2>>) {
    if poly.len() < 3 {
        return;
    }
    match node {
        BspNode::Leaf { inside } => {
            if !*inside {
                out.push(poly.to_vec());
            }
        }
        BspNode::Split { line, front, back } => {
            let in_piece = clip_convex_by_halfplane(poly, line.a, line.b, line.c);
            let out_piece = clip_convex_by_halfplane(poly, -line.a, -line.b, -line.c);
            if !in_piece.is_empty() {
                subtract_convex_by_bsp(&in_piece, front, out);
            }
            if !out_piece.is_empty() {
                subtract_convex_by_bsp(&out_piece, back, out);
            }
        }
    }
}

fn polygon_directed_edges(poly: &Polygon2) -> Vec<(Point2, Point2)> {
    let mut edges = Vec::new();
    let outer = ensure_ring_orientation(poly.outer.clone(), true);
    for i in 0..outer.len() {
        let a = outer[i];
        let b = outer[(i + 1) % outer.len()];
        if dist2(a, b) > EPS {
            edges.push((a, b));
        }
    }
    for hole in &poly.holes {
        let cw_hole = ensure_ring_orientation(hole.clone(), false);
        for i in 0..cw_hole.len() {
            let a = cw_hole[i];
            let b = cw_hole[(i + 1) % cw_hole.len()];
            if dist2(a, b) > EPS {
                edges.push((a, b));
            }
        }
    }
    edges
}

fn segment_intersection_t(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<f64> {
    let rx = a1[0] - a0[0];
    let ry = a1[1] - a0[1];
    let sx = b1[0] - b0[0];
    let sy = b1[1] - b0[1];
    let denom = rx * sy - ry * sx;
    if denom.abs() <= 1e-12 {
        return None;
    }
    let qpx = b0[0] - a0[0];
    let qpy = b0[1] - a0[1];
    let t = (qpx * sy - qpy * sx) / denom;
    let u = (qpx * ry - qpy * rx) / denom;
    if (-1e-6..=1.0 + 1e-6).contains(&t) && (-1e-6..=1.0 + 1e-6).contains(&u) {
        Some(t.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn split_edge_at_polygons(a0: Point2, a1: Point2, polys: &[&Polygon2]) -> Vec<(Point2, Point2)> {
    let dx = a1[0] - a0[0];
    let dy = a1[1] - a0[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq <= EPS * EPS {
        return Vec::new();
    }
    let mut ts = vec![0.0_f64, 1.0_f64];
    for poly in polys {
        let mut push_ring = |ring: &[Point2]| {
            for i in 0..ring.len() {
                let b0 = ring[i];
                let b1 = ring[(i + 1) % ring.len()];
                if segments_properly_intersect(a0, a1, b0, b1, EPS) {
                    if let Some(t) = segment_intersection_t(a0, a1, b0, b1) {
                        ts.push(t);
                    }
                } else {
                    for pt in [b0, b1] {
                        if point_on_segment(pt, a0, a1, EPS) {
                            let t = ((pt[0] - a0[0]) * dx + (pt[1] - a0[1]) * dy) / len_sq;
                            ts.push(t.clamp(0.0, 1.0));
                        }
                    }
                }
            }
        };
        push_ring(&poly.outer);
        for hole in &poly.holes {
            push_ring(hole);
        }
    }
    ts.sort_by(f64::total_cmp);
    let mut clean_ts: Vec<f64> = Vec::with_capacity(ts.len());
    for t in ts {
        if clean_ts.last().is_none_or(|&prev| (t - prev).abs() > 1e-7) {
            clean_ts.push(t);
        }
    }
    clean_ts
        .windows(2)
        .filter_map(|w| {
            let p0 = [a0[0] + w[0] * dx, a0[1] + w[0] * dy];
            let p1 = [a0[0] + w[1] * dx, a0[1] + w[1] * dy];
            if dist2(p0, p1) > 1e-6 {
                Some((p0, p1))
            } else {
                None
            }
        })
        .collect()
}

fn point_on_poly_boundary(p: Point2, poly: &Polygon2) -> bool {
    point_on_ring_boundary(p, &poly.outer, EPS)
        || poly.holes.iter().any(|h| point_on_ring_boundary(p, h, EPS))
}

fn point_strictly_inside_poly(p: Point2, poly: &Polygon2) -> bool {
    point_in_polygon(p, poly) && !point_on_poly_boundary(p, poly)
}

/// Subtracts `cutters` from `base` in 2D (`base \ union(cutters)`), returning exact CCW
/// triangles and outward-normal directed boundary edges (CCW outer, CW holes).
pub(crate) fn subtract_polygons(base: &Polygon2, cutters: &[Polygon2]) -> SubtractedRegion2 {
    if cutters.is_empty() {
        return SubtractedRegion2 {
            triangles: triangulate_polygon(base),
            boundary_edges: polygon_directed_edges(base),
        };
    }

    // Fast path: all cutters are simple (no holes), strictly inside base.outer,
    // disjoint from base.holes, and pairwise disjoint.
    let base_outer_ccw = ensure_ring_orientation(base.outer.clone(), true);
    let can_fast_path = cutters.iter().enumerate().all(|(i, c)| {
        c.holes.is_empty()
            && c.outer.len() >= 3
            && ring_strictly_inside_ring(&c.outer, &base_outer_ccw)
            && base.holes.iter().all(|h| rings_disjoint(&c.outer, h))
            && cutters
                .iter()
                .enumerate()
                .all(|(j, other)| i == j || rings_disjoint(&c.outer, &other.outer))
    });

    if can_fast_path {
        let mut combined = Polygon2 {
            outer: base_outer_ccw,
            holes: base
                .holes
                .iter()
                .map(|h| ensure_ring_orientation(h.clone(), false))
                .collect(),
        };
        for c in cutters {
            combined
                .holes
                .push(ensure_ring_orientation(c.outer.clone(), false));
        }
        return SubtractedRegion2 {
            triangles: triangulate_polygon(&combined),
            boundary_edges: polygon_directed_edges(&combined),
        };
    }

    // General BSP subtraction + boundary edge clipping
    let mut convex_pieces: Vec<Vec<Point2>> = triangulate_polygon(base)
        .into_iter()
        .map(|tri| tri.to_vec())
        .collect();

    let norm_cutters: Vec<Polygon2> = cutters
        .iter()
        .filter(|c| c.outer.len() >= 3)
        .map(|c| Polygon2 {
            outer: ensure_ring_orientation(c.outer.clone(), true),
            holes: c
                .holes
                .iter()
                .map(|h| ensure_ring_orientation(h.clone(), false))
                .collect(),
        })
        .collect();

    for cutter in &norm_cutters {
        let bsp = build_bsp(polygon_directed_edges(cutter));
        let mut next_pieces = Vec::new();
        for piece in &convex_pieces {
            subtract_convex_by_bsp(piece, &bsp, &mut next_pieces);
        }
        convex_pieces = next_pieces;
    }

    let mut triangles = Vec::new();
    for piece in convex_pieces {
        if piece.len() < 3 || ring_signed_area(&piece) <= MIN_POLYGON_AREA * 0.01 {
            continue;
        }
        for i in 1..(piece.len() - 1) {
            let tri = [piece[0], piece[i], piece[i + 1]];
            let cross = (tri[1][0] - tri[0][0]) * (tri[2][1] - tri[0][1])
                - (tri[1][1] - tri[0][1]) * (tri[2][0] - tri[0][0]);
            if cross > 1e-12 {
                triangles.push(tri);
            }
        }
    }

    let mut boundary_edges = Vec::new();
    let norm_base = Polygon2 {
        outer: base_outer_ccw,
        holes: base
            .holes
            .iter()
            .map(|h| ensure_ring_orientation(h.clone(), false))
            .collect(),
    };
    let cutter_refs: Vec<&Polygon2> = norm_cutters.iter().collect();

    // Base edges outside all cutters
    for (a, b) in polygon_directed_edges(&norm_base) {
        for (sa, sb) in split_edge_at_polygons(a, b, &cutter_refs) {
            let mid = [0.5 * (sa[0] + sb[0]), 0.5 * (sa[1] + sb[1])];
            let inside_any_cutter = norm_cutters
                .iter()
                .any(|c| point_strictly_inside_poly(mid, c) || point_on_poly_boundary(mid, c));
            if !inside_any_cutter {
                boundary_edges.push((sa, sb));
            }
        }
    }

    // Reversed cutter edges strictly inside base and outside other cutters
    for (ci, cutter) in norm_cutters.iter().enumerate() {
        let mut split_against = vec![&norm_base];
        for (cj, other) in norm_cutters.iter().enumerate() {
            if ci != cj {
                split_against.push(other);
            }
        }
        for (a, b) in polygon_directed_edges(cutter) {
            // Reverse direction so hole interior faces outward
            for (sa, sb) in split_edge_at_polygons(b, a, &split_against) {
                let mid = [0.5 * (sa[0] + sb[0]), 0.5 * (sa[1] + sb[1])];
                if !point_strictly_inside_poly(mid, &norm_base) {
                    continue;
                }
                let blocked_by_other = norm_cutters.iter().enumerate().any(|(cj, other)| {
                    if ci == cj {
                        return false;
                    }
                    point_strictly_inside_poly(mid, other)
                        || (cj < ci && point_on_poly_boundary(mid, other))
                });
                if !blocked_by_other {
                    boundary_edges.push((sa, sb));
                }
            }
        }
    }

    SubtractedRegion2 {
        triangles,
        boundary_edges,
    }
}
