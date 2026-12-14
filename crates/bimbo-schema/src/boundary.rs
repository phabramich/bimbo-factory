//! Opt-in constraints on an explicit space outline. Never run a solver on load.
use crate::{
    dist2, point_in_ring, BimboModel, BoundaryWall, Curve2, Entity, Point2, Polygon2, Region2,
    SpaceEntity, WallEntity, WallSide, EPS,
};

const BOUNDARY_TOL: f64 = 1e-4;

fn outline(space: &SpaceEntity) -> Result<&Polygon2, String> {
    if let Region2::Polygon(p) = &space.geometry {
        if p.outer.len() >= 3 {
            return Ok(p);
        }
    }
    Err(format!("{} needs a simple straight outline", space.id))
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
        cross(v, self.axis).abs() <= BOUNDARY_TOL
            && s >= -BOUNDARY_TOL
            && s <= self.len + BOUNDARY_TOL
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
    let poly = outline(sp)?;
    let ring = &poly.outer;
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
    let poly = outline(sp)?;
    let ring = &poly.outer;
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
    for hole in &poly.holes {
        if hole.iter().any(|&v| !point_in_ring(v, &points)) {
            return Err(format!("{} interior hole falls outside bound walls", sp.id));
        }
    }
    Ok(Region2::polygon(points, poly.holes.clone()))
}

fn regions_close(a: &Region2, b: &Region2, tol: f64) -> bool {
    let (Region2::Polygon(pa), Region2::Polygon(pb)) = (a, b) else {
        return false;
    };
    if pa.outer.len() != pb.outer.len() || pa.holes.len() != pb.holes.len() {
        return false;
    }
    if !pa
        .outer
        .iter()
        .zip(&pb.outer)
        .all(|(&x, &y)| dist2(x, y) <= tol)
    {
        return false;
    }
    pa.holes.iter().zip(&pb.holes).all(|(ha, hb)| {
        ha.len() == hb.len() && ha.iter().zip(hb).all(|(&x, &y)| dist2(x, y) <= tol)
    })
}

pub fn check(model: &BimboModel, sp: &SpaceEntity) -> Result<(), String> {
    let resolved = resolve(model, sp)?;
    if !regions_close(&resolved, &sp.geometry, BOUNDARY_TOL) {
        return Err(format!("{} outline differs from its walls", sp.id));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        AssemblyTypeEntity, AssemblyUsage, BuildingEntity, BuildingKind, EntityMeta, JoinPolicy,
        LayerRole, MaterialCategory, MaterialEntity, MaterialLayer, Placement2, SpaceFunction,
        StoreyEntity, StoreyKind, VerticalSpan, WallAlignment,
    };
    use std::sync::Arc;

    fn sample_room_model(wall_shift_y: f64, with_hole: bool) -> (BimboModel, SpaceEntity) {
        let mut model = BimboModel::empty_site("site:1", "Site");
        let entities = vec![
            Entity::Material(MaterialEntity {
                id: "mat:1".into(),
                name: "Brick".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Brick,
                color: "#CC6644".into(),
                opacity: 1.0,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "W200".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:1".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "B".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "L1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Wall(WallEntity {
                id: "wall:s".into(),
                name: "S".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, wall_shift_y], [5.0, wall_shift_y]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "wall:e".into(),
                name: "E".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([5.0, 0.0], [5.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "wall:n".into(),
                name: "N".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([5.0, 4.0], [0.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "wall:w".into(),
                name: "W".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 4.0], [0.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        ];
        for e in entities {
            model.entities.insert(e.id().to_owned(), Arc::new(e));
        }
        let holes = if with_hole {
            vec![vec![[2.0, 1.5], [2.0, 2.5], [2.5, 2.5], [2.5, 1.5]]]
        } else {
            Vec::new()
        };
        let sp = SpaceEntity {
            id: "space:1".into(),
            name: "Room".into(),
            parent: Some("storey:1".into()),
            meta: EntityMeta::default(),
            function: SpaceFunction::Living,
            number: Some("101".into()),
            geometry: Region2::polygon(vec![[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]], holes),
            base_offset: 0.0,
            height: 3.0,
            unheated: false,
            boundary_walls: Vec::new(),
        };
        (model, sp)
    }

    #[test]
    fn bind_accepts_submillimeter_tolerance_and_preserves_holes() {
        let (mut model, mut sp) = sample_room_model(0.00005, true);
        let bound = bind(&model, &sp).unwrap();
        assert_eq!(bound.len(), 4);
        sp.boundary_walls = bound;
        model
            .entities
            .insert(sp.id.clone(), Arc::new(Entity::Space(sp.clone())));
        assert!(check(&model, &sp).is_ok());

        // Move north wall inward to y = 3.0 -> hole stays inside and is preserved.
        if let Some(arc) = model.entities.get_mut("wall:n") {
            if let Entity::Wall(orig) = arc.as_ref() {
                let mut w = orig.clone();
                w.curve = Curve2::line([5.0, 3.0], [0.0, 3.0]);
                *arc = Arc::new(Entity::Wall(w));
            }
        }
        let resolved = resolve(&model, &sp).unwrap();
        assert!(matches!(resolved, Region2::Polygon(_)));
        if let Region2::Polygon(poly) = resolved {
            assert_eq!(poly.holes.len(), 1);
            assert!((poly.outer[2][1] - 3.0).abs() < 1e-6);
        }
    }
}
