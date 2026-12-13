use std::f64::consts::PI;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{EPS, MAX_ARC_BULGE, MIN_SEGMENT_LEN};

pub type Point2 = [f64; 2];
pub type Point3 = [f64; 3];
pub type Quat = [f64; 4];

pub fn quat_identity() -> Quat {
    [0.0, 0.0, 0.0, 1.0]
}

pub fn quat_norm(q: Quat) -> f64 {
    (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt()
}

pub fn quat_from_z_angle(rad: f64) -> Quat {
    let half = 0.5 * rad;
    [0.0, 0.0, half.sin(), half.cos()]
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

pub fn quat_rotate_point3(q: Quat, p: Point3) -> Point3 {
    let qv = [q[0], q[1], q[2]];
    let qw = q[3];
    let t = scale3(cross3(qv, p), 2.0);
    add3(p, add3(scale3(t, qw), cross3(qv, t)))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Placement3 {
    pub position: Point3,
    pub rotation: Quat,
}

impl Default for Placement3 {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            rotation: quat_identity(),
        }
    }
}

pub fn compose_placement2_with_placement3(frame: &Placement2, local: &Placement3) -> Placement3 {
    Placement3 {
        position: transform_point3(local.position, frame),
        rotation: quat_mul(quat_from_z_angle(frame.rotation_z), local.rotation),
    }
}

pub fn transform_point3_by_placement3(
    p: Point3,
    placement: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) -> Point3 {
    let mut v = p;
    if mirrored {
        v[0] = -v[0];
    }
    if let Some(s) = scale {
        v = [v[0] * s[0], v[1] * s[1], v[2] * s[2]];
    }
    add3(
        quat_rotate_point3(placement.rotation, v),
        placement.position,
    )
}

/// Column-major 4x4 affine transform matrix (compatible with glTF / Three.js).
pub fn placement3_to_mat4(
    placement: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) -> [f64; 16] {
    let [qx, qy, qz, qw] = placement.rotation;
    let [sx, sy, sz] = scale.unwrap_or([1.0, 1.0, 1.0]);
    let sx = if mirrored { -sx } else { sx };

    let x2 = qx + qx;
    let y2 = qy + qy;
    let z2 = qz + qz;
    let xx = qx * x2;
    let xy = qx * y2;
    let xz = qx * z2;
    let yy = qy * y2;
    let yz = qy * z2;
    let zz = qz * z2;
    let wx = qw * x2;
    let wy = qw * y2;
    let wz = qw * z2;

    [
        (1.0 - (yy + zz)) * sx,
        (xy + wz) * sx,
        (xz - wy) * sx,
        0.0,
        (xy - wz) * sy,
        (1.0 - (xx + zz)) * sy,
        (yz + wx) * sy,
        0.0,
        (xz + wy) * sz,
        (yz - wx) * sz,
        (1.0 - (xx + yy)) * sz,
        0.0,
        placement.position[0],
        placement.position[1],
        placement.position[2],
        1.0,
    ]
}

pub fn is_valid_sha256_hex(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 64 && bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeightField {
    pub boundary: Region2,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaklines: Vec<[Point3; 2]>,
}

impl HeightField {
    /// Estimates terrain elevation at XY using inverse-distance weighting over samples & breaklines.
    pub fn elevation_at(&self, p: Point2) -> f64 {
        let mut num = 0.0;
        let mut den = 0.0;
        let mut sample = |pt: Point3| {
            let d = dist2(p, [pt[0], pt[1]]);
            if d <= EPS {
                num = pt[2];
                den = f64::INFINITY;
            } else if den.is_finite() {
                let w = 1.0 / (d * d);
                num += w * pt[2];
                den += w;
            }
        };
        for &pt in &self.points {
            sample(pt);
        }
        for &[a, b] in &self.breaklines {
            sample(a);
            sample(b);
        }
        if den.is_infinite() {
            num
        } else if den > 0.0 {
            num / den
        } else {
            0.0
        }
    }

    pub fn aabb3(&self, skirt_depth: f64) -> Option<Aabb3> {
        let b2 = self.boundary.aabb2()?;
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        for &pt in &self.points {
            z_min = z_min.min(pt[2]);
            z_max = z_max.max(pt[2]);
        }
        for &[a, b] in &self.breaklines {
            z_min = z_min.min(a[2]).min(b[2]);
            z_max = z_max.max(a[2]).max(b[2]);
        }
        if !z_min.is_finite() {
            z_min = 0.0;
            z_max = 0.0;
        }
        Some(Aabb3 {
            min: [b2.min[0], b2.min[1], z_min - skirt_depth.max(0.0)],
            max: [b2.max[0], b2.max[1], z_max],
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Polygon2 {
    pub outer: Vec<Point2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<Point2>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Curve2 {
    Line {
        start: Point2,
        end: Point2,
    },
    Arc {
        start: Point2,
        end: Point2,
        bulge: f64,
    },
}

impl Curve2 {
    pub fn line(start: Point2, end: Point2) -> Self {
        Self::Line { start, end }
    }

    pub fn start(&self) -> Point2 {
        match *self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
        }
    }

    pub fn end(&self) -> Point2 {
        match *self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
        }
    }

    pub fn is_finite(&self) -> bool {
        match *self {
            Self::Line { start, end } => {
                start[0].is_finite()
                    && start[1].is_finite()
                    && end[0].is_finite()
                    && end[1].is_finite()
            }
            Self::Arc { start, end, bulge } => {
                start[0].is_finite()
                    && start[1].is_finite()
                    && end[0].is_finite()
                    && end[1].is_finite()
                    && bulge.is_finite()
            }
        }
    }

    /// For an `Arc`, returns `(center, radius, start_angle, sweep_angle)`.
    /// Returns `None` for `Line` or degenerate arcs.
    pub fn arc_center_radius(&self) -> Option<(Point2, f64, f64, f64)> {
        let Self::Arc { start, end, bulge } = *self else {
            return None;
        };
        if !self.is_finite() || bulge.abs() <= EPS || bulge.abs() > MAX_ARC_BULGE {
            return None;
        }
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let chord = dx.hypot(dy);
        if chord <= MIN_SEGMENT_LEN {
            return None;
        }
        let nx = -dy / chord;
        let ny = dx / chord;
        let mid_x = 0.5 * (start[0] + end[0]);
        let mid_y = 0.5 * (start[1] + end[1]);
        let h = 0.5 * chord * (1.0 - bulge * bulge) / (2.0 * bulge);
        let cx = mid_x + h * nx;
        let cy = mid_y + h * ny;
        let radius = (0.5 * chord).hypot(h);
        let start_angle = (start[1] - cy).atan2(start[0] - cx);
        let sweep_angle = 4.0 * bulge.atan();
        Some(([cx, cy], radius, start_angle, sweep_angle))
    }

    pub fn length(&self) -> f64 {
        match *self {
            Self::Line { start, end } => dist2(start, end),
            Self::Arc { start, end, .. } => match self.arc_center_radius() {
                Some((_, r, _, sweep)) => r * sweep.abs(),
                None => dist2(start, end),
            },
        }
    }

    pub fn point_at_distance(&self, s: f64) -> Point2 {
        let len = self.length();
        if len <= 0.0 {
            return self.start();
        }
        let t = (s / len).clamp(0.0, 1.0);
        match *self {
            Self::Line { start, end } => [
                start[0] + (end[0] - start[0]) * t,
                start[1] + (end[1] - start[1]) * t,
            ],
            Self::Arc { start, end, .. } => match self.arc_center_radius() {
                Some(([cx, cy], r, start_ang, sweep)) => {
                    let ang = start_ang + sweep * t;
                    [cx + r * ang.cos(), cy + r * ang.sin()]
                }
                None => [
                    start[0] + (end[0] - start[0]) * t,
                    start[1] + (end[1] - start[1]) * t,
                ],
            },
        }
    }

    pub fn tangent_at_distance(&self, s: f64) -> Point2 {
        let len = self.length();
        if len <= 0.0 {
            return [1.0, 0.0];
        }
        let t = (s / len).clamp(0.0, 1.0);
        match *self {
            Self::Line { start, end } => {
                let dx = end[0] - start[0];
                let dy = end[1] - start[1];
                let l = dx.hypot(dy);
                if l == 0.0 {
                    [1.0, 0.0]
                } else {
                    [dx / l, dy / l]
                }
            }
            Self::Arc { .. } => match self.arc_center_radius() {
                Some((_, _, start_ang, sweep)) => {
                    let ang = start_ang + sweep * t;
                    let sign = if sweep >= 0.0 { 1.0 } else { -1.0 };
                    [-ang.sin() * sign, ang.cos() * sign]
                }
                None => [1.0, 0.0],
            },
        }
    }

    /// Samples the curve into an ordered polyline including both `start` and `end`.
    pub fn sample_polyline(&self, max_chord_err: f64) -> Vec<Point2> {
        match *self {
            Self::Line { start, end } => vec![start, end],
            Self::Arc { start, end, .. } => match self.arc_center_radius() {
                Some(([cx, cy], r, start_ang, sweep)) => {
                    let err = max_chord_err.max(1e-4);
                    let ratio = (1.0 - err / r.max(err)).clamp(-1.0, 1.0);
                    let max_step = (2.0 * ratio.acos()).max(1e-3);
                    let steps = (sweep.abs() / max_step).ceil().clamp(2.0, 256.0) as usize;
                    let mut pts = Vec::with_capacity(steps + 1);
                    pts.push(start);
                    for i in 1..steps {
                        let frac = (i as f64) / (steps as f64);
                        let ang = start_ang + sweep * frac;
                        pts.push([cx + r * ang.cos(), cy + r * ang.sin()]);
                    }
                    pts.push(end);
                    pts
                }
                None => vec![start, end],
            },
        }
    }

    pub fn aabb2(&self) -> Aabb2 {
        let mut acc = Aabb2::from_point(self.start());
        acc.expand_point(self.end());
        if let Some(([cx, cy], r, start_ang, sweep)) = self.arc_center_radius() {
            // Check cardinal extrema (0, pi/2, pi, 3pi/2) that fall within the arc sweep.
            let (a0, a1) = if sweep >= 0.0 {
                (start_ang, start_ang + sweep)
            } else {
                (start_ang + sweep, start_ang)
            };
            let k_min = (a0 / (0.5 * PI)).ceil() as i64;
            let k_max = (a1 / (0.5 * PI)).floor() as i64;
            for k in k_min..=k_max {
                let ang = (k as f64) * 0.5 * PI;
                acc.expand_point([cx + r * ang.cos(), cy + r * ang.sin()]);
            }
        }
        acc
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurveLoop2 {
    pub outer: Vec<Curve2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<Curve2>>,
}

impl CurveLoop2 {
    /// Signed chord polygon plus the circular segment on each arc.
    /// Translate to a local origin before taking cross products.
    fn signed_area(curves: &[Curve2]) -> f64 {
        let Some(first) = curves.first() else {
            return 0.0;
        };
        let [x, y] = first.start();
        let mut twice_area = 0.0;
        for curve in curves {
            let [ax, ay] = curve.start();
            let [bx, by] = curve.end();
            twice_area += (ax - x) * (by - y) - (bx - x) * (ay - y);
            if let Some((_, radius, _, sweep)) = curve.arc_center_radius() {
                // Avoid cancellation on nearly straight arcs.
                let segment = if sweep.abs() < 0.01 {
                    let t = sweep * sweep;
                    sweep * t * (1.0 / 6.0 - t / 120.0 + t * t / 5040.0)
                } else {
                    sweep - sweep.sin()
                };
                twice_area += radius * radius * segment;
            }
        }
        0.5 * twice_area
    }

    pub fn sample_ring(curves: &[Curve2], max_chord_err: f64) -> Vec<Point2> {
        let mut ring = Vec::new();
        for c in curves {
            let pts = c.sample_polyline(max_chord_err);
            let take_n = pts.len().saturating_sub(1);
            for pt in pts.into_iter().take(take_n) {
                if ring.last().is_none_or(|&prev| dist2(prev, pt) > EPS) {
                    ring.push(pt);
                }
            }
        }
        if ring.len() >= 2 && dist2(ring[0], ring[ring.len() - 1]) <= EPS {
            ring.pop();
        }
        ring
    }

    pub fn to_polygon(&self, max_chord_err: f64) -> Polygon2 {
        Polygon2 {
            outer: Self::sample_ring(&self.outer, max_chord_err),
            holes: self
                .holes
                .iter()
                .map(|h| Self::sample_ring(h, max_chord_err))
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Region2 {
    Polygon(Polygon2),
    Curved(CurveLoop2),
}

impl Region2 {
    pub fn polygon(outer: Vec<Point2>, holes: Vec<Vec<Point2>>) -> Self {
        Self::Polygon(Polygon2 { outer, holes })
    }

    pub fn to_polygon(&self, max_chord_err: f64) -> Polygon2 {
        match self {
            Self::Polygon(p) => p.clone(),
            Self::Curved(c) => c.to_polygon(max_chord_err),
        }
    }

    pub fn area(&self) -> f64 {
        match self {
            Self::Polygon(p) => polygon_area(p),
            Self::Curved(c) => {
                let holes: f64 = c
                    .holes
                    .iter()
                    .map(|h| CurveLoop2::signed_area(h).abs())
                    .sum();
                (CurveLoop2::signed_area(&c.outer).abs() - holes).max(0.0)
            }
        }
    }

    pub fn aabb2(&self) -> Option<Aabb2> {
        match self {
            Self::Polygon(p) => Aabb2::from_points(p.outer.iter().copied()),
            Self::Curved(c) => {
                let mut iter = c.outer.iter();
                let first = iter.next()?.aabb2();
                Some(iter.fold(first, |acc, seg| acc.union(&seg.aabb2())))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Curve3 {
    Line {
        start: Point3,
        end: Point3,
    },
    Arc {
        start: Point3,
        mid: Point3,
        end: Point3,
    },
}

impl Curve3 {
    pub fn line(start: Point3, end: Point3) -> Self {
        Self::Line { start, end }
    }

    pub fn start(&self) -> Point3 {
        match *self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
        }
    }

    pub fn end(&self) -> Point3 {
        match *self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
        }
    }

    pub fn is_finite(&self) -> bool {
        match *self {
            Self::Line { start, end } => {
                start.iter().all(|v| v.is_finite()) && end.iter().all(|v| v.is_finite())
            }
            Self::Arc { start, mid, end } => {
                start.iter().all(|v| v.is_finite())
                    && mid.iter().all(|v| v.is_finite())
                    && end.iter().all(|v| v.is_finite())
            }
        }
    }

    /// Computes `(center, radius, u_axis, v_axis, sweep_angle)` for a 3-point 3D circular arc
    /// passing from `start` through `mid` to `end`.
    pub fn arc3_frame(&self) -> Option<(Point3, f64, Point3, Point3, f64)> {
        let Self::Arc { start, mid, end } = *self else {
            return None;
        };
        if !self.is_finite() {
            return None;
        }
        let ab = sub3(mid, start);
        let ac = sub3(end, start);
        let n = cross3(ab, ac);
        let n_len = len3(n);
        if n_len <= EPS {
            return None;
        }
        let normal = scale3(n, 1.0 / n_len);
        let ab_len = len3(ab);
        if ab_len <= MIN_SEGMENT_LEN {
            return None;
        }
        let ex = scale3(ab, 1.0 / ab_len);
        let ey = cross3(normal, ex);

        let bx = ab_len;
        let cx = dot3(ac, ex);
        let cy = dot3(ac, ey);
        if cy.abs() <= EPS {
            return None;
        }
        let ux = 0.5 * bx;
        let uy = (cx * cx + cy * cy - bx * cx) / (2.0 * cy);
        let center = add3(start, add3(scale3(ex, ux), scale3(ey, uy)));
        let radius = ux.hypot(uy);
        if !radius.is_finite() || radius <= MIN_SEGMENT_LEN {
            return None;
        }

        let u_axis = scale3(sub3(start, center), 1.0 / radius);
        let v_axis = cross3(normal, u_axis);
        let angle_of = |p: Point3| {
            let d = sub3(p, center);
            let a = dot3(d, v_axis).atan2(dot3(d, u_axis));
            if a < 0.0 {
                a + 2.0 * PI
            } else {
                a
            }
        };
        let a_mid = angle_of(mid);
        let a_end = angle_of(end);
        let sweep = if a_mid <= a_end {
            a_end
        } else {
            a_end - 2.0 * PI
        };
        Some((center, radius, u_axis, v_axis, sweep))
    }

    pub fn length(&self) -> f64 {
        match *self {
            Self::Line { start, end } => dist3(start, end),
            Self::Arc { start, mid, end } => match self.arc3_frame() {
                Some((_, r, _, _, sweep)) => r * sweep.abs(),
                None => dist3(start, mid) + dist3(mid, end),
            },
        }
    }

    pub fn sample_polyline(&self, max_chord_err: f64) -> Vec<Point3> {
        match *self {
            Self::Line { start, end } => vec![start, end],
            Self::Arc { start, mid, end } => match self.arc3_frame() {
                Some((center, r, u, v, sweep)) => {
                    let err = max_chord_err.max(1e-4);
                    let ratio = (1.0 - err / r.max(err)).clamp(-1.0, 1.0);
                    let max_step = (2.0 * ratio.acos()).max(1e-3);
                    let steps = (sweep.abs() / max_step).ceil().clamp(2.0, 256.0) as usize;
                    let mut pts = Vec::with_capacity(steps + 1);
                    pts.push(start);
                    for i in 1..steps {
                        let ang = sweep * (i as f64) / (steps as f64);
                        let p = add3(
                            center,
                            add3(scale3(u, r * ang.cos()), scale3(v, r * ang.sin())),
                        );
                        pts.push(p);
                    }
                    pts.push(end);
                    pts
                }
                None => vec![start, mid, end],
            },
        }
    }

    pub fn aabb3(&self) -> Aabb3 {
        let pts = self.sample_polyline(0.01);
        Aabb3::from_points(pts).unwrap_or_else(|| Aabb3::from_point(self.start()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Profile2 {
    Rect {
        width: f64,
        height: f64,
    },
    Circle {
        radius: f64,
    },
    HollowRect {
        width: f64,
        height: f64,
        #[serde(rename = "wallThickness")]
        wall_thickness: f64,
    },
    Pipe {
        #[serde(rename = "outerDiameter")]
        outer_diameter: f64,
        #[serde(rename = "wallThickness")]
        wall_thickness: f64,
    },
    #[serde(rename = "iShape")]
    IShape {
        width: f64,
        height: f64,
        #[serde(rename = "webThickness")]
        web_thickness: f64,
        #[serde(rename = "flangeThickness")]
        flange_thickness: f64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "filletRadius"
        )]
        fillet_radius: Option<f64>,
    },
    #[serde(rename = "cShape")]
    CShape {
        width: f64,
        height: f64,
        #[serde(rename = "webThickness")]
        web_thickness: f64,
        #[serde(rename = "flangeThickness")]
        flange_thickness: f64,
    },
    #[serde(rename = "lShape")]
    LShape {
        width: f64,
        height: f64,
        thickness: f64,
    },
    #[serde(rename = "tShape")]
    TShape {
        width: f64,
        height: f64,
        #[serde(rename = "webThickness")]
        web_thickness: f64,
        #[serde(rename = "flangeThickness")]
        flange_thickness: f64,
    },
    Custom {
        region: Region2,
    },
}

impl Profile2 {
    pub fn section_area(&self) -> f64 {
        match self {
            Self::Rect { width, height } => (width * height).max(0.0),
            Self::Circle { radius } => (PI * radius * radius).max(0.0),
            Self::HollowRect {
                width,
                height,
                wall_thickness,
            } => {
                let iw = (width - 2.0 * wall_thickness).max(0.0);
                let ih = (height - 2.0 * wall_thickness).max(0.0);
                (width * height - iw * ih).max(0.0)
            }
            Self::Pipe {
                outer_diameter,
                wall_thickness,
            } => {
                let ro = 0.5 * outer_diameter;
                let ri = (ro - wall_thickness).max(0.0);
                (PI * (ro * ro - ri * ri)).max(0.0)
            }
            Self::IShape {
                width,
                height,
                web_thickness,
                flange_thickness,
                ..
            } => {
                let web_h = (height - 2.0 * flange_thickness).max(0.0);
                (2.0 * width * flange_thickness + web_h * web_thickness).max(0.0)
            }
            Self::CShape {
                width,
                height,
                web_thickness,
                flange_thickness,
            } => {
                let web_h = (height - 2.0 * flange_thickness).max(0.0);
                (2.0 * width * flange_thickness + web_h * web_thickness).max(0.0)
            }
            Self::LShape {
                width,
                height,
                thickness,
            } => (width * thickness + (height - thickness).max(0.0) * thickness).max(0.0),
            Self::TShape {
                width,
                height,
                web_thickness,
                flange_thickness,
            } => {
                let web_h = (height - flange_thickness).max(0.0);
                (width * flange_thickness + web_h * web_thickness).max(0.0)
            }
            Self::Custom { region } => region.area(),
        }
    }

    pub fn aabb2(&self) -> Option<Aabb2> {
        match self {
            Self::Rect { width, height }
            | Self::HollowRect { width, height, .. }
            | Self::IShape { width, height, .. }
            | Self::CShape { width, height, .. }
            | Self::LShape { width, height, .. }
            | Self::TShape { width, height, .. } => Some(Aabb2 {
                min: [-0.5 * width, -0.5 * height],
                max: [0.5 * width, 0.5 * height],
            }),
            Self::Circle { radius } => Some(Aabb2 {
                min: [-radius, -radius],
                max: [*radius, *radius],
            }),
            Self::Pipe { outer_diameter, .. } => {
                let r = 0.5 * outer_diameter;
                Some(Aabb2 {
                    min: [-r, -r],
                    max: [r, r],
                })
            }
            Self::Custom { region } => region.aabb2(),
        }
    }

    /// Returns a CCW outer ring (and optional CW hole) centered on `(0, 0)` for rendering/sweeps.
    pub fn to_polygon(&self, arc_segments: usize) -> Polygon2 {
        let segs = arc_segments.max(8);
        match self {
            Self::Rect { width, height } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                Polygon2 {
                    outer: vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]],
                    holes: Vec::new(),
                }
            }
            Self::Circle { radius } => Polygon2 {
                outer: circle_ring(*radius, segs, true),
                holes: Vec::new(),
            },
            Self::HollowRect {
                width,
                height,
                wall_thickness,
            } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                let (iw, ih) = (hw - wall_thickness, hh - wall_thickness);
                Polygon2 {
                    outer: vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]],
                    holes: vec![vec![[-iw, -ih], [-iw, ih], [iw, ih], [iw, -ih]]],
                }
            }
            Self::Pipe {
                outer_diameter,
                wall_thickness,
            } => {
                let ro = 0.5 * outer_diameter;
                let ri = (ro - wall_thickness).max(EPS);
                Polygon2 {
                    outer: circle_ring(ro, segs, true),
                    holes: vec![circle_ring(ri, segs, false)],
                }
            }
            Self::IShape {
                width,
                height,
                web_thickness,
                flange_thickness,
                ..
            } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                let htw = 0.5 * web_thickness;
                let y_in = hh - flange_thickness;
                Polygon2 {
                    outer: vec![
                        [-hw, -hh],
                        [hw, -hh],
                        [hw, -y_in],
                        [htw, -y_in],
                        [htw, y_in],
                        [hw, y_in],
                        [hw, hh],
                        [-hw, hh],
                        [-hw, y_in],
                        [-htw, y_in],
                        [-htw, -y_in],
                        [-hw, -y_in],
                    ],
                    holes: Vec::new(),
                }
            }
            Self::CShape {
                width,
                height,
                web_thickness,
                flange_thickness,
            } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                let x_in = -hw + web_thickness;
                let y_in = hh - flange_thickness;
                Polygon2 {
                    outer: vec![
                        [-hw, -hh],
                        [hw, -hh],
                        [hw, -y_in],
                        [x_in, -y_in],
                        [x_in, y_in],
                        [hw, y_in],
                        [hw, hh],
                        [-hw, hh],
                    ],
                    holes: Vec::new(),
                }
            }
            Self::LShape {
                width,
                height,
                thickness,
            } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                Polygon2 {
                    outer: vec![
                        [-hw, -hh],
                        [hw, -hh],
                        [hw, -hh + thickness],
                        [-hw + thickness, -hh + thickness],
                        [-hw + thickness, hh],
                        [-hw, hh],
                    ],
                    holes: Vec::new(),
                }
            }
            Self::TShape {
                width,
                height,
                web_thickness,
                flange_thickness,
            } => {
                let (hw, hh) = (0.5 * width, 0.5 * height);
                let htw = 0.5 * web_thickness;
                let y_in = hh - flange_thickness;
                Polygon2 {
                    outer: vec![
                        [-htw, -hh],
                        [htw, -hh],
                        [htw, y_in],
                        [hw, y_in],
                        [hw, hh],
                        [-hw, hh],
                        [-hw, y_in],
                        [-htw, y_in],
                    ],
                    holes: Vec::new(),
                }
            }
            Self::Custom { region } => region.to_polygon(0.01),
        }
    }
}

fn circle_ring(radius: f64, segments: usize, ccw: bool) -> Vec<Point2> {
    let mut ring = Vec::with_capacity(segments);
    for i in 0..segments {
        let frac = (i as f64) / (segments as f64);
        let ang = if ccw {
            2.0 * PI * frac
        } else {
            -2.0 * PI * frac
        };
        ring.push([radius * ang.cos(), radius * ang.sin()]);
    }
    ring
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum VerticalSpan {
    Fixed {
        height: f64,
    },
    ToStorey {
        #[serde(rename = "topStoreyId")]
        top_storey_id: String,
        #[serde(rename = "topOffset")]
        top_offset: f64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Placement2 {
    pub position: Point3,
    pub rotation_z: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorldPlacement {
    pub latitude: f64,
    pub longitude: f64,
    pub elevation: f64,
    pub true_north_rad: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Aabb2 {
    pub min: Point2,
    pub max: Point2,
}

impl Aabb2 {
    pub fn from_point(p: Point2) -> Self {
        Self { min: p, max: p }
    }

    pub fn from_points(points: impl IntoIterator<Item = Point2>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut acc = Self::from_point(first);
        for p in iter {
            acc.expand_point(p);
        }
        Some(acc)
    }

    pub fn expand_point(&mut self, p: Point2) {
        self.min[0] = self.min[0].min(p[0]);
        self.min[1] = self.min[1].min(p[1]);
        self.max[0] = self.max[0].max(p[0]);
        self.max[1] = self.max[1].max(p[1]);
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Aabb3 {
    pub min: Point3,
    pub max: Point3,
}

impl Aabb3 {
    pub fn from_point(p: Point3) -> Self {
        Self { min: p, max: p }
    }

    pub fn from_points(points: impl IntoIterator<Item = Point3>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut acc = Self::from_point(first);
        for p in iter {
            acc.expand_point(p);
        }
        Some(acc)
    }

    pub fn expand_point(&mut self, p: Point3) {
        self.min[0] = self.min[0].min(p[0]);
        self.min[1] = self.min[1].min(p[1]);
        self.min[2] = self.min[2].min(p[2]);
        self.max[0] = self.max[0].max(p[0]);
        self.max[1] = self.max[1].max(p[1]);
        self.max[2] = self.max[2].max(p[2]);
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: [
                self.min[0].min(other.min[0]),
                self.min[1].min(other.min[1]),
                self.min[2].min(other.min[2]),
            ],
            max: [
                self.max[0].max(other.max[0]),
                self.max[1].max(other.max[1]),
                self.max[2].max(other.max[2]),
            ],
        }
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
            && self.min[2] <= other.max[2]
            && self.max[2] >= other.min[2]
    }
}

pub fn dist2(a: Point2, b: Point2) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

pub fn dist3(a: Point3, b: Point3) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn add3(a: Point3, b: Point3) -> Point3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: Point3, s: f64) -> Point3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot3(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn len3(a: Point3) -> f64 {
    dot3(a, a).sqrt()
}

pub fn ring_signed_area(ring: &[Point2]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let [x, y] = ring[0];
    let mut sum = 0.0;
    for pair in ring[1..].windows(2) {
        let (a, b) = (pair[0], pair[1]);
        sum += (a[0] - x) * (b[1] - y) - (b[0] - x) * (a[1] - y);
    }
    0.5 * sum
}

pub fn polygon_area(poly: &Polygon2) -> f64 {
    let outer = ring_signed_area(&poly.outer).abs();
    let holes: f64 = poly.holes.iter().map(|h| ring_signed_area(h).abs()).sum();
    (outer - holes).max(0.0)
}

pub fn point_on_segment(p: Point2, a: Point2, b: Point2, eps: f64) -> bool {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq == 0.0 {
        return dist2(p, a) <= eps;
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = [a[0] + t * dx, a[1] + t * dy];
    dist2(p, proj) <= eps
}

pub fn point_on_ring_boundary(p: Point2, ring: &[Point2], eps: f64) -> bool {
    let n = ring.len();
    if n == 0 {
        return false;
    }
    if n == 1 {
        return dist2(p, ring[0]) <= eps;
    }
    for i in 0..n {
        if point_on_segment(p, ring[i], ring[(i + 1) % n], eps) {
            return true;
        }
    }
    false
}

/// Ray-casting point-in-ring test for simple closed rings (open vertex list).
/// For points exactly on an edge, prefer checking `point_on_ring_boundary` explicitly.
pub fn point_in_ring(p: Point2, ring: &[Point2]) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = ring[i];
        let pj = ring[j];
        let crosses_y = (pi[1] > p[1]) != (pj[1] > p[1]);
        if crosses_y {
            let x_intersect = pj[0] + (p[1] - pj[1]) * (pi[0] - pj[0]) / (pi[1] - pj[1]);
            if p[0] < x_intersect {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub fn point_strictly_in_ring(p: Point2, ring: &[Point2], eps: f64) -> bool {
    !point_on_ring_boundary(p, ring, eps) && point_in_ring(p, ring)
}

pub fn point_in_polygon(p: Point2, poly: &Polygon2) -> bool {
    if !point_in_ring(p, &poly.outer) {
        return false;
    }
    for hole in &poly.holes {
        if point_in_ring(p, hole) {
            return false;
        }
    }
    true
}

/// Signed perpendicular distance from `p` to the infinite directed line `a -> b`.
/// Returns `None` if `a` and `b` coincide.
fn signed_line_distance(a: Point2, b: Point2, p: Point2) -> Option<f64> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    if len == 0.0 {
        return None;
    }
    Some((dx * (p[1] - a[1]) - dy * (p[0] - a[0])) / len)
}

/// True if open segments `(a1, a2)` and `(b1, b2)` cross strictly in their interiors
/// (endpoints stay at least `eps` away from the opposite line).
pub fn segments_properly_intersect(
    a1: Point2,
    a2: Point2,
    b1: Point2,
    b2: Point2,
    eps: f64,
) -> bool {
    let (Some(d1), Some(d2), Some(d3), Some(d4)) = (
        signed_line_distance(a1, a2, b1),
        signed_line_distance(a1, a2, b2),
        signed_line_distance(b1, b2, a1),
        signed_line_distance(b1, b2, a2),
    ) else {
        return false;
    };
    let a_straddles = (d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps);
    let b_straddles = (d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps);
    a_straddles && b_straddles
}

/// True if closed segments `[a1, a2]` and `[b1, b2]` intersect, overlap, or touch within `eps`.
pub fn segments_touch_or_intersect(
    a1: Point2,
    a2: Point2,
    b1: Point2,
    b2: Point2,
    eps: f64,
) -> bool {
    if point_on_segment(a1, b1, b2, eps)
        || point_on_segment(a2, b1, b2, eps)
        || point_on_segment(b1, a1, a2, eps)
        || point_on_segment(b2, a1, a2, eps)
    {
        return true;
    }
    segments_properly_intersect(a1, a2, b1, b2, eps)
}

pub fn compose_placement2(parent: &Placement2, child: &Placement2) -> Placement2 {
    let pos = transform_point3(child.position, parent);
    Placement2 {
        position: pos,
        rotation_z: parent.rotation_z + child.rotation_z,
    }
}

pub fn transform_point2(local: Point2, placement: &Placement2) -> Point2 {
    let (sin_r, cos_r) = placement.rotation_z.sin_cos();
    let x = local[0] * cos_r - local[1] * sin_r + placement.position[0];
    let y = local[0] * sin_r + local[1] * cos_r + placement.position[1];
    [x, y]
}

pub fn transform_point3(local: Point3, placement: &Placement2) -> Point3 {
    let [x, y] = transform_point2([local[0], local[1]], placement);
    [x, y, local[2] + placement.position[2]]
}
