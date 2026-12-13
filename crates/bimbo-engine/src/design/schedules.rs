use super::*;

#[derive(Debug, Serialize)]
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
                        (w.length() * index.resolve_entity_height(e).unwrap_or_default() - holes)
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
            _ => {}
        }
    }
    rows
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
