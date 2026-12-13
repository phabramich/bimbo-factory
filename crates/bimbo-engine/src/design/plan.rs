use super::*;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Item {
    pub id: String,
    pub name: String,
    pub layer: &'static str,
    pub kind: String,
    pub spec: String,
    pub paths: Vec<Vec<Point2>>,
    pub closed: bool,
    pub center: Point2,
    pub approximate: bool,
    pub dims: Vec<f64>,
    #[serde(skip)]
    pub signature: String,
    #[serde(skip)]
    pub stack: Option<(String, Point2, Point2)>,
    #[serde(skip)]
    pub fingerprint: String,
}

pub(super) struct Plans {
    pub floors: BTreeMap<String, Vec<Item>>,
    pub levels: BTreeMap<String, Vec<(f64, String)>>,
}

fn region(r: &Region2) -> Vec<Vec<Point2>> {
    let p = r.to_polygon(0.002);
    std::iter::once(p.outer).chain(p.holes).collect()
}

fn project(
    index: &ModelIndex<'_>,
    e: &Entity,
    sid: &str,
    hashes: &BTreeMap<&str, String>,
    history: bool,
) -> Option<Item> {
    let mut frame = index.world_placement_of_storey(sid)?;
    let z = frame.position[2];
    let mut layer = "architecture";
    let mut kind = format!("{:?}", e.entity_type());
    let mut closed = true;
    let mut approximate = false;
    let mut stack_name = None;
    let mut anchors = None;
    let mut dims = Vec::new();
    let mut extra = String::new();
    let ty = e.type_id().and_then(|id| index.get(id));
    let height = index.resolve_entity_height(e).unwrap_or_default();
    let mut paths = match e {
        Entity::Wall(w) => {
            if w.structural {
                layer = "structure"
            }
            let Entity::AssemblyType(t) = ty? else {
                return None;
            };
            dims.extend([w.base_offset, height, t.total_thickness()]);
            extra = format!("{} {}", w.room_bounding, w.slant_rad);
            vec![w.footprint_ring(t.total_thickness(), 0.002)]
        }
        Entity::Opening(o) => {
            layer = "openings";
            kind = format!("{:?}", o.kind);
            extra = format!("{} {}", o.flip_hand, o.flip_facing);
            match &o.placement {
                OpeningPlacement::Wall {
                    offset_along_axis: s,
                    sill_height,
                    width,
                    height,
                } => {
                    let host = index.get(o.parent.as_deref()?)?;
                    let curve = match host {
                        Entity::Wall(w) => &w.curve,
                        Entity::CurtainWall(w) => &w.curve,
                        _ => return None,
                    };
                    closed = false;
                    dims.extend([
                        *width,
                        *height,
                        *sill_height + host.vertical_span().map_or(0., |p| p.0),
                    ]);
                    let mut line = vec![curve.point_at_distance(*s)];
                    if matches!(curve, Curve2::Arc { .. }) {
                        line.push(curve.point_at_distance(s + width / 2.))
                    }
                    line.push(curve.point_at_distance(s + width));
                    vec![line]
                }
                OpeningPlacement::Planar { geometry } => {
                    if matches!(
                        o.parent.as_deref().and_then(|id| index.get(id)),
                        Some(Entity::Slab(_))
                    ) {
                        stack_name = Some("Slab opening".into())
                    }
                    region(geometry)
                }
            }
        }
        Entity::Slab(s) => {
            if s.structural {
                layer = "structure"
            }
            dims.push(s.elevation_offset);
            extra = format!("{:?} {:?}", s.kind, s.slope);
            region(&s.geometry)
        }
        Entity::Space(sp) => {
            layer = "spaces";
            extra = format!("{:?} {}", sp.function, sp.unheated);
            dims.extend([sp.base_offset, sp.height]);
            region(&sp.geometry)
        }
        Entity::Shaft(s) => {
            stack_name = Some("Shaft".into());
            frame = index.world_placement_of_frame(&s.id);
            region(&s.geometry)
        }
        Entity::Column(c) => {
            layer = "structure";
            let Entity::ProfileType(p) = ty? else {
                return None;
            };
            stack_name = Some("Column".into());
            let d = c.top_delta.unwrap_or_default();
            anchors = Some((
                transform_point2(c.base, &frame),
                transform_point2([c.base[0] + d[0], c.base[1] + d[1]], &frame),
            ));
            dims.extend([c.base_offset, height, d[0], d[1]]);
            let placement = Placement2 {
                position: [c.base[0], c.base[1], 0.],
                rotation_z: c.rotation_z,
            };
            vec![p
                .profile
                .to_polygon(24)
                .outer
                .into_iter()
                .map(|p| transform_point2(p, &placement))
                .collect()]
        }
        Entity::MepSegment(s) => {
            layer = "mep";
            closed = false;
            frame = index.mep_system_frame(s.parent.as_deref()?);
            let line = index.mep_segment_curve3(e.id())?.sample_polyline(0.002);
            let (a, b) = (line.first()?, line.last()?);
            let (p, r) = (transform_point3(*a, &frame), transform_point3(*b, &frame));
            if (p[2] - r[2]).abs() >= 0.5
                && (p[0] - r[0]).hypot(p[1] - r[1]) <= 0.25
                && line.len() == 2
            {
                let (lo, hi) = if p[2] < r[2] { (p, r) } else { (r, p) };
                stack_name = Some(format!("Riser · {}", s.parent.as_deref()?));
                anchors = Some(([lo[0], lo[1]], [hi[0], hi[1]]));
            }
            extra = format!("{:?}", s.kind);
            dims.extend([
                p[2].min(r[2]) - z,
                p[2].max(r[2]) - z,
                s.insulation_thickness.unwrap_or_default(),
            ]);
            vec![line.iter().map(|p| [p[0], p[1]]).collect()]
        }
        Entity::Member(m) => {
            layer = "structure";
            closed = false;
            vec![m
                .curve
                .sample_polyline(0.002)
                .iter()
                .map(|p| {
                    dims.push(p[2]);
                    [p[0], p[1]]
                })
                .collect()]
        }
        Entity::GridAxis(g) => {
            closed = false;
            vec![g.curve.sample_polyline(0.002)]
        }
        Entity::CurtainWall(c) => {
            closed = false;
            dims.extend([c.base_offset, height]);
            vec![c.curve.sample_polyline(0.002)]
        }
        Entity::FamilyInstance(_)
        | Entity::Footing(_)
        | Entity::Stair(_)
        | Entity::Ramp(_)
        | Entity::Roof(_)
        | Entity::Covering(_)
        | Entity::Railing(_)
        | Entity::Reinforcement(_) => {
            if let Entity::FamilyInstance(f) = e {
                layer = "equipment";
                extra = format!(
                    "{} {:?} {:?}",
                    f.mirrored,
                    f.material_override_id,
                    index
                        .world_placement_of_family_instance(e.id())
                        .map(|p| p.rotation)
                );
            } else if matches!(e, Entity::Footing(_) | Entity::Reinforcement(_)) {
                layer = "structure"
            }
            approximate = true;
            let a = index.world_aabb(e.id())?;
            frame = Placement2::default();
            let ([x, y, l], [u, v, h]) = (a.min, a.max);
            dims.extend([l - z, h - l]);
            vec![vec![[x, y], [u, y], [u, v], [x, v]]]
        }
        _ => return None,
    };
    for p in paths.iter_mut().flatten() {
        *p = transform_point2(*p, &frame)
    }
    let bounds = Aabb2::from_points(paths.iter().flatten().copied())?;
    let center = [
        (bounds.min[0] + bounds.max[0]) / 2.,
        (bounds.min[1] + bounds.max[1]) / 2.,
    ];
    let (a, b) = anchors.unwrap_or((center, center));
    let spec = ty.map_or(extra.clone(), |t| t.name().to_owned());
    let signature = format!(
        "{}:{}:{}:{}",
        layer,
        e.type_id().unwrap_or_default(),
        ty.and_then(|t| hashes.get(t.id()))
            .map_or("", String::as_str),
        extra
    );
    Some(Item {
        id: e.id().into(),
        name: e.name().into(),
        layer,
        kind,
        spec,
        paths,
        closed,
        center,
        approximate,
        dims,
        signature,
        stack: stack_name.map(|k| (k, a, b)),
        fingerprint: if history {
            crate::fingerprint_value(&json!(e))
        } else {
            String::new()
        },
    })
}

impl Plans {
    pub fn new(model: &BimboModel, q: &DesignQuery) -> Self {
        let index = ModelIndex::build(model);
        let mut floors = BTreeMap::new();
        let mut levels: BTreeMap<String, Vec<(f64, String)>> = BTreeMap::new();
        let mut types = BTreeMap::new();
        let visible = |e: &Entity| {
            q.phase_id
                .as_deref()
                .is_none_or(|p| index.entity_visible_in_phase(e, p))
        };
        for e in index.entities_of_type(EntityType::Storey) {
            let id = e.id();
            floors.insert(id.to_owned(), Vec::new());
            levels
                .entry(e.parent().unwrap_or_default().into())
                .or_default()
                .push((index.world_z_of_storey(id).unwrap_or_default(), id.into()));
        }
        for list in levels.values_mut() {
            list.sort_by(|a, b| a.0.total_cmp(&b.0))
        }
        let relevant = |e: &Entity| {
            if q.action == Action::Vertical {
                return matches!(
                    e,
                    Entity::Column(_)
                        | Entity::Shaft(_)
                        | Entity::Opening(OpeningEntity {
                            placement: OpeningPlacement::Planar { .. },
                            ..
                        })
                        | Entity::MepSegment(_)
                );
            }
            match q.layer.as_str() {
                "openings" | "Door" | "Window" => matches!(e, Entity::Opening(_)),
                "spaces" => matches!(e, Entity::Space(_)),
                "equipment" => matches!(e, Entity::FamilyInstance(_)),
                "mep" => matches!(e, Entity::MepSegment(_)),
                _ => true,
            }
        };
        for e in model.entities.values().filter(|e| relevant(e)) {
            if let Some(t) = e.type_id().and_then(|id| index.get(id)) {
                types
                    .entry(t.id())
                    .or_insert_with(|| crate::fingerprint_value(&json!(t)));
            }
        }
        let history = q.from == q.to && q.action == Action::Compare;
        for e in model
            .entities
            .values()
            .filter(|e| relevant(e) && visible(e))
        {
            let mut add = |id: &str| {
                if q.action == Action::Compare && id != q.from && id != q.to {
                    return;
                }
                if let Some(list) = floors.get_mut(id) {
                    if let Some(item) = project(&index, e, id, &types, history) {
                        if q.layer.is_empty() || item.layer == q.layer || item.kind == q.layer {
                            list.push(item)
                        }
                    }
                }
            };
            match e.as_ref() {
                Entity::Shaft(s) => {
                    let z0 = index
                        .world_z_of_storey(&s.base_storey_id)
                        .unwrap_or_default()
                        + s.base_offset;
                    let z1 = index
                        .world_z_of_storey(&s.top_storey_id)
                        .unwrap_or_default()
                        + s.top_offset;
                    for level in index.entities_of_type(EntityType::Storey) {
                        let Entity::Storey(floor) = level else {
                            continue;
                        };
                        let z = index.world_z_of_storey(level.id()).unwrap_or_default();
                        if z0 >= z + floor.height - EPS || z1 <= z + EPS {
                            continue;
                        }
                        if (q.action != Action::Compare
                            || level.id() == q.from
                            || level.id() == q.to)
                            && index.shaft_reaches_storey(s, level.id())
                        {
                            add(level.id())
                        }
                    }
                }
                Entity::MepSegment(seg) => {
                    let nodes =
                        [&seg.start_node_id, &seg.end_node_id].map(|id| match index.get(id) {
                            Some(Entity::MepNode(n)) => Some(n),
                            _ => None,
                        });
                    if let [Some(a), Some(b)] = nodes {
                        let low = if a.position[2] < b.position[2] { a } else { b };
                        if let Some(id) = low
                            .storey_id
                            .as_deref()
                            .or(a.storey_id.as_deref())
                            .or(b.storey_id.as_deref())
                        {
                            add(id)
                        } else if let Some(frame) = e
                            .parent()
                            .and_then(|id| index.get(id))
                            .and_then(Entity::parent)
                        {
                            let z = low.position[2]
                                + index
                                    .mep_system_frame(e.parent().unwrap_or_default())
                                    .position[2];
                            if let Some((_, id)) = levels
                                .get(frame)
                                .and_then(|l| l.iter().rev().find(|(h, _)| *h <= z + EPS))
                            {
                                add(id)
                            }
                        }
                    }
                }
                _ => {
                    if let Some(id) = index.storey_of(e.id()) {
                        add(id)
                    }
                }
            }
        }
        Self { floors, levels }
    }
}
