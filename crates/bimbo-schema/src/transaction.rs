use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entities::{Entity, EntityId};
use crate::model::BimboModel;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum PatchOp {
    ReplaceEntities {
        entities: BTreeMap<EntityId, Arc<Entity>>,
    },
    DeleteEntities {
        ids: Vec<EntityId>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PatchTransaction {
    pub id: String,
    pub base_revision: u64,
    pub ops: Vec<PatchOp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PatchError {
    #[error("revision conflict: expected {expected}, got {actual}")]
    RevisionConflict { expected: u64, actual: u64 },
    #[error("patch transaction contains no operations")]
    EmptyTransaction,
    #[error("entity map key '{key}' does not match entity.id '{entity_id}'")]
    KeyIdMismatch { key: String, entity_id: String },
}

pub fn collect_touched_ids(ops: &[PatchOp]) -> BTreeSet<EntityId> {
    let mut ids = BTreeSet::new();
    for op in ops {
        match op {
            PatchOp::ReplaceEntities { entities } => {
                for id in entities.keys() {
                    ids.insert(id.clone());
                }
            }
            PatchOp::DeleteEntities { ids: deleted } => {
                for id in deleted {
                    ids.insert(id.clone());
                }
            }
        }
    }
    ids
}

pub fn apply_patch(model: &BimboModel, tx: &PatchTransaction) -> Result<BimboModel, PatchError> {
    if tx.base_revision != model.revision {
        return Err(PatchError::RevisionConflict {
            expected: model.revision,
            actual: tx.base_revision,
        });
    }
    if tx.ops.is_empty() {
        return Err(PatchError::EmptyTransaction);
    }

    let mut entities = model.entities.clone();
    for op in &tx.ops {
        match op {
            PatchOp::ReplaceEntities { entities: updates } => {
                for (key, entity) in updates {
                    if key != entity.id() {
                        return Err(PatchError::KeyIdMismatch {
                            key: key.clone(),
                            entity_id: entity.id().to_owned(),
                        });
                    }
                    entities.insert(key.clone(), Arc::clone(entity));
                }
            }
            PatchOp::DeleteEntities { ids } => {
                for id in ids {
                    entities.remove(id);
                }
            }
        }
    }

    Ok(BimboModel {
        format: model.format.clone(),
        version: model.version.clone(),
        revision: model.revision.saturating_add(1),
        roots: model.roots.clone(),
        entities,
    })
}

pub fn compute_inverse_patch(
    before: &BimboModel,
    tx: &PatchTransaction,
    inverse_id: String,
    inverse_base_revision: u64,
) -> PatchTransaction {
    let touched = collect_touched_ids(&tx.ops);
    let mut restore = BTreeMap::new();
    let mut remove = Vec::new();

    for id in touched {
        if let Some(prev) = before.entities.get(&id) {
            restore.insert(id, Arc::clone(prev));
        } else {
            remove.push(id);
        }
    }

    let mut ops = Vec::new();
    if !restore.is_empty() {
        ops.push(PatchOp::ReplaceEntities { entities: restore });
    }
    if !remove.is_empty() {
        ops.push(PatchOp::DeleteEntities { ids: remove });
    }

    PatchTransaction {
        id: inverse_id,
        base_revision: inverse_base_revision,
        ops,
    }
}

pub fn diff_models_as_patch(
    before: &BimboModel,
    after: &BimboModel,
    tx_id: String,
) -> Option<PatchTransaction> {
    let mut replaced = BTreeMap::new();
    let mut deleted = Vec::new();

    for (id, entity) in &after.entities {
        match before.entities.get(id) {
            Some(prev) if Arc::ptr_eq(prev, entity) || prev.as_ref() == entity.as_ref() => {}
            _ => {
                replaced.insert(id.clone(), Arc::clone(entity));
            }
        }
    }

    for id in before.entities.keys() {
        if !after.entities.contains_key(id) {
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
        id: tx_id,
        base_revision: before.revision,
        ops,
    })
}
