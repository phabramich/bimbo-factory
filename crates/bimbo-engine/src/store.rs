use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use bimbo_schema::{
    apply_patch, compute_inverse_patch, is_valid_sha256_hex, validate_entity_id, validate_model,
    BimboModel, Entity, MassForm, PatchError, PatchTransaction, RoofForm,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::canonical::{fingerprint_value, sha256_hex};
use crate::error::EngineError;
use crate::types::{
    AssetBlob, ChangeSet, CommitMetadata, CommitResult, DocumentSummary, RejectCode, RevisionKind,
    RevisionRecord,
};

pub const MAX_ASSET_BYTES: usize = 64 * 1024 * 1024;

pub fn validate_and_hash_asset(
    format: &str,
    bytes: &[u8],
) -> Result<(String, String), EngineError> {
    let clean_fmt = format.trim().to_ascii_lowercase();
    if clean_fmt.is_empty()
        || clean_fmt.len() > 32
        || clean_fmt
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(EngineError::InvalidArgument(format!(
            "invalid asset format '{format}'"
        )));
    }
    if bytes.is_empty() {
        return Err(EngineError::InvalidArgument(
            "asset payload must not be empty".to_owned(),
        ));
    }
    if bytes.len() > MAX_ASSET_BYTES {
        return Err(EngineError::InvalidArgument(format!(
            "asset payload exceeds maximum size ({} > {} bytes)",
            bytes.len(),
            MAX_ASSET_BYTES
        )));
    }
    if clean_fmt == "glb" && (bytes.len() < 4 || &bytes[..4] != b"glTF") {
        return Err(EngineError::InvalidArgument(
            "invalid GLB header: expected leading b\"glTF\" magic bytes".to_owned(),
        ));
    }
    Ok((sha256_hex(bytes), clean_fmt))
}

pub fn collect_referenced_asset_sha256s(model: &BimboModel) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entity in model.entities.values() {
        match entity.as_ref() {
            Entity::FamilyType(ft) => {
                if let Some(sha) = ft.shape.asset_sha256() {
                    out.insert(sha.to_owned());
                }
            }
            Entity::Roof(roof) => {
                if let RoofForm::Freeform { shape } = &roof.form {
                    if let Some(sha) = shape.asset_sha256() {
                        out.insert(sha.to_owned());
                    }
                }
            }
            Entity::Mass(mass) => {
                if let MassForm::Freeform { shape, .. } = &mass.form {
                    if let Some(sha) = shape.asset_sha256() {
                        out.insert(sha.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub trait DocumentStore: Send {
    fn list_documents(&mut self) -> Result<Vec<DocumentSummary>, EngineError>;
    fn create_document(
        &mut self,
        doc_id: Option<String>,
        name: &str,
    ) -> Result<DocumentSummary, EngineError>;
    fn delete_document(&mut self, doc_id: &str) -> Result<(), EngineError>;
    /// False when the revision changed. Stores shared between processes must
    /// override this with a conditional write inside the storage engine.
    fn delete_document_at_revision(
        &mut self,
        doc_id: &str,
        revision: u64,
    ) -> Result<bool, EngineError> {
        if self.get_snapshot(doc_id)?.revision != revision {
            return Ok(false);
        }
        self.delete_document(doc_id)?;
        Ok(true)
    }
    fn get_snapshot(&mut self, doc_id: &str) -> Result<BimboModel, EngineError>;
    fn import_model(
        &mut self,
        doc_id: Option<String>,
        model: BimboModel,
    ) -> Result<DocumentSummary, EngineError>;
    fn commit_patch(
        &mut self,
        doc_id: &str,
        request_id: &str,
        tx: PatchTransaction,
        meta: CommitMetadata,
    ) -> Result<CommitResult, EngineError>;
    fn undo(
        &mut self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError>;
    fn redo(
        &mut self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError>;
    fn revision_log(
        &mut self,
        doc_id: &str,
        since_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<RevisionRecord>, EngineError>;
    fn put_asset(&mut self, format: &str, bytes: &[u8]) -> Result<String, EngineError>;
    fn get_asset(&mut self, sha256: &str) -> Result<Option<AssetBlob>, EngineError>;
    fn has_asset(&mut self, sha256: &str) -> Result<bool, EngineError> {
        Ok(self.get_asset(sha256)?.is_some())
    }
    fn gc_unreferenced_assets(&mut self) -> Result<usize, EngineError>;
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn resolve_doc_id(doc_id: Option<String>) -> Result<String, EngineError> {
    match doc_id {
        Some(id) => {
            if !validate_entity_id(&id) {
                return Err(EngineError::InvalidArgument(format!(
                    "invalid document id '{id}'"
                )));
            }
            Ok(id)
        }
        None => Ok(format!("doc:{}", Uuid::new_v4())),
    }
}

pub(crate) fn validate_doc_name(name: &str) -> Result<String, EngineError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 256 || trimmed.chars().any(char::is_control)
    {
        return Err(EngineError::InvalidArgument(
            "document name must be 1..=256 non-control characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn normalize_actor(actor: &str) -> String {
    let trimmed = actor.trim();
    if trimmed.is_empty() {
        "system".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn check_request_id(request_id: &str) -> Option<CommitResult> {
    let trimmed = request_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed != request_id {
        return Some(CommitResult::Rejected {
            code: RejectCode::InvalidRequest,
            message: "requestId must be a trimmed non-empty string of 1..=128 bytes".to_owned(),
            errors: Vec::new(),
        });
    }
    None
}

pub(crate) fn fingerprint_commit(
    doc_id: &str,
    tx: &PatchTransaction,
) -> Result<String, EngineError> {
    let ops_val = serde_json::to_value(&tx.ops)?;
    Ok(fingerprint_value(&json!({
        "kind": "commit",
        "docId": doc_id,
        "baseRevision": tx.base_revision,
        "ops": ops_val,
    })))
}

pub(crate) fn fingerprint_undo_redo(
    kind: RevisionKind,
    doc_id: &str,
    base_revision: u64,
) -> String {
    fingerprint_value(&json!({
        "kind": kind.as_str(),
        "docId": doc_id,
        "baseRevision": base_revision,
    }))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessedRequestRecord {
    pub doc_id: String,
    pub fingerprint: String,
    pub result: CommitResult,
}

struct MemoryDocument {
    summary: DocumentSummary,
    snapshot: BimboModel,
    undo_stack: Vec<u64>,
    redo_stack: Vec<u64>,
    revisions: BTreeMap<u64, RevisionRecord>,
}

#[derive(Default)]
pub struct MemoryStore {
    docs: BTreeMap<String, MemoryDocument>,
    processed_requests: BTreeMap<String, ProcessedRequestRecord>,
    assets: BTreeMap<String, AssetBlob>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn check_idempotency(
        &self,
        request_id: &str,
        doc_id: &str,
        fingerprint: &str,
    ) -> Option<CommitResult> {
        let cached = self.processed_requests.get(request_id)?;
        if cached.doc_id != doc_id || cached.fingerprint != fingerprint {
            return Some(CommitResult::Rejected {
                code: RejectCode::RequestIdConflict,
                message: format!("requestId '{request_id}' already used with a different payload"),
                errors: Vec::new(),
            });
        }
        Some(cached.result.clone())
    }
}

impl DocumentStore for MemoryStore {
    fn list_documents(&mut self) -> Result<Vec<DocumentSummary>, EngineError> {
        let mut list: Vec<DocumentSummary> =
            self.docs.values().map(|d| d.summary.clone()).collect();
        list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(list)
    }

    fn create_document(
        &mut self,
        doc_id: Option<String>,
        name: &str,
    ) -> Result<DocumentSummary, EngineError> {
        let id = resolve_doc_id(doc_id)?;
        let clean_name = validate_doc_name(name)?;
        if self.docs.contains_key(&id) {
            return Err(EngineError::DocumentAlreadyExists(id));
        }
        let snapshot = BimboModel::empty_site("site:main", &clean_name);
        validate_model(&snapshot).map_err(EngineError::Validation)?;
        let ts = now_ms();
        let summary = DocumentSummary {
            id: id.clone(),
            name: clean_name,
            revision: snapshot.revision,
            entity_count: snapshot.entities.len(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        self.docs.insert(
            id,
            MemoryDocument {
                summary: summary.clone(),
                snapshot,
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
                revisions: BTreeMap::new(),
            },
        );
        Ok(summary)
    }

    fn delete_document(&mut self, doc_id: &str) -> Result<(), EngineError> {
        if self.docs.remove(doc_id).is_none() {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        }
        self.processed_requests.retain(|_, r| r.doc_id != doc_id);
        Ok(())
    }

    fn get_snapshot(&mut self, doc_id: &str) -> Result<BimboModel, EngineError> {
        self.docs
            .get(doc_id)
            .map(|d| d.snapshot.clone())
            .ok_or_else(|| EngineError::DocumentNotFound(doc_id.to_owned()))
    }

    fn import_model(
        &mut self,
        doc_id: Option<String>,
        model: BimboModel,
    ) -> Result<DocumentSummary, EngineError> {
        let id = resolve_doc_id(doc_id)?;
        if self.docs.contains_key(&id) {
            return Err(EngineError::DocumentAlreadyExists(id));
        }
        validate_model(&model).map_err(EngineError::Validation)?;
        let name = model
            .root_site()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.clone());
        let ts = now_ms();
        let summary = DocumentSummary {
            id: id.clone(),
            name,
            revision: model.revision,
            entity_count: model.entities.len(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        self.docs.insert(
            id,
            MemoryDocument {
                summary: summary.clone(),
                snapshot: model,
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
                revisions: BTreeMap::new(),
            },
        );
        Ok(summary)
    }

    fn commit_patch(
        &mut self,
        doc_id: &str,
        request_id: &str,
        tx: PatchTransaction,
        meta: CommitMetadata,
    ) -> Result<CommitResult, EngineError> {
        if let Some(rej) = check_request_id(request_id) {
            return Ok(rej);
        }
        let fingerprint = fingerprint_commit(doc_id, &tx)?;
        if let Some(res) = self.check_idempotency(request_id, doc_id, &fingerprint) {
            return Ok(res);
        }

        let Some(doc) = self.docs.get_mut(doc_id) else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };

        if tx.base_revision != doc.snapshot.revision {
            return Ok(CommitResult::Conflict {
                current_revision: doc.snapshot.revision,
            });
        }

        let next = match apply_patch(&doc.snapshot, &tx) {
            Ok(m) => m,
            Err(PatchError::EmptyTransaction) => {
                return Ok(CommitResult::Rejected {
                    code: RejectCode::EmptyPatch,
                    message: "patch transaction contains no operations".to_owned(),
                    errors: Vec::new(),
                });
            }
            Err(PatchError::RevisionConflict { expected, .. }) => {
                return Ok(CommitResult::Conflict {
                    current_revision: expected,
                });
            }
            Err(err) => {
                return Ok(CommitResult::Rejected {
                    code: RejectCode::PatchError,
                    message: err.to_string(),
                    errors: Vec::new(),
                });
            }
        };

        if let Err(errors) = validate_model(&next) {
            return Ok(CommitResult::Rejected {
                code: RejectCode::ValidationFailed,
                message: format!("model validation failed with {} error(s)", errors.len()),
                errors,
            });
        }

        let inverse = compute_inverse_patch(
            &doc.snapshot,
            &tx,
            format!("{request_id}:inv"),
            next.revision,
        );
        let actor = normalize_actor(&meta.actor);
        let ts = now_ms();

        doc.undo_stack.push(next.revision);
        doc.redo_stack.clear();

        let record = RevisionRecord {
            doc_id: doc_id.to_owned(),
            revision: next.revision,
            request_id: request_id.to_owned(),
            base_revision: tx.base_revision,
            actor: actor.clone(),
            kind: RevisionKind::Commit,
            target_revision: None,
            forward_patch: tx.clone(),
            inverse_patch: inverse,
            intent_json: meta.intent_json,
            created_at_ms: ts,
        };
        doc.revisions.insert(next.revision, record);
        if let Some(root) = next.root_site() {
            doc.summary.name = root.name.clone();
        }
        doc.summary.revision = next.revision;
        doc.summary.entity_count = next.entities.len();
        doc.summary.updated_at_ms = ts;
        doc.snapshot = next;

        let result = CommitResult::Committed {
            change_set: ChangeSet {
                doc_id: doc_id.to_owned(),
                request_id: request_id.to_owned(),
                revision: doc.summary.revision,
                actor,
                kind: RevisionKind::Commit,
                transaction: tx,
            },
            can_undo: !doc.undo_stack.is_empty(),
            can_redo: !doc.redo_stack.is_empty(),
        };

        self.processed_requests.insert(
            request_id.to_owned(),
            ProcessedRequestRecord {
                doc_id: doc_id.to_owned(),
                fingerprint,
                result: result.clone(),
            },
        );
        Ok(result)
    }

    fn undo(
        &mut self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError> {
        self.apply_history_step(doc_id, request_id, base_revision, actor, RevisionKind::Undo)
    }

    fn redo(
        &mut self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError> {
        self.apply_history_step(doc_id, request_id, base_revision, actor, RevisionKind::Redo)
    }

    fn revision_log(
        &mut self,
        doc_id: &str,
        since_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<RevisionRecord>, EngineError> {
        let Some(doc) = self.docs.get(doc_id) else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };
        let min_rev = since_revision.map_or(0, |r| r.saturating_add(1));
        Ok(doc
            .revisions
            .range(min_rev..)
            .take(limit)
            .map(|(_, rec)| rec.clone())
            .collect())
    }

    fn put_asset(&mut self, format: &str, bytes: &[u8]) -> Result<String, EngineError> {
        let (sha256, clean_fmt) = validate_and_hash_asset(format, bytes)?;
        self.assets
            .entry(sha256.clone())
            .or_insert_with(|| AssetBlob {
                sha256: sha256.clone(),
                format: clean_fmt,
                data: bytes.to_vec(),
            });
        Ok(sha256)
    }

    fn get_asset(&mut self, sha256: &str) -> Result<Option<AssetBlob>, EngineError> {
        let key = sha256.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&key) {
            return Ok(None);
        }
        Ok(self.assets.get(&key).cloned())
    }

    fn has_asset(&mut self, sha256: &str) -> Result<bool, EngineError> {
        let key = sha256.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&key) {
            return Ok(false);
        }
        Ok(self.assets.contains_key(&key))
    }

    fn gc_unreferenced_assets(&mut self) -> Result<usize, EngineError> {
        let mut referenced = BTreeSet::new();
        for doc in self.docs.values() {
            referenced.extend(collect_referenced_asset_sha256s(&doc.snapshot));
        }
        let before = self.assets.len();
        self.assets.retain(|sha, _| referenced.contains(sha));
        Ok(before.saturating_sub(self.assets.len()))
    }
}

impl MemoryStore {
    fn apply_history_step(
        &mut self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
        kind: RevisionKind,
    ) -> Result<CommitResult, EngineError> {
        if let Some(rej) = check_request_id(request_id) {
            return Ok(rej);
        }
        let fingerprint = fingerprint_undo_redo(kind, doc_id, base_revision);
        if let Some(res) = self.check_idempotency(request_id, doc_id, &fingerprint) {
            return Ok(res);
        }

        let Some(doc) = self.docs.get_mut(doc_id) else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };

        if base_revision != doc.snapshot.revision {
            return Ok(CommitResult::Conflict {
                current_revision: doc.snapshot.revision,
            });
        }

        let target_rev = match kind {
            RevisionKind::Undo => match doc.undo_stack.last().copied() {
                Some(r) => r,
                None => {
                    return Ok(CommitResult::Rejected {
                        code: RejectCode::NothingToUndo,
                        message: "undo stack is empty".to_owned(),
                        errors: Vec::new(),
                    });
                }
            },
            RevisionKind::Redo => match doc.redo_stack.last().copied() {
                Some(r) => r,
                None => {
                    return Ok(CommitResult::Rejected {
                        code: RejectCode::NothingToRedo,
                        message: "redo stack is empty".to_owned(),
                        errors: Vec::new(),
                    });
                }
            },
            RevisionKind::Commit => {
                return Err(EngineError::InvalidArgument(
                    "history step must be undo or redo".to_owned(),
                ));
            }
        };

        let Some(target_rec) = doc.revisions.get(&target_rev) else {
            return Err(EngineError::Storage(format!(
                "missing revision {target_rev} referenced by history stack"
            )));
        };

        let mut applied_tx = match kind {
            RevisionKind::Undo => target_rec.inverse_patch.clone(),
            RevisionKind::Redo => target_rec.forward_patch.clone(),
            RevisionKind::Commit => target_rec.forward_patch.clone(),
        };
        applied_tx.id = request_id.to_owned();
        applied_tx.base_revision = doc.snapshot.revision;

        let next = match apply_patch(&doc.snapshot, &applied_tx) {
            Ok(m) => m,
            Err(err) => {
                return Ok(CommitResult::Rejected {
                    code: RejectCode::PatchError,
                    message: err.to_string(),
                    errors: Vec::new(),
                });
            }
        };

        if let Err(errors) = validate_model(&next) {
            return Ok(CommitResult::Rejected {
                code: RejectCode::ValidationFailed,
                message: format!(
                    "history step validation failed with {} error(s)",
                    errors.len()
                ),
                errors,
            });
        }

        let inverse = compute_inverse_patch(
            &doc.snapshot,
            &applied_tx,
            format!("{request_id}:inv"),
            next.revision,
        );

        match kind {
            RevisionKind::Undo => {
                doc.undo_stack.pop();
                doc.redo_stack.push(target_rev);
            }
            RevisionKind::Redo => {
                doc.redo_stack.pop();
                doc.undo_stack.push(target_rev);
            }
            RevisionKind::Commit => {}
        }

        let clean_actor = normalize_actor(actor);
        let ts = now_ms();
        let record = RevisionRecord {
            doc_id: doc_id.to_owned(),
            revision: next.revision,
            request_id: request_id.to_owned(),
            base_revision,
            actor: clean_actor.clone(),
            kind,
            target_revision: Some(target_rev),
            forward_patch: applied_tx.clone(),
            inverse_patch: inverse,
            intent_json: None,
            created_at_ms: ts,
        };
        doc.revisions.insert(next.revision, record);
        if let Some(root) = next.root_site() {
            doc.summary.name = root.name.clone();
        }
        doc.summary.revision = next.revision;
        doc.summary.entity_count = next.entities.len();
        doc.summary.updated_at_ms = ts;
        doc.snapshot = next;

        let result = CommitResult::Committed {
            change_set: ChangeSet {
                doc_id: doc_id.to_owned(),
                request_id: request_id.to_owned(),
                revision: doc.summary.revision,
                actor: clean_actor,
                kind,
                transaction: applied_tx,
            },
            can_undo: !doc.undo_stack.is_empty(),
            can_redo: !doc.redo_stack.is_empty(),
        };

        self.processed_requests.insert(
            request_id.to_owned(),
            ProcessedRequestRecord {
                doc_id: doc_id.to_owned(),
                fingerprint,
                result: result.clone(),
            },
        );
        Ok(result)
    }
}
