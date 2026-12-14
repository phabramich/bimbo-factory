use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bimbo_schema::{
    Aabb3, BimboModel, ComponentCategory, ConnectorSpecs, Curve2, Curve3, Entity, EntityId,
    FootingGeometry, HostPlacement, MepDomain, MepNodeEntity, MepNodeKind, MepSegmentEntity,
    MepSegmentKind, MepSystemEntity, MepSystemSpecs, ModelIndex, OpeningEntity, OpeningPlacement,
    Placement2, Placement3, Point2, Point3, Polygon2, PortRef, Profile2, SectionJustify,
    StairEntity, StairPart, WallEntity,
};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;

const EPS: f64 = 1e-6;
const BVH_LEAF_SIZE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClashKind {
    MepStructural,
    MepArchitectural,
    MepMep,
    StructuralArchitectural,
    ArchitecturalArchitectural,
    StructuralStructural,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashReport {
    pub kind: ClashKind,
    pub entity_a: EntityId,
    pub entity_b: EntityId,
    pub penetration_m: f64,
    pub point: Point3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MepSystemTrace {
    pub system_id: EntityId,
    pub node_count: usize,
    pub segment_count: usize,
    pub component_count: usize,
    pub is_connected: bool,
    pub connected_components: Vec<Vec<EntityId>>,
    pub terminal_node_ids: Vec<EntityId>,
    pub total_length_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electrical_load_va: Option<f64>,
}

pub fn trace_mep_system(
    model: &BimboModel,
    system_id: &str,
) -> Result<MepSystemTrace, EngineError> {
    let index = ModelIndex::build(model);
    let Some(Entity::MepSystem(sys)) = index.get(system_id) else {
        return Err(EngineError::InvalidArgument(format!(
            "MepSystem '{system_id}' not found"
        )));
    };

    Ok(SystemGraph::build(&index, sys, |_| true).trace)
}

/// Index only this system's live subgraph. The stand-alone trace and the
/// coordination schedule share the same lengths, connectivity and load.
pub(crate) struct SystemGraph<'a> {
    pub trace: MepSystemTrace,
    pub nodes: Vec<&'a MepNodeEntity>,
    pub segments: Vec<(&'a MepSegmentEntity, f64)>,
    pub open_end_ids: Vec<EntityId>,
}

impl<'a> SystemGraph<'a> {
    pub fn build(
        index: &ModelIndex<'a>,
        system: &MepSystemEntity,
        visible: impl Fn(&Entity) -> bool,
    ) -> Self {
        let nodes: Vec<_> = index
            .children_of(&system.id)
            .iter()
            .filter_map(|entity| match entity {
                Entity::MepNode(node) if visible(entity) => Some(node),
                _ => None,
            })
            .collect();
        let mut adj: BTreeMap<&str, Vec<&str>> = nodes
            .iter()
            .map(|node| (node.id.as_str(), Vec::new()))
            .collect();
        let mut segments = Vec::new();
        let mut total_length_m = 0.0;
        for entity in index.children_of(&system.id) {
            let Entity::MepSegment(seg) = entity else {
                continue;
            };
            let (start, end) = (seg.start_node_id.as_str(), seg.end_node_id.as_str());
            // A visible edge cannot connect through a phase-hidden endpoint.
            if !visible(entity) || !adj.contains_key(start) || !adj.contains_key(end) {
                continue;
            }
            let Some(curve) = index.mep_segment_curve3(&seg.id) else {
                continue;
            };
            let length = curve.length();
            segments.push((seg, length));
            total_length_m += length;
            adj.entry(start).or_default().push(end);
            adj.entry(end).or_default().push(start);
        }

        let mut visited = BTreeSet::new();
        let mut connected_components = Vec::new();
        for &id in adj.keys() {
            if !visited.insert(id) {
                continue;
            }
            let mut comp = Vec::new();
            let mut queue = VecDeque::from([id]);
            while let Some(cur) = queue.pop_front() {
                comp.push(cur.to_owned());
                if let Some(neighbors) = adj.get(cur) {
                    for &next in neighbors {
                        if visited.insert(next) {
                            queue.push_back(next);
                        }
                    }
                }
            }
            comp.sort();
            connected_components.push(comp);
        }

        let mut terminal_node_ids = Vec::new();
        let mut open_end_ids = Vec::new();
        let is_electrical = matches!(
            system.domain,
            MepDomain::Power | MepDomain::Lighting | MepDomain::FireAlarm | MepDomain::Earthing
        ) || matches!(system.specs, Some(MepSystemSpecs::Electrical { .. }));
        let mut electrical_load_va = is_electrical.then_some(0.0);
        let mut rated_ports = BTreeSet::new();
        for node in &nodes {
            let degree = adj.get(node.id.as_str()).map_or(0, Vec::len);
            let port = node
                .port_ref
                .as_ref()
                .filter(|port| index.get(&port.instance_id).is_some_and(&visible));
            if degree <= 1 && node.kind != MepNodeKind::Cap && port.is_none() {
                open_end_ids.push(node.id.clone());
            }
            if degree <= 1
                || port.is_some()
                || matches!(
                    node.kind,
                    MepNodeKind::Port | MepNodeKind::Cap | MepNodeKind::FreeEnd
                )
            {
                terminal_node_ids.push(node.id.clone());
            }
            if let (Some(load), Some(port)) = (&mut electrical_load_va, port) {
                // Legacy graphs may bind multiple nodes to one physical connector.
                // Preserve connectivity and node identities while counting its load once.
                if rated_ports.insert((&port.instance_id, &port.connector_id)) {
                    *load += electrical_port_load(index, port).unwrap_or_default();
                }
            }
        }

        let trace = MepSystemTrace {
            system_id: system.id.clone(),
            node_count: nodes.len(),
            segment_count: segments.len(),
            component_count: connected_components.len(),
            is_connected: connected_components.len() <= 1,
            connected_components,
            terminal_node_ids,
            total_length_m,
            electrical_load_va,
        };
        Self {
            trace,
            nodes,
            segments,
            open_end_ids,
        }
    }
}

fn electrical_port_load(index: &ModelIndex<'_>, port: &PortRef) -> Option<f64> {
    let Entity::FamilyInstance(instance) = index.get(&port.instance_id)? else {
        return None;
    };
    let Entity::FamilyType(family) = index.get(&instance.type_id)? else {
        return None;
    };
    let connector = family
        .connectors
        .iter()
        .find(|c| c.id == port.connector_id)?;
    match connector.rated_specs {
        Some(ConnectorSpecs::Electrical { load_va, .. }) => Some(load_va),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StructuralKind {
    Wall,
    Slab,
    Column,
    Member { is_lintel: bool },
    Footing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchKind {
    Wall,
    Slab,
    Stair { z_min_mm: i64, z_max_mm: i64 },
    Opening,
    Instance { is_free: bool },
    Other,
}

#[derive(Clone, Debug)]
enum ElementRole {
    MepSegment {
        start_node_id: EntityId,
        end_node_id: EntityId,
        carrier_id: Option<EntityId>,
        connected_instances: Vec<EntityId>,
    },
    MepInstance {
        hosted_seg_id: Option<EntityId>,
    },
    Structural(StructuralKind),
    Architectural(ArchKind),
}

impl ElementRole {
    fn is_mep(&self) -> bool {
        matches!(self, Self::MepSegment { .. } | Self::MepInstance { .. })
    }
}

#[derive(Clone, Copy, Debug)]
struct Obb3 {
    center: Point3,
    axes: [Point3; 3],
    half: Point3,
}

#[derive(Clone, Debug)]
struct WallSegGeom {
    obb: Obb3,
    origin: Point2,
    u: Point2,
    n: Point2,
    s_start: f64,
    y_min: f64,
    y_max: f64,
}

#[derive(Clone, Debug)]
struct WallOpeningRect {
    s0: f64,
    s1: f64,
    z0: f64,
    z1: f64,
}

#[derive(Clone, Debug)]
struct SlabShape {
    outer: Vec<Point2>,
    holes: Vec<Vec<Point2>>,
    cutters: Vec<Polygon2>,
    z0: f64,
    z1: f64,
}

#[derive(Clone, Debug)]
enum PhysicalShape {
    CapsuleChain {
        points: Vec<Point3>,
        radius: f64,
    },
    Obbs(Vec<Obb3>),
    Wall {
        segments: Vec<WallSegGeom>,
        openings: Vec<WallOpeningRect>,
    },
    Slab(SlabShape),
    Aabb(Aabb3),
}

#[derive(Clone, Debug)]
struct ClashItem {
    id: EntityId,
    role: ElementRole,
    aabb: Aabb3,
    shape: PhysicalShape,
}

enum BvhNode {
    Leaf {
        aabb: Aabb3,
        items: Vec<usize>,
    },
    Internal {
        aabb: Aabb3,
        left: Box<BvhNode>,
        right: Box<BvhNode>,
    },
}

impl BvhNode {
    fn build(all: &[ClashItem], indices: &mut [usize]) -> Option<Self> {
        if indices.is_empty() {
            return None;
        }
        let mut acc = all[indices[0]].aabb;
        for &idx in indices.iter().skip(1) {
            acc = union_aabb(&acc, &all[idx].aabb);
        }
        if indices.len() <= BVH_LEAF_SIZE {
            return Some(Self::Leaf {
                aabb: acc,
                items: indices.to_vec(),
            });
        }

        let ext = [
            acc.max[0] - acc.min[0],
            acc.max[1] - acc.min[1],
            acc.max[2] - acc.min[2],
        ];
        let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
            0
        } else if ext[1] >= ext[2] {
            1
        } else {
            2
        };

        let mid = indices.len() / 2;
        indices.select_nth_unstable_by(mid, |&a, &b| {
            let ca = 0.5 * (all[a].aabb.min[axis] + all[a].aabb.max[axis]);
            let cb = 0.5 * (all[b].aabb.min[axis] + all[b].aabb.max[axis]);
            ca.total_cmp(&cb)
        });

        let (left_slice, right_slice) = indices.split_at_mut(mid);
        let left = Self::build(all, left_slice)?;
        let right = Self::build(all, right_slice)?;
        Some(Self::Internal {
            aabb: acc,
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    fn query(&self, box_q: &Aabb3, out: &mut Vec<usize>) {
        match self {
            Self::Leaf { aabb, items } => {
                if aabb.intersects(box_q) {
                    out.extend(items.iter().copied());
                }
            }
            Self::Internal { aabb, left, right } => {
                if !aabb.intersects(box_q) {
                    return;
                }
                left.query(box_q, out);
                right.query(box_q, out);
            }
        }
    }
}

pub fn detect_clashes(model: &BimboModel, clearance_m: f64) -> Vec<ClashReport> {
    let clearance = if clearance_m.is_finite() && clearance_m > 0.0 {
        clearance_m
    } else {
        0.0
    };
    let index = ModelIndex::build(model);
    let mut items = build_clash_items(&index, model);
    items.sort_by(|a, b| a.id.cmp(&b.id));

    let mut all_indices: Vec<usize> = (0..items.len()).collect();
    let Some(bvh) = BvhNode::build(&items, &mut all_indices) else {
        return Vec::new();
    };

    let mut reports = Vec::new();
    let mut candidates = Vec::new();

    for (i, item_a) in items.iter().enumerate() {
        let pad = if item_a.role.is_mep() {
            clearance + EPS
        } else {
            EPS
        };
        let query_box = expand_aabb(&item_a.aabb, pad);
        candidates.clear();
        bvh.query(&query_box, &mut candidates);
        candidates.sort_unstable();
        candidates.dedup();

        for &j in &candidates {
            if j <= i {
                continue;
            }
            let item_b = &items[j];
            let Some((kind, pair_clearance, min_pen)) =
                classify_clash_pair(item_a, item_b, clearance)
            else {
                continue;
            };
            if is_intentional_connection(&item_a.role, &item_a.id, &item_b.role, &item_b.id) {
                continue;
            }
            let Some((penetration_m, point)) =
                narrow_phase(&item_a.shape, &item_b.shape, pair_clearance)
            else {
                continue;
            };
            if penetration_m <= min_pen {
                continue;
            }
            let (entity_a, entity_b) = match kind {
                ClashKind::MepStructural | ClashKind::MepArchitectural => {
                    if item_a.role.is_mep() {
                        (item_a.id.clone(), item_b.id.clone())
                    } else {
                        (item_b.id.clone(), item_a.id.clone())
                    }
                }
                ClashKind::StructuralArchitectural => {
                    if matches!(item_a.role, ElementRole::Structural(_)) {
                        (item_a.id.clone(), item_b.id.clone())
                    } else {
                        (item_b.id.clone(), item_a.id.clone())
                    }
                }
                ClashKind::MepMep
                | ClashKind::ArchitecturalArchitectural
                | ClashKind::StructuralStructural => (item_a.id.clone(), item_b.id.clone()),
            };
            reports.push(ClashReport {
                kind,
                entity_a,
                entity_b,
                penetration_m,
                point,
            });
        }
    }

    reports.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.entity_a.cmp(&b.entity_a))
            .then_with(|| a.entity_b.cmp(&b.entity_b))
    });
    reports
}

fn classify_clash_pair(
    a: &ClashItem,
    b: &ClashItem,
    clearance: f64,
) -> Option<(ClashKind, f64, f64)> {
    match (&a.role, &b.role) {
        (r1, r2) if r1.is_mep() && r2.is_mep() => Some((ClashKind::MepMep, clearance, 1e-5)),
        (r, ElementRole::Structural(_)) | (ElementRole::Structural(_), r) if r.is_mep() => {
            Some((ClashKind::MepStructural, clearance, 1e-5))
        }
        (r, ElementRole::Architectural(ak)) | (ElementRole::Architectural(ak), r) if r.is_mep() => {
            if *ak == ArchKind::Opening {
                None
            } else {
                Some((ClashKind::MepArchitectural, clearance, 1e-5))
            }
        }
        (
            ElementRole::Structural(StructuralKind::Column),
            ElementRole::Structural(StructuralKind::Column),
        ) => Some((ClashKind::StructuralStructural, 0.0, 0.02)),
        (
            ElementRole::Structural(
                StructuralKind::Column | StructuralKind::Member { is_lintel: false },
            ),
            ElementRole::Architectural(ArchKind::Opening),
        )
        | (
            ElementRole::Architectural(ArchKind::Opening),
            ElementRole::Structural(
                StructuralKind::Column | StructuralKind::Member { is_lintel: false },
            ),
        ) => Some((ClashKind::StructuralArchitectural, 0.0, 0.01)),
        (
            ElementRole::Structural(StructuralKind::Column | StructuralKind::Member { .. }),
            ElementRole::Architectural(ArchKind::Stair { .. }),
        )
        | (
            ElementRole::Architectural(ArchKind::Stair { .. }),
            ElementRole::Structural(StructuralKind::Column | StructuralKind::Member { .. }),
        ) => Some((ClashKind::StructuralArchitectural, 0.0, 0.02)),
        (
            ElementRole::Structural(StructuralKind::Slab)
            | ElementRole::Architectural(ArchKind::Slab),
            ElementRole::Architectural(ArchKind::Stair { z_min_mm, z_max_mm }),
        ) => stair_slab_clash(b, a, *z_min_mm, *z_max_mm),
        (
            ElementRole::Architectural(ArchKind::Stair { z_min_mm, z_max_mm }),
            ElementRole::Structural(StructuralKind::Slab)
            | ElementRole::Architectural(ArchKind::Slab),
        ) => stair_slab_clash(a, b, *z_min_mm, *z_max_mm),
        (
            ElementRole::Architectural(ArchKind::Instance { is_free: true }),
            ElementRole::Structural(StructuralKind::Wall),
        )
        | (
            ElementRole::Structural(StructuralKind::Wall),
            ElementRole::Architectural(ArchKind::Instance { is_free: true }),
        ) => Some((ClashKind::ArchitecturalArchitectural, 0.0, 0.05)),
        _ => None,
    }
}

fn stair_slab_clash(
    _stair: &ClashItem,
    slab: &ClashItem,
    z_min_mm: i64,
    z_max_mm: i64,
) -> Option<(ClashKind, f64, f64)> {
    let z_min = (z_min_mm as f64) * 0.001;
    let z_max = (z_max_mm as f64) * 0.001;
    // Ignore slabs only meeting the stair bottom/top landing elevation.
    if slab.aabb.min[2] < z_max - 0.15 && slab.aabb.max[2] > z_min + 0.15 {
        Some((ClashKind::ArchitecturalArchitectural, 0.0, 0.02))
    } else {
        None
    }
}

fn is_intentional_connection(
    a_role: &ElementRole,
    a_id: &str,
    b_role: &ElementRole,
    b_id: &str,
) -> bool {
    match (a_role, b_role) {
        (
            ElementRole::MepSegment {
                start_node_id: s1,
                end_node_id: e1,
                carrier_id: c1,
                ..
            },
            ElementRole::MepSegment {
                start_node_id: s2,
                end_node_id: e2,
                carrier_id: c2,
                ..
            },
        ) => {
            if s1 == s2 || s1 == e2 || e1 == s2 || e1 == e2 {
                return true;
            }
            if c1.as_deref() == Some(b_id) || c2.as_deref() == Some(a_id) {
                return true;
            }
            if c1.is_some() && c1 == c2 {
                return true;
            }
            false
        }
        (
            ElementRole::MepSegment {
                connected_instances,
                ..
            },
            ElementRole::MepInstance { hosted_seg_id },
        ) => {
            hosted_seg_id.as_deref() == Some(a_id)
                || connected_instances.iter().any(|id| id == b_id)
        }
        (
            ElementRole::MepInstance { hosted_seg_id },
            ElementRole::MepSegment {
                connected_instances,
                ..
            },
        ) => {
            hosted_seg_id.as_deref() == Some(b_id)
                || connected_instances.iter().any(|id| id == a_id)
        }
        _ => false,
    }
}

fn build_clash_items(index: &ModelIndex<'_>, model: &BimboModel) -> Vec<ClashItem> {
    let mut items = Vec::new();
    for entity_arc in model.entities.values() {
        let entity = entity_arc.as_ref();
        match entity {
            Entity::MepSegment(seg) => {
                let Some(sys_id) = seg.parent.as_deref() else {
                    continue;
                };
                let frame = index.mep_system_frame(sys_id);
                let Some(curve) = index.mep_segment_curve3(seg.id.as_str()) else {
                    continue;
                };
                let pts: Vec<Point3> = curve
                    .sample_polyline(0.1)
                    .into_iter()
                    .map(|p| transform_point3(p, &frame))
                    .collect();
                if pts.len() < 2 {
                    continue;
                }
                let radius = profile_bounding_radius(index, &seg.type_id)
                    + seg.insulation_thickness.unwrap_or(0.0);
                let Some(mut aabb) = Aabb3::from_points(pts.iter().copied()) else {
                    continue;
                };
                aabb = expand_aabb(&aabb, radius);

                let mut connected_instances = Vec::new();
                for nid in [&seg.start_node_id, &seg.end_node_id] {
                    if let Some(Entity::MepNode(node)) = index.get(nid) {
                        if let Some(port) = &node.port_ref {
                            connected_instances.push(port.instance_id.clone());
                        }
                        if let Some(fit) = &node.fitting_instance_id {
                            connected_instances.push(fit.clone());
                        }
                    }
                }

                // Round conduits need the contact point on their axis, not the
                // midpoint between the segment box and the entire wall box.
                let round_conduit = seg.kind == MepSegmentKind::Conduit
                    && matches!(index.get(&seg.type_id), Some(Entity::ProfileType(p)) if matches!(p.profile, Profile2::Circle { .. }));
                let boxed_carrier = seg.kind == MepSegmentKind::CableTray
                    || (seg.kind == MepSegmentKind::Conduit && !round_conduit);
                let shape = if boxed_carrier || is_rect_profile(index, &seg.type_id) {
                    if let Some(obbs) = segment_obbs_for_mep(&pts, index, &seg.type_id, seg) {
                        PhysicalShape::Obbs(obbs)
                    } else {
                        PhysicalShape::CapsuleChain {
                            points: pts,
                            radius,
                        }
                    }
                } else {
                    PhysicalShape::CapsuleChain {
                        points: pts,
                        radius,
                    }
                };

                items.push(ClashItem {
                    id: seg.id.clone(),
                    role: ElementRole::MepSegment {
                        start_node_id: seg.start_node_id.clone(),
                        end_node_id: seg.end_node_id.clone(),
                        carrier_id: seg.hosted_in_carrier_id.clone(),
                        connected_instances,
                    },
                    aabb,
                    shape,
                });
            }
            Entity::FamilyInstance(fi) => {
                let Some(Entity::FamilyType(ft)) = index.get(&fi.type_id) else {
                    continue;
                };
                let Some(local_box) = ft.shape.local_aabb() else {
                    continue;
                };
                let Some(world_p) = index.world_placement_of_family_instance(fi.id.as_str()) else {
                    continue;
                };
                let Some(aabb) = index.world_aabb(fi.id.as_str()) else {
                    continue;
                };
                let obb = local_box_to_obb(&local_box, &world_p, fi.scale, fi.mirrored);
                let hosted_seg_id = match &fi.placement {
                    HostPlacement::Inline { segment_id, .. } => Some(segment_id.clone()),
                    _ => None,
                };
                let is_mep = hosted_seg_id.is_some()
                    || !ft.connectors.is_empty()
                    || matches!(
                        ft.category,
                        ComponentCategory::Sanitary
                            | ComponentCategory::Drain
                            | ComponentCategory::HvacTerminal
                            | ComponentCategory::HvacEquipment
                            | ComponentCategory::PlumbingEquipment
                            | ComponentCategory::PipeFitting
                            | ComponentCategory::DuctFitting
                            | ComponentCategory::Valve
                            | ComponentCategory::Damper
                            | ComponentCategory::Meter
                            | ComponentCategory::ElectricalPanel
                            | ComponentCategory::Outlet
                            | ComponentCategory::Switch
                            | ComponentCategory::Lighting
                            | ComponentCategory::Sensor
                            | ComponentCategory::Actuator
                            | ComponentCategory::Sprinkler
                            | ComponentCategory::TelecomRack
                    );
                let role = if is_mep {
                    ElementRole::MepInstance { hosted_seg_id }
                } else {
                    ElementRole::Architectural(ArchKind::Instance {
                        is_free: matches!(fi.placement, HostPlacement::Free { .. }),
                    })
                };
                items.push(ClashItem {
                    id: fi.id.clone(),
                    role,
                    aabb,
                    shape: PhysicalShape::Obbs(vec![obb]),
                });
            }
            Entity::Wall(wall) => {
                let Some(aabb) = index.world_aabb(wall.id.as_str()) else {
                    continue;
                };
                let wall_shape = build_wall_shape(index, entity, wall);
                let role = if wall.structural {
                    ElementRole::Structural(StructuralKind::Wall)
                } else {
                    ElementRole::Architectural(ArchKind::Wall)
                };
                items.push(ClashItem {
                    id: wall.id.clone(),
                    role,
                    aabb,
                    shape: wall_shape,
                });
            }
            Entity::Opening(op) => {
                if op.kind == bimbo_schema::OpeningKind::Void {
                    continue;
                }
                let Some((aabb, obb)) = build_opening_obb(index, op) else {
                    continue;
                };
                items.push(ClashItem {
                    id: op.id.clone(),
                    role: ElementRole::Architectural(ArchKind::Opening),
                    aabb,
                    shape: PhysicalShape::Obbs(vec![obb]),
                });
            }
            Entity::Slab(slab) => {
                let Some(aabb) = index.world_aabb(slab.id.as_str()) else {
                    continue;
                };
                let slab_shape = build_slab_shape(index, slab);
                let role = if slab.structural {
                    ElementRole::Structural(StructuralKind::Slab)
                } else {
                    ElementRole::Architectural(ArchKind::Slab)
                };
                items.push(ClashItem {
                    id: slab.id.clone(),
                    role,
                    aabb,
                    shape: slab_shape,
                });
            }
            Entity::Column(col) => {
                let Some(aabb) = index.world_aabb(col.id.as_str()) else {
                    continue;
                };
                let obb = build_column_obb(index, entity, col);
                let role = if col.structural {
                    ElementRole::Structural(StructuralKind::Column)
                } else {
                    ElementRole::Architectural(ArchKind::Other)
                };
                items.push(ClashItem {
                    id: col.id.clone(),
                    role,
                    aabb,
                    shape: PhysicalShape::Obbs(vec![obb]),
                });
            }
            Entity::Member(mem) => {
                let Some(aabb) = index.world_aabb(mem.id.as_str()) else {
                    continue;
                };
                let obbs = build_member_obbs(index, mem);
                items.push(ClashItem {
                    id: mem.id.clone(),
                    role: ElementRole::Structural(StructuralKind::Member {
                        is_lintel: matches!(mem.role, bimbo_schema::MemberRole::Lintel),
                    }),
                    aabb,
                    shape: if obbs.is_empty() {
                        PhysicalShape::Aabb(aabb)
                    } else {
                        PhysicalShape::Obbs(obbs)
                    },
                });
            }
            Entity::Footing(foot) => {
                let Some(aabb) = index.world_aabb(foot.id.as_str()) else {
                    continue;
                };
                let shape = match &foot.geometry {
                    FootingGeometry::Point { .. }
                    | FootingGeometry::Polygon { .. }
                    | FootingGeometry::Strip { .. } => PhysicalShape::Aabb(aabb),
                };
                items.push(ClashItem {
                    id: foot.id.clone(),
                    role: ElementRole::Structural(StructuralKind::Footing),
                    aabb,
                    shape,
                });
            }
            Entity::Stair(stair) => {
                let Some(aabb) = index.world_aabb(stair.id.as_str()) else {
                    continue;
                };
                let (obbs, z_min_mm, z_max_mm) = build_stair_obbs(index, stair, &aabb);
                items.push(ClashItem {
                    id: stair.id.clone(),
                    role: ElementRole::Architectural(ArchKind::Stair { z_min_mm, z_max_mm }),
                    aabb,
                    shape: if obbs.is_empty() {
                        PhysicalShape::Aabb(aabb)
                    } else {
                        PhysicalShape::Obbs(obbs)
                    },
                });
            }
            Entity::Roof(_) | Entity::CurtainWall(_) | Entity::Ramp(_) | Entity::Railing(_) => {
                let Some(aabb) = index.world_aabb(entity.id()) else {
                    continue;
                };
                items.push(ClashItem {
                    id: entity.id().to_owned(),
                    role: ElementRole::Architectural(ArchKind::Other),
                    aabb,
                    shape: PhysicalShape::Aabb(aabb),
                });
            }
            _ => {}
        }
    }
    items
}

fn is_rect_profile(index: &ModelIndex<'_>, type_id: &str) -> bool {
    matches!(
        index.get(type_id),
        Some(Entity::ProfileType(pt)) if matches!(pt.profile, Profile2::Rect { .. })
    )
}

fn profile_bounding_radius(index: &ModelIndex<'_>, type_id: &str) -> f64 {
    match index.get(type_id) {
        Some(Entity::ProfileType(pt)) => match &pt.profile {
            Profile2::Circle { radius } => *radius,
            Profile2::Rect { width, height } => 0.5 * width.hypot(*height),
            Profile2::Pipe { outer_diameter, .. } => 0.5 * outer_diameter,
            other => other
                .aabb2()
                .map(|b| 0.5 * (b.max[0] - b.min[0]).hypot(b.max[1] - b.min[1]))
                .unwrap_or(0.05),
        },
        _ => 0.05,
    }
}

fn profile_half_extents(index: &ModelIndex<'_>, type_id: &str) -> (f64, f64) {
    match index.get(type_id) {
        Some(Entity::ProfileType(pt)) => pt
            .profile
            .aabb2()
            .map(|b| (0.5 * (b.max[0] - b.min[0]), 0.5 * (b.max[1] - b.min[1])))
            .unwrap_or((0.05, 0.05)),
        _ => (0.05, 0.05),
    }
}

fn segment_obbs_for_mep(
    pts: &[Point3],
    index: &ModelIndex<'_>,
    type_id: &str,
    seg: &bimbo_schema::MepSegmentEntity,
) -> Option<Vec<Obb3>> {
    let (mut hx, mut hy) = profile_half_extents(index, type_id);
    let ins = seg.insulation_thickness.unwrap_or(0.0);
    hx += ins;
    hy += ins;
    let mut obbs = Vec::new();
    for pair in pts.windows(2) {
        if let Some(obb) = beam_segment_obb(pair[0], pair[1], hx, hy, seg.roll_rad, 0.0) {
            obbs.push(obb);
        }
    }
    if obbs.is_empty() {
        None
    } else {
        Some(obbs)
    }
}

fn build_wall_shape(index: &ModelIndex<'_>, wall_ent: &Entity, wall: &WallEntity) -> PhysicalShape {
    let placement = storey_placement_for(index, wall.id.as_str());
    let thickness = assembly_thickness(index, &wall.type_id);
    let (y_min, y_max) = wall.cross_axis_span(thickness);
    let h = index.resolve_entity_height(wall_ent).unwrap_or(3.0);
    let z_min = placement.position[2] + wall.base_offset;
    let z_max = z_min + h;

    let poly_pts = match &wall.curve {
        Curve2::Line { start, end } => vec![*start, *end],
        other => other.sample_polyline(0.1),
    };
    let mut segments = Vec::new();
    let mut s_acc = 0.0;
    for win in poly_pts.windows(2) {
        let a = transform_point2(win[0], &placement);
        let b = transform_point2(win[1], &placement);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len <= EPS {
            continue;
        }
        let u = [dx / len, dy / len];
        let n = [-u[1], u[0]];
        let y_mid = 0.5 * (y_min + y_max);
        let half_y = 0.5 * (y_max - y_min);
        let center = [
            0.5 * (a[0] + b[0]) + n[0] * y_mid,
            0.5 * (a[1] + b[1]) + n[1] * y_mid,
            0.5 * (z_min + z_max),
        ];
        let obb = Obb3 {
            center,
            axes: [[u[0], u[1], 0.0], [n[0], n[1], 0.0], [0.0, 0.0, 1.0]],
            half: [0.5 * len, half_y, 0.5 * (z_max - z_min)],
        };
        segments.push(WallSegGeom {
            obb,
            origin: a,
            u,
            n,
            s_start: s_acc,
            y_min,
            y_max,
        });
        s_acc += len;
    }

    let mut openings = Vec::new();
    for op_ent in index.openings_of(wall.id.as_str()) {
        if let Entity::Opening(op) = op_ent {
            if let OpeningPlacement::Wall {
                offset_along_axis,
                sill_height,
                width,
                height,
            } = op.placement
            {
                let op_z0 = z_min + sill_height;
                openings.push(WallOpeningRect {
                    s0: offset_along_axis,
                    s1: offset_along_axis + width,
                    z0: op_z0,
                    z1: op_z0 + height,
                });
            }
        }
    }

    PhysicalShape::Wall { segments, openings }
}

fn build_slab_shape(index: &ModelIndex<'_>, slab: &bimbo_schema::SlabEntity) -> PhysicalShape {
    let placement = storey_placement_for(index, slab.id.as_str());
    let t = assembly_thickness(index, &slab.type_id);
    let z1 = placement.position[2] + slab.elevation_offset;
    let z0 = z1 - t;

    let poly = slab.geometry.to_polygon(0.05);
    let outer = poly
        .outer
        .iter()
        .map(|p| transform_point2(*p, &placement))
        .collect();
    let holes = poly
        .holes
        .iter()
        .map(|h| h.iter().map(|p| transform_point2(*p, &placement)).collect())
        .collect();

    let mut cutters = index.shaft_cutters_for_slab(slab, None, 0.002);
    cutters.extend(planar_openings(index, &slab.id));
    for cutter in &mut cutters {
        for p in cutter
            .outer
            .iter_mut()
            .chain(cutter.holes.iter_mut().flatten())
        {
            *p = transform_point2(*p, &placement);
        }
    }

    PhysicalShape::Slab(SlabShape {
        outer,
        holes,
        cutters,
        z0,
        z1,
    })
}

pub(crate) fn planar_openings(index: &ModelIndex<'_>, host: &str) -> Vec<Polygon2> {
    index
        .openings_of(host)
        .into_iter()
        .filter_map(|e| match e {
            Entity::Opening(OpeningEntity {
                placement: OpeningPlacement::Planar { geometry },
                ..
            }) => Some(geometry.to_polygon(0.002)),
            _ => None,
        })
        .collect()
}

fn build_opening_obb(index: &ModelIndex<'_>, op: &OpeningEntity) -> Option<(Aabb3, Obb3)> {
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
    let placement = storey_placement_for(index, wall.id.as_str());
    let thickness = assembly_thickness(index, &wall.type_id);
    let (y_min, y_max) = wall.cross_axis_span(thickness);
    let y_mid = 0.5 * (y_min + y_max);
    let z_base = placement.position[2] + wall.base_offset;
    let s_mid = offset_along_axis + 0.5 * width;
    let p_world = transform_point2(wall.curve.point_at_distance(s_mid), &placement);
    let u_loc = wall.curve.tangent_at_distance(s_mid);
    let (sr, cr) = placement.rotation_z.sin_cos();
    let u = [u_loc[0] * cr - u_loc[1] * sr, u_loc[0] * sr + u_loc[1] * cr];
    let n = [-u[1], u[0]];
    let obb = Obb3 {
        center: [
            p_world[0] + n[0] * y_mid,
            p_world[1] + n[1] * y_mid,
            z_base + sill_height + 0.5 * height,
        ],
        axes: [[u[0], u[1], 0.0], [n[0], n[1], 0.0], [0.0, 0.0, 1.0]],
        half: [0.5 * width, 0.5 * (y_max - y_min), 0.5 * height],
    };
    let aabb = index
        .world_aabb(op.id.as_str())
        .unwrap_or_else(|| Aabb3::from_point(obb.center));
    Some((aabb, obb))
}

fn build_stair_obbs(
    index: &ModelIndex<'_>,
    stair: &StairEntity,
    fallback: &Aabb3,
) -> (Vec<Obb3>, i64, i64) {
    let placement = storey_placement_for(index, stair.id.as_str());
    let base_z = stair.base_offset;
    let waist = match index.get(&stair.type_id) {
        Some(Entity::StairType(st)) => st.waist_thickness,
        _ => 0.18,
    };
    let mut obbs = Vec::new();
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for part in &stair.parts {
        match part {
            StairPart::Flight {
                path,
                width,
                start_z,
                end_z,
                ..
            } => {
                let z0 = placement.position[2] + base_z + start_z.min(*end_z);
                let z1 = placement.position[2] + base_z + start_z.max(*end_z);
                z_min = z_min.min(z0);
                z_max = z_max.max(z1);
                let pts = path.sample_polyline(0.25);
                let n_segs = pts.len().saturating_sub(1);
                for (k, pair) in pts.windows(2).enumerate() {
                    let f0 = if n_segs > 0 {
                        (k as f64) / (n_segs as f64)
                    } else {
                        0.0
                    };
                    let f1 = if n_segs > 0 {
                        ((k + 1) as f64) / (n_segs as f64)
                    } else {
                        1.0
                    };
                    let za = base_z + start_z + (end_z - start_z) * f0 + 0.5 * waist;
                    let zb = base_z + start_z + (end_z - start_z) * f1 + 0.5 * waist;
                    let a = transform_point3([pair[0][0], pair[0][1], za], &placement);
                    let b = transform_point3([pair[1][0], pair[1][1], zb], &placement);
                    if let Some(obb) = beam_segment_obb(a, b, 0.5 * width, 0.5 * waist, 0.0, 0.0) {
                        obbs.push(obb);
                    }
                }
            }
            StairPart::Landing {
                geometry,
                elevation_z,
                thickness,
            } => {
                let t = thickness.unwrap_or(waist);
                let z_top = placement.position[2] + base_z + elevation_z;
                z_min = z_min.min(z_top - t);
                z_max = z_max.max(z_top);
                if let Some(b2) = geometry.aabb2() {
                    let c_loc = [0.5 * (b2.min[0] + b2.max[0]), 0.5 * (b2.min[1] + b2.max[1])];
                    let c_w = transform_point2(c_loc, &placement);
                    let (sy, cy) = placement.rotation_z.sin_cos();
                    obbs.push(Obb3 {
                        center: [c_w[0], c_w[1], z_top - 0.5 * t],
                        axes: [[cy, sy, 0.0], [-sy, cy, 0.0], [0.0, 0.0, 1.0]],
                        half: [
                            0.5 * (b2.max[0] - b2.min[0]),
                            0.5 * (b2.max[1] - b2.min[1]),
                            0.5 * t,
                        ],
                    });
                }
            }
        }
    }
    if !z_min.is_finite() || !z_max.is_finite() {
        z_min = fallback.min[2];
        z_max = fallback.max[2];
    }
    (
        obbs,
        (z_min * 1000.0).round() as i64,
        (z_max * 1000.0).round() as i64,
    )
}

fn build_column_obb(
    index: &ModelIndex<'_>,
    col_ent: &Entity,
    col: &bimbo_schema::ColumnEntity,
) -> Obb3 {
    let placement = storey_placement_for(index, col.id.as_str());
    let (hx, hy) = profile_half_extents(index, &col.type_id);
    let h = index.resolve_entity_height(col_ent).unwrap_or(3.0);
    let z0 = placement.position[2] + col.base_offset;
    let z1 = z0 + h;
    let p_world = transform_point2(col.base, &placement);
    let yaw = placement.rotation_z + col.rotation_z;
    let (sy, cy) = yaw.sin_cos();
    Obb3 {
        center: [p_world[0], p_world[1], 0.5 * (z0 + z1)],
        axes: [[cy, sy, 0.0], [-sy, cy, 0.0], [0.0, 0.0, 1.0]],
        half: [hx, hy, 0.5 * h],
    }
}

fn build_member_obbs(index: &ModelIndex<'_>, mem: &bimbo_schema::MemberEntity) -> Vec<Obb3> {
    let placement = storey_placement_for(index, mem.id.as_str());
    let (hx, hy) = profile_half_extents(index, &mem.type_id);
    let pts: Vec<Point3> = match &mem.curve {
        Curve3::Line { start, end } => vec![*start, *end],
        other => other.sample_polyline(0.2),
    }
    .into_iter()
    .map(|p| transform_point3(p, &placement))
    .collect();

    let justify_z = match mem.justify {
        SectionJustify::Top => -hy,
        SectionJustify::Bottom => hy,
        SectionJustify::Center => 0.0,
    };

    let mut obbs = Vec::new();
    for pair in pts.windows(2) {
        if let Some(obb) = beam_segment_obb(pair[0], pair[1], hx, hy, mem.roll_rad, justify_z) {
            obbs.push(obb);
        }
    }
    obbs
}

fn beam_segment_obb(
    a: Point3,
    b: Point3,
    hx: f64,
    hy: f64,
    roll_rad: f64,
    justify_v_offset: f64,
) -> Option<Obb3> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len <= EPS {
        return None;
    }
    let t = [dx / len, dy / len, dz / len];
    let up_ref = if t[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u0 = normalize3(cross3(t, up_ref));
    let v0 = normalize3(cross3(u0, t));
    let (sr, cr) = roll_rad.sin_cos();
    let u = [
        u0[0] * cr + v0[0] * sr,
        u0[1] * cr + v0[1] * sr,
        u0[2] * cr + v0[2] * sr,
    ];
    let v = [
        v0[0] * cr - u0[0] * sr,
        v0[1] * cr - u0[1] * sr,
        v0[2] * cr - u0[2] * sr,
    ];
    let center = [
        0.5 * (a[0] + b[0]) + v[0] * justify_v_offset,
        0.5 * (a[1] + b[1]) + v[1] * justify_v_offset,
        0.5 * (a[2] + b[2]) + v[2] * justify_v_offset,
    ];
    Some(Obb3 {
        center,
        axes: [t, u, v],
        half: [0.5 * len, hx, hy],
    })
}

fn local_box_to_obb(
    local_box: &Aabb3,
    world_p: &Placement3,
    scale: Option<[f64; 3]>,
    mirrored: bool,
) -> Obb3 {
    let [sx0, sy, sz] = scale.unwrap_or([1.0, 1.0, 1.0]);
    let sx = if mirrored { -sx0 } else { sx0 };
    let local_center = [
        0.5 * (local_box.min[0] + local_box.max[0]) * sx,
        0.5 * (local_box.min[1] + local_box.max[1]) * sy,
        0.5 * (local_box.min[2] + local_box.max[2]) * sz,
    ];
    let rot_center = quat_rotate(world_p.rotation, local_center);
    let center = [
        world_p.position[0] + rot_center[0],
        world_p.position[1] + rot_center[1],
        world_p.position[2] + rot_center[2],
    ];
    let ax_x = normalize3(quat_rotate(world_p.rotation, [1.0, 0.0, 0.0]));
    let ax_y = normalize3(quat_rotate(world_p.rotation, [0.0, 1.0, 0.0]));
    let ax_z = normalize3(quat_rotate(world_p.rotation, [0.0, 0.0, 1.0]));
    let half = [
        0.5 * (local_box.max[0] - local_box.min[0]).abs() * sx0.abs(),
        0.5 * (local_box.max[1] - local_box.min[1]).abs() * sy.abs(),
        0.5 * (local_box.max[2] - local_box.min[2]).abs() * sz.abs(),
    ];
    Obb3 {
        center,
        axes: [ax_x, ax_y, ax_z],
        half,
    }
}

fn narrow_phase(a: &PhysicalShape, b: &PhysicalShape, clearance: f64) -> Option<(f64, Point3)> {
    match (a, b) {
        (
            PhysicalShape::CapsuleChain {
                points: pts_a,
                radius: ra,
            },
            PhysicalShape::CapsuleChain {
                points: pts_b,
                radius: rb,
            },
        ) => {
            let mut best: Option<(f64, Point3)> = None;
            let thresh = ra + rb + clearance;
            for seg_a in pts_a.windows(2) {
                for seg_b in pts_b.windows(2) {
                    let (dist, c1, c2) =
                        closest_pt_segment_segment(seg_a[0], seg_a[1], seg_b[0], seg_b[1]);
                    let pen = thresh - dist;
                    if pen > 0.0 && best.is_none_or(|(bp, _)| pen > bp) {
                        best = Some((pen, midpoint3(c1, c2)));
                    }
                }
            }
            best
        }
        (
            PhysicalShape::CapsuleChain { points, radius },
            PhysicalShape::Wall { segments, openings },
        ) => capsule_vs_wall(points, *radius, segments, openings, clearance),
        (PhysicalShape::CapsuleChain { points, radius }, PhysicalShape::Slab(slab)) => {
            capsule_vs_slab(points, *radius, slab, clearance)
        }
        (PhysicalShape::CapsuleChain { points, radius }, PhysicalShape::Obbs(obbs)) => {
            let mut best: Option<(f64, Point3)> = None;
            for seg in points.windows(2) {
                for obb in obbs {
                    if let Some((pen, pt)) = segment_vs_obb(seg[0], seg[1], *radius, obb, clearance)
                    {
                        if best.is_none_or(|(bp, _)| pen > bp) {
                            best = Some((pen, pt));
                        }
                    }
                }
            }
            best
        }
        (PhysicalShape::CapsuleChain { points, radius }, PhysicalShape::Aabb(aabb)) => {
            let obb = aabb_to_obb(aabb);
            let mut best: Option<(f64, Point3)> = None;
            for seg in points.windows(2) {
                if let Some((pen, pt)) = segment_vs_obb(seg[0], seg[1], *radius, &obb, clearance) {
                    if best.is_none_or(|(bp, _)| pen > bp) {
                        best = Some((pen, pt));
                    }
                }
            }
            best
        }
        (PhysicalShape::Obbs(obbs_a), PhysicalShape::Obbs(obbs_b)) => {
            let mut best: Option<(f64, Point3)> = None;
            for oa in obbs_a {
                for ob in obbs_b {
                    if let Some((pen, pt)) = obb_vs_obb(oa, ob, clearance) {
                        if best.is_none_or(|(bp, _)| pen > bp) {
                            best = Some((pen, pt));
                        }
                    }
                }
            }
            best
        }
        (PhysicalShape::Obbs(obbs), PhysicalShape::Aabb(aabb)) => {
            let ob = aabb_to_obb(aabb);
            let mut best: Option<(f64, Point3)> = None;
            for oa in obbs {
                if let Some((pen, pt)) = obb_vs_obb(oa, &ob, clearance) {
                    if best.is_none_or(|(bp, _)| pen > bp) {
                        best = Some((pen, pt));
                    }
                }
            }
            best
        }
        (PhysicalShape::Obbs(obbs), PhysicalShape::Wall { segments, openings }) => {
            obbs_vs_wall(obbs, segments, openings, clearance)
        }
        (PhysicalShape::Obbs(obbs), PhysicalShape::Slab(slab)) => {
            obbs_vs_slab(obbs, slab, clearance)
        }
        (PhysicalShape::Obbs(obbs), PhysicalShape::CapsuleChain { points, radius }) => {
            let mut best: Option<(f64, Point3)> = None;
            for seg in points.windows(2) {
                for obb in obbs {
                    if let Some((pen, pt)) = segment_vs_obb(seg[0], seg[1], *radius, obb, clearance)
                    {
                        if best.is_none_or(|(bp, _)| pen > bp) {
                            best = Some((pen, pt));
                        }
                    }
                }
            }
            best
        }
        (PhysicalShape::Aabb(aabb), PhysicalShape::CapsuleChain { points, radius }) => {
            let obb = aabb_to_obb(aabb);
            let mut best: Option<(f64, Point3)> = None;
            for seg in points.windows(2) {
                if let Some((pen, pt)) = segment_vs_obb(seg[0], seg[1], *radius, &obb, clearance) {
                    if best.is_none_or(|(bp, _)| pen > bp) {
                        best = Some((pen, pt));
                    }
                }
            }
            best
        }
        (
            PhysicalShape::Wall { segments, openings },
            PhysicalShape::CapsuleChain { points, radius },
        ) => capsule_vs_wall(points, *radius, segments, openings, clearance),
        (PhysicalShape::Slab(slab), PhysicalShape::CapsuleChain { points, radius }) => {
            capsule_vs_slab(points, *radius, slab, clearance)
        }
        (PhysicalShape::Aabb(aabb), PhysicalShape::Obbs(obbs)) => {
            let ob = aabb_to_obb(aabb);
            let mut best: Option<(f64, Point3)> = None;
            for oa in obbs {
                if let Some((pen, pt)) = obb_vs_obb(oa, &ob, clearance) {
                    if best.is_none_or(|(bp, _)| pen > bp) {
                        best = Some((pen, pt));
                    }
                }
            }
            best
        }
        (PhysicalShape::Wall { segments, openings }, PhysicalShape::Obbs(obbs)) => {
            obbs_vs_wall(obbs, segments, openings, clearance)
        }
        (PhysicalShape::Slab(slab), PhysicalShape::Obbs(obbs)) => {
            obbs_vs_slab(obbs, slab, clearance)
        }
        (PhysicalShape::Aabb(a), PhysicalShape::Aabb(b)) => {
            obb_vs_obb(&aabb_to_obb(a), &aabb_to_obb(b), clearance)
        }
        _ => None,
    }
}

fn capsule_vs_wall(
    points: &[Point3],
    radius: f64,
    segments: &[WallSegGeom],
    openings: &[WallOpeningRect],
    clearance: f64,
) -> Option<(f64, Point3)> {
    let mut best: Option<(f64, Point3)> = None;
    for seg in points.windows(2) {
        for ws in segments {
            let Some((pen, pt)) = segment_vs_obb(seg[0], seg[1], radius, &ws.obb, clearance) else {
                continue;
            };
            let margin = radius + clearance;
            let across =
                |p: Point3| (p[0] - ws.origin[0]) * ws.n[0] + (p[1] - ws.origin[1]) * ws.n[1];
            if clip_z_range(
                across(seg[0]),
                across(seg[1]),
                ws.y_min - margin,
                ws.y_max + margin,
            )
            .is_some_and(|(lo, hi)| {
                openings.iter().any(|op| {
                    [lo, hi].iter().all(|t| {
                        let p = std::array::from_fn(|i| seg[0][i] + t * (seg[1][i] - seg[0][i]));
                        in_wall_opening(p, margin, margin, ws, op)
                    })
                })
            }) {
                continue;
            }
            if best.is_none_or(|(bp, _)| pen > bp) {
                best = Some((pen, pt));
            }
        }
    }
    best
}

fn obbs_vs_wall(
    obbs: &[Obb3],
    segments: &[WallSegGeom],
    openings: &[WallOpeningRect],
    clearance: f64,
) -> Option<(f64, Point3)> {
    let mut best: Option<(f64, Point3)> = None;
    for oa in obbs {
        for ws in segments {
            let Some((pen, pt)) = obb_vs_obb(oa, &ws.obb, clearance) else {
                continue;
            };
            let extent = |axis| projected_radius(oa, axis) + clearance;
            if openings.iter().any(|op| {
                in_wall_opening(
                    oa.center,
                    extent(ws.obb.axes[0]),
                    extent([0., 0., 1.]),
                    ws,
                    op,
                )
            }) {
                continue;
            }
            if best.is_none_or(|(bp, _)| pen > bp) {
                best = Some((pen, pt));
            }
        }
    }
    best
}

fn projected_radius(obb: &Obb3, axis: Point3) -> f64 {
    obb.axes
        .iter()
        .zip(obb.half)
        .map(|(&u, r)| dot3(u, axis).abs() * r)
        .sum()
}

fn in_wall_opening(
    pt: Point3,
    half_width: f64,
    half_height: f64,
    ws: &WallSegGeom,
    op: &WallOpeningRect,
) -> bool {
    let s = ws.s_start + (pt[0] - ws.origin[0]) * ws.u[0] + (pt[1] - ws.origin[1]) * ws.u[1];
    s - half_width >= op.s0 - EPS
        && s + half_width <= op.s1 + EPS
        && pt[2] - half_height >= op.z0 - EPS
        && pt[2] + half_height <= op.z1 + EPS
}

fn capsule_vs_slab(
    points: &[Point3],
    radius: f64,
    slab: &SlabShape,
    clearance: f64,
) -> Option<(f64, Point3)> {
    let margin = radius + clearance;
    let mut best: Option<(f64, Point3)> = None;
    for seg in points.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let z_lo = a[2].min(b[2]) - margin;
        let z_hi = a[2].max(b[2]) + margin;
        if z_hi < slab.z0 || z_lo > slab.z1 {
            continue;
        }
        // Clip segment in Z to [slab.z0 - margin, slab.z1 + margin]
        let Some((t0, t1)) = clip_z_range(a[2], b[2], slab.z0 - margin, slab.z1 + margin) else {
            continue;
        };
        let mut best_local: Option<(f64, Point3)> = None;
        for step in 0..=8 {
            let t = t0 + (t1 - t0) * (step as f64) / 8.0;
            let p = [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ];
            let p2 = [p[0], p[1]];
            if point_in_slab_solid(p2, slab, |_| margin) {
                let dz_dist = if p[2] < slab.z0 {
                    slab.z0 - p[2]
                } else if p[2] > slab.z1 {
                    p[2] - slab.z1
                } else {
                    0.0
                };
                let pen = margin - dz_dist;
                if pen > 0.0 && best_local.is_none_or(|(bp, _)| pen > bp) {
                    best_local = Some((pen, p));
                }
            }
        }
        if let Some((pen, pt)) = best_local {
            if best.is_none_or(|(bp, _)| pen > bp) {
                best = Some((pen, pt));
            }
        }
    }
    best
}

fn obbs_vs_slab(obbs: &[Obb3], slab: &SlabShape, clearance: f64) -> Option<(f64, Point3)> {
    let slab_aabb = slab_aabb(slab)?;
    let slab_obb = aabb_to_obb(&slab_aabb);
    let mut best: Option<(f64, Point3)> = None;
    for oa in obbs {
        let Some((pen, pt)) = obb_vs_obb(oa, &slab_obb, clearance) else {
            continue;
        };
        // Use the actual section centre of the member, never the midpoint
        // between its box and the centre of a potentially very large slab.
        let pt = [oa.center[0], oa.center[1], pt[2].clamp(slab.z0, slab.z1)];
        if !point_in_slab_solid([pt[0], pt[1]], slab, |n| {
            projected_radius(oa, [n[0], n[1], 0.]) + clearance
        }) {
            continue;
        }
        if best.is_none_or(|(bp, _)| pen > bp) {
            best = Some((pen, pt));
        }
    }
    best
}

fn slab_aabb(slab: &SlabShape) -> Option<Aabb3> {
    let mut pts = slab.outer.iter();
    let first = pts.next()?;
    let mut min_x = first[0];
    let mut max_x = first[0];
    let mut min_y = first[1];
    let mut max_y = first[1];
    for p in pts {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    Some(Aabb3 {
        min: [min_x, min_y, slab.z0],
        max: [max_x, max_y, slab.z1],
    })
}

// A centre line inside a void is insufficient. The section, insulation
// and design clearance must fit between every edge of the opening.
fn point_in_slab_solid(p: Point2, slab: &SlabShape, radius: impl Fn(Point2) -> f64) -> bool {
    let fits = |ring: &[Point2]| {
        ring.iter().zip(ring.iter().cycle().skip(1)).all(|(a, b)| {
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            let l2 = x * x + y * y;
            if l2 <= EPS * EPS {
                return true;
            }
            let t = (((p[0] - a[0]) * x + (p[1] - a[1]) * y) / l2).clamp(0., 1.);
            let (dx, dy) = (p[0] - a[0] - t * x, p[1] - a[1] - t * y);
            let dist = dx.hypot(dy);
            dist > EPS && dist + EPS >= radius([dx / dist, dy / dist])
        })
    };
    bimbo_schema::point_in_ring(p, &slab.outer)
        && !slab
            .holes
            .iter()
            .any(|hole| bimbo_schema::point_in_ring(p, hole) && fits(hole))
        && !slab.cutters.iter().any(|poly| {
            bimbo_schema::point_in_polygon(p, poly)
                && fits(&poly.outer)
                && poly.holes.iter().all(|ring| fits(ring))
        })
}

fn clip_z_range(z_a: f64, z_b: f64, z_min: f64, z_max: f64) -> Option<(f64, f64)> {
    let dz = z_b - z_a;
    if dz.abs() <= 1e-12 {
        if z_a >= z_min && z_a <= z_max {
            return Some((0.0, 1.0));
        }
        return None;
    }
    let t1 = (z_min - z_a) / dz;
    let t2 = (z_max - z_a) / dz;
    let lo = t1.min(t2).max(0.0);
    let hi = t1.max(t2).min(1.0);
    if lo <= hi {
        Some((lo, hi))
    } else {
        None
    }
}

fn aabb_to_obb(aabb: &Aabb3) -> Obb3 {
    Obb3 {
        center: [
            0.5 * (aabb.min[0] + aabb.max[0]),
            0.5 * (aabb.min[1] + aabb.max[1]),
            0.5 * (aabb.min[2] + aabb.max[2]),
        ],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        half: [
            0.5 * (aabb.max[0] - aabb.min[0]),
            0.5 * (aabb.max[1] - aabb.min[1]),
            0.5 * (aabb.max[2] - aabb.min[2]),
        ],
    }
}

fn segment_vs_obb(
    a_world: Point3,
    b_world: Point3,
    radius: f64,
    obb: &Obb3,
    clearance: f64,
) -> Option<(f64, Point3)> {
    let a = world_to_obb_local(a_world, obb);
    let b = world_to_obb_local(b_world, obb);
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for _ in 0..24 {
        let m1 = lo + (hi - lo) / 3.0;
        let m2 = hi - (hi - lo) / 3.0;
        if seg_aabb_dist_sq(a, b, m1, obb.half) <= seg_aabb_dist_sq(a, b, m2, obb.half) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let t = 0.5 * (lo + hi);
    let p_loc = [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ];
    let q_loc = [
        p_loc[0].clamp(-obb.half[0], obb.half[0]),
        p_loc[1].clamp(-obb.half[1], obb.half[1]),
        p_loc[2].clamp(-obb.half[2], obb.half[2]),
    ];
    let dx = p_loc[0] - q_loc[0];
    let dy = p_loc[1] - q_loc[1];
    let dz = p_loc[2] - q_loc[2];
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    let pen = radius + clearance - dist;
    if pen <= 0.0 {
        return None;
    }
    let contact_loc = midpoint3(p_loc, q_loc);
    Some((pen, obb_local_to_world(contact_loc, obb)))
}

fn seg_aabb_dist_sq(a: Point3, b: Point3, t: f64, half: Point3) -> f64 {
    let px = a[0] + (b[0] - a[0]) * t;
    let py = a[1] + (b[1] - a[1]) * t;
    let pz = a[2] + (b[2] - a[2]) * t;
    let dx = px - px.clamp(-half[0], half[0]);
    let dy = py - py.clamp(-half[1], half[1]);
    let dz = pz - pz.clamp(-half[2], half[2]);
    dx * dx + dy * dy + dz * dz
}

fn obb_vs_obb(a: &Obb3, b: &Obb3, clearance: f64) -> Option<(f64, Point3)> {
    let mut r = [[0.0_f64; 3]; 3];
    let mut abs_r = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let dot = dot3(a.axes[i], b.axes[j]);
            r[i][j] = dot;
            abs_r[i][j] = dot.abs() + 1e-9;
        }
    }
    let d_world = [
        b.center[0] - a.center[0],
        b.center[1] - a.center[1],
        b.center[2] - a.center[2],
    ];
    let t = [
        dot3(d_world, a.axes[0]),
        dot3(d_world, a.axes[1]),
        dot3(d_world, a.axes[2]),
    ];

    let mut min_pen = f64::INFINITY;

    // 3 axes of A
    for i in 0..3 {
        let ra = a.half[i] + clearance;
        let rb = b.half[0] * abs_r[i][0] + b.half[1] * abs_r[i][1] + b.half[2] * abs_r[i][2];
        let dist = t[i].abs();
        let pen = ra + rb - dist;
        if pen <= 0.0 {
            return None;
        }
        min_pen = min_pen.min(pen);
    }

    // 3 axes of B
    for j in 0..3 {
        let ra = a.half[0] * abs_r[0][j] + a.half[1] * abs_r[1][j] + a.half[2] * abs_r[2][j];
        let rb = b.half[j] + clearance;
        let dist = (t[0] * r[0][j] + t[1] * r[1][j] + t[2] * r[2][j]).abs();
        let pen = ra + rb - dist;
        if pen <= 0.0 {
            return None;
        }
        min_pen = min_pen.min(pen);
    }

    // 9 cross-product axes
    for i in 0..3 {
        let i1 = (i + 1) % 3;
        let i2 = (i + 2) % 3;
        for j in 0..3 {
            let j1 = (j + 1) % 3;
            let j2 = (j + 2) % 3;
            let axis_len_sq = abs_r[i1][j] * abs_r[i1][j] + abs_r[i2][j] * abs_r[i2][j];
            if axis_len_sq < 1e-8 {
                continue;
            }
            let axis_len = axis_len_sq.sqrt();
            let ra = a.half[i1] * abs_r[i2][j] + a.half[i2] * abs_r[i1][j];
            let rb = b.half[j1] * abs_r[i][j2] + b.half[j2] * abs_r[i][j1];
            let dist = (t[i2] * r[i1][j] - t[i1] * r[i2][j]).abs();
            let pen = (ra + rb - dist) / axis_len + clearance;
            if pen <= 0.0 {
                return None;
            }
            min_pen = min_pen.min(pen);
        }
    }

    Some((min_pen, midpoint3(a.center, b.center)))
}

fn closest_pt_segment_segment(
    p1: Point3,
    q1: Point3,
    p2: Point3,
    q2: Point3,
) -> (f64, Point3, Point3) {
    let d1 = sub3(q1, p1);
    let d2 = sub3(q2, p2);
    let r = sub3(p1, p2);
    let a = dot3(d1, d1);
    let e = dot3(d2, d2);
    let f = dot3(d2, r);

    let (s, t) = if a <= 1e-12 && e <= 1e-12 {
        (0.0, 0.0)
    } else if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot3(d1, r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot3(d1, d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };

    let c1 = [p1[0] + d1[0] * s, p1[1] + d1[1] * s, p1[2] + d1[2] * s];
    let c2 = [p2[0] + d2[0] * t, p2[1] + d2[1] * t, p2[2] + d2[2] * t];
    let d = sub3(c1, c2);
    let dist = dot3(d, d).sqrt();
    (dist, c1, c2)
}

fn storey_placement_for(index: &ModelIndex<'_>, entity_id: &str) -> Placement2 {
    if let Some(storey_id) = index.storey_of(entity_id) {
        return index
            .world_placement_of_storey(storey_id)
            .unwrap_or_default();
    }
    if let Some(section_id) = index.section_of(entity_id) {
        return index.world_placement_of_frame(section_id);
    }
    if let Some(bldg_id) = index.building_of(entity_id) {
        return index.world_placement_of_frame(bldg_id);
    }
    Placement2::default()
}

fn assembly_thickness(index: &ModelIndex<'_>, type_id: &str) -> f64 {
    match index.get(type_id) {
        Some(Entity::AssemblyType(asm)) => asm.total_thickness(),
        _ => 0.2,
    }
}

fn world_to_obb_local(p: Point3, obb: &Obb3) -> Point3 {
    let d = sub3(p, obb.center);
    [
        dot3(d, obb.axes[0]),
        dot3(d, obb.axes[1]),
        dot3(d, obb.axes[2]),
    ]
}

fn obb_local_to_world(p: Point3, obb: &Obb3) -> Point3 {
    [
        obb.center[0] + obb.axes[0][0] * p[0] + obb.axes[1][0] * p[1] + obb.axes[2][0] * p[2],
        obb.center[1] + obb.axes[0][1] * p[0] + obb.axes[1][1] * p[1] + obb.axes[2][1] * p[2],
        obb.center[2] + obb.axes[0][2] * p[0] + obb.axes[1][2] * p[1] + obb.axes[2][2] * p[2],
    ]
}

fn union_aabb(a: &Aabb3, b: &Aabb3) -> Aabb3 {
    Aabb3 {
        min: [
            a.min[0].min(b.min[0]),
            a.min[1].min(b.min[1]),
            a.min[2].min(b.min[2]),
        ],
        max: [
            a.max[0].max(b.max[0]),
            a.max[1].max(b.max[1]),
            a.max[2].max(b.max[2]),
        ],
    }
}

fn expand_aabb(a: &Aabb3, pad: f64) -> Aabb3 {
    Aabb3 {
        min: [a.min[0] - pad, a.min[1] - pad, a.min[2] - pad],
        max: [a.max[0] + pad, a.max[1] + pad, a.max[2] + pad],
    }
}

fn transform_point2(p: Point2, pl: &Placement2) -> Point2 {
    let (s, c) = pl.rotation_z.sin_cos();
    [
        pl.position[0] + p[0] * c - p[1] * s,
        pl.position[1] + p[0] * s + p[1] * c,
    ]
}

fn transform_point3(p: Point3, pl: &Placement2) -> Point3 {
    let (s, c) = pl.rotation_z.sin_cos();
    [
        pl.position[0] + p[0] * c - p[1] * s,
        pl.position[1] + p[0] * s + p[1] * c,
        pl.position[2] + p[2],
    ]
}

fn quat_rotate(q: [f64; 4], v: Point3) -> Point3 {
    let [qx, qy, qz, qw] = q;
    let tx = 2.0 * (qy * v[2] - qz * v[1]);
    let ty = 2.0 * (qz * v[0] - qx * v[2]);
    let tz = 2.0 * (qx * v[1] - qy * v[0]);
    [
        v[0] + qw * tx + (qy * tz - qz * ty),
        v[1] + qw * ty + (qz * tx - qx * tz),
        v[2] + qw * tz + (qx * ty - qy * tx),
    ]
}

fn sub3(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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

fn normalize3(v: Point3) -> Point3 {
    let len = dot3(v, v).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn midpoint3(a: Point3, b: Point3) -> Point3 {
    [
        0.5 * (a[0] + b[0]),
        0.5 * (a[1] + b[1]),
        0.5 * (a[2] + b[2]),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use bimbo_schema::{
        AssemblyTypeEntity, AssemblyUsage, BuildingEntity, BuildingKind, ColumnEntity, EntityMeta,
        JoinPolicy, LayerRole, MaterialCategory, MaterialEntity, MaterialLayer, OpeningKind,
        OpeningOperation, OpeningTypeEntity, ProfileTypeEntity, ProfileUsage, Region2, SlabEntity,
        SlabKind, StairConstruction, StairTypeEntity, StoreyEntity, StoreyKind, VerticalSpan,
        WallAlignment,
    };
    use std::sync::Arc;

    #[test]
    fn detects_column_door_stair_slab_and_column_column_clashes() {
        let mut model = BimboModel::empty_site("site:1", "Site");
        let entities = vec![
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
                name: "C".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#CCCCCC".into(),
                opacity: 1.0,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "W".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:s".into(),
                name: "S".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Slab,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:col".into(),
                name: "Col400".into(),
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
            Entity::OpeningType(OpeningTypeEntity {
                id: "ot:d".into(),
                name: "D".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                default_width: 1.0,
                default_height: 2.1,
                default_sill: 0.0,
                operation: OpeningOperation::SingleSwing,
                frame_material_id: None,
                panel_material_id: None,
                family_type_id: None,
                fire_rating: None,
                u_value_wm2k: None,
                acoustic_rw_db: None,
            }),
            Entity::StairType(StairTypeEntity {
                id: "st:t".into(),
                name: "St".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.28,
                max_riser: 0.18,
                waist_thickness: 0.2,
                material_id: "mat:c".into(),
                default_railing_profile_id: None,
            }),
            Entity::Building(BuildingEntity {
                id: "b:1".into(),
                name: "B".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "L1".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "W1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [10.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Opening(OpeningEntity {
                id: "open:door".into(),
                name: "Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: Some("ot:d".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.0,
                    width: 1.0,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            }),
            // Column blocking door + duplicated column
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "Col 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:col".into(),
                base: [2.5, 0.0],
                top_delta: Some([0.0, 0.0]),
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
            Entity::Column(ColumnEntity {
                id: "col:2".into(),
                name: "Col 2".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:col".into(),
                base: [2.55, 0.0],
                top_delta: Some([0.0, 0.0]),
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
            // Stair intersected mid-flight by slab
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "Stair 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "st:t".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([4.0, 5.0], [9.0, 5.0]),
                    width: 1.2,
                    riser_count: 16,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
            }),
            Entity::Slab(SlabEntity {
                id: "slab:mid".into(),
                name: "Mid Slab".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:s".into(),
                kind: SlabKind::Floor,
                geometry: Region2::polygon(
                    vec![[5.0, 4.0], [8.0, 4.0], [8.0, 6.0], [5.0, 6.0]],
                    Vec::new(),
                ),
                elevation_offset: 1.6,
                slope: None,
                structural: true,
            }),
        ];
        for e in entities {
            model.entities.insert(e.id().to_owned(), Arc::new(e));
        }

        let clashes = detect_clashes(&model, 0.0);
        assert!(clashes
            .iter()
            .any(|c| c.kind == ClashKind::StructuralStructural
                && c.entity_a == "col:1"
                && c.entity_b == "col:2"));
        assert!(clashes
            .iter()
            .any(|c| c.kind == ClashKind::StructuralArchitectural
                && ((c.entity_a == "col:1" && c.entity_b == "open:door")
                    || (c.entity_a == "open:door" && c.entity_b == "col:1"))));
        assert!(clashes
            .iter()
            .any(|c| c.kind == ClashKind::ArchitecturalArchitectural
                && ((c.entity_a == "slab:mid" && c.entity_b == "stair:1")
                    || (c.entity_a == "stair:1" && c.entity_b == "slab:mid"))));
    }
}
