use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use bimbo_schema::{
    dist2, point_in_polygon, point_on_segment, transform_point2, Aabb2, BimboModel, Entity,
    EntityId, EntityType, ModelIndex, OpeningKind, OpeningPlacement, Point2, Point3, Polygon2,
    SpaceEntity, SpaceFunction, StairPart, StoreyKind, EPS,
};
use serde::{Deserialize, Serialize};

use super::insolation::index_spaces_by_storey;
use super::keo::polygon_interior_anchor;
use super::NormStatus;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FireConfig {
    pub max_dead_end_egress_m: f64,
    pub max_two_way_egress_m: f64,
    pub min_corridor_width_m: f64,
    pub min_egress_door_width_m: f64,
    pub min_habitable_door_width_m: f64,
    pub min_stair_width_m: f64,
}

impl Default for FireConfig {
    fn default() -> Self {
        Self {
            max_dead_end_egress_m: 25.0,
            max_two_way_egress_m: 40.0,
            min_corridor_width_m: 1.4,
            min_egress_door_width_m: 0.9,
            min_habitable_door_width_m: 0.8,
            min_stair_width_m: 1.05,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FireFinding {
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
pub struct FireReport {
    pub checked_egress_spaces: usize,
    #[serde(default)]
    pub unchecked_egress_spaces: usize,
    pub max_travel_distance_m: f64,
    pub findings: Vec<FireFinding>,
    pub status: NormStatus,
}

/// Computes the true narrowest clear passage width of a corridor polygon (including L-, T-, U-shapes).
/// For straight rectangles returns the exact shorter dimension; for bent corridors samples interior
/// clearance radii along the corridor spine and returns the narrowest throat width (`2 * min_r`).
pub fn corridor_clear_width_m(poly: &Polygon2) -> f64 {
    if poly.outer.len() < 3 {
        return 0.0;
    }
    let Some(bb) = Aabb2::from_points(poly.outer.iter().copied()) else {
        return 0.0;
    };
    let dx = bb.max[0] - bb.min[0];
    let dy = bb.max[1] - bb.min[1];
    if dx <= EPS || dy <= EPS {
        return 0.0;
    }
    // Exact fast-path for 4-vertex rectangles
    if poly.outer.len() == 4 && poly.holes.is_empty() {
        let is_ortho = poly
            .outer
            .iter()
            .zip(poly.outer.iter().cycle().skip(1))
            .all(|(a, b)| (a[0] - b[0]).abs() < 1e-6 || (a[1] - b[1]).abs() < 1e-6);
        if is_ortho {
            return dx.min(dy);
        }
    }

    let step = (dx.min(dy) / 14.0).clamp(0.08, 0.25);
    let nx = ((dx / step).ceil() as usize).clamp(4, 96);
    let ny = ((dy / step).ceil() as usize).clamp(4, 96);
    let mut grid_dists = vec![vec![0.0_f64; nx]; ny];
    let mut max_r = 0.0_f64;

    for (iy, row) in grid_dists.iter_mut().enumerate() {
        let y = bb.min[1] + dy * ((iy as f64) + 0.5) / (ny as f64);
        for (ix, cell) in row.iter_mut().enumerate() {
            let x = bb.min[0] + dx * ((ix as f64) + 0.5) / (nx as f64);
            let pt = [x, y];
            if point_in_polygon(pt, poly) {
                let r = min_dist_to_polygon_edges(pt, poly);
                *cell = r;
                max_r = max_r.max(r);
            }
        }
    }

    // Also include inscribed radius at wall-axis midpoints / rotated rect bound
    let mut ortho_bound = dx.min(dy);
    if let Some((len, ex, ey, origin)) = poly
        .outer
        .iter()
        .zip(poly.outer.iter().cycle().skip(1))
        .map(|(a, b)| {
            let l = dist2(*a, *b);
            (l, b[0] - a[0], b[1] - a[1], *a)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|e| e.0 > 1e-6)
    {
        let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
        for p in &poly.outer {
            let off = (ex * (p[1] - origin[1]) - ey * (p[0] - origin[0])) / len;
            lo = lo.min(off);
            hi = hi.max(off);
        }
        ortho_bound = ortho_bound.min(hi - lo);
    }

    // Find ridge cells (local maxima along either X or Y) representing the corridor centerline spine
    let mut ridge_widths = Vec::new();
    for iy in 0..ny {
        for ix in 0..nx {
            let r = grid_dists[iy][ix];
            if r <= 1e-4 {
                continue;
            }
            let left = if ix > 0 { grid_dists[iy][ix - 1] } else { 0.0 };
            let right = if ix + 1 < nx {
                grid_dists[iy][ix + 1]
            } else {
                0.0
            };
            let down = if iy > 0 { grid_dists[iy - 1][ix] } else { 0.0 };
            let up = if iy + 1 < ny {
                grid_dists[iy + 1][ix]
            } else {
                0.0
            };
            let is_ridge_x = r >= left - 1e-6
                && r >= right - 1e-6
                && r > 0.25 * max_r
                && down >= 0.75 * r
                && up >= 0.75 * r;
            let is_ridge_y = r >= down - 1e-6
                && r >= up - 1e-6
                && r > 0.25 * max_r
                && left >= 0.75 * r
                && right >= 0.75 * r;
            if is_ridge_x && is_ridge_y {
                // Skip corner junction peaks; only look for narrowest passage
                continue;
            }
            if is_ridge_x || is_ridge_y {
                ridge_widths.push(2.0 * r);
            }
        }
    }

    if let Some(min_ridge) = ridge_widths.into_iter().reduce(f64::min) {
        min_ridge.min(ortho_bound)
    } else if max_r > 0.0 {
        (2.0 * max_r).min(ortho_bound)
    } else {
        ortho_bound
    }
}

fn min_dist_to_polygon_edges(p: Point2, poly: &Polygon2) -> f64 {
    let mut best = f64::INFINITY;
    for ring in std::iter::once(&poly.outer).chain(poly.holes.iter()) {
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let d = dist_point_to_segment(p, a, b);
            best = best.min(d);
        }
    }
    best
}

fn dist_point_to_segment(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-12 {
        return dist2(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
    dist2(p, [a[0] + t * dx, a[1] + t * dy])
}

pub fn evaluate_fire(model: &BimboModel, index: &ModelIndex<'_>, cfg: &FireConfig) -> FireReport {
    let spaces_by_storey = index_spaces_by_storey(model, index);
    let mut findings = Vec::new();
    let mut checked_egress_spaces = 0usize;
    let mut unchecked_egress_spaces = 0usize;
    let mut max_travel_distance_m = 0.0_f64;

    // 1. Stair flight widths
    for entity in index.entities_of_type(EntityType::Stair) {
        let Entity::Stair(stair) = entity else {
            continue;
        };
        let storey_id = index.storey_of(&stair.id).map(ToOwned::to_owned);
        let pt = index.world_aabb(&stair.id).map(|b| {
            [
                0.5 * (b.min[0] + b.max[0]),
                0.5 * (b.min[1] + b.max[1]),
                0.5 * (b.min[2] + b.max[2]),
            ]
        });
        for (idx, part) in stair.parts.iter().enumerate() {
            if let StairPart::Flight { width, .. } = part {
                if *width < cfg.min_stair_width_m - 1e-4 {
                    findings.push(FireFinding {
                        rule_code: "FIRE_STAIR_WIDTH".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Узкий лестничный марш «{}»", stair.name),
                        message: format!(
                            "Ширина марша #{} лестницы «{}» ({:.2} м) меньше нормативного минимума СП 1.13130 ({:.2} м).",
                            idx + 1,
                            stair.name,
                            width,
                            cfg.min_stair_width_m
                        ),
                        entity_ids: vec![stair.id.clone()],
                        storey_id: storey_id.clone(),
                        point: pt,
                        measured: Some(round3(*width)),
                        limit: Some(cfg.min_stair_width_m),
                    });
                }
            }
        }
    }

    // 2. Per-storey corridor width, door widths, and egress travel graph
    for entity in index.entities_of_type(EntityType::Storey) {
        let Entity::Storey(storey) = entity else {
            continue;
        };
        let storey_id = &storey.id;
        let frame = index
            .world_placement_of_storey(storey_id)
            .unwrap_or_default();
        let storey_spaces = spaces_by_storey
            .get(storey_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if storey_spaces.is_empty() {
            continue;
        }

        // Check corridors on this storey
        for &(sp, ref world_poly) in storey_spaces {
            if sp.function == SpaceFunction::Corridor {
                let clear_w = corridor_clear_width_m(world_poly);
                if clear_w < cfg.min_corridor_width_m - 1e-4 {
                    let anchor = polygon_interior_anchor(world_poly);
                    findings.push(FireFinding {
                        rule_code: "FIRE_CORRIDOR_WIDTH".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Узкий эвакуационный коридор «{}»", sp.name),
                        message: format!(
                            "Минимальная ширина коридора «{}» в свету {:.2} м < {:.2} м (СП 1.13130).",
                            sp.name, clear_w, cfg.min_corridor_width_m
                        ),
                        entity_ids: vec![sp.id.clone()],
                        storey_id: Some(storey_id.clone()),
                        point: Some([anchor[0], anchor[1], frame.position[2] + sp.base_offset + 1.0]),
                        measured: Some(round3(clear_w)),
                        limit: Some(cfg.min_corridor_width_m),
                    });
                }
            }
        }

        // Map doors on this storey -> connected spaces
        let mut adj: BTreeMap<usize, Vec<(usize, Point2, f64)>> = BTreeMap::new();
        let mut exit_nodes: BTreeSet<usize> = BTreeSet::new();
        let mut exterior_doors = BTreeMap::new();

        for (i, &(sp, ref poly)) in storey_spaces.iter().enumerate() {
            if matches!(sp.function, SpaceFunction::Stairwell | SpaceFunction::Lobby) {
                exit_nodes.insert(i);
            }
            let _ = poly;
        }

        // Also mark spaces touching a Stair entity as exits
        for child in index.children_of(storey_id) {
            if let Entity::Stair(stair) = child {
                if let Some(bb) = index.world_aabb(&stair.id) {
                    let sc = [0.5 * (bb.min[0] + bb.max[0]), 0.5 * (bb.min[1] + bb.max[1])];
                    for (i, (_, poly)) in storey_spaces.iter().enumerate() {
                        if point_in_polygon(sc, poly)
                            || poly.outer.iter().any(|&v| dist2(v, sc) < 2.0)
                        {
                            exit_nodes.insert(i);
                        }
                    }
                }
            }
        }

        for child in index.children_of(storey_id) {
            let Entity::Wall(wall) = child else {
                continue;
            };
            let wall_t = match index.get(&wall.type_id) {
                Some(Entity::AssemblyType(a)) => a.total_thickness(),
                _ => 0.2,
            };
            let (y_min, y_max) = wall.cross_axis_span(wall_t);
            let probe_offset = 0.5 * (y_max - y_min) + 0.45;
            for op_ent in index.openings_of(&wall.id) {
                let Entity::Opening(op) = op_ent else {
                    continue;
                };
                if !matches!(op.kind, OpeningKind::Door | OpeningKind::Gate) {
                    continue;
                }
                let OpeningPlacement::Wall {
                    offset_along_axis,
                    width,
                    sill_height,
                    height,
                } = op.placement
                else {
                    continue;
                };

                let s_mid = offset_along_axis + 0.5 * width;
                let p_w = transform_point2(wall.curve.point_at_distance(s_mid), &frame);
                let u_loc = wall.curve.tangent_at_distance(s_mid);
                let (sr, cr) = frame.rotation_z.sin_cos();
                let u2 = [u_loc[0] * cr - u_loc[1] * sr, u_loc[0] * sr + u_loc[1] * cr];
                let n2 = [-u2[1], u2[0]];
                let y_mid = 0.5 * (y_min + y_max);
                let p_mid = [p_w[0] + n2[0] * y_mid, p_w[1] + n2[1] * y_mid];
                let p_a = [
                    p_mid[0] + n2[0] * probe_offset,
                    p_mid[1] + n2[1] * probe_offset,
                ];
                let p_b = [
                    p_mid[0] - n2[0] * probe_offset,
                    p_mid[1] - n2[1] * probe_offset,
                ];

                let sp_a = find_space_near(storey_spaces, p_a, p_mid);
                let sp_b = find_space_near(storey_spaces, p_b, p_mid);

                let touches_egress = [sp_a, sp_b].into_iter().flatten().any(|idx| {
                    matches!(
                        storey_spaces[idx].0.function,
                        SpaceFunction::Corridor | SpaceFunction::Lobby | SpaceFunction::Stairwell
                    )
                });
                let min_door_w = if touches_egress || (sp_a.is_some() ^ sp_b.is_some()) {
                    cfg.min_egress_door_width_m
                } else {
                    cfg.min_habitable_door_width_m
                };
                if width < min_door_w - 1e-4 {
                    findings.push(FireFinding {
                        rule_code: "FIRE_DOOR_WIDTH".to_owned(),
                        severity: NormStatus::Fail,
                        title: format!("Узкая эвакуационная дверь «{}»", op.name),
                        message: format!(
                            "Ширина двери «{}» ({:.2} м) меньше минимальной ({:.2} м).",
                            op.name, width, min_door_w
                        ),
                        entity_ids: vec![op.id.clone()],
                        storey_id: Some(storey_id.clone()),
                        point: Some([
                            p_mid[0],
                            p_mid[1],
                            frame.position[2] + wall.base_offset + sill_height + 0.5 * height,
                        ]),
                        measured: Some(round3(width)),
                        limit: Some(min_door_w),
                    });
                }

                match (sp_a, sp_b) {
                    (Some(ia), Some(ib)) if ia != ib => {
                        adj.entry(ia).or_default().push((ib, p_mid, 0.0));
                        adj.entry(ib).or_default().push((ia, p_mid, 0.0));
                    }
                    (Some(ia), None) | (None, Some(ia)) if storey.kind == StoreyKind::Ground => {
                        exit_nodes.insert(ia);
                        exterior_doors.insert(ia, p_mid);
                    }
                    _ => {}
                }
            }
        }

        #[derive(Clone, Copy)]
        struct HeapItem {
            neg_cost: i64,
            node: usize,
            pos: Point2,
        }
        impl PartialEq for HeapItem {
            fn eq(&self, other: &Self) -> bool {
                self.neg_cost == other.neg_cost && self.node == other.node
            }
        }
        impl Eq for HeapItem {}
        impl PartialOrd for HeapItem {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for HeapItem {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                self.neg_cost
                    .cmp(&other.neg_cost)
                    .then_with(|| self.node.cmp(&other.node))
            }
        }

        // Compute shortest distance from each exit node through door portals
        let mut best_dist = vec![f64::INFINITY; storey_spaces.len()];
        let mut toward_exit = vec![None; storey_spaces.len()];
        let mut heap: BinaryHeap<HeapItem> = BinaryHeap::new();
        for &ex in &exit_nodes {
            best_dist[ex] = 0.0;
            let anchor = exterior_doors
                .get(&ex)
                .copied()
                .unwrap_or_else(|| polygon_interior_anchor(&storey_spaces[ex].1));
            toward_exit[ex] = Some(anchor);
            heap.push(HeapItem {
                neg_cost: 0,
                node: ex,
                pos: anchor,
            });
        }

        while let Some(HeapItem {
            neg_cost,
            node: u,
            pos: pos_u,
        }) = heap.pop()
        {
            let cost = (-neg_cost as f64) * 0.001;
            if cost > best_dist[u] + 1e-3 {
                continue;
            }
            if let Some(neighbors) = adj.get(&u) {
                for &(v, portal_xy, _) in neighbors {
                    let step_len = if exit_nodes.contains(&u) && !exterior_doors.contains_key(&u) {
                        0.0
                    } else {
                        dist2(pos_u, portal_xy)
                    };
                    let next_cost = cost + step_len;
                    if next_cost < best_dist[v] - 1e-3 {
                        best_dist[v] = next_cost;
                        toward_exit[v] = Some(portal_xy);
                        heap.push(HeapItem {
                            neg_cost: -(next_cost * 1000.0).round() as i64,
                            node: v,
                            pos: portal_xy,
                        });
                    }
                }
            }
        }

        for (i, &(sp, ref poly)) in storey_spaces.iter().enumerate() {
            if sp.unheated
                || matches!(
                    sp.function,
                    SpaceFunction::Corridor
                        | SpaceFunction::Stairwell
                        | SpaceFunction::Lobby
                        | SpaceFunction::Elevator
                        | SpaceFunction::Balcony
                        | SpaceFunction::Terrace
                )
            {
                continue;
            }
            let d_to_door = best_dist[i];
            let Some(door_pt) = toward_exit[i] else {
                unchecked_egress_spaces += 1;
                let anchor = polygon_interior_anchor(poly);
                findings.push(FireFinding {
                    rule_code: "FIRE_NO_EGRESS".to_owned(),
                    severity: NormStatus::Warn,
                    title: format!("Нет пути эвакуации из «{}»", sp.name),
                    message: format!(
                        "Помещение «{}» не связано дверными проёмами с эвакуационным выходом/лестницей на этаже.",
                        sp.name
                    ),
                    entity_ids: vec![sp.id.clone()],
                    storey_id: Some(storey_id.clone()),
                    point: Some([anchor[0], anchor[1], frame.position[2] + sp.base_offset + 1.0]),
                    measured: None,
                    limit: None,
                });
                continue;
            };
            checked_egress_spaces += 1;
            let room_span = poly
                .outer
                .iter()
                .map(|&v| dist2(v, door_pt))
                .fold(0.0_f64, f64::max);
            let total_dist = d_to_door + room_span;
            max_travel_distance_m = max_travel_distance_m.max(total_dist);
            let limit = cfg.max_dead_end_egress_m;
            if total_dist > limit + 1e-4 {
                let anchor = polygon_interior_anchor(poly);
                findings.push(FireFinding {
                    rule_code: "FIRE_EGRESS_DISTANCE".to_owned(),
                    severity: NormStatus::Fail,
                    title: format!("Превышена длина пути эвакуации из «{}»", sp.name),
                    message: format!(
                        "Расчётный путь эвакуации из «{}» составляет {:.1} м при лимите тупикового коридора {:.1} м (СП 1.13130).",
                        sp.name, total_dist, limit
                    ),
                    entity_ids: vec![sp.id.clone()],
                    storey_id: Some(storey_id.clone()),
                    point: Some([anchor[0], anchor[1], frame.position[2] + sp.base_offset + 1.0]),
                    measured: Some(round3(total_dist)),
                    limit: Some(limit),
                });
            }
        }
    }

    let status = if findings.iter().any(|f| f.severity == NormStatus::Fail) {
        NormStatus::Fail
    } else if unchecked_egress_spaces > 0 {
        NormStatus::InsufficientData
    } else if checked_egress_spaces == 0 && findings.is_empty() {
        NormStatus::NotApplicable
    } else if !findings.is_empty() {
        NormStatus::Warn
    } else {
        NormStatus::Pass
    };

    FireReport {
        checked_egress_spaces,
        unchecked_egress_spaces,
        max_travel_distance_m: round3(max_travel_distance_m),
        findings,
        status,
    }
}

fn find_space_near(
    spaces: &[(&SpaceEntity, Polygon2)],
    probe: Point2,
    door_mid: Point2,
) -> Option<usize> {
    if let Some((idx, _)) = spaces
        .iter()
        .enumerate()
        .find(|(_, (_, poly))| point_in_polygon(probe, poly))
    {
        return Some(idx);
    }
    spaces
        .iter()
        .enumerate()
        .find(|(_, (_, poly))| {
            let n = poly.outer.len();
            (0..n).any(|i| point_on_segment(door_mid, poly.outer[i], poly.outer[(i + 1) % n], 0.45))
        })
        .map(|(idx, _)| idx)
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1000.0).round() / 1000.0
}
