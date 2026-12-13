//! Opt-in constraints on an explicit space outline. Never run a solver on load.
use crate::{
    dist2, BimboModel, BoundaryWall, Curve2, Entity, Point2, Region2, SpaceEntity, WallEntity,
    WallSide, EPS,
};

fn outline(space: &SpaceEntity) -> Result<&[Point2], String> {
    if let Region2::Polygon(p) = &space.geometry {
        if p.outer.len() >= 3 && p.holes.is_empty() {
            return Ok(&p.outer);
        }
    }
    Err(format!(
        "{} needs a simple straight outline without holes",
        space.id
    ))
}

struct Line {
    start: Point2,
    axis: Point2,
    len: f64,
}

fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

impl Line {
    fn new(
        model: &BimboModel,
        wall: &WallEntity,
        side: WallSide,
        sp: &SpaceEntity,
    ) -> Option<Self> {
        if !wall.room_bounding || wall.parent != sp.parent || wall.slant_rad != 0. {
            return None;
        }
        let Curve2::Line { start, end } = wall.curve else {
            return None;
        };
        let len = dist2(start, end);
        if !len.is_finite() || len < EPS {
            return None;
        }
        let axis = [(end[0] - start[0]) / len, (end[1] - start[1]) / len];
        let Entity::AssemblyType(t) = model.entities.get(&wall.type_id)?.as_ref() else {
            return None;
        };
        let (lo, hi) = wall.cross_axis_span(t.total_thickness());
        let d = match side {
            WallSide::Center => 0.,
            WallSide::Left => hi,
            WallSide::Right => lo,
        };
        Some(Self {
            start: [start[0] - d * axis[1], start[1] + d * axis[0]],
            axis,
            len,
        })
    }
    fn contains(&self, p: Point2) -> bool {
        let v = sub(p, self.start);
        let s = v[0] * self.axis[0] + v[1] * self.axis[1];
        cross(v, self.axis).abs() <= EPS && s >= -EPS && s <= self.len + EPS
    }
    fn intersection(&self, other: &Self) -> Option<Point2> {
        let d = cross(self.axis, other.axis);
        if d.abs() < EPS {
            return None;
        }
        let s = cross(sub(other.start, self.start), other.axis) / d;
        let p = [
            self.start[0] + s * self.axis[0],
            self.start[1] + s * self.axis[1],
        ];
        (self.contains(p) && other.contains(p)).then_some(p)
    }
}

/// Each edge must be supported by exactly one finite wall. Prefer the reference
/// line when a non-centered alignment makes it coincide with a face.
pub fn bind(model: &BimboModel, sp: &SpaceEntity) -> Result<Vec<BoundaryWall>, String> {
    let ring = outline(sp)?;
    let mut result = Vec::new();
    for (i, &p) in ring.iter().enumerate() {
        let q = ring[(i + 1) % ring.len()];
        let mut matched = None;
        for entity in model.entities.values() {
            let Entity::Wall(w) = entity.as_ref() else {
                continue;
            };
            for side in [WallSide::Center, WallSide::Left, WallSide::Right] {
                if Line::new(model, w, side, sp).is_some_and(|l| l.contains(p) && l.contains(q)) {
                    if matched.is_some() {
                        return Err(format!("{} edge {} has multiple walls", sp.id, i + 1));
                    }
                    matched = Some(BoundaryWall {
                        wall_id: w.id.clone(),
                        side,
                    });
                    break;
                }
            }
        }
        result.push(matched.ok_or_else(|| {
            format!(
                "{} edge {} has no continuous wall on its axis or face",
                sp.id,
                i + 1
            )
        })?);
    }
    Ok(result)
}

pub fn resolve(model: &BimboModel, sp: &SpaceEntity) -> Result<Region2, String> {
    let ring = outline(sp)?;
    let mut lines = Vec::new();
    if sp.boundary_walls.len() != ring.len() {
        return Err(format!("{} needs one wall per edge", sp.id));
    }
    for edge in &sp.boundary_walls {
        let line = model
            .entities
            .get(&edge.wall_id)
            .and_then(|e| match e.as_ref() {
                Entity::Wall(w) => Line::new(model, w, edge.side, sp),
                _ => None,
            });
        lines.push(line.ok_or_else(|| {
            format!(
                "{} cannot use wall {}. Detach or repair the outline",
                sp.id, edge.wall_id
            )
        })?);
    }
    let mut points = Vec::new();
    for i in 0..lines.len() {
        let prev = (i + lines.len() - 1) % lines.len();
        let p = lines[prev].intersection(&lines[i]).ok_or_else(|| {
            format!(
                "{} outline is open or ambiguous at corner {}. Check the walls or detach the room",
                sp.id,
                i + 1
            )
        })?;
        points.push(if dist2(p, ring[i]) <= EPS { ring[i] } else { p });
    }
    Ok(Region2::polygon(points, Vec::new()))
}

pub fn check(model: &BimboModel, sp: &SpaceEntity) -> Result<(), String> {
    if resolve(model, sp)? != sp.geometry {
        return Err(format!("{} outline differs from its walls", sp.id));
    }
    Ok(())
}
