use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use bimbo_engine::{BimEngine, CommitMetadata, CommitResult};
use bimbo_schema::{collect_touched_ids, BimboModel};
use bimbo_server::WsHub;
use factory_gates::run_mr_pipeline;
use factory_vcs::{
    diff_models, model_diff_to_patch, DirtyStatus, MergeRequestRecord, VcsError, VcsStore,
};
use uuid::Uuid;

use crate::error::FactoryApiError;

#[derive(Clone)]
pub struct FactoryState {
    pub vcs: Arc<Mutex<VcsStore>>,
    pub engine: Arc<BimEngine>,
    pub ws_hub: WsHub,
}

impl FactoryState {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, FactoryApiError> {
        let dir = data_dir.as_ref();
        std::fs::create_dir_all(dir)
            .map_err(|e| VcsError::Storage(format!("failed to create data dir: {e}")))?;
        let vcs = VcsStore::open(dir.join("factory.sqlite"))?;
        let engine = BimEngine::open_sqlite(dir.join("workspaces.sqlite"))?;
        let state = Self {
            vcs: Arc::new(Mutex::new(vcs)),
            engine: Arc::new(engine),
            ws_hub: WsHub::new(),
        };
        state.sync_all_branch_workspaces()?;
        Ok(state)
    }

    pub fn in_memory() -> Result<Self, FactoryApiError> {
        let vcs = VcsStore::open_in_memory()?;
        let engine = BimEngine::in_memory();
        Ok(Self {
            vcs: Arc::new(Mutex::new(vcs)),
            engine: Arc::new(engine),
            ws_hub: WsHub::new(),
        })
    }

    pub fn lock_vcs(&self) -> Result<MutexGuard<'_, VcsStore>, FactoryApiError> {
        self.vcs
            .lock()
            .map_err(|_| VcsError::Storage("VCS mutex poisoned".to_owned()).into())
    }

    pub fn sync_all_branch_workspaces(&self) -> Result<(), FactoryApiError> {
        let repos = self.lock_vcs()?.list_repos()?;
        for repo in repos {
            let branches = self.lock_vcs()?.list_branches(&repo.id)?;
            for branch in branches {
                if self.engine.get_snapshot(&branch.workspace_doc_id).is_err() {
                    let model = self.lock_vcs()?.load_model(&repo.id, &branch.head_commit)?;
                    self.engine
                        .import_model(Some(branch.workspace_doc_id.clone()), model)?;
                }
            }
        }
        Ok(())
    }

    pub fn ensure_branch_workspace(
        &self,
        repo_id: &str,
        head_commit: &str,
        workspace_doc_id: &str,
    ) -> Result<BimboModel, FactoryApiError> {
        match self.engine.get_snapshot(workspace_doc_id) {
            Ok(model) => Ok(model),
            Err(_) => {
                let model = self.lock_vcs()?.load_model(repo_id, head_commit)?;
                self.engine
                    .import_model(Some(workspace_doc_id.to_owned()), model.clone())?;
                Ok(model)
            }
        }
    }

    pub fn branch_dirty_status(
        &self,
        repo_id: &str,
        head_commit: &str,
        workspace_doc_id: &str,
    ) -> Result<DirtyStatus, FactoryApiError> {
        let committed = self.lock_vcs()?.load_model(repo_id, head_commit)?;
        let live = self.ensure_branch_workspace(repo_id, head_commit, workspace_doc_id)?;
        let diff = diff_models(
            &committed,
            &live,
            Some(head_commit.to_owned()),
            "live".to_owned(),
        )?;
        Ok(DirtyStatus {
            is_dirty: diff.summary.added > 0
                || diff.summary.modified > 0
                || diff.summary.deleted > 0,
            added: diff.summary.added,
            modified: diff.summary.modified,
            deleted: diff.summary.deleted,
            live_revision: live.revision,
        })
    }

    pub fn sync_workspace_to_model(
        &self,
        doc_id: &str,
        target_model: &BimboModel,
        actor: &str,
    ) -> Result<(), FactoryApiError> {
        match self.engine.get_snapshot(doc_id) {
            Ok(live) => {
                let tx_id = format!("sync:{}", Uuid::new_v4());
                let Some(tx) = model_diff_to_patch(&live, target_model, live.revision, &tx_id)
                else {
                    return Ok(());
                };
                let touched: Vec<String> = collect_touched_ids(&tx.ops).into_iter().collect();
                let req_id = format!("req:{}", Uuid::new_v4());
                let result = self.engine.commit_patch(
                    doc_id,
                    &req_id,
                    tx,
                    CommitMetadata {
                        actor: actor.to_owned(),
                        intent_json: None,
                    },
                )?;
                if let CommitResult::Committed { change_set, .. } = result {
                    self.ws_hub
                        .broadcast_change_set(doc_id, &change_set, touched);
                }
                Ok(())
            }
            Err(_) => {
                self.engine
                    .import_model(Some(doc_id.to_owned()), target_model.clone())?;
                Ok(())
            }
        }
    }

    pub fn run_and_store_gates_for_mr(
        &self,
        repo_id: &str,
        mr_number: u64,
    ) -> Result<MergeRequestRecord, FactoryApiError> {
        let (mr, base_model, head_model, standards) = {
            let mut vcs = self.lock_vcs()?;
            let mut mr = vcs.get_mr_by_number(repo_id, mr_number)?;
            let src = vcs.get_branch(repo_id, &mr.source_branch)?;
            let tgt = vcs.get_branch(repo_id, &mr.target_branch)?;
            if mr.base_commit != tgt.head_commit || mr.head_commit != src.head_commit {
                mr = vcs.sync_mr_refs(repo_id, &mr.id, &tgt.head_commit, &src.head_commit)?;
            }
            let base_model = vcs.load_model(repo_id, &mr.base_commit)?;
            let head_model = vcs.load_model(repo_id, &mr.head_commit)?;
            let standards = vcs.get_standards(repo_id)?;
            (mr, base_model, head_model, standards)
        };

        let out = run_mr_pipeline(
            &base_model,
            &head_model,
            Some(mr.base_commit.clone()),
            mr.head_commit.clone(),
            &standards,
        )?;

        let tep_val = serde_json::to_value(&out.tep_diff)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;
        let clash_val = serde_json::to_value(&out.delta_clashes)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;

        {
            let mut vcs = self.lock_vcs()?;
            vcs.save_gate_run(
                &mr.id,
                &mr.base_commit,
                &mr.head_commit,
                out.overall_status,
                &out.gates,
                &tep_val,
                &clash_val,
            )?;
            vcs.sync_bot_threads(&mr.id, &out.bot_threads)?;
        }

        Ok(mr)
    }

    pub fn refresh_open_mrs_for_branch(
        &self,
        repo_id: &str,
        branch_name: &str,
    ) -> Result<(), FactoryApiError> {
        let numbers: Vec<u64> = {
            let vcs = self.lock_vcs()?;
            vcs.list_open_mrs_for_branch(repo_id, branch_name)?
                .into_iter()
                .map(|m| m.number)
                .collect()
        };
        for num in numbers {
            self.run_and_store_gates_for_mr(repo_id, num)?;
        }
        Ok(())
    }
}
