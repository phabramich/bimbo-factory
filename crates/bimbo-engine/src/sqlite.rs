use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use bimbo_schema::{
    apply_patch, collect_touched_ids, compute_inverse_patch, is_valid_sha256_hex, validate_model,
    BimboModel, Entity, PatchError, PatchTransaction,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::error::EngineError;
use crate::store::{
    check_request_id, collect_referenced_asset_sha256s, fingerprint_commit, fingerprint_undo_redo,
    normalize_actor, now_ms, resolve_doc_id, validate_and_hash_asset, validate_doc_name,
    DocumentStore, ProcessedRequestRecord,
};
use crate::types::{
    AssetBlob, ChangeSet, CommitMetadata, CommitResult, DocumentSummary, RejectCode, RevisionKind,
    RevisionRecord,
};

const SCHEMA_VERSION: i32 = 2;
const SNAPSHOT_CACHE_LIMIT: usize = 32;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS document (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  revision INTEGER NOT NULL,
  format TEXT NOT NULL,
  version TEXT NOT NULL,
  roots_json TEXT NOT NULL,
  undo_stack_json TEXT NOT NULL,
  redo_stack_json TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS entity (
  doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
  entity_id TEXT NOT NULL,
  entity_type TEXT NOT NULL,
  parent_id TEXT,
  data_json TEXT NOT NULL,
  PRIMARY KEY (doc_id, entity_id)
);
CREATE INDEX IF NOT EXISTS idx_entity_doc_type ON entity(doc_id, entity_type);
CREATE INDEX IF NOT EXISTS idx_entity_doc_parent ON entity(doc_id, parent_id);

CREATE TABLE IF NOT EXISTS processed_request (
  request_id TEXT PRIMARY KEY,
  doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
  fingerprint TEXT NOT NULL,
  response_json TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS revision_log (
  doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
  revision INTEGER NOT NULL,
  request_id TEXT NOT NULL UNIQUE,
  base_revision INTEGER NOT NULL,
  actor TEXT NOT NULL,
  kind TEXT NOT NULL,
  target_revision INTEGER,
  forward_patch_json TEXT NOT NULL,
  inverse_patch_json TEXT NOT NULL,
  intent_json TEXT,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (doc_id, revision)
);

CREATE TABLE IF NOT EXISTS assets (
  sha256 TEXT PRIMARY KEY,
  format TEXT NOT NULL,
  byte_len INTEGER NOT NULL,
  data BLOB NOT NULL,
  created_at TEXT NOT NULL
);
"#;

struct DocHead {
    name: String,
    revision: u64,
    format: String,
    version: String,
    roots_json: String,
    undo_stack: Vec<u64>,
    redo_stack: Vec<u64>,
}

pub struct SqliteStore {
    conn: Connection,
    snapshots: SnapshotCache,
}

#[derive(Default)]
struct SnapshotCache {
    data_version: Option<i64>,
    cache: BTreeMap<String, BimboModel>,
    cache_order: VecDeque<String>,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| EngineError::Storage(e.to_string()))?;
            }
        }
        let conn = Connection::open(path_ref)?;
        Self::init_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, EngineError> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn)
    }

    fn init_connection(conn: Connection) -> Result<Self, EngineError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;",
        )?;

        let user_version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if user_version != 0 && user_version != 1 && user_version != SCHEMA_VERSION {
            return Err(EngineError::Storage(format!(
                "unsupported SQLite schema version: {user_version}"
            )));
        }
        if user_version == 0 {
            let existing: Option<i32> = conn
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name IN ('document', 'entity', 'processed_request', 'revision_log') LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            if existing.is_some() {
                return Err(EngineError::Storage(
                    "SQLite database has unversioned schema tables".to_owned(),
                ));
            }
        }

        conn.execute_batch(SCHEMA_SQL)?;
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;

        Ok(Self {
            conn,
            snapshots: SnapshotCache::default(),
        })
    }
}

impl SnapshotCache {
    fn get(&mut self, conn: &Connection, doc_id: &str) -> Result<Option<BimboModel>, EngineError> {
        // A CLI or MCP connection may have edited, deleted or even re-created
        // a document at the same revision. Local commits refresh entries directly.
        let version: i64 = conn.query_row("PRAGMA data_version", [], |row| row.get(0))?;
        if self.data_version != Some(version) {
            self.cache.clear();
            self.cache_order.clear();
            self.data_version = Some(version);
        }
        Ok(self.cache.get(doc_id).cloned())
    }

    fn touch_cache(&mut self, doc_id: &str, snapshot: BimboModel) {
        self.cache.insert(doc_id.to_owned(), snapshot);
        self.cache_order.retain(|id| id != doc_id);
        self.cache_order.push_back(doc_id.to_owned());
        while self.cache_order.len() > SNAPSHOT_CACHE_LIMIT {
            if let Some(evicted) = self.cache_order.pop_front() {
                self.cache.remove(&evicted);
            }
        }
    }

    fn evict_cache(&mut self, doc_id: &str) {
        self.cache.remove(doc_id);
        self.cache_order.retain(|id| id != doc_id);
    }
}

impl SqliteStore {
    fn read_doc_head(tx: &Transaction<'_>, doc_id: &str) -> Result<Option<DocHead>, EngineError> {
        let row: Option<(String, i64, String, String, String, String, String)> = tx
            .query_row(
                "SELECT name, revision, format, version, roots_json, undo_stack_json, redo_stack_json FROM document WHERE id = ?1",
                params![doc_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;

        let Some((name, revision, format, version, roots_json, undo_json, redo_json)) = row else {
            return Ok(None);
        };
        let rev_u64 = u64::try_from(revision)
            .map_err(|_| EngineError::Storage(format!("negative revision {revision}")))?;
        let undo_stack: Vec<u64> = serde_json::from_str(&undo_json)?;
        let redo_stack: Vec<u64> = serde_json::from_str(&redo_json)?;
        Ok(Some(DocHead {
            name,
            revision: rev_u64,
            format,
            version,
            roots_json,
            undo_stack,
            redo_stack,
        }))
    }

    fn load_model_in_tx(
        tx: &Transaction<'_>,
        doc_id: &str,
        head: &DocHead,
    ) -> Result<BimboModel, EngineError> {
        let roots: Vec<String> = serde_json::from_str(&head.roots_json)?;
        let mut stmt = tx.prepare(
            "SELECT entity_id, data_json FROM entity WHERE doc_id = ?1 ORDER BY entity_id",
        )?;
        let rows = stmt.query_map(params![doc_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;

        let mut entities = BTreeMap::new();
        for row in rows {
            let (entity_id, data_json) = row?;
            let entity: Entity = serde_json::from_str(&data_json)?;
            entities.insert(entity_id, Arc::new(entity));
        }
        Ok(BimboModel {
            format: head.format.clone(),
            version: head.version.clone(),
            revision: head.revision,
            roots,
            entities,
        })
    }

    fn check_idempotency_in_tx(
        tx: &Transaction<'_>,
        request_id: &str,
        doc_id: &str,
        fingerprint: &str,
    ) -> Result<Option<CommitResult>, EngineError> {
        let row: Option<(String, String, String)> = tx
            .query_row(
                "SELECT doc_id, fingerprint, response_json FROM processed_request WHERE request_id = ?1",
                params![request_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let Some((cached_doc_id, cached_fp, response_json)) = row else {
            return Ok(None);
        };
        if cached_doc_id != doc_id || cached_fp != fingerprint {
            return Ok(Some(CommitResult::Rejected {
                code: RejectCode::RequestIdConflict,
                message: format!("requestId '{request_id}' already used with a different payload"),
                errors: Vec::new(),
            }));
        }
        let rec: ProcessedRequestRecord = serde_json::from_str(&response_json)?;
        Ok(Some(rec.result))
    }

    fn write_entity_rows(
        tx: &Transaction<'_>,
        doc_id: &str,
        model: &BimboModel,
        entity_ids: impl IntoIterator<Item = String>,
    ) -> Result<(), EngineError> {
        let mut upsert = tx.prepare_cached(
            "INSERT INTO entity (doc_id, entity_id, entity_type, parent_id, data_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(doc_id, entity_id) DO UPDATE SET
               entity_type = excluded.entity_type,
               parent_id = excluded.parent_id,
               data_json = excluded.data_json",
        )?;
        let mut delete =
            tx.prepare_cached("DELETE FROM entity WHERE doc_id = ?1 AND entity_id = ?2")?;

        for entity_id in entity_ids {
            if let Some(entity) = model.entities.get(&entity_id) {
                let entity_type = format!("{:?}", entity.entity_type());
                let data_json = serde_json::to_string(entity.as_ref())?;
                upsert.execute(params![
                    doc_id,
                    entity_id,
                    entity_type,
                    entity.parent(),
                    data_json
                ])?;
            } else {
                delete.execute(params![doc_id, entity_id])?;
            }
        }
        Ok(())
    }

    fn insert_document_snapshot(
        &mut self,
        id: String,
        name: String,
        model: BimboModel,
    ) -> Result<DocumentSummary, EngineError> {
        let ts = now_ms();
        let rev_i64 = i64::try_from(model.revision)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let roots_json = serde_json::to_string(&model.roots)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: Option<i32> = tx
            .query_row("SELECT 1 FROM document WHERE id = ?1", params![&id], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_some() {
            return Err(EngineError::DocumentAlreadyExists(id));
        }

        tx.execute(
            "INSERT INTO document (id, name, revision, format, version, roots_json, undo_stack_json, redo_stack_json, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', '[]', ?7, ?8)",
            params![&id, &name, rev_i64, &model.format, &model.version, &roots_json, ts, ts],
        )?;

        let all_ids: Vec<String> = model.entities.keys().cloned().collect();
        Self::write_entity_rows(&tx, &id, &model, all_ids)?;
        tx.commit()?;

        let summary = DocumentSummary {
            id: id.clone(),
            name,
            revision: model.revision,
            entity_count: model.entities.len(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        self.snapshots.touch_cache(&id, model);
        Ok(summary)
    }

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

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        if let Some(cached) = Self::check_idempotency_in_tx(&tx, request_id, doc_id, &fingerprint)?
        {
            return Ok(cached);
        }

        let Some(mut head) = Self::read_doc_head(&tx, doc_id)? else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };

        if base_revision != head.revision {
            return Ok(CommitResult::Conflict {
                current_revision: head.revision,
            });
        }

        let target_rev = match kind {
            RevisionKind::Undo => match head.undo_stack.last().copied() {
                Some(r) => r,
                None => {
                    return Ok(CommitResult::Rejected {
                        code: RejectCode::NothingToUndo,
                        message: "undo stack is empty".to_owned(),
                        errors: Vec::new(),
                    });
                }
            },
            RevisionKind::Redo => match head.redo_stack.last().copied() {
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

        let target_rev_i64 = i64::try_from(target_rev)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let patch_col = match kind {
            RevisionKind::Undo => "inverse_patch_json",
            RevisionKind::Redo | RevisionKind::Commit => "forward_patch_json",
        };
        let query =
            format!("SELECT {patch_col} FROM revision_log WHERE doc_id = ?1 AND revision = ?2");
        let patch_json: Option<String> = tx
            .query_row(&query, params![doc_id, target_rev_i64], |r| r.get(0))
            .optional()?;
        let Some(patch_json) = patch_json else {
            return Err(EngineError::Storage(format!(
                "missing revision {target_rev} referenced by history stack"
            )));
        };

        let mut applied_tx: PatchTransaction = serde_json::from_str(&patch_json)?;
        applied_tx.id = request_id.to_owned();
        applied_tx.base_revision = head.revision;

        let snapshot = match self.snapshots.get(&tx, doc_id)? {
            Some(cached) if cached.revision == head.revision => cached,
            _ => Self::load_model_in_tx(&tx, doc_id, &head)?,
        };

        let next = match apply_patch(&snapshot, &applied_tx) {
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
            &snapshot,
            &applied_tx,
            format!("{request_id}:inv"),
            next.revision,
        );

        match kind {
            RevisionKind::Undo => {
                head.undo_stack.pop();
                head.redo_stack.push(target_rev);
            }
            RevisionKind::Redo => {
                head.redo_stack.pop();
                head.undo_stack.push(target_rev);
            }
            RevisionKind::Commit => {}
        }

        let next_name = next
            .root_site()
            .map(|s| s.name.clone())
            .unwrap_or(head.name);
        let next_rev_i64 = i64::try_from(next.revision)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let base_rev_i64 = i64::try_from(base_revision)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let roots_json = serde_json::to_string(&next.roots)?;
        let undo_json = serde_json::to_string(&head.undo_stack)?;
        let redo_json = serde_json::to_string(&head.redo_stack)?;
        let ts = now_ms();

        let updated = tx.execute(
            "UPDATE document
             SET name = ?1, revision = ?2, format = ?3, version = ?4, roots_json = ?5,
                 undo_stack_json = ?6, redo_stack_json = ?7, updated_at_ms = ?8
             WHERE id = ?9 AND revision = ?10",
            params![
                next_name,
                next_rev_i64,
                &next.format,
                &next.version,
                roots_json,
                undo_json,
                redo_json,
                ts,
                doc_id,
                base_rev_i64,
            ],
        )?;
        if updated != 1 {
            return Ok(CommitResult::Conflict {
                current_revision: head.revision,
            });
        }

        let touched = collect_touched_ids(&applied_tx.ops);
        Self::write_entity_rows(&tx, doc_id, &next, touched)?;

        let clean_actor = normalize_actor(actor);
        let result = CommitResult::Committed {
            change_set: ChangeSet {
                doc_id: doc_id.to_owned(),
                request_id: request_id.to_owned(),
                revision: next.revision,
                actor: clean_actor.clone(),
                kind,
                transaction: applied_tx.clone(),
            },
            can_undo: !head.undo_stack.is_empty(),
            can_redo: !head.redo_stack.is_empty(),
        };

        let processed_json = serde_json::to_string(&ProcessedRequestRecord {
            doc_id: doc_id.to_owned(),
            fingerprint: fingerprint.clone(),
            result: result.clone(),
        })?;
        tx.execute(
            "INSERT INTO processed_request (request_id, doc_id, fingerprint, response_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![request_id, doc_id, fingerprint, processed_json, ts],
        )?;

        let forward_json = serde_json::to_string(&applied_tx)?;
        let inverse_json = serde_json::to_string(&inverse)?;
        tx.execute(
            "INSERT INTO revision_log (doc_id, revision, request_id, base_revision, actor, kind, target_revision, forward_patch_json, inverse_patch_json, intent_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10)",
            params![
                doc_id,
                next_rev_i64,
                request_id,
                base_rev_i64,
                clean_actor,
                kind.as_str(),
                target_rev_i64,
                forward_json,
                inverse_json,
                ts,
            ],
        )?;

        tx.commit()?;
        self.snapshots.touch_cache(doc_id, next);
        Ok(result)
    }
}

impl DocumentStore for SqliteStore {
    fn list_documents(&mut self) -> Result<Vec<DocumentSummary>, EngineError> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id, d.name, d.revision,
                    (SELECT COUNT(*) FROM entity e WHERE e.doc_id = d.id) AS entity_count,
                    d.created_at_ms, d.updated_at_ms
             FROM document d
             ORDER BY d.name, d.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, revision, count, created_at_ms, updated_at_ms) = row?;
            out.push(DocumentSummary {
                id,
                name,
                revision: u64::try_from(revision).unwrap_or(0),
                entity_count: usize::try_from(count).unwrap_or(0),
                created_at_ms,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    fn create_document(
        &mut self,
        doc_id: Option<String>,
        name: &str,
    ) -> Result<DocumentSummary, EngineError> {
        let id = resolve_doc_id(doc_id)?;
        let clean_name = validate_doc_name(name)?;
        let model = BimboModel::empty_site("site:main", &clean_name);
        validate_model(&model).map_err(EngineError::Validation)?;
        self.insert_document_snapshot(id, clean_name, model)
    }

    fn delete_document(&mut self, doc_id: &str) -> Result<(), EngineError> {
        let deleted = self
            .conn
            .execute("DELETE FROM document WHERE id = ?1", params![doc_id])?;
        if deleted == 0 {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        }
        self.snapshots.evict_cache(doc_id);
        Ok(())
    }

    fn delete_document_at_revision(
        &mut self,
        doc_id: &str,
        revision: u64,
    ) -> Result<bool, EngineError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let deleted = tx.execute(
            "DELETE FROM document WHERE id = ?1 AND revision = ?2",
            params![doc_id, revision],
        )?;
        if deleted == 0 && Self::read_doc_head(&tx, doc_id)?.is_none() {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        }
        tx.commit()?;
        self.snapshots.evict_cache(doc_id);
        Ok(deleted != 0)
    }

    fn get_snapshot(&mut self, doc_id: &str) -> Result<BimboModel, EngineError> {
        if let Some(cached) = self.snapshots.get(&self.conn, doc_id)? {
            return Ok(cached);
        }
        let tx = self.conn.transaction()?;
        let Some(head) = Self::read_doc_head(&tx, doc_id)? else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };
        let model = Self::load_model_in_tx(&tx, doc_id, &head)?;
        tx.commit()?;
        self.snapshots.touch_cache(doc_id, model.clone());
        Ok(model)
    }

    fn import_model(
        &mut self,
        doc_id: Option<String>,
        model: BimboModel,
    ) -> Result<DocumentSummary, EngineError> {
        let id = resolve_doc_id(doc_id)?;
        validate_model(&model).map_err(EngineError::Validation)?;
        let name = model
            .root_site()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.clone());
        self.insert_document_snapshot(id, name, model)
    }

    fn commit_patch(
        &mut self,
        doc_id: &str,
        request_id: &str,
        tx_patch: PatchTransaction,
        meta: CommitMetadata,
    ) -> Result<CommitResult, EngineError> {
        if let Some(rej) = check_request_id(request_id) {
            return Ok(rej);
        }
        let fingerprint = fingerprint_commit(doc_id, &tx_patch)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        if let Some(cached) = Self::check_idempotency_in_tx(&tx, request_id, doc_id, &fingerprint)?
        {
            return Ok(cached);
        }

        let Some(mut head) = Self::read_doc_head(&tx, doc_id)? else {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        };

        if tx_patch.base_revision != head.revision {
            return Ok(CommitResult::Conflict {
                current_revision: head.revision,
            });
        }

        let snapshot = match self.snapshots.get(&tx, doc_id)? {
            Some(cached) if cached.revision == head.revision => cached,
            _ => Self::load_model_in_tx(&tx, doc_id, &head)?,
        };

        let next = match apply_patch(&snapshot, &tx_patch) {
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
            &snapshot,
            &tx_patch,
            format!("{request_id}:inv"),
            next.revision,
        );

        head.undo_stack.push(next.revision);
        head.redo_stack.clear();

        let next_name = next
            .root_site()
            .map(|s| s.name.clone())
            .unwrap_or(head.name);
        let next_rev_i64 = i64::try_from(next.revision)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let base_rev_i64 = i64::try_from(tx_patch.base_revision)
            .map_err(|_| EngineError::Storage("revision overflow".to_owned()))?;
        let roots_json = serde_json::to_string(&next.roots)?;
        let undo_json = serde_json::to_string(&head.undo_stack)?;
        let redo_json = serde_json::to_string(&head.redo_stack)?;
        let ts = now_ms();

        let updated = tx.execute(
            "UPDATE document
             SET name = ?1, revision = ?2, format = ?3, version = ?4, roots_json = ?5,
                 undo_stack_json = ?6, redo_stack_json = ?7, updated_at_ms = ?8
             WHERE id = ?9 AND revision = ?10",
            params![
                next_name,
                next_rev_i64,
                &next.format,
                &next.version,
                roots_json,
                undo_json,
                redo_json,
                ts,
                doc_id,
                base_rev_i64,
            ],
        )?;
        if updated != 1 {
            return Ok(CommitResult::Conflict {
                current_revision: head.revision,
            });
        }

        let touched = collect_touched_ids(&tx_patch.ops);
        Self::write_entity_rows(&tx, doc_id, &next, touched)?;

        let actor = normalize_actor(&meta.actor);
        let result = CommitResult::Committed {
            change_set: ChangeSet {
                doc_id: doc_id.to_owned(),
                request_id: request_id.to_owned(),
                revision: next.revision,
                actor: actor.clone(),
                kind: RevisionKind::Commit,
                transaction: tx_patch.clone(),
            },
            can_undo: !head.undo_stack.is_empty(),
            can_redo: !head.redo_stack.is_empty(),
        };

        let processed_json = serde_json::to_string(&ProcessedRequestRecord {
            doc_id: doc_id.to_owned(),
            fingerprint: fingerprint.clone(),
            result: result.clone(),
        })?;
        tx.execute(
            "INSERT INTO processed_request (request_id, doc_id, fingerprint, response_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![request_id, doc_id, fingerprint, processed_json, ts],
        )?;

        let forward_json = serde_json::to_string(&tx_patch)?;
        let inverse_json = serde_json::to_string(&inverse)?;
        let intent_json: Option<String> = match &meta.intent_json {
            Some(v) => Some(serde_json::to_string(v)?),
            None => None,
        };
        tx.execute(
            "INSERT INTO revision_log (doc_id, revision, request_id, base_revision, actor, kind, target_revision, forward_patch_json, inverse_patch_json, intent_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, ?9, ?10)",
            params![
                doc_id,
                next_rev_i64,
                request_id,
                base_rev_i64,
                actor,
                RevisionKind::Commit.as_str(),
                forward_json,
                inverse_json,
                intent_json,
                ts,
            ],
        )?;

        tx.commit()?;
        self.snapshots.touch_cache(doc_id, next);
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
        let exists: Option<i32> = self
            .conn
            .query_row(
                "SELECT 1 FROM document WHERE id = ?1",
                params![doc_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(EngineError::DocumentNotFound(doc_id.to_owned()));
        }

        let min_rev_i64 = since_revision
            .map(|r| i64::try_from(r.saturating_add(1)).unwrap_or(i64::MAX))
            .unwrap_or(0);
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);

        let mut stmt = self.conn.prepare(
            "SELECT revision, request_id, base_revision, actor, kind, target_revision,
                    forward_patch_json, inverse_patch_json, intent_json, created_at_ms
             FROM revision_log
             WHERE doc_id = ?1 AND revision >= ?2
             ORDER BY revision ASC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![doc_id, min_rev_i64, limit_i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, i64>(9)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                rev,
                request_id,
                base_rev,
                actor,
                kind_str,
                target_rev,
                fwd_json,
                inv_json,
                intent_str,
                created_at_ms,
            ) = row?;
            let kind = RevisionKind::parse(&kind_str).ok_or_else(|| {
                EngineError::Storage(format!("unknown revision kind '{kind_str}'"))
            })?;
            let forward_patch: PatchTransaction = serde_json::from_str(&fwd_json)?;
            let inverse_patch: PatchTransaction = serde_json::from_str(&inv_json)?;
            let intent_json: Option<Value> = match intent_str {
                Some(s) => Some(serde_json::from_str(&s)?),
                None => None,
            };
            out.push(RevisionRecord {
                doc_id: doc_id.to_owned(),
                revision: u64::try_from(rev).unwrap_or(0),
                request_id,
                base_revision: u64::try_from(base_rev).unwrap_or(0),
                actor,
                kind,
                target_revision: target_rev.and_then(|v| u64::try_from(v).ok()),
                forward_patch,
                inverse_patch,
                intent_json,
                created_at_ms,
            });
        }
        Ok(out)
    }

    fn put_asset(&mut self, format: &str, bytes: &[u8]) -> Result<String, EngineError> {
        let (sha256, clean_fmt) = validate_and_hash_asset(format, bytes)?;
        let byte_len = i64::try_from(bytes.len())
            .map_err(|_| EngineError::InvalidArgument("asset length overflow".to_owned()))?;
        let created_at = now_ms().to_string();
        self.conn.execute(
            "INSERT OR IGNORE INTO assets (sha256, format, byte_len, data, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![sha256, clean_fmt, byte_len, bytes, created_at],
        )?;
        Ok(sha256)
    }

    fn get_asset(&mut self, sha256: &str) -> Result<Option<AssetBlob>, EngineError> {
        let key = sha256.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&key) {
            return Ok(None);
        }
        let row: Option<(String, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT format, data FROM assets WHERE sha256 = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(format, data)| AssetBlob {
            sha256: key,
            format,
            data,
        }))
    }

    fn has_asset(&mut self, sha256: &str) -> Result<bool, EngineError> {
        let key = sha256.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&key) {
            return Ok(false);
        }
        let exists: Option<i32> = self
            .conn
            .query_row(
                "SELECT 1 FROM assets WHERE sha256 = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    fn gc_unreferenced_assets(&mut self) -> Result<usize, EngineError> {
        let doc_ids: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT id FROM document")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut referenced = BTreeSet::new();
        for doc_id in doc_ids {
            let snapshot = self.get_snapshot(&doc_id)?;
            referenced.extend(collect_referenced_asset_sha256s(&snapshot));
        }

        let stored: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT sha256 FROM assets")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut deleted = 0usize;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for sha in stored {
            if !referenced.contains(&sha) {
                deleted += tx.execute("DELETE FROM assets WHERE sha256 = ?1", params![sha])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }
}
