use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bimbo_engine::{canonical_json_bytes, normalize_json, sha256_hex};
use bimbo_schema::{
    Aabb3, BimboModel, Entity, EntityId, EntityType, ModelIndex, PatchOp, PatchTransaction,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::VcsError;

const MAX_FIELD_DIFF_DEPTH: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange {
    pub path: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffAddedItem {
    pub id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aabb: Option<Aabb3>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub after: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffModifiedItem {
    pub id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aabb: Option<Aabb3>,
    pub fields: Vec<FieldChange>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub before: Value,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub after: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffDeletedItem {
    pub id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aabb: Option<Aabb3>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub before: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffSummaryCounts {
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub unchanged: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticDiff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
    pub head_commit: String,
    pub summary: DiffSummaryCounts,
    pub added: Vec<DiffAddedItem>,
    pub modified: Vec<DiffModifiedItem>,
    pub deleted: Vec<DiffDeletedItem>,
    #[serde(default)]
    pub unchanged_ids: Vec<EntityId>,
    pub unchanged_count: usize,
}

impl SemanticDiff {
    pub fn touched_ids(&self) -> BTreeSet<EntityId> {
        let mut out = BTreeSet::new();
        for item in &self.added {
            out.insert(item.id.clone());
        }
        for item in &self.modified {
            out.insert(item.id.clone());
        }
        for item in &self.deleted {
            out.insert(item.id.clone());
        }
        out
    }

    pub fn to_compact(&self) -> Self {
        let mut compact = self.clone();
        for item in &mut compact.added {
            item.after = Value::Null;
        }
        for item in &mut compact.modified {
            item.before = Value::Null;
            item.after = Value::Null;
        }
        for item in &mut compact.deleted {
            item.before = Value::Null;
        }
        compact.unchanged_ids.clear();
        compact
    }
}

pub fn canonical_entity_hash(entity: &Entity) -> Result<(String, String), VcsError> {
    let value = serde_json::to_value(entity)?;
    let normalized = normalize_json(&value);
    let bytes = canonical_json_bytes(&normalized);
    let hash = sha256_hex(&bytes);
    let json_text = String::from_utf8(bytes).map_err(|e| VcsError::Serialization(e.to_string()))?;
    Ok((hash, json_text))
}

pub fn canonical_tree_hash(
    tree: &BTreeMap<EntityId, String>,
    roots: &[EntityId],
    format: &str,
    version: &str,
) -> String {
    let payload = json!({
        "format": format,
        "version": version,
        "roots": roots,
        "tree": tree,
    });
    let bytes = canonical_json_bytes(&payload);
    sha256_hex(&bytes)
}

pub fn resolve_storey_id(index: &ModelIndex<'_>, entity_id: &str) -> Option<EntityId> {
    let mut cur_id = entity_id;
    for _ in 0..16 {
        let ent = index.get(cur_id)?;
        if let Entity::Storey(storey) = ent {
            return Some(storey.id.clone());
        }
        cur_id = ent.parent()?;
    }
    None
}

fn collect_field_changes(
    prefix: &str,
    before: &Value,
    after: &Value,
    depth: usize,
    out: &mut Vec<FieldChange>,
) {
    if before == after {
        return;
    }
    if depth >= MAX_FIELD_DIFF_DEPTH {
        out.push(FieldChange {
            path: if prefix.is_empty() {
                "$".to_owned()
            } else {
                prefix.to_owned()
            },
            before: before.clone(),
            after: after.clone(),
        });
        return;
    }

    match (before, after) {
        (Value::Object(b_map), Value::Object(a_map)) => {
            let mut keys = BTreeSet::new();
            for k in b_map.keys() {
                keys.insert(k.as_str());
            }
            for k in a_map.keys() {
                keys.insert(k.as_str());
            }
            for k in keys {
                let next_path = if prefix.is_empty() {
                    k.to_owned()
                } else {
                    format!("{prefix}.{k}")
                };
                match (b_map.get(k), a_map.get(k)) {
                    (Some(bv), Some(av)) => {
                        collect_field_changes(&next_path, bv, av, depth + 1, out);
                    }
                    (Some(bv), None) => out.push(FieldChange {
                        path: next_path,
                        before: bv.clone(),
                        after: Value::Null,
                    }),
                    (None, Some(av)) => out.push(FieldChange {
                        path: next_path,
                        before: Value::Null,
                        after: av.clone(),
                    }),
                    (None, None) => {}
                }
            }
        }
        _ => {
            out.push(FieldChange {
                path: if prefix.is_empty() {
                    "$".to_owned()
                } else {
                    prefix.to_owned()
                },
                before: before.clone(),
                after: after.clone(),
            });
        }
    }
}

pub fn diff_models(
    base: &BimboModel,
    head: &BimboModel,
    base_commit: Option<String>,
    head_commit: String,
) -> Result<SemanticDiff, VcsError> {
    let base_index = ModelIndex::build(base);
    let head_index = ModelIndex::build(head);

    let mut all_ids = BTreeSet::new();
    for id in base.entities.keys() {
        all_ids.insert(id.clone());
    }
    for id in head.entities.keys() {
        all_ids.insert(id.clone());
    }

    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut deleted = Vec::new();
    let mut unchanged_ids = Vec::new();

    for id in all_ids {
        match (base.entities.get(&id), head.entities.get(&id)) {
            (None, Some(h_ent)) => {
                let after = normalize_json(&serde_json::to_value(h_ent.as_ref())?);
                added.push(DiffAddedItem {
                    id: id.clone(),
                    entity_type: h_ent.entity_type(),
                    name: h_ent.name().to_owned(),
                    parent: h_ent.parent().map(str::to_owned),
                    storey_id: resolve_storey_id(&head_index, &id),
                    aabb: head_index.world_aabb(&id),
                    after,
                });
            }
            (Some(b_ent), None) => {
                let before = normalize_json(&serde_json::to_value(b_ent.as_ref())?);
                deleted.push(DiffDeletedItem {
                    id: id.clone(),
                    entity_type: b_ent.entity_type(),
                    name: b_ent.name().to_owned(),
                    parent: b_ent.parent().map(str::to_owned),
                    storey_id: resolve_storey_id(&base_index, &id),
                    aabb: base_index.world_aabb(&id),
                    before,
                });
            }
            (Some(b_ent), Some(h_ent)) => {
                if Arc::ptr_eq(b_ent, h_ent) || b_ent.as_ref() == h_ent.as_ref() {
                    unchanged_ids.push(id);
                    continue;
                }
                let (b_hash, _) = canonical_entity_hash(b_ent)?;
                let (h_hash, _) = canonical_entity_hash(h_ent)?;
                if b_hash == h_hash {
                    unchanged_ids.push(id);
                } else {
                    let before = normalize_json(&serde_json::to_value(b_ent.as_ref())?);
                    let after = normalize_json(&serde_json::to_value(h_ent.as_ref())?);
                    let mut fields = Vec::new();
                    collect_field_changes("", &before, &after, 0, &mut fields);
                    modified.push(DiffModifiedItem {
                        id: id.clone(),
                        entity_type: h_ent.entity_type(),
                        name: h_ent.name().to_owned(),
                        parent: h_ent.parent().map(str::to_owned),
                        storey_id: resolve_storey_id(&head_index, &id)
                            .or_else(|| resolve_storey_id(&base_index, &id)),
                        aabb: head_index
                            .world_aabb(&id)
                            .or_else(|| base_index.world_aabb(&id)),
                        fields,
                        before,
                        after,
                    });
                }
            }
            (None, None) => {}
        }
    }

    let unchanged_count = unchanged_ids.len();
    let summary = DiffSummaryCounts {
        added: added.len(),
        modified: modified.len(),
        deleted: deleted.len(),
        unchanged: unchanged_count,
    };

    Ok(SemanticDiff {
        base_commit,
        head_commit,
        summary,
        added,
        modified,
        deleted,
        unchanged_ids,
        unchanged_count,
    })
}

pub fn model_diff_to_patch(
    from: &BimboModel,
    to: &BimboModel,
    base_revision: u64,
    tx_id: &str,
) -> Option<PatchTransaction> {
    let mut replaced = BTreeMap::new();
    let mut deleted = Vec::new();

    for (id, entity) in &to.entities {
        match from.entities.get(id) {
            Some(prev) if Arc::ptr_eq(prev, entity) || prev.as_ref() == entity.as_ref() => {}
            _ => {
                replaced.insert(id.clone(), Arc::clone(entity));
            }
        }
    }

    for id in from.entities.keys() {
        if !to.entities.contains_key(id) {
            deleted.push(id.clone());
        }
    }

    if replaced.is_empty() && deleted.is_empty() {
        return None;
    }

    let mut ops = Vec::new();
    if !replaced.is_empty() {
        ops.push(PatchOp::ReplaceEntities { entities: replaced });
    }
    if !deleted.is_empty() {
        ops.push(PatchOp::DeleteEntities { ids: deleted });
    }

    Some(PatchTransaction {
        id: tx_id.to_owned(),
        base_revision,
        ops,
    })
}
