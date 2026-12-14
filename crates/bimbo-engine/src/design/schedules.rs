use std::f64::consts::PI;

use super::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRow {
    pub group: &'static str,
    pub level: String,
    pub level_id: String,
    pub id: String,
    pub mark: String,
    pub name: String,
    pub spec: String,
    pub quantity: f64,
    pub unit: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct ScheduleFilter {
    pub group: Option<String>,
    pub level: Option<String>,
    pub search: Option<String>,
    pub grouped: bool,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

fn curve3_length(curve: &Curve3) -> f64 {
    let pts = curve.sample_polyline(0.05);
    let mut sum = 0.0;
    for pair in pts.windows(2) {
        let dx = pair[1][0] - pair[0][0];
        let dy = pair[1][1] - pair[0][1];
        let dz = pair[1][2] - pair[0][2];
        sum += (dx * dx + dy * dy + dz * dz).sqrt();
    }
    sum
}

fn wall_effective_length(
    index: &ModelIndex<'_>,
    wall: &WallEntity,
    active: &dyn Fn(&Entity) -> bool,
) -> f64 {
    let len = wall.length();
    if len <= EPS
        || wall.join_policy != JoinPolicy::Auto
        || wall.slant_rad.abs() > EPS
        || !matches!(wall.curve, Curve2::Line { .. })
    {
        return len;
    }
    let Some(storey_id) = index.storey_of(&wall.id) else {
        return len;
    };
    let my_thick = match index.get(&wall.type_id) {
        Some(Entity::AssemblyType(a)) => a.total_thickness(),
        _ => 0.0,
    };
    if my_thick <= EPS {
        return len;
    }
    let p0 = wall.curve.start();
    let p1 = wall.curve.end();
    let u = wall.curve.tangent_at_distance(0.0);
    let mut delta = 0.0_f64;

    for end_pt in [p0, p1] {
        for sib in index.children_of(storey_id) {
            let Entity::Wall(other) = sib else {
                continue;
            };
            if other.id == wall.id
                || !active(sib)
                || other.join_policy != JoinPolicy::Auto
                || other.slant_rad.abs() > EPS
                || (other.base_offset - wall.base_offset).abs() > 1e-3
                || !matches!(other.curve, Curve2::Line { .. })
            {
                continue;
            }
            let other_thick = match index.get(&other.type_id) {
                Some(Entity::AssemblyType(a)) => a.total_thickness(),
                _ => 0.0,
            };
            if other_thick <= EPS {
                continue;
            }
            let ou = other.curve.tangent_at_distance(0.0);
            let sin_ang = (u[0] * ou[1] - u[1] * ou[0]).abs();
            if sin_ang < 0.1 {
                continue;
            }
            let op0 = other.curve.start();
            let olen = other.length();
            if olen <= EPS {
                continue;
            }
            let rel = [end_pt[0] - op0[0], end_pt[1] - op0[1]];
            let s_other = rel[0] * ou[0] + rel[1] * ou[1];
            let perp = (rel[0] * (-ou[1]) + rel[1] * ou[0]).abs();
            let tol = 0.5 * (my_thick + other_thick) + 0.02;
            if perp > tol {
                continue;
            }
            if s_other > 0.05 && s_other < olen - 0.05 {
                // T-junction: this wall terminates into interior of `other`
                delta -= (0.5 * other_thick / sin_ang).min(len * 0.45);
                break;
            }
            let at_other_end = s_other.abs() <= tol || (s_other - olen).abs() <= tol;
            if at_other_end {
                let strict_diff =
                    wall.structural != other.structural || (my_thick - other_thick).abs() > 1e-3;
                if strict_diff {
                    let i_win = (wall.structural, my_thick) > (other.structural, other_thick);
                    if i_win {
                        delta += (0.5 * other_thick / sin_ang).min(other_thick);
                    } else {
                        delta -= (0.5 * other_thick / sin_ang).min(len * 0.45);
                    }
                    break;
                }
            }
        }
    }

    (len + delta).max(0.0)
}

pub fn schedule_rows(model: &BimboModel, phase: Option<&str>) -> Vec<ScheduleRow> {
    let index = ModelIndex::build(model);
    let active = |e: &Entity| phase.is_none_or(|p| index.entity_visible_in_phase(e, p));
    let name = |id: &str| index.get(id).map_or(id.to_owned(), |e| e.name().to_owned());
    let mut rows = Vec::new();
    for e in model.entities.values().filter(|e| active(e)) {
        let level_id = index.storey_of(e.id()).unwrap_or_default();
        let catalog = e.type_id().and_then(|id| index.get(id));
        let spec = catalog.map_or("", Entity::name);
        let mut push = |group, spec: String, quantity, unit, detail| {
            rows.push(ScheduleRow {
                group,
                level: name(level_id),
                level_id: level_id.into(),
                id: e.id().into(),
                mark: e.meta().mark.clone().unwrap_or_default(),
                name: e.name().into(),
                spec,
                quantity,
                unit,
                detail,
            })
        };
        match e.as_ref() {
            Entity::Space(sp) => {
                let zones = index
                    .zones_of_space(e.id())
                    .iter()
                    .filter(|z| active(z))
                    .map(|z| z.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                push(
                    "spaces",
                    format!("{:?}", sp.function),
                    sp.geometry.area(),
                    "m²",
                    format!("{} · {}", sp.number.as_deref().unwrap_or_default(), zones),
                );
            }
            Entity::FamilyInstance(_) => {
                let info = if let Some(Entity::FamilyType(f)) = catalog {
                    format!(
                        "{:?} · {}",
                        f.category,
                        f.meta
                            .external_ref
                            .as_ref()
                            .and_then(|r| r.source_id.as_deref())
                            .unwrap_or_default()
                    )
                } else {
                    String::new()
                };
                push("equipment", spec.into(), 1., "pcs", info);
            }
            Entity::Opening(o) => {
                let group = match o.kind {
                    OpeningKind::Door | OpeningKind::Gate => "doors",
                    OpeningKind::Window | OpeningKind::Skylight => "windows",
                    _ => "voids",
                };
                let size = match &o.placement {
                    OpeningPlacement::Wall {
                        width,
                        height,
                        sill_height,
                        ..
                    } => format!(
                        "{:?} · {:.0} × {:.0} mm · +{:.0} mm",
                        o.kind,
                        width * 1000.,
                        height * 1000.,
                        sill_height * 1000.
                    ),
                    OpeningPlacement::Planar { geometry } => {
                        format!("{:?} · {:.3} m²", o.kind, geometry.area())
                    }
                };
                push(group, spec.into(), 1., "pcs", size);
            }
            Entity::Wall(_) | Entity::Slab(_) => {
                let Some(Entity::AssemblyType(t)) = catalog else {
                    continue;
                };
                let openings = index.openings_of(e.id());
                let area = match e.as_ref() {
                    Entity::Wall(w) => {
                        let holes: f64 = openings
                            .iter()
                            .filter(|o| active(o))
                            .filter_map(|o| match o {
                                Entity::Opening(OpeningEntity {
                                    placement: OpeningPlacement::Wall { width, height, .. },
                                    ..
                                }) => Some(width * height),
                                _ => None,
                            })
                            .sum();
                        let eff_len = wall_effective_length(&index, w, &active);
                        (eff_len * index.resolve_entity_height(e).unwrap_or_default() - holes)
                            .max(0.)
                    }
                    Entity::Slab(s) => {
                        let mut cuts = index.shaft_cutters_for_slab(s, phase, 0.002);
                        for o in openings.iter().filter(|o| active(o)) {
                            if let Entity::Opening(OpeningEntity {
                                placement: OpeningPlacement::Planar { geometry },
                                ..
                            }) = o
                            {
                                cuts.push(geometry.to_polygon(0.002))
                            }
                        }
                        if cuts.is_empty() {
                            s.geometry.area()
                        } else {
                            polygon_difference_area(&s.geometry.to_polygon(0.002), &cuts)
                        }
                    }
                    _ => continue,
                };
                for l in &t.layers {
                    push(
                        "materials",
                        name(&l.material_id),
                        area * l.thickness,
                        "m³",
                        format!(
                            "{} · {:.0} mm · {}",
                            t.name,
                            l.thickness * 1000.,
                            l.material_id
                        ),
                    )
                }
            }
            Entity::Column(_) => {
                let h = index.resolve_entity_height(e).unwrap_or_default();
                let vol = match catalog {
                    Some(Entity::ProfileType(pt)) => pt.profile.section_area() * h,
                    _ => 0.0,
                };
                push(
                    "structure",
                    spec.into(),
                    vol,
                    "m³",
                    format!("Колонна · h={:.2} м", h),
                );
            }
            Entity::Member(m) => {
                let len = (curve3_length(&m.curve) - m.start_setback - m.end_setback).max(0.0);
                let vol = match catalog {
                    Some(Entity::ProfileType(pt)) => pt.profile.section_area() * len,
                    _ => 0.0,
                };
                push(
                    "structure",
                    spec.into(),
                    vol,
                    "m³",
                    format!("{:?} · L={:.2} м", m.role, len),
                );
            }
            Entity::Footing(f) => {
                let vol = match (&f.geometry, catalog) {
                    (FootingGeometry::Point { depth, .. }, Some(Entity::ProfileType(pt))) => {
                        pt.profile.section_area() * *depth
                    }
                    (FootingGeometry::Strip { curve, depth }, Some(Entity::ProfileType(pt))) => {
                        let width = pt.profile.section_area() / depth.max(0.1);
                        curve.length() * width * *depth
                    }
                    (FootingGeometry::Polygon { region }, Some(Entity::AssemblyType(t))) => {
                        region.area() * t.total_thickness()
                    }
                    (FootingGeometry::Polygon { region }, _) => region.area() * 0.4,
                    _ => 0.0,
                };
                push("structure", spec.into(), vol, "m³", format!("{:?}", f.kind));
            }
            Entity::Reinforcement(reb) => {
                let density = match index.get(&reb.material_id) {
                    Some(Entity::Material(mat)) => mat.density_kg_m3.unwrap_or(7850.0),
                    _ => 7850.0,
                };
                let area_x = PI * (0.5 * reb.diameter) * (0.5 * reb.diameter);
                let vol_m3 = match &reb.spec {
                    RebarSpec::BarSet {
                        path, distribution, ..
                    } => {
                        let single_len: f64 = path.iter().map(curve3_length).sum();
                        let count = distribution.as_ref().map_or(1, |d| d.count.max(1));
                        single_len * f64::from(count) * area_x
                    }
                    RebarSpec::MeshSheet {
                        geometry,
                        step_x,
                        step_y,
                        diameter_y,
                        ..
                    } => {
                        let sheet_area = geometry.area();
                        let dy = diameter_y.unwrap_or(reb.diameter);
                        let area_y = PI * (0.5 * dy) * (0.5 * dy);
                        let len_y = if *step_x > 1e-6 {
                            sheet_area / *step_x
                        } else {
                            0.0
                        };
                        let len_x = if *step_y > 1e-6 {
                            sheet_area / *step_y
                        } else {
                            0.0
                        };
                        len_y * area_x + len_x * area_y
                    }
                };
                push(
                    "structure",
                    format!("Ø{:.0} мм · {}", reb.diameter * 1000.0, reb.grade),
                    vol_m3 * density,
                    "kg",
                    name(&reb.material_id),
                );
            }
            Entity::Roof(rf) => {
                let area = match &rf.form {
                    RoofForm::Footprint { geometry, .. } => geometry.area(),
                    RoofForm::Facets { planes } => planes
                        .iter()
                        .map(|p| {
                            if p.vertices.len() < 3 {
                                return 0.0;
                            }
                            let v0 = p.vertices[0];
                            let mut sum = [0.0, 0.0, 0.0];
                            for w in p.vertices[1..].windows(2) {
                                let a = [w[0][0] - v0[0], w[0][1] - v0[1], w[0][2] - v0[2]];
                                let b = [w[1][0] - v0[0], w[1][1] - v0[1], w[1][2] - v0[2]];
                                sum[0] += a[1] * b[2] - a[2] * b[1];
                                sum[1] += a[2] * b[0] - a[0] * b[2];
                                sum[2] += a[0] * b[1] - a[1] * b[0];
                            }
                            0.5 * (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt()
                        })
                        .sum(),
                    RoofForm::Freeform { .. } => 0.0,
                };
                push("envelope", spec.into(), area, "m²", "Кровля".to_owned());
            }
            Entity::CurtainWall(cw) => {
                let h = index.resolve_entity_height(e).unwrap_or_default();
                let area = cw.curve.length() * h;
                push(
                    "envelope",
                    spec.into(),
                    area,
                    "m²",
                    format!("Витраж · L={:.2} м · h={:.2} м", cw.curve.length(), h),
                );
            }
            Entity::Covering(cv) => {
                let area = match &cv.surface {
                    CoveringSurface::Horizontal { geometry, .. } => geometry.area(),
                    CoveringSurface::WallFace {
                        u_start,
                        u_end,
                        z_start,
                        z_end,
                        ..
                    } => (u_end - u_start).abs() * (z_end - z_start).abs(),
                };
                push(
                    "envelope",
                    spec.into(),
                    area,
                    "m²",
                    format!("{:?}", cv.kind),
                );
            }
            Entity::Stair(st) => {
                let len: f64 = st
                    .parts
                    .iter()
                    .map(|p| match p {
                        StairPart::Flight { path, .. } => path.length(),
                        StairPart::Landing { geometry, .. } => geometry.area().sqrt(),
                    })
                    .sum();
                push(
                    "circulation",
                    spec.into(),
                    len,
                    "m",
                    format!("Частей: {}", st.parts.len()),
                );
            }
            Entity::Ramp(rp) => {
                let len: f64 = rp
                    .parts
                    .iter()
                    .map(|p| match p {
                        RampPart::Run { path, .. } => path.length(),
                        RampPart::Landing { geometry, .. } => geometry.area().sqrt(),
                    })
                    .sum();
                push(
                    "circulation",
                    spec.into(),
                    len,
                    "m",
                    format!("Рампа · частей: {}", rp.parts.len()),
                );
            }
            Entity::Railing(rl) => {
                let len = match &rl.source {
                    RailingSource::Path { curves } => curves.iter().map(curve3_length).sum(),
                    RailingSource::Hosted { host_id, .. } => match index.get(host_id) {
                        Some(Entity::Wall(w)) => w.length(),
                        _ => 0.0,
                    },
                };
                push(
                    "circulation",
                    spec.into(),
                    len,
                    "m",
                    format!("h={:.2} м", rl.height),
                );
            }
            Entity::MepSegment(seg) => {
                let len = match (index.get(&seg.start_node_id), index.get(&seg.end_node_id)) {
                    (Some(Entity::MepNode(a)), Some(Entity::MepNode(b))) => {
                        let d = [
                            b.position[0] - a.position[0],
                            b.position[1] - a.position[1],
                            b.position[2] - a.position[2],
                        ];
                        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
                    }
                    _ => 0.0,
                };
                push(
                    "mep",
                    spec.into(),
                    len,
                    "m",
                    format!(
                        "{:?} · {}",
                        seg.kind,
                        name(seg.parent.as_deref().unwrap_or_default())
                    ),
                );
            }
            Entity::MepNode(mn) => {
                push(
                    "mep",
                    format!("{:?}", mn.kind),
                    1.0,
                    "pcs",
                    name(mn.parent.as_deref().unwrap_or_default()),
                );
            }
            _ => {}
        }
    }
    rows
}

pub fn filter_schedule_rows(
    mut rows: Vec<ScheduleRow>,
    filter: &ScheduleFilter,
) -> (Vec<ScheduleRow>, usize) {
    if let Some(ref g) = filter.group {
        let g = g.trim();
        if !g.is_empty() && g != "all" {
            rows.retain(|r| r.group == g);
        }
    }
    if let Some(ref lvl) = filter.level {
        let lvl = lvl.trim();
        if !lvl.is_empty() && lvl != "all" {
            rows.retain(|r| r.level_id == lvl || r.level == lvl);
        }
    }
    if let Some(ref q) = filter.search {
        let q = q.trim().to_ascii_lowercase();
        if !q.is_empty() {
            rows.retain(|r| {
                r.id.to_ascii_lowercase().contains(&q)
                    || r.name.to_ascii_lowercase().contains(&q)
                    || r.spec.to_ascii_lowercase().contains(&q)
                    || r.mark.to_ascii_lowercase().contains(&q)
                    || r.detail.to_ascii_lowercase().contains(&q)
            });
        }
    }
    if filter.grouped {
        let mut buckets: BTreeMap<
            (&'static str, String, String, &'static str),
            (ScheduleRow, usize),
        > = BTreeMap::new();
        for r in rows {
            let key = (r.group, r.level_id.clone(), r.spec.clone(), r.unit);
            buckets
                .entry(key)
                .and_modify(|(agg, cnt)| {
                    agg.quantity += r.quantity;
                    *cnt += 1;
                })
                .or_insert_with(|| (r, 1));
        }
        rows = buckets
            .into_values()
            .map(|(mut agg, cnt)| {
                agg.id = format!("{}:{}", agg.group, agg.spec);
                agg.detail = format!("{cnt} поз. · {}", agg.detail);
                agg
            })
            .collect();
    }
    let total = rows.len();
    let offset = filter.offset.unwrap_or(0).min(total);
    let end = filter
        .limit
        .map_or(total, |lim| offset.saturating_add(lim).min(total));
    let page = rows.into_iter().skip(offset).take(end - offset).collect();
    (page, total)
}

fn csv_field(s: &str) -> String {
    let prefix =
        if s.trim_start().starts_with(['=', '+', '-', '@']) || s.starts_with(['\r', '\n', '\t']) {
            "'"
        } else {
            ""
        };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}

pub fn schedule_csv(rows: &[ScheduleRow]) -> String {
    let mut out = String::from(
        "\u{feff}Group;Level;Level ID;Entity ID;Mark;Name;Type;Quantity;Unit;Detail\r\n",
    );
    for r in rows {
        let n = format!("{:.6}", r.quantity).replace('.', ",");
        out.push_str(
            &[
                r.group,
                &r.level,
                &r.level_id,
                &r.id,
                &r.mark,
                &r.name,
                &r.spec,
                &n,
                r.unit,
                &r.detail,
            ]
            .map(csv_field)
            .join(";"),
        );
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: Vec::new(),
        })
    }

    #[test]
    fn schedules_cover_all_groups_deduct_t_junction_and_paginate() {
        let mut m = BimboModel::empty_site("site:1", "Site");
        let add = |m: &mut BimboModel, e: Entity| {
            m.entities.insert(e.id().to_owned(), Arc::new(e));
        };
        add(
            &mut m,
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
                name: "Concrete".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#CCC".into(),
                opacity: 1.0,
                density_kg_m3: Some(2500.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );
        add(
            &mut m,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "Wall 200".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.20,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:col".into(),
                name: "Col 400".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::Rect {
                    width: 0.4,
                    height: 0.4,
                },
                material_id: "mat:c".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut m,
            Entity::Building(BuildingEntity {
                id: "b:1".into(),
                name: "B1".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
        );
        add(
            &mut m,
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "L1".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
        );
        // Main wall 10m x 0.2m x 3m -> vol = 6.0 m3
        add(
            &mut m,
            Entity::Wall(WallEntity {
                id: "wall:main".into(),
                name: "Main".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [10.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        // T-junction partition meeting Main at x=5 -> effective len 4.0 - 0.1 = 3.9m -> vol = 2.34 m3
        add(
            &mut m,
            Entity::Wall(WallEntity {
                id: "wall:part".into(),
                name: "Part".into(),
                parent: Some("st:1".into()),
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
        );
        // Column, Roof, Stair, MepNode
        add(
            &mut m,
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "C1".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:col".into(),
                base: [1.0, 1.0],
                top_delta: None,
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
        );
        add(
            &mut m,
            Entity::Roof(RoofEntity {
                id: "roof:1".into(),
                name: "R1".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                elevation_offset: 3.0,
                form: RoofForm::Footprint {
                    geometry: rect(0.0, 0.0, 10.0, 4.0),
                    default_slope_rad: 0.0,
                    default_overhang: 0.0,
                    edge_overrides: Vec::new(),
                },
            }),
        );
        add(
            &mut m,
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "S1".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([2.0, 2.0], [5.0, 2.0]),
                    width: 1.2,
                    riser_count: 15,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
            }),
        );
        add(
            &mut m,
            Entity::MepNode(MepNodeEntity {
                id: "mn:1".into(),
                name: "Valve".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                position: [2.0, 1.0, 1.5],
                kind: MepNodeKind::Tee,
                storey_id: Some("st:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            }),
        );

        let rows = schedule_rows(&m, None);
        let groups: Vec<&str> = rows.iter().map(|r| r.group).collect();
        assert!(groups.contains(&"materials"));
        assert!(groups.contains(&"structure"));
        assert!(groups.contains(&"envelope"));
        assert!(groups.contains(&"circulation"));
        assert!(groups.contains(&"mep"));

        let part_mat = rows
            .iter()
            .find(|r| r.group == "materials" && r.id == "wall:part")
            .unwrap();
        assert!(
            (part_mat.quantity - 2.34).abs() < 1e-6,
            "got {}",
            part_mat.quantity
        );

        let (filtered, total) = filter_schedule_rows(
            rows.clone(),
            &ScheduleFilter {
                group: Some("materials".into()),
                grouped: true,
                offset: Some(0),
                limit: Some(1),
                ..Default::default()
            },
        );
        assert_eq!(total, 1);
        assert_eq!(filtered.len(), 1);
        assert!((filtered[0].quantity - (6.0 + 2.34)).abs() < 1e-6);
    }
}
