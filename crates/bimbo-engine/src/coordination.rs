//! Linked architectural and services schedules derived from one immutable snapshot.
use std::collections::{BTreeMap, BTreeSet};

use bimbo_schema::{
    transform_point3_by_placement3, BimboModel, ComponentCategory, Entity, EntityId, EntityType,
    FlowDirection, HostPlacement, MepDomain, MepSegmentKind, MepSystemEntity, MepSystemSpecs,
    ModelIndex, Point3, SpaceFunction, ZoneKind,
};
use serde::{Deserialize, Serialize};

use crate::{clash::SystemGraph, EngineError};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoordinationReport {
    pub revision: u64,
    pub rooms: Vec<RoomScheduleRow>,
    pub systems: Vec<SystemScheduleRow>,
    pub structural_ids: Vec<EntityId>,
    #[serde(default)]
    pub equipment: Vec<EquipmentRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentRow {
    pub id: EntityId,
    pub name: String,
    pub category: ComponentCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    pub ports: Vec<EquipmentPort>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentPort {
    pub id: String,
    pub domain: MepDomain,
    pub flow: FlowDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_position: Option<Point3>,
    pub occupied: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomScheduleRow {
    #[serde(default)]
    pub bound: bool,
    pub id: EntityId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    pub storey_id: EntityId,
    pub function: SpaceFunction,
    pub area_m2: f64,
    pub height: f64,
    pub unheated: bool,
    pub zones: Vec<RoomZone>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomZone {
    pub id: EntityId,
    pub name: String,
    pub kind: ZoneKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemScheduleRow {
    pub id: EntityId,
    pub name: String,
    pub domain: MepDomain,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_instance_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specs: Option<MepSystemSpecs>,
    pub connected_components: Vec<Vec<EntityId>>,
    pub segment_ids: Vec<EntityId>,
    pub equipment_ids: Vec<EntityId>,
    pub length_m: f64,
    pub component_count: usize,
    pub open_end_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electrical_load_va: Option<f64>,
    pub runs: Vec<SystemRun>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemRun {
    pub kind: MepSegmentKind,
    pub type_id: EntityId,
    pub name: String,
    pub count: usize,
    pub length_m: f64,
}

/// Scope the schedules and their associations to a phase. A missing phase is
/// an invalid query, since an unfiltered takeoff could be misleading.
pub fn coordination_report(
    model: &BimboModel,
    phase_id: Option<&str>,
) -> Result<CoordinationReport, EngineError> {
    let index = ModelIndex::build(model);
    if let Some(id) = phase_id {
        if !matches!(index.get(id), Some(Entity::Phase(_))) {
            return Err(EngineError::InvalidArgument(format!(
                "Phase '{id}' not found"
            )));
        }
    }
    let visible =
        |entity: &Entity| phase_id.is_none_or(|id| index.entity_visible_in_phase(entity, id));
    let mut rooms = Vec::new();
    for entity in index.entities_of_type(EntityType::Space) {
        let Entity::Space(space) = entity else {
            continue;
        };
        let Some(storey_id) = &space.parent else {
            continue;
        };
        if !visible(entity) {
            continue;
        }
        let zones = index
            .zones_of_space(&space.id)
            .iter()
            .filter_map(|entity| match entity {
                Entity::Zone(zone) if visible(entity) => Some(RoomZone {
                    id: zone.id.clone(),
                    name: zone.name.clone(),
                    kind: zone.kind,
                    unit_code: zone.unit_code.clone(),
                    color: zone.color.clone(),
                }),
                _ => None,
            })
            .collect();
        rooms.push(RoomScheduleRow {
            bound: !space.boundary_walls.is_empty(),
            id: space.id.clone(),
            name: space.name.clone(),
            number: space.number.clone(),
            storey_id: storey_id.clone(),
            function: space.function,
            // Match the polygonization tolerance used in compute_quantities.
            area_m2: space.geometry.area(),
            height: space.height,
            unheated: space.unheated,
            zones,
        });
    }
    let systems: Vec<_> = index
        .entities_of_type(EntityType::MepSystem)
        .iter()
        .filter_map(|entity| match entity {
            Entity::MepSystem(system) if visible(entity) => {
                Some(system_row(&index, system, visible))
            }
            _ => None,
        })
        .collect();

    let equipment = equipment_rows(&index, &systems, visible);
    let structural_ids = model
        .entities
        .values()
        .filter(|entity| {
            (entity.is_structural() || matches!(entity.as_ref(), Entity::Reinforcement(_)))
                && visible(entity)
        })
        .map(|entity| entity.id().to_owned())
        .collect();
    Ok(CoordinationReport {
        revision: model.revision,
        rooms,
        systems,
        structural_ids,
        equipment,
    })
}

fn equipment_rows(
    index: &ModelIndex<'_>,
    systems: &[SystemScheduleRow],
    visible: impl Fn(&Entity) -> bool,
) -> Vec<EquipmentRow> {
    let visible_segments: BTreeSet<_> = systems.iter().flat_map(|s| &s.segment_ids).collect();
    let mut rows = Vec::new();
    for entity in index.entities_of_type(EntityType::FamilyInstance) {
        let Entity::FamilyInstance(instance) = entity else {
            continue;
        };
        let Some(Entity::FamilyType(family)) = index.get(&instance.type_id) else {
            continue;
        };
        if family.connectors.is_empty() || !visible(entity) {
            continue;
        }
        // Inline devices depend on a visible host, just like their geometry.
        if let HostPlacement::Inline { segment_id, .. } = &instance.placement {
            if !visible_segments.contains(segment_id) {
                continue;
            }
        }

        // Occupancy is global. Phase filters must never free a port that is
        // still referenced by a node in another phase or another system.
        let occupied: BTreeSet<_> = index
            .nodes_connected_to_instance(&instance.id)
            .iter()
            .filter_map(|node| match node {
                Entity::MepNode(n) => n.port_ref.as_ref().map(|p| &p.connector_id),
                _ => None,
            })
            .collect();
        let placement = index.world_placement_of_family_instance(&instance.id);
        let ports = family
            .connectors
            .iter()
            .map(|port| EquipmentPort {
                id: port.id.clone(),
                domain: port.domain,
                flow: port.flow,
                world_position: placement
                    .as_ref()
                    .map(|frame| {
                        transform_point3_by_placement3(
                            port.position,
                            frame,
                            instance.scale,
                            instance.mirrored,
                        )
                    })
                    .filter(|p| p.iter().all(|v| v.is_finite())),
                occupied: occupied.contains(&port.id),
            })
            .collect();
        rows.push(EquipmentRow {
            id: instance.id.clone(),
            name: instance.name.clone(),
            category: family.category,
            storey_id: index.storey_of(&instance.id).map(str::to_owned),
            ports,
        });
    }
    rows
}

fn system_row(
    index: &ModelIndex<'_>,
    system: &MepSystemEntity,
    visible: impl Fn(&Entity) -> bool,
) -> SystemScheduleRow {
    let graph = SystemGraph::build(index, system, &visible);
    let source_instance_id = system
        .source_instance_id
        .as_ref()
        .filter(|id| index.get(id).is_some_and(&visible))
        .cloned();
    let mut equipment = BTreeSet::new();
    equipment.extend(source_instance_id.iter());
    for node in graph.nodes {
        let port = node.port_ref.as_ref().map(|p| &p.instance_id);
        for id in [port, node.fitting_instance_id.as_ref()]
            .into_iter()
            .flatten()
        {
            if index.get(id).is_some_and(&visible) {
                equipment.insert(id);
            }
        }
    }
    let mut segment_ids = Vec::with_capacity(graph.segments.len());
    let mut runs = BTreeMap::new();
    for (segment, length) in graph.segments {
        segment_ids.push(segment.id.clone());
        for instance in index.instances_hosted_on(&segment.id) {
            if let Entity::FamilyInstance(inline) = instance {
                if visible(instance) {
                    equipment.insert(&inline.id);
                }
            }
        }
        let run = runs
            .entry((segment.kind, &segment.type_id))
            .or_insert_with(|| SystemRun {
                kind: segment.kind,
                type_id: segment.type_id.clone(),
                name: index
                    .get(&segment.type_id)
                    .map_or(segment.type_id.as_str(), Entity::name)
                    .to_owned(),
                count: 0,
                length_m: 0.0,
            });
        run.count += 1;
        run.length_m += length;
    }
    SystemScheduleRow {
        id: system.id.clone(),
        name: system.name.clone(),
        domain: system.domain,
        color: system.color.clone(),
        equipment_ids: equipment.into_iter().cloned().collect(),
        source_instance_id,
        specs: system.specs.clone(),
        connected_components: graph.trace.connected_components,
        segment_ids,
        length_m: graph.trace.total_length_m,
        component_count: graph.trace.component_count,
        open_end_ids: graph.open_end_ids,
        electrical_load_va: graph.trace.electrical_load_va,
        runs: runs.into_values().collect(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use std::{f64::consts::PI, sync::Arc};

    use bimbo_schema::validate_model;
    use serde_json::json;

    use super::*;
    use crate::{compute_quantities, trace_mep_system};

    fn retrofit() -> BimboModel {
        let mut model = BimboModel::empty_site("site", "Office");
        let entities: Vec<Entity> = serde_json::from_value(json!([
            {"type":"Building","id":"building","name":"Wing","parent":"site",
             "placement":{"position":[100,20,0],"rotationZ":1.5}},
            {"type":"Storey","id":"level","name":"Level 1","parent":"building","elevation":0,"height":3},
            {"type":"Phase","id":"existing","name":"Existing","parent":"site","order":1,"kind":"existing"},
            {"type":"Phase","id":"new","name":"New","parent":"site","order":2,"kind":"newConstruction"},
            {"type":"Space","id":"room","name":"Lab","parent":"level","function":"office","number":"101",
             "baseOffset":0,"height":2.7,"geometry":{"kind":"polygon",
                "outer":[[0,0],[6,0],[6,4],[0,4]],"holes":[[[1,1],[1,2],[3,2],[3,1]]]}},
            {"type":"Zone","id":"tenant","name":"Tenant A","parent":"building","kind":"tenancy",
             "phase":{"createdPhaseId":"existing","demolishedPhaseId":"new"},"spaceIds":["room"],"unitCode":"A"},
            {"type":"Zone","id":"air","name":"Cooling A","parent":"building","kind":"hvacZone",
             "phase":{"createdPhaseId":"new"},"spaceIds":["room"],"color":"#0077DD"},
            {"type":"Material","id":"copper","name":"Copper","parent":"site","category":"copper","color":"#AA6633","opacity":1},
            {"type":"ProfileType","id":"prof","name":"Wire 6","parent":"site","materialId":"copper",
             "usage":"other","profile":{"kind":"circle","radius":0.003}},
            {"type":"FamilyType","id":"rack","name":"IT rack","parent":"site","category":"telecomRack","hosting":"free",
             "shape":{"kind":"primitives","items":[{"kind":"box","min":[0,0,0],"max":[1,1,1]}]},
             "connectors":[{"id":"supply","position":[0,0,0],"domain":"power","direction":[-1,0,0],
                 "profile":{"kind":"circle","radius":0.003},
                 "ratedSpecs":{"kind":"electrical","loadVa":650,"voltageV":230,"phases":1,"poles":1,"powerFactor":0.9}}]},
            {"type":"FamilyInstance","id":"it","name":"Server rack","parent":"level","typeId":"rack",
             "phase":{"createdPhaseId":"new"},"placement":{"mode":"free","placement":{"position":[0,0,0],"rotation":[0,0,0,1]}}},
            {"type":"MepSystem","id":"data","name":"LAN","parent":"building","domain":"data","color":"#0077AA",
             "sourceInstanceId":"it","phase":{"createdPhaseId":"new"}},
            {"type":"MepSystem","id":"power","name":"Panel A","parent":"building","domain":"power","color":"#EEAA22",
             "specs":{"kind":"electrical","voltageV":230,"phases":1,"breakerAmps":10}},
            {"type":"MepNode","id":"a","name":"Rack port","parent":"power","position":[0,0,0],
             "portRef":{"instanceId":"it","connectorId":"supply"}},
            {"type":"MepNode","id":"b","name":"Cap","parent":"power","position":[2,0,0],"kind":"cap",
             "phase":{"createdPhaseId":"new"}},
            {"type":"MepNode","id":"c","name":"Spare","parent":"power","position":[5,0,0]},
            {"type":"MepSegment","id":"arc","name":"Run","parent":"power","typeId":"prof","kind":"wire",
             "startNodeId":"a","endNodeId":"b","midPoint":[1,1,0]}
        ])).unwrap();
        for entity in entities {
            model
                .entities
                .insert(entity.id().to_owned(), Arc::new(entity));
        }
        validate_model(&model).unwrap();
        model
    }

    #[test]
    fn curved_room_with_circular_void_uses_analytic_area_in_both_reports() {
        let mut model = retrofit();
        let Entity::Space(room) = Arc::make_mut(model.entities.get_mut("room").unwrap()) else {
            panic!()
        };
        let ring = |r: f64, bulge: f64| {
            let a = [1_000_000.0 - r, 2_000_000.0];
            let b = [1_000_000.0 + r, 2_000_000.0];
            vec![
                bimbo_schema::Curve2::Arc {
                    start: a,
                    end: b,
                    bulge,
                },
                bimbo_schema::Curve2::Arc {
                    start: b,
                    end: a,
                    bulge,
                },
            ]
        };
        room.geometry = bimbo_schema::Region2::Curved(bimbo_schema::CurveLoop2 {
            outer: ring(3.0, 1.0),
            holes: vec![ring(1.0, -1.0)],
        });
        validate_model(&model).unwrap();
        let report = coordination_report(&model, None).unwrap();
        assert!((report.rooms[0].area_m2 - 8.0 * PI).abs() < 1e-10);
        assert_eq!(
            report.rooms[0].area_m2,
            compute_quantities("house", &model, None).total_space_area_m2
        );
    }

    #[test]
    fn repeated_bindings_keep_node_identity_and_count_each_connector_once_per_system() {
        let mut model = retrofit();
        let Entity::FamilyType(family) = Arc::make_mut(model.entities.get_mut("rack").unwrap())
        else {
            panic!("expected rack family");
        };
        let mut auxiliary = family.connectors[0].clone();
        auxiliary.id = "aux".into();
        family.connectors.push(auxiliary);
        let additions: Vec<Entity> = serde_json::from_value(json!([
            {"type":"MepNode","id":"copy","name":"Repeated binding","parent":"power","position":[0,0,0],
             "portRef":{"instanceId":"it","connectorId":"supply"}},
            {"type":"MepNode","id":"aux","name":"Second inlet","parent":"power","position":[0,0,0],
             "portRef":{"instanceId":"it","connectorId":"aux"}},
            {"type":"MepSystem","id":"backup","name":"Backup","parent":"building","domain":"power","color":"#CCCCCC"},
            {"type":"MepNode","id":"bkp","name":"Backup feed","parent":"backup","position":[0,0,0],
             "portRef":{"instanceId":"it","connectorId":"supply"}}
        ])).unwrap();
        for entity in additions {
            model
                .entities
                .insert(entity.id().to_owned(), Arc::new(entity));
        }
        validate_model(&model).unwrap();
        let trace = trace_mep_system(&model, "power").unwrap();
        assert_eq!(trace.node_count, 5);
        assert_eq!(trace.component_count, 4);
        assert_eq!(trace.electrical_load_va, Some(1300.0));
        let report = coordination_report(&model, Some("new")).unwrap();
        assert_eq!(report.systems[0].electrical_load_va, Some(650.0));
        assert_eq!(
            report.systems[2].electrical_load_va,
            trace.electrical_load_va
        );
        assert_eq!(report.systems[2].equipment_ids, ["it"]);
        assert_eq!(
            report.systems[2].connected_components,
            trace.connected_components
        );
    }

    #[test]
    fn register_keeps_hidden_bindings_and_lists_devices_before_routing() {
        let mut model = retrofit();
        assert!(coordination_report(&model, Some("existing"))
            .unwrap()
            .equipment
            .is_empty());
        let Entity::MepNode(node) = Arc::make_mut(model.entities.get_mut("a").unwrap()) else {
            panic!("expected rack binding");
        };
        node.meta.phase = Some(bimbo_schema::PhaseSpan {
            created_phase_id: "existing".into(),
            demolished_phase_id: Some("new".into()),
        });
        let Entity::FamilyType(family) = Arc::make_mut(model.entities.get_mut("rack").unwrap())
        else {
            panic!("expected rack type");
        };
        let mut spare = family.connectors[0].clone();
        spare.id = "spare".into();
        spare.position = [1.0, 0.0, 0.5];
        spare.flow = FlowDirection::In;
        family.connectors.push(spare);
        validate_model(&model).unwrap();
        let report = coordination_report(&model, Some("new")).unwrap();
        assert_eq!(report.equipment.len(), 1);
        let rack = &report.equipment[0];
        assert_eq!(rack.storey_id.as_deref(), Some("level"));
        assert!(rack.ports[0].occupied);
        assert!(!rack.ports[1].occupied);
        let expected = ModelIndex::build(&model)
            .world_connector_of_instance("it", "spare")
            .unwrap()
            .0;
        assert_eq!(rack.ports[1].world_position, Some(expected));
        let wire = serde_json::to_value(rack).unwrap();
        assert_eq!(wire["category"], "telecomRack");
        assert_eq!(wire["ports"][0]["worldPosition"], json!([100.0, 20.0, 0.0]));
        assert_eq!(wire["ports"][1]["flow"], "in");

        model.entities.retain(|_, e| {
            !matches!(
                e.as_ref(),
                Entity::MepSystem(_) | Entity::MepSegment(_) | Entity::MepNode(_)
            )
        });
        validate_model(&model).unwrap();
        let unbound = coordination_report(&model, None).unwrap();
        assert!(unbound.systems.is_empty());
        assert_eq!(unbound.equipment.len(), 1);
        assert_eq!(unbound.equipment[0].ports.len(), 2);
        assert!(unbound.equipment[0].ports.iter().all(|p| !p.occupied));
    }

    #[test]
    fn coordination_phase_changes_recompute_associations_graph_and_load() {
        let model = retrofit();
        let existing = coordination_report(&model, Some("existing")).unwrap();
        let room = &existing.rooms[0];
        assert_eq!(room.zones.len(), 1);
        assert_eq!(room.zones[0].unit_code.as_deref(), Some("A"));
        assert_eq!(room.area_m2, 22.0);
        assert_eq!(
            room.area_m2,
            compute_quantities("house", &model, Some("existing")).total_space_area_m2
        );
        assert_eq!(existing.systems.len(), 1);
        let power = &existing.systems[0];
        assert!(power.segment_ids.is_empty());
        assert_eq!(power.component_count, 2);
        assert_eq!(power.open_end_ids, ["a", "c"]);
        assert!(power.equipment_ids.is_empty());
        assert_eq!(power.electrical_load_va, Some(0.0));

        let new = coordination_report(&model, Some("new")).unwrap();
        assert_eq!(new.rooms[0].zones.len(), 1);
        assert_eq!(new.rooms[0].zones[0].kind, ZoneKind::HvacZone);
        let data = &new.systems[0];
        assert_eq!(data.component_count, 0);
        assert_eq!(data.equipment_ids, ["it"]);
        assert!(data.electrical_load_va.is_none());

        let power = &new.systems[1];
        assert_eq!(power.equipment_ids, ["it"]);
        assert_eq!(power.electrical_load_va, Some(650.0));
        assert_eq!(power.open_end_ids, ["c"]);
        assert_eq!(power.segment_ids, ["arc"]);
        assert!((power.length_m - PI).abs() < 1e-10);
        let trace = trace_mep_system(&model, "power").unwrap();
        assert_eq!(trace.total_length_m, power.length_m);
        assert_eq!(trace.electrical_load_va, power.electrical_load_va);
        assert_eq!(power.connected_components, [vec!["a", "b"], vec!["c"]]);

        let wire = serde_json::to_value(&new).unwrap();
        assert_eq!(wire["rooms"][0]["storeyId"], "level");
        assert_eq!(wire["rooms"][0]["areaM2"], 22.0);
        assert_eq!(wire["systems"][1]["electricalLoadVa"], 650.0);
        assert_eq!(wire["systems"][1]["specs"]["breakerAmps"], 10.0);
        assert_eq!(
            serde_json::from_value::<CoordinationReport>(wire).unwrap(),
            new
        );
    }
}
