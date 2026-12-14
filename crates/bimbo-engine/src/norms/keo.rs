use std::collections::BTreeMap;
use std::f64::consts::PI;

use bimbo_schema::{
    dist2, point_in_polygon, ring_signed_area, Aabb2, BimboModel, Entity, EntityId, EntityType,
    ModelIndex, OpeningKind, Point2, Point3, Polygon2, SpaceFunction, EPS,
};
use serde::{Deserialize, Serialize};

use super::insolation::{
    index_spaces_by_storey, model_xy_center, window_eval_geometry, WindowGeom,
};
use super::raycast::TriangleBvh;
use super::NormStatus;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeoConfig {
    pub glazing_transmittance: f64,
    pub avg_reflectance: f64,
    pub working_plane_height_m: f64,
    pub min_residential_pct: f64,
    pub min_office_pct: f64,
    pub grid_samples: usize,
}

impl Default for KeoConfig {
    fn default() -> Self {
        Self {
            glazing_transmittance: 0.55,
            avg_reflectance: 0.50,
            working_plane_height_m: 0.80,
            min_residential_pct: 0.50,
            min_office_pct: 1.00,
            grid_samples: 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceKeoResult {
    pub space_id: EntityId,
    pub space_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    pub function: SpaceFunction,
    pub area_m2: f64,
    pub glazing_area_m2: f64,
    pub window_to_floor_ratio: f64,
    pub window_ids: Vec<EntityId>,
    pub calc_point: Point3,
    pub sky_component_pct: f64,
    pub irc_pct: f64,
    pub keo_pct: f64,
    pub min_required_pct: f64,
    pub status: NormStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeoReport {
    pub spaces: Vec<SpaceKeoResult>,
    pub passed_count: usize,
    pub failed_count: usize,
    pub status: NormStatus,
}

pub fn evaluate_keo(
    model: &BimboModel,
    index: &ModelIndex<'_>,
    bvh: &TriangleBvh,
    cfg: &KeoConfig,
) -> KeoReport {
    let spaces_by_storey = index_spaces_by_storey(model, index);
    let bldg_center = model_xy_center(index);

    let mut windows_by_space: BTreeMap<EntityId, Vec<(EntityId, WindowGeom)>> = BTreeMap::new();
    for entity in index.entities_of_type(EntityType::Opening) {
        let Entity::Opening(op) = entity else {
            continue;
        };
        if op.kind != OpeningKind::Window {
            continue;
        }
        if let Some(geom) = window_eval_geometry(index, op, &spaces_by_storey, bldg_center) {
            if let Some(sp_id) = geom.space_id.clone() {
                windows_by_space
                    .entry(sp_id)
                    .or_default()
                    .push((op.id.clone(), geom));
            }
        }
    }

    let n_grid = cfg.grid_samples.clamp(2, 16);
    let mut results = Vec::new();

    for (storey_id, list) in &spaces_by_storey {
        let storey_z = index
            .world_placement_of_storey(storey_id)
            .map_or(0.0, |p| p.position[2]);

        for &(sp, ref world_poly) in list {
            if sp.unheated || !requires_keo(sp.function) {
                continue;
            }
            let min_req = if sp.function == SpaceFunction::Office {
                cfg.min_office_pct
            } else {
                cfg.min_residential_pct
            };
            let area = sp.geometry.area();
            if area <= 0.1 {
                continue;
            }
            let wins = windows_by_space
                .get(&sp.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let calc_z = storey_z + sp.base_offset + cfg.working_plane_height_m;
            let calc_xy = calc_point_in_space(world_poly, wins);
            let calc_point = [calc_xy[0], calc_xy[1], calc_z];

            if wins.is_empty() {
                results.push(SpaceKeoResult {
                    space_id: sp.id.clone(),
                    space_name: sp.name.clone(),
                    storey_id: Some(storey_id.clone()),
                    function: sp.function,
                    area_m2: round3(area),
                    glazing_area_m2: 0.0,
                    window_to_floor_ratio: 0.0,
                    window_ids: Vec::new(),
                    calc_point,
                    sky_component_pct: 0.0,
                    irc_pct: 0.0,
                    keo_pct: 0.0,
                    min_required_pct: min_req,
                    status: NormStatus::Fail,
                });
                continue;
            }

            let mut glazing_area = 0.0;
            let mut sky_component_pct = 0.0;
            let mut weighted_sky_area = 0.0;
            let mut window_ids = Vec::with_capacity(wins.len());

            for (op_id, w) in wins {
                window_ids.push(op_id.clone());
                let w_area = (w.width * w.height).max(0.0);
                glazing_area += w_area;
                let du = w.width / (n_grid as f64);
                let dv = w.height / (n_grid as f64);
                let patch_area = du * dv;
                let mut open_patches = 0usize;
                let total_patches = n_grid * n_grid;

                for iu in 0..n_grid {
                    let u_off = ((iu as f64) + 0.5) / (n_grid as f64) - 0.5;
                    let su = u_off * w.width;
                    for iv in 0..n_grid {
                        let v_off = ((iv as f64) + 0.5) / (n_grid as f64) - 0.5;
                        let sz = v_off * w.height;
                        let patch_pt = [
                            w.center[0] + w.u_axis[0] * su,
                            w.center[1] + w.u_axis[1] * su,
                            w.center[2] + sz,
                        ];
                        let rx = patch_pt[0] - calc_point[0];
                        let ry = patch_pt[1] - calc_point[1];
                        let rz = patch_pt[2] - calc_point[2];
                        let dist_sq = rx * rx + ry * ry + rz * rz;
                        if dist_sq <= 1e-4 {
                            continue;
                        }
                        let dist = dist_sq.sqrt();
                        let dir = [rx / dist, ry / dist, rz / dist];
                        let sin_theta = dir[2];
                        if sin_theta <= 0.01 {
                            continue;
                        }
                        let cos_win = dir[0] * w.outward_normal[0]
                            + dir[1] * w.outward_normal[1]
                            + dir[2] * w.outward_normal[2];
                        if cos_win <= 0.02 {
                            continue;
                        }
                        // Check window reveal clearance through outer half of wall thickness
                        let dt = (0.5 * w.wall_thickness) / cos_win;
                        let exit_u = su + (dir[0] * w.u_axis[0] + dir[1] * w.u_axis[1]) * dt;
                        let exit_z = sz + dir[2] * dt;
                        if exit_u.abs() > 0.5 * w.width + 0.01
                            || exit_z.abs() > 0.5 * w.height + 0.01
                        {
                            continue;
                        }
                        if bvh
                            .any_hit(calc_point, dir, 0.02, 5000.0, Some(&w.wall_id))
                            .is_some()
                        {
                            continue;
                        }
                        open_patches += 1;
                        let d_omega = patch_area * cos_win / dist_sq;
                        let d_keo = 100.0
                            * cfg.glazing_transmittance
                            * d_omega
                            * sin_theta
                            * (1.0 + 2.0 * sin_theta)
                            / (3.0 * (7.0 * PI / 9.0));
                        sky_component_pct += d_keo;
                    }
                }
                let f_sky = (open_patches as f64) / (total_patches as f64);
                weighted_sky_area += w_area * f_sky;
            }

            let perim = ring_perimeter(&world_poly.outer);
            let a_tot = (2.0 * area + perim * sp.height).max(1.0);
            let r = cfg.avg_reflectance.clamp(0.05, 0.85);
            // BRE Split-Flux indirect daylight factor
            let avg_f_sky = if glazing_area > EPS {
                (weighted_sky_area / glazing_area).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let sky_flux = 39.0 * avg_f_sky * 0.15 + 5.0 * 0.60;
            let irc_pct = if weighted_sky_area > EPS {
                (cfg.glazing_transmittance * glazing_area / (a_tot * (1.0 - r)))
                    * sky_flux
                    * avg_f_sky.max(0.25)
            } else {
                0.0
            };

            let keo_pct = sky_component_pct + irc_pct;
            let status = if keo_pct + 1e-6 >= min_req {
                NormStatus::Pass
            } else {
                NormStatus::Fail
            };
            results.push(SpaceKeoResult {
                space_id: sp.id.clone(),
                space_name: sp.name.clone(),
                storey_id: Some(storey_id.clone()),
                function: sp.function,
                area_m2: round3(area),
                glazing_area_m2: round3(glazing_area),
                window_to_floor_ratio: round3(glazing_area / area),
                window_ids,
                calc_point,
                sky_component_pct: round3(sky_component_pct),
                irc_pct: round3(irc_pct),
                keo_pct: round3(keo_pct),
                min_required_pct: min_req,
                status,
            });
        }
    }

    let passed_count = results
        .iter()
        .filter(|r| r.status == NormStatus::Pass)
        .count();
    let failed_count = results
        .iter()
        .filter(|r| r.status == NormStatus::Fail)
        .count();
    let status = if results.is_empty() {
        NormStatus::NotApplicable
    } else if failed_count > 0 {
        NormStatus::Fail
    } else {
        NormStatus::Pass
    };

    KeoReport {
        spaces: results,
        passed_count,
        failed_count,
        status,
    }
}

fn requires_keo(func: SpaceFunction) -> bool {
    matches!(
        func,
        SpaceFunction::Living
            | SpaceFunction::Bedroom
            | SpaceFunction::Kitchen
            | SpaceFunction::Office
    )
}

fn calc_point_in_space(poly: &Polygon2, wins: &[(EntityId, WindowGeom)]) -> Point2 {
    let centroid = polygon_interior_anchor(poly);
    let Some((_, primary)) = wins.first() else {
        return centroid;
    };
    let in_dir = [-primary.outward_normal[0], -primary.outward_normal[1]];
    let mut best_pt: Option<(f64, Point2)> = None;
    for &v in &poly.outer {
        let proj = (v[0] - primary.center[0]) * in_dir[0] + (v[1] - primary.center[1]) * in_dir[1];
        if best_pt.is_none_or(|(bp, _)| proj > bp) {
            best_pt = Some((proj, v));
        }
    }
    if let Some((depth, _)) = best_pt {
        // Place calculation point 1.0 m from the back wall opposite the window
        let target_depth = (depth - 1.0).max(0.5 * depth);
        let candidate = [
            primary.center[0] + in_dir[0] * target_depth,
            primary.center[1] + in_dir[1] * target_depth,
        ];
        if point_in_polygon(candidate, poly) {
            return candidate;
        }
    }
    centroid
}

pub(crate) fn polygon_interior_anchor(poly: &Polygon2) -> Point2 {
    if poly.outer.is_empty() {
        return [0.0, 0.0];
    }
    let n = poly.outer.len() as f64;
    let avg = [
        poly.outer.iter().map(|p| p[0]).sum::<f64>() / n,
        poly.outer.iter().map(|p| p[1]).sum::<f64>() / n,
    ];
    if point_in_polygon(avg, poly) {
        return avg;
    }
    if let Some(bb) = Aabb2::from_points(poly.outer.iter().copied()) {
        for iy in 1..6 {
            let y = bb.min[1] + (bb.max[1] - bb.min[1]) * (iy as f64) / 6.0;
            for ix in 1..6 {
                let x = bb.min[0] + (bb.max[0] - bb.min[0]) * (ix as f64) / 6.0;
                if point_in_polygon([x, y], poly) {
                    return [x, y];
                }
            }
        }
    }
    let _ = ring_signed_area(&poly.outer);
    poly.outer[0]
}

fn ring_perimeter(ring: &[Point2]) -> f64 {
    if ring.len() < 2 {
        return 0.0;
    }
    let n = ring.len();
    (0..n).map(|i| dist2(ring[i], ring[(i + 1) % n])).sum()
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1000.0).round() / 1000.0
}
