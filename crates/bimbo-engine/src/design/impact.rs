use super::*;
use std::collections::{BTreeSet, VecDeque};

type Edges<'a> = BTreeMap<&'a str, BTreeSet<(&'a str, &'static str)>>;

/// One shortest explanation per affected entity. Projection-only effects
/// terminate here, so one opening doesn't invalidate its siblings.
fn walk(edges: &Edges<'_>, root: &str, index: &ModelIndex<'_>) -> Vec<Value> {
    let mut queue = VecDeque::from([(root, 0)]);
    let mut seen = BTreeSet::from([root]);
    let mut out = Vec::new();
    while let Some((id, d)) = queue.pop_front() {
        for &(next, reason) in edges.get(id).into_iter().flatten() {
            if !seen.insert(next) {
                continue;
            }
            if let Some(e) = index.get(next) {
                out.push(json!({"id":next,"name":e.name(),"kind":e.entity_type(),"depth":d+1,"via":id,"reason":reason}));
                if reason != "cut" {
                    queue.push_back((next, d + 1))
                }
            }
        }
    }
    out
}

pub fn impact(model: &BimboModel, root: &str) -> Result<Value, EngineError> {
    let index = ModelIndex::build(model);
    let entity = index.get(root).ok_or_else(|| invalid("Unknown entity"))?;
    let mut down = Edges::new();
    let mut up = Edges::new();
    let mut link = |a, b, kind| {
        down.entry(a).or_default().insert((b, kind));
        up.entry(b).or_default().insert((a, kind));
    };
    for e in model.entities.values() {
        let id = e.id();
        for (deps, reason) in [
            (index.children_of(id), "owner"),
            (index.instances_of_type_id(id), "type"),
            (index.types_using_material(id), "material"),
            (index.spans_bound_to(id), "span"),
            (index.zones_of_space(id), "zone"),
            (index.groups_containing(id), "group"),
            (index.instances_hosted_on(id), "host"),
            (index.railings_hosted_on(id), "host"),
            (index.coverings_hosted_on(id), "host"),
            (index.nodes_connected_to_instance(id), "port"),
            (index.cables_in_carrier(id), "carrier"),
            (index.incident_segments(id), "endpoint"),
        ] {
            for dep in deps {
                link(id, dep.id(), reason)
            }
        }
        if let Some(phase) = &e.meta().phase {
            link(&phase.created_phase_id, id, "phase");
            if let Some(p) = &phase.demolished_phase_id {
                link(p, id, "phase")
            }
        }
        match e.as_ref() {
            Entity::Space(sp) => {
                for edge in &sp.boundary_walls {
                    link(&edge.wall_id, id, "boundary")
                }
            }
            Entity::Opening(o) => {
                if let Some(p) = &o.parent {
                    link(id, p, "cut")
                }
            }
            Entity::Shaft(s) => {
                link(&s.base_storey_id, id, "span");
                link(&s.top_storey_id, id, "span");
                let bounds = index.world_aabb(id);
                for slab in index.entities_of_type(EntityType::Slab) {
                    if let Entity::Slab(slab) = slab {
                        if index.shaft_reaches_slab(s, slab)
                            && bounds
                                .zip(index.world_aabb(&slab.id))
                                .is_some_and(|(a, b)| {
                                    (0..2).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i])
                                })
                        {
                            link(id, &slab.id, "cut");
                        }
                    }
                }
            }
            Entity::MepNode(n) => {
                if let Some(p) = &n.storey_id {
                    link(p, id, "level")
                }
                if let Some(p) = &n.fitting_instance_id {
                    link(p, id, "fitting")
                }
            }
            Entity::MepSystem(s) => {
                if let Some(p) = &s.source_instance_id {
                    link(p, id, "source")
                }
            }
            Entity::Covering(c) => {
                if let CoveringSurface::WallFace { wall_id, .. } = &c.surface {
                    link(wall_id, id, "host")
                }
            }
            Entity::CurtainWall(c) => {
                for panel in &c.overrides.panel_overrides {
                    match &panel.replacement {
                        CurtainPanelReplacement::Assembly { assembly_id } => {
                            link(assembly_id, id, "panel")
                        }
                        CurtainPanelReplacement::Opening { opening_type_id } => {
                            link(opening_type_id, id, "panel")
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(
        json!({"id":root,"name":entity.name(),"down":walk(&down,root,&index),"up":walk(&up,root,&index)}),
    )
}
