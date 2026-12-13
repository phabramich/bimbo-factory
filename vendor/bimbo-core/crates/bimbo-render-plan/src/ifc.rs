use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bimbo_schema::{
    BimboModel, Entity, EntityId, EntityType, HostPlacement, MemberRole, MepSegmentKind,
    ModelIndex, OpeningKind,
};

use crate::types::{RenderError, RenderMesh, RenderPlan, RenderPlanError};

const IFC_B64_CHARS: &[u8; 64] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";

fn is_valid_ifc_guid(s: &str) -> bool {
    s.len() == 22 && s.as_bytes().iter().all(|b| IFC_B64_CHARS.contains(b))
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn deterministic_128_hash(key: &str) -> u128 {
    let mut h1: u64 = 0xCBF2_9CE4_8422_2325;
    let mut h2: u64 = 0x8422_2325_CBF2_9CE4;
    for &b in key.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0000_0100_0000_01B3);
        h2 = h2.wrapping_mul(0x0000_0100_0000_01B3) ^ u64::from(b);
    }
    let hi = splitmix64(h1);
    let lo = splitmix64(h2 ^ hi);
    (u128::from(hi) << 64) | u128::from(lo)
}

/// Encode a 128-bit integer into IFC's standard 22-character Base64 GlobalId.
pub fn encode_ifc_guid_from_key(key: &str) -> String {
    let raw = deterministic_128_hash(key);
    let mut out = [b'0'; 22];
    // Top 2 bits go into index 0 (valid IFC GUID starts with '0'..'3').
    let top2 = ((raw >> 126) & 0x03) as usize;
    out[0] = IFC_B64_CHARS[top2];
    for (idx, slot) in out.iter_mut().enumerate().skip(1) {
        let shift = 126 - idx * 6;
        let sextet = ((raw >> shift) & 0x3F) as usize;
        *slot = IFC_B64_CHARS[sextet];
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn entity_ifc_guid(entity: &Entity) -> String {
    if let Some(ext) = entity.meta().external_ref.as_ref() {
        if let Some(ref g) = ext.ifc_guid {
            if is_valid_ifc_guid(g) {
                return g.clone();
            }
        }
    }
    encode_ifc_guid_from_key(entity.id())
}

fn escape_step_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    out.push('\'');
    let mut non_ascii_buf: Vec<u16> = Vec::new();
    let flush_non_ascii = |buf: &mut Vec<u16>, dst: &mut String| {
        if buf.is_empty() {
            return;
        }
        dst.push_str("\\X2\\");
        for unit in buf.drain(..) {
            let _ = write!(dst, "{unit:04X}");
        }
        dst.push_str("\\X0\\");
    };

    for ch in input.chars() {
        if ch.is_ascii() {
            flush_non_ascii(&mut non_ascii_buf, &mut out);
            match ch {
                '\'' => out.push_str("''"),
                '\\' => out.push_str("\\\\"),
                '\n' | '\r' | '\t' => out.push(' '),
                c if (c as u32) < 32 || (c as u32) == 127 => out.push(' '),
                c => out.push(c),
            }
        } else {
            let mut units = [0u16; 2];
            for u in ch.encode_utf16(&mut units) {
                non_ascii_buf.push(*u);
            }
        }
    }
    flush_non_ascii(&mut non_ascii_buf, &mut out);
    out.push('\'');
    out
}

fn fmt_real(v: f64) -> String {
    if !v.is_finite() {
        return "0.".to_owned();
    }
    let rounded = if v.abs() < 1e-12 { 0.0 } else { v };
    let mut s = format!("{rounded:.6}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        return s;
    }
    s
}

struct StepWriter {
    next_id: usize,
    lines: Vec<String>,
}

impl StepWriter {
    fn new() -> Self {
        Self {
            next_id: 1,
            lines: Vec::new(),
        }
    }

    fn emit(&mut self, entity_line: &str) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.lines.push(format!("#{id}={entity_line};"));
        id
    }

    fn emit_refs(ids: &[usize]) -> String {
        let mut s = String::from("(");
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "#{id}");
        }
        s.push(')');
        s
    }
}

fn sanitize_ifc_class_hint(hint: Option<&str>) -> Option<String> {
    let raw = hint?.trim();
    if raw.len() >= 4
        && raw.is_ascii()
        && raw.chars().all(|c| c.is_ascii_alphanumeric())
        && raw.to_ascii_uppercase().starts_with("IFC")
    {
        Some(raw.to_ascii_uppercase())
    } else {
        None
    }
}

fn build_tessellation_shape(
    w: &mut StepWriter,
    body_subcontext_id: usize,
    meshes: &[&RenderMesh],
) -> Option<usize> {
    let mut all_points: Vec<[f64; 3]> = Vec::new();
    let mut all_faces: Vec<[usize; 3]> = Vec::new();

    for mesh in meshes {
        if mesh.positions.is_empty() || mesh.indices.len() < 3 {
            continue;
        }
        let base = all_points.len();
        for &p in &mesh.positions {
            if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                all_points.push(p);
            } else {
                all_points.push([0.0, 0.0, 0.0]);
            }
        }
        let limit = mesh.positions.len();
        for tri in mesh.indices.chunks_exact(3) {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            if a < limit && b < limit && c < limit {
                // IFCINDEXEDPOLYGONALFACE uses 1-based vertex indices.
                all_faces.push([base + a + 1, base + b + 1, base + c + 1]);
            }
        }
    }

    if all_points.is_empty() || all_faces.is_empty() {
        return None;
    }

    let mut pt_buf = String::from("IFCCARTESIANPOINTLIST3D((");
    for (i, p) in all_points.iter().enumerate() {
        if i > 0 {
            pt_buf.push(',');
        }
        let _ = write!(
            pt_buf,
            "({},{},{})",
            fmt_real(p[0]),
            fmt_real(p[1]),
            fmt_real(p[2])
        );
    }
    pt_buf.push_str("))");
    let pt_list_id = w.emit(&pt_buf);

    let mut face_ids = Vec::with_capacity(all_faces.len());
    for [a, b, c] in all_faces {
        face_ids.push(w.emit(&format!("IFCINDEXEDPOLYGONALFACE(({a},{b},{c}))")));
    }

    let faces_refs = StepWriter::emit_refs(&face_ids);
    let faceset_id = w.emit(&format!(
        "IFCPOLYGONALFACESET(#{pt_list_id},.T.,{faces_refs},$)"
    ));
    let shape_rep_id = w.emit(&format!(
        "IFCSHAPEREPRESENTATION(#{body_subcontext_id},'Body','Tessellation',(#{faceset_id}))"
    ));
    Some(w.emit(&format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{shape_rep_id}))")))
}

fn ifc_class_for_entity(index: &ModelIndex<'_>, entity: &Entity) -> String {
    match entity {
        Entity::Wall(_) => "IFCWALL".to_owned(),
        Entity::Slab(_) => "IFCSLAB".to_owned(),
        Entity::Roof(_) => "IFCROOF".to_owned(),
        Entity::CurtainWall(_) => "IFCCURTAINWALL".to_owned(),
        Entity::Stair(_) => "IFCSTAIR".to_owned(),
        Entity::Ramp(_) => "IFCRAMP".to_owned(),
        Entity::Railing(_) => "IFCRAILING".to_owned(),
        Entity::Covering(_) => "IFCCOVERING".to_owned(),
        Entity::Column(_) => "IFCCOLUMN".to_owned(),
        Entity::Member(mem) => match mem.role {
            MemberRole::Beam
            | MemberRole::Girder
            | MemberRole::Joist
            | MemberRole::Purlin
            | MemberRole::Lintel => "IFCBEAM".to_owned(),
            MemberRole::Brace
            | MemberRole::Strut
            | MemberRole::TrussChord
            | MemberRole::TrussWeb
            | MemberRole::Tie => "IFCMEMBER".to_owned(),
        },
        Entity::Footing(_) => "IFCFOOTING".to_owned(),
        Entity::Reinforcement(_) => "IFCREINFORCINGBAR".to_owned(),
        Entity::Opening(op) => match op.kind {
            OpeningKind::Door | OpeningKind::Gate => "IFCDOOR".to_owned(),
            OpeningKind::Window | OpeningKind::Skylight => "IFCWINDOW".to_owned(),
            OpeningKind::Void => "IFCOPENINGELEMENT".to_owned(),
        },
        Entity::MepSegment(seg) => match seg.kind {
            MepSegmentKind::Pipe => "IFCPIPESEGMENT".to_owned(),
            MepSegmentKind::Duct => "IFCDUCTSEGMENT".to_owned(),
            MepSegmentKind::CableTray
            | MepSegmentKind::Conduit
            | MepSegmentKind::Cable
            | MepSegmentKind::Wire
            | MepSegmentKind::Busbar => "IFCCABLECARRIERSEGMENT".to_owned(),
        },
        Entity::MepNode(_) => "IFCFLOWFITTING".to_owned(),
        Entity::Terrain(_) => "IFCGEOGRAPHICELEMENT".to_owned(),
        Entity::FamilyInstance(fi) => {
            if let Some(Entity::FamilyType(ft)) = index.get(&fi.type_id) {
                if let Some(cls) = sanitize_ifc_class_hint(ft.ifc_class_hint.as_deref()) {
                    return cls;
                }
            }
            "IFCBUILDINGELEMENTPROXY".to_owned()
        }
        Entity::Shaft(_) => "IFCOPENINGELEMENT".to_owned(),
        Entity::SiteElement(_) | Entity::Mass(_) => "IFCBUILDINGELEMENTPROXY".to_owned(),
        _ => "IFCBUILDINGELEMENTPROXY".to_owned(),
    }
}

fn is_physical_export_entity(entity: &Entity) -> bool {
    matches!(
        entity,
        Entity::Wall(_)
            | Entity::Opening(_)
            | Entity::Slab(_)
            | Entity::Roof(_)
            | Entity::CurtainWall(_)
            | Entity::Stair(_)
            | Entity::Ramp(_)
            | Entity::Railing(_)
            | Entity::Shaft(_)
            | Entity::Covering(_)
            | Entity::Column(_)
            | Entity::Member(_)
            | Entity::Footing(_)
            | Entity::Reinforcement(_)
            | Entity::MepNode(_)
            | Entity::MepSegment(_)
            | Entity::FamilyInstance(_)
            | Entity::Terrain(_)
            | Entity::SiteElement(_)
            | Entity::Mass(_)
    )
}

fn emit_physical_element(
    w: &mut StepWriter,
    index: &ModelIndex<'_>,
    entity: &Entity,
    owner_id: usize,
    placement_id: usize,
    shape_id: Option<usize>,
) -> usize {
    let class_name = ifc_class_for_entity(index, entity);
    let guid = escape_step_string(&entity_ifc_guid(entity));
    let name = escape_step_string(entity.name());
    let obj_type = escape_step_string(&format!("{:?}", entity.entity_type()));
    let tag = escape_step_string(entity.id());
    let shape_ref = shape_id.map_or_else(|| "$".to_owned(), |id| format!("#{id}"));

    match entity {
        Entity::Opening(op) if matches!(op.kind, OpeningKind::Door | OpeningKind::Gate) => {
            w.emit(&format!(
                "{class_name}({guid},#{owner_id},{name},$,{obj_type},#{placement_id},{shape_ref},{tag},$,$,.DOOR.,.NOTDEFINED.,$)"
            ))
        }
        Entity::Opening(op)
            if matches!(op.kind, OpeningKind::Window | OpeningKind::Skylight) =>
        {
            w.emit(&format!(
                "{class_name}({guid},#{owner_id},{name},$,{obj_type},#{placement_id},{shape_ref},{tag},$,$,.WINDOW.,.NOTDEFINED.,$)"
            ))
        }
        Entity::Reinforcement(reb) => {
            let diam = fmt_real(reb.diameter);
            w.emit(&format!(
                "{class_name}({guid},#{owner_id},{name},$,{obj_type},#{placement_id},{shape_ref},{tag},$,{diam},$,$,.NOTDEFINED.,$)"
            ))
        }
        _ => w.emit(&format!(
            "{class_name}({guid},#{owner_id},{name},$,{obj_type},#{placement_id},{shape_ref},{tag},$)"
        )),
    }
}

/// Export a [`BimboModel`] + [`RenderPlan`] into an ISO-10303-21 `IFC4X3_ADD2` STEP string.
pub fn export_model_to_ifc43(
    model: &BimboModel,
    plan: &RenderPlan,
) -> Result<String, RenderPlanError> {
    let index = ModelIndex::build(model);
    let site_ent = index
        .entities_of_type(EntityType::Site)
        .first()
        .copied()
        .ok_or_else(|| RenderError::ExportFailed("model has no Site root entity".to_owned()))?;
    let Entity::Site(site) = site_ent else {
        return Err(RenderError::ExportFailed(
            "root entity is not Site".to_owned(),
        ));
    };

    let mut meshes_by_entity: BTreeMap<&str, Vec<&RenderMesh>> = BTreeMap::new();
    for m in &plan.meshes {
        meshes_by_entity
            .entry(m.entity_id.as_str())
            .or_default()
            .push(m);
    }

    let mut w = StepWriter::new();

    // Shared boilerplate entities
    let person_id = w.emit("IFCPERSON($,$,'BIMbo',$,$,$,$,$)");
    let org_id = w.emit("IFCORGANIZATION($,'BIMbo Core',$,$,$)");
    let p_and_o_id = w.emit(&format!(
        "IFCPERSONANDORGANIZATION(#{person_id},#{org_id},$)"
    ));
    let app_id = w.emit(&format!(
        "IFCAPPLICATION(#{org_id},'0.5.0','bimbo-render-plan','bimbo-core')"
    ));
    let owner_id = w.emit(&format!(
        "IFCOWNERHISTORY(#{p_and_o_id},#{app_id},$,.NOCHANGE.,$,#{p_and_o_id},#{app_id},0)"
    ));

    let len_unit = w.emit("IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.)");
    let area_unit = w.emit("IFCSIUNIT(*,.AREAUNIT.,$,.SQUARE_METRE.)");
    let vol_unit = w.emit("IFCSIUNIT(*,.VOLUMEUNIT.,$,.CUBIC_METRE.)");
    let ang_unit = w.emit("IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.)");
    let units_id = w.emit(&format!(
        "IFCUNITASSIGNMENT((#{len_unit},#{area_unit},#{vol_unit},#{ang_unit}))"
    ));

    let origin_id = w.emit("IFCCARTESIANPOINT((0.,0.,0.))");
    let z_dir_id = w.emit("IFCDIRECTION((0.,0.,1.))");
    let x_dir_id = w.emit("IFCDIRECTION((1.,0.,0.))");
    let world_ax_id = w.emit(&format!(
        "IFCAXIS2PLACEMENT3D(#{origin_id},#{z_dir_id},#{x_dir_id})"
    ));
    let context_id = w.emit(&format!(
        "IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#{world_ax_id},$)"
    ));
    let body_subcontext_id = w.emit(&format!(
        "IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{context_id},$,.MODEL_VIEW.,$)"
    ));
    let world_placement_id = w.emit(&format!("IFCLOCALPLACEMENT($,#{world_ax_id})"));

    let proj_guid = escape_step_string(&encode_ifc_guid_from_key(&format!("project:{}", site.id)));
    let site_name_esc = escape_step_string(&site.name);
    let project_id = w.emit(&format!(
        "IFCPROJECT({proj_guid},#{owner_id},{site_name_esc},$,$,{site_name_esc},$,(#{context_id}),#{units_id})"
    ));

    let site_guid = escape_step_string(&entity_ifc_guid(site_ent));
    let site_step_id = w.emit(&format!(
        "IFCSITE({site_guid},#{owner_id},{site_name_esc},$,$,#{world_placement_id},$,$,.ELEMENT.,$,$,$,$,$)"
    ));
    let proj_agg_guid = escape_step_string(&encode_ifc_guid_from_key(&format!(
        "relagg:proj:{}",
        site.id
    )));
    w.emit(&format!(
        "IFCRELAGGREGATES({proj_agg_guid},#{owner_id},$,$,#{project_id},(#{site_step_id}))"
    ));

    // Buildings -> Storeys -> Spaces
    let mut building_step_ids: Vec<usize> = Vec::new();
    let mut bimbo_to_step: BTreeMap<EntityId, usize> = BTreeMap::new();
    bimbo_to_step.insert(site.id.clone(), site_step_id);

    let mut storey_step_ids_by_bimbo: BTreeMap<EntityId, usize> = BTreeMap::new();
    let mut building_step_ids_by_bimbo: BTreeMap<EntityId, usize> = BTreeMap::new();

    for bldg_ent in index.entities_of_type(EntityType::Building) {
        let Entity::Building(bldg) = bldg_ent else {
            continue;
        };
        let bguid = escape_step_string(&entity_ifc_guid(bldg_ent));
        let bname = escape_step_string(&bldg.name);
        let b_step = w.emit(&format!(
            "IFCBUILDING({bguid},#{owner_id},{bname},$,$,#{world_placement_id},$,{bname},.ELEMENT.,$,$,$)"
        ));
        building_step_ids.push(b_step);
        bimbo_to_step.insert(bldg.id.clone(), b_step);
        building_step_ids_by_bimbo.insert(bldg.id.clone(), b_step);

        // Collect storeys under this Building (both direct and via Sections)
        let mut storeys: Vec<&bimbo_schema::StoreyEntity> = Vec::new();
        for child in index.children_of(&bldg.id) {
            match child {
                Entity::Storey(st) => storeys.push(st),
                Entity::Section(sec) => {
                    for sec_child in index.children_of(&sec.id) {
                        if let Entity::Storey(st) = sec_child {
                            storeys.push(st);
                        }
                    }
                }
                _ => {}
            }
        }
        storeys.sort_by(|a, b| {
            a.elevation
                .total_cmp(&b.elevation)
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut bldg_storey_steps = Vec::with_capacity(storeys.len());
        for st in storeys {
            let st_ent = index.get(&st.id);
            let st_guid = st_ent
                .map(|e| escape_step_string(&entity_ifc_guid(e)))
                .unwrap_or_else(|| escape_step_string(&encode_ifc_guid_from_key(&st.id)));
            let st_name = escape_step_string(&st.name);
            let st_elev = fmt_real(st.elevation);
            let st_step = w.emit(&format!(
                "IFCBUILDINGSTOREY({st_guid},#{owner_id},{st_name},$,$,#{world_placement_id},$,{st_name},.ELEMENT.,{st_elev})"
            ));
            bldg_storey_steps.push(st_step);
            bimbo_to_step.insert(st.id.clone(), st_step);
            storey_step_ids_by_bimbo.insert(st.id.clone(), st_step);

            // Spaces directly under this storey
            let mut space_steps = Vec::new();
            for st_child in index.children_of(&st.id) {
                if let Entity::Space(sp) = st_child {
                    let sp_guid = escape_step_string(&entity_ifc_guid(st_child));
                    let sp_name = escape_step_string(&sp.name);
                    let shape_id = meshes_by_entity
                        .get(sp.id.as_str())
                        .and_then(|ms| build_tessellation_shape(&mut w, body_subcontext_id, ms));
                    let shape_ref = shape_id.map_or_else(|| "$".to_owned(), |id| format!("#{id}"));
                    let sp_step = w.emit(&format!(
                        "IFCSPACE({sp_guid},#{owner_id},{sp_name},$,$,#{world_placement_id},{shape_ref},{sp_name},.ELEMENT.,.INTERNAL.,$)"
                    ));
                    space_steps.push(sp_step);
                    bimbo_to_step.insert(sp.id.clone(), sp_step);
                }
            }
            if !space_steps.is_empty() {
                let rel_guid = escape_step_string(&encode_ifc_guid_from_key(&format!(
                    "relagg:spaces:{}",
                    st.id
                )));
                let refs = StepWriter::emit_refs(&space_steps);
                w.emit(&format!(
                    "IFCRELAGGREGATES({rel_guid},#{owner_id},$,$,#{st_step},{refs})"
                ));
            }
        }

        if !bldg_storey_steps.is_empty() {
            let rel_guid = escape_step_string(&encode_ifc_guid_from_key(&format!(
                "relagg:storeys:{}",
                bldg.id
            )));
            let refs = StepWriter::emit_refs(&bldg_storey_steps);
            w.emit(&format!(
                "IFCRELAGGREGATES({rel_guid},#{owner_id},$,$,#{b_step},{refs})"
            ));
        }
    }

    if !building_step_ids.is_empty() {
        let rel_guid = escape_step_string(&encode_ifc_guid_from_key(&format!(
            "relagg:bldgs:{}",
            site.id
        )));
        let refs = StepWriter::emit_refs(&building_step_ids);
        w.emit(&format!(
            "IFCRELAGGREGATES({rel_guid},#{owner_id},$,$,#{site_step_id},{refs})"
        ));
    }

    // Physical entities & spatial containment map (container_step_id -> Vec<elem_step_id>)
    let mut containment: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (eid, ent_arc) in &model.entities {
        let ent = ent_arc.as_ref();
        if !is_physical_export_entity(ent) {
            continue;
        }
        // An IfcOpeningElement has exactly one host and cannot also be
        // contained in a storey. Emit these after the host IDs are known.
        if matches!(ent, Entity::Shaft(_))
            || matches!(ent,Entity::Opening(op) if op.kind==OpeningKind::Void)
        {
            continue;
        }
        let shape_id = meshes_by_entity
            .get(eid.as_str())
            .and_then(|ms| build_tessellation_shape(&mut w, body_subcontext_id, ms));
        let elem_step =
            emit_physical_element(&mut w, &index, ent, owner_id, world_placement_id, shape_id);
        bimbo_to_step.insert(eid.clone(), elem_step);

        let container_step = index
            .storey_of(eid)
            .and_then(|sid| storey_step_ids_by_bimbo.get(sid).copied())
            .or_else(|| {
                index
                    .building_of(eid)
                    .and_then(|bid| building_step_ids_by_bimbo.get(bid).copied())
            })
            .unwrap_or(site_step_id);
        containment
            .entry(container_step)
            .or_default()
            .push(elem_step);
    }

    let mut cuts = Vec::new();
    for entity in index.entities_of_type(EntityType::Opening) {
        if let Entity::Opening(op) = entity {
            if let Some(host) = op
                .parent
                .as_deref()
                .filter(|_| op.kind == OpeningKind::Void)
            {
                cuts.push((op.id.as_str(), host));
            }
        }
    }
    let tolerance = crate::RenderPlanOptions::default().max_chord_err;
    for entity in index.entities_of_type(EntityType::Slab) {
        let Entity::Slab(slab) = entity else { continue };
        let cutters = index.shaft_cutters_with_ids(slab, None, tolerance);
        if cutters.is_empty() {
            continue;
        }
        let base = slab.geometry.to_polygon(tolerance);
        for (shaft, footprint) in cutters {
            let remaining: f64 = crate::poly2d::subtract_polygons(&base, &[footprint])
                .triangles
                .iter()
                .map(|t| bimbo_schema::ring_signed_area(t).abs())
                .sum();
            if bimbo_schema::polygon_area(&base) - remaining > bimbo_schema::EPS {
                cuts.push((shaft, slab.id.as_str()));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (id, host) in cuts {
        let (Some(entity), Some(host_step)) = (index.get(id), bimbo_to_step.get(host)) else {
            continue;
        };
        let key = format!("void:{id}:{host}");
        // A shaft crossing several floors produces one opening per floor.
        let guid = if seen.insert(id) {
            entity_ifc_guid(entity)
        } else {
            encode_ifc_guid_from_key(&key)
        };
        let name = escape_step_string(entity.name());
        let tag = escape_step_string(id);
        let kind = escape_step_string(&format!("{:?}", entity.entity_type()));
        let cut=w.emit(&format!("IFCOPENINGELEMENT('{guid}',#{owner_id},{name},$,{kind},#{world_placement_id},$,{tag},.OPENING.)"));
        let relation = encode_ifc_guid_from_key(&format!("rel:{key}"));
        w.emit(&format!(
            "IFCRELVOIDSELEMENT('{relation}',#{owner_id},$,$,#{host_step},#{cut})"
        ));
    }
    for (container_step, elem_steps) in containment {
        if elem_steps.is_empty() {
            continue;
        }
        let rel_guid = escape_step_string(&encode_ifc_guid_from_key(&format!(
            "relcont:{container_step}"
        )));
        let refs = StepWriter::emit_refs(&elem_steps);
        w.emit(&format!(
            "IFCRELCONTAINEDINSPATIALSTRUCTURE({rel_guid},#{owner_id},$,$,{refs},#{container_step})"
        ));
    }

    // MEP Systems -> IFCDISTRIBUTIONSYSTEM + IFCRELASSIGNSTOGROUP
    for sys_ent in index.entities_of_type(EntityType::MepSystem) {
        let Entity::MepSystem(sys) = sys_ent else {
            continue;
        };
        let sys_guid = escape_step_string(&entity_ifc_guid(sys_ent));
        let sys_name = escape_step_string(&sys.name);
        let dom_label = escape_step_string(&format!("{:?}", sys.domain));
        let sys_step = w.emit(&format!(
            "IFCDISTRIBUTIONSYSTEM({sys_guid},#{owner_id},{sys_name},$,{dom_label},{sys_name},.NOTDEFINED.)"
        ));

        let mut member_steps: BTreeSet<usize> = BTreeSet::new();
        if let Some(ref src_id) = sys.source_instance_id {
            if let Some(&sid) = bimbo_to_step.get(src_id) {
                member_steps.insert(sid);
            }
        }
        for node in index.nodes_of_system(&sys.id) {
            if let Some(&sid) = bimbo_to_step.get(node.id()) {
                member_steps.insert(sid);
            }
            if let Entity::MepNode(mn) = node {
                if let Some(ref port_ref) = mn.port_ref {
                    if let Some(&sid) = bimbo_to_step.get(&port_ref.instance_id) {
                        member_steps.insert(sid);
                    }
                }
                if let Some(ref fit_id) = mn.fitting_instance_id {
                    if let Some(&sid) = bimbo_to_step.get(fit_id) {
                        member_steps.insert(sid);
                    }
                }
            }
        }
        let mut seg_ids: BTreeSet<&str> = BTreeSet::new();
        for seg in index.segments_of_system(&sys.id) {
            seg_ids.insert(seg.id());
            if let Some(&sid) = bimbo_to_step.get(seg.id()) {
                member_steps.insert(sid);
            }
        }
        for fi_ent in index.entities_of_type(EntityType::FamilyInstance) {
            if let Entity::FamilyInstance(fi) = fi_ent {
                if let HostPlacement::Inline { segment_id, .. } = &fi.placement {
                    if seg_ids.contains(segment_id.as_str()) {
                        if let Some(&sid) = bimbo_to_step.get(&fi.id) {
                            member_steps.insert(sid);
                        }
                    }
                }
            }
        }

        if !member_steps.is_empty() {
            let member_vec: Vec<usize> = member_steps.into_iter().collect();
            let rel_guid =
                escape_step_string(&encode_ifc_guid_from_key(&format!("relgrp:{}", sys.id)));
            let refs = StepWriter::emit_refs(&member_vec);
            w.emit(&format!(
                "IFCRELASSIGNSTOGROUP({rel_guid},#{owner_id},$,$,{refs},$,#{sys_step})"
            ));
        }
    }

    let file_name = escape_step_string(&format!("{}.ifc", site.name));
    let mut out = String::with_capacity(w.lines.len() * 72 + 512);
    out.push_str("ISO-10303-21;\nHEADER;\n");
    out.push_str("FILE_DESCRIPTION(('ViewDefinition [ReferenceView_V1.2]'),'2;1');\n");
    let _ = writeln!(
        out,
        "FILE_NAME({file_name},'1970-01-01T00:00:00',('BIMbo'),('BIMbo Core'),'bimbo-render-plan','bimbo-core','');"
    );
    out.push_str("FILE_SCHEMA(('IFC4X3_ADD2'));\nENDSEC;\nDATA;\n");
    for line in w.lines {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use bimbo_schema::{
        quat_identity, AssemblyTypeEntity, AssemblyUsage, BimboModel, BuildingEntity, BuildingKind,
        ColumnEntity, ComponentCategory, ConnectorDef, Entity, EntityMeta, ExternalRef,
        FamilyInstanceEntity, FamilyTypeEntity, FlowDirection, HostPlacement, HostingMode,
        JoinPolicy, LayerRole, MaterialCategory, MaterialEntity, MaterialLayer, MepDomain,
        MepNodeEntity, MepNodeKind, MepSegmentEntity, MepSegmentKind, MepSystemEntity, Placement2,
        Placement3, Point2, Polygon2, Profile2, ProfileTypeEntity, ProfileUsage, Region2,
        ShapeAsset, SolidPrim, SpaceEntity, SpaceFunction, StoreyEntity, StoreyKind, VerticalSpan,
        WallAlignment, WallEntity,
    };

    use crate::{build_render_plan, RenderPlanOptions};

    use super::*;

    fn add(model: &mut BimboModel, ent: Entity) {
        model.entities.insert(ent.id().to_owned(), Arc::new(ent));
    }

    #[test]
    fn ifc43_export_emits_valid_step_hierarchy_classes_guids_and_polygonal_facesets() {
        let mut model = BimboModel::empty_site("site:main", "Тест Сайт 'Demo'");
        add(
            &mut model,
            Entity::Material(MaterialEntity {
                id: "mat:conc".into(),
                name: "Concrete".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#BFBFBF".into(),
                opacity: 1.0,
                density_kg_m3: Some(2400.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );
        add(
            &mut model,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "wt:200".into(),
                name: "Wall 200".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:conc".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );
        add(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "pt:col".into(),
                name: "Col 300x300".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::Rect {
                    width: 0.3,
                    height: 0.3,
                },
                material_id: "mat:conc".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "pt:pipe".into(),
                name: "Pipe DN100".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Pipe,
                profile: Profile2::Circle { radius: 0.05 },
                material_id: "mat:conc".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:pump".into(),
                name: "Pump".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::HvacEquipment,
                hosting: HostingMode::Free,
                ifc_class_hint: Some("IfcPump".into()),
                shape: ShapeAsset::Primitives {
                    items: vec![SolidPrim::Box {
                        min: [-0.2, -0.2, 0.0],
                        max: [0.2, 0.2, 0.6],
                        material_id: None,
                    }],
                },
                connectors: vec![ConnectorDef {
                    id: "inlet".into(),
                    domain: MepDomain::ColdWater,
                    position: [0.0, 0.0, 0.3],
                    direction: [1.0, 0.0, 0.0],
                    flow: FlowDirection::In,
                    profile: Profile2::Circle { radius: 0.05 },
                    rated_specs: None,
                }],
                allow_scale_override: false,
            }),
        );

        add(
            &mut model,
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "Building A".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
        );
        add(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "Level 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
        );
        add(
            &mut model,
            Entity::Space(SpaceEntity {
                id: "sp:1".into(),
                name: "Room 101".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Living,
                geometry: Region2::Polygon(Polygon2 {
                    outer: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
                    holes: vec![],
                }),
                height: 3.0,
                base_offset: 0.0,
                number: Some("101".into()),
                unheated: false,
            }),
        );
        let explicit_guid = "1AbCdEfGhIjKlMnOpQrStU";
        add(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South Wall".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta {
                    external_ref: Some(ExternalRef {
                        ifc_guid: Some(explicit_guid.into()),
                        source_system: None,
                        source_id: None,
                    }),
                    ..EntityMeta::default()
                },
                type_id: "wt:200".into(),
                curve: bimbo_schema::Curve2::Line {
                    start: [0.0, 0.0],
                    end: [4.0, 0.0],
                },
                alignment: WallAlignment::Center,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add(
            &mut model,
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "C1".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "pt:col".into(),
                base: [0.0, 0.0],
                top_delta: None,
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
        );
        add(
            &mut model,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "pump:1".into(),
                name: "Pump P1".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "ft:pump".into(),
                placement: HostPlacement::Free {
                    placement: Placement3 {
                        position: [2.0, 2.0, 0.0],
                        rotation: quat_identity(),
                    },
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );
        add(
            &mut model,
            Entity::MepSystem(MepSystemEntity {
                id: "sys:cw".into(),
                name: "Cold Water".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                domain: MepDomain::ColdWater,
                color: "#0077CC".into(),
                source_instance_id: Some("pump:1".into()),
                specs: None,
            }),
        );
        add(
            &mut model,
            Entity::MepNode(MepNodeEntity {
                id: "mn:1".into(),
                name: "Node 1".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepNodeKind::Port,
                position: [1.0, 1.0, 2.5],
                storey_id: Some("st:1".into()),
                port_ref: Some(bimbo_schema::PortRef {
                    instance_id: "pump:1".into(),
                    connector_id: "inlet".into(),
                }),
                fitting_instance_id: None,
            }),
        );
        add(
            &mut model,
            Entity::MepNode(MepNodeEntity {
                id: "mn:2".into(),
                name: "Node 2".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepNodeKind::FreeEnd,
                position: [3.5, 1.0, 2.5],
                storey_id: Some("st:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            }),
        );
        add(
            &mut model,
            Entity::MepSegment(MepSegmentEntity {
                id: "mseg:1".into(),
                name: "CW-1".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                type_id: "pt:pipe".into(),
                kind: MepSegmentKind::Pipe,
                start_node_id: "mn:1".into(),
                end_node_id: "mn:2".into(),
                mid_point: None,
                roll_rad: 0.0,
                insulation_thickness: None,
                hosted_in_carrier_id: None,
            }),
        );
        let _: Point2 = [0.0, 0.0];

        let plan = build_render_plan(
            &model,
            &RenderPlanOptions {
                include_spaces: true,
                ..RenderPlanOptions::default()
            },
        );
        let step1 = export_model_to_ifc43(&model, &plan).unwrap();
        let step2 = export_model_to_ifc43(&model, &plan).unwrap();

        // Deterministic export
        assert_eq!(step1, step2);
        assert!(step1.starts_with("ISO-10303-21;\nHEADER;"));
        assert!(step1.contains("FILE_SCHEMA(('IFC4X3_ADD2'));"));
        assert!(step1.ends_with("ENDSEC;\nEND-ISO-10303-21;\n"));

        // Non-ASCII & single-quote escaping
        assert!(step1.contains("\\X2\\"));
        assert!(step1.contains("''Demo''"));

        // Spatial hierarchy & IFC classes
        assert!(step1.contains("IFCPROJECT("));
        assert!(step1.contains("IFCSITE("));
        assert!(step1.contains("IFCBUILDING("));
        assert!(step1.contains("IFCBUILDINGSTOREY("));
        assert!(step1.contains("IFCSPACE("));
        assert!(step1.contains("IFCRELAGGREGATES("));
        assert!(step1.contains("IFCRELCONTAINEDINSPATIALSTRUCTURE("));
        assert!(step1.contains("IFCWALL("));
        assert!(step1.contains(explicit_guid));
        assert!(step1.contains("IFCCOLUMN("));
        assert!(step1.contains("IFCPUMP("));
        assert!(step1.contains("IFCPIPESEGMENT("));
        assert!(step1.contains("IFCDISTRIBUTIONSYSTEM("));
        assert!(step1.contains("IFCRELASSIGNSTOGROUP("));
        assert!(step1.contains("IFCPOLYGONALFACESET("));
        assert!(step1.contains("IFCCARTESIANPOINTLIST3D("));
        assert!(step1.contains("IFCINDEXEDPOLYGONALFACE("));
    }
}
