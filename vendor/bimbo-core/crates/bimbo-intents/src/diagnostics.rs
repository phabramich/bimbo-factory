use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bimbo_schema::{
    point_in_ring, point_strictly_in_ring, segments_properly_intersect, Aabb2, Aabb3, BimboModel,
    ConnectorSpecs, Entity, EntityId, EntityType, MassEntity, MassForm, MassOperation, MemberRole,
    MepDomain, MepNodeKind, MepSegmentKind, MepSystemSpecs, ModelIndex, OpeningPlacement,
    Placement2, Point2, Point3, Polygon2, Profile2, RampPart, SpaceEntity, StairPart, EPS,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const OPENING_NEAR_EDGE_THRESHOLD: f64 = 0.05;
const BLONDEL_MIN_M: f64 = 0.58;
const BLONDEL_MAX_M: f64 = 0.66;
const DEFAULT_MAX_RAMP_SLOPE: f64 = 0.125;
const CLASH_TOL: f64 = 1e-3;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub entity_ids: Vec<EntityId>,
    pub message: String,
}

impl Diagnostic {
    fn new(
        severity: DiagnosticSeverity,
        code: impl Into<String>,
        entity_ids: Vec<EntityId>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code: code.into(),
            entity_ids,
            message: message.into(),
        }
    }
}

/// Runs soft, advisory diagnostics on a `BimboModel`.
/// Never blocks commits; returns diagnostics in deterministic sorted order.
pub fn check_model(model: &BimboModel) -> Vec<Diagnostic> {
    let index = ModelIndex::build(model);
    let mut diagnostics = Vec::new();

    for entity in index.entities_of_type(EntityType::Wall) {
        if let Entity::Wall(wall) = entity {
            if wall.base_offset < -EPS {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Info,
                    "WALL_BELOW_STOREY",
                    vec![wall.id.clone()],
                    format!(
                        "wall baseOffset ({:.2} m) extends below storey elevation",
                        wall.base_offset
                    ),
                ));
            }
            if let (Some(Entity::Storey(storey)), Some(wall_h)) = (
                wall.parent.as_deref().and_then(|pid| index.get(pid)),
                index.resolve_entity_height(entity),
            ) {
                let wall_top = wall.base_offset + wall_h;
                if wall_top > storey.height + EPS {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "WALL_EXCEEDS_STOREY_HEIGHT",
                        vec![wall.id.clone(), storey.id.clone()],
                        format!(
                            "wall top ({wall_top:.2} m) exceeds storey height ({:.2} m)",
                            storey.height
                        ),
                    ));
                }
            }
        }
    }

    for entity in index.entities_of_type(EntityType::Space) {
        if let Entity::Space(space) = entity {
            if let Some(Entity::Storey(storey)) =
                space.parent.as_deref().and_then(|pid| index.get(pid))
            {
                let space_top = space.base_offset + space.height;
                if space_top > storey.height + EPS {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "SPACE_EXCEEDS_STOREY_HEIGHT",
                        vec![space.id.clone(), storey.id.clone()],
                        format!(
                            "space top ({space_top:.2} m) exceeds storey height ({:.2} m)",
                            storey.height
                        ),
                    ));
                }
            }
        }
    }

    for entity in index.entities_of_type(EntityType::Opening) {
        if let Entity::Opening(opening) = entity {
            if let OpeningPlacement::Wall {
                offset_along_axis,
                width,
                ..
            } = opening.placement
            {
                if let Some(Entity::Wall(wall)) =
                    opening.parent.as_deref().and_then(|pid| index.get(pid))
                {
                    let start_gap = offset_along_axis;
                    let end_gap = wall.length() - (offset_along_axis + width);
                    let near_start = start_gap > EPS && start_gap < OPENING_NEAR_EDGE_THRESHOLD;
                    let near_end = end_gap > EPS && end_gap < OPENING_NEAR_EDGE_THRESHOLD;
                    if near_start || near_end {
                        let min_gap = match (near_start, near_end) {
                            (true, true) => start_gap.min(end_gap),
                            (true, false) => start_gap,
                            (false, true) => end_gap,
                            (false, false) => 0.0,
                        };
                        diagnostics.push(Diagnostic::new(
                            DiagnosticSeverity::Info,
                            "OPENING_NEAR_WALL_EDGE",
                            vec![opening.id.clone(), wall.id.clone()],
                            format!(
                                "opening is within {min_gap:.3} m (< {OPENING_NEAR_EDGE_THRESHOLD:.2} m) of wall end"
                            ),
                        ));
                    }
                }
            }
        }
    }

    for entity in index.entities_of_type(EntityType::Storey) {
        if let Entity::Storey(storey) = entity {
            let children = index.children_of(&storey.id);
            if children.is_empty() {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Info,
                    "EMPTY_STOREY",
                    vec![storey.id.clone()],
                    format!("storey '{}' has no child entities", storey.name),
                ));
                continue;
            }

            let spaces: Vec<&SpaceEntity> = children
                .iter()
                .filter_map(|child| match child {
                    Entity::Space(s) => Some(s),
                    _ => None,
                })
                .collect();

            check_storey_spaces(&index, &storey.name, &spaces, &mut diagnostics);
        }
    }

    for entity in index.entities_of_type(EntityType::Material) {
        if let Entity::Material(mat) = entity {
            if index.types_using_material(&mat.id).is_empty() {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Info,
                    "UNUSED_MATERIAL",
                    vec![mat.id.clone()],
                    format!(
                        "material '{}' is not referenced by any catalog type",
                        mat.name
                    ),
                ));
            }
        }
    }

    for ty in [
        EntityType::AssemblyType,
        EntityType::ProfileType,
        EntityType::OpeningType,
        EntityType::CurtainWallType,
        EntityType::StairType,
        EntityType::FamilyType,
    ] {
        for entity in index.entities_of_type(ty) {
            if index.instances_of_type_id(entity.id()).is_empty() {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Info,
                    "UNUSED_TYPE",
                    vec![entity.id().to_owned()],
                    format!(
                        "catalog type '{}' ({ty:?}) is not used by any instance",
                        entity.name()
                    ),
                ));
            }
        }
    }

    // T1: Stair Blondel & StairType bounds
    for entity in index.entities_of_type(EntityType::Stair) {
        let Entity::Stair(stair) = entity else {
            continue;
        };
        let stair_type = match index.get(&stair.type_id) {
            Some(Entity::StairType(st)) => Some(st),
            _ => None,
        };
        for (idx, part) in stair.parts.iter().enumerate() {
            let StairPart::Flight {
                path,
                riser_count,
                start_z,
                end_z,
                ..
            } = part
            else {
                continue;
            };
            if *riser_count == 0 {
                continue;
            }
            let rise = (*end_z - *start_z) / f64::from(*riser_count);
            let tread_count = (*riser_count).saturating_sub(1).max(1);
            let tread = path.length() / f64::from(tread_count);
            let blondel = 2.0 * rise + tread;

            if !(BLONDEL_MIN_M..=BLONDEL_MAX_M).contains(&blondel) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "STAIR_BLONDEL_OUT_OF_RANGE",
                    vec![stair.id.clone()],
                    format!(
                        "stair '{}' flight #{idx} Blondel 2R+T = {blondel:.3} m outside [{BLONDEL_MIN_M:.2}, {BLONDEL_MAX_M:.2}] m",
                        stair.name
                    ),
                ));
            }

            if let Some(st) = stair_type {
                if rise > st.max_riser + EPS {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "STAIR_RISER_EXCEEDS_TYPE",
                        vec![stair.id.clone(), st.id.clone()],
                        format!(
                            "stair '{}' flight #{idx} riser {rise:.3} m exceeds type maxRiser {:.3} m",
                            stair.name, st.max_riser
                        ),
                    ));
                }
                if tread + EPS < st.min_tread {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "STAIR_TREAD_BELOW_TYPE",
                        vec![stair.id.clone(), st.id.clone()],
                        format!(
                            "stair '{}' flight #{idx} tread {tread:.3} m is below type minTread {:.3} m",
                            stair.name, st.min_tread
                        ),
                    ));
                }
            }
        }
    }

    // T1: Ramp slope check
    for entity in index.entities_of_type(EntityType::Ramp) {
        let Entity::Ramp(ramp) = entity else {
            continue;
        };
        let limit = ramp.max_allowed_slope.unwrap_or(DEFAULT_MAX_RAMP_SLOPE);
        for (idx, part) in ramp.parts.iter().enumerate() {
            let RampPart::Run {
                path,
                start_z,
                end_z,
                ..
            } = part
            else {
                continue;
            };
            let len = path.length();
            if len <= EPS {
                continue;
            }
            let slope = (*end_z - *start_z).abs() / len;
            if slope > limit + EPS {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "RAMP_EXCEEDS_MAX_SLOPE",
                    vec![ramp.id.clone()],
                    format!(
                        "ramp '{}' run #{idx} slope {slope:.3} exceeds maxAllowedSlope {limit:.3}",
                        ramp.name
                    ),
                ));
            }
        }
    }

    // T1: Column vs Wall clashes
    let columns = index.entities_of_type(EntityType::Column);
    let walls = index.entities_of_type(EntityType::Wall);
    for &col_ent in columns {
        let Entity::Column(col) = col_ent else {
            continue;
        };
        let Some(col_box) = index.world_aabb(&col.id) else {
            continue;
        };
        let Some(col_poly) = column_world_polygon(&index, col) else {
            continue;
        };
        for &wall_ent in walls {
            let Entity::Wall(wall) = wall_ent else {
                continue;
            };
            let Some(wall_box) = index.world_aabb(&wall.id) else {
                continue;
            };
            if !aabb3_strictly_overlaps(&col_box, &wall_box, CLASH_TOL) {
                continue;
            }
            if let Some(wall_poly) = wall_world_polygon(&index, wall) {
                if polygons_overlap(&col_poly, &wall_poly) {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "COLUMN_WALL_CLASH",
                        vec![col.id.clone(), wall.id.clone()],
                        format!("column '{}' clashes with wall '{}'", col.name, wall.name),
                    ));
                }
            }
        }
    }

    // T1: Beam/Girder/Lintel vs Opening clashes
    let openings = index.entities_of_type(EntityType::Opening);
    for &mem_ent in index.entities_of_type(EntityType::Member) {
        let Entity::Member(mem) = mem_ent else {
            continue;
        };
        if !matches!(
            mem.role,
            MemberRole::Beam | MemberRole::Girder | MemberRole::Joist | MemberRole::Lintel
        ) {
            continue;
        }
        let Some(mem_box) = index.world_aabb(&mem.id) else {
            continue;
        };
        for &open_ent in openings {
            let Some(open_box) = index.world_aabb(open_ent.id()) else {
                continue;
            };
            if aabb3_strictly_overlaps(&mem_box, &open_box, CLASH_TOL) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "BEAM_OPENING_CLASH",
                    vec![mem.id.clone(), open_ent.id().to_owned()],
                    format!(
                        "member '{}' clashes with opening '{}'",
                        mem.name,
                        open_ent.name()
                    ),
                ));
            }
        }
    }

    check_door_swings(&index, &mut diagnostics);
    // T2: FamilyInstance 3D overlap warning (same category on same storey)
    let instances = index.entities_of_type(EntityType::FamilyInstance);
    for i in 0..instances.len() {
        let Entity::FamilyInstance(fi_a) = instances[i] else {
            continue;
        };
        let Some(Entity::FamilyType(ft_a)) = index.get(&fi_a.type_id) else {
            continue;
        };
        let Some(box_a) = index.world_aabb(&fi_a.id) else {
            continue;
        };
        let storey_a = index.storey_of(&fi_a.id);

        for &inst_b in instances.iter().skip(i + 1) {
            let Entity::FamilyInstance(fi_b) = inst_b else {
                continue;
            };
            if index.storey_of(&fi_b.id) != storey_a {
                continue;
            }
            let Some(Entity::FamilyType(ft_b)) = index.get(&fi_b.type_id) else {
                continue;
            };
            if ft_a.category != ft_b.category {
                continue;
            }
            let Some(box_b) = index.world_aabb(&fi_b.id) else {
                continue;
            };
            if aabb3_strictly_overlaps(&box_a, &box_b, CLASH_TOL) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "INSTANCE_OVERLAP",
                    vec![fi_a.id.clone(), fi_b.id.clone()],
                    format!(
                        "family instances '{}' and '{}' ({:?}) overlap in 3D",
                        fi_a.name, fi_b.name, ft_a.category
                    ),
                ));
            }
        }
    }

    // T3: MEP system connectivity, open free ends, gravity slope, port mismatch, breaker overload, carrier fill
    const DEFAULT_CARRIER_MAX_FILL: f64 = 0.40;
    const PORT_MISMATCH_TOL_M: f64 = 0.01;
    const MIN_HORIZ_FOR_SLOPE_M: f64 = 0.05;

    for sys_ent in index.entities_of_type(EntityType::MepSystem) {
        let Entity::MepSystem(sys) = sys_ent else {
            continue;
        };
        let nodes = index.nodes_of_system(&sys.id);
        let segments = index.segments_of_system(&sys.id);
        let sys_frame = index.mep_system_frame(&sys.id);

        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for n in &nodes {
            adj.insert(n.id(), Vec::new());
        }
        for seg_ent in &segments {
            if let Entity::MepSegment(seg) = seg_ent {
                if adj.contains_key(seg.start_node_id.as_str())
                    && adj.contains_key(seg.end_node_id.as_str())
                {
                    if let Some(l) = adj.get_mut(seg.start_node_id.as_str()) {
                        l.push(seg.end_node_id.as_str());
                    }
                    if let Some(l) = adj.get_mut(seg.end_node_id.as_str()) {
                        l.push(seg.start_node_id.as_str());
                    }
                }
            }
        }

        // Connected components & BFS from sourceInstanceId
        let mut comp_count = 0usize;
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        for n in &nodes {
            if !visited.insert(n.id()) {
                continue;
            }
            comp_count += 1;
            let mut q = VecDeque::new();
            q.push_back(n.id());
            while let Some(cur) = q.pop_front() {
                if let Some(nbrs) = adj.get(cur) {
                    for &nxt in nbrs {
                        if visited.insert(nxt) {
                            q.push_back(nxt);
                        }
                    }
                }
            }
        }
        let unreachable_from_source = sys.source_instance_id.as_deref().is_some_and(|src| {
            let roots: Vec<&str> = nodes
                .iter()
                .filter_map(|n| match n {
                    Entity::MepNode(mn)
                        if mn.port_ref.as_ref().is_some_and(|p| p.instance_id == src) =>
                    {
                        Some(mn.id.as_str())
                    }
                    _ => None,
                })
                .collect();
            if roots.is_empty() {
                return !nodes.is_empty();
            }
            let mut reach: BTreeSet<&str> = BTreeSet::new();
            let mut q = VecDeque::new();
            for r in roots {
                if reach.insert(r) {
                    q.push_back(r);
                }
            }
            while let Some(cur) = q.pop_front() {
                if let Some(nbrs) = adj.get(cur) {
                    for &nxt in nbrs {
                        if reach.insert(nxt) {
                            q.push_back(nxt);
                        }
                    }
                }
            }
            reach.len() < nodes.len()
        });

        if comp_count > 1 || unreachable_from_source {
            diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "MEP_DISCONNECTED_SUBGRAPH",
                vec![sys.id.clone()],
                format!(
                    "MEP system '{}' has disconnected subgraphs ({comp_count} component(s))",
                    sys.name
                ),
            ));
        }

        // Open free ends & port position mismatch & electrical load accumulation
        let mut total_load_va = 0.0_f64;
        let mut port_nodes: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
        for n_ent in &nodes {
            let Entity::MepNode(node) = n_ent else {
                continue;
            };
            let deg = index.incident_segments(&node.id).len();
            if deg <= 1 && node.kind != MepNodeKind::Cap && node.port_ref.is_none() {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "MEP_OPEN_FREE_END",
                    vec![node.id.clone(), sys.id.clone()],
                    format!("MEP node '{}' is an uncapped open end", node.name),
                ));
            }
            if let Some(pr) = &node.port_ref {
                if let Some((conn_wpos, _)) =
                    index.world_connector_of_instance(&pr.instance_id, &pr.connector_id)
                {
                    let node_wpos = transform_point3_local(node.position, &sys_frame);
                    let dx = node_wpos[0] - conn_wpos[0];
                    let dy = node_wpos[1] - conn_wpos[1];
                    let dz = node_wpos[2] - conn_wpos[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    if dist > PORT_MISMATCH_TOL_M {
                        diagnostics.push(Diagnostic::new(
                            DiagnosticSeverity::Warning,
                            "PORT_POSITION_MISMATCH",
                            vec![node.id.clone(), pr.instance_id.clone()],
                            format!(
                                "MEP node '{}' is {dist:.3} m from connector '{}:{}'",
                                node.name, pr.instance_id, pr.connector_id
                            ),
                        ));
                    }
                }
                let bindings = port_nodes
                    .entry((&pr.instance_id, &pr.connector_id))
                    .or_default();
                bindings.push(&node.id);
                if bindings.len() > 1 {
                    continue;
                }
                if let Some(Entity::FamilyInstance(fi)) = index.get(&pr.instance_id) {
                    if let Some(Entity::FamilyType(ft)) = index.get(&fi.type_id) {
                        if let Some(conn) = ft.connectors.iter().find(|c| c.id == pr.connector_id) {
                            if let Some(ConnectorSpecs::Electrical { load_va, .. }) =
                                conn.rated_specs
                            {
                                total_load_va += load_va;
                            }
                        }
                    }
                }
            }
        }

        for ((instance, connector), bindings) in port_nodes {
            if bindings.len() > 1 {
                let mut ids: Vec<_> = bindings.iter().copied().map(str::to_owned).collect();
                ids.extend([instance.to_owned(), sys.id.clone()]);
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "MEP_DUPLICATE_PORT_BINDING",
                    ids,
                    format!(
                        "{} nodes in '{}' refer to connector '{instance}:{connector}'. Review the connections.",
                        bindings.len(), sys.name
                    ),
                ));
            }
        }

        if let Some(MepSystemSpecs::Electrical {
            voltage_v,
            phases,
            breaker_amps: Some(amps),
            ..
        }) = &sys.specs
        {
            let factor = if *phases >= 3 { 3.0_f64.sqrt() } else { 1.0 };
            let cap_va = factor * voltage_v * amps;
            if total_load_va > cap_va + EPS {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "CIRCUIT_BREAKER_OVERLOAD",
                    vec![sys.id.clone()],
                    format!(
                        "electrical system '{}' load {total_load_va:.1} VA exceeds breaker capacity {cap_va:.1} VA",
                        sys.name
                    ),
                ));
            }
        }

        // Gravity slope check
        let min_slope = match (&sys.domain, &sys.specs) {
            (
                _,
                Some(MepSystemSpecs::Fluid {
                    min_slope: Some(s), ..
                }),
            ) => Some(*s),
            (MepDomain::Sewage | MepDomain::StormDrain, _) => None,
            _ => None,
        };
        if let Some(req_slope) = min_slope {
            for seg_ent in &segments {
                let Entity::MepSegment(seg) = seg_ent else {
                    continue;
                };
                let (Some(Entity::MepNode(sn)), Some(Entity::MepNode(en))) =
                    (index.get(&seg.start_node_id), index.get(&seg.end_node_id))
                else {
                    continue;
                };
                let horiz =
                    (en.position[0] - sn.position[0]).hypot(en.position[1] - sn.position[1]);
                if horiz <= MIN_HORIZ_FOR_SLOPE_M {
                    continue;
                }
                let actual_slope = (en.position[2] - sn.position[2]).abs() / horiz;
                if actual_slope + 1e-6 < req_slope {
                    diagnostics.push(Diagnostic::new(
                        DiagnosticSeverity::Warning,
                        "MEP_INSUFFICIENT_SLOPE",
                        vec![seg.id.clone(), sys.id.clone()],
                        format!(
                            "gravity segment '{}' slope {actual_slope:.4} is below minSlope {req_slope:.4}",
                            seg.name
                        ),
                    ));
                }
            }
        }
    }

    // Carrier fill check
    for seg_ent in index.entities_of_type(EntityType::MepSegment) {
        let Entity::MepSegment(carrier) = seg_ent else {
            continue;
        };
        if !matches!(
            carrier.kind,
            MepSegmentKind::CableTray | MepSegmentKind::Conduit
        ) {
            continue;
        }
        let cables = index.cables_in_carrier(&carrier.id);
        if cables.is_empty() {
            continue;
        }
        let carrier_area = profile_cross_area(&index, &carrier.type_id);
        if carrier_area <= EPS {
            continue;
        }
        let cables_area: f64 = cables
            .iter()
            .filter_map(|c| match c {
                Entity::MepSegment(cs) => Some(profile_cross_area(&index, &cs.type_id)),
                _ => None,
            })
            .sum();
        let fill_ratio = cables_area / carrier_area;
        if fill_ratio > DEFAULT_CARRIER_MAX_FILL + EPS {
            diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "CARRIER_OVERFILLED",
                vec![carrier.id.clone()],
                format!(
                    "carrier '{}' fill ratio {:.1}% exceeds {:.0}%",
                    carrier.name,
                    fill_ratio * 100.0,
                    DEFAULT_CARRIER_MAX_FILL * 100.0
                ),
            ));
        }
    }

    // T4: Mass overlap (solid vs solid)
    let masses = index.entities_of_type(EntityType::Mass);
    for i in 0..masses.len() {
        let Entity::Mass(ma) = masses[i] else {
            continue;
        };
        if ma.operation != MassOperation::Solid {
            continue;
        }
        let Some(box_a) = index.world_aabb(&ma.id) else {
            continue;
        };
        for &mb_ent in masses.iter().skip(i + 1) {
            let Entity::Mass(mb) = mb_ent else {
                continue;
            };
            if mb.operation != MassOperation::Solid {
                continue;
            }
            let Some(box_b) = index.world_aabb(&mb.id) else {
                continue;
            };
            if !aabb3_strictly_overlaps(&box_a, &box_b, CLASH_TOL) {
                continue;
            }
            let overlap_xy = match (
                mass_world_polygon(&index, ma),
                mass_world_polygon(&index, mb),
            ) {
                (Some(pa), Some(pb)) => polygons_overlap(&pa, &pb),
                _ => true,
            };
            if overlap_xy {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "MASS_OVERLAP",
                    vec![ma.id.clone(), mb.id.clone()],
                    format!("solid masses '{}' and '{}' overlap", ma.name, mb.name),
                ));
            }
        }
    }

    // T4: Reinforcement outside host bounding box
    const REBAR_HOST_TOL_M: f64 = 0.01;
    for rebar_ent in index.entities_of_type(EntityType::Reinforcement) {
        let Entity::Reinforcement(rebar) = rebar_ent else {
            continue;
        };
        let Some(host_id) = rebar.parent.as_deref() else {
            continue;
        };
        let (Some(rebar_box), Some(host_box)) =
            (index.world_aabb(&rebar.id), index.world_aabb(host_id))
        else {
            continue;
        };
        let out = rebar_box.min[0] < host_box.min[0] - REBAR_HOST_TOL_M
            || rebar_box.max[0] > host_box.max[0] + REBAR_HOST_TOL_M
            || rebar_box.min[1] < host_box.min[1] - REBAR_HOST_TOL_M
            || rebar_box.max[1] > host_box.max[1] + REBAR_HOST_TOL_M
            || rebar_box.min[2] < host_box.min[2] - REBAR_HOST_TOL_M
            || rebar_box.max[2] > host_box.max[2] + REBAR_HOST_TOL_M;
        if out {
            diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "REBAR_OUTSIDE_HOST_BBOX",
                vec![rebar.id.clone(), host_id.to_owned()],
                format!(
                    "reinforcement '{}' extends outside host '{host_id}' bounding box",
                    rebar.name
                ),
            ));
        }
    }

    // T4: Terrain excavation outside terrain boundary
    for terr_ent in index.entities_of_type(EntityType::Terrain) {
        let Entity::Terrain(terr) = terr_ent else {
            continue;
        };
        let boundary = terr.surface.boundary.to_polygon(0.05);
        for (idx, exc) in terr.excavations.iter().enumerate() {
            let exc_poly = exc.geometry.to_polygon(0.05);
            if exc_poly
                .outer
                .iter()
                .any(|&p| !point_in_ring(p, &boundary.outer))
            {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "EXCAVATION_OUTSIDE_TERRAIN",
                    vec![terr.id.clone()],
                    format!(
                        "terrain '{}' excavation #{idx} extends outside boundary",
                        terr.name
                    ),
                ));
            }
        }
    }

    diagnostics.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.entity_ids.cmp(&b.entity_ids))
            .then_with(|| a.message.cmp(&b.message))
    });

    diagnostics
}

fn aabb3_strictly_overlaps(a: &Aabb3, b: &Aabb3, tol: f64) -> bool {
    (a.min[0] + tol < b.max[0] && b.min[0] + tol < a.max[0])
        && (a.min[1] + tol < b.max[1] && b.min[1] + tol < a.max[1])
        && (a.min[2] + tol < b.max[2] && b.min[2] + tol < a.max[2])
}

fn column_world_polygon(
    index: &ModelIndex<'_>,
    col: &bimbo_schema::ColumnEntity,
) -> Option<Polygon2> {
    let Entity::ProfileType(pt) = index.get(&col.type_id)? else {
        return None;
    };
    let storey_id = index.storey_of(&col.id)?;
    let wp = index.world_placement_of_storey(storey_id)?;
    let (sin_c, cos_c) = col.rotation_z.sin_cos();
    let local_poly = pt.profile.to_polygon(12);
    let transform = |p: Point2| -> Point2 {
        let rx = p[0] * cos_c - p[1] * sin_c + col.base[0];
        let ry = p[0] * sin_c + p[1] * cos_c + col.base[1];
        bimbo_schema::transform_point2([rx, ry], &wp)
    };
    Some(Polygon2 {
        outer: local_poly.outer.into_iter().map(transform).collect(),
        holes: Vec::new(),
    })
}

fn wall_world_polygon(index: &ModelIndex<'_>, wall: &bimbo_schema::WallEntity) -> Option<Polygon2> {
    let Entity::AssemblyType(at) = index.get(&wall.type_id)? else {
        return None;
    };
    let storey_id = index.storey_of(&wall.id)?;
    let wp = index.world_placement_of_storey(storey_id)?;
    let ring = wall.footprint_ring(at.total_thickness(), 0.05);
    Some(Polygon2 {
        outer: ring
            .into_iter()
            .map(|p| bimbo_schema::transform_point2(p, &wp))
            .collect(),
        holes: Vec::new(),
    })
}

fn point_strictly_in_polygon(p: Point2, poly: &Polygon2) -> bool {
    if !point_strictly_in_ring(p, &poly.outer, EPS) {
        return false;
    }
    for hole in &poly.holes {
        if point_in_ring(p, hole) {
            return false;
        }
    }
    true
}

fn rings_properly_intersect(a: &[Point2], b: &[Point2]) -> bool {
    let na = a.len();
    let nb = b.len();
    for i in 0..na {
        let a1 = a[i];
        let a2 = a[(i + 1) % na];
        for j in 0..nb {
            let b1 = b[j];
            let b2 = b[(j + 1) % nb];
            if segments_properly_intersect(a1, a2, b1, b2, EPS) {
                return true;
            }
        }
    }
    false
}

fn polygons_overlap(a: &Polygon2, b: &Polygon2) -> bool {
    let Some(aabb_a) = Aabb2::from_points(a.outer.iter().copied()) else {
        return false;
    };
    let Some(aabb_b) = Aabb2::from_points(b.outer.iter().copied()) else {
        return false;
    };
    if !aabb_a.intersects(&aabb_b) {
        return false;
    }

    if a.outer.iter().any(|&p| point_strictly_in_polygon(p, b)) {
        return true;
    }
    if b.outer.iter().any(|&p| point_strictly_in_polygon(p, a)) {
        return true;
    }
    if rings_properly_intersect(&a.outer, &b.outer) {
        return true;
    }

    let n = a.outer.len();
    if n >= 3 {
        let sum = a
            .outer
            .iter()
            .fold([0.0, 0.0], |acc, p| [acc[0] + p[0], acc[1] + p[1]]);
        let centroid = [sum[0] / n as f64, sum[1] / n as f64];
        if point_strictly_in_polygon(centroid, a) && point_strictly_in_polygon(centroid, b) {
            return true;
        }
    }

    false
}

fn check_storey_spaces(
    index: &ModelIndex<'_>,
    storey: &str,
    spaces: &[&SpaceEntity],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let order = |id: &str| match index.get(id) {
        Some(Entity::Phase(p)) => Some(u64::from(p.order)),
        _ => None,
    };
    let lifetime = |space: &SpaceEntity| {
        let span = space.meta.phase.as_ref();
        let start = span.and_then(|s| order(&s.created_phase_id)).unwrap_or(0);
        let end = span
            .and_then(|s| s.demolished_phase_id.as_deref())
            .and_then(order)
            .unwrap_or(u64::MAX);
        start..end
    };
    let coexist = |a: &SpaceEntity, b: &SpaceEntity| {
        let (a, b) = (lifetime(a), lifetime(b));
        a.start < b.end && b.start < a.end
    };
    let mut numbers: BTreeMap<String, Vec<&SpaceEntity>> = BTreeMap::new();
    let mut footprints = Vec::new();
    for &room in spaces {
        if let Some(number) = room
            .number
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let previous = numbers.entry(number.to_lowercase()).or_default();
            for other in previous.iter().filter(|other| coexist(room, other)) {
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "DUPLICATE_SPACE_NUMBER",
                    vec![other.id.clone(), room.id.clone()],
                    format!(
                        "Room number '{number}' is used by '{}' and '{}' on storey '{storey}'",
                        other.name, room.name
                    ),
                ));
            }
            previous.push(room);
        }
        if let Some(bounds) = room.geometry.aabb2() {
            footprints.push((room, bounds, room.geometry.to_polygon(0.002)));
        }
    }

    // Sample curves once and sweep along X before clipping. Unlike a vertex
    // or centroid test, the area test handles aligned edges and inner rings.
    footprints.sort_by(|a, b| a.1.min[0].total_cmp(&b.1.min[0]));
    for (i, (a, bounds, poly)) in footprints.iter().enumerate() {
        for (b, other, cut) in &footprints[i + 1..] {
            if other.min[0] >= bounds.max[0] - EPS {
                break;
            }
            if other.min[1] >= bounds.max[1] - EPS
                || bounds.min[1] >= other.max[1] - EPS
                || a.base_offset >= b.base_offset + b.height - EPS
                || b.base_offset >= a.base_offset + a.height - EPS
                || !coexist(a, b)
            {
                continue;
            }
            let overlap = bimbo_schema::polygon_area(poly)
                - bimbo_schema::polygon_difference_area(poly, std::slice::from_ref(cut));
            if overlap > bimbo_schema::MIN_POLYGON_AREA {
                let (a, b) = if a.id < b.id { (a, b) } else { (b, a) };
                diagnostics.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "OVERLAPPING_SPACES",
                    vec![a.id.clone(), b.id.clone()],
                    format!(
                        "Spaces '{}' and '{}' overlap by {overlap:.4} m² on storey '{storey}'",
                        a.name, b.name
                    ),
                ));
            }
        }
    }
}

fn transform_point3_local(p: Point3, pl: &Placement2) -> Point3 {
    let (s, c) = pl.rotation_z.sin_cos();
    [
        pl.position[0] + p[0] * c - p[1] * s,
        pl.position[1] + p[0] * s + p[1] * c,
        pl.position[2] + p[2],
    ]
}

fn profile_cross_area(index: &ModelIndex<'_>, type_id: &str) -> f64 {
    let Some(Entity::ProfileType(pt)) = index.get(type_id) else {
        return 0.0;
    };
    match &pt.profile {
        Profile2::Circle { radius } => std::f64::consts::PI * radius * radius,
        Profile2::Rect { width, height } => width * height,
        other => other
            .aabb2()
            .map(|b| (b.max[0] - b.min[0]) * (b.max[1] - b.min[1]))
            .unwrap_or(0.0),
    }
}

fn mass_world_polygon(index: &ModelIndex<'_>, mass: &MassEntity) -> Option<Polygon2> {
    let wp = index
        .storey_of(&mass.id)
        .and_then(|sid| index.world_placement_of_storey(sid))
        .or_else(|| {
            mass.parent
                .as_deref()
                .map(|pid| index.world_placement_of_frame(pid))
        })
        .unwrap_or_default();
    let local_poly = match &mass.form {
        MassForm::Extruded { base, .. } => base.to_polygon(0.05),
        MassForm::Lofted { base, .. } => base.clone(),
        MassForm::Freeform { .. } => return None,
    };
    Some(Polygon2 {
        outer: local_poly
            .outer
            .into_iter()
            .map(|p| bimbo_schema::transform_point2(p, &wp))
            .collect(),
        holes: Vec::new(),
    })
}

// Compare the quarter-circle swept by a leaf to each component's footprint.
// Bounds are conservative for imported meshes and round fixtures.
fn check_door_swings(index: &ModelIndex<'_>, out: &mut Vec<Diagnostic>) {
    use bimbo_schema::{
        transform_point2, ComponentCategory, OpeningKind, OpeningOperation, ShapeAsset,
    };

    let mut candidates = BTreeMap::<&str, Vec<_>>::new();
    for entity in index.entities_of_type(EntityType::FamilyInstance) {
        let Entity::FamilyInstance(fi) = entity else {
            continue;
        };
        let Some(Entity::FamilyType(ft)) = index.get(&fi.type_id) else {
            continue;
        };
        if !matches!(
            ft.category,
            ComponentCategory::Furniture
                | ComponentCategory::Casework
                | ComponentCategory::Sanitary
                | ComponentCategory::PlumbingEquipment
                | ComponentCategory::HvacEquipment
                | ComponentCategory::SiteFurniture
        ) {
            continue;
        }
        if let Some(storey) = index.storey_of(&fi.id) {
            candidates.entry(storey).or_default().push((fi, ft));
        }
    }
    for entity in index.entities_of_type(EntityType::Opening) {
        let Entity::Opening(op) = entity else {
            continue;
        };
        if op.kind != OpeningKind::Door
            || matches!(
                op.type_id.as_ref().and_then(|id| index.get(id)),
                Some(Entity::OpeningType(t)) if t.operation != OpeningOperation::SingleSwing
            )
        {
            continue;
        }
        let OpeningPlacement::Wall {
            offset_along_axis,
            width,
            height,
            sill_height,
        } = op.placement
        else {
            continue;
        };
        let Some(Entity::Wall(wall)) = op.parent.as_deref().and_then(|id| index.get(id)) else {
            continue;
        };
        let Some(Entity::AssemblyType(assembly)) = index.get(&wall.type_id) else {
            continue;
        };
        let Some(sid) = wall.parent.as_deref() else {
            continue;
        };
        let (Some(frame), Some(items)) =
            (index.world_placement_of_storey(sid), candidates.get(sid))
        else {
            continue;
        };
        let hinge = offset_along_axis + if op.flip_hand { width } else { 0.0 };
        let origin = wall.curve.point_at_distance(hinge);
        let [ux, uy] = wall.curve.tangent_at_distance(hinge);
        let (right, left) = wall.cross_axis_span(assembly.total_thickness());
        let face = if op.flip_facing { right } else { left };
        let pivot = [origin[0] - uy * face, origin[1] + ux * face];
        let base = frame.position[2] + wall.base_offset + sill_height;
        let mut outer = vec![transform_point2(pivot, &frame)];
        for step in 0..=32 {
            let (s, c) = (std::f64::consts::FRAC_PI_2 * f64::from(step) / 32.).sin_cos();
            let x = (width - CLASH_TOL) * c * if op.flip_hand { -1. } else { 1. };
            let y = (width - CLASH_TOL) * s * if op.flip_facing { -1. } else { 1. };
            outer.push(transform_point2(
                [pivot[0] + x * ux - y * uy, pivot[1] + x * uy + y * ux],
                &frame,
            ));
        }
        let swept = Polygon2 {
            outer,
            holes: vec![],
        };
        let Some(bounds) = Aabb2::from_points(swept.outer.iter().copied()) else {
            continue;
        };
        for &(instance, ft) in items {
            let Some(world) = index.world_placement_of_family_instance(&instance.id) else {
                continue;
            };
            let blocks = |b: Aabb3| {
                let mut z_min = f64::INFINITY;
                let mut z_max = f64::NEG_INFINITY;
                let mut ring = Vec::new();
                for [x, y] in [
                    [b.min[0], b.min[1]],
                    [b.max[0], b.min[1]],
                    [b.max[0], b.max[1]],
                    [b.min[0], b.max[1]],
                ] {
                    for z in [b.min[2], b.max[2]] {
                        let p = bimbo_schema::transform_point3_by_placement3(
                            [x, y, z],
                            &world,
                            instance.scale,
                            instance.mirrored,
                        );
                        z_min = z_min.min(p[2]);
                        z_max = z_max.max(p[2]);
                        ring.push([p[0], p[1]]);
                    }
                }
                if z_min >= base + height - CLASH_TOL || z_max <= base + CLASH_TOL {
                    return false;
                }
                let Some(rect) = Aabb2::from_points(ring.iter().copied()) else {
                    return false;
                };
                if !bounds.intersects(&rect) {
                    return false;
                }
                let outer = if ring[0] == ring[1] {
                    ring.into_iter().step_by(2).collect()
                } else {
                    vec![
                        rect.min,
                        [rect.max[0], rect.min[1]],
                        rect.max,
                        [rect.min[0], rect.max[1]],
                    ]
                };
                polygons_overlap(
                    &swept,
                    &Polygon2 {
                        outer,
                        holes: vec![],
                    },
                )
            };
            let blocked = match &ft.shape {
                ShapeAsset::Primitives { items } => {
                    items.iter().filter_map(|s| s.local_aabb()).any(blocks)
                }
                shape => shape.local_aabb().is_some_and(blocks),
            };
            if blocked {
                out.push(Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    "DOOR_SWING_BLOCKED",
                    vec![op.id.clone(), instance.id.clone()],
                    format!(
                        "Check '{}' opening past '{}'. Their swing and footprint overlap.",
                        op.name, instance.name
                    ),
                ));
            }
        }
    }
}
