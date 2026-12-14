use std::collections::{BTreeMap, BTreeSet};

use crate::entities::{
    CoveringSurface, Entity, EntityId, FootingGeometry, HostPlacement, MassForm, OpeningPlacement,
    RailingSource, RampPart, RebarSpec, RoofForm, ShaftEntity, ShapeAsset, SiteGeometry,
    SlabEntity, StairPart,
};
use crate::enums::{EntityType, WallSide};
use crate::geometry::{
    compose_placement2, compose_placement2_with_placement3, quat_from_z_angle, quat_rotate_point3,
    transform_point3, transform_point3_by_placement3, Aabb3, Curve3, Placement2, Placement3,
    Point2, Point3, Polygon2, VerticalSpan,
};
use crate::model::BimboModel;
use crate::EPS;

#[derive(Clone, Copy)]
struct LevelFrame<'a> {
    building: Option<&'a str>,
    section: Option<&'a str>,
    elevation: Option<f64>,
}

pub struct ModelIndex<'a> {
    level_frames: BTreeMap<&'a str, LevelFrame<'a>>,
    model: &'a BimboModel,
    children_by_parent: BTreeMap<&'a str, Vec<&'a Entity>>,
    entities_by_type: BTreeMap<EntityType, Vec<&'a Entity>>,
    instances_by_type_id: BTreeMap<&'a str, Vec<&'a Entity>>,
    types_by_material: BTreeMap<&'a str, Vec<&'a Entity>>,
    spans_by_top_storey: BTreeMap<&'a str, Vec<&'a Entity>>,
    zones_by_space: BTreeMap<&'a str, Vec<&'a Entity>>,
    railings_by_host: BTreeMap<&'a str, Vec<&'a Entity>>,
    instances_by_host: BTreeMap<&'a str, Vec<&'a Entity>>,
    segments_by_node: BTreeMap<&'a str, Vec<&'a Entity>>,
    nodes_by_port_instance: BTreeMap<&'a str, Vec<&'a Entity>>,
    cables_by_carrier: BTreeMap<&'a str, Vec<&'a Entity>>,
    groups_by_member: BTreeMap<&'a str, Vec<&'a Entity>>,
    coverings_by_host: BTreeMap<&'a str, Vec<&'a Entity>>,
}

impl<'a> ModelIndex<'a> {
    pub fn build(model: &'a BimboModel) -> Self {
        let mut children_by_parent: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut entities_by_type: BTreeMap<EntityType, Vec<&'a Entity>> = BTreeMap::new();
        let mut instances_by_type_id: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut types_by_material: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut spans_by_top_storey: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut zones_by_space: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut railings_by_host: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut instances_by_host: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut segments_by_node: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut nodes_by_port_instance: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut cables_by_carrier: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut groups_by_member: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();
        let mut coverings_by_host: BTreeMap<&'a str, Vec<&'a Entity>> = BTreeMap::new();

        for entity_arc in model.entities.values() {
            let entity = entity_arc.as_ref();
            entities_by_type
                .entry(entity.entity_type())
                .or_default()
                .push(entity);

            if let Some(parent_id) = entity.parent() {
                children_by_parent
                    .entry(parent_id)
                    .or_default()
                    .push(entity);
            }

            if let Some(type_id) = entity.type_id() {
                instances_by_type_id
                    .entry(type_id)
                    .or_default()
                    .push(entity);
            }

            // Secondary type refs (CurtainWallType -> ProfileType / AssemblyType, StairType -> ProfileType)
            match entity {
                Entity::CurtainWallType(cwt) => {
                    let mut seen = BTreeSet::new();
                    for tid in [
                        cwt.mullion_profile_id.as_str(),
                        cwt.transom_profile_id.as_str(),
                        cwt.panel_assembly_id.as_str(),
                    ] {
                        if seen.insert(tid) {
                            instances_by_type_id.entry(tid).or_default().push(entity);
                        }
                    }
                }
                Entity::StairType(st) => {
                    if let Some(ref rid) = st.default_railing_profile_id {
                        instances_by_type_id
                            .entry(rid.as_str())
                            .or_default()
                            .push(entity);
                    }
                }
                Entity::OpeningType(ot) => {
                    if let Some(ref fid) = ot.family_type_id {
                        instances_by_type_id
                            .entry(fid.as_str())
                            .or_default()
                            .push(entity);
                    }
                }
                _ => {}
            }

            // Material usage index across catalog types
            let mut mat_ids: Vec<&'a str> = Vec::new();
            match entity {
                Entity::AssemblyType(at) => {
                    for layer in &at.layers {
                        mat_ids.push(layer.material_id.as_str());
                    }
                }
                Entity::ProfileType(pt) => {
                    mat_ids.push(pt.material_id.as_str());
                    if let Some(ref ins) = pt.insulation_material_id {
                        mat_ids.push(ins.as_str());
                    }
                }
                Entity::OpeningType(ot) => {
                    if let Some(ref m) = ot.frame_material_id {
                        mat_ids.push(m.as_str());
                    }
                    if let Some(ref m) = ot.panel_material_id {
                        mat_ids.push(m.as_str());
                    }
                }
                Entity::StairType(st) => {
                    mat_ids.push(st.material_id.as_str());
                }
                Entity::FamilyType(ft) => {
                    if let ShapeAsset::Primitives { ref items } = ft.shape {
                        for prim in items {
                            if let Some(mid) = prim.material_id() {
                                mat_ids.push(mid);
                            }
                        }
                    }
                }
                Entity::FamilyInstance(fi) => {
                    if let Some(ref mid) = fi.material_override_id {
                        mat_ids.push(mid.as_str());
                    }
                }
                Entity::Reinforcement(rebar) => {
                    mat_ids.push(rebar.material_id.as_str());
                }
                _ => {}
            }
            if !mat_ids.is_empty() {
                let mut seen = BTreeSet::new();
                for mid in mat_ids {
                    if seen.insert(mid) {
                        types_by_material.entry(mid).or_default().push(entity);
                    }
                }
            }

            // VerticalSpan reverse index
            if let Some((_, VerticalSpan::ToStorey { top_storey_id, .. })) = entity.vertical_span()
            {
                spans_by_top_storey
                    .entry(top_storey_id.as_str())
                    .or_default()
                    .push(entity);
            }

            // Zone -> Space reverse index
            if let Entity::Zone(zone) = entity {
                let mut seen = BTreeSet::new();
                for sid in &zone.space_ids {
                    if seen.insert(sid.as_str()) {
                        zones_by_space.entry(sid.as_str()).or_default().push(entity);
                    }
                }
            }

            // Railing -> Host reverse index
            if let Entity::Railing(rail) = entity {
                if let RailingSource::Hosted { ref host_id, .. } = rail.source {
                    railings_by_host
                        .entry(host_id.as_str())
                        .or_default()
                        .push(entity);
                }
            }

            // FamilyInstance -> Host reverse index
            if let Entity::FamilyInstance(fi) = entity {
                match &fi.placement {
                    HostPlacement::WallFace { wall_id, .. } => {
                        instances_by_host
                            .entry(wall_id.as_str())
                            .or_default()
                            .push(entity);
                    }
                    HostPlacement::Surface { host_id, .. } => {
                        instances_by_host
                            .entry(host_id.as_str())
                            .or_default()
                            .push(entity);
                    }
                    HostPlacement::Inline { segment_id, .. } => {
                        instances_by_host
                            .entry(segment_id.as_str())
                            .or_default()
                            .push(entity);
                    }
                    HostPlacement::Free { .. } => {}
                }
            }

            // MEP graph reverse indexes
            if let Entity::MepNode(node) = entity {
                if let Some(ref pr) = node.port_ref {
                    nodes_by_port_instance
                        .entry(pr.instance_id.as_str())
                        .or_default()
                        .push(entity);
                }
            }
            if let Entity::MepSegment(seg) = entity {
                segments_by_node
                    .entry(seg.start_node_id.as_str())
                    .or_default()
                    .push(entity);
                if seg.end_node_id != seg.start_node_id {
                    segments_by_node
                        .entry(seg.end_node_id.as_str())
                        .or_default()
                        .push(entity);
                }
                if let Some(ref cid) = seg.hosted_in_carrier_id {
                    cables_by_carrier
                        .entry(cid.as_str())
                        .or_default()
                        .push(entity);
                }
            }

            // Group -> member reverse index
            if let Entity::Group(grp) = entity {
                let mut seen = BTreeSet::new();
                for mid in &grp.member_ids {
                    if seen.insert(mid.as_str()) {
                        groups_by_member
                            .entry(mid.as_str())
                            .or_default()
                            .push(entity);
                    }
                }
            }

            // Covering -> host reverse index
            if let Entity::Covering(cov) = entity {
                let mut seen = BTreeSet::new();
                if let Some(ref hid) = cov.host_id {
                    if seen.insert(hid.as_str()) {
                        coverings_by_host
                            .entry(hid.as_str())
                            .or_default()
                            .push(entity);
                    }
                }
                if let CoveringSurface::WallFace { ref wall_id, .. } = cov.surface {
                    if seen.insert(wall_id.as_str()) {
                        coverings_by_host
                            .entry(wall_id.as_str())
                            .or_default()
                            .push(entity);
                    }
                }
            }
        }

        let mut index = Self {
            level_frames: BTreeMap::new(),
            model,
            children_by_parent,
            entities_by_type,
            instances_by_type_id,
            types_by_material,
            spans_by_top_storey,
            zones_by_space,
            railings_by_host,
            instances_by_host,
            segments_by_node,
            nodes_by_port_instance,
            cables_by_carrier,
            groups_by_member,
            coverings_by_host,
        };
        // One disposable frame per level/shaft avoids repeated parent walks in
        // every shaft × slab query. Keep indexes without shafts lightweight.
        if !index.entities_of_type(EntityType::Shaft).is_empty() {
            for ty in [EntityType::Storey, EntityType::Shaft] {
                for e in index.entities_of_type(ty).to_vec() {
                    let id = e.id();
                    let frame = LevelFrame {
                        building: index.building_of(id),
                        section: index.section_of(id),
                        elevation: index.world_placement_of_storey(id).map(|p| p.position[2]),
                    };
                    index.level_frames.insert(id, frame);
                }
            }
        }
        index
    }

    pub fn model(&self) -> &'a BimboModel {
        self.model
    }

    pub fn get(&self, id: &str) -> Option<&'a Entity> {
        self.model.entities.get(id).map(|arc| arc.as_ref())
    }

    pub fn children_of(&self, parent_id: &str) -> &[&'a Entity] {
        self.children_by_parent
            .get(parent_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn entities_of_type(&self, ty: EntityType) -> &[&'a Entity] {
        self.entities_by_type
            .get(&ty)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn instances_of_type_id(&self, type_id: &str) -> &[&'a Entity] {
        self.instances_by_type_id
            .get(type_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn types_using_material(&self, material_id: &str) -> &[&'a Entity] {
        self.types_by_material
            .get(material_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn spans_bound_to(&self, top_storey_id: &str) -> &[&'a Entity] {
        self.spans_by_top_storey
            .get(top_storey_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Derived along-axis interval shared by mesh and material projections.
    /// No joined solid or edited endpoints are stored on the wall.
    pub fn wall_axis_interval(&self, wall: &crate::WallEntity, phase: Option<&str>) -> (f64, f64) {
        let wall_thick = match self.get(&wall.type_id) {
            Some(Entity::AssemblyType(t)) => t.total_thickness(),
            _ => 0.,
        };
        let len = wall.length();
        if len <= EPS
            || wall_thick <= EPS
            || wall.join_policy != crate::JoinPolicy::Auto
            || wall.slant_rad.abs() > EPS
            || !matches!(wall.curve, crate::Curve2::Line { .. })
        {
            return (0.0, len);
        }
        let Some(storey_id) = self.storey_of(&wall.id) else {
            return (0.0, len);
        };
        let active = |e: &Entity| phase.is_none_or(|id| self.entity_visible_in_phase(e, id));
        let p0 = wall.curve.start();
        let p1 = wall.curve.end();
        let u = wall.curve.tangent_at_distance(0.0);

        let mut deltas = [0.0_f64; 2];
        for (idx, end_pt) in [p0, p1].into_iter().enumerate() {
            for sib in self.children_of(storey_id) {
                let Entity::Wall(other) = sib else {
                    continue;
                };
                if other.id == wall.id
                    || !active(sib)
                    || other.join_policy != crate::JoinPolicy::Auto
                    || other.slant_rad.abs() > EPS
                    || (other.base_offset - wall.base_offset).abs() > 1e-3
                    || !matches!(other.curve, crate::Curve2::Line { .. })
                {
                    continue;
                }
                if other.alignment != crate::WallAlignment::Center
                    || wall.alignment != crate::WallAlignment::Center
                {
                    continue;
                }
                let other_thick = match self.get(&other.type_id) {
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
                // A nearby parallel face is not an axis junction. In particular,
                // do not subtract a second time when the author stopped at it.
                let tol = 1e-4;
                if perp > tol {
                    continue;
                }
                if s_other > tol && s_other < olen - tol {
                    // T-junction: this wall meets interior of `other`, trim inward
                    deltas[idx] = (0.5 * other_thick / sin_ang).min(len * 0.45);
                    break;
                }
                let at_other_end = s_other.abs() <= tol || (s_other - olen).abs() <= tol;
                if at_other_end {
                    let strict_diff = wall.structural != other.structural
                        || (wall_thick - other_thick).abs() > 1e-3;
                    if strict_diff {
                        let i_win = (wall.structural, wall_thick) > (other.structural, other_thick);
                        if i_win {
                            deltas[idx] = -(0.5 * other_thick / sin_ang).min(other_thick);
                        } else {
                            deltas[idx] = (0.5 * other_thick / sin_ang).min(len * 0.45);
                        }
                        break;
                    }
                }
            }
        }

        let mut min_op_s0 = len * 0.45;
        let mut max_op_s1 = len * 0.55;
        for op in self.openings_of(&wall.id).into_iter().filter(|o| active(o)) {
            if let Entity::Opening(o) = op {
                if let OpeningPlacement::Wall {
                    offset_along_axis,
                    width,
                    ..
                } = o.placement
                {
                    min_op_s0 = min_op_s0.min(offset_along_axis);
                    max_op_s1 = max_op_s1.max(offset_along_axis + width);
                }
            }
        }

        let mut s_start = deltas[0];
        if s_start > 0.0 {
            s_start = s_start.min(min_op_s0).min(len * 0.45);
        }
        let mut s_end = len - deltas[1];
        if deltas[1] > 0.0 {
            s_end = s_end.max(max_op_s1).max(len * 0.55);
        }
        if s_end <= s_start + 0.05 {
            return (0.0, len);
        }
        (s_start, s_end)
    }

    pub fn openings_of(&self, host_id: &str) -> Vec<&'a Entity> {
        self.children_of(host_id)
            .iter()
            .copied()
            .filter(|e| e.entity_type() == EntityType::Opening)
            .collect()
    }

    pub fn zones_of_space(&self, space_id: &str) -> &[&'a Entity] {
        self.zones_by_space
            .get(space_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn railings_hosted_on(&self, host_id: &str) -> &[&'a Entity] {
        self.railings_by_host
            .get(host_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn instances_hosted_on(&self, host_id: &str) -> &[&'a Entity] {
        self.instances_by_host
            .get(host_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn nodes_of_system(&self, sys_id: &str) -> Vec<&'a Entity> {
        self.children_of(sys_id)
            .iter()
            .copied()
            .filter(|e| e.entity_type() == EntityType::MepNode)
            .collect()
    }

    pub fn segments_of_system(&self, sys_id: &str) -> Vec<&'a Entity> {
        self.children_of(sys_id)
            .iter()
            .copied()
            .filter(|e| e.entity_type() == EntityType::MepSegment)
            .collect()
    }

    pub fn incident_segments(&self, node_id: &str) -> &[&'a Entity] {
        self.segments_by_node
            .get(node_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn nodes_connected_to_instance(&self, inst_id: &str) -> &[&'a Entity] {
        self.nodes_by_port_instance
            .get(inst_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn cables_in_carrier(&self, seg_id: &str) -> &[&'a Entity] {
        self.cables_by_carrier
            .get(seg_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn groups_containing(&self, member_id: &str) -> &[&'a Entity] {
        self.groups_by_member
            .get(member_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn coverings_hosted_on(&self, host_id: &str) -> &[&'a Entity] {
        self.coverings_by_host
            .get(host_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// True if `entity` is alive at `target_phase_id` (entities with `meta.phase == None` are always visible).
    pub fn entity_visible_in_phase(&self, entity: &Entity, target_phase_id: &str) -> bool {
        let Some(Entity::Phase(target)) = self.get(target_phase_id) else {
            return true;
        };
        let Some(ref span) = entity.meta().phase else {
            return true;
        };
        let created_ok = match self.get(&span.created_phase_id) {
            Some(Entity::Phase(c)) => c.order <= target.order,
            _ => true,
        };
        let not_demolished = match span
            .demolished_phase_id
            .as_deref()
            .and_then(|id| self.get(id))
        {
            Some(Entity::Phase(d)) => d.order > target.order,
            _ => true,
        };
        created_ok && not_demolished
    }

    /// World placement of a `MepSystem`'s coordinate frame (`Site`, `Building`, or `Building * Section`).
    pub fn mep_system_frame(&self, sys_id: &str) -> Placement2 {
        let Some(Entity::MepSystem(sys)) = self.get(sys_id) else {
            return Placement2::default();
        };
        match sys.parent.as_deref().and_then(|pid| self.get(pid)) {
            Some(Entity::Site(_)) | None => Placement2::default(),
            Some(parent) => self.world_placement_of_frame(parent.id()),
        }
    }

    /// Returns the 3D centerline curve of a `MepSegment` in its parent `MepSystem` frame.
    pub fn mep_segment_curve3(&self, seg_id: &str) -> Option<Curve3> {
        let Entity::MepSegment(seg) = self.get(seg_id)? else {
            return None;
        };
        let Entity::MepNode(start_node) = self.get(&seg.start_node_id)? else {
            return None;
        };
        let Entity::MepNode(end_node) = self.get(&seg.end_node_id)? else {
            return None;
        };
        Some(match seg.mid_point {
            Some(mid) => Curve3::Arc {
                start: start_node.position,
                mid,
                end: end_node.position,
            },
            None => Curve3::Line {
                start: start_node.position,
                end: end_node.position,
            },
        })
    }

    /// Resolves world `Placement3` of a `FamilyInstance` (including `WallFace` and `Surface` hosting).
    pub fn world_placement_of_family_instance(&self, inst_id: &str) -> Option<Placement3> {
        let Entity::FamilyInstance(fi) = self.get(inst_id)? else {
            return None;
        };
        let parent_frame = match fi.parent.as_deref().and_then(|pid| self.get(pid)) {
            Some(Entity::Storey(s)) => self
                .world_placement_of_storey(s.id.as_str())
                .unwrap_or_default(),
            _ => Placement2::default(),
        };
        match &fi.placement {
            HostPlacement::Free { placement } => {
                Some(compose_placement2_with_placement3(&parent_frame, placement))
            }
            HostPlacement::WallFace {
                wall_id,
                offset_along_curve,
                elevation_from_base,
                side,
                rotation_in_plane,
            } => {
                let Entity::Wall(wall) = self.get(wall_id)? else {
                    return None;
                };
                let wall_frame = self.storey_placement_for(wall.id.as_str());
                let thickness = self.assembly_thickness(&wall.type_id);
                let (y_min, y_max) = wall.cross_axis_span(thickness);
                let y_off = match side {
                    WallSide::Left => y_max,
                    WallSide::Right => y_min,
                    WallSide::Center => 0.5 * (y_min + y_max),
                };
                let pt = wall.curve.point_at_distance(*offset_along_curve);
                let u = wall.curve.tangent_at_distance(*offset_along_curve);
                let n = [-u[1], u[0]];
                let local_pos = [
                    pt[0] + n[0] * y_off,
                    pt[1] + n[1] * y_off,
                    wall.base_offset + elevation_from_base,
                ];
                let angle = u[1].atan2(u[0]) + rotation_in_plane;
                let local = Placement3 {
                    position: local_pos,
                    rotation: quat_from_z_angle(angle),
                };
                Some(compose_placement2_with_placement3(&wall_frame, &local))
            }
            HostPlacement::Surface {
                host_id,
                xy,
                z_offset,
                rotation_z,
            } => {
                let host = self.get(host_id)?;
                let host_frame = self.storey_placement_for(host.id());
                let base_z = match host {
                    Entity::Slab(slab) => slab.top_z_at(*xy),
                    Entity::Roof(roof) => roof.elevation_offset,
                    Entity::Terrain(terr) => terr.surface.elevation_at(*xy),
                    Entity::Covering(cov) => match cov.surface {
                        CoveringSurface::Horizontal {
                            elevation_offset, ..
                        } => elevation_offset,
                        CoveringSurface::WallFace { z_start, .. } => z_start,
                    },
                    _ => 0.0,
                };
                let local = Placement3 {
                    position: [xy[0], xy[1], base_z + z_offset],
                    rotation: quat_from_z_angle(*rotation_z),
                };
                Some(compose_placement2_with_placement3(&host_frame, &local))
            }
            HostPlacement::Inline {
                segment_id,
                param_t,
                roll_rad,
            } => {
                let Entity::MepSegment(seg) = self.get(segment_id)? else {
                    return None;
                };
                let sys_id = seg.parent.as_deref()?;
                let sys_frame = self.mep_system_frame(sys_id);
                let curve = self.mep_segment_curve3(segment_id)?;
                let pts = curve.sample_polyline(0.02);
                if pts.len() < 2 {
                    return None;
                }
                let t = param_t.clamp(0.0, 1.0);
                let idx_f = t * ((pts.len() - 1) as f64);
                let i0 = (idx_f.floor() as usize).min(pts.len() - 2);
                let frac = idx_f - (i0 as f64);
                let a = pts[i0];
                let b = pts[i0 + 1];
                let pos = [
                    a[0] + (b[0] - a[0]) * frac,
                    a[1] + (b[1] - a[1]) * frac,
                    a[2] + (b[2] - a[2]) * frac,
                ];
                let yaw = (b[1] - a[1]).atan2(b[0] - a[0]) + roll_rad;
                let local = Placement3 {
                    position: pos,
                    rotation: quat_from_z_angle(yaw),
                };
                Some(compose_placement2_with_placement3(&sys_frame, &local))
            }
        }
    }

    /// Resolves world-space `(position, outward_unit_direction)` for a connector on a `FamilyInstance`.
    pub fn world_connector_of_instance(
        &self,
        inst_id: &str,
        connector_id: &str,
    ) -> Option<(Point3, Point3)> {
        let Entity::FamilyInstance(fi) = self.get(inst_id)? else {
            return None;
        };
        let Entity::FamilyType(ft) = self.get(&fi.type_id)? else {
            return None;
        };
        let conn = ft.connectors.iter().find(|c| c.id == connector_id)?;
        let world_p = self.world_placement_of_family_instance(inst_id)?;
        let pos = transform_point3_by_placement3(conn.position, &world_p, fi.scale, fi.mirrored);
        let mut dir = conn.direction;
        if fi.mirrored {
            dir[0] = -dir[0];
        }
        let rot_dir = quat_rotate_point3(world_p.rotation, dir);
        let len =
            (rot_dir[0] * rot_dir[0] + rot_dir[1] * rot_dir[1] + rot_dir[2] * rot_dir[2]).sqrt();
        let unit_dir = if len > 0.0 {
            [rot_dir[0] / len, rot_dir[1] / len, rot_dir[2] / len]
        } else {
            [0.0, 0.0, 1.0]
        };
        Some((pos, unit_dir))
    }

    pub fn ancestor_of_type(&self, entity_id: &str, ty: EntityType) -> Option<&'a Entity> {
        let mut visited = BTreeSet::new();
        let mut current = self.get(entity_id);
        while let Some(entity) = current {
            if !visited.insert(entity.id()) {
                return None;
            }
            if entity.entity_type() == ty {
                return Some(entity);
            }
            current = entity.parent().and_then(|pid| self.get(pid));
        }
        None
    }

    pub fn building_of(&self, entity_id: &str) -> Option<&'a str> {
        self.ancestor_of_type(entity_id, EntityType::Building)
            .map(Entity::id)
    }

    pub fn section_of(&self, entity_id: &str) -> Option<&'a str> {
        self.ancestor_of_type(entity_id, EntityType::Section)
            .map(Entity::id)
    }

    pub fn storey_of(&self, entity_id: &str) -> Option<&'a str> {
        self.ancestor_of_type(entity_id, EntityType::Storey)
            .map(Entity::id)
    }

    pub fn subtree_ids(&self, root_id: &str) -> Vec<EntityId> {
        if self.get(root_id).is_none() {
            return Vec::new();
        }
        let mut visited = BTreeSet::new();
        let mut out = Vec::new();
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            out.push(id.to_owned());
            let children = self.children_of(id);
            for child in children.iter().rev() {
                stack.push(child.id());
            }
        }
        out
    }

    /// World placement of the XY coordinate frame for `entity_id`
    /// (`Building` or `Building * Section`, without `Storey.elevation`).
    pub fn world_placement_of_frame(&self, entity_id: &str) -> Placement2 {
        let bldg_p = match self.ancestor_of_type(entity_id, EntityType::Building) {
            Some(Entity::Building(b)) => b.placement,
            _ => Placement2::default(),
        };
        match self.ancestor_of_type(entity_id, EntityType::Section) {
            Some(Entity::Section(sec)) => compose_placement2(&bldg_p, &sec.placement),
            _ => bldg_p,
        }
    }

    /// World placement of a `Storey` (including `Building`, optional `Section`, and `Storey.elevation`).
    pub fn world_placement_of_storey(&self, storey_id: &str) -> Option<Placement2> {
        let Entity::Storey(storey) = self.get(storey_id)? else {
            return None;
        };
        let mut frame = self.world_placement_of_frame(storey_id);
        frame.position[2] += storey.elevation;
        Some(frame)
    }

    /// World Z elevation of a `Storey` (`Building.z + Section.z + Storey.elevation`).
    pub fn world_z_of_storey(&self, storey_id: &str) -> Option<f64> {
        if let Some(frame) = self.level_frames.get(storey_id) {
            return frame.elevation;
        }
        self.world_placement_of_storey(storey_id)
            .map(|p| p.position[2])
    }

    /// Resolves a `VerticalSpan` relative to `base_storey_id` and `base_offset`.
    /// Returns `None` if `ToStorey` target is missing/not a `Storey`.
    pub fn resolve_vertical_span(
        &self,
        base_storey_id: &str,
        base_offset: f64,
        span: &VerticalSpan,
    ) -> Option<f64> {
        match span {
            VerticalSpan::Fixed { height } => Some(*height),
            VerticalSpan::ToStorey {
                top_storey_id,
                top_offset,
            } => {
                let z_base = self.world_z_of_storey(base_storey_id)? + base_offset;
                let z_top = self.world_z_of_storey(top_storey_id)? + top_offset;
                Some(z_top - z_base)
            }
        }
    }

    /// Resolves the height of an entity carrying a `VerticalSpan` (`Wall`, `CurtainWall`, `Stair`, `Column`).
    pub fn resolve_entity_height(&self, entity: &Entity) -> Option<f64> {
        let (base_offset, span) = entity.vertical_span()?;
        let storey_id = self.storey_of(entity.id())?;
        self.resolve_vertical_span(storey_id, base_offset, span)
    }

    /// Returns all `Shaft` entities whose vertical Z range overlaps `storey_id` in the same `Building`
    /// (and same `Section`, if the shaft is parented to a `Section`).
    pub fn shafts_intersecting_storey(&self, storey_id: &str) -> Vec<&'a Entity> {
        self.entities_of_type(EntityType::Shaft)
            .iter()
            .copied()
            .filter(|entity| {
                matches!(entity, Entity::Shaft(shaft) if self.shaft_reaches_storey(shaft, storey_id))
            })
            .collect()
    }

    /// Check the nominal floor range. Slab cutouts use the slab's own Z range.
    pub fn shaft_reaches_storey(&self, shaft: &ShaftEntity, storey_id: &str) -> bool {
        let Some(Entity::Storey(storey)) = self.get(storey_id) else {
            return false;
        };
        self.world_z_of_storey(storey_id)
            .is_some_and(|z| self.shaft_overlaps(shaft, storey_id, z, z + storey.height))
    }

    fn shaft_overlaps(&self, shaft: &ShaftEntity, storey_id: &str, bottom: f64, top: f64) -> bool {
        let (Some(a), Some(b)) = (
            self.level_frames.get(shaft.id.as_str()),
            self.level_frames.get(storey_id),
        ) else {
            return false;
        };
        if a.building != b.building || a.section.is_some() && a.section != b.section {
            return false;
        }
        let (Some(base), Some(end)) = (
            self.world_z_of_storey(&shaft.base_storey_id),
            self.world_z_of_storey(&shaft.top_storey_id),
        ) else {
            return false;
        };
        base + shaft.base_offset <= top + EPS && end + shaft.top_offset >= bottom - EPS
    }

    /// Vertical and ownership broad phase. A floor extends *below* its top
    /// datum and can sit outside the nominal range of its parent storey.
    /// Sloped slabs use the nominal top at the slope origin.
    pub fn shaft_reaches_slab(&self, shaft: &ShaftEntity, slab: &SlabEntity) -> bool {
        let Some(sid) = slab.parent.as_deref() else {
            return false;
        };
        let Some(z) = self.world_z_of_storey(sid) else {
            return false;
        };
        let top = z + slab.elevation_offset;
        self.shaft_overlaps(
            shaft,
            sid,
            top - self.assembly_thickness(&slab.type_id),
            top,
        )
    }

    /// Active shaft footprints in the slab's local XY frame. Callers perform
    /// the planar subtraction so that overlaps and existing holes count once.
    pub fn shaft_cutters_for_slab(
        &self,
        slab: &SlabEntity,
        phase: Option<&str>,
        chord_error: f64,
    ) -> Vec<Polygon2> {
        self.shaft_cutters_with_ids(slab, phase, chord_error)
            .into_iter()
            .map(|(_, poly)| poly)
            .collect()
    }

    /// Same footprints, with source identity for per-slab opening relationships.
    pub fn shaft_cutters_with_ids(
        &self,
        slab: &SlabEntity,
        phase: Option<&str>,
        chord_error: f64,
    ) -> Vec<(&str, Polygon2)> {
        let mut cutters = Vec::new();
        if self.entities_of_type(EntityType::Shaft).is_empty() {
            return cutters;
        }
        let bounds = slab.geometry.aabb2();
        for entity in self.entities_of_type(EntityType::Shaft) {
            let Entity::Shaft(shaft) = entity else {
                continue;
            };
            if phase.is_some_and(|id| !self.entity_visible_in_phase(entity, id))
                || !self.shaft_reaches_slab(shaft, slab)
            {
                continue;
            }
            let mut poly = shaft.geometry.to_polygon(chord_error);
            // Section-owned shafts are already local. For a building shaft
            // only the section transform separates the frames.
            if self.section_of(&shaft.id).is_none() {
                if let Some(Entity::Section(section)) =
                    self.ancestor_of_type(&slab.id, EntityType::Section)
                {
                    let (sin, cos) = section.placement.rotation_z.sin_cos();
                    let [x, y, _] = section.placement.position;
                    for p in poly.outer.iter_mut().chain(poly.holes.iter_mut().flatten()) {
                        let (dx, dy) = (p[0] - x, p[1] - y);
                        *p = [dx * cos + dy * sin, -dx * sin + dy * cos];
                    }
                }
            }
            if let (Some(a), Some(b)) = (
                &bounds,
                crate::Aabb2::from_points(poly.outer.iter().copied()),
            ) {
                if !a.intersects(&b) {
                    continue;
                }
            }
            cutters.push((shaft.id.as_str(), poly));
        }
        cutters
    }

    /// Computes world-space axis-aligned bounding box for spatial entities.
    /// Returns `None` for catalog types and empty containers.
    pub fn world_aabb(&self, entity_id: &str) -> Option<Aabb3> {
        let mut visited = BTreeSet::new();
        self.world_aabb_inner(entity_id, &mut visited)
    }

    fn world_aabb_inner(&self, entity_id: &str, visited: &mut BTreeSet<&'a str>) -> Option<Aabb3> {
        let entity = self.get(entity_id)?;
        if !visited.insert(entity.id()) {
            return None;
        }

        match entity {
            Entity::Material(_)
            | Entity::AssemblyType(_)
            | Entity::ProfileType(_)
            | Entity::OpeningType(_)
            | Entity::CurtainWallType(_)
            | Entity::StairType(_)
            | Entity::FamilyType(_)
            | Entity::Phase(_) => None,
            Entity::Site(site) => {
                let mut acc = site.boundary.as_ref().and_then(|b| {
                    let poly = b.to_polygon(0.05);
                    Aabb3::from_points(poly.outer.iter().map(|p| [p[0], p[1], 0.0]))
                });
                for child in self.children_of(site.id.as_str()) {
                    if let Some(child_box) = self.world_aabb_inner(child.id(), visited) {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&child_box),
                            None => child_box,
                        });
                    }
                }
                acc
            }
            Entity::Building(bldg) => self.union_children_aabb(bldg.id.as_str(), visited),
            Entity::Section(sec) => self.union_children_aabb(sec.id.as_str(), visited),
            Entity::Storey(storey) => self.union_children_aabb(storey.id.as_str(), visited),
            Entity::Zone(zone) => {
                let mut acc: Option<Aabb3> = None;
                for sid in &zone.space_ids {
                    if let Some(sb) = self.world_aabb_inner(sid.as_str(), visited) {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&sb),
                            None => sb,
                        });
                    }
                }
                acc
            }
            Entity::GridAxis(axis) => {
                let placement = self.world_placement_of_frame(axis.id.as_str());
                let pts = axis.curve.sample_polyline(0.05);
                extruded_points_aabb(&pts, 0.0, 0.0, &placement)
            }
            Entity::Wall(wall) => {
                let placement = self.storey_placement_for(wall.id.as_str());
                let thickness = self.assembly_thickness(&wall.type_id);
                let ring = wall.footprint_ring(thickness, 0.02);
                let h = self.resolve_entity_height(entity).unwrap_or(0.0);
                let z0 = wall.base_offset;
                let z1 = z0 + h;
                extruded_points_aabb(&ring, z0, z1, &placement)
            }
            Entity::CurtainWall(cw) => {
                let placement = self.storey_placement_for(cw.id.as_str());
                let pts = cw.curve.sample_polyline(0.02);
                let h = self.resolve_entity_height(entity).unwrap_or(0.0);
                extruded_points_aabb(&pts, cw.base_offset, cw.base_offset + h, &placement)
            }
            Entity::Opening(opening) => match &opening.placement {
                OpeningPlacement::Wall {
                    offset_along_axis,
                    sill_height,
                    width,
                    height,
                } => {
                    let Some(Entity::Wall(wall)) =
                        opening.parent.as_deref().and_then(|id| self.get(id))
                    else {
                        return None;
                    };
                    let placement = self.storey_placement_for(wall.id.as_str());
                    let thickness = self.assembly_thickness(&wall.type_id);
                    let (y_min, y_max) = wall.cross_axis_span(thickness);
                    let mut pts = Vec::new();
                    let steps = 4usize;
                    for i in 0..=steps {
                        let s = offset_along_axis + width * (i as f64) / (steps as f64);
                        let p = wall.curve.point_at_distance(s);
                        let u = wall.curve.tangent_at_distance(s);
                        let n = [-u[1], u[0]];
                        pts.push([p[0] + n[0] * y_min, p[1] + n[1] * y_min]);
                        pts.push([p[0] + n[0] * y_max, p[1] + n[1] * y_max]);
                    }
                    let z0 = wall.base_offset + sill_height;
                    let z1 = z0 + height;
                    extruded_points_aabb(&pts, z0, z1, &placement)
                }
                OpeningPlacement::Planar { geometry } => {
                    let host = opening.parent.as_deref().and_then(|id| self.get(id))?;
                    let placement = self.storey_placement_for(host.id());
                    let poly = geometry.to_polygon(0.05);
                    let (z0, z1) = match host {
                        Entity::Slab(slab) => {
                            let t = self.assembly_thickness(&slab.type_id);
                            (slab.elevation_offset - t, slab.elevation_offset)
                        }
                        Entity::Roof(roof) => {
                            let t = self.assembly_thickness(&roof.type_id);
                            (roof.elevation_offset - t, roof.elevation_offset)
                        }
                        _ => (0.0, 0.0),
                    };
                    extruded_points_aabb(&poly.outer, z0, z1, &placement)
                }
            },
            Entity::Slab(slab) => {
                let placement = self.storey_placement_for(slab.id.as_str());
                let thickness = self.assembly_thickness(&slab.type_id);
                let poly = slab.geometry.to_polygon(0.05);
                let mut acc: Option<Aabb3> = None;
                for &p in &poly.outer {
                    let z_top = slab.top_z_at(p);
                    let z_bot = z_top - thickness;
                    let p_low = transform_point3([p[0], p[1], z_bot], &placement);
                    let p_high = transform_point3([p[0], p[1], z_top], &placement);
                    acc = Some(match acc {
                        Some(mut cur) => {
                            cur.expand_point(p_low);
                            cur.expand_point(p_high);
                            cur
                        }
                        None => {
                            let mut cur = Aabb3::from_point(p_low);
                            cur.expand_point(p_high);
                            cur
                        }
                    });
                }
                acc
            }
            Entity::Roof(roof) => {
                let placement = self.storey_placement_for(roof.id.as_str());
                let thickness = self.assembly_thickness(&roof.type_id);
                match &roof.form {
                    RoofForm::Footprint {
                        geometry,
                        default_slope_rad,
                        default_overhang,
                        ..
                    } => {
                        let poly = geometry.to_polygon(0.05);
                        let b2 = geometry.aabb2()?;
                        let half_span = 0.5 * (b2.max[0] - b2.min[0]).min(b2.max[1] - b2.min[1]);
                        let ridge_rise = (half_span + default_overhang.max(0.0))
                            * default_slope_rad.tan().max(0.0);
                        let z0 = roof.elevation_offset - thickness;
                        let z1 = roof.elevation_offset + ridge_rise;
                        extruded_points_aabb(&poly.outer, z0, z1, &placement)
                    }
                    RoofForm::Facets { planes } => {
                        let pts = planes.iter().flat_map(|f| {
                            f.vertices.iter().map(|&v| transform_point3(v, &placement))
                        });
                        Aabb3::from_points(pts)
                    }
                    RoofForm::Freeform { shape } => {
                        let b = shape.local_aabb()?;
                        let mut p = placement;
                        p.position[2] += roof.elevation_offset;
                        aabb_corners_transformed(
                            &b,
                            &Placement3 {
                                position: p.position,
                                rotation: quat_from_z_angle(p.rotation_z),
                            },
                            None,
                            false,
                        )
                    }
                }
            }
            Entity::Space(space) => {
                let placement = self.storey_placement_for(space.id.as_str());
                let poly = space.geometry.to_polygon(0.05);
                extruded_points_aabb(
                    &poly.outer,
                    space.base_offset,
                    space.base_offset + space.height,
                    &placement,
                )
            }
            Entity::Stair(stair) => {
                let placement = self.storey_placement_for(stair.id.as_str());
                let mut acc: Option<Aabb3> = None;
                for part in &stair.parts {
                    let b = match part {
                        StairPart::Flight {
                            path,
                            width,
                            start_z,
                            end_z,
                            ..
                        } => {
                            let pts = path.sample_polyline(0.05);
                            let hw = 0.5 * width;
                            let mut expanded = Vec::with_capacity(pts.len() * 2);
                            for p in pts {
                                expanded.push([p[0] - hw, p[1] - hw]);
                                expanded.push([p[0] + hw, p[1] + hw]);
                            }
                            extruded_points_aabb(&expanded, *start_z, *end_z, &placement)
                        }
                        StairPart::Landing {
                            geometry,
                            elevation_z,
                            thickness,
                        } => {
                            let poly = geometry.to_polygon(0.05);
                            let t = thickness.unwrap_or(0.2);
                            extruded_points_aabb(
                                &poly.outer,
                                elevation_z - t,
                                *elevation_z,
                                &placement,
                            )
                        }
                    };
                    if let Some(pb) = b {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&pb),
                            None => pb,
                        });
                    }
                }
                acc
            }
            Entity::Ramp(ramp) => {
                let placement = self.storey_placement_for(ramp.id.as_str());
                let t = self.assembly_thickness(&ramp.type_id);
                let mut acc: Option<Aabb3> = None;
                for part in &ramp.parts {
                    let b = match part {
                        RampPart::Run {
                            path,
                            width,
                            start_z,
                            end_z,
                        } => {
                            let pts = path.sample_polyline(0.05);
                            let hw = 0.5 * width;
                            let mut expanded = Vec::with_capacity(pts.len() * 2);
                            for p in pts {
                                expanded.push([p[0] - hw, p[1] - hw]);
                                expanded.push([p[0] + hw, p[1] + hw]);
                            }
                            extruded_points_aabb(&expanded, start_z - t, *end_z, &placement)
                        }
                        RampPart::Landing {
                            geometry,
                            elevation_z,
                        } => {
                            let poly = geometry.to_polygon(0.05);
                            extruded_points_aabb(
                                &poly.outer,
                                elevation_z - t,
                                *elevation_z,
                                &placement,
                            )
                        }
                    };
                    if let Some(pb) = b {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&pb),
                            None => pb,
                        });
                    }
                }
                acc
            }
            Entity::Railing(rail) => {
                let placement = self.storey_placement_for(rail.id.as_str());
                match &rail.source {
                    RailingSource::Path { curves } => {
                        let pts = curves.iter().flat_map(|c| {
                            c.sample_polyline(0.05).into_iter().flat_map(|p| {
                                [
                                    transform_point3(p, &placement),
                                    transform_point3([p[0], p[1], p[2] + rail.height], &placement),
                                ]
                            })
                        });
                        Aabb3::from_points(pts)
                    }
                    RailingSource::Hosted { host_id, .. } => {
                        let mut b = self.world_aabb_inner(host_id.as_str(), visited)?;
                        b.max[2] += rail.height;
                        Some(b)
                    }
                }
            }
            Entity::Shaft(shaft) => {
                let placement = self.world_placement_of_frame(shaft.id.as_str());
                let poly = shaft.geometry.to_polygon(0.05);
                let z0 = self.world_z_of_storey(&shaft.base_storey_id)? + shaft.base_offset;
                let z1 = self.world_z_of_storey(&shaft.top_storey_id)? + shaft.top_offset;
                let z_rel0 = z0 - placement.position[2];
                let z_rel1 = z1 - placement.position[2];
                extruded_points_aabb(&poly.outer, z_rel0, z_rel1, &placement)
            }
            Entity::Column(col) => {
                let placement = self.storey_placement_for(col.id.as_str());
                let h = self.resolve_entity_height(entity).unwrap_or(0.0);
                let prof_box = match self.get(&col.type_id) {
                    Some(Entity::ProfileType(pt)) => pt.profile.aabb2(),
                    _ => None,
                };
                let (rx, ry) = match prof_box {
                    Some(b) => (
                        b.min[0].abs().max(b.max[0].abs()),
                        b.min[1].abs().max(b.max[1].abs()),
                    ),
                    None => (0.15, 0.15),
                };
                let r = rx.hypot(ry);
                let top = match col.top_delta {
                    Some(d) => [col.base[0] + d[0], col.base[1] + d[1]],
                    None => col.base,
                };
                let pts = [
                    [col.base[0] - r, col.base[1] - r],
                    [col.base[0] + r, col.base[1] + r],
                    [top[0] - r, top[1] - r],
                    [top[0] + r, top[1] + r],
                ];
                extruded_points_aabb(&pts, col.base_offset, col.base_offset + h, &placement)
            }
            Entity::Member(mem) => {
                let placement = self.storey_placement_for(mem.id.as_str());
                let r = match self.get(&mem.type_id) {
                    Some(Entity::ProfileType(pt)) => pt
                        .profile
                        .aabb2()
                        .map(|b| {
                            b.min[0]
                                .abs()
                                .max(b.max[0].abs())
                                .hypot(b.min[1].abs().max(b.max[1].abs()))
                        })
                        .unwrap_or(0.15),
                    _ => 0.15,
                };
                let pts = mem.curve.sample_polyline(0.05);
                let mut acc =
                    Aabb3::from_points(pts.into_iter().map(|p| transform_point3(p, &placement)))?;
                acc.min[0] -= r;
                acc.min[1] -= r;
                acc.min[2] -= r;
                acc.max[0] += r;
                acc.max[1] += r;
                acc.max[2] += r;
                Some(acc)
            }
            Entity::Footing(foot) => {
                let placement = self.storey_placement_for(foot.id.as_str());
                match &foot.geometry {
                    FootingGeometry::Point { at, depth, .. } => {
                        let r = match self.get(&foot.type_id) {
                            Some(Entity::ProfileType(pt)) => pt
                                .profile
                                .aabb2()
                                .map(|b| {
                                    b.min[0]
                                        .abs()
                                        .max(b.max[0].abs())
                                        .hypot(b.min[1].abs().max(b.max[1].abs()))
                                })
                                .unwrap_or(0.5),
                            _ => 0.5,
                        };
                        let pts = [[at[0] - r, at[1] - r], [at[0] + r, at[1] + r]];
                        extruded_points_aabb(
                            &pts,
                            foot.elevation_offset - depth,
                            foot.elevation_offset,
                            &placement,
                        )
                    }
                    FootingGeometry::Strip { curve, depth } => {
                        let w = match self.get(&foot.type_id) {
                            Some(Entity::ProfileType(pt)) => pt
                                .profile
                                .aabb2()
                                .map(|b| (b.max[0] - b.min[0]).max(b.max[1] - b.min[1]))
                                .unwrap_or(0.6),
                            _ => 0.6,
                        };
                        let hw = 0.5 * w;
                        let mut pts = Vec::new();
                        for p in curve.sample_polyline(0.05) {
                            pts.push([p[0] - hw, p[1] - hw]);
                            pts.push([p[0] + hw, p[1] + hw]);
                        }
                        extruded_points_aabb(
                            &pts,
                            foot.elevation_offset - depth,
                            foot.elevation_offset,
                            &placement,
                        )
                    }
                    FootingGeometry::Polygon { region } => {
                        let t = self.assembly_thickness(&foot.type_id);
                        let poly = region.to_polygon(0.05);
                        extruded_points_aabb(
                            &poly.outer,
                            foot.elevation_offset - t,
                            foot.elevation_offset,
                            &placement,
                        )
                    }
                }
            }
            Entity::FamilyInstance(fi) => {
                let Some(Entity::FamilyType(ft)) = self.get(&fi.type_id) else {
                    return None;
                };
                let local_box = ft.shape.local_aabb()?;
                let world_p = self.world_placement_of_family_instance(fi.id.as_str())?;
                aabb_corners_transformed(&local_box, &world_p, fi.scale, fi.mirrored)
            }
            Entity::MepSystem(sys) => self.union_children_aabb(sys.id.as_str(), visited),
            Entity::MepNode(node) => {
                let sys_id = node.parent.as_deref()?;
                let frame = self.mep_system_frame(sys_id);
                let wp = transform_point3(node.position, &frame);
                Some(Aabb3::from_point(wp))
            }
            Entity::MepSegment(seg) => {
                let sys_id = seg.parent.as_deref()?;
                let frame = self.mep_system_frame(sys_id);
                let curve = self.mep_segment_curve3(seg.id.as_str())?;
                let r = match self.get(&seg.type_id) {
                    Some(Entity::ProfileType(pt)) => pt
                        .profile
                        .aabb2()
                        .map(|b| {
                            b.min[0]
                                .abs()
                                .max(b.max[0].abs())
                                .hypot(b.min[1].abs().max(b.max[1].abs()))
                        })
                        .unwrap_or(0.05),
                    _ => 0.05,
                } + seg.insulation_thickness.unwrap_or(0.0);
                let pts = curve.sample_polyline(0.05);
                let mut acc =
                    Aabb3::from_points(pts.into_iter().map(|p| transform_point3(p, &frame)))?;
                acc.min[0] -= r;
                acc.min[1] -= r;
                acc.min[2] -= r;
                acc.max[0] += r;
                acc.max[1] += r;
                acc.max[2] += r;
                Some(acc)
            }
            Entity::Covering(cov) => {
                let placement = self.storey_placement_for(cov.id.as_str());
                let t = self.assembly_thickness(&cov.type_id);
                match &cov.surface {
                    CoveringSurface::Horizontal {
                        geometry,
                        elevation_offset,
                        extrude_up,
                    } => {
                        let poly = geometry.to_polygon(0.05);
                        let (z0, z1) = if *extrude_up {
                            (*elevation_offset, elevation_offset + t)
                        } else {
                            (elevation_offset - t, *elevation_offset)
                        };
                        extruded_points_aabb(&poly.outer, z0, z1, &placement)
                    }
                    CoveringSurface::WallFace {
                        wall_id,
                        u_start,
                        u_end,
                        z_start,
                        z_end,
                        ..
                    } => {
                        let Some(Entity::Wall(wall)) = self.get(wall_id) else {
                            return None;
                        };
                        let p0 = wall.curve.point_at_distance(*u_start);
                        let p1 = wall.curve.point_at_distance(*u_end);
                        extruded_points_aabb(
                            &[p0, p1],
                            wall.base_offset + z_start,
                            wall.base_offset + z_end,
                            &placement,
                        )
                    }
                }
            }
            Entity::Reinforcement(rebar) => {
                let placement = self.storey_placement_for(rebar.id.as_str());
                let r = 0.5 * rebar.diameter;
                match &rebar.spec {
                    RebarSpec::BarSet {
                        path, distribution, ..
                    } => {
                        let mut pts = Vec::new();
                        for c in path {
                            pts.extend(c.sample_polyline(0.05));
                        }
                        if let Some(arr) = distribution {
                            let shift = [
                                arr.direction[0]
                                    * arr.spacing
                                    * ((arr.count.saturating_sub(1)) as f64),
                                arr.direction[1]
                                    * arr.spacing
                                    * ((arr.count.saturating_sub(1)) as f64),
                                arr.direction[2]
                                    * arr.spacing
                                    * ((arr.count.saturating_sub(1)) as f64),
                            ];
                            let extra: Vec<Point3> = pts
                                .iter()
                                .map(|p| [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]])
                                .collect();
                            pts.extend(extra);
                        }
                        let mut acc = Aabb3::from_points(
                            pts.into_iter().map(|p| transform_point3(p, &placement)),
                        )?;
                        acc.min[0] -= r;
                        acc.min[1] -= r;
                        acc.min[2] -= r;
                        acc.max[0] += r;
                        acc.max[1] += r;
                        acc.max[2] += r;
                        Some(acc)
                    }
                    RebarSpec::MeshSheet {
                        geometry,
                        elevation_z,
                        ..
                    } => {
                        let poly = geometry.to_polygon(0.05);
                        extruded_points_aabb(
                            &poly.outer,
                            elevation_z - r,
                            elevation_z + r,
                            &placement,
                        )
                    }
                }
            }
            Entity::Group(grp) => {
                let mut acc: Option<Aabb3> = None;
                for mid in &grp.member_ids {
                    if let Some(mb) = self.world_aabb_inner(mid.as_str(), visited) {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&mb),
                            None => mb,
                        });
                    }
                }
                acc
            }
            Entity::Terrain(terr) => {
                let skirt = terr
                    .type_id
                    .as_deref()
                    .map(|tid| self.assembly_thickness(tid))
                    .unwrap_or(terr.base_thickness);
                terr.surface.aabb3(skirt)
            }
            Entity::SiteElement(se) => {
                let t = se
                    .type_id
                    .as_deref()
                    .map(|tid| self.assembly_thickness(tid))
                    .unwrap_or(0.1);
                let z0 = se.elevation_offset - t;
                let z1 = se.elevation_offset;
                let id_p = Placement2::default();
                match &se.geometry {
                    SiteGeometry::Area { region } => {
                        let poly = region.to_polygon(0.05);
                        extruded_points_aabb(&poly.outer, z0, z1, &id_p)
                    }
                    SiteGeometry::Corridor { path, width } => {
                        let hw = 0.5 * width;
                        let mut pts = Vec::new();
                        for c in path {
                            for p in c.sample_polyline(0.05) {
                                pts.push([p[0] - hw, p[1] - hw]);
                                pts.push([p[0] + hw, p[1] + hw]);
                            }
                        }
                        extruded_points_aabb(&pts, z0, z1, &id_p)
                    }
                }
            }
            Entity::Mass(mass) => {
                let placement = self.storey_placement_for(mass.id.as_str());
                match &mass.form {
                    MassForm::Extruded {
                        base,
                        base_offset,
                        height,
                    } => {
                        let poly = base.to_polygon(0.05);
                        extruded_points_aabb(
                            &poly.outer,
                            *base_offset,
                            base_offset + height,
                            &placement,
                        )
                    }
                    MassForm::Lofted {
                        base,
                        top,
                        base_offset,
                        height,
                    } => {
                        let a = extruded_points_aabb(
                            &base.outer,
                            *base_offset,
                            *base_offset,
                            &placement,
                        );
                        let b = extruded_points_aabb(
                            &top.outer,
                            base_offset + height,
                            base_offset + height,
                            &placement,
                        );
                        match (a, b) {
                            (Some(aa), Some(bb)) => Some(aa.union(&bb)),
                            (x, y) => x.or(y),
                        }
                    }
                    MassForm::Freeform {
                        shape,
                        placement: p3,
                    } => {
                        let local = shape.local_aabb()?;
                        let world = compose_placement2_with_placement3(&placement, p3);
                        aabb_corners_transformed(&local, &world, None, false)
                    }
                }
            }
            Entity::ModelLink(link) => {
                let frame = self.world_placement_of_frame(link.id.as_str());
                let wp = compose_placement2_with_placement3(&frame, &link.placement);
                Some(Aabb3::from_point(wp.position))
            }
        }
    }

    fn union_children_aabb(
        &self,
        parent_id: &str,
        visited: &mut BTreeSet<&'a str>,
    ) -> Option<Aabb3> {
        let mut acc: Option<Aabb3> = None;
        for child in self.children_of(parent_id) {
            if let Some(child_box) = self.world_aabb_inner(child.id(), visited) {
                acc = Some(match acc {
                    Some(cur) => cur.union(&child_box),
                    None => child_box,
                });
            }
        }
        acc
    }

    fn storey_placement_for(&self, entity_id: &str) -> Placement2 {
        self.storey_of(entity_id)
            .and_then(|sid| self.world_placement_of_storey(sid))
            .unwrap_or_else(|| self.world_placement_of_frame(entity_id))
    }

    fn assembly_thickness(&self, type_id: &str) -> f64 {
        match self.get(type_id) {
            Some(Entity::AssemblyType(at)) => at.total_thickness(),
            _ => 0.0,
        }
    }
}

fn extruded_points_aabb(
    points: &[Point2],
    z0: f64,
    z1: f64,
    placement: &Placement2,
) -> Option<Aabb3> {
    let mut acc: Option<Aabb3> = None;
    for &p in points {
        let p_low = transform_point3([p[0], p[1], z0], placement);
        let p_high = transform_point3([p[0], p[1], z1], placement);
        acc = Some(match acc {
            Some(mut cur) => {
                cur.expand_point(p_low);
                cur.expand_point(p_high);
                cur
            }
            None => {
                let mut cur = Aabb3::from_point(p_low);
                cur.expand_point(p_high);
                cur
            }
        });
    }
    acc
}

fn aabb_corners_transformed(
    local: &Aabb3,
    placement: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) -> Option<Aabb3> {
    let xs = [local.min[0], local.max[0]];
    let ys = [local.min[1], local.max[1]];
    let zs = [local.min[2], local.max[2]];
    let mut pts = Vec::with_capacity(8);
    for &x in &xs {
        for &y in &ys {
            for &z in &zs {
                pts.push(transform_point3_by_placement3(
                    [x, y, z],
                    placement,
                    scale,
                    mirrored,
                ));
            }
        }
    }
    Aabb3::from_points(pts)
}
