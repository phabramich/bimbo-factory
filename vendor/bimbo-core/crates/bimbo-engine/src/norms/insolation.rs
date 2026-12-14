use std::collections::BTreeMap;
use std::f64::consts::PI;

use bimbo_schema::{
    point_in_polygon, transform_point2, Aabb2, BimboModel, Entity, EntityId, EntityType,
    ModelIndex, OpeningEntity, OpeningKind, OpeningPlacement, Point2, Point3, SpaceEntity,
    SpaceFunction, ZoneKind, EPS,
};
use serde::{Deserialize, Serialize};

use super::raycast::TriangleBvh;
use super::NormStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClimateZone {
    Northern,
    Central,
    Southern,
}

impl ClimateZone {
    pub fn from_latitude(lat_deg: f64) -> Self {
        if lat_deg.abs() >= 58.0 {
            Self::Northern
        } else if lat_deg.abs() >= 48.0 {
            Self::Central
        } else {
            Self::Southern
        }
    }

    pub fn default_day_of_year(self) -> u16 {
        match self {
            Self::Northern => 112, // Apr 22
            Self::Central => 81,   // Mar 22
            Self::Southern => 53,  // Feb 22
        }
    }

    pub fn required_continuous_minutes(self) -> u32 {
        match self {
            Self::Northern => 150, // 2h 30m
            Self::Central => 120,  // 2h 00m
            Self::Southern => 90,  // 1h 30m
        }
    }

    pub fn required_interrupted_minutes(self) -> u32 {
        match self {
            Self::Northern => 180, // 3h 00m
            Self::Central => 150,  // 2h 30m
            Self::Southern => 120, // 2h 00m
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InsolationConfig {
    pub latitude_deg: Option<f64>,
    pub longitude_deg: Option<f64>,
    pub true_north_rad: Option<f64>,
    pub climate_zone: Option<ClimateZone>,
    pub date_day_of_year: Option<u16>,
    pub step_minutes: u16,
    pub edge_exclusion_minutes: u16,
    pub min_sun_altitude_deg: f64,
    pub grazing_angle_deg: f64,
}

impl Default for InsolationConfig {
    fn default() -> Self {
        Self {
            latitude_deg: None,
            longitude_deg: None,
            true_north_rad: None,
            climate_zone: None,
            date_day_of_year: None,
            step_minutes: 1,
            edge_exclusion_minutes: 60,
            min_sun_altitude_deg: 7.0,
            grazing_angle_deg: 10.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInsolationResult {
    pub opening_id: EntityId,
    pub wall_id: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_name: Option<String>,
    pub point: Point3,
    pub outward_normal: Point3,
    pub total_minutes: u32,
    pub max_continuous_minutes: u32,
    pub required_continuous_minutes: u32,
    pub required_interrupted_minutes: u32,
    pub intervals: Vec<[u16; 2]>,
    pub interrupted_pass: bool,
    pub status: NormStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occluder_ids: Vec<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomInsolationResult {
    pub space_id: EntityId,
    pub space_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    pub habitable: bool,
    #[serde(default)]
    pub in_apartment: bool,
    pub window_ids: Vec<EntityId>,
    pub best_continuous_minutes: u32,
    pub best_total_minutes: u32,
    pub status: NormStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApartmentInsolationResult {
    pub zone_id: EntityId,
    pub name: String,
    pub habitable_room_count: usize,
    pub passing_room_count: usize,
    pub required_passing_rooms: usize,
    pub status: NormStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsolationReport {
    pub world_source: String,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub true_north_rad: f64,
    pub climate_zone: ClimateZone,
    pub day_of_year: u16,
    pub required_continuous_minutes: u32,
    pub required_interrupted_minutes: u32,
    pub windows: Vec<WindowInsolationResult>,
    pub rooms: Vec<RoomInsolationResult>,
    pub apartments: Vec<ApartmentInsolationResult>,
    pub passed_windows: usize,
    pub failed_windows: usize,
    pub passed_rooms: usize,
    pub failed_rooms: usize,
    pub status: NormStatus,
}

pub fn evaluate_insolation(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    bvh: &TriangleBvh,
    cfg: &InsolationConfig,
) -> InsolationReport {
    let site_world = model
        .roots
        .first()
        .and_then(|rid| index.get(rid))
        .and_then(|e| match e {
            Entity::Site(s) => s.world,
            _ => None,
        });

    let (lat_deg, lon_deg, tn_rad, world_source) = match (
        cfg.latitude_deg,
        cfg.longitude_deg,
        cfg.true_north_rad,
        site_world,
    ) {
        (Some(lat), Some(lon), tn, world) => (
            lat,
            lon,
            tn.or_else(|| world.map(|w| w.true_north_rad))
                .unwrap_or(0.0),
            "override".to_owned(),
        ),
        (lat_opt, lon_opt, tn_opt, Some(w)) => (
            lat_opt.unwrap_or(w.latitude),
            lon_opt.unwrap_or(w.longitude),
            tn_opt.unwrap_or(w.true_north_rad),
            "site".to_owned(),
        ),
        (lat_opt, lon_opt, tn_opt, None) => (
            lat_opt.unwrap_or(55.7558),
            lon_opt.unwrap_or(37.6173),
            tn_opt.unwrap_or(0.0),
            "defaultMoscow".to_owned(),
        ),
    };

    let climate_zone = cfg
        .climate_zone
        .unwrap_or_else(|| ClimateZone::from_latitude(lat_deg));
    let day_of_year = cfg
        .date_day_of_year
        .unwrap_or_else(|| climate_zone.default_day_of_year())
        .clamp(1, 366);
    let step_min = cfg.step_minutes.clamp(1, 60);
    let req_cont = climate_zone.required_continuous_minutes();
    let req_inter = climate_zone.required_interrupted_minutes();
    let sun_samples = generate_sun_dirs(
        lat_deg,
        tn_rad,
        day_of_year,
        step_min,
        cfg.edge_exclusion_minutes,
        cfg.min_sun_altitude_deg,
    );

    let grazing_sin = cfg.grazing_angle_deg.to_radians().sin();
    let spaces_by_storey = index_spaces_by_storey(model, index);
    let bldg_center = model_xy_center(index);

    let mut windows = Vec::new();
    let mut room_windows: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();

    for entity in index.entities_of_type(EntityType::Opening) {
        let Entity::Opening(op) = entity else {
            continue;
        };
        if op.kind != OpeningKind::Window {
            continue;
        }
        let Some(geom) = window_eval_geometry(index, op, &spaces_by_storey, bldg_center) else {
            continue;
        };

        let mut hit_minutes: Vec<u16> = Vec::new();
        let mut occluders: BTreeMap<EntityId, usize> = BTreeMap::new();

        let w_ratio = geom.width / geom.wall_thickness.max(0.05);
        let h_ratio = geom.height / geom.wall_thickness.max(0.05);

        for &(minute, dir) in &sun_samples {
            let forward = dot3(dir, geom.outward_normal);
            if forward <= 1e-6 {
                continue;
            }
            let horiz_len = dir[0].hypot(dir[1]);
            let horiz_dot = dir[0] * geom.outward_normal[0] + dir[1] * geom.outward_normal[1];
            if horiz_dot < horiz_len * grazing_sin {
                continue;
            }
            let u_proj = dot3(dir, geom.u_axis).abs();
            if u_proj > forward * w_ratio + 1e-6 {
                continue;
            }
            let v_proj = dir[2].abs();
            if v_proj > forward * h_ratio + 1e-6 {
                continue;
            }

            if let Some(occ_id) = bvh.any_hit(geom.point, dir, 0.02, 5000.0, Some(&geom.wall_id)) {
                *occluders.entry(occ_id).or_insert(0) += 1;
            } else {
                hit_minutes.push(minute);
            }
        }

        let (total_min, max_cont_min, intervals) = summarize_intervals(&hit_minutes, step_min);
        let interrupted_pass = max_cont_min >= 60 && total_min >= req_inter;
        let passed = max_cont_min >= req_cont || interrupted_pass;
        let status = if passed {
            NormStatus::Pass
        } else {
            NormStatus::Fail
        };

        let mut occ_sorted: Vec<(EntityId, usize)> = occluders.into_iter().collect();
        occ_sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let occluder_ids: Vec<EntityId> =
            occ_sorted.into_iter().take(5).map(|(id, _)| id).collect();

        let win_idx = windows.len();
        if let Some(sp_id) = &geom.space_id {
            room_windows.entry(sp_id.clone()).or_default().push(win_idx);
        }
        windows.push(WindowInsolationResult {
            opening_id: op.id.clone(),
            wall_id: geom.wall_id,
            storey_id: geom.storey_id,
            space_id: geom.space_id,
            space_name: geom.space_name,
            point: geom.point,
            outward_normal: geom.outward_normal,
            total_minutes: total_min,
            max_continuous_minutes: max_cont_min,
            required_continuous_minutes: req_cont,
            required_interrupted_minutes: req_inter,
            intervals,
            interrupted_pass,
            status,
            occluder_ids,
        });
    }

    let mut rooms = Vec::new();
    let mut space_pass_map: BTreeMap<EntityId, bool> = BTreeMap::new();
    for entity in index.entities_of_type(EntityType::Space) {
        let Entity::Space(sp) = entity else {
            continue;
        };
        if sp.unheated {
            continue;
        }
        let habitable = matches!(sp.function, SpaceFunction::Living | SpaceFunction::Bedroom);
        let in_apartment = index
            .zones_of_space(&sp.id)
            .iter()
            .any(|e| matches!(e,Entity::Zone(z) if z.kind==ZoneKind::Apartment));
        let Some(win_indices) = room_windows.get(&sp.id) else {
            if habitable {
                space_pass_map.insert(sp.id.clone(), false);
                rooms.push(RoomInsolationResult {
                    space_id: sp.id.clone(),
                    space_name: sp.name.clone(),
                    storey_id: sp.parent.clone(),
                    habitable,
                    in_apartment,
                    window_ids: Vec::new(),
                    best_continuous_minutes: 0,
                    best_total_minutes: 0,
                    status: NormStatus::Fail,
                });
            }
            continue;
        };
        let mut best_cont = 0u32;
        let mut best_tot = 0u32;
        let mut any_pass = false;
        let mut w_ids = Vec::new();
        for &idx in win_indices {
            let w = &windows[idx];
            w_ids.push(w.opening_id.clone());
            best_cont = best_cont.max(w.max_continuous_minutes);
            best_tot = best_tot.max(w.total_minutes);
            if w.status == NormStatus::Pass {
                any_pass = true;
            }
        }
        let status = if any_pass {
            NormStatus::Pass
        } else if habitable {
            NormStatus::Fail
        } else {
            NormStatus::Warn
        };
        space_pass_map.insert(sp.id.clone(), any_pass);
        rooms.push(RoomInsolationResult {
            space_id: sp.id.clone(),
            space_name: sp.name.clone(),
            storey_id: sp.parent.clone(),
            habitable,
            in_apartment,
            window_ids: w_ids,
            best_continuous_minutes: best_cont,
            best_total_minutes: best_tot,
            status,
        });
    }

    let mut apartments = Vec::new();
    for entity in index.entities_of_type(EntityType::Zone) {
        let Entity::Zone(zone) = entity else {
            continue;
        };
        if zone.kind != ZoneKind::Apartment {
            continue;
        }
        let mut hab_count = 0usize;
        let mut pass_count = 0usize;
        for sid in &zone.space_ids {
            if let Some(Entity::Space(sp)) = index.get(sid) {
                if !sp.unheated
                    && matches!(sp.function, SpaceFunction::Living | SpaceFunction::Bedroom)
                {
                    hab_count += 1;
                    if space_pass_map.get(sid).copied().unwrap_or(false) {
                        pass_count += 1;
                    }
                }
            }
        }
        if hab_count == 0 {
            continue;
        }
        let req_rooms = if hab_count >= 4 { 2 } else { 1 };
        let status = if pass_count >= req_rooms {
            NormStatus::Pass
        } else {
            NormStatus::Fail
        };
        apartments.push(ApartmentInsolationResult {
            zone_id: zone.id.clone(),
            name: zone.name.clone(),
            habitable_room_count: hab_count,
            passing_room_count: pass_count,
            required_passing_rooms: req_rooms,
            status,
        });
    }

    let passed_windows = windows
        .iter()
        .filter(|w| w.status == NormStatus::Pass)
        .count();
    let failed_windows = windows
        .iter()
        .filter(|w| w.status == NormStatus::Fail)
        .count();
    let passed_rooms = rooms
        .iter()
        .filter(|r| r.habitable && r.status == NormStatus::Pass)
        .count();
    let failed_rooms = rooms
        .iter()
        .filter(|r| r.habitable && r.status == NormStatus::Fail)
        .count();

    let status = if passed_rooms + failed_rooms == 0 {
        NormStatus::NotApplicable
    } else if world_source == "defaultMoscow" {
        NormStatus::InsufficientData
    } else if apartments.iter().any(|a| a.status == NormStatus::Fail)
        || rooms
            .iter()
            .any(|r| r.habitable && !r.in_apartment && r.status == NormStatus::Fail)
    {
        NormStatus::Fail
    } else {
        NormStatus::Pass
    };

    InsolationReport {
        world_source,
        latitude_deg: lat_deg,
        longitude_deg: lon_deg,
        true_north_rad: tn_rad,
        climate_zone,
        day_of_year,
        required_continuous_minutes: req_cont,
        required_interrupted_minutes: req_inter,
        windows,
        rooms,
        apartments,
        passed_windows,
        failed_windows,
        passed_rooms,
        failed_rooms,
        status,
    }
}

pub(crate) struct WindowGeom {
    pub wall_id: EntityId,
    pub storey_id: Option<EntityId>,
    pub space_id: Option<EntityId>,
    pub space_name: Option<String>,
    pub point: Point3,
    pub center: Point3,
    pub outward_normal: Point3,
    pub u_axis: Point3,
    pub wall_thickness: f64,
    pub width: f64,
    pub height: f64,
}

pub(crate) type StoreySpaces<'a> =
    BTreeMap<EntityId, Vec<(&'a SpaceEntity, bimbo_schema::Polygon2)>>;

pub(crate) fn index_spaces_by_storey<'a>(
    _model: &'a BimboModel,
    index: &'a ModelIndex<'a>,
) -> StoreySpaces<'a> {
    let mut map: StoreySpaces<'a> = BTreeMap::new();
    for entity in index.entities_of_type(EntityType::Space) {
        let Entity::Space(sp) = entity else {
            continue;
        };
        let Some(sid) = index.storey_of(&sp.id) else {
            continue;
        };
        let frame = index.world_placement_of_storey(sid).unwrap_or_default();
        let poly = sp.geometry.to_polygon(0.05);
        let world_poly = bimbo_schema::Polygon2 {
            outer: poly
                .outer
                .iter()
                .map(|p| transform_point2(*p, &frame))
                .collect(),
            holes: poly
                .holes
                .iter()
                .map(|h| h.iter().map(|p| transform_point2(*p, &frame)).collect())
                .collect(),
        };
        map.entry(sid.to_owned())
            .or_default()
            .push((sp, world_poly));
    }
    map
}

pub(crate) fn model_xy_center(index: &ModelIndex<'_>) -> Point2 {
    let mut acc: Option<Aabb2> = None;
    for entity in index.entities_of_type(EntityType::Wall) {
        if let Some(bb) = index.world_aabb(entity.id()) {
            let b2 = Aabb2 {
                min: [bb.min[0], bb.min[1]],
                max: [bb.max[0], bb.max[1]],
            };
            acc = Some(match acc {
                Some(cur) => cur.union(&b2),
                None => b2,
            });
        }
    }
    acc.map_or([0.0, 0.0], |b| {
        [0.5 * (b.min[0] + b.max[0]), 0.5 * (b.min[1] + b.max[1])]
    })
}

pub(crate) fn window_eval_geometry(
    index: &ModelIndex<'_>,
    op: &OpeningEntity,
    spaces_by_storey: &StoreySpaces<'_>,
    bldg_center: Point2,
) -> Option<WindowGeom> {
    let OpeningPlacement::Wall {
        offset_along_axis,
        sill_height,
        width,
        height,
    } = op.placement
    else {
        return None;
    };
    let Some(Entity::Wall(wall)) = op.parent.as_deref().and_then(|pid| index.get(pid)) else {
        return None;
    };
    let storey_id = index.storey_of(&wall.id).map(ToOwned::to_owned);
    let placement = storey_id
        .as_deref()
        .and_then(|sid| index.world_placement_of_storey(sid))
        .unwrap_or_default();
    let wall_t = match index.get(&wall.type_id) {
        Some(Entity::AssemblyType(asm)) => asm.total_thickness(),
        _ => 0.2,
    };
    let (y_min, y_max) = wall.cross_axis_span(wall_t);
    let y_mid = 0.5 * (y_min + y_max);
    let s_mid = offset_along_axis + 0.5 * width;
    let p_world = transform_point2(wall.curve.point_at_distance(s_mid), &placement);
    let u_loc = wall.curve.tangent_at_distance(s_mid);
    let (sr, cr) = placement.rotation_z.sin_cos();
    let u2 = [u_loc[0] * cr - u_loc[1] * sr, u_loc[0] * sr + u_loc[1] * cr];
    let n2 = [-u2[1], u2[0]];

    let probe_left = [
        p_world[0] + n2[0] * (y_max + 0.35),
        p_world[1] + n2[1] * (y_max + 0.35),
    ];
    let probe_right = [
        p_world[0] + n2[0] * (y_min - 0.35),
        p_world[1] + n2[1] * (y_min - 0.35),
    ];

    let find_space = |pt: Point2| -> Option<&SpaceEntity> {
        let list = storey_id
            .as_deref()
            .and_then(|sid| spaces_by_storey.get(sid))?;
        list.iter()
            .find(|(_, poly)| point_in_polygon(pt, poly))
            .map(|(sp, _)| *sp)
    };
    let left_sp = find_space(probe_left);
    let right_sp = find_space(probe_right);

    let (out_sign, inner_y, interior_sp) = match (left_sp, right_sp) {
        (Some(_), Some(_)) => return None, // interior partition window
        (None, Some(sp)) => (1.0, y_min, Some(sp)),
        (Some(sp), None) => (-1.0, y_max, Some(sp)),
        (None, None) => {
            let to_win = [p_world[0] - bldg_center[0], p_world[1] - bldg_center[1]];
            if to_win[0] * n2[0] + to_win[1] * n2[1] >= 0.0 {
                (1.0, y_min, None)
            } else {
                (-1.0, y_max, None)
            }
        }
    };

    let out_n = [n2[0] * out_sign, n2[1] * out_sign, 0.0];
    let z_base = placement.position[2] + wall.base_offset;
    let y_eval = inner_y + out_sign * 0.02;
    let point = [
        p_world[0] + n2[0] * y_eval,
        p_world[1] + n2[1] * y_eval,
        z_base + sill_height + 0.05_f64.min(0.25 * height),
    ];
    let center = [
        p_world[0] + n2[0] * y_mid,
        p_world[1] + n2[1] * y_mid,
        z_base + sill_height + 0.5 * height,
    ];

    Some(WindowGeom {
        wall_id: wall.id.clone(),
        storey_id,
        space_id: interior_sp.map(|s| s.id.clone()),
        space_name: interior_sp.map(|s| s.name.clone()),
        point,
        center,
        outward_normal: out_n,
        u_axis: [u2[0], u2[1], 0.0],
        wall_thickness: wall_t,
        width,
        height,
    })
}

fn generate_sun_dirs(
    lat_deg: f64,
    true_north_rad: f64,
    day_of_year: u16,
    step_minutes: u16,
    edge_excl_minutes: u16,
    min_alt_deg: f64,
) -> Vec<(u16, Point3)> {
    let lat = lat_deg.to_radians();
    let gamma = 2.0 * PI * f64::from(day_of_year.saturating_sub(1)) / 365.0;
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2.0 * gamma).cos()
        + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();

    let cos_ha0 = -(lat.tan() * decl.tan());
    if cos_ha0 >= 1.0 {
        return Vec::new(); // Polar night
    }
    let ha0 = if cos_ha0 <= -1.0 { PI } else { cos_ha0.acos() };
    let half_day_min = ha0 * (720.0 / PI);
    let sunrise = 720.0 - half_day_min;
    let sunset = 720.0 + half_day_min;
    let t_start = (sunrise + f64::from(edge_excl_minutes)).ceil().max(0.0) as u16;
    let t_end = (sunset - f64::from(edge_excl_minutes)).floor().min(1440.0) as u16;
    if t_end <= t_start {
        return Vec::new();
    }

    let min_alt_rad = min_alt_deg.to_radians();
    let (sin_tn, cos_tn) = true_north_rad.sin_cos();
    let mut out = Vec::new();
    let mut m = t_start;
    while m <= t_end {
        let ha = (f64::from(m) - 720.0) * (PI / 720.0);
        let up = lat.sin() * decl.sin() + lat.cos() * decl.cos() * ha.cos();
        if up > 0.0 && up.asin() >= min_alt_rad {
            let east = -decl.cos() * ha.sin();
            let north = decl.sin() * lat.cos() - decl.cos() * lat.sin() * ha.cos();
            // Positive site angles are CCW in the model, like the SVG north arrow.
            let dx = east * cos_tn - north * sin_tn;
            let dy = east * sin_tn + north * cos_tn;
            let len = (dx * dx + dy * dy + up * up).sqrt();
            if len > EPS {
                out.push((m, [dx / len, dy / len, up / len]));
            }
        }
        m = m.saturating_add(step_minutes);
    }
    out
}

fn summarize_intervals(minutes: &[u16], step: u16) -> (u32, u32, Vec<[u16; 2]>) {
    if minutes.is_empty() {
        return (0, 0, Vec::new());
    }
    let step32 = u32::from(step);
    let mut intervals = Vec::new();
    let mut start = minutes[0];
    let mut prev = minutes[0];
    for &m in &minutes[1..] {
        if m <= prev + step {
            prev = m;
        } else {
            intervals.push([start, prev + step]);
            start = m;
            prev = m;
        }
    }
    intervals.push([start, prev + step]);

    let mut total = 0u32;
    let mut max_cont = 0u32;
    for &[a, b] in &intervals {
        let dur = u32::from(b.saturating_sub(a)).max(step32);
        total += dur;
        max_cont = max_cont.max(dur);
    }
    (total, max_cont, intervals)
}

fn dot3(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn north_rotates_solar_vectors_counterclockwise_in_plan() {
        let reference = generate_sun_dirs(55., 0., 81, 5, 60, 7.);
        let rotated = generate_sun_dirs(55., PI * 0.5, 81, 5, 60, 7.);
        assert!(!reference.is_empty());
        assert_eq!(reference.len(), rotated.len());
        for ((time, [x, y, z]), (rot_time, [rx, ry, rz])) in reference.into_iter().zip(rotated) {
            assert_eq!(time, rot_time);
            assert!((rx + y).abs() < 1e-10 && (ry - x).abs() < 1e-10 && (rz - z).abs() < 1e-10);
        }
    }
}
