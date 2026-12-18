use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::http::StatusCode;
use bimbo_engine::{
    compute_quantities, dependent_entity_ids, BimEngine, CommitMetadata, CommitResult, EngineError,
};
use bimbo_render_plan::{
    build_render_plan, export_model_to_ifc43, export_render_plan_to_glb, render_storey_svg,
    RenderPlanOptions, SvgOptions,
};
use bimbo_schema::{
    collect_touched_ids, quat_identity, BimboModel, BuildingEntity, BuildingKind, Entity,
    EntityMeta, FamilyInstanceEntity, FamilyTypeEntity, HostPlacement, MaterialEntity, Placement2,
    Placement3, StoreyEntity, StoreyKind, ValidationError,
};
use bimbo_server::{BinaryPayloadCache, WsHub};
use factory_gates::{compute_tep_diff, run_mr_pipeline};
use factory_vcs::{
    default_family_records, diff_models, evaluate_family, find_lca, model_diff_to_patch,
    three_way_merge, ArtifactKind, BranchRecord, BuildArtifactRecord, ConflictChoice, DirtyStatus,
    EvaluatedFamily, GateRunRecord, GateStatus, MergeConflict, MergeOutcome, MergeRequestRecord,
    MergeRequestStatus, StandardsConfig, VcsError, VcsStore,
};
use uuid::Uuid;

use crate::cache::{
    CachedReviewSnapshot, ReviewSnapshotCache, ReviewSnapshotKey, BMBP_CACHE_MAX_BYTES,
    BMBP_CACHE_MAX_ENTRIES, REVIEW_SNAPSHOT_CACHE_CAPACITY,
};
use crate::error::FactoryApiError;

#[derive(Clone, Debug)]
pub struct MrEvalContext {
    pub mr: MergeRequestRecord,
    pub branches: Option<(BranchRecord, BranchRecord)>,
    pub base_model: Arc<BimboModel>,
    pub eval_head_model: Arc<BimboModel>,
    pub eval_head_label: String,
    pub lca_commit: Option<String>,
    pub conflicts: Vec<MergeConflict>,
    pub merge_validation_errors: Vec<ValidationError>,
    pub evaluation_mode: String,
    pub draft_revision: Option<u64>,
}

#[derive(Clone)]
pub struct FactoryState {
    pub vcs: Arc<Mutex<VcsStore>>,
    pub engine: Arc<BimEngine>,
    pub ws_hub: WsHub,
    pub automatic_checks: bool,
    pub review_cache: Arc<ReviewSnapshotCache>,
    pub bmbp_cache: Arc<BinaryPayloadCache>,
    pub heavy_semaphore: Arc<tokio::sync::Semaphore>,
}

fn default_heavy_semaphore() -> Arc<tokio::sync::Semaphore> {
    let permits = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4);
    Arc::new(tokio::sync::Semaphore::new(permits))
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
            automatic_checks: false,
            review_cache: Arc::new(ReviewSnapshotCache::new(REVIEW_SNAPSHOT_CACHE_CAPACITY)),
            bmbp_cache: Arc::new(BinaryPayloadCache::new(
                BMBP_CACHE_MAX_ENTRIES,
                BMBP_CACHE_MAX_BYTES,
            )),
            heavy_semaphore: default_heavy_semaphore(),
        };
        state.sync_all_branch_workspaces()?;
        state.sync_stored_assets_to_engine()?;
        state.ensure_default_library_seeded()?;
        Ok(state)
    }

    pub fn in_memory() -> Result<Self, FactoryApiError> {
        let vcs = VcsStore::open_in_memory()?;
        let engine = BimEngine::in_memory();
        let state = Self {
            vcs: Arc::new(Mutex::new(vcs)),
            engine: Arc::new(engine),
            ws_hub: WsHub::new(),
            automatic_checks: false,
            review_cache: Arc::new(ReviewSnapshotCache::new(REVIEW_SNAPSHOT_CACHE_CAPACITY)),
            bmbp_cache: Arc::new(BinaryPayloadCache::new(
                BMBP_CACHE_MAX_ENTRIES,
                BMBP_CACHE_MAX_BYTES,
            )),
            heavy_semaphore: default_heavy_semaphore(),
        };
        state.ensure_default_library_seeded()?;
        Ok(state)
    }

    pub fn invalidate_mr_caches(&self, repo_id: &str, mr_number: u64) {
        self.review_cache.invalidate_mr(repo_id, mr_number);
        let prefix = format!("mr:{repo_id}:{mr_number}:");
        self.bmbp_cache.remove_where(|k| k.starts_with(&prefix));
    }

    pub fn invalidate_repo_caches(&self, repo_id: &str) {
        self.review_cache.invalidate_repo(repo_id);
        let mr_prefix = format!("mr:{repo_id}:");
        let commit_prefix = format!("commit:{repo_id}:");
        self.bmbp_cache
            .remove_where(|k| k.starts_with(&mr_prefix) || k.starts_with(&commit_prefix));
    }

    pub fn with_automatic_checks(mut self, enabled: bool) -> Self {
        self.automatic_checks = enabled;
        self
    }

    pub fn lock_vcs(&self) -> Result<MutexGuard<'_, VcsStore>, FactoryApiError> {
        self.vcs
            .lock()
            .map_err(|_| VcsError::Storage("VCS mutex poisoned".to_owned()).into())
    }

    pub fn sync_stored_assets_to_engine(&self) -> Result<(), FactoryApiError> {
        let assets = self.lock_vcs()?.list_factory_assets()?;
        for meta in assets {
            if matches!(meta.format.as_str(), "glb" | "step" | "brep")
                && self.engine.get_asset(&meta.sha256)?.is_none()
            {
                if let Some(blob) = self.lock_vcs()?.get_factory_asset(&meta.sha256)? {
                    let _ = self.engine.put_asset(&meta.format, &blob.data);
                }
            }
        }
        Ok(())
    }

    pub fn ensure_default_library_seeded(&self) -> Result<(), FactoryApiError> {
        for fam in default_family_records() {
            let needs_seed = {
                let vcs = self.lock_vcs()?;
                match vcs.get_family(&fam.id) {
                    Ok(existing) => existing.asset_sha256.is_none(),
                    Err(VcsError::NotFound(_)) => true,
                    Err(err) => return Err(err.into()),
                }
            };
            if !needs_seed {
                continue;
            }
            let saved = {
                let mut vcs = self.lock_vcs()?;
                match vcs.get_family(&fam.id) {
                    Ok(saved) => saved,
                    Err(VcsError::NotFound(_)) => vcs.create_family(&fam)?,
                    Err(e) => return Err(e.into()),
                }
            };
            if saved.asset_sha256.is_none() {
                let eval = evaluate_family(&saved, &BTreeMap::new())?;
                let glb_bytes = build_family_preview_glb(&eval)?;
                let filename = if saved.slug == "hvac-ahu-compact" {
                    "pvu-800-ahu.glb"
                } else {
                    "kitchen-module-default.glb"
                };
                let asset = self.lock_vcs()?.put_factory_asset(
                    filename,
                    &format!("3D-ассет семейства «{}» (по умолчанию)", saved.name),
                    "glb",
                    "model/gltf-binary",
                    &saved.tags,
                    &glb_bytes,
                    "bim-standards-lib",
                )?;
                self.engine.put_asset("glb", &glb_bytes)?;
                self.lock_vcs()?
                    .set_family_asset_sha256(&saved.id, &asset.sha256)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_and_store_artifacts(
        &self,
        repo_id: &str,
        repo_slug: &str,
        commit_hash: &str,
        branch_name: Option<&str>,
        mr_number: Option<u64>,
        run: Option<&GateRunRecord>,
        model: &BimboModel,
        created_by: &str,
    ) -> Result<Vec<BuildArtifactRecord>, FactoryApiError> {
        use factory_vcs::store::BuildFile;
        use serde_json::json;
        let gate_run_id = run.map(|r| r.id.as_str());
        let schema = run
            .and_then(|r| r.gates.iter().find(|g| g.id == "schema"))
            .map(|g| &g.details);
        let mode = schema
            .and_then(|v| v["evaluationMode"].as_str())
            .unwrap_or("commit");
        let tree_hash = if let Some(hash) = schema.and_then(|v| v["treeHash"].as_str()) {
            hash.to_owned()
        } else {
            self.lock_vcs()?.get_commit(repo_id, commit_hash)?.tree_hash
        };
        let short_hash = &tree_hash[..tree_hash.len().min(12)];
        let prefix = format!("{repo_slug}-{mode}-{short_hash}");
        let mut files = Vec::new();
        let mut warnings = Vec::new();
        if mode == "conflictFallback" {
            warnings.push("Конфликт не разрешён. В пакете исходная ветка без слияния.");
        }
        let serialization = |e: serde_json::Error| VcsError::Serialization(e.to_string());
        files.push(BuildFile::new(
            ArtifactKind::Model,
            "Исходная модель BIMbo",
            format!("{prefix}.bimbo.json"),
            "application/json",
            serde_json::to_vec(model).map_err(serialization)?,
        ));
        files.push(BuildFile::new(
            ArtifactKind::RoomsCsv,
            "Экспликация помещений",
            format!("{prefix}-rooms.csv"),
            "text/csv; charset=utf-8",
            crate::schedules::rooms_csv(model)?,
        ));
        files.push(BuildFile::new(
            ArtifactKind::ScheduleCsv,
            "Ведомость элементов и материалов",
            format!("{prefix}-schedule.csv"),
            "text/csv; charset=utf-8",
            bimbo_engine::design::schedule_csv(&bimbo_engine::design::schedule_rows(model, None))
                .into_bytes(),
        ));
        let mut missing = Vec::new();
        for sha in bimbo_engine::collect_referenced_asset_sha256s(model) {
            if let Some(asset) = self.engine.get_asset(&sha)? {
                files.push(BuildFile::new(
                    ArtifactKind::Asset,
                    "Внешний ресурс модели",
                    format!("asset-{sha}.{}", sanitize_filename_part(&asset.format)),
                    "application/octet-stream",
                    asset.data,
                ));
            } else {
                missing.push(sha);
            }
        }
        if !missing.is_empty() {
            warnings.push("Часть ресурсов модели отсутствует в хранилище.");
        }

        let opts_spaces = RenderPlanOptions {
            include_spaces: true,
            include_grid: false,
            ..RenderPlanOptions::default()
        };
        let plan_ifc = build_render_plan(model, &opts_spaces);
        let ifc_text = export_model_to_ifc43(model, &plan_ifc)?;

        let opts_glb = RenderPlanOptions {
            include_grid: false,
            ..RenderPlanOptions::default()
        };
        let plan_glb = build_render_plan(model, &opts_glb);
        let glb_bytes = export_render_plan_to_glb(&plan_glb)?;

        let quantities = compute_quantities(&tree_hash, model, None);
        let quantities_bytes = serde_json::to_vec_pretty(&quantities)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;

        let mut storeys: Vec<&StoreyEntity> = model
            .entities
            .values()
            .filter_map(|e| match e.as_ref() {
                Entity::Storey(st) => Some(st),
                _ => None,
            })
            .collect();
        storeys.sort_by(|a, b| {
            a.elevation
                .total_cmp(&b.elevation)
                .then_with(|| a.id.cmp(&b.id))
        });

        if !plan_ifc.instances.is_empty() || !plan_glb.instances.is_empty() {
            warnings
                .push("Внешняя геометрия не встроена в IFC и GLB. Проверьте ресурсы в комплекте.");
        }
        let suffix = if warnings.is_empty() {
            ""
        } else {
            " · см. предупреждения"
        };
        files.push(BuildFile::new(
            ArtifactKind::Ifc43,
            format!("IFC 4.3 ({short_hash}){suffix}"),
            format!("{prefix}.ifc"),
            "application/x-step; charset=utf-8",
            ifc_text.into_bytes(),
        ));
        files.push(BuildFile::new(
            ArtifactKind::Glb,
            format!("3D GLB ({short_hash}){suffix}"),
            format!("{prefix}.glb"),
            "model/gltf-binary",
            glb_bytes,
        ));
        files.push(BuildFile::new(
            ArtifactKind::Quantities,
            "Ведомость объёмов и ТЭП",
            format!("{prefix}-tep.json"),
            "application/json; charset=utf-8",
            quantities_bytes,
        ));
        // A delivery package must retain the exact calculation from the
        // gate run even if a different standards profile is active later.
        let standards: StandardsConfig = match schema
            .and_then(|v| v.get("standards"))
            .filter(|v| !v.is_null())
        {
            Some(s) => serde_json::from_value(s.clone()).map_err(serialization)?,
            None => self.lock_vcs()?.get_standards(repo_id)?,
        };
        let norms_report: bimbo_engine::NormsReport = match run
            .and_then(|r| r.gates.iter().find(|g| g.id == "norms"))
            .and_then(|g| g.details.get("report"))
        {
            Some(r) => serde_json::from_value(r.clone()).map_err(serialization)?,
            None => bimbo_engine::evaluate_norms(model, &standards.norms.config),
        };
        let norms_json = serde_json::to_vec_pretty(&norms_report)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;
        files.push(BuildFile::new(
            ArtifactKind::NormsReport,
            "Отчёт по инженерным нормам (JSON)",
            format!("{prefix}-norms.json"),
            "application/json; charset=utf-8",
            norms_json,
        ));
        files.push(BuildFile::new(
            ArtifactKind::NormsCsv,
            "Сводка нарушений норм (CSV)",
            format!("{prefix}-norms.csv"),
            "text/csv; charset=utf-8",
            bimbo_engine::norms_summary_csv(&norms_report).into_bytes(),
        ));
        for (i, st) in storeys.iter().enumerate() {
            let svg = render_storey_svg(model, &st.id, &SvgOptions::default())?;
            let sid = sanitize_filename_part(&st.id);
            files.push(BuildFile::new(
                ArtifactKind::StoreySvg,
                format!("План этажа — {}", st.name),
                format!("{prefix}-{:03}-{sid}.svg", i + 1),
                "image/svg+xml; charset=utf-8",
                svg.into_bytes(),
            ));
        }

        let manifest = json!({
            "format": "bimbo-factory-package", "version": 1,
            "repoSlug": repo_slug, "branch": branch_name, "mrNumber": mr_number,
            "commitHash": commit_hash, "treeHash": tree_hash, "evaluationMode": mode,
            "gateRunId": gate_run_id, "overallStatus": run.map(|r| r.overall_status),
            "baseCommit": run.map(|r| &r.base_commit), "headCommit": run.map(|r| &r.head_commit),
            "conflictResolutions": schema.and_then(|v| v.get("conflictResolutions")),
            "standards": standards,
            "normsMethodVersion":norms_report.method_version,
            "worldSource":norms_report.insolation.world_source,
            "externalInstances": plan_ifc.instances, "missingAssets": missing,
            "warnings": warnings, "files": files
        });
        files.push(BuildFile::new(
            ArtifactKind::Manifest,
            format!("Состав комплекта · {short_hash}{suffix}"),
            format!("{prefix}-manifest.json"),
            "application/json; charset=utf-8",
            serde_json::to_vec_pretty(&manifest).map_err(serialization)?,
        ));

        Ok(self.lock_vcs()?.save_build_artifacts(
            repo_id,
            commit_hash,
            branch_name,
            mr_number,
            gate_run_id,
            &files,
            created_by,
        )?)
    }

    pub fn sync_all_branch_workspaces(&self) -> Result<(), FactoryApiError> {
        let repos = self.lock_vcs()?.list_repos()?;
        for repo in repos {
            let branches = self.lock_vcs()?.list_branches(&repo.id)?;
            for branch in branches {
                self.ensure_branch_workspace(
                    &repo.id,
                    &branch.head_commit,
                    &branch.workspace_doc_id,
                )?;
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
            Err(EngineError::DocumentNotFound(_)) => {
                let model = self.lock_vcs()?.load_model_arc(repo_id, head_commit)?;
                let cloned = (*model).clone();
                self.engine
                    .import_model(Some(workspace_doc_id.to_owned()), cloned.clone())?;
                Ok(cloned)
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Never include an unrelated Studio draft in a single-operation commit.
    /// The caller must commit with this snapshot's revision as the CAS guard.
    pub(crate) fn edit_snapshot(
        &self,
        branch: &BranchRecord,
        require_clean: bool,
    ) -> Result<BimboModel, FactoryApiError> {
        let live = self.ensure_branch_workspace(
            &branch.repo_id,
            &branch.head_commit,
            &branch.workspace_doc_id,
        )?;
        if require_clean {
            let committed = self
                .lock_vcs()?
                .load_model_arc(&branch.repo_id, &branch.head_commit)?;
            if live.entities != committed.entities || live.roots != committed.roots {
                return Err(FactoryApiError::new(StatusCode::CONFLICT, "WORKSPACE_DIRTY",
                    "В рабочей копии есть изменения. Сначала сохраните черновик отдельным коммитом."));
            }
        }
        Ok(live)
    }

    pub fn branch_dirty_status(
        &self,
        repo_id: &str,
        head_commit: &str,
        workspace_doc_id: &str,
    ) -> Result<DirtyStatus, FactoryApiError> {
        let committed = self.lock_vcs()?.load_model_arc(repo_id, head_commit)?;
        let live = self.ensure_branch_workspace(repo_id, head_commit, workspace_doc_id)?;
        if live.entities == committed.entities {
            return Ok(DirtyStatus {
                is_dirty: false,
                added: 0,
                modified: 0,
                deleted: 0,
                live_revision: live.revision,
            });
        }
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
        self.sync_workspace_checked(doc_id, target_model, actor, None)
    }

    pub fn sync_workspace_checked(
        &self,
        doc_id: &str,
        target_model: &BimboModel,
        actor: &str,
        expected: Option<u64>,
    ) -> Result<(), FactoryApiError> {
        let conflict = || {
            FactoryApiError::new(
                StatusCode::CONFLICT,
                "REVISION_CONFLICT",
                "Рабочая копия изменилась во время проверки. Обновите страницу.",
            )
        };
        match self.engine.get_snapshot(doc_id) {
            Ok(live) => {
                if expected.is_some_and(|r| r != live.revision) {
                    return Err(conflict());
                }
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
                match result {
                    CommitResult::Committed { change_set, .. } => {
                        self.ws_hub
                            .broadcast_change_set(doc_id, &change_set, touched);
                        Ok(())
                    }
                    CommitResult::Conflict { .. } => Err(conflict()),
                    CommitResult::Rejected {
                        message, errors, ..
                    } => Err(FactoryApiError::new(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "PATCH_REJECTED",
                        message,
                    )
                    .with_details(serde_json::json!({ "errors": errors }))),
                }
            }
            Err(EngineError::DocumentNotFound(_)) if expected.is_none() => {
                self.engine
                    .import_model(Some(doc_id.to_owned()), target_model.clone())?;
                Ok(())
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Resolves the comparison pair (`base_model` -> `eval_head_model`) for an MR.
    /// Open MRs with no 3-way conflicts evaluate the Merged Result (`target` -> `three_way_merge(lca, target, source)`)
    /// so cross-branch clashes are caught and changes in `target` never appear as spurious deletions.
    pub fn resolve_mr_models(
        &self,
        repo_id: &str,
        mr_number: u64,
        sync_refs: bool,
    ) -> Result<MrEvalContext, FactoryApiError> {
        self.resolve_candidate(repo_id, mr_number, sync_refs, &BTreeMap::new(), false)
    }

    pub fn get_or_build_review_snapshot(
        &self,
        repo_id: &str,
        mr_number: u64,
        preview: bool,
    ) -> Result<Arc<CachedReviewSnapshot>, FactoryApiError> {
        let key = {
            let vcs = self.lock_vcs()?;
            let mr = vcs.get_mr_by_number(repo_id, mr_number)?;
            if mr.status != MergeRequestStatus::Open {
                let head_hash = mr.merge_commit.unwrap_or(mr.head_commit);
                ReviewSnapshotKey {
                    repo_id: repo_id.to_owned(),
                    mr_number,
                    base_commit: mr.base_commit,
                    head_commit: head_hash,
                    draft_revision: None,
                    preview: false,
                }
            } else {
                let src_branch = vcs.get_branch(repo_id, &mr.source_branch)?;
                let tgt_branch = vcs.get_branch(repo_id, &mr.target_branch)?;
                let base_commit = tgt_branch.head_commit;
                let head_commit = src_branch.head_commit;
                let src_ws_doc_id = src_branch.workspace_doc_id;
                drop(vcs);
                let live_rev = if preview {
                    Some(self.engine.get_snapshot(&src_ws_doc_id)?.revision)
                } else {
                    None
                };
                ReviewSnapshotKey {
                    repo_id: repo_id.to_owned(),
                    mr_number,
                    base_commit,
                    head_commit,
                    draft_revision: live_rev,
                    preview,
                }
            }
        };

        if let Some(cached) = self.review_cache.get(&key) {
            return Ok(cached);
        }

        let (ctx, observed_live_rev) = self.resolve_candidate_with_live_rev(
            repo_id,
            mr_number,
            false,
            &BTreeMap::new(),
            preview,
        )?;
        let diff = diff_models(
            &ctx.base_model,
            &ctx.eval_head_model,
            Some(ctx.mr.base_commit.clone()),
            ctx.eval_head_label.clone(),
        )?;
        let compact_diff = diff.to_compact();
        let changed_ids = diff.touched_ids();
        let mut dependent_ids = dependent_entity_ids(&ctx.base_model, &changed_ids);
        dependent_ids.extend(dependent_entity_ids(&ctx.eval_head_model, &changed_ids));
        let mut affected_ids = changed_ids.clone();
        affected_ids.extend(dependent_ids.iter().cloned());
        let tep_diff = compute_tep_diff(&ctx.base_model, &ctx.eval_head_model);
        let room_changes = crate::schedules::compare_rooms(&ctx.base_model, &ctx.eval_head_model)?;

        let snapshot = Arc::new(CachedReviewSnapshot {
            ctx,
            diff: Arc::new(diff),
            compact_diff: Arc::new(compact_diff),
            changed_ids: Arc::new(changed_ids),
            dependent_ids: Arc::new(dependent_ids),
            affected_ids: Arc::new(affected_ids),
            tep_diff: Arc::new(tep_diff),
            room_changes: Arc::new(room_changes),
        });

        let actual_is_open = snapshot.ctx.mr.status == MergeRequestStatus::Open;
        let actual_head = if actual_is_open {
            snapshot.ctx.mr.head_commit.clone()
        } else {
            snapshot.ctx.eval_head_label.clone()
        };
        let actual_key = ReviewSnapshotKey {
            repo_id: repo_id.to_owned(),
            mr_number,
            base_commit: snapshot.ctx.mr.base_commit.clone(),
            head_commit: actual_head,
            draft_revision: if actual_is_open && preview {
                observed_live_rev
            } else {
                None
            },
            preview: actual_is_open && preview,
        };
        self.review_cache
            .insert(actual_key.clone(), Arc::clone(&snapshot));
        if actual_is_open && preview && snapshot.ctx.draft_revision.is_none() {
            self.review_cache.insert(
                ReviewSnapshotKey {
                    draft_revision: None,
                    preview: false,
                    ..actual_key
                },
                Arc::clone(&snapshot),
            );
        }

        Ok(snapshot)
    }

    pub(crate) fn resolve_candidate(
        &self,
        repo_id: &str,
        mr_number: u64,
        sync_refs: bool,
        resolutions: &BTreeMap<String, ConflictChoice>,
        preview: bool,
    ) -> Result<MrEvalContext, FactoryApiError> {
        let (ctx, _) = self.resolve_candidate_with_live_rev(
            repo_id,
            mr_number,
            sync_refs,
            resolutions,
            preview,
        )?;
        Ok(ctx)
    }

    fn resolve_candidate_with_live_rev(
        &self,
        repo_id: &str,
        mr_number: u64,
        sync_refs: bool,
        resolutions: &BTreeMap<String, ConflictChoice>,
        preview: bool,
    ) -> Result<(MrEvalContext, Option<u64>), FactoryApiError> {
        let mut vcs = self.lock_vcs()?;
        let mut mr = vcs.get_mr_by_number(repo_id, mr_number)?;

        if mr.status != MergeRequestStatus::Open {
            let base_model = vcs.load_model_arc(repo_id, &mr.base_commit)?;
            let head_hash = mr
                .merge_commit
                .as_deref()
                .unwrap_or(&mr.head_commit)
                .to_owned();
            let eval_head_model = vcs.load_model_arc(repo_id, &head_hash)?;
            return Ok((
                MrEvalContext {
                    branches: None,
                    draft_revision: None,
                    base_model,
                    eval_head_model,
                    eval_head_label: head_hash,
                    lca_commit: find_lca(&vcs, repo_id, &mr.base_commit, &mr.head_commit)?,
                    conflicts: Vec::new(),
                    merge_validation_errors: Vec::new(),
                    evaluation_mode: if mr.status == MergeRequestStatus::Merged {
                        "historicalMerge".to_owned()
                    } else {
                        "closedSnapshot".to_owned()
                    },
                    mr,
                },
                None,
            ));
        }

        let src_branch = vcs.get_branch(repo_id, &mr.source_branch)?;
        let tgt_branch = vcs.get_branch(repo_id, &mr.target_branch)?;
        if sync_refs
            && (mr.base_commit != tgt_branch.head_commit
                || mr.head_commit != src_branch.head_commit)
        {
            mr = vcs.sync_mr_refs(
                repo_id,
                &mr.id,
                &tgt_branch.head_commit,
                &src_branch.head_commit,
            )?;
        }

        // Even a read immediately following a branch update must describe
        // the actual pair of revisions used to compute this comparison.
        mr.base_commit.clone_from(&tgt_branch.head_commit);
        mr.head_commit.clone_from(&src_branch.head_commit);
        let target_model = vcs.load_model_arc(repo_id, &tgt_branch.head_commit)?;
        let committed = if mr.base_commit == mr.head_commit {
            Arc::clone(&target_model)
        } else {
            vcs.load_model_arc(repo_id, &src_branch.head_commit)?
        };
        let lca_commit = find_lca(
            &vcs,
            repo_id,
            &tgt_branch.head_commit,
            &src_branch.head_commit,
        )?;
        let lca_model = match &lca_commit {
            Some(h) if h == &mr.base_commit => Arc::clone(&target_model),
            Some(h) if h == &mr.head_commit => Arc::clone(&committed),
            Some(h) => vcs.load_model_arc(repo_id, h)?,
            None => Arc::new(BimboModel::empty_site("site:main", "Site")),
        };

        drop(vcs);
        // Review can include an uncommitted source snapshot. Publication, checks
        // and opening proposals always use the committed pair.
        let (draft, observed_live_rev) = if preview {
            let live = self.engine.get_snapshot(&src_branch.workspace_doc_id)?;
            let rev = live.revision;
            let draft = (live.entities != committed.entities || live.roots != committed.roots)
                .then_some(live);
            (draft, Some(rev))
        } else {
            (None, None)
        };
        let draft_revision = draft.as_ref().map(|m| m.revision);
        let source_model = match draft {
            Some(live) => Arc::new(live),
            None => committed,
        };
        let branches = Some((src_branch, tgt_branch));
        let ctx = match three_way_merge(&lca_model, &target_model, &source_model, resolutions)? {
            MergeOutcome::Clean { model: merged } => MrEvalContext {
                branches,
                draft_revision,
                base_model: target_model,
                eval_head_model: Arc::new(merged),
                eval_head_label: mr.head_commit.clone(),
                lca_commit,
                conflicts: Vec::new(),
                merge_validation_errors: Vec::new(),
                evaluation_mode: if resolutions.is_empty() {
                    "mergedResult"
                } else {
                    "resolvedResult"
                }
                .into(),
                mr,
            },
            MergeOutcome::Conflicts { conflicts } => MrEvalContext {
                branches,
                draft_revision,
                base_model: lca_model,
                eval_head_model: source_model,
                eval_head_label: mr.head_commit.clone(),
                lca_commit,
                conflicts,
                merge_validation_errors: Vec::new(),
                evaluation_mode: "conflictFallback".to_owned(),
                mr,
            },
            MergeOutcome::ValidationFailed { errors } => MrEvalContext {
                branches,
                draft_revision,
                base_model: lca_model,
                eval_head_model: source_model,
                eval_head_label: mr.head_commit.clone(),
                lca_commit,
                conflicts: Vec::new(),
                merge_validation_errors: errors,
                evaluation_mode: "conflictFallback".to_owned(),
                mr,
            },
        };
        Ok((ctx, observed_live_rev))
    }

    pub fn run_and_store_gates_for_mr(
        &self,
        repo_id: &str,
        mr_number: u64,
    ) -> Result<MergeRequestRecord, FactoryApiError> {
        let ctx = self.resolve_mr_models(repo_id, mr_number, true)?;
        let standards = self.lock_vcs()?.get_standards(repo_id)?;
        self.run_context_gates(&ctx, &standards, &BTreeMap::new())?;
        Ok(ctx.mr)
    }

    pub(crate) fn run_context_gates(
        &self,
        ctx: &MrEvalContext,
        standards: &StandardsConfig,
        resolutions: &BTreeMap<String, ConflictChoice>,
    ) -> Result<GateRunRecord, FactoryApiError> {
        let repo_id = ctx.mr.repo_id.as_str();
        let mut out = run_mr_pipeline(
            &ctx.base_model,
            &ctx.eval_head_model,
            Some(ctx.mr.base_commit.clone()),
            ctx.eval_head_label.clone(),
            standards,
        )?;
        let tree = ctx
            .eval_head_model
            .entities
            .iter()
            .map(|(id, entity)| {
                factory_vcs::canonical_entity_hash(entity).map(|(hash, _)| (id.clone(), hash))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let model = &ctx.eval_head_model;
        let tree_hash =
            factory_vcs::canonical_tree_hash(&tree, &model.roots, &model.format, &model.version);
        if let Some(schema) = out.gates.iter_mut().find(|g| g.id == "schema") {
            schema.details["evaluationMode"] = serde_json::json!(ctx.evaluation_mode);
            schema.details["standards"] = serde_json::json!(standards);
            schema.details["treeHash"] = serde_json::json!(tree_hash);
            schema.details["conflictResolutions"] = serde_json::json!(resolutions);
            let missing = self.engine.find_missing_assets(model)?;
            schema.details["missingAssets"] = serde_json::json!(missing);
            if !missing.is_empty() && schema.status == GateStatus::Pass {
                schema.status = GateStatus::Warn;
                schema.summary =
                    format!("В хранилище не хватает ресурсов модели ({})", missing.len());
                if out.overall_status == GateStatus::Pass {
                    out.overall_status = GateStatus::Warn;
                }
            }
            if ctx.evaluation_mode == "conflictFallback" {
                schema.status = GateStatus::Fail;
                schema.summary = "Нет объединённой модели. Проверен только исходный снимок".into();
                schema.details["errors"] = serde_json::json!(ctx.merge_validation_errors);
                schema.details["errorCount"] = serde_json::json!(ctx.merge_validation_errors.len());
                out.overall_status = GateStatus::Fail;
            }
        }

        let tep_val = serde_json::to_value(&out.tep_diff)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;
        let clash_val = serde_json::to_value(&out.delta_clashes)
            .map_err(|e| VcsError::Serialization(e.to_string()))?;

        let (repo_slug, saved_run) = {
            let mut vcs = self.lock_vcs()?;
            if ctx.branches.is_some() {
                require_current_review(&vcs, &ctx.mr, standards)?;
            }
            let saved_run = vcs.save_gate_run(
                &ctx.mr.id,
                &ctx.mr.base_commit,
                &ctx.mr.head_commit,
                out.overall_status,
                &out.gates,
                &tep_val,
                &clash_val,
            )?;
            if ctx.branches.is_some() && resolutions.is_empty() {
                vcs.sync_bot_threads(&ctx.mr.id, &out.bot_threads)?;
            }
            let slug = vcs
                .list_repos()?
                .into_iter()
                .find(|r| r.id == repo_id)
                .map(|r| r.slug)
                .unwrap_or_else(|| repo_id.to_owned());
            (slug, saved_run)
        };

        self.build_and_store_artifacts(
            repo_id,
            &repo_slug,
            &ctx.eval_head_label,
            Some(&ctx.mr.source_branch),
            Some(ctx.mr.number),
            Some(&saved_run),
            &ctx.eval_head_model,
            "ci-pipeline",
        )?;

        Ok(saved_run)
    }

    pub fn refresh_open_mrs_for_branch(
        &self,
        repo_id: &str,
        branch_name: &str,
    ) -> Result<(), FactoryApiError> {
        if !self.automatic_checks {
            return Ok(());
        }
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

pub(crate) fn require_current_review(
    vcs: &VcsStore,
    mr: &MergeRequestRecord,
    standards: &StandardsConfig,
) -> Result<(), FactoryApiError> {
    let current = vcs.get_mr_by_number(&mr.repo_id, mr.number)?;
    if current.id != mr.id
        || current.status != MergeRequestStatus::Open
        || vcs.get_branch(&mr.repo_id, &mr.source_branch)?.head_commit != mr.head_commit
        || vcs.get_branch(&mr.repo_id, &mr.target_branch)?.head_commit != mr.base_commit
        || &vcs.get_standards(&mr.repo_id)? != standards
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "STALE_REVIEW",
            "Ветки, статус MR или стандарты изменились во время проверки. Обновите страницу.",
        ));
    }
    Ok(())
}

fn sanitize_filename_part(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "storey".to_owned()
    } else {
        out
    }
}

pub fn build_family_preview_glb(eval: &EvaluatedFamily) -> Result<Vec<u8>, FactoryApiError> {
    let mut model = BimboModel::empty_site("site:preview", "Family Preview");
    model.entities.insert(
        "bldg:preview".to_owned(),
        Arc::new(Entity::Building(BuildingEntity {
            id: "bldg:preview".to_owned(),
            name: "Preview Building".to_owned(),
            parent: Some("site:preview".to_owned()),
            meta: EntityMeta::default(),
            placement: Placement2::default(),
            kind: BuildingKind::Other,
        })),
    );
    model.entities.insert(
        "storey:preview".to_owned(),
        Arc::new(Entity::Storey(StoreyEntity {
            id: "storey:preview".to_owned(),
            name: "Preview Level".to_owned(),
            parent: Some("bldg:preview".to_owned()),
            meta: EntityMeta::default(),
            elevation: 0.0,
            height: 3.5,
            kind: StoreyKind::Ground,
        })),
    );
    for mat in &eval.required_materials {
        model.entities.insert(
            mat.id.clone(),
            Arc::new(Entity::Material(MaterialEntity {
                id: mat.id.clone(),
                name: mat.name.clone(),
                parent: Some("site:preview".to_owned()),
                meta: EntityMeta::default(),
                category: mat.category,
                color: mat.color.clone(),
                opacity: mat.opacity,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            })),
        );
    }
    model.entities.insert(
        eval.type_id.clone(),
        Arc::new(Entity::FamilyType(FamilyTypeEntity {
            id: eval.type_id.clone(),
            name: eval.type_name.clone(),
            parent: Some("site:preview".to_owned()),
            meta: EntityMeta::default(),
            category: eval.category,
            hosting: eval.hosting,
            shape: eval.shape.clone(),
            connectors: eval.connectors.clone(),
            allow_scale_override: false,
            ifc_class_hint: eval.ifc_class_hint.clone(),
        })),
    );
    model.entities.insert(
        "inst:preview".to_owned(),
        Arc::new(Entity::FamilyInstance(FamilyInstanceEntity {
            id: "inst:preview".to_owned(),
            name: eval.type_name.clone(),
            parent: Some("storey:preview".to_owned()),
            meta: EntityMeta::default(),
            type_id: eval.type_id.clone(),
            placement: HostPlacement::Free {
                placement: Placement3 {
                    position: [0.0, 0.0, 0.0],
                    rotation: quat_identity(),
                },
            },
            mirrored: false,
            material_override_id: None,
            scale: None,
        })),
    );
    let plan = build_render_plan(
        &model,
        &RenderPlanOptions {
            include_grid: false,
            ..RenderPlanOptions::default()
        },
    );
    Ok(export_render_plan_to_glb(&plan)?)
}
