use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::PI;

use bimbo_schema::{
    compose_placement2_with_placement3, dist2, dist3, placement3_to_mat4, point_in_polygon,
    quat_from_z_angle, quat_identity, quat_rotate_point3, ring_signed_area, transform_point2,
    transform_point3, transform_point3_by_placement3, Aabb2, Aabb3, BimboModel, BrepFormat,
    ColumnEntity, CoveringEntity, CoveringSurface, CurtainGridEdgeRef, CurtainPanelReplacement,
    CurtainWallEntity, Curve2, Curve3, Entity, EntityId, EntityType, FamilyInstanceEntity,
    FootingEntity, FootingGeometry, GridLayoutRule, HostPlacement, LayerRole, MassEntity, MassForm,
    MassOperation, MassUsage, MaterialLayer, MemberEntity, MepNodeEntity, MepSegmentEntity,
    MeshFormat, ModelIndex, OpeningEntity, OpeningKind, OpeningPlacement, Placement2, Placement3,
    Point2, Point3, Polygon2, Profile2, RailingEntity, RailingSource, RampEntity, RampPart,
    RebarSpec, ReinforcementEntity, RoofEntity, RoofForm, SectionJustify, ShapeAsset,
    SiteElementEntity, SiteElementKind, SiteGeometry, SlabEntity, SolidPrim, SpaceEntity,
    SpaceFunction, StairEntity, StairPart, TerrainEntity, WallEntity, WallSide, EPS,
};

use crate::poly2d::{
    clip_convex_by_halfplane, ensure_ring_orientation, subtract_polygons, triangulate_polygon,
};
use crate::types::{
    GeometryQuality, InstanceMeshRef, RenderLine, RenderMesh, RenderPlan, RenderPlanOptions,
    RenderTemplate, RenderTemplateInstance,
};

const DEFAULT_COLOR: &str = "#CCCCCC";
const GRID_LINE_COLOR: &str = "#64748B";
const WINDOW_COLOR: &str = "#88CCEE";
const WINDOW_OPACITY: f64 = 0.35;
const DOOR_COLOR: &str = "#A67C52";
const DOOR_OPACITY: f64 = 0.65;
const SPACE_OPACITY: f64 = 0.22;
const PROFILE_ARC_SEGMENTS: usize = 16;

pub(crate) fn space_function_color(function: SpaceFunction) -> &'static str {
    match function {
        SpaceFunction::Living => "#FDE68A",
        SpaceFunction::Kitchen => "#FED7AA",
        SpaceFunction::Bedroom => "#BFDBFE",
        SpaceFunction::Bathroom => "#A5F3FC",
        SpaceFunction::Corridor => "#E5E7EB",
        SpaceFunction::Lobby => "#F3E8FF",
        SpaceFunction::Office => "#DDD6FE",
        SpaceFunction::Retail => "#FCE7F3",
        SpaceFunction::Technical => "#CBD5E1",
        SpaceFunction::Stairwell => "#FBCFE8",
        SpaceFunction::Elevator => "#E2E8F0",
        SpaceFunction::Parking => "#D1D5DB",
        SpaceFunction::Storage => "#E7E5E4",
        SpaceFunction::Balcony => "#BBF7D0",
        SpaceFunction::Terrace => "#DCFCE7",
        SpaceFunction::Other => "#E2E8F0",
    }
}

pub fn build_render_plan(model: &BimboModel, opts: &RenderPlanOptions) -> RenderPlan {
    build_render_plan_impl(model, opts, None)
}

/// Builds the same projection as [`build_render_plan`], restricted to the supplied entity IDs.
///
/// The filter applies to the owner entity ID of every mesh, line, and instance. Entities outside
/// the filter are still available through `ModelIndex` as dependencies, so hosts, types, storeys,
/// and shafts resolve exactly as they do in a full render plan.
pub fn build_render_plan_partial(
    model: &BimboModel,
    opts: &RenderPlanOptions,
    entity_ids: &BTreeSet<EntityId>,
) -> RenderPlan {
    build_render_plan_impl(model, opts, Some(entity_ids))
}

fn build_render_plan_impl(
    model: &BimboModel,
    opts: &RenderPlanOptions,
    entity_filter: Option<&BTreeSet<EntityId>>,
) -> RenderPlan {
    let index = ModelIndex::build(model);
    let max_err = if opts.max_chord_err.is_finite() && opts.max_chord_err > 1e-4 {
        opts.max_chord_err
    } else {
        0.01
    };

    let storey_filter: Option<BTreeSet<&str>> = opts
        .storey_ids
        .as_ref()
        .map(|ids| ids.iter().map(String::as_str).collect());

    let allowed_frames: Option<BTreeSet<&str>> = storey_filter.as_ref().map(|storey_ids| {
        let mut set = BTreeSet::new();
        for sid in storey_ids {
            set.extend(index.building_of(sid));
            set.extend(index.section_of(sid));
        }
        set
    });

    let mut meshes = Vec::new();
    let mut instances = Vec::new();
    let mut template_registry = TemplateRegistry::new(opts.quality);
    let mut template_instances = Vec::new();
    let mut lines = Vec::new();

    for entity_arc in model.entities.values() {
        let entity = entity_arc.as_ref();
        if let Some(filter) = entity_filter {
            if !filter.contains(entity.id()) {
                continue;
            }
        }
        if let Some(ref phase_id) = opts.phase_id {
            if !visible_in_phase(&index, entity, phase_id) {
                continue;
            }
        }
        match entity {
            Entity::Wall(wall) => {
                if !storey_matches(&index, wall.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_wall_mesh(&index, wall, opts.phase_id.as_deref(), max_err)
                {
                    meshes.push(mesh);
                }
            }
            Entity::Opening(opening) => {
                if !opts.include_openings || opening.kind == OpeningKind::Void {
                    continue;
                }
                if !storey_matches(&index, opening.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some((mesh, inst)) = build_opening_render(&index, opening, max_err) {
                    meshes.extend(mesh);
                    if let Some(i) = inst {
                        instances.push(i);
                    }
                }
            }
            Entity::Slab(slab) => {
                if !storey_matches(&index, slab.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_slab_mesh(&index, slab, opts.phase_id.as_deref(), max_err)
                {
                    meshes.push(mesh);
                }
            }
            Entity::Roof(roof) => {
                if !storey_matches(&index, roof.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_roof_mesh(&index, roof, opts.phase_id.as_deref(), max_err)
                {
                    meshes.push(mesh);
                }
                if let Some(inst) = build_roof_instance_ref(&index, roof) {
                    instances.push(inst);
                }
            }
            Entity::CurtainWall(cw) => {
                if !storey_matches(&index, cw.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                meshes.extend(build_curtain_wall_meshes(&index, cw, max_err));
            }
            Entity::Stair(stair) => {
                if !storey_matches(&index, stair.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_stair_mesh(&index, stair, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Ramp(ramp) => {
                if !storey_matches(&index, ramp.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_ramp_mesh(&index, ramp, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Railing(rail) => {
                if !storey_matches(&index, rail.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_railing_mesh(&index, rail, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Column(col) => {
                if !storey_matches(&index, col.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_column_mesh(&index, col) {
                    meshes.push(mesh);
                }
            }
            Entity::Member(mem) => {
                if !storey_matches(&index, mem.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_member_mesh(&index, mem, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Footing(foot) => {
                if !storey_matches(&index, foot.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_footing_mesh(&index, foot, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Space(space) => {
                if !opts.include_spaces {
                    continue;
                }
                if !storey_matches(&index, space.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_space_mesh(&index, space, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::GridAxis(axis) => {
                if !opts.include_grid {
                    continue;
                }
                let bldg_id = index.building_of(axis.id.as_str());
                if let Some(ref allowed) = allowed_frames {
                    if !axis
                        .parent
                        .as_deref()
                        .is_some_and(|id| allowed.contains(id))
                    {
                        continue;
                    }
                }
                let placement = index.world_placement_of_frame(axis.id.as_str());
                let z = frame_grid_elevation(&index, axis.id.as_str());
                let pts = axis.curve.sample_polyline(max_err);
                for pair in pts.windows(2) {
                    let start = transform_point3([pair[0][0], pair[0][1], z], &placement);
                    let end = transform_point3([pair[1][0], pair[1][1], z], &placement);
                    lines.push(RenderLine {
                        entity_id: axis.id.clone(),
                        entity_type: EntityType::GridAxis,
                        label: axis.name.clone(),
                        building_id: bldg_id.map(str::to_owned),
                        start,
                        end,
                        color: GRID_LINE_COLOR.to_owned(),
                    });
                }
            }
            Entity::FamilyInstance(fi) => {
                if !storey_matches(&index, fi.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                let Some(Entity::FamilyType(ft)) = index.get(&fi.type_id) else {
                    continue;
                };
                let Some(world_p) = index.world_placement_of_family_instance(&fi.id) else {
                    continue;
                };
                match &ft.shape {
                    ShapeAsset::Primitives { items } => {
                        meshes.extend(build_family_instance_primitives_meshes(
                            &index, fi, items, &world_p, max_err,
                        ));
                    }
                    ShapeAsset::MeshRef { .. } | ShapeAsset::BrepRef { .. } => {
                        if let Some(inst) = build_instance_mesh_ref(
                            &index,
                            fi.id.clone(),
                            &ft.shape,
                            &world_p,
                            fi.scale,
                            fi.mirrored,
                            fi.material_override_id.as_deref(),
                        ) {
                            instances.push(inst);
                        }
                    }
                }
            }
            Entity::MepSegment(seg) => {
                if !mep_segment_storey_matches(&index, seg, storey_filter.as_ref()) {
                    continue;
                }
                if opts.instanced {
                    let (seg_meshes, seg_insts) = build_mep_segment_instanced(
                        &index,
                        seg,
                        max_err,
                        opts.quality,
                        &mut template_registry,
                    );
                    meshes.extend(seg_meshes);
                    template_instances.extend(seg_insts);
                } else {
                    meshes.extend(build_mep_segment_meshes(&index, seg, max_err, opts.quality));
                }
            }
            Entity::MepNode(node) => {
                if !mep_node_storey_matches(&index, node, storey_filter.as_ref()) {
                    continue;
                }
                if opts.instanced {
                    if let Some(inst) =
                        build_mep_node_instanced(&index, node, &mut template_registry)
                    {
                        template_instances.push(inst);
                    }
                } else if let Some(mesh) = build_mep_node_mesh(&index, node, opts.quality) {
                    meshes.push(mesh);
                }
            }
            Entity::Covering(cov) => {
                if !storey_matches(&index, cov.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_covering_mesh(&index, cov, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Reinforcement(rebar) => {
                if !opts.include_rebar {
                    continue;
                }
                if !storey_matches(&index, rebar.id.as_str(), storey_filter.as_ref()) {
                    continue;
                }
                if let Some(mesh) = build_reinforcement_mesh(&index, rebar, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Terrain(terr) => {
                if storey_filter.is_some() {
                    continue;
                }
                if let Some(mesh) = build_terrain_mesh(&index, terr, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::SiteElement(se) => {
                if storey_filter.is_some() {
                    continue;
                }
                if let Some(mesh) = build_site_element_mesh(&index, se, max_err) {
                    meshes.push(mesh);
                }
            }
            Entity::Mass(mass) => {
                let mass_storey_ok = if index.storey_of(mass.id.as_str()).is_some() {
                    storey_matches(&index, mass.id.as_str(), storey_filter.as_ref())
                } else {
                    storey_filter.is_none()
                };
                if !mass_storey_ok {
                    continue;
                }
                build_mass_output(&index, mass, max_err, &mut meshes, &mut instances);
            }
            Entity::Site(_)
            | Entity::Building(_)
            | Entity::Section(_)
            | Entity::Storey(_)
            | Entity::Zone(_)
            | Entity::Shaft(_)
            | Entity::Material(_)
            | Entity::AssemblyType(_)
            | Entity::ProfileType(_)
            | Entity::OpeningType(_)
            | Entity::CurtainWallType(_)
            | Entity::StairType(_)
            | Entity::FamilyType(_)
            | Entity::MepSystem(_)
            | Entity::Group(_)
            | Entity::Phase(_)
            | Entity::ModelLink(_) => {}
        }
    }

    let mut world_aabb: Option<Aabb3> = None;
    for mesh in &meshes {
        world_aabb = Some(match world_aabb {
            Some(cur) => cur.union(&mesh.aabb),
            None => mesh.aabb,
        });
    }
    for inst in &instances {
        world_aabb = Some(match world_aabb {
            Some(cur) => cur.union(&inst.bbox),
            None => inst.bbox,
        });
    }
    for inst in &template_instances {
        world_aabb = Some(match world_aabb {
            Some(cur) => cur.union(&inst.aabb),
            None => inst.aabb,
        });
    }
    for line in &lines {
        world_aabb = Some(match world_aabb {
            Some(mut cur) => {
                cur.expand_point(line.start);
                cur.expand_point(line.end);
                cur
            }
            None => {
                let mut cur = Aabb3::from_point(line.start);
                cur.expand_point(line.end);
                cur
            }
        });
    }

    RenderPlan {
        revision: model.revision,
        meshes,
        instances,
        templates: template_registry.templates,
        template_instances,
        lines,
        world_aabb,
    }
}

// A segment has no geometry in a phase without its network or either endpoint.
// An inline device also depends on the segment that defines its placement.
pub(crate) fn visible_in_phase(index: &ModelIndex<'_>, entity: &Entity, phase: &str) -> bool {
    // Keep an element out of the issue when its storey, host or network
    // does not yet exist. Use the same rule for geometry and IFC relations.
    let mut parent = entity.parent();
    let mut seen = BTreeSet::new();
    while let Some(id) = parent {
        let Some(owner) = index.get(id) else {
            return false;
        };
        if !seen.insert(id) || !index.entity_visible_in_phase(owner, phase) {
            return false;
        }
        parent = owner.parent();
    }
    let visible = |id: &str| {
        index
            .get(id)
            .is_some_and(|e| index.entity_visible_in_phase(e, phase))
    };
    let segment_visible = |seg: &MepSegmentEntity| {
        seg.parent.as_deref().is_some_and(visible)
            && visible(&seg.start_node_id)
            && visible(&seg.end_node_id)
    };
    index.entity_visible_in_phase(entity, phase)
        && match entity {
            Entity::MepSegment(s) => segment_visible(s),
            Entity::FamilyInstance(fi) => match &fi.placement {
                HostPlacement::Inline { segment_id, .. } => {
                    matches!(index.get(segment_id), Some(Entity::MepSegment(s)) if visible(segment_id) && segment_visible(s))
                }
                HostPlacement::WallFace { wall_id, .. } => visible(wall_id),
                HostPlacement::Surface { host_id, .. } => visible(host_id),
                HostPlacement::Free { .. } => true,
            },
            _ => true,
        }
}

pub(crate) fn storey_matches(
    index: &ModelIndex<'_>,
    entity_id: &str,
    storey_filter: Option<&BTreeSet<&str>>,
) -> bool {
    let Some(filter) = storey_filter else {
        return true;
    };
    if let Some(sid) = index.storey_of(entity_id) {
        return filter.contains(sid);
    }
    if let Some(Entity::FamilyInstance(fi)) = index.get(entity_id) {
        if let HostPlacement::Inline { segment_id, .. } = &fi.placement {
            if let Some(Entity::MepSegment(seg)) = index.get(segment_id) {
                return mep_segment_storey_matches(index, seg, Some(filter));
            }
        }
    }
    false
}

// Explicit tags locate nodes, even for site services. Untagged geometry
// falls back to centreline elevation within the owning frame. The half-open
// floor interval assigns a horizontal run at a datum to the floor above.
pub(crate) fn mep_node_storey_matches(
    index: &ModelIndex<'_>,
    node: &MepNodeEntity,
    storey_filter: Option<&BTreeSet<&str>>,
) -> bool {
    let Some(filter) = storey_filter else {
        return true;
    };
    if let Some(sid) = &node.storey_id {
        return filter.contains(sid.as_str());
    }
    let Some(sys_id) = node.parent.as_deref() else {
        return false;
    };
    let wz = index.mep_system_frame(sys_id).position[2] + node.position[2];
    filter
        .iter()
        .any(|sid| overlaps_storey(index, sys_id, sid, wz, wz))
}

pub(crate) fn mep_segment_storey_matches(
    index: &ModelIndex<'_>,
    seg: &MepSegmentEntity,
    storey_filter: Option<&BTreeSet<&str>>,
) -> bool {
    let Some(filter) = storey_filter else {
        return true;
    };
    let tags = [&seg.start_node_id, &seg.end_node_id].map(|id| match index.get(id) {
        Some(Entity::MepNode(node)) => node.storey_id.as_deref(),
        _ => None,
    });
    if tags.iter().flatten().any(|sid| filter.contains(sid)) {
        return true;
    }
    if tags[0].is_some() && tags[0] == tags[1] && seg.mid_point.is_none() {
        return false;
    }

    let (Some(sys_id), Some(curve)) = (seg.parent.as_deref(), index.mep_segment_curve3(&seg.id))
    else {
        return false;
    };
    let dz = index.mep_system_frame(sys_id).position[2];
    let (lo, hi) = centerline_z_range(&curve);
    filter.iter().any(|sid| {
        // A riser can cross intermediate floors without nodes there. A tagged
        // riser belongs to those wings alone, even for building/site systems.
        (tags == [None, None]
            || tags.iter().flatten().any(|tag| {
                index.get(tag).and_then(Entity::parent) == index.get(sid).and_then(Entity::parent)
            }))
            && overlaps_storey(index, sys_id, sid, lo + dz, hi + dz)
    })
}

fn centerline_z_range(curve: &Curve3) -> (f64, f64) {
    let (a, b) = (curve.start()[2], curve.end()[2]);
    let (mut lo, mut hi) = (a.min(b), a.max(b));
    if let Curve3::Arc { mid, .. } = curve {
        lo = lo.min(mid[2]);
        hi = hi.max(mid[2]);
        if let Some((c, r, u, v, sweep)) = curve.arc3_frame() {
            // z(t) = c.z + r * (u.z cos(t) + v.z sin(t)). Test the exact
            // extrema so filtering is independent of the tessellation error.
            let peak = v[2].atan2(u[2]);
            for t in [peak, peak + PI] {
                if (t * sweep.signum()).rem_euclid(2.0 * PI) <= sweep.abs() {
                    let z = c[2] + r * (u[2] * t.cos() + v[2] * t.sin());
                    lo = lo.min(z);
                    hi = hi.max(z);
                }
            }
        }
    }
    (lo, hi)
}

fn overlaps_storey(index: &ModelIndex<'_>, sys_id: &str, sid: &str, lo: f64, hi: f64) -> bool {
    let Some(Entity::Storey(storey)) = index.get(sid) else {
        return false;
    };
    let Some(owner) = index
        .get(sys_id)
        .and_then(Entity::parent)
        .and_then(|id| index.get(id))
    else {
        return false;
    };
    let in_scope = match owner {
        Entity::Section(section) => storey.parent.as_deref() == Some(&section.id),
        Entity::Building(building) => index.building_of(sid) == Some(&building.id),
        Entity::Site(_) => true,
        _ => false,
    };
    in_scope
        && index
            .world_z_of_storey(sid)
            .is_some_and(|base| hi >= base - EPS && lo < base + storey.height - EPS)
}

struct EntityFrame {
    building_id: Option<EntityId>,
    storey_id: Option<EntityId>,
    /// World placement of the storey (includes Building * Section rotation & XYZ + Storey elevation in Z).
    placement: Placement2,
}

fn resolve_frame(index: &ModelIndex<'_>, entity_id: &str) -> EntityFrame {
    let building_id = index.building_of(entity_id).map(str::to_owned);
    let storey_id = index.storey_of(entity_id).map(str::to_owned);
    let placement = storey_id
        .as_deref()
        .and_then(|sid| index.world_placement_of_storey(sid))
        .unwrap_or_else(|| index.world_placement_of_frame(entity_id));
    EntityFrame {
        building_id,
        storey_id,
        placement,
    }
}

fn frame_grid_elevation(index: &ModelIndex<'_>, axis_id: &str) -> f64 {
    let parent_id = index.get(axis_id).and_then(Entity::parent);
    if let Some(pid) = parent_id {
        let min_child = index
            .children_of(pid)
            .iter()
            .filter_map(|e| match e {
                Entity::Storey(s) => Some(s.elevation),
                _ => None,
            })
            .min_by(f64::total_cmp);
        if let Some(z) = min_child {
            return z;
        }
    }
    if let Some(bid) = index.building_of(axis_id) {
        return index
            .children_of(bid)
            .iter()
            .filter_map(|e| match e {
                Entity::Storey(s) => Some(s.elevation),
                _ => None,
            })
            .min_by(f64::total_cmp)
            .unwrap_or(0.0);
    }
    0.0
}

#[derive(Clone, PartialEq)]
struct MeshStyle {
    material_id: Option<EntityId>,
    color: String,
    opacity: f64,
}

fn material_style_by_id(index: &ModelIndex<'_>, mat_id: &str) -> MeshStyle {
    match index.get(mat_id) {
        Some(Entity::Material(mat)) => MeshStyle {
            material_id: Some(mat.id.clone()),
            color: mat.color.clone(),
            opacity: mat.opacity,
        },
        _ => MeshStyle {
            material_id: None,
            color: DEFAULT_COLOR.to_owned(),
            opacity: 1.0,
        },
    }
}

fn primary_material(index: &ModelIndex<'_>, layers: &[MaterialLayer]) -> MeshStyle {
    let chosen = layers
        .iter()
        .find(|l| l.role == LayerRole::Structure)
        .or_else(|| layers.first());
    let Some(layer) = chosen else {
        return MeshStyle {
            material_id: None,
            color: DEFAULT_COLOR.to_owned(),
            opacity: 1.0,
        };
    };
    material_style_by_id(index, &layer.material_id)
}

fn rotate_normal_z(normal: [f64; 3], placement: &Placement2) -> [f64; 3] {
    let (sin_r, cos_r) = placement.rotation_z.sin_cos();
    [
        normal[0] * cos_r - normal[1] * sin_r,
        normal[0] * sin_r + normal[1] * cos_r,
        normal[2],
    ]
}

fn sub3(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add3(a: Point3, b: Point3) -> Point3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(a: Point3, s: f64) -> Point3 {
    [a[0] * s, a[1] * s, a[2] * s]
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

fn normalize3(v: Point3) -> Option<Point3> {
    let mag = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if mag > 1e-12 && mag.is_finite() {
        Some([v[0] / mag, v[1] / mag, v[2] / mag])
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct VertexKey {
    pos: [i64; 3],
    norm: [i32; 3],
}

fn quantize_pos(p: [f64; 3]) -> [i64; 3] {
    [
        (p[0] * 1_000_000.0).round() as i64,
        (p[1] * 1_000_000.0).round() as i64,
        (p[2] * 1_000_000.0).round() as i64,
    ]
}

fn quantize_norm(n: [f64; 3]) -> [i32; 3] {
    [
        (n[0] * 10_000.0).round() as i32,
        (n[1] * 10_000.0).round() as i32,
        (n[2] * 10_000.0).round() as i32,
    ]
}

struct MeshBuilder {
    positions: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    indices: Vec<u32>,
    vertex_map: HashMap<VertexKey, u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            vertex_map: HashMap::new(),
        }
    }

    /// Inserts or reuses a vertex keyed by quantized `(position, normal)` in deterministic insertion order.
    fn push_vertex(&mut self, pos: Point3, normal: [f64; 3]) -> Option<u32> {
        if !pos.iter().all(|v| v.is_finite()) || !normal.iter().all(|v| v.is_finite()) {
            return None;
        }
        let unit_n = normalize3(normal)?;
        let key = VertexKey {
            pos: quantize_pos(pos),
            norm: quantize_norm(unit_n),
        };
        if let Some(&idx) = self.vertex_map.get(&key) {
            return Some(idx);
        }
        let idx = u32::try_from(self.positions.len()).ok()?;
        self.positions.push(pos);
        self.normals.push(unit_n);
        self.vertex_map.insert(key, idx);
        Some(idx)
    }

    fn push_tri_indices(&mut self, i0: u32, i1: u32, i2: u32) {
        if i0 != i1 && i1 != i2 && i2 != i0 {
            self.indices.extend_from_slice(&[i0, i1, i2]);
        }
    }

    fn push_quad_indices(&mut self, i0: u32, i1: u32, i2: u32, i3: u32) {
        self.push_tri_indices(i0, i1, i2);
        self.push_tri_indices(i0, i2, i3);
    }

    fn push_quad(&mut self, verts: [Point3; 4], normal: [f64; 3]) {
        let (Some(i0), Some(i1), Some(i2), Some(i3)) = (
            self.push_vertex(verts[0], normal),
            self.push_vertex(verts[1], normal),
            self.push_vertex(verts[2], normal),
            self.push_vertex(verts[3], normal),
        ) else {
            return;
        };
        self.push_quad_indices(i0, i1, i2, i3);
    }

    fn push_triangle(&mut self, verts: [Point3; 3], normal: [f64; 3]) {
        let (Some(i0), Some(i1), Some(i2)) = (
            self.push_vertex(verts[0], normal),
            self.push_vertex(verts[1], normal),
            self.push_vertex(verts[2], normal),
        ) else {
            return;
        };
        self.push_tri_indices(i0, i1, i2);
    }

    fn push_tri_auto(&mut self, verts: [Point3; 3]) {
        let e1 = sub3(verts[1], verts[0]);
        let e2 = sub3(verts[2], verts[0]);
        if let Some(n) = normalize3(cross3(e1, e2)) {
            self.push_triangle(verts, n);
        }
    }

    fn push_quad_auto(&mut self, verts: [Point3; 4]) {
        let n1 = normalize3(cross3(sub3(verts[1], verts[0]), sub3(verts[2], verts[0])));
        let n2 = normalize3(cross3(sub3(verts[2], verts[0]), sub3(verts[3], verts[0])));
        match (n1, n2) {
            (Some(a), Some(b)) if dot3(a, b) >= 1.0 - 1e-6 => {
                let n = normalize3(add3(a, b)).unwrap_or(a);
                self.push_quad(verts, n);
            }
            _ => {
                self.push_tri_auto([verts[0], verts[1], verts[2]]);
                self.push_tri_auto([verts[0], verts[2], verts[3]]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_oriented_box(
        &mut self,
        origin_xy: Point2,
        u: Point2,
        n: Point2,
        x0: f64,
        x1: f64,
        y0: f64,
        y1: f64,
        z0: f64,
        z1: f64,
        placement: &Placement2,
    ) {
        let pt = |x: f64, y: f64, z: f64| -> Point3 {
            let lx = origin_xy[0] + u[0] * x + n[0] * y;
            let ly = origin_xy[1] + u[1] * x + n[1] * y;
            transform_point3([lx, ly, z], placement)
        };

        let p000 = pt(x0, y0, z0);
        let p100 = pt(x1, y0, z0);
        let p110 = pt(x1, y1, z0);
        let p010 = pt(x0, y1, z0);
        let p001 = pt(x0, y0, z1);
        let p101 = pt(x1, y0, z1);
        let p111 = pt(x1, y1, z1);
        let p011 = pt(x0, y1, z1);

        let n_pos_u = rotate_normal_z([u[0], u[1], 0.0], placement);
        let n_neg_u = [-n_pos_u[0], -n_pos_u[1], 0.0];
        let n_pos_n = rotate_normal_z([n[0], n[1], 0.0], placement);
        let n_neg_n = [-n_pos_n[0], -n_pos_n[1], 0.0];
        let n_pos_z = [0.0, 0.0, 1.0];
        let n_neg_z = [0.0, 0.0, -1.0];

        self.push_quad([p000, p010, p110, p100], n_neg_z);
        self.push_quad([p001, p101, p111, p011], n_pos_z);
        self.push_quad([p000, p100, p101, p001], n_neg_n);
        self.push_quad([p110, p010, p011, p111], n_pos_n);
        self.push_quad([p010, p000, p001, p011], n_neg_u);
        self.push_quad([p100, p110, p111, p101], n_pos_u);
    }

    fn finish(
        self,
        entity_id: EntityId,
        entity_type: EntityType,
        name: String,
        frame: &EntityFrame,
        style: MeshStyle,
    ) -> Option<RenderMesh> {
        if self.indices.is_empty() {
            return None;
        }
        let aabb = Aabb3::from_points(self.positions.iter().copied())?;
        Some(RenderMesh {
            entity_id,
            entity_type,
            name,
            building_id: frame.building_id.clone(),
            storey_id: frame.storey_id.clone(),
            material_id: style.material_id,
            color: style.color,
            opacity: style.opacity,
            positions: self.positions,
            normals: self.normals,
            indices: self.indices,
            aabb,
        })
    }
}

fn sort_and_dedup_stops(mut stops: Vec<f64>) -> Vec<f64> {
    stops.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::with_capacity(stops.len());
    for v in stops {
        if let Some(&last) = out.last() {
            if (v - last).abs() <= EPS {
                continue;
            }
        }
        out.push(v);
    }
    out
}

fn arc_substeps(curve: &Curve2, s0: f64, s1: f64, max_chord_err: f64) -> usize {
    match curve.arc_center_radius() {
        Some((_, r, _, sweep)) => {
            let len = curve.length().max(EPS);
            let sub_sweep = sweep.abs() * ((s1 - s0) / len);
            let err = max_chord_err.max(1e-4);
            let ratio = (1.0 - err / r.max(err)).clamp(-1.0, 1.0);
            let max_step = (2.0 * ratio.acos()).max(1e-3);
            (sub_sweep / max_step).ceil().clamp(1.0, 256.0) as usize
        }
        None => 1,
    }
}

// ---------- Wall & Opening ----------

struct WallOpeningRect {
    s0: f64,
    s1: f64,
    z0: f64,
    z1: f64,
}

fn build_wall_mesh(
    index: &ModelIndex<'_>,
    wall: &WallEntity,
    phase: Option<&str>,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::AssemblyType(at) = index.get(&wall.type_id)? else {
        return None;
    };
    let thickness = at.total_thickness();
    let wall_h = index.resolve_entity_height(&Entity::Wall(wall.clone()))?;
    let len = wall.length();
    if thickness <= EPS || wall_h <= EPS || len <= EPS {
        return None;
    }

    let (y_min, y_max) = wall.cross_axis_span(thickness);
    let frame = resolve_frame(index, wall.id.as_str());
    let z_base = wall.base_offset;
    let slant_tan = wall.slant_rad.tan();

    let openings: Vec<WallOpeningRect> = index
        .openings_of(wall.id.as_str())
        .into_iter()
        .filter(|e| phase.is_none_or(|id| index.entity_visible_in_phase(e, id)))
        .filter_map(|e| match e {
            Entity::Opening(o) => match o.placement {
                OpeningPlacement::Wall {
                    offset_along_axis,
                    sill_height,
                    width,
                    height,
                } => Some(WallOpeningRect {
                    s0: offset_along_axis,
                    s1: offset_along_axis + width,
                    z0: sill_height,
                    z1: sill_height + height,
                }),
                OpeningPlacement::Planar { .. } => None,
            },
            _ => None,
        })
        .collect();

    let (s_start, s_end) = index.wall_axis_interval(wall, phase);

    // Fast exact box when straight, unslanted, and no openings
    if matches!(wall.curve, Curve2::Line { .. })
        && wall.slant_rad.abs() <= EPS
        && openings.is_empty()
    {
        let start = wall.curve.start();
        let u = wall.curve.tangent_at_distance(0.0);
        let n = [-u[1], u[0]];
        let mut builder = MeshBuilder::new();
        builder.push_oriented_box(
            start,
            u,
            n,
            s_start,
            s_end,
            y_min,
            y_max,
            z_base,
            z_base + wall_h,
            &frame.placement,
        );
        let style = primary_material(index, &at.layers);
        return builder.finish(
            wall.id.clone(),
            EntityType::Wall,
            wall.name.clone(),
            &frame,
            style,
        );
    }

    let mut x_stops = Vec::with_capacity(2 + openings.len() * 2);
    x_stops.push(s_start);
    x_stops.push(s_end);
    let mut z_stops = Vec::with_capacity(2 + openings.len() * 2);
    z_stops.push(0.0);
    z_stops.push(wall_h);

    for o in &openings {
        x_stops.push(o.s0.clamp(s_start, s_end));
        x_stops.push(o.s1.clamp(s_start, s_end));
        z_stops.push(o.z0.clamp(0.0, wall_h));
        z_stops.push(o.z1.clamp(0.0, wall_h));
    }

    let x_stops = sort_and_dedup_stops(x_stops);
    let z_stops = sort_and_dedup_stops(z_stops);

    let is_covered = |sm: f64, zm: f64| -> bool {
        openings
            .iter()
            .any(|o| sm >= o.s0 && sm <= o.s1 && zm >= o.z0 && zm <= o.z1)
    };

    let is_line = matches!(wall.curve, Curve2::Line { .. });
    let line_p0 = wall.curve.start();
    let line_u = wall.curve.tangent_at_distance(0.0);

    let pt = |s: f64, y: f64, z: f64| -> Point3 {
        let (p, u) = if is_line {
            (
                [line_p0[0] + line_u[0] * s, line_p0[1] + line_u[1] * s],
                line_u,
            )
        } else {
            (
                wall.curve.point_at_distance(s),
                wall.curve.tangent_at_distance(s),
            )
        };
        let n = [-u[1], u[0]];
        let y_eff = y + z * slant_tan;
        transform_point3(
            [p[0] + n[0] * y_eff, p[1] + n[1] * y_eff, z_base + z],
            &frame.placement,
        )
    };

    let mut builder = MeshBuilder::new();

    for x_pair in x_stops.windows(2) {
        let (x0, x1) = (x_pair[0], x_pair[1]);
        if x1 - x0 <= EPS {
            continue;
        }
        let xm = 0.5 * (x0 + x1);
        let steps = arc_substeps(&wall.curve, x0, x1, max_chord_err);

        for z_pair in z_stops.windows(2) {
            let (z0, z1) = (z_pair[0], z_pair[1]);
            if z1 - z0 <= EPS {
                continue;
            }
            let zm = 0.5 * (z0 + z1);
            if is_covered(xm, zm) {
                continue;
            }

            let emit_bot = z0 <= EPS || is_covered(xm, z0 - 1e-4);
            let emit_top = z1 >= wall_h - EPS || is_covered(xm, z1 + 1e-4);
            let emit_start = x0 <= s_start + EPS || is_covered(x0 - 1e-4, zm);
            let emit_end = x1 >= s_end - EPS || is_covered(x1 + 1e-4, zm);

            for k in 0..steps {
                let sa = x0 + (x1 - x0) * (k as f64) / (steps as f64);
                let sb = x0 + (x1 - x0) * ((k + 1) as f64) / (steps as f64);

                let a_min_0 = pt(sa, y_min, z0);
                let b_min_0 = pt(sb, y_min, z0);
                let b_max_0 = pt(sb, y_max, z0);
                let a_max_0 = pt(sa, y_max, z0);

                let a_min_1 = pt(sa, y_min, z1);
                let b_min_1 = pt(sb, y_min, z1);
                let b_max_1 = pt(sb, y_max, z1);
                let a_max_1 = pt(sa, y_max, z1);

                // Right (-n) and Left (+n) sides
                builder.push_quad_auto([a_min_0, b_min_0, b_min_1, a_min_1]);
                builder.push_quad_auto([b_max_0, a_max_0, a_max_1, b_max_1]);

                if emit_bot {
                    builder.push_quad_auto([a_min_0, a_max_0, b_max_0, b_min_0]);
                }
                if emit_top {
                    builder.push_quad_auto([a_min_1, b_min_1, b_max_1, a_max_1]);
                }
                if emit_start && k == 0 {
                    builder.push_quad_auto([a_max_0, a_min_0, a_min_1, a_max_1]);
                }
                if emit_end && k + 1 == steps {
                    builder.push_quad_auto([b_min_0, b_max_0, b_max_1, b_min_1]);
                }
            }
        }
    }

    let style = primary_material(index, &at.layers);
    builder.finish(
        wall.id.clone(),
        EntityType::Wall,
        wall.name.clone(),
        &frame,
        style,
    )
}

fn opening_style(index: &ModelIndex<'_>, opening: &OpeningEntity) -> Option<MeshStyle> {
    if opening.kind == OpeningKind::Void {
        return None;
    }
    if let Some(ref tid) = opening.type_id {
        if let Some(Entity::OpeningType(ot)) = index.get(tid) {
            if let Some(mat_id) = ot
                .panel_material_id
                .as_ref()
                .or(ot.frame_material_id.as_ref())
            {
                return Some(material_style_by_id(index, mat_id));
            }
        }
    }
    let (color, opacity) = match opening.kind {
        OpeningKind::Window | OpeningKind::Skylight => (WINDOW_COLOR, WINDOW_OPACITY),
        OpeningKind::Door | OpeningKind::Gate => (DOOR_COLOR, DOOR_OPACITY),
        OpeningKind::Void => return None,
    };
    Some(MeshStyle {
        material_id: None,
        color: color.to_owned(),
        opacity,
    })
}

fn build_opening_render(
    index: &ModelIndex<'_>,
    opening: &OpeningEntity,
    max_chord_err: f64,
) -> Option<(Vec<RenderMesh>, Option<InstanceMeshRef>)> {
    if let (
        OpeningPlacement::Wall {
            offset_along_axis,
            sill_height,
            width,
            height,
        },
        Some(Entity::Wall(wall)),
        Some(type_id),
    ) = (
        &opening.placement,
        opening.parent.as_deref().and_then(|id| index.get(id)),
        opening.type_id.as_deref(),
    ) {
        if let Some(Entity::OpeningType(ot)) = index.get(type_id) {
            if let Some(ref fam_id) = ot.family_type_id {
                if let Some(Entity::FamilyType(ft)) = index.get(fam_id) {
                    let frame = resolve_frame(index, opening.id.as_str());
                    let wall_t = match index.get(&wall.type_id) {
                        Some(Entity::AssemblyType(at)) => at.total_thickness(),
                        _ => 0.2,
                    };
                    let (y_min, y_max) = wall.cross_axis_span(wall_t);
                    let y_mid = 0.5 * (y_min + y_max);
                    let len = wall.length();
                    let s_mid = (offset_along_axis + 0.5 * width).clamp(0.0, len);
                    let p = wall.curve.point_at_distance(s_mid);
                    let u = wall.curve.tangent_at_distance(s_mid);
                    let n = [-u[1], u[0]];
                    let base_ang = u[1].atan2(u[0]);
                    let yaw = base_ang + if opening.flip_facing { PI } else { 0.0 };
                    let local_p = Placement3 {
                        position: [
                            p[0] + n[0] * y_mid,
                            p[1] + n[1] * y_mid,
                            wall.base_offset + sill_height,
                        ],
                        rotation: quat_from_z_angle(yaw),
                    };
                    let world_p = compose_placement2_with_placement3(&frame.placement, &local_p);
                    let scale = if ft.allow_scale_override {
                        ft.shape.local_aabb().map(|lb| {
                            let bw = (lb.max[0] - lb.min[0]).max(EPS);
                            let bh = (lb.max[2] - lb.min[2]).max(EPS);
                            [width / bw, 1.0, height / bh]
                        })
                    } else {
                        None
                    };
                    let mat_override = ot
                        .panel_material_id
                        .as_deref()
                        .or(ot.frame_material_id.as_deref());
                    match &ft.shape {
                        ShapeAsset::Primitives { items } => {
                            let fallback = opening_style(index, opening)?;
                            let meshes = primitive_batches(
                                items,
                                mat_override,
                                &world_p,
                                scale,
                                opening.flip_hand,
                                max_chord_err,
                            )
                            .into_iter()
                            .filter_map(|(material, builder)| {
                                let style = material
                                    .map(|id| material_style_by_id(index, id))
                                    .unwrap_or_else(|| fallback.clone());
                                builder.finish(
                                    opening.id.clone(),
                                    EntityType::Opening,
                                    opening.name.clone(),
                                    &frame,
                                    style,
                                )
                            })
                            .collect();
                            return Some((meshes, None));
                        }
                        ShapeAsset::MeshRef { .. } | ShapeAsset::BrepRef { .. } => {
                            let inst = build_instance_mesh_ref(
                                index,
                                opening.id.clone(),
                                &ft.shape,
                                &world_p,
                                scale,
                                opening.flip_hand,
                                mat_override,
                            );
                            return Some((Vec::new(), inst));
                        }
                    }
                }
            }
        }
    }

    build_opening_mesh(index, opening, max_chord_err).map(|m| (vec![m], None))
}

fn build_opening_mesh(
    index: &ModelIndex<'_>,
    opening: &OpeningEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let style = opening_style(index, opening)?;
    let host = opening.parent.as_deref().and_then(|id| index.get(id))?;
    let frame = resolve_frame(index, opening.id.as_str());

    match (&opening.placement, host) {
        (
            OpeningPlacement::Wall {
                offset_along_axis,
                sill_height,
                width,
                height,
            },
            Entity::Wall(wall),
        ) => {
            let Entity::AssemblyType(at) = index.get(&wall.type_id)? else {
                return None;
            };
            let wall_thickness = at.total_thickness();
            let wall_h = index.resolve_entity_height(host)?;
            let len = wall.length();
            if wall_thickness <= EPS || wall_h <= EPS || len <= EPS {
                return None;
            }
            let (y_min, y_max) = wall.cross_axis_span(wall_thickness);
            let open_thickness = 0.06_f64.min(wall_thickness * 0.4);
            let y_mid = 0.5 * (y_min + y_max);
            let oy0 = y_mid - 0.5 * open_thickness;
            let oy1 = y_mid + 0.5 * open_thickness;

            let x0 = offset_along_axis.clamp(0.0, len);
            let x1 = (offset_along_axis + width).clamp(0.0, len);
            let z0 = sill_height.clamp(0.0, wall_h);
            let z1 = (sill_height + height).clamp(0.0, wall_h);

            if x1 - x0 <= EPS || z1 - z0 <= EPS || oy1 - oy0 <= EPS {
                return None;
            }

            let z_base = wall.base_offset;
            let slant_tan = wall.slant_rad.tan();
            let steps = arc_substeps(&wall.curve, x0, x1, max_chord_err);

            let pt = |s: f64, y: f64, z: f64| -> Point3 {
                let p = wall.curve.point_at_distance(s);
                let u = wall.curve.tangent_at_distance(s);
                let n = [-u[1], u[0]];
                let y_eff = y + z * slant_tan;
                transform_point3(
                    [p[0] + n[0] * y_eff, p[1] + n[1] * y_eff, z_base + z],
                    &frame.placement,
                )
            };

            let mut builder = MeshBuilder::new();
            for k in 0..steps {
                let sa = x0 + (x1 - x0) * (k as f64) / (steps as f64);
                let sb = x0 + (x1 - x0) * ((k + 1) as f64) / (steps as f64);
                let a00 = pt(sa, oy0, z0);
                let b00 = pt(sb, oy0, z0);
                let b10 = pt(sb, oy1, z0);
                let a10 = pt(sa, oy1, z0);
                let a01 = pt(sa, oy0, z1);
                let b01 = pt(sb, oy0, z1);
                let b11 = pt(sb, oy1, z1);
                let a11 = pt(sa, oy1, z1);

                builder.push_quad_auto([a00, b00, b01, a01]);
                builder.push_quad_auto([b10, a10, a11, b11]);
                builder.push_quad_auto([a00, a10, b10, b00]);
                builder.push_quad_auto([a01, b01, b11, a11]);
                if k == 0 {
                    builder.push_quad_auto([a10, a00, a01, a11]);
                }
                if k + 1 == steps {
                    builder.push_quad_auto([b00, b10, b11, b01]);
                }
            }

            builder.finish(
                opening.id.clone(),
                EntityType::Opening,
                opening.name.clone(),
                &frame,
                style,
            )
        }
        (OpeningPlacement::Planar { geometry }, Entity::Slab(slab)) => {
            let poly = geometry.to_polygon(max_chord_err);
            let mut builder = MeshBuilder::new();
            let panel_t = 0.04;
            if !extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |p| slab.top_z_at(p) - 0.02,
                panel_t,
                &frame.placement,
            ) {
                return None;
            }
            builder.finish(
                opening.id.clone(),
                EntityType::Opening,
                opening.name.clone(),
                &frame,
                style,
            )
        }
        (OpeningPlacement::Planar { geometry }, Entity::Roof(roof)) => {
            let poly = geometry.to_polygon(max_chord_err);
            let mut builder = MeshBuilder::new();
            let panel_t = 0.04;
            if !extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |_| roof.elevation_offset,
                panel_t,
                &frame.placement,
            ) {
                return None;
            }
            builder.finish(
                opening.id.clone(),
                EntityType::Opening,
                opening.name.clone(),
                &frame,
                style,
            )
        }
        _ => None,
    }
}

// ---------- Slabs, Shafts & Planar Extrusion ----------

fn extrude_sloped_polygon<F>(
    builder: &mut MeshBuilder,
    base: &Polygon2,
    cutters: &[Polygon2],
    top_z: F,
    thickness: f64,
    placement: &Placement2,
) -> bool
where
    F: Fn(Point2) -> f64,
{
    if base.outer.len() < 3 || thickness <= EPS {
        return false;
    }

    let sub = subtract_polygons(base, cutters);
    if sub.triangles.is_empty() {
        return false;
    }

    for [a, b, c] in sub.triangles {
        let za_top = top_z(a);
        let zb_top = top_z(b);
        let zc_top = top_z(c);
        let za_bot = za_top - thickness;
        let zb_bot = zb_top - thickness;
        let zc_bot = zc_top - thickness;

        builder.push_tri_auto([
            transform_point3([a[0], a[1], za_top], placement),
            transform_point3([b[0], b[1], zb_top], placement),
            transform_point3([c[0], c[1], zc_top], placement),
        ]);
        builder.push_tri_auto([
            transform_point3([a[0], a[1], za_bot], placement),
            transform_point3([c[0], c[1], zc_bot], placement),
            transform_point3([b[0], b[1], zb_bot], placement),
        ]);
    }

    for (a, b) in sub.boundary_edges {
        let za_top = top_z(a);
        let zb_top = top_z(b);
        let za_bot = za_top - thickness;
        let zb_bot = zb_top - thickness;
        let v0 = transform_point3([a[0], a[1], za_bot], placement);
        let v1 = transform_point3([b[0], b[1], zb_bot], placement);
        let v2 = transform_point3([b[0], b[1], zb_top], placement);
        let v3 = transform_point3([a[0], a[1], za_top], placement);
        builder.push_quad_auto([v0, v1, v2, v3]);
    }

    true
}

fn planar_opening_cutters(
    index: &ModelIndex<'_>,
    host_id: &str,
    phase: Option<&str>,
    max_chord_err: f64,
) -> Vec<Polygon2> {
    index
        .openings_of(host_id)
        .into_iter()
        .filter(|e| phase.is_none_or(|id| index.entity_visible_in_phase(e, id)))
        .filter_map(|e| match e {
            Entity::Opening(op) => match &op.placement {
                OpeningPlacement::Planar { geometry } => Some(geometry.to_polygon(max_chord_err)),
                OpeningPlacement::Wall { .. } => None,
            },
            _ => None,
        })
        .collect()
}

pub(crate) fn world_xy_to_storey_local(world: Point2, storey_wp: &Placement2) -> Point2 {
    let dx = world[0] - storey_wp.position[0];
    let dy = world[1] - storey_wp.position[1];
    let (sin_r, cos_r) = storey_wp.rotation_z.sin_cos();
    [dx * cos_r + dy * sin_r, -dx * sin_r + dy * cos_r]
}

// Building shafts can pass through several independently rotated sections.
pub(crate) fn polygon_in_storey(
    mut polygon: Polygon2,
    frame: &Placement2,
    storey_wp: &Placement2,
) -> Polygon2 {
    for point in polygon
        .outer
        .iter_mut()
        .chain(polygon.holes.iter_mut().flatten())
    {
        *point = world_xy_to_storey_local(transform_point2(*point, frame), storey_wp);
    }
    polygon
}

fn build_slab_mesh(
    index: &ModelIndex<'_>,
    slab: &SlabEntity,
    phase: Option<&str>,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::AssemblyType(at) = index.get(&slab.type_id)? else {
        return None;
    };
    let thickness = at.total_thickness();
    if thickness <= EPS {
        return None;
    }
    let frame = resolve_frame(index, slab.id.as_str());
    let poly = slab.geometry.to_polygon(max_chord_err);

    let mut cutters = planar_opening_cutters(index, slab.id.as_str(), phase, max_chord_err);
    cutters.extend(index.shaft_cutters_for_slab(slab, phase, max_chord_err));

    let mut builder = MeshBuilder::new();
    if !extrude_sloped_polygon(
        &mut builder,
        &poly,
        &cutters,
        |p| slab.top_z_at(p),
        thickness,
        &frame.placement,
    ) {
        return None;
    }
    let style = primary_material(index, &at.layers);
    builder.finish(
        slab.id.clone(),
        EntityType::Slab,
        slab.name.clone(),
        &frame,
        style,
    )
}

fn build_space_mesh(
    index: &ModelIndex<'_>,
    space: &SpaceEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    if space.height <= EPS {
        return None;
    }
    let frame = resolve_frame(index, space.id.as_str());
    let poly = space.geometry.to_polygon(max_chord_err);
    let z_top = space.base_offset + space.height;

    let mut builder = MeshBuilder::new();
    if !extrude_sloped_polygon(
        &mut builder,
        &poly,
        &[],
        |_| z_top,
        space.height,
        &frame.placement,
    ) {
        return None;
    }
    builder.finish(
        space.id.clone(),
        EntityType::Space,
        space.name.clone(),
        &frame,
        MeshStyle {
            material_id: None,
            color: space_function_color(space.function).to_owned(),
            opacity: SPACE_OPACITY,
        },
    )
}

// ---------- Roof ----------

struct RoofPlane {
    // z_rel(x, y) = a * x + b * y + c
    a: f64,
    b: f64,
    c: f64,
}

impl RoofPlane {
    fn eval(&self, p: Point2) -> f64 {
        self.a * p[0] + self.b * p[1] + self.c
    }
}

fn offset_ccw_ring_with_overhangs(ring: &[Point2], overhangs: &[f64]) -> Vec<Point2> {
    let n = ring.len();
    if n < 3 {
        return ring.to_vec();
    }
    let mut lines: Vec<(Point2, Point2)> = Vec::with_capacity(n);
    for i in 0..n {
        let p0 = ring[i];
        let p1 = ring[(i + 1) % n];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = dx.hypot(dy).max(EPS);
        let out_n = [dy / len, -dx / len];
        let oh = overhangs.get(i).copied().unwrap_or(0.0).max(0.0);
        lines.push((
            [p0[0] + out_n[0] * oh, p0[1] + out_n[1] * oh],
            [dx / len, dy / len],
        ));
    }

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let (p0, d0) = lines[prev];
        let (p1, d1) = lines[i];
        let denom = d0[0] * d1[1] - d0[1] * d1[0];
        if denom.abs() > 1e-6 {
            let qpx = p1[0] - p0[0];
            let qpy = p1[1] - p0[1];
            let t = (qpx * d1[1] - qpy * d1[0]) / denom;
            out.push([p0[0] + t * d0[0], p0[1] + t * d0[1]]);
        } else {
            out.push(p1);
        }
    }
    out
}

fn build_roof_mesh(
    index: &ModelIndex<'_>,
    roof: &RoofEntity,
    phase: Option<&str>,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::AssemblyType(at) = index.get(&roof.type_id)? else {
        return None;
    };
    let thickness = at.total_thickness();
    if thickness <= EPS {
        return None;
    }
    let frame = resolve_frame(index, roof.id.as_str());
    let style = primary_material(index, &at.layers);
    let mut builder = MeshBuilder::new();

    match &roof.form {
        RoofForm::Facets { planes } => {
            for facet in planes {
                if facet.vertices.len() < 3 {
                    continue;
                }
                // Compute Newell normal
                let mut n = [0.0, 0.0, 0.0];
                let m = facet.vertices.len();
                for i in 0..m {
                    let a = facet.vertices[i];
                    let b = facet.vertices[(i + 1) % m];
                    n[0] += (a[1] - b[1]) * (a[2] + b[2]);
                    n[1] += (a[2] - b[2]) * (a[0] + b[0]);
                    n[2] += (a[0] - b[0]) * (a[1] + b[1]);
                }
                let Some(mut normal) = normalize3(n) else {
                    continue;
                };
                if normal[2] < 0.0 {
                    normal = [-normal[0], -normal[1], -normal[2]];
                }
                let origin = facet.vertices[0];
                let ref_vec = if normal[2].abs() < 0.9 {
                    [0.0, 0.0, 1.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let Some(u) = normalize3(cross3(ref_vec, normal)) else {
                    continue;
                };
                let v = cross3(normal, u);

                let pts2d: Vec<Point2> = facet
                    .vertices
                    .iter()
                    .map(|&pt| {
                        let d = sub3(pt, origin);
                        [dot3(d, u), dot3(d, v)]
                    })
                    .collect();
                let poly2 = Polygon2 {
                    outer: ensure_ring_orientation(pts2d, true),
                    holes: Vec::new(),
                };
                let tris = triangulate_polygon(&poly2);
                let lift = |p2: Point2, dz: f64| -> Point3 {
                    let p3 = add3(origin, add3(scale3(u, p2[0]), scale3(v, p2[1])));
                    transform_point3([p3[0], p3[1], p3[2] + dz], &frame.placement)
                };

                for [a, b, c] in tris {
                    builder.push_tri_auto([lift(a, 0.0), lift(b, 0.0), lift(c, 0.0)]);
                    builder.push_tri_auto([
                        lift(a, -thickness),
                        lift(c, -thickness),
                        lift(b, -thickness),
                    ]);
                }
                let outer_ccw = ensure_ring_orientation(poly2.outer, true);
                for i in 0..outer_ccw.len() {
                    let a = outer_ccw[i];
                    let b = outer_ccw[(i + 1) % outer_ccw.len()];
                    builder.push_quad_auto([
                        lift(a, -thickness),
                        lift(b, -thickness),
                        lift(b, 0.0),
                        lift(a, 0.0),
                    ]);
                }
            }
        }
        RoofForm::Footprint {
            geometry,
            default_slope_rad,
            default_overhang,
            edge_overrides,
        } => {
            let base_poly = geometry.to_polygon(max_chord_err);
            let outer_ccw = ensure_ring_orientation(base_poly.outer.clone(), true);
            let n = outer_ccw.len();
            if n < 3 {
                return None;
            }

            let mut overhangs = vec![*default_overhang; n];
            let mut slopes = vec![*default_slope_rad; n];
            let mut gables = vec![false; n];

            // Map edge overrides onto polygon edges (exact when Polygon, matched for Curved).
            if matches!(geometry, bimbo_schema::Region2::Polygon(_)) {
                for ov in edge_overrides {
                    if ov.edge_index < n {
                        if let Some(oh) = ov.overhang {
                            overhangs[ov.edge_index] = oh;
                        }
                        if let Some(sr) = ov.slope_rad {
                            slopes[ov.edge_index] = sr;
                        }
                        gables[ov.edge_index] = ov.is_gable;
                    }
                }
            }

            let eave_outer = offset_ccw_ring_with_overhangs(&outer_ccw, &overhangs);
            let eave_poly = Polygon2 {
                outer: ensure_ring_orientation(eave_outer.clone(), true),
                holes: base_poly.holes,
            };

            let cutters = planar_opening_cutters(index, roof.id.as_str(), phase, max_chord_err);
            let sub = subtract_polygons(&eave_poly, &cutters);
            if sub.triangles.is_empty() {
                return None;
            }

            // Build slope planes for non-gable edges with positive slope
            let mut planes: Vec<RoofPlane> = Vec::new();
            for i in 0..n {
                if gables[i] || slopes[i] <= EPS {
                    continue;
                }
                let p0 = eave_outer[i];
                let p1 = eave_outer[(i + 1) % n];
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let len = dx.hypot(dy);
                if len <= EPS {
                    continue;
                }
                // Inward normal for CCW ring is [-dy/len, dx/len]
                let in_nx = -dy / len;
                let in_ny = dx / len;
                let tan_s = slopes[i].tan();
                let a = in_nx * tan_s;
                let b = in_ny * tan_s;
                let c = -(a * p0[0] + b * p0[1]);
                planes.push(RoofPlane { a, b, c });
            }

            if planes.is_empty() {
                // Flat roof
                extrude_sloped_polygon(
                    &mut builder,
                    &eave_poly,
                    &cutters,
                    |_| roof.elevation_offset,
                    thickness,
                    &frame.placement,
                );
            } else {
                // Partition each triangle across the lower-envelope slope planes
                for (pi, plane_i) in planes.iter().enumerate() {
                    for &tri in &sub.triangles {
                        let mut cell = tri.to_vec();
                        for (pj, plane_j) in planes.iter().enumerate() {
                            if pi == pj {
                                continue;
                            }
                            // Keep z_i <= z_j => (a_i - a_j)*x + (b_i - b_j)*y + (c_i - c_j) <= 0
                            // Use deterministic tie-breaker when planes coincide
                            let da = plane_i.a - plane_j.a;
                            let db = plane_i.b - plane_j.b;
                            let dc = plane_i.c - plane_j.c;
                            if da.abs() < 1e-12 && db.abs() < 1e-12 && dc.abs() < 1e-12 {
                                if pj < pi {
                                    cell.clear();
                                    break;
                                }
                                continue;
                            }
                            cell = clip_convex_by_halfplane(&cell, da, db, dc);
                            if cell.is_empty() {
                                break;
                            }
                        }
                        if cell.len() < 3 {
                            continue;
                        }
                        for k in 1..(cell.len() - 1) {
                            let (p0, p1, p2) = (cell[0], cell[k], cell[k + 1]);
                            let cross = (p1[0] - p0[0]) * (p2[1] - p0[1])
                                - (p1[1] - p0[1]) * (p2[0] - p0[0]);
                            let (a, b, c) = if cross >= 0.0 {
                                (p0, p1, p2)
                            } else {
                                (p0, p2, p1)
                            };
                            let z_top_a = roof.elevation_offset + plane_i.eval(a);
                            let z_top_b = roof.elevation_offset + plane_i.eval(b);
                            let z_top_c = roof.elevation_offset + plane_i.eval(c);

                            builder.push_tri_auto([
                                transform_point3([a[0], a[1], z_top_a], &frame.placement),
                                transform_point3([b[0], b[1], z_top_b], &frame.placement),
                                transform_point3([c[0], c[1], z_top_c], &frame.placement),
                            ]);
                            builder.push_tri_auto([
                                transform_point3(
                                    [a[0], a[1], z_top_a - thickness],
                                    &frame.placement,
                                ),
                                transform_point3(
                                    [c[0], c[1], z_top_c - thickness],
                                    &frame.placement,
                                ),
                                transform_point3(
                                    [b[0], b[1], z_top_b - thickness],
                                    &frame.placement,
                                ),
                            ]);
                        }
                    }
                }

                // Side fascia / gable edges along boundary of eave_poly \ cutters
                let eval_roof_z = |p: Point2| -> f64 {
                    let rel = planes
                        .iter()
                        .map(|pl| pl.eval(p))
                        .min_by(f64::total_cmp)
                        .unwrap_or(0.0);
                    roof.elevation_offset + rel
                };
                for (a, b) in sub.boundary_edges {
                    let mut ts = vec![0.0_f64, 1.0_f64];
                    let dx = b[0] - a[0];
                    let dy = b[1] - a[1];
                    for i in 0..planes.len() {
                        for j in (i + 1)..planes.len() {
                            let da = planes[i].a - planes[j].a;
                            let db = planes[i].b - planes[j].b;
                            let dc = planes[i].c - planes[j].c;
                            let denom = da * dx + db * dy;
                            if denom.abs() > 1e-9 {
                                let t = -(da * a[0] + db * a[1] + dc) / denom;
                                if t > 1e-6 && t < 1.0 - 1e-6 {
                                    ts.push(t);
                                }
                            }
                        }
                    }
                    ts.sort_by(f64::total_cmp);
                    let ts = sort_and_dedup_stops(ts);
                    for w in ts.windows(2) {
                        let pa = [a[0] + w[0] * dx, a[1] + w[0] * dy];
                        let pb = [a[0] + w[1] * dx, a[1] + w[1] * dy];
                        if dist2(pa, pb) <= 1e-7 {
                            continue;
                        }
                        let za_top = eval_roof_z(pa);
                        let zb_top = eval_roof_z(pb);
                        builder.push_quad_auto([
                            transform_point3([pa[0], pa[1], za_top - thickness], &frame.placement),
                            transform_point3([pb[0], pb[1], zb_top - thickness], &frame.placement),
                            transform_point3([pb[0], pb[1], zb_top], &frame.placement),
                            transform_point3([pa[0], pa[1], za_top], &frame.placement),
                        ]);
                    }
                }
            }
        }
        RoofForm::Freeform { shape } => {
            if let ShapeAsset::Primitives { items } = shape {
                let placement = Placement3 {
                    position: [
                        frame.placement.position[0],
                        frame.placement.position[1],
                        frame.placement.position[2] + roof.elevation_offset,
                    ],
                    rotation: quat_from_z_angle(frame.placement.rotation_z),
                };
                for item in items {
                    push_solid_prim(&mut builder, item, &placement, None, false, max_chord_err);
                }
            }
        }
    }

    builder.finish(
        roof.id.clone(),
        EntityType::Roof,
        roof.name.clone(),
        &frame,
        style,
    )
}

// ---------- Profile Sweep & CurtainWall / Column / Member / Footing / Railing ----------

fn profile_polygon_with_justify(
    profile: &Profile2,
    justify: SectionJustify,
    roll_rad: f64,
) -> Polygon2 {
    profile_polygon_with_justify_segments(profile, justify, roll_rad, PROFILE_ARC_SEGMENTS)
}

fn profile_polygon_with_justify_segments(
    profile: &Profile2,
    justify: SectionJustify,
    roll_rad: f64,
    arc_segments: usize,
) -> Polygon2 {
    let mut poly = profile.to_polygon(arc_segments);
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &p in &poly.outer {
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let dy = match justify {
        SectionJustify::Center => 0.0,
        SectionJustify::Top => {
            if max_y.is_finite() {
                -max_y
            } else {
                0.0
            }
        }
        SectionJustify::Bottom => {
            if min_y.is_finite() {
                -min_y
            } else {
                0.0
            }
        }
    };
    let (sin_r, cos_r) = roll_rad.sin_cos();
    let xform = |p: Point2| -> Point2 {
        let px = p[0];
        let py = p[1] + dy;
        [px * cos_r - py * sin_r, px * sin_r + py * cos_r]
    };
    poly.outer = poly.outer.into_iter().map(xform).collect();
    for hole in &mut poly.holes {
        for p in hole.iter_mut() {
            *p = xform(*p);
        }
    }
    poly
}

fn rotate_vec_rodrigues(v: Point3, axis: Point3, cos_a: f64, sin_a: f64) -> Point3 {
    let term1 = scale3(v, cos_a);
    let term2 = scale3(cross3(axis, v), sin_a);
    let term3 = scale3(axis, dot3(axis, v) * (1.0 - cos_a));
    add3(term1, add3(term2, term3))
}

fn sweep_profile_along_polyline(
    builder: &mut MeshBuilder,
    poly: &Polygon2,
    pts: &[Point3],
    placement: &Placement2,
) {
    sweep_profile_along_polyline_with_smoothing(builder, poly, pts, placement, false);
}

fn sweep_profile_along_polyline_with_smoothing(
    builder: &mut MeshBuilder,
    poly: &Polygon2,
    pts: &[Point3],
    placement: &Placement2,
    smooth_outer: bool,
) {
    if pts.len() < 2 || poly.outer.len() < 3 {
        return;
    }

    let m = pts.len();
    let mut tangents: Vec<Point3> = Vec::with_capacity(m);
    for i in 0..m {
        let t = if i == 0 {
            normalize3(sub3(pts[1], pts[0]))
        } else if i + 1 == m {
            normalize3(sub3(pts[m - 1], pts[m - 2]))
        } else {
            let t_prev = normalize3(sub3(pts[i], pts[i - 1]));
            let t_next = normalize3(sub3(pts[i + 1], pts[i]));
            match (t_prev, t_next) {
                (Some(a), Some(b)) => normalize3(add3(a, b)).or(Some(a)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                _ => None,
            }
        };
        tangents.push(t.unwrap_or([1.0, 0.0, 0.0]));
    }

    let t0 = tangents[0];
    let up_ref = if t0[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let mut right = normalize3(cross3(up_ref, t0)).unwrap_or([0.0, 1.0, 0.0]);
    let mut up = normalize3(cross3(t0, right)).unwrap_or([0.0, 0.0, 1.0]);

    let mut frames: Vec<(Point3, Point3)> = Vec::with_capacity(m);
    frames.push((right, up));

    for i in 1..m {
        let t_prev = tangents[i - 1];
        let t_cur = tangents[i];
        let axis_raw = cross3(t_prev, t_cur);
        let sin_a = dot3(axis_raw, axis_raw).sqrt();
        if sin_a > 1e-9 {
            let axis = scale3(axis_raw, 1.0 / sin_a);
            let cos_a = dot3(t_prev, t_cur).clamp(-1.0, 1.0);
            right = rotate_vec_rodrigues(right, axis, cos_a, sin_a);
        }
        // Re-orthonormalize against t_cur
        right = normalize3(sub3(right, scale3(t_cur, dot3(right, t_cur)))).unwrap_or(right);
        up = normalize3(cross3(t_cur, right)).unwrap_or(up);
        frames.push((right, up));
    }

    let map_ring = |ring: &[Point2], k: usize| -> Vec<Point3> {
        let (r_k, u_k) = frames[k];
        let base = pts[k];
        ring.iter()
            .map(|&p| {
                let local = add3(base, add3(scale3(r_k, p[0]), scale3(u_k, p[1])));
                transform_point3(local, placement)
            })
            .collect()
    };

    let outer_ccw = ensure_ring_orientation(poly.outer.clone(), true);
    let mut all_rings = Vec::with_capacity(1 + poly.holes.len());
    all_rings.push(outer_ccw);
    for hole in &poly.holes {
        if hole.len() >= 3 {
            all_rings.push(ensure_ring_orientation(hole.clone(), false));
        }
    }

    for (ring_idx, ring) in all_rings.iter().enumerate() {
        let rn = ring.len();
        if smooth_outer && ring_idx == 0 {
            let cx = ring.iter().map(|p| p[0]).sum::<f64>() / (rn as f64);
            let cy = ring.iter().map(|p| p[1]).sum::<f64>() / (rn as f64);
            let map_smooth_ring = |b: &mut MeshBuilder, k: usize| -> Option<Vec<u32>> {
                let (r_k, u_k) = frames[k];
                let base = pts[k];
                let mut indices = Vec::with_capacity(rn);
                for &p in ring {
                    let pos_local = add3(base, add3(scale3(r_k, p[0]), scale3(u_k, p[1])));
                    let pos_world = transform_point3(pos_local, placement);
                    let rad_local = add3(scale3(r_k, p[0] - cx), scale3(u_k, p[1] - cy));
                    let norm_world = normalize3(rotate_normal_z(rad_local, placement))?;
                    let vi = b.push_vertex(pos_world, norm_world)?;
                    indices.push(vi);
                }
                Some(indices)
            };
            if let Some(mut prev_idx) = map_smooth_ring(builder, 0) {
                for k in 1..m {
                    let Some(cur_idx) = map_smooth_ring(builder, k) else {
                        break;
                    };
                    for i in 0..rn {
                        let next = (i + 1) % rn;
                        builder.push_quad_indices(
                            prev_idx[i],
                            prev_idx[next],
                            cur_idx[next],
                            cur_idx[i],
                        );
                    }
                    prev_idx = cur_idx;
                }
            }
        } else {
            let mut prev_pts = map_ring(ring, 0);
            for k in 1..m {
                let cur_pts = map_ring(ring, k);
                for i in 0..rn {
                    let next = (i + 1) % rn;
                    builder.push_quad_auto([
                        prev_pts[i],
                        prev_pts[next],
                        cur_pts[next],
                        cur_pts[i],
                    ]);
                }
                prev_pts = cur_pts;
            }
        }
    }

    // End caps (flat sharp normals)
    let tris = triangulate_polygon(poly);
    let map_pt = |p: Point2, k: usize| -> Point3 {
        let (r_k, u_k) = frames[k];
        let local = add3(pts[k], add3(scale3(r_k, p[0]), scale3(u_k, p[1])));
        transform_point3(local, placement)
    };
    for [a, b, c] in tris {
        builder.push_tri_auto([map_pt(a, 0), map_pt(c, 0), map_pt(b, 0)]);
        builder.push_tri_auto([map_pt(a, m - 1), map_pt(b, m - 1), map_pt(c, m - 1)]);
    }
}

fn grid_rule_stops(rule: &GridLayoutRule, total: f64, added: &[f64]) -> Vec<f64> {
    let mut stops = vec![0.0, total];
    match *rule {
        GridLayoutRule::FixedDistance { spacing } if spacing > EPS => {
            let mut s = spacing;
            while s < total - EPS {
                stops.push(s);
                s += spacing;
            }
        }
        GridLayoutRule::FixedCount { count } if count > 1 => {
            for i in 1..count {
                stops.push(total * f64::from(i) / f64::from(count));
            }
        }
        GridLayoutRule::MaxSpacing { max } if max > EPS => {
            let count = (total / max).ceil().max(1.0) as usize;
            for i in 1..count {
                stops.push(total * (i as f64) / (count as f64));
            }
        }
        _ => {}
    }
    for &a in added {
        if a > EPS && a < total - EPS {
            stops.push(a);
        }
    }
    sort_and_dedup_stops(stops)
}

fn build_curtain_wall_meshes(
    index: &ModelIndex<'_>,
    cw: &CurtainWallEntity,
    max_chord_err: f64,
) -> Vec<RenderMesh> {
    let Some(Entity::CurtainWallType(cwt)) = index.get(&cw.type_id) else {
        return Vec::new();
    };
    let Some(cw_h) = index.resolve_entity_height(&Entity::CurtainWall(cw.clone())) else {
        return Vec::new();
    };
    let len = cw.curve.length();
    if len <= EPS || cw_h <= EPS {
        return Vec::new();
    }

    let frame = resolve_frame(index, cw.id.as_str());
    let u_stops = grid_rule_stops(&cwt.u_grid, len, &cw.overrides.added_u);
    let v_stops = grid_rule_stops(&cwt.v_grid, cw_h, &cw.overrides.added_v);
    let removed: BTreeSet<(usize, usize, bool)> = cw
        .overrides
        .removed_mullions
        .iter()
        .map(|r| (r.u_index, r.v_index, r.vertical))
        .collect();

    let mut builders: BTreeMap<Option<EntityId>, (MeshStyle, MeshBuilder)> = BTreeMap::new();
    fn get_builder(
        builders: &mut BTreeMap<Option<EntityId>, (MeshStyle, MeshBuilder)>,
        style: MeshStyle,
    ) -> &mut MeshBuilder {
        let key = style.material_id.clone();
        &mut builders
            .entry(key)
            .or_insert_with(|| (style, MeshBuilder::new()))
            .1
    }

    // Vertical mullions
    if let Some(Entity::ProfileType(mull_pt)) = index.get(&cwt.mullion_profile_id) {
        let mull_style = material_style_by_id(index, &mull_pt.material_id);
        let mull_poly = mull_pt.profile.to_polygon(PROFILE_ARC_SEGMENTS);
        let bld = get_builder(&mut builders, mull_style);
        for (ui, &us) in u_stops.iter().enumerate() {
            let p = cw.curve.point_at_distance(us);
            let u = cw.curve.tangent_at_distance(us);
            let n = [-u[1], u[0]];
            let rot_poly = rotate_polygon2(&mull_poly, u[1].atan2(u[0]));
            let shifted_poly = Polygon2 {
                outer: rot_poly
                    .outer
                    .into_iter()
                    .map(|q| [p[0] + q[0], p[1] + q[1]])
                    .collect(),
                holes: rot_poly
                    .holes
                    .into_iter()
                    .map(|h| h.into_iter().map(|q| [p[0] + q[0], p[1] + q[1]]).collect())
                    .collect(),
            };
            let _ = n;
            for (vi, vp) in v_stops.windows(2).enumerate() {
                if removed.contains(&(ui, vi, true)) {
                    continue;
                }
                let z_top = cw.base_offset + vp[1];
                let h = vp[1] - vp[0];
                if h > EPS {
                    extrude_sloped_polygon(bld, &shifted_poly, &[], |_| z_top, h, &frame.placement);
                }
            }
        }
    }

    // Horizontal transoms
    if let Some(Entity::ProfileType(trans_pt)) = index.get(&cwt.transom_profile_id) {
        let trans_style = material_style_by_id(index, &trans_pt.material_id);
        let trans_poly =
            profile_polygon_with_justify(&trans_pt.profile, SectionJustify::Center, 0.0);
        let bld = get_builder(&mut builders, trans_style);
        for (vi, &vz) in v_stops.iter().enumerate() {
            let z = cw.base_offset + vz;
            for (ui, up) in u_stops.windows(2).enumerate() {
                if removed.contains(&(ui, vi, false)) {
                    continue;
                }
                let steps = arc_substeps(&cw.curve, up[0], up[1], max_chord_err);
                let mut pts3 = Vec::with_capacity(steps + 1);
                for k in 0..=steps {
                    let s = up[0] + (up[1] - up[0]) * (k as f64) / (steps as f64);
                    let p2 = cw.curve.point_at_distance(s);
                    pts3.push([p2[0], p2[1], z]);
                }
                sweep_profile_along_polyline_with_smoothing(
                    bld,
                    &trans_poly,
                    &pts3,
                    &frame.placement,
                    matches!(trans_pt.profile, Profile2::Circle { .. }),
                );
            }
        }
    }

    // Panels
    let default_panel_asm = match index.get(&cwt.panel_assembly_id) {
        Some(Entity::AssemblyType(at)) => Some(at),
        _ => None,
    };
    let panel_ov_map: BTreeMap<(usize, usize), &CurtainPanelReplacement> = cw
        .overrides
        .panel_overrides
        .iter()
        .map(|po| ((po.u_index, po.v_index), &po.replacement))
        .collect();

    for (ui, up) in u_stops.windows(2).enumerate() {
        let (u0, u1) = (up[0], up[1]);
        if u1 - u0 <= EPS {
            continue;
        }
        let steps = arc_substeps(&cw.curve, u0, u1, max_chord_err);
        for (vi, vp) in v_stops.windows(2).enumerate() {
            let (v0, v1) = (vp[0], vp[1]);
            if v1 - v0 <= EPS {
                continue;
            }
            let (thickness, style) = match panel_ov_map.get(&(ui, vi)) {
                Some(CurtainPanelReplacement::Empty) => continue,
                Some(CurtainPanelReplacement::Assembly { assembly_id }) => {
                    match index.get(assembly_id) {
                        Some(Entity::AssemblyType(at)) => (
                            at.total_thickness().max(0.02),
                            primary_material(index, &at.layers),
                        ),
                        _ => continue,
                    }
                }
                Some(CurtainPanelReplacement::Opening { opening_type_id }) => {
                    let st = match index.get(opening_type_id) {
                        Some(Entity::OpeningType(ot)) => ot
                            .panel_material_id
                            .as_ref()
                            .or(ot.frame_material_id.as_ref())
                            .map(|mid| material_style_by_id(index, mid))
                            .unwrap_or_else(|| MeshStyle {
                                material_id: None,
                                color: WINDOW_COLOR.to_owned(),
                                opacity: WINDOW_OPACITY,
                            }),
                        _ => MeshStyle {
                            material_id: None,
                            color: WINDOW_COLOR.to_owned(),
                            opacity: WINDOW_OPACITY,
                        },
                    };
                    (0.04, st)
                }
                None => match default_panel_asm {
                    Some(at) => (
                        at.total_thickness().max(0.02),
                        primary_material(index, &at.layers),
                    ),
                    None => continue,
                },
            };

            let half_t = 0.5 * thickness;
            let z0 = cw.base_offset + v0;
            let z1 = cw.base_offset + v1;
            let bld = get_builder(&mut builders, style);

            let pt = |s: f64, y: f64, z: f64| -> Point3 {
                let p = cw.curve.point_at_distance(s);
                let u = cw.curve.tangent_at_distance(s);
                let n = [-u[1], u[0]];
                transform_point3([p[0] + n[0] * y, p[1] + n[1] * y, z], &frame.placement)
            };

            for k in 0..steps {
                let sa = u0 + (u1 - u0) * (k as f64) / (steps as f64);
                let sb = u0 + (u1 - u0) * ((k + 1) as f64) / (steps as f64);
                let a00 = pt(sa, -half_t, z0);
                let b00 = pt(sb, -half_t, z0);
                let b10 = pt(sb, half_t, z0);
                let a10 = pt(sa, half_t, z0);
                let a01 = pt(sa, -half_t, z1);
                let b01 = pt(sb, -half_t, z1);
                let b11 = pt(sb, half_t, z1);
                let a11 = pt(sa, half_t, z1);

                bld.push_quad_auto([a00, b00, b01, a01]);
                bld.push_quad_auto([b10, a10, a11, b11]);
                bld.push_quad_auto([a00, a10, b10, b00]);
                bld.push_quad_auto([a01, b01, b11, a11]);
                if k == 0 {
                    bld.push_quad_auto([a10, a00, a01, a11]);
                }
                if k + 1 == steps {
                    bld.push_quad_auto([b00, b10, b11, b01]);
                }
            }
        }
    }

    let _ = CurtainGridEdgeRef {
        u_index: 0,
        v_index: 0,
        vertical: true,
    };

    builders
        .into_values()
        .filter_map(|(style, bld)| {
            bld.finish(
                cw.id.clone(),
                EntityType::CurtainWall,
                cw.name.clone(),
                &frame,
                style,
            )
        })
        .collect()
}

fn rotate_polygon2(poly: &Polygon2, angle: f64) -> Polygon2 {
    let (sin_r, cos_r) = angle.sin_cos();
    let rot = |p: Point2| -> Point2 { [p[0] * cos_r - p[1] * sin_r, p[0] * sin_r + p[1] * cos_r] };
    Polygon2 {
        outer: poly.outer.iter().copied().map(rot).collect(),
        holes: poly
            .holes
            .iter()
            .map(|h| h.iter().copied().map(rot).collect())
            .collect(),
    }
}

fn build_column_mesh(index: &ModelIndex<'_>, col: &ColumnEntity) -> Option<RenderMesh> {
    let Entity::ProfileType(pt) = index.get(&col.type_id)? else {
        return None;
    };
    let height = index.resolve_entity_height(&Entity::Column(col.clone()))?;
    if height <= EPS {
        return None;
    }

    let frame = resolve_frame(index, col.id.as_str());
    let style = material_style_by_id(index, &pt.material_id);
    let poly = rotate_polygon2(&pt.profile.to_polygon(PROFILE_ARC_SEGMENTS), col.rotation_z);
    let dx_top = col.top_delta.map_or(0.0, |d| d[0]);
    let dy_top = col.top_delta.map_or(0.0, |d| d[1]);
    let z_bot = col.base_offset;
    let z_top = col.base_offset + height;

    let mut builder = MeshBuilder::new();
    let tris = triangulate_polygon(&poly);
    let bot_pt = |p: Point2| -> Point3 {
        transform_point3(
            [col.base[0] + p[0], col.base[1] + p[1], z_bot],
            &frame.placement,
        )
    };
    let top_pt = |p: Point2| -> Point3 {
        transform_point3(
            [
                col.base[0] + dx_top + p[0],
                col.base[1] + dy_top + p[1],
                z_top,
            ],
            &frame.placement,
        )
    };

    for [a, b, c] in tris {
        builder.push_tri_auto([top_pt(a), top_pt(b), top_pt(c)]);
        builder.push_tri_auto([bot_pt(a), bot_pt(c), bot_pt(b)]);
    }

    let outer_ccw = ensure_ring_orientation(poly.outer, true);
    for i in 0..outer_ccw.len() {
        let a = outer_ccw[i];
        let b = outer_ccw[(i + 1) % outer_ccw.len()];
        builder.push_quad_auto([bot_pt(a), bot_pt(b), top_pt(b), top_pt(a)]);
    }
    for hole in &poly.holes {
        if hole.len() < 3 {
            continue;
        }
        let cw_hole = ensure_ring_orientation(hole.clone(), false);
        for i in 0..cw_hole.len() {
            let a = cw_hole[i];
            let b = cw_hole[(i + 1) % cw_hole.len()];
            builder.push_quad_auto([bot_pt(a), bot_pt(b), top_pt(b), top_pt(a)]);
        }
    }

    builder.finish(
        col.id.clone(),
        EntityType::Column,
        col.name.clone(),
        &frame,
        style,
    )
}

fn trim_polyline_setbacks(pts: &[Point3], start_sb: f64, end_sb: f64) -> Vec<Point3> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let mut cum = Vec::with_capacity(pts.len());
    cum.push(0.0);
    for w in pts.windows(2) {
        let prev = cum[cum.len() - 1];
        cum.push(prev + dist3(w[0], w[1]));
    }
    let total = cum[cum.len() - 1];
    let s0 = start_sb.max(0.0);
    let s1 = total - end_sb.max(0.0);
    if s1 - s0 <= EPS {
        return Vec::new();
    }

    let sample_at = |s: f64| -> Point3 {
        for i in 0..(pts.len() - 1) {
            if s <= cum[i + 1] + EPS || i + 2 == pts.len() {
                let seg_len = (cum[i + 1] - cum[i]).max(EPS);
                let t = ((s - cum[i]) / seg_len).clamp(0.0, 1.0);
                return [
                    pts[i][0] + (pts[i + 1][0] - pts[i][0]) * t,
                    pts[i][1] + (pts[i + 1][1] - pts[i][1]) * t,
                    pts[i][2] + (pts[i + 1][2] - pts[i][2]) * t,
                ];
            }
        }
        pts[pts.len() - 1]
    };

    let mut out = vec![sample_at(s0)];
    for (i, &pt) in pts.iter().enumerate() {
        if cum[i] > s0 + EPS && cum[i] < s1 - EPS {
            out.push(pt);
        }
    }
    out.push(sample_at(s1));
    out
}

fn build_member_mesh(
    index: &ModelIndex<'_>,
    mem: &MemberEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::ProfileType(pt) = index.get(&mem.type_id)? else {
        return None;
    };
    let frame = resolve_frame(index, mem.id.as_str());
    let style = material_style_by_id(index, &pt.material_id);
    let raw_pts = mem.curve.sample_polyline(max_chord_err);
    let trimmed = trim_polyline_setbacks(&raw_pts, mem.start_setback, mem.end_setback);
    if trimmed.len() < 2 {
        return None;
    }

    let poly = profile_polygon_with_justify(&pt.profile, mem.justify, mem.roll_rad);
    let mut builder = MeshBuilder::new();
    sweep_profile_along_polyline_with_smoothing(
        &mut builder,
        &poly,
        &trimmed,
        &frame.placement,
        matches!(pt.profile, Profile2::Circle { .. }),
    );
    builder.finish(
        mem.id.clone(),
        EntityType::Member,
        mem.name.clone(),
        &frame,
        style,
    )
}

fn build_footing_mesh(
    index: &ModelIndex<'_>,
    foot: &FootingEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let frame = resolve_frame(index, foot.id.as_str());
    let mut builder = MeshBuilder::new();

    let style = match &foot.geometry {
        FootingGeometry::Point {
            at,
            rotation_z,
            depth,
        } => {
            let Entity::ProfileType(pt) = index.get(&foot.type_id)? else {
                return None;
            };
            let poly = rotate_polygon2(&pt.profile.to_polygon(PROFILE_ARC_SEGMENTS), *rotation_z);
            let shifted = Polygon2 {
                outer: poly
                    .outer
                    .into_iter()
                    .map(|p| [at[0] + p[0], at[1] + p[1]])
                    .collect(),
                holes: poly
                    .holes
                    .into_iter()
                    .map(|h| {
                        h.into_iter()
                            .map(|p| [at[0] + p[0], at[1] + p[1]])
                            .collect()
                    })
                    .collect(),
            };
            if !extrude_sloped_polygon(
                &mut builder,
                &shifted,
                &[],
                |_| foot.elevation_offset,
                *depth,
                &frame.placement,
            ) {
                return None;
            }
            material_style_by_id(index, &pt.material_id)
        }
        FootingGeometry::Strip { curve, depth } => {
            let Entity::ProfileType(pt) = index.get(&foot.type_id)? else {
                return None;
            };
            let w = pt
                .profile
                .aabb2()
                .map(|b| (b.max[0] - b.min[0]).max(b.max[1] - b.min[1]))
                .unwrap_or(0.6);
            let hw = 0.5 * w;
            let ring = curve_strip_ring(curve, hw, hw, max_chord_err);
            let poly = Polygon2 {
                outer: ensure_ring_orientation(ring, true),
                holes: Vec::new(),
            };
            if !extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |_| foot.elevation_offset,
                *depth,
                &frame.placement,
            ) {
                return None;
            }
            material_style_by_id(index, &pt.material_id)
        }
        FootingGeometry::Polygon { region } => {
            let Entity::AssemblyType(at) = index.get(&foot.type_id)? else {
                return None;
            };
            let t = at.total_thickness();
            let poly = region.to_polygon(max_chord_err);
            if !extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |_| foot.elevation_offset,
                t,
                &frame.placement,
            ) {
                return None;
            }
            primary_material(index, &at.layers)
        }
    };

    builder.finish(
        foot.id.clone(),
        EntityType::Footing,
        foot.name.clone(),
        &frame,
        style,
    )
}

fn curve_strip_ring(curve: &Curve2, neg_n: f64, pos_n: f64, max_chord_err: f64) -> Vec<Point2> {
    let samples = curve.sample_polyline(max_chord_err);
    if samples.len() < 2 {
        return Vec::new();
    }
    let len = curve.length();
    let denom = (samples.len() - 1) as f64;
    let mut right_side = Vec::with_capacity(samples.len());
    let mut left_side = Vec::with_capacity(samples.len());
    for (i, &pt) in samples.iter().enumerate() {
        let s = len * (i as f64) / denom;
        let u = curve.tangent_at_distance(s);
        let n = [-u[1], u[0]];
        right_side.push([pt[0] - n[0] * neg_n, pt[1] - n[1] * neg_n]);
        left_side.push([pt[0] + n[0] * pos_n, pt[1] + n[1] * pos_n]);
    }
    left_side.reverse();
    right_side.extend(left_side);
    right_side
}

// ---------- Stair, Ramp, Railing ----------

fn build_stair_mesh(
    index: &ModelIndex<'_>,
    stair: &StairEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::StairType(st) = index.get(&stair.type_id)? else {
        return None;
    };
    let frame = resolve_frame(index, stair.id.as_str());
    let style = material_style_by_id(index, &st.material_id);
    let mut builder = MeshBuilder::new();
    let waist_t = st.waist_thickness.max(0.05);

    for part in &stair.parts {
        match part {
            StairPart::Flight {
                path,
                width,
                riser_count,
                start_z,
                end_z,
            } => {
                let len = path.length();
                let n = (*riser_count).max(1) as usize;
                let dz = (*end_z - *start_z) / (n as f64);
                let hw = 0.5 * *width;
                if len <= EPS || dz <= EPS || hw <= EPS {
                    continue;
                }

                if let Curve2::Line { start, end } = *path {
                    // Exact monolithic stepped + waist polygon in (s, z) extruded across [-hw, +hw]
                    let dx = end[0] - start[0];
                    let dy = end[1] - start[1];
                    let ux = dx / len;
                    let uy = dy / len;
                    let nx = -uy;
                    let ny = ux;

                    let mut sz_ring = Vec::with_capacity(n * 2 + 3);
                    sz_ring.push([0.0, *start_z - waist_t]);
                    sz_ring.push([len, *end_z - waist_t]);
                    sz_ring.push([len, *end_z]);
                    for i in (0..n).rev() {
                        let s0 = len * (i as f64) / (n as f64);
                        let z_top = *start_z + ((i + 1) as f64) * dz;
                        sz_ring.push([s0, z_top]);
                        if i > 0 {
                            sz_ring.push([s0, *start_z + (i as f64) * dz]);
                        }
                    }
                    sz_ring.push([0.0, *start_z]);
                    let sz_poly = Polygon2 {
                        outer: ensure_ring_orientation(sz_ring, true),
                        holes: Vec::new(),
                    };
                    let tris = triangulate_polygon(&sz_poly);
                    let to_world = |s: f64, y: f64, z: f64| -> Point3 {
                        transform_point3(
                            [start[0] + ux * s + nx * y, start[1] + uy * s + ny * y, z],
                            &frame.placement,
                        )
                    };
                    for [a, b, c] in tris {
                        // -n side (y = -hw): (s, z) CCW maps to outward -n if reversed!
                        builder.push_tri_auto([
                            to_world(a[0], -hw, a[1]),
                            to_world(b[0], -hw, b[1]),
                            to_world(c[0], -hw, c[1]),
                        ]);
                        // +n side (y = +hw)
                        builder.push_tri_auto([
                            to_world(a[0], hw, a[1]),
                            to_world(c[0], hw, c[1]),
                            to_world(b[0], hw, b[1]),
                        ]);
                    }
                    let outer_ccw = ensure_ring_orientation(sz_poly.outer, true);
                    for i in 0..outer_ccw.len() {
                        let a = outer_ccw[i];
                        let b = outer_ccw[(i + 1) % outer_ccw.len()];
                        builder.push_quad_auto([
                            to_world(a[0], -hw, a[1]),
                            to_world(a[0], hw, a[1]),
                            to_world(b[0], hw, b[1]),
                            to_world(b[0], -hw, b[1]),
                        ]);
                    }
                } else {
                    // Curved stair flight: stepped blocks along sampled sub-arcs
                    let ds = len / (n as f64);
                    for i in 0..n {
                        let s0 = (i as f64) * ds;
                        let s1 = ((i + 1) as f64) * ds;
                        let z_top = *start_z + ((i + 1) as f64) * dz;
                        let z_bot = (*start_z + (i as f64) * dz - waist_t).max(*start_z - waist_t);
                        let sub_pts = arc_substeps(path, s0, s1, max_chord_err);
                        let mut ring = Vec::with_capacity((sub_pts + 1) * 2);
                        let mut right = Vec::with_capacity(sub_pts + 1);
                        let mut left = Vec::with_capacity(sub_pts + 1);
                        for k in 0..=sub_pts {
                            let s = s0 + (s1 - s0) * (k as f64) / (sub_pts as f64);
                            let p = path.point_at_distance(s);
                            let u = path.tangent_at_distance(s);
                            let nn = [-u[1], u[0]];
                            right.push([p[0] - nn[0] * hw, p[1] - nn[1] * hw]);
                            left.push([p[0] + nn[0] * hw, p[1] + nn[1] * hw]);
                        }
                        left.reverse();
                        ring.extend(right);
                        ring.extend(left);
                        let poly = Polygon2 {
                            outer: ensure_ring_orientation(ring, true),
                            holes: Vec::new(),
                        };
                        extrude_sloped_polygon(
                            &mut builder,
                            &poly,
                            &[],
                            |_| z_top,
                            z_top - z_bot,
                            &frame.placement,
                        );
                    }
                }
            }
            StairPart::Landing {
                geometry,
                elevation_z,
                thickness,
            } => {
                let t = thickness.unwrap_or(waist_t).max(0.05);
                let poly = geometry.to_polygon(max_chord_err);
                extrude_sloped_polygon(
                    &mut builder,
                    &poly,
                    &[],
                    |_| *elevation_z,
                    t,
                    &frame.placement,
                );
            }
        }
    }

    builder.finish(
        stair.id.clone(),
        EntityType::Stair,
        stair.name.clone(),
        &frame,
        style,
    )
}

fn build_ramp_mesh(
    index: &ModelIndex<'_>,
    ramp: &RampEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::AssemblyType(at) = index.get(&ramp.type_id)? else {
        return None;
    };
    let thickness = at.total_thickness().max(0.1);
    let frame = resolve_frame(index, ramp.id.as_str());
    let style = primary_material(index, &at.layers);
    let mut builder = MeshBuilder::new();

    for part in &ramp.parts {
        match part {
            RampPart::Run {
                path,
                width,
                start_z,
                end_z,
            } => {
                let len = path.length();
                let hw = 0.5 * *width;
                if len <= EPS || hw <= EPS {
                    continue;
                }
                let steps = match path {
                    Curve2::Line { .. } => 1,
                    Curve2::Arc { .. } => arc_substeps(path, 0.0, len, max_chord_err),
                };
                let pt = |s: f64, y: f64, dz: f64| -> Point3 {
                    let p = path.point_at_distance(s);
                    let u = path.tangent_at_distance(s);
                    let n = [-u[1], u[0]];
                    let z = *start_z + (*end_z - *start_z) * (s / len) + dz;
                    transform_point3([p[0] + n[0] * y, p[1] + n[1] * y, z], &frame.placement)
                };
                for k in 0..steps {
                    let s0 = len * (k as f64) / (steps as f64);
                    let s1 = len * ((k + 1) as f64) / (steps as f64);
                    let a00 = pt(s0, -hw, -thickness);
                    let b00 = pt(s1, -hw, -thickness);
                    let b10 = pt(s1, hw, -thickness);
                    let a10 = pt(s0, hw, -thickness);
                    let a01 = pt(s0, -hw, 0.0);
                    let b01 = pt(s1, -hw, 0.0);
                    let b11 = pt(s1, hw, 0.0);
                    let a11 = pt(s0, hw, 0.0);

                    builder.push_quad_auto([a00, b00, b01, a01]);
                    builder.push_quad_auto([b10, a10, a11, b11]);
                    builder.push_quad_auto([a00, a10, b10, b00]);
                    builder.push_quad_auto([a01, b01, b11, a11]);
                    if k == 0 {
                        builder.push_quad_auto([a10, a00, a01, a11]);
                    }
                    if k + 1 == steps {
                        builder.push_quad_auto([b00, b10, b11, b01]);
                    }
                }
            }
            RampPart::Landing {
                geometry,
                elevation_z,
            } => {
                let poly = geometry.to_polygon(max_chord_err);
                extrude_sloped_polygon(
                    &mut builder,
                    &poly,
                    &[],
                    |_| *elevation_z,
                    thickness,
                    &frame.placement,
                );
            }
        }
    }

    builder.finish(
        ramp.id.clone(),
        EntityType::Ramp,
        ramp.name.clone(),
        &frame,
        style,
    )
}

fn offset_curve2_points(
    curve: &Curve2,
    lateral_offset: f64,
    z0: f64,
    z1: f64,
    max_chord_err: f64,
) -> Vec<Point3> {
    let len = curve.length();
    if len <= EPS {
        return Vec::new();
    }
    let steps = match curve {
        Curve2::Line { .. } => 1,
        Curve2::Arc { .. } => arc_substeps(curve, 0.0, len, max_chord_err),
    };
    let mut pts = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let frac = (k as f64) / (steps as f64);
        let s = len * frac;
        let p = curve.point_at_distance(s);
        let u = curve.tangent_at_distance(s);
        let n = [-u[1], u[0]];
        let z = z0 + (z1 - z0) * frac;
        pts.push([
            p[0] + n[0] * lateral_offset,
            p[1] + n[1] * lateral_offset,
            z,
        ]);
    }
    pts
}

fn side_sign(side: WallSide) -> f64 {
    match side {
        WallSide::Left => 1.0,
        WallSide::Right => -1.0,
        WallSide::Center => 0.0,
    }
}

fn build_railing_mesh(
    index: &ModelIndex<'_>,
    rail: &RailingEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::ProfileType(pt) = index.get(&rail.type_id)? else {
        return None;
    };
    let frame = resolve_frame(index, rail.id.as_str());
    let style = material_style_by_id(index, &pt.material_id);
    let rail_poly = profile_polygon_with_justify(&pt.profile, SectionJustify::Center, 0.0);

    let mut polylines: Vec<Vec<Point3>> = Vec::new();
    match &rail.source {
        RailingSource::Path { curves } => {
            let mut combined = Vec::new();
            for c in curves {
                for p in c.sample_polyline(max_chord_err) {
                    if combined.last().is_none_or(|&prev| dist3(prev, p) > EPS) {
                        combined.push(p);
                    }
                }
            }
            if combined.len() >= 2 {
                polylines.push(combined);
            }
        }
        RailingSource::Hosted {
            host_id,
            side,
            offset,
        } => {
            let sign = side_sign(*side);
            match index.get(host_id) {
                Some(Entity::Stair(stair)) => {
                    for part in &stair.parts {
                        if let StairPart::Flight {
                            path,
                            width,
                            start_z,
                            end_z,
                            ..
                        } = part
                        {
                            let lat = sign * (0.5 * width + *offset);
                            let pts =
                                offset_curve2_points(path, lat, *start_z, *end_z, max_chord_err);
                            if pts.len() >= 2 {
                                polylines.push(pts);
                            }
                        }
                    }
                }
                Some(Entity::Ramp(ramp)) => {
                    for part in &ramp.parts {
                        if let RampPart::Run {
                            path,
                            width,
                            start_z,
                            end_z,
                        } = part
                        {
                            let lat = sign * (0.5 * width + *offset);
                            let pts =
                                offset_curve2_points(path, lat, *start_z, *end_z, max_chord_err);
                            if pts.len() >= 2 {
                                polylines.push(pts);
                            }
                        }
                    }
                }
                Some(Entity::Slab(slab)) => {
                    let poly = slab.geometry.to_polygon(max_chord_err);
                    let outer = ensure_ring_orientation(poly.outer, true);
                    if outer.len() >= 3 {
                        let mut pts: Vec<Point3> = outer
                            .iter()
                            .map(|&p| [p[0], p[1], slab.top_z_at(p)])
                            .collect();
                        pts.push(pts[0]);
                        polylines.push(pts);
                    }
                }
                _ => return None,
            }
        }
    }

    if polylines.is_empty() {
        return None;
    }

    let mut builder = MeshBuilder::new();
    let post_poly = Polygon2 {
        outer: ensure_ring_orientation(
            vec![
                [-0.015, -0.015],
                [0.015, -0.015],
                [0.015, 0.015],
                [-0.015, 0.015],
            ],
            true,
        ),
        holes: Vec::new(),
    };

    let smooth_rail = matches!(index.get(&rail.type_id), Some(Entity::ProfileType(pt)) if matches!(pt.profile, Profile2::Circle { .. }));
    for line in &polylines {
        let top_line: Vec<Point3> = line
            .iter()
            .map(|&p| [p[0], p[1], p[2] + rail.height])
            .collect();
        sweep_profile_along_polyline_with_smoothing(
            &mut builder,
            &rail_poly,
            &top_line,
            &frame.placement,
            smooth_rail,
        );

        // Vertical posts along path at ~1.0m spacing
        let mut dist_acc = 0.0;
        let mut next_post = 0.0;
        for (i, &p) in line.iter().enumerate() {
            if i > 0 {
                dist_acc += dist3(line[i - 1], p);
            }
            if i == 0 || i + 1 == line.len() || dist_acc >= next_post - EPS {
                let shifted = Polygon2 {
                    outer: post_poly
                        .outer
                        .iter()
                        .map(|&q| [p[0] + q[0], p[1] + q[1]])
                        .collect(),
                    holes: Vec::new(),
                };
                extrude_sloped_polygon(
                    &mut builder,
                    &shifted,
                    &[],
                    |_| p[2] + rail.height,
                    rail.height,
                    &frame.placement,
                );
                next_post = dist_acc + 1.0;
            }
        }
    }

    let _ = (ring_signed_area, transform_point2);

    builder.finish(
        rail.id.clone(),
        EntityType::Railing,
        rail.name.clone(),
        &frame,
        style,
    )
}

// ---------- FamilyType / FamilyInstance & SolidPrim Triangulation ----------

fn transformed_aabb3(
    local: &Aabb3,
    placement: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) -> Aabb3 {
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
    Aabb3::from_points(pts).unwrap_or(*local)
}

fn shape_asset_format_str(shape: &ShapeAsset) -> Option<&'static str> {
    match shape {
        ShapeAsset::MeshRef {
            format: MeshFormat::Glb,
            ..
        } => Some("glb"),
        ShapeAsset::BrepRef {
            format: BrepFormat::Step,
            ..
        } => Some("step"),
        ShapeAsset::BrepRef {
            format: BrepFormat::Brep,
            ..
        } => Some("brep"),
        ShapeAsset::Primitives { .. } => None,
    }
}

fn build_instance_mesh_ref(
    index: &ModelIndex<'_>,
    entity_id: EntityId,
    shape: &ShapeAsset,
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
    material_override_id: Option<&str>,
) -> Option<InstanceMeshRef> {
    let sha256 = shape.asset_sha256()?.to_owned();
    let format = shape_asset_format_str(shape)?.to_owned();
    let local_box = shape.local_aabb()?;
    let bbox = transformed_aabb3(&local_box, world_p, scale, mirrored);
    let mut transform = placement3_to_mat4(world_p, scale, mirrored);
    if format == "glb" {
        // GLB stores (x, z, -y). Right-multiply the column-major BIM
        // placement by Rx(+90°), before anisotropic scale and mirroring.
        // Bounds are already in BIM axes.
        for i in 0..3 {
            transform.swap(4 + i, 8 + i);
            transform[8 + i] = -transform[8 + i];
        }
    }
    let material_override_color = material_override_id.and_then(|mid| match index.get(mid) {
        Some(Entity::Material(mat)) => Some(mat.color.clone()),
        _ => None,
    });
    Some(InstanceMeshRef {
        entity_id,
        sha256,
        format,
        transform,
        mirrored,
        material_override_color,
        bbox,
    })
}

fn build_roof_instance_ref(index: &ModelIndex<'_>, roof: &RoofEntity) -> Option<InstanceMeshRef> {
    let RoofForm::Freeform { shape } = &roof.form else {
        return None;
    };
    let frame = resolve_frame(index, roof.id.as_str());
    let placement = Placement3 {
        position: [
            frame.placement.position[0],
            frame.placement.position[1],
            frame.placement.position[2] + roof.elevation_offset,
        ],
        rotation: quat_from_z_angle(frame.placement.rotation_z),
    };
    build_instance_mesh_ref(index, roof.id.clone(), shape, &placement, None, false, None)
}

// Each material needs its own draw batch, while picking, filtering and export
// must keep all parts attached to the same semantic owner.
fn primitive_batches<'a>(
    items: &'a [SolidPrim],
    material_override: Option<&'a str>,
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
    max_chord_err: f64,
) -> BTreeMap<Option<&'a str>, MeshBuilder> {
    let mut batches = BTreeMap::new();
    let default = items.iter().find_map(SolidPrim::material_id);
    for item in items {
        let key = material_override.or(item.material_id()).or(default);
        let builder = batches.entry(key).or_insert_with(MeshBuilder::new);
        push_solid_prim(builder, item, world_p, scale, mirrored, max_chord_err);
    }
    batches
}

fn build_family_instance_primitives_meshes(
    index: &ModelIndex<'_>,
    fi: &FamilyInstanceEntity,
    items: &[SolidPrim],
    world_p: &Placement3,
    max_chord_err: f64,
) -> Vec<RenderMesh> {
    let frame = resolve_frame(index, fi.id.as_str());
    primitive_batches(
        items,
        fi.material_override_id.as_deref(),
        world_p,
        fi.scale,
        fi.mirrored,
        max_chord_err,
    )
    .into_iter()
    .filter_map(|(mid, builder)| {
        let style = mid
            .map(|id| material_style_by_id(index, id))
            .unwrap_or_else(|| MeshStyle {
                material_id: None,
                color: DEFAULT_COLOR.to_owned(),
                opacity: 1.0,
            });
        builder.finish(
            fi.id.clone(),
            EntityType::FamilyInstance,
            fi.name.clone(),
            &frame,
            style,
        )
    })
    .collect()
}

fn push_prim_quad(
    builder: &mut MeshBuilder,
    verts: [Point3; 4],
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) {
    let xform = |p: Point3| transform_point3_by_placement3(p, world_p, scale, mirrored);
    let q = [
        xform(verts[0]),
        xform(verts[1]),
        xform(verts[2]),
        xform(verts[3]),
    ];
    if mirrored {
        builder.push_quad_auto([q[0], q[3], q[2], q[1]]);
    } else {
        builder.push_quad_auto(q);
    }
}

fn push_prim_tri(
    builder: &mut MeshBuilder,
    verts: [Point3; 3],
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) {
    let xform = |p: Point3| transform_point3_by_placement3(p, world_p, scale, mirrored);
    let t = [xform(verts[0]), xform(verts[1]), xform(verts[2])];
    if mirrored {
        builder.push_tri_auto([t[0], t[2], t[1]]);
    } else {
        builder.push_tri_auto(t);
    }
}

fn transform_normal_by_placement3(
    n: Point3,
    placement: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) -> Option<Point3> {
    let mut v = n;
    if mirrored {
        v[0] = -v[0];
    }
    if let Some(s) = scale {
        if s[0].abs() <= 1e-12 || s[1].abs() <= 1e-12 || s[2].abs() <= 1e-12 {
            return None;
        }
        v = [v[0] / s[0], v[1] / s[1], v[2] / s[2]];
    }
    normalize3(quat_rotate_point3(placement.rotation, v))
}

#[allow(clippy::too_many_arguments)]
fn push_cylinder_mesh(
    builder: &mut MeshBuilder,
    base: Point3,
    radius: f64,
    height: f64,
    axis: Point3,
    segs: usize,
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) {
    if radius <= EPS || height <= EPS || segs < 3 || !radius.is_finite() || !height.is_finite() {
        return;
    }
    let Some(w) = normalize3(axis) else {
        return;
    };
    let (u, v) = if w[0].abs() < 1e-12 && w[1].abs() < 1e-12 && w[2] > 0.0 {
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    } else {
        let up = if w[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let Some(u) = normalize3(cross3(up, w)) else {
            return;
        };
        let v = cross3(w, u);
        (u, v)
    };
    let top_center = add3(base, scale3(w, height));
    let xform_p = |p: Point3| transform_point3_by_placement3(p, world_p, scale, mirrored);
    let xform_n = |n: Point3| transform_normal_by_placement3(n, world_p, scale, mirrored);

    let Some(bot_n) = xform_n(scale3(w, -1.0)) else {
        return;
    };
    let Some(top_n) = xform_n(w) else {
        return;
    };
    let Some(bot_center_idx) = builder.push_vertex(xform_p(base), bot_n) else {
        return;
    };
    let Some(top_center_idx) = builder.push_vertex(xform_p(top_center), top_n) else {
        return;
    };

    let mut side_bot = Vec::with_capacity(segs);
    let mut side_top = Vec::with_capacity(segs);
    let mut cap_bot = Vec::with_capacity(segs);
    let mut cap_top = Vec::with_capacity(segs);

    for i in 0..segs {
        let ang = 2.0 * PI * (i as f64) / (segs as f64);
        let (s, c_ang) = ang.sin_cos();
        let radial = add3(scale3(u, c_ang), scale3(v, s));
        let Some(side_n) = xform_n(radial) else {
            return;
        };
        let b_pos = xform_p(add3(base, scale3(radial, radius)));
        let t_pos = xform_p(add3(top_center, scale3(radial, radius)));

        let (Some(sb), Some(st), Some(cb), Some(ct)) = (
            builder.push_vertex(b_pos, side_n),
            builder.push_vertex(t_pos, side_n),
            builder.push_vertex(b_pos, bot_n),
            builder.push_vertex(t_pos, top_n),
        ) else {
            return;
        };
        side_bot.push(sb);
        side_top.push(st);
        cap_bot.push(cb);
        cap_top.push(ct);
    }

    for i in 0..segs {
        let j = (i + 1) % segs;
        if mirrored {
            builder.push_quad_indices(side_bot[i], side_top[i], side_top[j], side_bot[j]);
            builder.push_tri_indices(bot_center_idx, cap_bot[i], cap_bot[j]);
            builder.push_tri_indices(top_center_idx, cap_top[j], cap_top[i]);
        } else {
            builder.push_quad_indices(side_bot[i], side_bot[j], side_top[j], side_top[i]);
            builder.push_tri_indices(bot_center_idx, cap_bot[j], cap_bot[i]);
            builder.push_tri_indices(top_center_idx, cap_top[i], cap_top[j]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_sphere_mesh(
    builder: &mut MeshBuilder,
    center: Point3,
    radius: f64,
    rings: usize,
    sectors: usize,
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
) {
    if radius <= EPS || rings < 2 || sectors < 3 || !radius.is_finite() {
        return;
    }
    let xform_p = |p: Point3| transform_point3_by_placement3(p, world_p, scale, mirrored);
    let xform_n = |n: Point3| transform_normal_by_placement3(n, world_p, scale, mirrored);

    let Some(south_n) = xform_n([0.0, 0.0, -1.0]) else {
        return;
    };
    let Some(north_n) = xform_n([0.0, 0.0, 1.0]) else {
        return;
    };
    let Some(south_idx) =
        builder.push_vertex(xform_p([center[0], center[1], center[2] - radius]), south_n)
    else {
        return;
    };
    let Some(north_idx) =
        builder.push_vertex(xform_p([center[0], center[1], center[2] + radius]), north_n)
    else {
        return;
    };

    let mut ring_indices: Vec<Vec<u32>> = Vec::with_capacity(rings - 1);
    for r_idx in 1..rings {
        let phi = -0.5 * PI + PI * (r_idx as f64) / (rings as f64);
        let (sp, cp) = phi.sin_cos();
        let mut row = Vec::with_capacity(sectors);
        for s_idx in 0..sectors {
            let theta = 2.0 * PI * (s_idx as f64) / (sectors as f64);
            let (st, ct) = theta.sin_cos();
            let dir = [cp * ct, cp * st, sp];
            let pos = [
                center[0] + radius * dir[0],
                center[1] + radius * dir[1],
                center[2] + radius * dir[2],
            ];
            let Some(n) = xform_n(dir) else {
                return;
            };
            let Some(vi) = builder.push_vertex(xform_p(pos), n) else {
                return;
            };
            row.push(vi);
        }
        ring_indices.push(row);
    }

    for s in 0..sectors {
        let s1 = (s + 1) % sectors;
        if mirrored {
            builder.push_tri_indices(south_idx, ring_indices[0][s], ring_indices[0][s1]);
        } else {
            builder.push_tri_indices(south_idx, ring_indices[0][s1], ring_indices[0][s]);
        }
        for r in 0..(ring_indices.len().saturating_sub(1)) {
            let a = ring_indices[r][s];
            let b = ring_indices[r][s1];
            let c = ring_indices[r + 1][s1];
            let d = ring_indices[r + 1][s];
            if mirrored {
                builder.push_quad_indices(a, d, c, b);
            } else {
                builder.push_quad_indices(a, b, c, d);
            }
        }
        let last = ring_indices.len() - 1;
        if mirrored {
            builder.push_tri_indices(ring_indices[last][s1], ring_indices[last][s], north_idx);
        } else {
            builder.push_tri_indices(ring_indices[last][s], ring_indices[last][s1], north_idx);
        }
    }
}

fn push_solid_prim(
    builder: &mut MeshBuilder,
    prim: &SolidPrim,
    world_p: &Placement3,
    scale: Option<Point3>,
    mirrored: bool,
    max_chord_err: f64,
) {
    match prim {
        SolidPrim::Box { min, max, .. } => {
            let [x0, y0, z0] = *min;
            let [x1, y1, z1] = *max;
            let p000 = [x0, y0, z0];
            let p100 = [x1, y0, z0];
            let p110 = [x1, y1, z0];
            let p010 = [x0, y1, z0];
            let p001 = [x0, y0, z1];
            let p101 = [x1, y0, z1];
            let p111 = [x1, y1, z1];
            let p011 = [x0, y1, z1];
            push_prim_quad(builder, [p000, p010, p110, p100], world_p, scale, mirrored);
            push_prim_quad(builder, [p001, p101, p111, p011], world_p, scale, mirrored);
            push_prim_quad(builder, [p000, p100, p101, p001], world_p, scale, mirrored);
            push_prim_quad(builder, [p110, p010, p011, p111], world_p, scale, mirrored);
            push_prim_quad(builder, [p010, p000, p001, p011], world_p, scale, mirrored);
            push_prim_quad(builder, [p100, p110, p111, p101], world_p, scale, mirrored);
        }
        SolidPrim::Cylinder {
            base,
            radius,
            height,
            axis,
            ..
        } => {
            push_cylinder_mesh(
                builder, *base, *radius, *height, *axis, 20, world_p, scale, mirrored,
            );
        }
        SolidPrim::Sphere { center, radius, .. } => {
            push_sphere_mesh(builder, *center, *radius, 8, 16, world_p, scale, mirrored);
        }
        SolidPrim::Extrude {
            region,
            z_min,
            z_max,
            ..
        } => {
            let poly = region.to_polygon(max_chord_err);
            let outer = ensure_ring_orientation(poly.outer.clone(), true);
            if outer.len() < 3 || z_max - z_min <= EPS {
                return;
            }
            let holes: Vec<Vec<Point2>> = poly
                .holes
                .iter()
                .map(|h| ensure_ring_orientation(h.clone(), false))
                .collect();
            let norm_poly = Polygon2 {
                outer: outer.clone(),
                holes: holes.clone(),
            };
            let tris = triangulate_polygon(&norm_poly);
            for tri in tris {
                let (a, b, c) = (tri[0], tri[1], tri[2]);
                push_prim_tri(
                    builder,
                    [
                        [a[0], a[1], *z_max],
                        [b[0], b[1], *z_max],
                        [c[0], c[1], *z_max],
                    ],
                    world_p,
                    scale,
                    mirrored,
                );
                push_prim_tri(
                    builder,
                    [
                        [a[0], a[1], *z_min],
                        [c[0], c[1], *z_min],
                        [b[0], b[1], *z_min],
                    ],
                    world_p,
                    scale,
                    mirrored,
                );
            }
            for ring in std::iter::once(&outer).chain(holes.iter()) {
                let n = ring.len();
                for i in 0..n {
                    let a = ring[i];
                    let b = ring[(i + 1) % n];
                    push_prim_quad(
                        builder,
                        [
                            [a[0], a[1], *z_min],
                            [b[0], b[1], *z_min],
                            [b[0], b[1], *z_max],
                            [a[0], a[1], *z_max],
                        ],
                        world_p,
                        scale,
                        mirrored,
                    );
                }
            }
        }
    }
}

fn mep_node_sphere_tessellation(quality: GeometryQuality) -> (usize, usize) {
    match quality {
        GeometryQuality::Interactive => (5, 8),
        GeometryQuality::Review => (6, 8),
        GeometryQuality::Export => (8, 16),
    }
}

fn mep_circle_sectors(quality: GeometryQuality) -> usize {
    match quality {
        GeometryQuality::Interactive => 8,
        GeometryQuality::Review => 10,
        GeometryQuality::Export => PROFILE_ARC_SEGMENTS,
    }
}

fn transform_point3_by_mat4(m: &[f64; 16], p: Point3) -> Point3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

struct TemplateRegistry {
    quality: GeometryQuality,
    sphere_id: Option<u32>,
    cylinder_id: Option<u32>,
    box_id: Option<u32>,
    templates: Vec<RenderTemplate>,
}

impl TemplateRegistry {
    fn new(quality: GeometryQuality) -> Self {
        Self {
            quality,
            sphere_id: None,
            cylinder_id: None,
            box_id: None,
            templates: Vec::new(),
        }
    }

    fn unit_sphere_id(&mut self) -> u32 {
        if let Some(id) = self.sphere_id {
            return id;
        }
        let id = self.templates.len() as u32;
        let (rings, sectors) = mep_node_sphere_tessellation(self.quality);
        let mut builder = MeshBuilder::new();
        push_sphere_mesh(
            &mut builder,
            [0.0, 0.0, 0.0],
            1.0,
            rings,
            sectors,
            &Placement3::default(),
            None,
            false,
        );
        self.templates.push(RenderTemplate {
            id,
            positions: builder.positions,
            normals: builder.normals,
            indices: builder.indices,
        });
        self.sphere_id = Some(id);
        id
    }

    fn unit_cylinder_id(&mut self) -> u32 {
        if let Some(id) = self.cylinder_id {
            return id;
        }
        let id = self.templates.len() as u32;
        let sectors = mep_circle_sectors(self.quality);
        let mut builder = MeshBuilder::new();
        push_cylinder_mesh(
            &mut builder,
            [0.0, 0.0, 0.0],
            1.0,
            1.0,
            [0.0, 0.0, 1.0],
            sectors,
            &Placement3::default(),
            None,
            false,
        );
        self.templates.push(RenderTemplate {
            id,
            positions: builder.positions,
            normals: builder.normals,
            indices: builder.indices,
        });
        self.cylinder_id = Some(id);
        id
    }

    fn unit_box_id(&mut self) -> u32 {
        if let Some(id) = self.box_id {
            return id;
        }
        let id = self.templates.len() as u32;
        let mut builder = MeshBuilder::new();
        builder.push_oriented_box(
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            -0.5,
            0.5,
            -0.5,
            0.5,
            0.0,
            1.0,
            &Placement2::default(),
        );
        self.templates.push(RenderTemplate {
            id,
            positions: builder.positions,
            normals: builder.normals,
            indices: builder.indices,
        });
        self.box_id = Some(id);
        id
    }

    fn template_aabb(&self, template_id: u32, transform: &[f64; 16]) -> Option<Aabb3> {
        let tmpl = self.templates.get(template_id as usize)?;
        Aabb3::from_points(
            tmpl.positions
                .iter()
                .map(|&p| transform_point3_by_mat4(transform, p)),
        )
    }
}

struct MepSegmentContext<'a> {
    sys: &'a bimbo_schema::MepSystemEntity,
    pt: &'a bimbo_schema::ProfileTypeEntity,
    curve: Curve3,
    frame: EntityFrame,
}

fn mep_segment_context<'a>(
    index: &'a ModelIndex<'a>,
    seg: &MepSegmentEntity,
) -> Option<MepSegmentContext<'a>> {
    let sys_id = seg.parent.as_deref()?;
    let Entity::MepSystem(sys) = index.get(sys_id)? else {
        return None;
    };
    let Entity::ProfileType(pt) = index.get(&seg.type_id)? else {
        return None;
    };
    let curve = index.mep_segment_curve3(&seg.id)?;
    let sys_frame = index.mep_system_frame(sys_id);
    let storey_id = [seg.start_node_id.as_str(), seg.end_node_id.as_str()]
        .into_iter()
        .find_map(|nid| match index.get(nid) {
            Some(Entity::MepNode(n)) => n.storey_id.clone(),
            _ => None,
        });
    let frame = EntityFrame {
        building_id: index.building_of(sys_id).map(str::to_owned),
        storey_id,
        placement: sys_frame,
    };
    Some(MepSegmentContext {
        sys,
        pt,
        curve,
        frame,
    })
}

fn build_mep_segment_meshes(
    index: &ModelIndex<'_>,
    seg: &MepSegmentEntity,
    max_chord_err: f64,
    quality: GeometryQuality,
) -> Vec<RenderMesh> {
    let Some(ctx) = mep_segment_context(index, seg) else {
        return Vec::new();
    };
    let pts = ctx.curve.sample_polyline(max_chord_err.min(0.05));
    if pts.len() < 2 {
        return Vec::new();
    }

    let arc_segments = mep_circle_sectors(quality);
    let smooth_outer = matches!(
        ctx.pt.profile,
        Profile2::Circle { .. } | Profile2::Pipe { .. }
    );

    let mut out = Vec::new();
    let core_poly = profile_polygon_with_justify_segments(
        &ctx.pt.profile,
        SectionJustify::Center,
        seg.roll_rad,
        arc_segments,
    );
    let mut core_builder = MeshBuilder::new();
    sweep_profile_along_polyline_with_smoothing(
        &mut core_builder,
        &core_poly,
        &pts,
        &ctx.frame.placement,
        smooth_outer,
    );
    if let Some(mesh) = core_builder.finish(
        seg.id.clone(),
        EntityType::MepSegment,
        seg.name.clone(),
        &ctx.frame,
        MeshStyle {
            material_id: Some(ctx.pt.material_id.clone()),
            color: ctx.sys.color.clone(),
            opacity: 1.0,
        },
    ) {
        out.push(mesh);
    }

    if let Some(ins) = seg.insulation_thickness {
        if ins > EPS {
            let ins_poly =
                expand_profile_for_insulation(&ctx.pt.profile, ins, seg.roll_rad, arc_segments);
            let mut ins_builder = MeshBuilder::new();
            sweep_profile_along_polyline_with_smoothing(
                &mut ins_builder,
                &ins_poly,
                &pts,
                &ctx.frame.placement,
                smooth_outer,
            );
            let ins_mat_id = ctx
                .pt
                .insulation_material_id
                .clone()
                .unwrap_or_else(|| ctx.pt.material_id.clone());
            if let Some(mesh) = ins_builder.finish(
                seg.id.clone(),
                EntityType::MepSegment,
                format!("{} (Insulation)", seg.name),
                &ctx.frame,
                MeshStyle {
                    material_id: Some(ins_mat_id),
                    color: ctx.sys.color.clone(),
                    opacity: 0.35,
                },
            ) {
                out.push(mesh);
            }
        }
    }

    out
}

fn build_mep_segment_instanced(
    index: &ModelIndex<'_>,
    seg: &MepSegmentEntity,
    max_chord_err: f64,
    quality: GeometryQuality,
    registry: &mut TemplateRegistry,
) -> (Vec<RenderMesh>, Vec<RenderTemplateInstance>) {
    let Some(ctx) = mep_segment_context(index, seg) else {
        return (Vec::new(), Vec::new());
    };

    let (start, end) = match ctx.curve {
        Curve3::Line { start, end } => (start, end),
        _ => {
            return (
                build_mep_segment_meshes(index, seg, max_chord_err, quality),
                Vec::new(),
            );
        }
    };

    let (template_id, sx_core, sy_core, sx_ins, sy_ins) = match ctx.pt.profile {
        Profile2::Circle { radius } => {
            if radius <= EPS || !radius.is_finite() {
                return (Vec::new(), Vec::new());
            }
            let ins = seg.insulation_thickness.unwrap_or(0.0);
            (
                registry.unit_cylinder_id(),
                radius,
                radius,
                radius + ins,
                radius + ins,
            )
        }
        Profile2::Pipe { outer_diameter, .. } => {
            let radius = 0.5 * outer_diameter;
            if radius <= EPS || !radius.is_finite() {
                return (Vec::new(), Vec::new());
            }
            let ins = seg.insulation_thickness.unwrap_or(0.0);
            (
                registry.unit_cylinder_id(),
                radius,
                radius,
                radius + ins,
                radius + ins,
            )
        }
        Profile2::Rect { width, height } | Profile2::HollowRect { width, height, .. } => {
            if width <= EPS || height <= EPS || !width.is_finite() || !height.is_finite() {
                return (Vec::new(), Vec::new());
            }
            let ins = seg.insulation_thickness.unwrap_or(0.0);
            (
                registry.unit_box_id(),
                width,
                height,
                width + 2.0 * ins,
                height + 2.0 * ins,
            )
        }
        _ => {
            return (
                build_mep_segment_meshes(index, seg, max_chord_err, quality),
                Vec::new(),
            );
        }
    };

    let Some(t0) = normalize3(sub3(end, start)) else {
        return (Vec::new(), Vec::new());
    };
    let up_ref = if t0[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right_local = normalize3(cross3(up_ref, t0)).unwrap_or([0.0, 1.0, 0.0]);
    let up_local = normalize3(cross3(t0, right_local)).unwrap_or([0.0, 0.0, 1.0]);

    let p0 = transform_point3(start, &ctx.frame.placement);
    let p1 = transform_point3(end, &ctx.frame.placement);
    let axis_z = sub3(p1, p0);
    let right_world = rotate_normal_z(right_local, &ctx.frame.placement);
    let up_world = rotate_normal_z(up_local, &ctx.frame.placement);

    let (sin_r, cos_r) = seg.roll_rad.sin_cos();
    let basis_x = add3(scale3(right_world, cos_r), scale3(up_world, sin_r));
    let basis_y = add3(scale3(right_world, -sin_r), scale3(up_world, cos_r));

    let make_transform = |sx: f64, sy: f64| -> [f64; 16] {
        [
            basis_x[0] * sx,
            basis_x[1] * sx,
            basis_x[2] * sx,
            0.0,
            basis_y[0] * sy,
            basis_y[1] * sy,
            basis_y[2] * sy,
            0.0,
            axis_z[0],
            axis_z[1],
            axis_z[2],
            0.0,
            p0[0],
            p0[1],
            p0[2],
            1.0,
        ]
    };

    let mut insts = Vec::new();
    let core_xform = make_transform(sx_core, sy_core);
    if let Some(aabb) = registry.template_aabb(template_id, &core_xform) {
        insts.push(RenderTemplateInstance {
            entity_id: seg.id.clone(),
            entity_type: EntityType::MepSegment,
            name: seg.name.clone(),
            building_id: ctx.frame.building_id.clone(),
            storey_id: ctx.frame.storey_id.clone(),
            material_id: Some(ctx.pt.material_id.clone()),
            color: ctx.sys.color.clone(),
            opacity: 1.0,
            template_id,
            transform: core_xform,
            aabb,
        });
    }

    if let Some(ins) = seg.insulation_thickness {
        if ins > EPS {
            let ins_xform = make_transform(sx_ins, sy_ins);
            if let Some(aabb) = registry.template_aabb(template_id, &ins_xform) {
                let ins_mat_id = ctx
                    .pt
                    .insulation_material_id
                    .clone()
                    .unwrap_or_else(|| ctx.pt.material_id.clone());
                insts.push(RenderTemplateInstance {
                    entity_id: seg.id.clone(),
                    entity_type: EntityType::MepSegment,
                    name: format!("{} (Insulation)", seg.name),
                    building_id: ctx.frame.building_id.clone(),
                    storey_id: ctx.frame.storey_id.clone(),
                    material_id: Some(ins_mat_id),
                    color: ctx.sys.color.clone(),
                    opacity: 0.35,
                    template_id,
                    transform: ins_xform,
                    aabb,
                });
            }
        }
    }

    (Vec::new(), insts)
}

fn expand_profile_for_insulation(
    profile: &Profile2,
    ins: f64,
    roll_rad: f64,
    arc_segments: usize,
) -> Polygon2 {
    match profile {
        Profile2::Circle { radius } => profile_polygon_with_justify_segments(
            &Profile2::Circle {
                radius: radius + ins,
            },
            SectionJustify::Center,
            roll_rad,
            arc_segments,
        ),
        Profile2::Pipe { outer_diameter, .. } => profile_polygon_with_justify_segments(
            &Profile2::Circle {
                radius: 0.5 * outer_diameter + ins,
            },
            SectionJustify::Center,
            roll_rad,
            arc_segments,
        ),
        Profile2::Rect { width, height } | Profile2::HollowRect { width, height, .. } => {
            profile_polygon_with_justify_segments(
                &Profile2::Rect {
                    width: width + 2.0 * ins,
                    height: height + 2.0 * ins,
                },
                SectionJustify::Center,
                roll_rad,
                arc_segments,
            )
        }
        other => {
            let mut poly = profile_polygon_with_justify_segments(
                other,
                SectionJustify::Center,
                roll_rad,
                arc_segments,
            );
            poly.holes.clear();
            for p in &mut poly.outer {
                let r = p[0].hypot(p[1]);
                if r > EPS {
                    let scale = (r + ins) / r;
                    p[0] *= scale;
                    p[1] *= scale;
                }
            }
            poly
        }
    }
}

fn mep_node_radius(index: &ModelIndex<'_>, node: &MepNodeEntity) -> f64 {
    let mut max_r = 0.0_f64;
    for seg_ent in index.incident_segments(&node.id) {
        if let Entity::MepSegment(seg) = seg_ent {
            if let Some(Entity::ProfileType(pt)) = index.get(&seg.type_id) {
                let r = pt
                    .profile
                    .aabb2()
                    .map(|b| 0.5 * (b.max[0] - b.min[0]).max(b.max[1] - b.min[1]))
                    .unwrap_or(0.03);
                max_r = max_r.max(r + seg.insulation_thickness.unwrap_or(0.0));
            }
        }
    }
    (if max_r > 0.0 { max_r * 1.15 } else { 0.04 }).clamp(0.02, 0.5)
}

fn build_mep_node_mesh(
    index: &ModelIndex<'_>,
    node: &MepNodeEntity,
    quality: GeometryQuality,
) -> Option<RenderMesh> {
    let sys_id = node.parent.as_deref()?;
    let Entity::MepSystem(sys) = index.get(sys_id)? else {
        return None;
    };
    let sys_frame = index.mep_system_frame(sys_id);
    let wp = transform_point3(node.position, &sys_frame);
    let radius = mep_node_radius(index, node);
    let (rings, sectors) = mep_node_sphere_tessellation(quality);

    let mut builder = MeshBuilder::new();
    let world_p = Placement3 {
        position: wp,
        rotation: quat_identity(),
    };
    push_sphere_mesh(
        &mut builder,
        [0.0, 0.0, 0.0],
        radius,
        rings,
        sectors,
        &world_p,
        None,
        false,
    );

    let frame = EntityFrame {
        building_id: index.building_of(sys_id).map(str::to_owned),
        storey_id: node.storey_id.clone(),
        placement: sys_frame,
    };
    builder.finish(
        node.id.clone(),
        EntityType::MepNode,
        node.name.clone(),
        &frame,
        MeshStyle {
            material_id: None,
            color: sys.color.clone(),
            opacity: 1.0,
        },
    )
}

fn build_mep_node_instanced(
    index: &ModelIndex<'_>,
    node: &MepNodeEntity,
    registry: &mut TemplateRegistry,
) -> Option<RenderTemplateInstance> {
    let sys_id = node.parent.as_deref()?;
    let Entity::MepSystem(sys) = index.get(sys_id)? else {
        return None;
    };
    let sys_frame = index.mep_system_frame(sys_id);
    let wp = transform_point3(node.position, &sys_frame);
    let radius = mep_node_radius(index, node);
    let template_id = registry.unit_sphere_id();
    let transform = [
        radius, 0.0, 0.0, 0.0, 0.0, radius, 0.0, 0.0, 0.0, 0.0, radius, 0.0, wp[0], wp[1], wp[2],
        1.0,
    ];
    let aabb = registry.template_aabb(template_id, &transform)?;
    Some(RenderTemplateInstance {
        entity_id: node.id.clone(),
        entity_type: EntityType::MepNode,
        name: node.name.clone(),
        building_id: index.building_of(sys_id).map(str::to_owned),
        storey_id: node.storey_id.clone(),
        material_id: None,
        color: sys.color.clone(),
        opacity: 1.0,
        template_id,
        transform,
        aabb,
    })
}

// ---------- Tier 4 Builders: Covering, Reinforcement, Terrain, SiteElement, Mass ----------

fn build_covering_mesh(
    index: &ModelIndex<'_>,
    cov: &CoveringEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let Entity::AssemblyType(at) = index.get(&cov.type_id)? else {
        return None;
    };
    let thickness = at.total_thickness();
    if thickness <= EPS {
        return None;
    }
    let frame = resolve_frame(index, cov.id.as_str());
    let style = primary_material(index, &at.layers);
    let mut builder = MeshBuilder::new();

    match &cov.surface {
        CoveringSurface::Horizontal {
            geometry,
            elevation_offset,
            extrude_up,
        } => {
            let poly = geometry.to_polygon(max_chord_err);
            let z_top = if *extrude_up {
                elevation_offset + thickness
            } else {
                *elevation_offset
            };
            if !extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |_| z_top,
                thickness,
                &frame.placement,
            ) {
                return None;
            }
        }
        CoveringSurface::WallFace {
            wall_id,
            side,
            u_start,
            u_end,
            z_start,
            z_end,
        } => {
            let Entity::Wall(wall) = index.get(wall_id)? else {
                return None;
            };
            let wall_t = match index.get(&wall.type_id) {
                Some(Entity::AssemblyType(wat)) => wat.total_thickness(),
                _ => 0.2,
            };
            let (y_min, y_max) = wall.cross_axis_span(wall_t);
            let (c_min, c_max) = match side {
                WallSide::Left => (y_max, y_max + thickness),
                WallSide::Right => (y_min - thickness, y_min),
                WallSide::Center => {
                    let mid = 0.5 * (y_min + y_max);
                    (mid - 0.5 * thickness, mid + 0.5 * thickness)
                }
            };
            let span_u = (u_end - u_start).abs();
            let steps = ((span_u / 0.2).ceil() as usize).clamp(1, 32);
            let mut left_pts = Vec::with_capacity(steps + 1);
            let mut right_pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let s = u_start + (u_end - u_start) * (i as f64) / (steps as f64);
                let p = wall.curve.point_at_distance(s);
                let u = wall.curve.tangent_at_distance(s);
                let n = [-u[1], u[0]];
                left_pts.push([p[0] + n[0] * c_max, p[1] + n[1] * c_max]);
                right_pts.push([p[0] + n[0] * c_min, p[1] + n[1] * c_min]);
            }
            right_pts.reverse();
            let mut ring = left_pts;
            ring.extend(right_pts);
            let poly = Polygon2 {
                outer: ring,
                holes: Vec::new(),
            };
            let h = z_end - z_start;
            let z_top = wall.base_offset + z_end;
            if h <= EPS
                || !extrude_sloped_polygon(&mut builder, &poly, &[], |_| z_top, h, &frame.placement)
            {
                return None;
            }
        }
    }

    builder.finish(
        cov.id.clone(),
        EntityType::Covering,
        cov.name.clone(),
        &frame,
        style,
    )
}

fn build_reinforcement_mesh(
    index: &ModelIndex<'_>,
    rebar: &ReinforcementEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let frame = resolve_frame(index, rebar.id.as_str());
    let style = material_style_by_id(index, &rebar.material_id);
    let mut builder = MeshBuilder::new();
    let r = (0.5 * rebar.diameter).max(0.002);
    let bar_poly = rebar_circle_poly(r, 8);

    match &rebar.spec {
        RebarSpec::BarSet {
            path, distribution, ..
        } => {
            let (count, step) = match distribution {
                Some(arr) => (arr.count.max(1), scale3(arr.direction, arr.spacing)),
                None => (1, [0.0, 0.0, 0.0]),
            };
            for idx in 0..count {
                let offset = scale3(step, f64::from(idx));
                for curve in path {
                    let pts: Vec<Point3> = curve
                        .sample_polyline(max_chord_err.max(0.02))
                        .into_iter()
                        .map(|p| add3(p, offset))
                        .collect();
                    if pts.len() >= 2 {
                        sweep_profile_along_polyline(
                            &mut builder,
                            &bar_poly,
                            &pts,
                            &frame.placement,
                        );
                    }
                }
            }
        }
        RebarSpec::MeshSheet {
            geometry,
            elevation_z,
            step_x,
            step_y,
            diameter_y,
        } => {
            let poly = geometry.to_polygon(max_chord_err.max(0.02));
            let bbox = Aabb2::from_points(poly.outer.iter().copied())?;
            let ry = (0.5 * diameter_y.unwrap_or(rebar.diameter)).max(0.002);
            let poly_y = rebar_circle_poly(ry, 8);
            if *step_x > EPS {
                let mut x = bbox.min[0] + 0.5 * *step_x;
                let mut guard = 0usize;
                while x <= bbox.max[0] && guard < 500 {
                    guard += 1;
                    for (y0, y1) in clip_vertical_line_in_polygon(x, &poly) {
                        sweep_profile_along_polyline(
                            &mut builder,
                            &bar_poly,
                            &[[x, y0, *elevation_z], [x, y1, *elevation_z]],
                            &frame.placement,
                        );
                    }
                    x += *step_x;
                }
            }
            if *step_y > EPS {
                let mut y = bbox.min[1] + 0.5 * *step_y;
                let mut guard = 0usize;
                while y <= bbox.max[1] && guard < 500 {
                    guard += 1;
                    for (x0, x1) in clip_horizontal_line_in_polygon(y, &poly) {
                        sweep_profile_along_polyline(
                            &mut builder,
                            &poly_y,
                            &[[x0, y, elevation_z + r + ry], [x1, y, elevation_z + r + ry]],
                            &frame.placement,
                        );
                    }
                    y += *step_y;
                }
            }
        }
    }

    builder.finish(
        rebar.id.clone(),
        EntityType::Reinforcement,
        rebar.name.clone(),
        &frame,
        style,
    )
}

fn rebar_circle_poly(r: f64, sides: usize) -> Polygon2 {
    let mut outer = Vec::with_capacity(sides);
    for i in 0..sides {
        let ang = 2.0 * PI * (i as f64) / (sides as f64);
        let (s, c) = ang.sin_cos();
        outer.push([r * c, r * s]);
    }
    Polygon2 {
        outer,
        holes: Vec::new(),
    }
}

fn clip_vertical_line_in_polygon(x: f64, poly: &Polygon2) -> Vec<(f64, f64)> {
    let mut ys = Vec::new();
    for ring in std::iter::once(&poly.outer).chain(poly.holes.iter()) {
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            if (a[0] <= x && b[0] > x) || (b[0] <= x && a[0] > x) {
                let t = (x - a[0]) / (b[0] - a[0]);
                ys.push(a[1] + t * (b[1] - a[1]));
            }
        }
    }
    ys.sort_by(f64::total_cmp);
    ys.chunks_exact(2)
        .filter(|pair| pair[1] - pair[0] > 0.01)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

fn clip_horizontal_line_in_polygon(y: f64, poly: &Polygon2) -> Vec<(f64, f64)> {
    let mut xs = Vec::new();
    for ring in std::iter::once(&poly.outer).chain(poly.holes.iter()) {
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                let t = (y - a[1]) / (b[1] - a[1]);
                xs.push(a[0] + t * (b[0] - a[0]));
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.chunks_exact(2)
        .filter(|pair| pair[1] - pair[0] > 0.01)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

fn build_terrain_mesh(
    index: &ModelIndex<'_>,
    terr: &TerrainEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let boundary_poly = terr.surface.boundary.to_polygon(max_chord_err.max(0.05));
    let perim = ensure_ring_orientation(boundary_poly.outer.clone(), true);
    if perim.len() < 3 {
        return None;
    }
    let bbox = Aabb2::from_points(perim.iter().copied())?;

    let exc_polys: Vec<(Polygon2, f64)> = terr
        .excavations
        .iter()
        .map(|e| {
            (
                e.geometry.to_polygon(max_chord_err.max(0.05)),
                e.bottom_elevation,
            )
        })
        .collect();

    let mut pts: Vec<Point2> = Vec::new();
    let push_unique = |p: Point2, list: &mut Vec<Point2>| {
        if !list.iter().any(|&q| dist2(p, q) < 1e-4) {
            list.push(p);
        }
    };

    // Keep perimeter vertex count fixed at the front so skirt shares exact perimeter vertices
    let mut refined_perim: Vec<Point2> = Vec::new();
    for i in 0..perim.len() {
        let a = perim[i];
        let b = perim[(i + 1) % perim.len()];
        refined_perim.push(a);
        let len = dist2(a, b);
        let segs = ((len / 5.0).ceil() as usize).clamp(1, 8);
        for k in 1..segs {
            let t = (k as f64) / (segs as f64);
            refined_perim.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    for &p in &refined_perim {
        push_unique(p, &mut pts);
    }

    for &pt in &terr.surface.points {
        let p2 = [pt[0], pt[1]];
        if point_in_polygon(p2, &boundary_poly) {
            push_unique(p2, &mut pts);
        }
    }
    for &[a, b] in &terr.surface.breaklines {
        for p2 in [
            [a[0], a[1]],
            [b[0], b[1]],
            [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])],
        ] {
            if point_in_polygon(p2, &boundary_poly) {
                push_unique(p2, &mut pts);
            }
        }
    }
    for (ep, _) in &exc_polys {
        for &p in &ep.outer {
            if point_in_polygon(p, &boundary_poly) {
                push_unique(p, &mut pts);
            }
        }
    }
    let grid_n = 8usize;
    for ix in 1..grid_n {
        for iy in 1..grid_n {
            let fx = (ix as f64) / (grid_n as f64);
            let fy = (iy as f64) / (grid_n as f64);
            let p2 = [
                bbox.min[0] + fx * (bbox.max[0] - bbox.min[0]),
                bbox.min[1] + fy * (bbox.max[1] - bbox.min[1]),
            ];
            if point_in_polygon(p2, &boundary_poly) {
                push_unique(p2, &mut pts);
            }
        }
    }

    let tris_2d = bowyer_watson_delaunay(&pts);
    if tris_2d.is_empty() {
        return None;
    }

    let z_at = |p: Point2| -> f64 {
        let mut z = terr.surface.elevation_at(p);
        for (ep, bottom) in &exc_polys {
            if point_in_polygon(p, ep) {
                z = z.min(*bottom);
            }
        }
        z
    };

    let top_zs: Vec<f64> = pts.iter().map(|&p| z_at(p)).collect();
    let min_z = top_zs.iter().copied().fold(f64::INFINITY, f64::min);
    let skirt = terr
        .type_id
        .as_deref()
        .and_then(|tid| match index.get(tid) {
            Some(Entity::AssemblyType(at)) => Some(at.total_thickness()),
            _ => None,
        })
        .unwrap_or(terr.base_thickness)
        .max(0.1);
    let z_bot = min_z - skirt;

    let mut builder = MeshBuilder::new();
    for [i, j, k] in tris_2d {
        let pa = pts[i];
        let pb = pts[j];
        let pc = pts[k];
        let cent = [(pa[0] + pb[0] + pc[0]) / 3.0, (pa[1] + pb[1] + pc[1]) / 3.0];
        if !point_in_polygon(cent, &boundary_poly) {
            continue;
        }
        let cross_z = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
        let (a, b, c) = if cross_z >= 0.0 { (i, j, k) } else { (i, k, j) };
        builder.push_tri_auto([
            [pts[a][0], pts[a][1], top_zs[a]],
            [pts[b][0], pts[b][1], top_zs[b]],
            [pts[c][0], pts[c][1], top_zs[c]],
        ]);
    }

    // Bottom cap
    let bot_poly = Polygon2 {
        outer: refined_perim.clone(),
        holes: Vec::new(),
    };
    for [a, b, c] in triangulate_polygon(&bot_poly) {
        builder.push_tri_auto([
            [a[0], a[1], z_bot],
            [c[0], c[1], z_bot],
            [b[0], b[1], z_bot],
        ]);
    }

    // Perimeter skirt
    let pn = refined_perim.len();
    for idx in 0..pn {
        let p0 = refined_perim[idx];
        let p1 = refined_perim[(idx + 1) % pn];
        let z0 = z_at(p0);
        let z1 = z_at(p1);
        builder.push_quad_auto([
            [p0[0], p0[1], z_bot],
            [p1[0], p1[1], z_bot],
            [p1[0], p1[1], z1],
            [p0[0], p0[1], z0],
        ]);
    }

    let style = terr
        .type_id
        .as_deref()
        .and_then(|tid| match index.get(tid) {
            Some(Entity::AssemblyType(at)) => Some(primary_material(index, &at.layers)),
            _ => None,
        })
        .unwrap_or(MeshStyle {
            material_id: None,
            color: "#7CB342".to_owned(),
            opacity: 1.0,
        });

    let frame = EntityFrame {
        building_id: None,
        storey_id: None,
        placement: Placement2::default(),
    };
    builder.finish(
        terr.id.clone(),
        EntityType::Terrain,
        terr.name.clone(),
        &frame,
        style,
    )
}

fn bowyer_watson_delaunay(pts: &[Point2]) -> Vec<[usize; 3]> {
    if pts.len() < 3 {
        return Vec::new();
    }
    let Some(bbox) = Aabb2::from_points(pts.iter().copied()) else {
        return Vec::new();
    };
    let dx = (bbox.max[0] - bbox.min[0]).max(1.0);
    let dy = (bbox.max[1] - bbox.min[1]).max(1.0);
    let dmax = dx.max(dy);
    let midx = 0.5 * (bbox.min[0] + bbox.max[0]);
    let midy = 0.5 * (bbox.min[1] + bbox.max[1]);

    let n = pts.len();
    let mut all = pts.to_vec();
    all.push([midx - 20.0 * dmax, midy - dmax]);
    all.push([midx, midy + 20.0 * dmax]);
    all.push([midx + 20.0 * dmax, midy - dmax]);

    let mut tris = vec![[n, n + 1, n + 2]];

    for p_idx in 0..n {
        let p = all[p_idx];
        let mut bad = Vec::new();
        let mut keep = Vec::new();
        for t in tris {
            if point_in_circumcircle(p, all[t[0]], all[t[1]], all[t[2]]) {
                bad.push(t);
            } else {
                keep.push(t);
            }
        }
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for t in &bad {
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let shared = bad
                    .iter()
                    .filter(|other| !std::ptr::eq(*other, t))
                    .any(|o| {
                        [(o[0], o[1]), (o[1], o[2]), (o[2], o[0])]
                            .into_iter()
                            .any(|oe| (oe.0 == e.0 && oe.1 == e.1) || (oe.0 == e.1 && oe.1 == e.0))
                    });
                if !shared {
                    edges.push(e);
                }
            }
        }
        tris = keep;
        for (e0, e1) in edges {
            tris.push([e0, e1, p_idx]);
        }
    }

    tris.into_iter()
        .filter(|t| t[0] < n && t[1] < n && t[2] < n)
        .collect()
}

fn point_in_circumcircle(p: Point2, a: Point2, b: Point2, c: Point2) -> bool {
    let ax = a[0] - p[0];
    let ay = a[1] - p[1];
    let bx = b[0] - p[0];
    let by = b[1] - p[1];
    let cx = c[0] - p[0];
    let cy = c[1] - p[1];
    let orient = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by) - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    if orient >= 0.0 {
        det > 1e-9
    } else {
        det < -1e-9
    }
}

fn build_site_element_mesh(
    index: &ModelIndex<'_>,
    se: &SiteElementEntity,
    max_chord_err: f64,
) -> Option<RenderMesh> {
    let thickness = se
        .type_id
        .as_deref()
        .and_then(|tid| match index.get(tid) {
            Some(Entity::AssemblyType(at)) => Some(at.total_thickness()),
            _ => None,
        })
        .unwrap_or(0.1)
        .max(0.02);
    let style = se
        .type_id
        .as_deref()
        .and_then(|tid| match index.get(tid) {
            Some(Entity::AssemblyType(at)) => Some(primary_material(index, &at.layers)),
            _ => None,
        })
        .unwrap_or_else(|| MeshStyle {
            material_id: None,
            color: site_element_color(se.kind).to_owned(),
            opacity: 1.0,
        });

    let terrain = if se.drape_on_terrain {
        index
            .entities_of_type(EntityType::Terrain)
            .first()
            .and_then(|e| match e {
                Entity::Terrain(t) => Some(t),
                _ => None,
            })
    } else {
        None
    };

    let z_fn = |p: Point2| -> f64 {
        let base = terrain.map_or(0.0, |t| t.surface.elevation_at(p));
        base + se.elevation_offset
    };

    let mut builder = MeshBuilder::new();
    let frame = EntityFrame {
        building_id: None,
        storey_id: None,
        placement: Placement2::default(),
    };

    match &se.geometry {
        SiteGeometry::Area { region } => {
            let poly = region.to_polygon(max_chord_err.max(0.05));
            if !extrude_sloped_polygon(&mut builder, &poly, &[], z_fn, thickness, &frame.placement)
            {
                return None;
            }
        }
        SiteGeometry::Corridor { path, width } => {
            let hw = 0.5 * *width;
            let mut any = false;
            for curve in path {
                let ring = curve_strip_ring(curve, hw, hw, max_chord_err.max(0.05));
                if ring.len() >= 3 {
                    let poly = Polygon2 {
                        outer: ensure_ring_orientation(ring, true),
                        holes: Vec::new(),
                    };
                    if extrude_sloped_polygon(
                        &mut builder,
                        &poly,
                        &[],
                        z_fn,
                        thickness,
                        &frame.placement,
                    ) {
                        any = true;
                    }
                }
            }
            if !any {
                return None;
            }
        }
    }

    builder.finish(
        se.id.clone(),
        EntityType::SiteElement,
        se.name.clone(),
        &frame,
        style,
    )
}

fn site_element_color(kind: SiteElementKind) -> &'static str {
    match kind {
        SiteElementKind::Road => "#475569",
        SiteElementKind::Sidewalk => "#CBD5E1",
        SiteElementKind::Parking => "#64748B",
        SiteElementKind::Plaza => "#E2E8F0",
        SiteElementKind::Landscape => "#84CC16",
        SiteElementKind::Water => "#38BDF8",
        SiteElementKind::Parcel | SiteElementKind::Setback => "#FCD34D",
        SiteElementKind::Fence | SiteElementKind::RetainingWall => "#78716C",
        SiteElementKind::UtilityZone => "#F97316",
    }
}

fn build_mass_output(
    index: &ModelIndex<'_>,
    mass: &MassEntity,
    max_chord_err: f64,
    meshes: &mut Vec<RenderMesh>,
    instances: &mut Vec<InstanceMeshRef>,
) {
    let frame = resolve_frame(index, mass.id.as_str());
    let (color, opacity) = match mass.operation {
        MassOperation::Minus => ("#EF4444", 0.35),
        MassOperation::Plus => ("#10B981", 0.55),
        MassOperation::Solid => (mass_usage_color(mass.usage), 0.65),
    };
    let style = MeshStyle {
        material_id: None,
        color: color.to_owned(),
        opacity,
    };

    match &mass.form {
        MassForm::Extruded {
            base,
            base_offset,
            height,
        } => {
            if *height <= EPS {
                return;
            }
            let poly = base.to_polygon(max_chord_err);
            let mut builder = MeshBuilder::new();
            let z_top = base_offset + height;
            if extrude_sloped_polygon(
                &mut builder,
                &poly,
                &[],
                |_| z_top,
                *height,
                &frame.placement,
            ) {
                if let Some(m) = builder.finish(
                    mass.id.clone(),
                    EntityType::Mass,
                    mass.name.clone(),
                    &frame,
                    style,
                ) {
                    meshes.push(m);
                }
            }
        }
        MassForm::Lofted {
            base,
            top,
            base_offset,
            height,
        } => {
            if *height <= EPS || base.outer.len() < 3 || base.outer.len() != top.outer.len() {
                return;
            }
            let n = base.outer.len();
            let z0 = *base_offset;
            let z1 = base_offset + height;
            let b_ring = if ring_signed_area(&base.outer) < 0.0 {
                let mut r = base.outer.clone();
                r.reverse();
                r
            } else {
                base.outer.clone()
            };
            let t_ring = if ring_signed_area(&top.outer) < 0.0 {
                let mut r = top.outer.clone();
                r.reverse();
                r
            } else {
                top.outer.clone()
            };

            let mut builder = MeshBuilder::new();
            for i in 0..n {
                let j = (i + 1) % n;
                let pb0 = transform_point3([b_ring[i][0], b_ring[i][1], z0], &frame.placement);
                let pb1 = transform_point3([b_ring[j][0], b_ring[j][1], z0], &frame.placement);
                let pt1 = transform_point3([t_ring[j][0], t_ring[j][1], z1], &frame.placement);
                let pt0 = transform_point3([t_ring[i][0], t_ring[i][1], z1], &frame.placement);
                builder.push_quad_auto([pb0, pb1, pt1, pt0]);
            }
            for [a, b, c] in triangulate_polygon(&Polygon2 {
                outer: b_ring,
                holes: Vec::new(),
            }) {
                builder.push_tri_auto([
                    transform_point3([a[0], a[1], z0], &frame.placement),
                    transform_point3([c[0], c[1], z0], &frame.placement),
                    transform_point3([b[0], b[1], z0], &frame.placement),
                ]);
            }
            for [a, b, c] in triangulate_polygon(&Polygon2 {
                outer: t_ring,
                holes: Vec::new(),
            }) {
                builder.push_tri_auto([
                    transform_point3([a[0], a[1], z1], &frame.placement),
                    transform_point3([b[0], b[1], z1], &frame.placement),
                    transform_point3([c[0], c[1], z1], &frame.placement),
                ]);
            }
            if let Some(m) = builder.finish(
                mass.id.clone(),
                EntityType::Mass,
                mass.name.clone(),
                &frame,
                style,
            ) {
                meshes.push(m);
            }
        }
        MassForm::Freeform { shape, placement } => {
            let world_p = compose_placement2_with_placement3(&frame.placement, placement);
            match shape {
                ShapeAsset::Primitives { items } => {
                    let mut builder = MeshBuilder::new();
                    for prim in items {
                        push_solid_prim(&mut builder, prim, &world_p, None, false, max_chord_err);
                    }
                    if let Some(m) = builder.finish(
                        mass.id.clone(),
                        EntityType::Mass,
                        mass.name.clone(),
                        &frame,
                        style,
                    ) {
                        meshes.push(m);
                    }
                }
                ShapeAsset::MeshRef { .. } | ShapeAsset::BrepRef { .. } => {
                    if let Some(inst) = build_instance_mesh_ref(
                        index,
                        mass.id.clone(),
                        shape,
                        &world_p,
                        None,
                        false,
                        None,
                    ) {
                        instances.push(inst);
                    }
                }
            }
        }
    }
}

fn mass_usage_color(usage: MassUsage) -> &'static str {
    match usage {
        MassUsage::Residential => "#F59E0B",
        MassUsage::Commercial => "#3B82F6",
        MassUsage::Parking => "#6B7280",
        MassUsage::Social => "#EC4899",
        MassUsage::Technical => "#8B5CF6",
        MassUsage::Mixed => "#14B8A6",
        MassUsage::Other => "#94A3B8",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use bimbo_schema::{
        AssemblyTypeEntity, AssemblyUsage, BuildingEntity, BuildingKind, EntityMeta,
        MaterialCategory, MaterialEntity, StoreyEntity, StoreyKind, VerticalSpan, WallAlignment,
    };
    use std::sync::Arc;

    #[test]
    fn wall_l_and_t_junctions_trim_cleanly_without_overlap() {
        let mut m = BimboModel::empty_site("site:1", "Site");
        for e in [
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
                name: "Conc".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#AAA".into(),
                opacity: 1.0,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "W200".into(),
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
            Entity::Building(BuildingEntity {
                id: "b:1".into(),
                name: "B".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "L1".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            // Structural L-priority wall along X: [0, 0] -> [6, 0]
            Entity::Wall(WallEntity {
                id: "wall:a".into(),
                name: "A".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [6.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: bimbo_schema::JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            // Non-structural L-junction wall along Y from [0, 0] -> [0, 4]
            Entity::Wall(WallEntity {
                id: "wall:b".into(),
                name: "B".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [0.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: bimbo_schema::JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            // T-junction partition from [3, 0] -> [3, 3]
            Entity::Wall(WallEntity {
                id: "wall:t".into(),
                name: "T".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([3.0, 0.0], [3.0, 3.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: bimbo_schema::JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        ] {
            m.entities.insert(e.id().to_owned(), Arc::new(e));
        }

        let plan = build_render_plan(&m, &RenderPlanOptions::default());
        let ma = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:a")
            .unwrap();
        let mb = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:b")
            .unwrap();
        let mt = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:t")
            .unwrap();
        // Priority wall:a extends outward by 0.1 at corner -> min.x = -0.1
        assert!((ma.aabb.min[0] - (-0.1)).abs() < 1e-6);
        assert!((ma.aabb.max[1] - 0.1).abs() < 1e-6);
        // Secondary wall:b and T-wall:t start cleanly at y = +0.1 (butt contact with zero overlap)
        assert!((mb.aabb.min[1] - 0.1).abs() < 1e-6);
        assert!((mt.aabb.min[1] - 0.1).abs() < 1e-6);

        // The schedule and the mesh share a trim interval. A cut close to
        // the junction must survive even when it starts inside the trim.
        m.entities.insert(
            "open:t".into(),
            Arc::new(Entity::Opening(bimbo_schema::OpeningEntity {
                id: "open:t".into(),
                name: "Cut".into(),
                parent: Some("wall:t".into()),
                meta: EntityMeta::default(),
                kind: bimbo_schema::OpeningKind::Void,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 0.03,
                    sill_height: 0.5,
                    width: 0.2,
                    height: 0.3,
                },
                flip_facing: false,
                flip_hand: false,
            })),
        );
        let index = ModelIndex::build(&m);
        if let Entity::Wall(wall) = m.entities["wall:t"].as_ref() {
            assert_eq!(index.wall_axis_interval(wall, None), (0.03, 3.0));
        }
        let plan = build_render_plan(&m, &RenderPlanOptions::default());
        let mt = plan
            .meshes
            .iter()
            .find(|mesh| mesh.entity_id == "wall:t")
            .unwrap();
        assert!((mt.aabb.min[1] - 0.03).abs() < 1e-6);
    }

    #[test]
    fn mesh_builder_deduplicates_coplanar_vertices_and_emits_unit_normals() {
        let mut builder = MeshBuilder::new();
        // Single planar quad -> 4 shared vertices, 6 indices (instead of 6 vertices).
        builder.push_quad_auto([
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]);
        assert_eq!(builder.positions.len(), 4);
        assert_eq!(builder.indices, vec![0, 1, 2, 0, 2, 3]);

        // Adjacent coplanar quad sharing edge [1,0,0]..[1,1,0] -> only 2 new vertices (total 6).
        builder.push_quad_auto([
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]);
        assert_eq!(builder.positions.len(), 6);
        assert_eq!(builder.indices.len(), 12);
        for n in &builder.normals {
            assert!(n.iter().all(|v| v.is_finite()));
            let mag = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((mag - 1.0).abs() < 1e-9);
        }
        for &idx in &builder.indices {
            assert!((idx as usize) < builder.positions.len());
        }
    }

    #[test]
    fn smooth_sphere_and_cylinder_share_curved_vertices_with_sharp_caps() {
        let mut sphere = MeshBuilder::new();
        push_sphere_mesh(
            &mut sphere,
            [0.0, 0.0, 0.0],
            1.0,
            8,
            16,
            &Placement3::default(),
            None,
            false,
        );
        // 2 poles + 7 rings * 16 sectors = 114 indexed vertices (vs 672 unshared)
        assert_eq!(sphere.positions.len(), 114);
        assert_eq!(sphere.indices.len(), 224 * 3);
        for (p, n) in sphere.positions.iter().zip(sphere.normals.iter()) {
            let dot = p[0] * n[0] + p[1] * n[1] + p[2] * n[2];
            assert!((dot - 1.0).abs() < 1e-9);
        }

        let mut cyl = MeshBuilder::new();
        push_cylinder_mesh(
            &mut cyl,
            [0.0, 0.0, 0.0],
            1.0,
            2.0,
            [0.0, 0.0, 1.0],
            16,
            &Placement3::default(),
            None,
            false,
        );
        // 2*16 side + (1+16) bot cap + (1+16) top cap = 66 indexed vertices (vs 192 unshared)
        assert_eq!(cyl.positions.len(), 66);
        assert_eq!(cyl.indices.len(), 64 * 3);
        // Every vertex normal is either radial (z == 0) or axial cap (|z| == 1)
        for n in &cyl.normals {
            assert!(n[2].abs() < 1e-9 || (n[2].abs() - 1.0).abs() < 1e-9);
        }
    }
}
