use bimbo_schema::{
    point_in_polygon, transform_point2, Aabb2, Aabb3, BimboModel, BuildingKind, Entity, EntityId,
    EntityType, ModelIndex, Point3, Polygon2, RampPart, SpaceFunction, StoreyKind, EPS,
};
use serde::{Deserialize, Serialize};

use super::insolation::index_spaces_by_storey;
use super::keo::polygon_interior_anchor;
use super::NormStatus;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ParkingConfig {
    pub min_headroom_m: f64,
    pub max_ramp_slope: f64,
    pub min_ramp_width_m: f64,
    pub min_stall_width_m: f64,
    pub min_stall_length_m: f64,
}

impl Default for ParkingConfig {
    fn default() -> Self {
        Self {
            min_headroom_m: 2.10,
            max_ramp_slope: 0.16,
            min_ramp_width_m: 3.50,
            min_stall_width_m: 2.50,
            min_stall_length_m: 5.30,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkingFinding {
    pub rule_code: String,
    pub severity: NormStatus,
    pub title: String,
    pub message: String,
    pub entity_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<Point3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkingReport {
    pub checked_zones: usize,
    pub checked_ramps: usize,
    pub findings: Vec<ParkingFinding>,
    pub status: NormStatus,
}

pub fn evaluate_parking(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    cfg: &ParkingConfig,
) -> ParkingReport {
    let spaces_by_storey = index_spaces_by_storey(model, index);
    let mut findings = Vec::new();
    let mut checked_zones = 0usize;
    let mut checked_ramps = 0usize;

    // Gather overhead obstacles (beams, MEP segments, ceiling slabs) with world AABBs
    let mut overhead_items: Vec<(EntityId, Aabb3)> = Vec::new();
    for entity in model.entities.values() {
        if matches!(
            entity.as_ref(),
            Entity::Member(_) | Entity::MepSegment(_) | Entity::Slab(_)
        ) {
            if let Some(bb) = index.world_aabb(entity.id()) {
                overhead_items.push((entity.id().to_owned(), bb));
            }
        }
    }

    let mut columns: Vec<(EntityId, Aabb3)> = Vec::new();
    for entity in index.entities_of_type(EntityType::Column) {
        if let Some(bb) = index.world_aabb(entity.id()) {
            columns.push((entity.id().to_owned(), bb));
        }
    }

    // Check parking spaces
    for (storey_id, list) in &spaces_by_storey {
        let is_parking_storey = is_parking_context_storey(index, storey_id);
        let floor_z = index
            .world_placement_of_storey(storey_id)
            .map_or(0.0, |p| p.position[2]);

        for &(sp, ref world_poly) in list {
            if sp.function != SpaceFunction::Parking && !is_parking_storey {
                continue;
            }
            if sp.function != SpaceFunction::Parking {
                continue;
            }
            checked_zones += 1;
            let sp_z0 = floor_z + sp.base_offset;
            let sp_z1 = sp_z0 + sp.height;
            let Some(sp_bb2) = Aabb2::from_points(world_poly.outer.iter().copied()) else {
                continue;
            };
            let anchor = polygon_interior_anchor(world_poly);

            // 1. Headroom check against beams & MEP above floor
            let mut min_clear = sp.height;
            let mut low_obstacle: Option<(EntityId, f64)> = None;
            for (obs_id, obb) in &overhead_items {
                if !aabb2_intersects_aabb3(&sp_bb2, obb) {
                    continue;
                }
                // Only count obstacles whose bottom hangs below ceiling and above floor + 0.3m
                if obb.min[2] > sp_z0 + 0.3 && obb.min[2] < sp_z1 - 0.01 {
                    // Verify XY overlap with polygon (center or corners)
                    let obs_c = [
                        0.5 * (obb.min[0] + obb.max[0]),
                        0.5 * (obb.min[1] + obb.max[1]),
                    ];
                    if point_in_polygon(obs_c, world_poly) || rect_hits_poly(obb, world_poly) {
                        let clear = obb.min[2] - sp_z0;
                        if clear < min_clear {
                            min_clear = clear;
                            low_obstacle = Some((obs_id.clone(), obb.min[2]));
                        }
                    }
                }
            }
            if min_clear < cfg.min_headroom_m - 1e-4 {
                let mut ids = vec![sp.id.clone()];
                if let Some((ref oid, _)) = low_obstacle {
                    ids.push(oid.clone());
                }
                findings.push(ParkingFinding {
                    rule_code: "PARKING_HEADROOM".to_owned(),
                    severity: NormStatus::Fail,
                    title: format!("Недостаточная высота проезда в «{}»", sp.name),
                    message: format!(
                        "Высота в свету {:.2} м меньше минимальной по СП 113.13330 ({:.2} м).",
                        min_clear, cfg.min_headroom_m
                    ),
                    entity_ids: ids,
                    storey_id: Some(storey_id.clone()),
                    point: Some([
                        anchor[0],
                        anchor[1],
                        low_obstacle.map_or(sp_z0 + min_clear, |(_, z)| z),
                    ]),
                    measured: Some(round3(min_clear)),
                    limit: Some(cfg.min_headroom_m),
                });
            }

            // 2. Column intrusion into parking stall / zone
            for (col_id, cbb) in &columns {
                if cbb.min[2] >= sp_z1 - 0.05 || cbb.max[2] <= sp_z0 + 0.05 {
                    continue;
                }
                let col_c = [
                    0.5 * (cbb.min[0] + cbb.max[0]),
                    0.5 * (cbb.min[1] + cbb.max[1]),
                ];
                if point_in_polygon(col_c, world_poly) {
                    findings.push(ParkingFinding {
                        rule_code: "PARKING_COLUMN_INTRUSION".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Колонна попадает в машиноместо «{}»", sp.name),
                        message: format!(
                            "Колонна {} перекрывает габарит парковочного пространства «{}».",
                            col_id, sp.name
                        ),
                        entity_ids: vec![sp.id.clone(), col_id.clone()],
                        storey_id: Some(storey_id.clone()),
                        point: Some([col_c[0], col_c[1], sp_z0 + 1.0]),
                        measured: None,
                        limit: None,
                    });
                }
            }

            // 3. Individual stall dimensions check (stall-sized 10..30 m² or marked ММ/P-/STALL)
            let area = sp.geometry.area();
            let marked_stall =
                sp.meta.mark.as_deref().is_some_and(|m| {
                    m.starts_with("ММ") || m.starts_with("P-") || m.contains("STALL")
                });
            if marked_stall || (10.0..=30.0).contains(&area) {
                let (short_s, long_s) = oriented_extents(world_poly);
                if short_s < cfg.min_stall_width_m - 1e-3 || long_s < cfg.min_stall_length_m - 1e-3
                {
                    let (measured, limit) =
                        if cfg.min_stall_length_m - long_s > cfg.min_stall_width_m - short_s {
                            (long_s, cfg.min_stall_length_m)
                        } else {
                            (short_s, cfg.min_stall_width_m)
                        };
                    findings.push(ParkingFinding {
                        rule_code: "PARKING_STALL_SIZE".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Ненормативный габарит машиноместа «{}»", sp.name),
                        message: format!(
                            "Габарит {:.2} × {:.2} м меньше стандарта {:.2} × {:.2} м.",
                            short_s, long_s, cfg.min_stall_width_m, cfg.min_stall_length_m
                        ),
                        entity_ids: vec![sp.id.clone()],
                        storey_id: Some(storey_id.clone()),
                        point: Some([anchor[0], anchor[1], sp_z0 + 0.5]),
                        measured: Some(round3(measured)),
                        limit: Some(limit),
                    });
                }
            }
        }
    }

    // Check parking ramps
    for entity in index.entities_of_type(EntityType::Ramp) {
        let Entity::Ramp(ramp) = entity else {
            continue;
        };
        let Some(storey_id) = index.storey_of(&ramp.id) else {
            continue;
        };
        let is_parking_ramp = is_parking_context_storey(index, storey_id)
            || ramp.name.to_lowercase().contains("паркинг")
            || ramp.name.to_lowercase().contains("рамп")
            || ramp
                .parts
                .iter()
                .any(|p| matches!(p, RampPart::Run { width, .. } if *width >= 2.8));
        if !is_parking_ramp {
            continue;
        }
        checked_ramps += 1;
        let frame = index
            .world_placement_of_storey(storey_id)
            .unwrap_or_default();
        let max_slope = ramp.max_allowed_slope.unwrap_or(cfg.max_ramp_slope);

        for (idx, part) in ramp.parts.iter().enumerate() {
            if let RampPart::Run {
                path,
                width,
                start_z,
                end_z,
            } = part
            {
                let len = path.length();
                if len <= EPS {
                    continue;
                }
                let mid2 = transform_point2(path.point_at_distance(0.5 * len), &frame);
                let z_mid = frame.position[2] + ramp.base_offset + 0.5 * (start_z + end_z);
                let slope = (end_z - start_z).abs() / len;

                if slope > max_slope + 1e-4 {
                    findings.push(ParkingFinding {
                        rule_code: "PARKING_RAMP_SLOPE".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Превышен уклон рампы «{}»", ramp.name),
                        message: format!(
                            "Участок #{} рампы «{}» имеет уклон {:.1}% (норма ≤ {:.1}%).",
                            idx + 1,
                            ramp.name,
                            slope * 100.0,
                            max_slope * 100.0
                        ),
                        entity_ids: vec![ramp.id.clone()],
                        storey_id: Some(storey_id.to_owned()),
                        point: Some([mid2[0], mid2[1], z_mid]),
                        measured: Some(round3(slope)),
                        limit: Some(max_slope),
                    });
                }
                if *width < cfg.min_ramp_width_m - 1e-4 {
                    findings.push(ParkingFinding {
                        rule_code: "PARKING_RAMP_WIDTH".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Узкая рампа паркинга «{}»", ramp.name),
                        message: format!(
                            "Ширина рампы «{}» ({:.2} м) меньше минимальной ({:.2} м).",
                            ramp.name, width, cfg.min_ramp_width_m
                        ),
                        entity_ids: vec![ramp.id.clone()],
                        storey_id: Some(storey_id.to_owned()),
                        point: Some([mid2[0], mid2[1], z_mid]),
                        measured: Some(round3(*width)),
                        limit: Some(cfg.min_ramp_width_m),
                    });
                }

                // Check headroom over ramp run
                let ramp_bb2 = Aabb2 {
                    min: [mid2[0] - 0.5 * width, mid2[1] - 0.5 * width],
                    max: [mid2[0] + 0.5 * width, mid2[1] + 0.5 * width],
                };
                let z_max_run = frame.position[2] + ramp.base_offset + start_z.max(*end_z);
                for (obs_id, obb) in &overhead_items {
                    if !aabb2_intersects_aabb3(&ramp_bb2, obb) {
                        continue;
                    }
                    if obb.min[2] > z_max_run - 0.5 && obb.min[2] < z_max_run + cfg.min_headroom_m {
                        let clear = obb.min[2] - z_max_run;
                        if clear > 0.2 && clear < cfg.min_headroom_m - 1e-4 {
                            findings.push(ParkingFinding {
                                rule_code: "PARKING_HEADROOM".to_owned(),
                                severity: NormStatus::Fail,
                                title: format!("Низкий габарит над рампой «{}»", ramp.name),
                                message: format!(
                                    "Просвет {:.2} м под {} меньше минимального ({:.2} м).",
                                    clear, obs_id, cfg.min_headroom_m
                                ),
                                entity_ids: vec![ramp.id.clone(), obs_id.clone()],
                                storey_id: Some(storey_id.to_owned()),
                                point: Some([mid2[0], mid2[1], obb.min[2]]),
                                measured: Some(round3(clear)),
                                limit: Some(cfg.min_headroom_m),
                            });
                        }
                    }
                }
            }
        }
    }

    let status = if checked_zones == 0 && checked_ramps == 0 {
        NormStatus::NotApplicable
    } else if findings.iter().any(|f| f.severity == NormStatus::Fail) {
        NormStatus::Fail
    } else if !findings.is_empty() {
        NormStatus::Warn
    } else {
        NormStatus::Pass
    };

    ParkingReport {
        checked_zones,
        checked_ramps,
        findings,
        status,
    }
}

fn is_parking_context_storey(index: &ModelIndex<'_>, storey_id: &str) -> bool {
    if let Some(Entity::Storey(st)) = index.get(storey_id) {
        if st.kind == StoreyKind::Basement {
            return true;
        }
    }
    if let Some(bldg_id) = index.building_of(storey_id) {
        if let Some(Entity::Building(b)) = index.get(bldg_id) {
            if b.kind == BuildingKind::Parking {
                return true;
            }
        }
    }
    false
}

fn aabb2_intersects_aabb3(a: &Aabb2, b: &Aabb3) -> bool {
    a.min[0] <= b.max[0] && a.max[0] >= b.min[0] && a.min[1] <= b.max[1] && a.max[1] >= b.min[1]
}

fn rect_hits_poly(bb: &Aabb3, poly: &Polygon2) -> bool {
    let corners = [
        [bb.min[0], bb.min[1]],
        [bb.max[0], bb.min[1]],
        [bb.max[0], bb.max[1]],
        [bb.min[0], bb.max[1]],
    ];
    corners.iter().any(|&c| point_in_polygon(c, poly))
}

fn oriented_extents(poly: &Polygon2) -> (f64, f64) {
    let mut best_short = f64::INFINITY;
    let mut best_long = 0.0_f64;
    let n = poly.outer.len();
    for i in 0..n {
        let a = poly.outer[i];
        let b = poly.outer[(i + 1) % n];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len <= 1e-6 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &poly.outer {
            let pu = p[0] * ux + p[1] * uy;
            let pv = -p[0] * uy + p[1] * ux;
            min_u = min_u.min(pu);
            max_u = max_u.max(pu);
            min_v = min_v.min(pv);
            max_v = max_v.max(pv);
        }
        let eu = max_u - min_u;
        let ev = max_v - min_v;
        let short = eu.min(ev);
        let long = eu.max(ev);
        if short < best_short {
            best_short = short;
            best_long = long;
        }
    }
    if best_short.is_finite() {
        (best_short, best_long)
    } else {
        (0.0, 0.0)
    }
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1000.0).round() / 1000.0
}
