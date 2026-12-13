use bimbo_schema::{
    dist2, is_valid_hex_color, ring_signed_area, Curve2, CurveLoop2, Point2, Polygon2, Region2, EPS,
};

fn normalize_ring(mut ring: Vec<Point2>, want_ccw: bool) -> Vec<Point2> {
    while ring.len() >= 2 {
        let first = ring[0];
        let last = ring[ring.len() - 1];
        if first[0].is_finite()
            && first[1].is_finite()
            && last[0].is_finite()
            && last[1].is_finite()
            && dist2(first, last) <= EPS
        {
            ring.pop();
        } else {
            break;
        }
    }

    let area = ring_signed_area(&ring);
    if area.is_finite() && ((want_ccw && area < 0.0) || (!want_ccw && area > 0.0)) {
        ring.reverse();
    }

    ring
}

/// Normalizes a `Polygon2` for Layer 3 intents:
/// - strips duplicated closing vertex (`first == last` within `EPS`),
/// - ensures `outer` is CCW,
/// - ensures each hole is CW.
pub fn normalize_polygon(poly: Polygon2) -> Polygon2 {
    Polygon2 {
        outer: normalize_ring(poly.outer, true),
        holes: poly
            .holes
            .into_iter()
            .map(|hole| normalize_ring(hole, false))
            .collect(),
    }
}

fn reverse_curve2(curve: Curve2) -> Curve2 {
    match curve {
        Curve2::Line { start, end } => Curve2::Line {
            start: end,
            end: start,
        },
        Curve2::Arc { start, end, bulge } => Curve2::Arc {
            start: end,
            end: start,
            bulge: -bulge,
        },
    }
}

fn normalize_curve_ring(mut curves: Vec<Curve2>, want_ccw: bool) -> Vec<Curve2> {
    if curves.is_empty() {
        return curves;
    }
    let sampled = CurveLoop2::sample_ring(&curves, 0.01);
    let area = ring_signed_area(&sampled);
    if area.is_finite() && ((want_ccw && area < 0.0) || (!want_ccw && area > 0.0)) {
        curves.reverse();
        curves = curves.into_iter().map(reverse_curve2).collect();
    }
    curves
}

/// Normalizes a `Region2` for Layer 3 intents:
/// - for `Polygon`: strips duplicated closing vertices and enforces CCW outer / CW holes,
/// - for `Curved`: enforces CCW outer loop / CW hole loops by reversing curve orientation if needed.
pub fn normalize_region2(region: Region2) -> Region2 {
    match region {
        Region2::Polygon(poly) => Region2::Polygon(normalize_polygon(poly)),
        Region2::Curved(loop2) => Region2::Curved(CurveLoop2 {
            outer: normalize_curve_ring(loop2.outer, true),
            holes: loop2
                .holes
                .into_iter()
                .map(|hole| normalize_curve_ring(hole, false))
                .collect(),
        }),
    }
}

/// Canonicalizes valid `#RRGGBB` hex colors to uppercase; leaves invalid strings untouched
/// so hard validation reports the original value.
pub fn normalize_color(color: &str) -> String {
    if is_valid_hex_color(color) {
        color.to_ascii_uppercase()
    } else {
        color.to_owned()
    }
}
