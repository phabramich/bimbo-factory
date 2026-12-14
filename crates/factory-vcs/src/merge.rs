use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use bimbo_engine::normalize_json;
use bimbo_schema::{validate_model, BimboModel, Entity, EntityId, ModelIndex};

use crate::diff::canonical_entity_hash;
use crate::error::VcsError;
use crate::model::{ConflictChoice, ConflictKind, MergeConflict, MergeOutcome};
use crate::store::VcsStore;

fn bfs_ancestor_distances(
    store: &VcsStore,
    repo_id: &str,
    start_hash: &str,
    mut visit: impl FnMut(&str, &[String]),
) -> Result<BTreeMap<String, usize>, VcsError> {
    let mut dists = BTreeMap::new();
    let mut queue = VecDeque::new();
    dists.insert(start_hash.to_owned(), 0usize);
    queue.push_back((start_hash.to_owned(), 0usize));

    while let Some((hash, d)) = queue.pop_front() {
        let parents = store.commit_parents(repo_id, &hash)?;
        visit(&hash, &parents);
        for parent in parents {
            if !dists.contains_key(&parent) {
                dists.insert(parent.clone(), d + 1);
                queue.push_back((parent, d + 1));
            }
        }
    }
    Ok(dists)
}

pub fn find_lca(
    store: &VcsStore,
    repo_id: &str,
    commit_a: &str,
    commit_b: &str,
) -> Result<Option<String>, VcsError> {
    if commit_a == commit_b {
        return Ok(Some(commit_a.to_owned()));
    }
    let dists_a = bfs_ancestor_distances(store, repo_id, commit_a, |_, _| {})?;
    // Merge edges can make an old baseline closer than a newer common
    // ancestor. Every parent of a common ancestor is common too, so excluding
    // those parents leaves only maximal candidates before tie-breaking.
    let mut superseded = BTreeSet::new();
    let dists_b = bfs_ancestor_distances(store, repo_id, commit_b, |hash, parents| {
        if dists_a.contains_key(hash) {
            superseded.extend(parents.iter().cloned());
        }
    })?;

    let mut best: Option<(usize, String)> = None;
    for (hash, da) in &dists_a {
        if superseded.contains(hash) {
            continue;
        }
        if let Some(db) = dists_b.get(hash) {
            let score = da.saturating_add(*db);
            let replace = match &best {
                None => true,
                Some((best_score, best_hash)) => {
                    score < *best_score || (score == *best_score && hash < best_hash)
                }
            };
            if replace {
                best = Some((score, hash.clone()));
            }
        }
    }
    Ok(best.map(|(_, hash)| hash))
}

fn entity_hash_opt(entity: Option<&Arc<Entity>>) -> Result<Option<String>, VcsError> {
    match entity {
        Some(ent) => {
            let (hash, _) = canonical_entity_hash(ent)?;
            Ok(Some(hash))
        }
        None => Ok(None),
    }
}

fn entities_eq_opt(a: Option<&Arc<Entity>>, b: Option<&Arc<Entity>>) -> Result<bool, VcsError> {
    match (a, b) {
        (None, None) => Ok(true),
        (Some(ea), Some(eb)) => {
            if Arc::ptr_eq(ea, eb) || ea.as_ref() == eb.as_ref() {
                return Ok(true);
            }
            Ok(entity_hash_opt(Some(ea))? == entity_hash_opt(Some(eb))?)
        }
        _ => Ok(false),
    }
}

pub fn three_way_merge(
    base: &BimboModel,
    ours: &BimboModel,
    theirs: &BimboModel,
    resolutions: &BTreeMap<EntityId, ConflictChoice>,
) -> Result<MergeOutcome, VcsError> {
    let base_index = ModelIndex::build(base);
    let ours_index = ModelIndex::build(ours);
    let theirs_index = ModelIndex::build(theirs);

    let mut all_ids = BTreeSet::new();
    for id in base.entities.keys() {
        all_ids.insert(id.clone());
    }
    for id in ours.entities.keys() {
        all_ids.insert(id.clone());
    }
    for id in theirs.entities.keys() {
        all_ids.insert(id.clone());
    }

    let mut merged_entities = BTreeMap::new();
    let mut conflicts = Vec::new();

    for id in all_ids {
        let b_ent = base.entities.get(&id);
        let o_ent = ours.entities.get(&id);
        let t_ent = theirs.entities.get(&id);

        if entities_eq_opt(o_ent, t_ent)? {
            if let Some(ent) = o_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
        }
        if entities_eq_opt(o_ent, b_ent)? {
            if let Some(ent) = t_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
        }
        if entities_eq_opt(t_ent, b_ent)? {
            if let Some(ent) = o_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
        }

        // A constrained outer ring is derived from the walls. Compare all
        // authored fields (including holes) before reporting a conflict.
        if let (Some(b), Some(o), Some(t)) = (b_ent, o_ent, t_ent) {
            if let (Entity::Space(base), Entity::Space(ours), Entity::Space(theirs)) =
                (b.as_ref(), o.as_ref(), t.as_ref())
            {
                if !base.boundary_walls.is_empty()
                    && base.boundary_walls == ours.boundary_walls
                    && base.boundary_walls == theirs.boundary_walls
                {
                    let without_outline = |sp: &bimbo_schema::SpaceEntity| {
                        let mut copy = sp.clone();
                        if let bimbo_schema::Region2::Polygon(poly) = &mut copy.geometry {
                            poly.outer.clear();
                        }
                        copy
                    };
                    let (b_fields, o_fields, t_fields) = (
                        without_outline(base),
                        without_outline(ours),
                        without_outline(theirs),
                    );
                    let selected = if o_fields == t_fields || t_fields == b_fields {
                        Some(o)
                    } else if o_fields == b_fields {
                        Some(t)
                    } else {
                        None
                    };
                    if let Some(selected) = selected {
                        merged_entities.insert(id, Arc::clone(selected));
                        continue;
                    }
                }
            }
        }
        // Genuine 3-way conflict.
        if let Some(choice) = resolutions.get(&id) {
            match choice {
                ConflictChoice::TakeOurs => {
                    if let Some(ent) = o_ent {
                        merged_entities.insert(id, Arc::clone(ent));
                    }
                }
                ConflictChoice::TakeTheirs => {
                    if let Some(ent) = t_ent {
                        merged_entities.insert(id, Arc::clone(ent));
                    }
                }
                ConflictChoice::Delete => {}
            }
            continue;
        }

        let kind = if b_ent.is_none() {
            ConflictKind::AddAdd
        } else if o_ent.is_none() || t_ent.is_none() {
            ConflictKind::ModifyDelete
        } else {
            ConflictKind::ModifyModify
        };

        let rep = o_ent.or(t_ent).or(b_ent);
        if let Some(ent) = rep {
            let aabb = theirs_index
                .world_aabb(&id)
                .or_else(|| ours_index.world_aabb(&id))
                .or_else(|| base_index.world_aabb(&id));
            conflicts.push(MergeConflict {
                entity_id: id.clone(),
                entity_type: ent.entity_type(),
                name: ent.name().to_owned(),
                kind,
                aabb,
                base: b_ent
                    .map(|e| serde_json::to_value(e.as_ref()).map(|v| normalize_json(&v)))
                    .transpose()?,
                ours: o_ent
                    .map(|e| serde_json::to_value(e.as_ref()).map(|v| normalize_json(&v)))
                    .transpose()?,
                theirs: t_ent
                    .map(|e| serde_json::to_value(e.as_ref()).map(|v| normalize_json(&v)))
                    .transpose()?,
            });
        }
    }

    if !conflicts.is_empty() {
        return Ok(MergeOutcome::Conflicts { conflicts });
    }

    // Merge roots via 3-way set logic while preserving existing order
    let mut merged_roots = Vec::new();
    let base_roots: BTreeSet<&str> = base.roots.iter().map(String::as_str).collect();
    let ours_roots: BTreeSet<&str> = ours.roots.iter().map(String::as_str).collect();
    let theirs_roots: BTreeSet<&str> = theirs.roots.iter().map(String::as_str).collect();
    let mut seen_roots = BTreeSet::new();
    for r in ours.roots.iter().chain(theirs.roots.iter()) {
        let key = r.as_str();
        if !merged_entities.contains_key(key) || !seen_roots.insert(key.to_owned()) {
            continue;
        }
        let in_b = base_roots.contains(key);
        let in_o = ours_roots.contains(key);
        let in_t = theirs_roots.contains(key);
        let keep = match (in_b, in_o, in_t) {
            (_, true, true) => true,
            (false, true, false) | (false, false, true) => true,
            (true, false, _) | (true, _, false) => false,
            (false, false, false) => false,
        };
        if keep {
            merged_roots.push(r.clone());
        }
    }

    let mut merged = BimboModel {
        format: ours.format.clone(),
        version: ours.version.clone(),
        revision: 0,
        roots: merged_roots,
        entities: merged_entities,
    };

    // Recompute geometry for associative spaces whose bound walls exist in the merged snapshot
    let bound_space_ids: Vec<EntityId> = merged
        .entities
        .iter()
        .filter_map(|(id, ent)| match ent.as_ref() {
            Entity::Space(sp) if !sp.boundary_walls.is_empty() => Some(id.clone()),
            _ => None,
        })
        .collect();
    for sid in bound_space_ids {
        let Some(Entity::Space(sp)) = merged.entities.get(&sid).map(AsRef::as_ref) else {
            continue;
        };
        if let Ok(resolved_geom) = bimbo_schema::boundary::resolve(&merged, sp) {
            if resolved_geom != sp.geometry {
                let mut updated = sp.clone();
                updated.geometry = resolved_geom;
                merged
                    .entities
                    .insert(sid, Arc::new(Entity::Space(updated)));
            }
        }
    }

    if let Err(errors) = validate_model(&merged) {
        return Ok(MergeOutcome::ValidationFailed { errors });
    }

    Ok(MergeOutcome::Clean { model: merged })
}
