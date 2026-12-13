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

        let b_hash = entity_hash_opt(b_ent)?;
        let o_hash = entity_hash_opt(o_ent)?;
        let t_hash = entity_hash_opt(t_ent)?;

        if o_hash == t_hash {
            if let Some(ent) = o_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
        }
        if o_hash == b_hash {
            if let Some(ent) = t_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
        }
        if t_hash == b_hash {
            if let Some(ent) = o_ent {
                merged_entities.insert(id, Arc::clone(ent));
            }
            continue;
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

    let merged = BimboModel {
        format: ours.format.clone(),
        version: ours.version.clone(),
        revision: 0,
        roots: ours.roots.clone(),
        entities: merged_entities,
    };

    if let Err(errors) = validate_model(&merged) {
        return Ok(MergeOutcome::ValidationFailed { errors });
    }

    Ok(MergeOutcome::Clean { model: merged })
}
