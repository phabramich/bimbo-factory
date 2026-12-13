use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use bimbo_schema::{BimboModel, ModelLinkEntity, PatchTransaction};

use crate::clash::{detect_clashes, trace_mep_system, ClashReport, MepSystemTrace};
use crate::error::EngineError;
use crate::query::{
    build_summary_view, compute_quantities, list_model_links, run_inspect, run_query,
    DocumentSummaryView, EntityQuery, InspectOptions, InspectResult, QuantityReport, QueryResult,
};
use crate::sqlite::SqliteStore;
use crate::store::{collect_referenced_asset_sha256s, DocumentStore, MemoryStore};
use crate::types::{AssetBlob, CommitMetadata, CommitResult, DocumentSummary, RevisionRecord};

pub struct BimEngine {
    store: Mutex<Box<dyn DocumentStore>>,
}

impl BimEngine {
    pub fn in_memory() -> Self {
        Self {
            store: Mutex::new(Box::new(MemoryStore::new())),
        }
    }

    pub fn open_sqlite(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let store = SqliteStore::open(path)?;
        Ok(Self {
            store: Mutex::new(Box::new(store)),
        })
    }

    pub fn open_sqlite_in_memory() -> Result<Self, EngineError> {
        let store = SqliteStore::open_in_memory()?;
        Ok(Self {
            store: Mutex::new(Box::new(store)),
        })
    }

    fn lock_store(&self) -> Result<MutexGuard<'_, Box<dyn DocumentStore>>, EngineError> {
        self.store
            .lock()
            .map_err(|_| EngineError::Storage("engine store mutex poisoned".to_owned()))
    }

    pub fn list_documents(&self) -> Result<Vec<DocumentSummary>, EngineError> {
        self.lock_store()?.list_documents()
    }

    pub fn create_document(
        &self,
        doc_id: Option<String>,
        name: &str,
    ) -> Result<DocumentSummary, EngineError> {
        self.lock_store()?.create_document(doc_id, name)
    }

    pub fn delete_document(&self, doc_id: &str) -> Result<(), EngineError> {
        self.lock_store()?.delete_document(doc_id)
    }

    /// Delete only the version that the caller inspected. False on a stale revision.
    pub fn delete_document_at_revision(
        &self,
        doc_id: &str,
        revision: u64,
    ) -> Result<bool, EngineError> {
        self.lock_store()?
            .delete_document_at_revision(doc_id, revision)
    }

    pub fn get_snapshot(&self, doc_id: &str) -> Result<BimboModel, EngineError> {
        self.lock_store()?.get_snapshot(doc_id)
    }

    pub fn export_json(&self, doc_id: &str, pretty: bool) -> Result<String, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        let json = if pretty {
            serde_json::to_string_pretty(&snapshot)?
        } else {
            serde_json::to_string(&snapshot)?
        };
        Ok(json)
    }

    pub fn import_json(
        &self,
        doc_id: Option<String>,
        json: &str,
    ) -> Result<DocumentSummary, EngineError> {
        self.import_json_with_migration(doc_id, json, false)
    }

    pub fn import_json_with_migration(
        &self,
        doc_id: Option<String>,
        json: &str,
        auto_migrate: bool,
    ) -> Result<DocumentSummary, EngineError> {
        let model: BimboModel = if auto_migrate {
            let val: serde_json::Value = serde_json::from_str(json)?;
            let version = val
                .get("version")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if matches!(version, "0.1.0" | "0.2.0" | "0.3.0" | "0.4.0") {
                bimbo_schema::migrate_to_current(val)?
            } else {
                serde_json::from_value(val)?
            }
        } else {
            serde_json::from_str(json)?
        };
        self.lock_store()?.import_model(doc_id, model)
    }

    pub fn import_model(
        &self,
        doc_id: Option<String>,
        model: BimboModel,
    ) -> Result<DocumentSummary, EngineError> {
        self.lock_store()?.import_model(doc_id, model)
    }

    pub fn commit_patch(
        &self,
        doc_id: &str,
        request_id: &str,
        tx: PatchTransaction,
        meta: CommitMetadata,
    ) -> Result<CommitResult, EngineError> {
        self.lock_store()?
            .commit_patch(doc_id, request_id, tx, meta)
    }

    pub fn undo(
        &self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError> {
        self.lock_store()?
            .undo(doc_id, request_id, base_revision, actor)
    }

    pub fn redo(
        &self,
        doc_id: &str,
        request_id: &str,
        base_revision: u64,
        actor: &str,
    ) -> Result<CommitResult, EngineError> {
        self.lock_store()?
            .redo(doc_id, request_id, base_revision, actor)
    }

    pub fn revision_log(
        &self,
        doc_id: &str,
        since_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<RevisionRecord>, EngineError> {
        self.lock_store()?
            .revision_log(doc_id, since_revision, limit)
    }

    /// Reads the current snapshot and complete revision-log tail in one store lock.
    ///
    /// This is required for incremental projections: taking the snapshot and log in separate
    /// engine calls could interleave with another commit and produce an inconsistent diff range.
    pub fn snapshot_with_revision_log_since(
        &self,
        doc_id: &str,
        since_revision: u64,
    ) -> Result<(BimboModel, Vec<RevisionRecord>), EngineError> {
        let mut store = self.lock_store()?;
        let snapshot = store.get_snapshot(doc_id)?;
        let records = store.revision_log(doc_id, Some(since_revision), usize::MAX)?;
        Ok((snapshot, records))
    }

    pub fn summary(&self, doc_id: &str) -> Result<DocumentSummaryView, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(build_summary_view(doc_id, &snapshot))
    }

    pub fn query(&self, doc_id: &str, q: &EntityQuery) -> Result<QueryResult, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(run_query(&snapshot, q))
    }

    pub fn inspect(
        &self,
        doc_id: &str,
        entity_id: &str,
        opts: &InspectOptions,
    ) -> Result<Option<InspectResult>, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(run_inspect(&snapshot, entity_id, opts))
    }

    pub fn put_asset(&self, format: &str, bytes: &[u8]) -> Result<String, EngineError> {
        self.lock_store()?.put_asset(format, bytes)
    }

    pub fn get_asset(&self, sha256: &str) -> Result<Option<AssetBlob>, EngineError> {
        self.lock_store()?.get_asset(sha256)
    }

    pub fn find_missing_assets(&self, model: &BimboModel) -> Result<Vec<String>, EngineError> {
        let referenced = collect_referenced_asset_sha256s(model);
        let mut store = self.lock_store()?;
        let mut missing = Vec::new();
        for sha in referenced {
            if !store.has_asset(&sha)? {
                missing.push(sha);
            }
        }
        Ok(missing)
    }

    pub fn find_missing_assets_for_doc(&self, doc_id: &str) -> Result<Vec<String>, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        self.find_missing_assets(&snapshot)
    }

    pub fn gc_unreferenced_assets(&self) -> Result<usize, EngineError> {
        self.lock_store()?.gc_unreferenced_assets()
    }

    pub fn detect_clashes(
        &self,
        doc_id: &str,
        clearance_m: f64,
    ) -> Result<Vec<ClashReport>, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(detect_clashes(&snapshot, clearance_m))
    }

    pub fn trace_mep_system(
        &self,
        doc_id: &str,
        system_id: &str,
    ) -> Result<MepSystemTrace, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        trace_mep_system(&snapshot, system_id)
    }

    pub fn list_model_links(&self, doc_id: &str) -> Result<Vec<ModelLinkEntity>, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(list_model_links(&snapshot))
    }

    pub fn compute_quantities(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<QuantityReport, EngineError> {
        let snapshot = self.get_snapshot(doc_id)?;
        Ok(compute_quantities(doc_id, &snapshot, as_of_phase_id))
    }
}
