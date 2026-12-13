use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use std::f64::consts::PI;

use bimbo_schema::{
    polygon_area, Aabb3, BimboModel, Curve3, Entity, EntityId, EntityType, HostPlacement, MassForm,
    MassOperation, MassUsage, MepDomain, ModelIndex, ModelLinkEntity, Point2, RebarSpec, SlabKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const DEFAULT_QUERY_LIMIT: usize = 100;
pub const MAX_QUERY_LIMIT: usize = 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreyOverview {
    pub id: EntityId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_id: Option<EntityId>,
    pub elevation: f64,
    pub height: f64,
    pub counts_by_type: BTreeMap<EntityType, usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionOverview {
    pub id: EntityId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_code: Option<String>,
    pub storeys: Vec<StoreyOverview>,
    pub grid_axis_count: usize,
    pub zone_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildingOverview {
    pub id: EntityId,
    pub name: String,
    pub sections: Vec<SectionOverview>,
    pub storeys: Vec<StoreyOverview>,
    pub grid_axis_count: usize,
    pub zone_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSummaryView {
    pub doc_id: String,
    pub name: String,
    pub revision: u64,
    pub counts_by_type: BTreeMap<EntityType, usize>,
    pub section_count: usize,
    pub zone_count: usize,
    pub buildings: Vec<BuildingOverview>,
    pub world_aabb: Option<Aabb3>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityQuery {
    #[serde(default)]
    pub types: Option<Vec<EntityType>>,
    #[serde(default)]
    pub parent_id: Option<EntityId>,
    #[serde(default)]
    pub section_id: Option<EntityId>,
    #[serde(default)]
    pub storey_id: Option<EntityId>,
    #[serde(default)]
    pub building_id: Option<EntityId>,
    #[serde(default)]
    pub zone_id: Option<EntityId>,
    #[serde(default)]
    pub system_id: Option<EntityId>,
    #[serde(default)]
    pub domain: Option<MepDomain>,
    #[serde(default)]
    pub as_of_phase_id: Option<EntityId>,
    #[serde(default)]
    pub type_id: Option<EntityId>,
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub structural_only: Option<bool>,
    #[serde(default)]
    pub name_contains: Option<String>,
    #[serde(default)]
    pub bbox: Option<Aabb3>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub compact: bool,
}

pub type QueryFilter = EntityQuery;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub revision: u64,
    pub total: usize,
    pub items: Vec<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectOptions {
    #[serde(default = "default_true")]
    pub include_parent: bool,
    #[serde(default = "default_true")]
    pub include_children: bool,
    #[serde(default = "default_true")]
    pub include_type: bool,
    #[serde(default)]
    pub include_instances: bool,
}

fn default_true() -> bool {
    true
}

impl Default for InspectOptions {
    fn default() -> Self {
        Self {
            include_parent: true,
            include_children: true,
            include_type: true,
            include_instances: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectResult {
    pub revision: u64,
    pub entity: Arc<Entity>,
    pub aabb: Option<Aabb3>,
    pub parent: Option<Arc<Entity>>,
    pub children: Vec<Arc<Entity>>,
    pub type_entity: Option<Arc<Entity>>,
    pub instance_ids: Vec<EntityId>,
}

fn build_storey_overview(
    index: &ModelIndex<'_>,
    storey: &bimbo_schema::StoreyEntity,
    section_id: Option<EntityId>,
) -> StoreyOverview {
    let mut storey_counts = BTreeMap::new();
    for sub_id in index.subtree_ids(&storey.id) {
        if sub_id == storey.id {
            continue;
        }
        if let Some(sub) = index.get(&sub_id) {
            *storey_counts.entry(sub.entity_type()).or_insert(0) += 1;
        }
    }
    StoreyOverview {
        id: storey.id.clone(),
        name: storey.name.clone(),
        section_id,
        elevation: storey.elevation,
        height: storey.height,
        counts_by_type: storey_counts,
    }
}

pub fn build_summary_view(doc_id: &str, model: &BimboModel) -> DocumentSummaryView {
    let index = ModelIndex::build(model);
    let mut counts_by_type = BTreeMap::new();
    for entity in model.entities.values() {
        *counts_by_type.entry(entity.entity_type()).or_insert(0) += 1;
    }

    let mut buildings = Vec::new();
    for bldg_entity in index.entities_of_type(EntityType::Building) {
        let Entity::Building(bldg) = bldg_entity else {
            continue;
        };
        let mut grid_axis_count = 0;
        let mut zone_count = 0;
        let mut storeys = Vec::new();
        let mut sections = Vec::new();

        for child in index.children_of(&bldg.id) {
            match child {
                Entity::GridAxis(_) => grid_axis_count += 1,
                Entity::Zone(_) => zone_count += 1,
                Entity::Storey(storey) => {
                    storeys.push(build_storey_overview(&index, storey, None));
                }
                Entity::Section(sec) => {
                    let mut sec_grid = 0;
                    let mut sec_zone = 0;
                    let mut sec_storeys = Vec::new();
                    for sec_child in index.children_of(&sec.id) {
                        match sec_child {
                            Entity::GridAxis(_) => {
                                sec_grid += 1;
                                grid_axis_count += 1;
                            }
                            Entity::Zone(_) => {
                                sec_zone += 1;
                                zone_count += 1;
                            }
                            Entity::Storey(storey) => {
                                let ov =
                                    build_storey_overview(&index, storey, Some(sec.id.clone()));
                                sec_storeys.push(ov.clone());
                                storeys.push(ov);
                            }
                            _ => {}
                        }
                    }
                    sec_storeys.sort_by(|a, b| {
                        a.elevation
                            .total_cmp(&b.elevation)
                            .then_with(|| a.id.cmp(&b.id))
                    });
                    sections.push(SectionOverview {
                        id: sec.id.clone(),
                        name: sec.name.clone(),
                        section_code: sec.section_code.clone(),
                        storeys: sec_storeys,
                        grid_axis_count: sec_grid,
                        zone_count: sec_zone,
                    });
                }
                _ => {}
            }
        }
        sections.sort_by(|a, b| a.id.cmp(&b.id));
        storeys.sort_by(|a, b| {
            a.elevation
                .total_cmp(&b.elevation)
                .then_with(|| a.id.cmp(&b.id))
        });
        buildings.push(BuildingOverview {
            id: bldg.id.clone(),
            name: bldg.name.clone(),
            sections,
            storeys,
            grid_axis_count,
            zone_count,
        });
    }

    let section_count = counts_by_type
        .get(&EntityType::Section)
        .copied()
        .unwrap_or(0);
    let zone_count = counts_by_type.get(&EntityType::Zone).copied().unwrap_or(0);
    let root_name = model
        .root_site()
        .map(|s| s.name.clone())
        .unwrap_or_else(|| doc_id.to_owned());
    let world_aabb = model
        .roots
        .first()
        .and_then(|root_id| index.world_aabb(root_id));

    DocumentSummaryView {
        doc_id: doc_id.to_owned(),
        name: root_name,
        revision: model.revision,
        counts_by_type,
        section_count,
        zone_count,
        buildings,
        world_aabb,
    }
}

pub fn run_query(model: &BimboModel, q: &EntityQuery) -> QueryResult {
    let index = ModelIndex::build(model);
    let name_needle = q.name_contains.as_deref().map(str::to_lowercase);

    let mut matched: Vec<(&Entity, Option<Aabb3>)> = Vec::new();
    for entity_arc in model.entities.values() {
        let entity = entity_arc.as_ref();

        if let Some(types) = &q.types {
            if !types.contains(&entity.entity_type()) {
                continue;
            }
        }

        if let Some(pid) = &q.parent_id {
            if entity.parent() != Some(pid.as_str()) {
                continue;
            }
        }

        if let Some(sec_id) = &q.section_id {
            if entity.id() == sec_id.as_str() {
                continue;
            }
            if index.section_of(entity.id()) != Some(sec_id.as_str()) {
                continue;
            }
        }

        if let Some(sid) = &q.storey_id {
            if entity.id() == sid.as_str() {
                continue;
            }
            if index.storey_of(entity.id()) != Some(sid.as_str()) {
                continue;
            }
        }

        if let Some(bid) = &q.building_id {
            if entity.id() == bid.as_str() {
                continue;
            }
            if index.building_of(entity.id()) != Some(bid.as_str()) {
                continue;
            }
        }

        if let Some(zid) = &q.zone_id {
            let in_zone = index
                .zones_of_space(entity.id())
                .iter()
                .any(|z| z.id() == zid.as_str());
            if !in_zone {
                continue;
            }
        }

        if let Some(sys_id) = &q.system_id {
            if entity.id() == sys_id.as_str() || !entity_in_mep_system(&index, entity, sys_id) {
                continue;
            }
        }

        if let Some(dom) = q.domain {
            if !entity_matches_domain(&index, entity, dom) {
                continue;
            }
        }

        if let Some(phase_id) = &q.as_of_phase_id {
            if !index.entity_visible_in_phase(entity, phase_id) {
                continue;
            }
        }

        if let Some(tid) = &q.type_id {
            if entity.type_id() != Some(tid.as_str()) {
                continue;
            }
        }

        if let Some(mark) = &q.mark {
            if entity.meta().mark.as_deref() != Some(mark.as_str()) {
                continue;
            }
        }

        if q.structural_only == Some(true) && !entity.is_structural() {
            continue;
        }

        if let Some(needle) = &name_needle {
            if !entity.name().to_lowercase().contains(needle) {
                continue;
            }
        }

        let aabb = if q.bbox.is_some() || q.compact {
            index.world_aabb(entity.id())
        } else {
            None
        };

        if let Some(filter_box) = &q.bbox {
            match aabb {
                Some(entity_box) if entity_box.intersects(filter_box) => {}
                _ => continue,
            }
        }

        matched.push((entity, aabb));
    }

    let total = matched.len();
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(DEFAULT_QUERY_LIMIT).min(MAX_QUERY_LIMIT);

    let items = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(entity, aabb)| {
            if q.compact {
                let mut map = serde_json::Map::new();
                map.insert("id".into(), json!(entity.id()));
                map.insert("type".into(), json!(entity.entity_type()));
                map.insert("name".into(), json!(entity.name()));
                map.insert("parent".into(), json!(entity.parent()));
                if let Some(mark) = &entity.meta().mark {
                    map.insert("mark".into(), json!(mark));
                }
                if let Some(tid) = entity.type_id() {
                    map.insert("typeId".into(), json!(tid));
                }
                if let Some(b) = aabb {
                    map.insert("aabb".into(), json!(b));
                }
                Value::Object(map)
            } else {
                serde_json::to_value(entity).unwrap_or(Value::Null)
            }
        })
        .collect();

    QueryResult {
        revision: model.revision,
        total,
        items,
    }
}

pub fn run_inspect(
    model: &BimboModel,
    entity_id: &str,
    opts: &InspectOptions,
) -> Option<InspectResult> {
    let entity_arc = Arc::clone(model.entities.get(entity_id)?);
    let index = ModelIndex::build(model);
    let aabb = index.world_aabb(entity_id);

    let parent = if opts.include_parent {
        entity_arc
            .parent()
            .and_then(|pid| model.entities.get(pid))
            .map(Arc::clone)
    } else {
        None
    };

    let children = if opts.include_children {
        index
            .children_of(entity_id)
            .iter()
            .filter_map(|child| model.entities.get(child.id()).map(Arc::clone))
            .collect()
    } else {
        Vec::new()
    };

    let type_entity = if opts.include_type {
        entity_arc
            .type_id()
            .and_then(|tid| model.entities.get(tid))
            .map(Arc::clone)
    } else {
        None
    };

    let instance_ids = if opts.include_instances {
        match entity_arc.entity_type() {
            EntityType::AssemblyType
            | EntityType::ProfileType
            | EntityType::OpeningType
            | EntityType::CurtainWallType
            | EntityType::StairType
            | EntityType::FamilyType => index
                .instances_of_type_id(entity_id)
                .iter()
                .map(|e| e.id().to_owned())
                .collect(),
            EntityType::Material => index
                .types_using_material(entity_id)
                .iter()
                .map(|e| e.id().to_owned())
                .collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };

    Some(InspectResult {
        revision: model.revision,
        entity: entity_arc,
        aabb,
        parent,
        children,
        type_entity,
        instance_ids,
    })
}

/// Computes additional entity IDs (beyond `touched_ids`) whose geometry or derived projection
/// depends on the touched entities (e.g. `ToStorey` spans bound to a touched `Storey`, `Slab`s
/// intersected by a touched `Shaft`, hosted openings/railings, or instances of touched catalog types).
pub fn dependent_entity_ids<I, S>(model: &BimboModel, touched_ids: I) -> BTreeSet<EntityId>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let index = ModelIndex::build(model);
    let mut touched_set: BTreeSet<String> = BTreeSet::new();
    for id in touched_ids {
        touched_set.insert(id.as_ref().to_owned());
    }

    let mut out: BTreeSet<EntityId> = BTreeSet::new();
    let mut queue: Vec<String> = touched_set.iter().cloned().collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();

    while let Some(id) = queue.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }

        // Entities with VerticalSpan::ToStorey bound to `id`
        for bound in index.spans_bound_to(&id) {
            let bid = bound.id().to_owned();
            if out.insert(bid.clone()) {
                queue.push(bid);
            }
        }

        // Child openings, hosted railings, and hosted FamilyInstances
        for opening in index.openings_of(&id) {
            out.insert(opening.id().to_owned());
        }
        for railing in index.railings_hosted_on(&id) {
            out.insert(railing.id().to_owned());
        }
        for hosted in index.instances_hosted_on(&id) {
            let hid = hosted.id().to_owned();
            if out.insert(hid.clone()) {
                queue.push(hid);
            }
        }
        for seg in index.incident_segments(&id) {
            let sid = seg.id().to_owned();
            if out.insert(sid.clone()) {
                queue.push(sid);
            }
        }
        for node in index.nodes_connected_to_instance(&id) {
            let nid = node.id().to_owned();
            if out.insert(nid.clone()) {
                queue.push(nid);
            }
        }
        for cable in index.cables_in_carrier(&id) {
            let cid = cable.id().to_owned();
            if out.insert(cid.clone()) {
                queue.push(cid);
            }
        }
        for grp in index.groups_containing(&id) {
            out.insert(grp.id().to_owned());
        }
        for cov in index.coverings_hosted_on(&id) {
            let cid = cov.id().to_owned();
            if out.insert(cid.clone()) {
                queue.push(cid);
            }
        }

        // Instances referencing catalog type `id`, and types using material `id`
        for inst in index.instances_of_type_id(&id) {
            let iid = inst.id().to_owned();
            if out.insert(iid.clone()) {
                queue.push(iid);
            }
        }
        for ty in index.types_using_material(&id) {
            let tid = ty.id().to_owned();
            if out.insert(tid.clone()) {
                queue.push(tid);
            }
        }

        let Some(entity) = index.get(&id) else {
            continue;
        };

        match entity {
            Entity::Storey(_) => {
                for sub_id in index.subtree_ids(&id) {
                    if sub_id != id && out.insert(sub_id.clone()) {
                        queue.push(sub_id);
                    }
                }
                for entity in index.entities_of_type(EntityType::Shaft) {
                    let Entity::Shaft(shaft) = entity else {
                        continue;
                    };
                    // A change to a bounding storey can change cutouts on
                    // other floors, even when the shaft itself is untouched.
                    if shaft.base_storey_id == id || shaft.top_storey_id == id {
                        out.insert(shaft.id.clone());
                        queue.push(shaft.id.clone());
                    } else if index.shaft_reaches_storey(shaft, &id) {
                        out.insert(shaft.id.clone());
                    }
                }
            }
            Entity::Section(_) | Entity::Building(_) | Entity::MepSystem(_) => {
                for sub_id in index.subtree_ids(&id) {
                    if sub_id != id && out.insert(sub_id.clone()) {
                        queue.push(sub_id);
                    }
                }
            }
            Entity::Shaft(shaft) => {
                for entity in index.entities_of_type(EntityType::Slab) {
                    if matches!(entity, Entity::Slab(slab) if index.shaft_reaches_slab(shaft, slab))
                    {
                        out.insert(entity.id().to_owned());
                    }
                }
                for roof in index.entities_of_type(EntityType::Roof) {
                    if roof
                        .parent()
                        .is_some_and(|id| index.shaft_reaches_storey(shaft, id))
                    {
                        out.insert(roof.id().to_owned());
                    }
                }
            }
            Entity::Opening(_) => {
                if let Some(host_id) = entity.parent() {
                    out.insert(host_id.to_owned());
                }
            }
            _ => {}
        }
    }

    // Node symbol size depends on incident profiles. Include both endpoints
    // without recursively invalidating the rest of the connected network.
    let endpoints: Vec<_> = out
        .iter()
        .chain(&touched_set)
        .filter_map(|id| {
            if let Some(Entity::MepSegment(seg)) = index.get(id) {
                Some([seg.start_node_id.clone(), seg.end_node_id.clone()])
            } else {
                None
            }
        })
        .flatten()
        .collect();
    out.extend(endpoints);
    for tid in &touched_set {
        out.remove(tid);
    }
    out
}

fn entity_in_mep_system(index: &ModelIndex<'_>, entity: &Entity, sys_id: &str) -> bool {
    match entity {
        Entity::MepNode(n) => n.parent.as_deref() == Some(sys_id),
        Entity::MepSegment(s) => s.parent.as_deref() == Some(sys_id),
        Entity::FamilyInstance(fi) => {
            if let HostPlacement::Inline { segment_id, .. } = &fi.placement {
                if index.get(segment_id).and_then(Entity::parent) == Some(sys_id) {
                    return true;
                }
            }
            index
                .nodes_connected_to_instance(fi.id.as_str())
                .iter()
                .any(|n| n.parent() == Some(sys_id))
        }
        _ => false,
    }
}

fn entity_matches_domain(index: &ModelIndex<'_>, entity: &Entity, domain: MepDomain) -> bool {
    match entity {
        Entity::MepSystem(sys) => sys.domain == domain,
        Entity::MepNode(n) => n
            .parent
            .as_deref()
            .and_then(|sid| index.get(sid))
            .is_some_and(|e| matches!(e, Entity::MepSystem(sys) if sys.domain == domain)),
        Entity::MepSegment(s) => s
            .parent
            .as_deref()
            .and_then(|sid| index.get(sid))
            .is_some_and(|e| matches!(e, Entity::MepSystem(sys) if sys.domain == domain)),
        Entity::FamilyType(ft) => ft.connectors.iter().any(|c| c.domain == domain),
        Entity::FamilyInstance(fi) => {
            if matches!(index.get(&fi.type_id), Some(Entity::FamilyType(ft)) if ft.connectors.iter().any(|c| c.domain == domain))
            {
                return true;
            }
            if let HostPlacement::Inline { segment_id, .. } = &fi.placement {
                if let Some(seg) = index.get(segment_id) {
                    return entity_matches_domain(index, seg, domain);
                }
            }
            false
        }
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuantityReport {
    pub doc_id: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of_phase_id: Option<EntityId>,
    pub total_gross_floor_area_m2: f64,
    pub total_space_area_m2: f64,
    pub mass_volume_by_usage: BTreeMap<MassUsage, f64>,
    pub rebar_mass_kg: f64,
    pub entity_counts: BTreeMap<EntityType, usize>,
}

pub fn list_model_links(model: &BimboModel) -> Vec<ModelLinkEntity> {
    let mut links: Vec<ModelLinkEntity> = model
        .entities
        .values()
        .filter_map(|e| match e.as_ref() {
            Entity::ModelLink(ml) => Some(ml.clone()),
            _ => None,
        })
        .collect();
    links.sort_by(|a, b| a.id.cmp(&b.id));
    links
}

pub fn compute_quantities(
    doc_id: &str,
    model: &BimboModel,
    as_of_phase_id: Option<&str>,
) -> QuantityReport {
    const DEFAULT_REBAR_DENSITY_KG_M3: f64 = 7850.0;

    let index = ModelIndex::build(model);
    let visible = |ent: &Entity| -> bool {
        match as_of_phase_id {
            Some(pid) => index.entity_visible_in_phase(ent, pid),
            None => true,
        }
    };

    let mut entity_counts = BTreeMap::new();
    let mut total_gross_floor_area_m2 = 0.0;
    let mut total_space_area_m2 = 0.0;
    let mut mass_volume_by_usage: BTreeMap<MassUsage, f64> = BTreeMap::new();
    let mut rebar_mass_kg = 0.0;

    for ent_arc in model.entities.values() {
        let ent = ent_arc.as_ref();
        if !visible(ent) {
            continue;
        }
        *entity_counts.entry(ent.entity_type()).or_insert(0) += 1;

        match ent {
            Entity::Slab(slab) if slab.kind == SlabKind::Floor => {
                let poly = slab.geometry.to_polygon(0.02);
                let shafts = index.shaft_cutters_for_slab(slab, as_of_phase_id, 0.02);
                // Gross floor area includes explicit planar openings, while
                // built-in slab holes and through shafts are excluded.
                total_gross_floor_area_m2 += crate::area::remaining_area(&poly, &shafts);
            }
            Entity::Space(sp) => {
                let poly = sp.geometry.to_polygon(0.02);
                total_space_area_m2 += polygon_area(&poly);
            }
            Entity::Mass(mass) => {
                let raw_vol = match &mass.form {
                    MassForm::Extruded { base, height, .. } => {
                        polygon_area(&base.to_polygon(0.05)) * *height
                    }
                    MassForm::Lofted {
                        base, top, height, ..
                    } => lofted_volume_exact(&base.outer, &top.outer, *height),
                    MassForm::Freeform { shape, .. } => shape
                        .local_aabb()
                        .map(|b| {
                            (b.max[0] - b.min[0]).abs()
                                * (b.max[1] - b.min[1]).abs()
                                * (b.max[2] - b.min[2]).abs()
                        })
                        .unwrap_or(0.0),
                };
                let signed = match mass.operation {
                    MassOperation::Solid | MassOperation::Plus => raw_vol,
                    MassOperation::Minus => -raw_vol,
                };
                *mass_volume_by_usage.entry(mass.usage).or_insert(0.0) += signed;
            }
            Entity::Reinforcement(rebar) => {
                let density = match index.get(&rebar.material_id) {
                    Some(Entity::Material(mat)) => {
                        mat.density_kg_m3.unwrap_or(DEFAULT_REBAR_DENSITY_KG_M3)
                    }
                    _ => DEFAULT_REBAR_DENSITY_KG_M3,
                };
                let area_x = PI * (0.5 * rebar.diameter) * (0.5 * rebar.diameter);
                let vol_m3 = match &rebar.spec {
                    RebarSpec::BarSet {
                        path, distribution, ..
                    } => {
                        let single_len: f64 = path.iter().map(curve3_length).sum();
                        let count = distribution.as_ref().map_or(1, |d| d.count.max(1));
                        single_len * f64::from(count) * area_x
                    }
                    RebarSpec::MeshSheet {
                        geometry,
                        step_x,
                        step_y,
                        diameter_y,
                        ..
                    } => {
                        let sheet_area = polygon_area(&geometry.to_polygon(0.05));
                        let dy = diameter_y.unwrap_or(rebar.diameter);
                        let area_y = PI * (0.5 * dy) * (0.5 * dy);
                        let len_y_bars = if *step_x > 1e-6 {
                            sheet_area / *step_x
                        } else {
                            0.0
                        };
                        let len_x_bars = if *step_y > 1e-6 {
                            sheet_area / *step_y
                        } else {
                            0.0
                        };
                        len_y_bars * area_x + len_x_bars * area_y
                    }
                };
                rebar_mass_kg += vol_m3 * density;
            }
            _ => {}
        }
    }

    QuantityReport {
        doc_id: doc_id.to_owned(),
        revision: model.revision,
        as_of_phase_id: as_of_phase_id.map(str::to_owned),
        total_gross_floor_area_m2,
        total_space_area_m2,
        mass_volume_by_usage,
        rebar_mass_kg,
        entity_counts,
    }
}

fn curve3_length(curve: &Curve3) -> f64 {
    let pts = curve.sample_polyline(0.05);
    let mut sum = 0.0;
    for pair in pts.windows(2) {
        let dx = pair[1][0] - pair[0][0];
        let dy = pair[1][1] - pair[0][1];
        let dz = pair[1][2] - pair[0][2];
        sum += (dx * dx + dy * dy + dz * dz).sqrt();
    }
    sum
}

fn ring_cross_area(a: &[Point2], b: &[Point2]) -> f64 {
    if a.len() < 3 || a.len() != b.len() {
        return 0.0;
    }
    let n = a.len();
    let mut sum = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        sum += a[i][0] * b[j][1] - a[j][0] * b[i][1];
        sum += b[i][0] * a[j][1] - b[j][0] * a[i][1];
    }
    0.5 * sum.abs()
}

fn lofted_volume_exact(base: &[Point2], top: &[Point2], height: f64) -> f64 {
    let n = base.len();
    if n < 3 || n != top.len() {
        return 0.0;
    }
    let a0 = polygon_area(&bimbo_schema::Polygon2 {
        outer: base.to_vec(),
        holes: Vec::new(),
    });
    let a1 = polygon_area(&bimbo_schema::Polygon2 {
        outer: top.to_vec(),
        holes: Vec::new(),
    });
    let across = ring_cross_area(base, top);
    (height / 6.0) * (2.0 * a0 + 2.0 * a1 + across)
}
