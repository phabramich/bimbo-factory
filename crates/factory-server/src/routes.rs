use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bimbo_engine::{
    compute_quantities, detect_clashes, evaluate_norms, CommitMetadata, CommitResult,
    QuantityReport,
};
use bimbo_intents::{compile_intent, BatchItem, Intent, UuidIdGenerator};
use bimbo_render_plan::{
    build_render_plan, build_render_plan_partial, encode_render_plan_binary,
    encode_render_plan_binary_v2, export_model_to_ifc43, export_render_plan_to_glb,
    render_storey_svg, GeometryQuality, RenderPlan, RenderPlanOptions, SvgOptions,
};
use bimbo_schema::{
    apply_patch, quat_from_z_angle, validate_model, BimboModel, ComponentCategory, EntityId,
    EntityMeta, EntityType, ExternalRef, HostPlacement, HostingMode, MeshFormat, Placement3,
    ShapeAsset, BIMBO_FORMAT, BIMBO_VERSION,
};
use bimbo_server::cache::{binary_payload_response, CachedBinaryPayload};
use factory_gates::{
    clash_key, compute_delta_clashes, compute_tep_diff, suggest_mep_clash_fix, DeltaClashReport,
    TepDiff,
};
use factory_vcs::{
    diff_models, evaluate_family, find_lca, three_way_merge, ActorType, ArtifactKind, AssetRecord,
    BranchRecord, BuildArtifactRecord, CommitRecord, ConflictChoice, DirtyStatus, EvaluatedFamily,
    FamilyKind, FamilyRecord, GateRunRecord, GateStatus, MergeConflict, MergeOutcome,
    MergeRequestRecord, MergeRequestStatus, RepoPipelineRun, RepoRecord, RepoSummary, ReviewAnchor,
    ReviewSeverity, ReviewSource, ReviewThreadRecord, RuleWaiver, SemanticDiff, StandardsConfig,
    ThreadStatus, VcsError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::cache::CachedReviewSnapshot;
use crate::demo::{seed_demo_repo, DemoSeedResult};
use crate::error::FactoryApiError;
use crate::state::FactoryState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactoryHealthResponse {
    pub ok: bool,
    pub service: &'static str,
    pub bimbo_format: &'static str,
    pub bimbo_version: &'static str,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedDemoRequest {
    #[serde(default)]
    pub plumbing: bool,
    #[serde(default)]
    pub reset: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRepoRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub model: Option<BimboModel>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRepoResponse {
    pub repo: RepoRecord,
    pub branch: BranchView,
    pub commit: CommitRecord,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchView {
    #[serde(flatten)]
    pub branch: BranchRecord,
    pub studio_doc_id: String,
    pub dirty: DirtyStatus,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateStageSummary {
    pub id: String,
    pub name: String,
    pub status: GateStatus,
    pub blocking: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainModelMetrics {
    pub head_commit: String,
    pub storey_count: usize,
    pub room_count: usize,
    pub entity_count: usize,
    pub gross_floor_area_m2: f64,
    pub residential_area_m2: f64,
    pub common_area_m2: f64,
    pub efficiency_k1: f64,
    pub mep_total_length_m: f64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelinesQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDetailResponse {
    pub automatic_checks: bool,
    pub repo: RepoRecord,
    pub branches: Vec<BranchView>,
    pub recent_commits: Vec<CommitRecord>,
    pub standards: StandardsConfig,
    pub open_mr_count: usize,
    pub pipeline_count: usize,
    pub total_commit_count: usize,
    pub artifact_count: usize,
    pub library_family_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_metrics: Option<MainModelMetrics>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactsQuery {
    pub kind: Option<String>,
    pub mr_number: Option<u64>,
    pub gate_run_id: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildArtifactsRequest {
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadAssetQuery {
    pub name: Option<String>,
    pub format: Option<String>,
    pub description: Option<String>,
    pub content_type: Option<String>,
    pub tags: Option<String>,
    pub created_by: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFamilyRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub category: ComponentCategory,
    #[serde(default)]
    pub hosting: HostingMode,
    pub asset_sha256: String,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub ifc_class_hint: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub created_by: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFamilyRequest {
    pub version: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyPreviewResponse {
    pub family: FamilyRecord,
    pub evaluated: EvaluatedFamily,
    pub intent_batch: Intent,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantiateFamilyRequest {
    pub version: Option<String>,
    pub branch: String,
    pub family_id: String,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    pub storey_id: EntityId,
    pub position: [f64; 3],
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub commit: bool,
    #[serde(default)]
    pub commit_message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantiateFamilyResponse {
    pub branch: BranchView,
    pub family_type_id: EntityId,
    pub instance_id: EntityId,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitRecord>,
    pub evaluated: EvaluatedFamily,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBranchRequest {
    pub name: String,
    #[serde(default, alias = "from")]
    pub from_ref: Option<String>,
    pub from_workspace_revision: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBranchRequest {
    pub expected_revision: Option<u64>,
    pub branch: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBranchResponse {
    pub status: &'static str,
    pub branch: BranchView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<MergeConflict>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgStyleQuery {
    pub style: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWaiverRequest {
    pub rule_code: String,
    #[serde(default)]
    pub entity_id: Option<EntityId>,
    pub reason: String,
    #[serde(default)]
    pub approved_by: Option<String>,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetBranchRequest {
    pub branch: String,
    pub expected_revision: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteBranchRequest {
    pub branch: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchIntentRequest {
    pub branch: String,
    pub intent: Intent,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub commit: bool,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchIntentResponse {
    pub branch: BranchView,
    pub revision: u64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitRecord>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitsQuery {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommitRequest {
    pub expected_head_commit: Option<String>,
    pub branch: String,
    pub message: String,
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub actor_type: Option<ActorType>,
    #[serde(default)]
    pub intent_summary: Option<String>,
    #[serde(default)]
    pub allow_empty: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffQuery {
    pub base: String,
    pub head: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffResponse {
    pub base_commit: String,
    pub head_commit: String,
    pub diff: SemanticDiff,
    pub tep_diff: TepDiff,
    pub delta_clashes: DeltaClashReport,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderQuery {
    pub spaces: Option<bool>,
    pub grid: Option<bool>,
    pub openings: Option<bool>,
    pub binary: Option<bool>,
    pub v: Option<u32>,
    pub quality: Option<GeometryQuality>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrRenderPlanQuery {
    pub style: Option<String>,
    pub binary: Option<bool>,
    pub expected_draft_revision: Option<u64>,
    pub side: Option<String>,
    pub expected_base_commit: Option<String>,
    pub expected_head_commit: Option<String>,
    pub expected_mode: Option<String>,
    pub spaces: Option<bool>,
    pub grid: Option<bool>,
    pub openings: Option<bool>,
    pub v: Option<u32>,
    pub quality: Option<GeometryQuality>,
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetMrStatusRequest {
    pub status: MergeRequestStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetailResponse {
    pub commit: CommitRecord,
    pub summary: bimbo_engine::DocumentSummaryView,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MrListItem {
    #[serde(flatten)]
    pub mr: MergeRequestRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_status: Option<GateStatus>,
    #[serde(default)]
    pub latest_gates: Vec<GateStageSummary>,
    pub open_thread_count: usize,
    pub unresolved_blocker_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMrRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub source_branch: String,
    #[serde(default)]
    pub target_branch: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeCheckInfo {
    pub can_merge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lca_commit: Option<String>,
    pub conflicts: Vec<MergeConflict>,
    pub blocked_reasons: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MrDetailResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_revision: Option<u64>,
    pub room_changes: Vec<crate::schedules::RoomChange>,
    pub repo: RepoRecord,
    pub mr: MergeRequestRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_gate_run: Option<GateRunRecord>,
    pub diff: SemanticDiff,
    pub tep_diff: TepDiff,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_clashes: Option<DeltaClashReport>,
    pub threads: Vec<ReviewThreadRecord>,
    pub merge_check: MergeCheckInfo,
    pub source_workspace_doc_id: Option<String>,
    pub target_dirty: DirtyStatus,
    pub source_dirty: DirtyStatus,
    pub evaluation_mode: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateThreadRequest {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub actor_type: Option<ActorType>,
    #[serde(default)]
    pub severity: Option<ReviewSeverity>,
    #[serde(default)]
    pub source: Option<ReviewSource>,
    #[serde(default)]
    pub anchor: Option<ReviewAnchor>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommentRequest {
    pub body: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub actor_type: Option<ActorType>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveThreadRequest {
    pub resolved: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyFixRequest {
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeMrRequest {
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub conflict_resolutions: BTreeMap<EntityId, ConflictChoice>,
    pub expected_base_commit: Option<String>,
    pub expected_head_commit: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeMrResponse {
    pub merge_commit: CommitRecord,
    pub detail: MrDetailResponse,
}

fn build_branch_view(
    state: &FactoryState,
    repo_id: &str,
    branch: BranchRecord,
) -> Result<BranchView, FactoryApiError> {
    let dirty =
        state.branch_dirty_status(repo_id, &branch.head_commit, &branch.workspace_doc_id)?;
    let studio_doc_id = branch.workspace_doc_id.clone();
    Ok(BranchView {
        branch,
        studio_doc_id,
        dirty,
    })
}

fn build_mr_detail(
    state: &FactoryState,
    slug: &str,
    number: u64,
) -> Result<MrDetailResponse, FactoryApiError> {
    read_mr_detail(state, slug, number, MrReadQuery::default())
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MrReadQuery {
    preview: bool,
    compact: bool,
}

async fn run_heavy_blocking<F, T>(state: &FactoryState, f: F) -> Result<T, FactoryApiError>
where
    F: FnOnce() -> Result<T, FactoryApiError> + Send + 'static,
    T: Send + 'static,
{
    let permit = Arc::clone(&state.heavy_semaphore)
        .acquire_owned()
        .await
        .map_err(|_| {
            FactoryApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVER_SHUTTING_DOWN",
                "heavy task semaphore closed",
            )
        })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await
    .map_err(|err| {
        FactoryApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            format!("blocking task failed: {err}"),
        )
    })?
}

fn parse_bmbp_version(v: Option<u32>) -> Result<u32, FactoryApiError> {
    match v.unwrap_or(1) {
        1 => Ok(1),
        2 => Ok(2),
        other => Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            format!("unsupported BMBP version {other}; expected 1 or 2"),
        )),
    }
}

fn parse_mr_scope(scope: Option<&str>) -> Result<&'static str, FactoryApiError> {
    match scope {
        None | Some("full") => Ok("full"),
        Some("changes") => Ok("changes"),
        Some("context") => Ok("context"),
        Some(other) => Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            format!("unsupported render-plan scope '{other}'; expected full, changes, or context"),
        )),
    }
}

fn render_opts_cache_key(opts: &RenderPlanOptions) -> String {
    serde_json::to_string(opts).unwrap_or_else(|_| {
        format!(
            "spaces={}:openings={}:grid={}:quality={:?}:instanced={}",
            opts.include_spaces,
            opts.include_openings,
            opts.include_grid,
            opts.quality,
            opts.instanced,
        )
    })
}

fn encode_render_plan_bytes(
    bmbp_version: u32,
    plan: &RenderPlan,
) -> Result<Vec<u8>, FactoryApiError> {
    let bytes = if bmbp_version == 2 {
        encode_render_plan_binary_v2(plan)?
    } else {
        encode_render_plan_binary(plan)?
    };
    Ok(bytes)
}

fn cached_binary_from_plan(
    bmbp_version: u32,
    plan: &RenderPlan,
) -> Result<CachedBinaryPayload, FactoryApiError> {
    let raw = encode_render_plan_bytes(bmbp_version, plan)?;
    CachedBinaryPayload::from_raw(raw).map_err(|err| {
        FactoryApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMPRESSION_ERROR",
            format!("failed to gzip render plan payload: {err}"),
        )
    })
}

fn build_mr_scoped_render_plan(
    snap: &CachedReviewSnapshot,
    side: &str,
    scope: &str,
    opts: &RenderPlanOptions,
) -> RenderPlan {
    let model = if side == "base" {
        &snap.ctx.base_model
    } else {
        &snap.ctx.eval_head_model
    };
    match scope {
        "changes" => build_render_plan_partial(model, opts, &snap.affected_ids),
        "context" => {
            let context_ids: BTreeSet<EntityId> = model
                .entities
                .keys()
                .filter(|id| !snap.affected_ids.contains(*id))
                .cloned()
                .collect();
            build_render_plan_partial(model, opts, &context_ids)
        }
        _ => build_render_plan(model, opts),
    }
}

fn read_mr_detail(
    state: &FactoryState,
    slug: &str,
    number: u64,
    query: MrReadQuery,
) -> Result<MrDetailResponse, FactoryApiError> {
    let repo = state.lock_vcs()?.get_repo_by_slug(slug)?;
    let snap = state.get_or_build_review_snapshot(&repo.id, number, query.preview)?;
    let ctx = &snap.ctx;
    let (latest_gate_run, threads) = {
        let vcs = state.lock_vcs()?;
        let latest_gate_run = if !query.compact || state.automatic_checks {
            vcs.latest_gate_run(&ctx.mr.id)?
        } else {
            None
        };
        let mut threads = vcs.list_threads(&ctx.mr.id)?;
        if query.compact {
            threads.retain(|t| t.source == ReviewSource::Human);
        }
        (latest_gate_run, threads)
    };
    let (source_workspace_doc_id, source_dirty, target_dirty) = match &ctx.branches {
        Some((source, target)) => (
            Some(source.workspace_doc_id.clone()),
            state.branch_dirty_status(&repo.id, &source.head_commit, &source.workspace_doc_id)?,
            state.branch_dirty_status(&repo.id, &target.head_commit, &target.workspace_doc_id)?,
        ),
        None => (None, DirtyStatus::default(), DirtyStatus::default()),
    };

    let diff = if query.compact {
        (*snap.compact_diff).clone()
    } else {
        (*snap.diff).clone()
    };
    let tep_diff = (*snap.tep_diff).clone();
    let delta_clashes = if query.preview || query.compact {
        None
    } else if state.automatic_checks {
        Some(factory_gates::clashes::compute_delta_clashes_with_config(
            &ctx.base_model,
            &ctx.eval_head_model,
            &state.lock_vcs()?.get_standards(&repo.id)?,
        ))
    } else {
        latest_gate_run
            .as_ref()
            .filter(|run| {
                run.base_commit == ctx.mr.base_commit
                    && run.head_commit == ctx.mr.head_commit
                    && ctx.mr.status == MergeRequestStatus::Open
            })
            .and_then(|run| serde_json::from_value(run.delta_clashes.clone()).ok())
    };
    if query.preview
        && ctx.draft_revision != source_dirty.is_dirty.then_some(source_dirty.live_revision)
    {
        return Err(stale_draft());
    }

    let mut blocked_reasons = Vec::new();
    if ctx.mr.status != MergeRequestStatus::Open {
        blocked_reasons.push(format!("The merge request is already {:?}", ctx.mr.status));
    }
    if target_dirty.is_dirty {
        blocked_reasons.push(format!(
            "Target branch '{}' has uncommitted Studio edits.",
            ctx.mr.target_branch
        ));
    }
    if source_dirty.is_dirty {
        blocked_reasons.push("Commit the source branch draft before merging.".into());
    }
    if ctx.mr.base_commit == ctx.mr.head_commit && !source_dirty.is_dirty {
        blocked_reasons.push("Both branches point to the same commit.".into());
    }
    if state.automatic_checks {
        match &latest_gate_run {
            Some(run)
                if ctx.mr.status == MergeRequestStatus::Open
                    && (run.base_commit != ctx.mr.base_commit
                        || run.head_commit != ctx.mr.head_commit) =>
            {
                blocked_reasons
                    .push("Branches changed after the last run. Run checks again.".into());
            }
            None => blocked_reasons.push("Checks have not run yet.".to_owned()),
            Some(run) => {
                for gate in &run.gates {
                    if gate.blocking && gate.status == GateStatus::Fail {
                        blocked_reasons.push(format!("{}: {}", gate.name, gate.summary));
                    }
                }
            }
        }
    }
    let open_human_blockers = threads
        .iter()
        .filter(|t| {
            t.source == ReviewSource::Human
                && t.status == ThreadStatus::Open
                && t.severity == ReviewSeverity::Blocker
        })
        .count();
    if open_human_blockers > 0 {
        blocked_reasons.push(format!(
            "Unresolved blocking comments ({open_human_blockers})"
        ));
    }

    if !ctx.conflicts.is_empty() {
        blocked_reasons.push(format!(
            "Three-way merge conflicts ({})",
            ctx.conflicts.len()
        ));
    }
    if !ctx.merge_validation_errors.is_empty() {
        blocked_reasons.push(format!(
            "Merged model validation failed ({} errors)",
            ctx.merge_validation_errors.len()
        ));
    }

    let can_merge = ctx.mr.status == MergeRequestStatus::Open && blocked_reasons.is_empty();

    Ok(MrDetailResponse {
        draft_revision: ctx.draft_revision,
        room_changes: (*snap.room_changes).clone(),
        repo,
        mr: ctx.mr.clone(),
        latest_gate_run,
        diff,
        tep_diff,
        delta_clashes,
        threads,
        merge_check: MergeCheckInfo {
            can_merge,
            lca_commit: ctx.lca_commit.clone(),
            conflicts: ctx.conflicts.clone(),
            blocked_reasons,
        },
        source_workspace_doc_id,
        target_dirty,
        source_dirty,
        evaluation_mode: ctx.evaluation_mode.clone(),
    })
}

pub async fn health() -> Json<FactoryHealthResponse> {
    Json(FactoryHealthResponse {
        ok: true,
        service: "bimbo-factory",
        bimbo_format: BIMBO_FORMAT,
        bimbo_version: BIMBO_VERSION,
    })
}

pub async fn seed_demo(
    State(state): State<FactoryState>,
    req: Option<Json<SeedDemoRequest>>,
) -> Result<Json<DemoSeedResult>, FactoryApiError> {
    let Json(req) = req.unwrap_or_default();
    let res = tokio::task::spawn_blocking(move || {
        if req.plumbing {
            crate::seed_plumbing_demo(&state)
        } else {
            seed_demo_repo(&state, req.reset)
        }
    })
    .await
    .map_err(|e| factory_vcs::VcsError::Storage(e.to_string()))??;
    Ok(Json(res))
}

pub async fn list_repos(
    State(state): State<FactoryState>,
) -> Result<Json<Vec<RepoSummary>>, FactoryApiError> {
    let repos = state.lock_vcs()?.list_repos()?;
    Ok(Json(repos))
}

pub async fn create_repo(
    State(state): State<FactoryState>,
    Json(req): Json<CreateRepoRequest>,
) -> Result<(StatusCode, Json<CreateRepoResponse>), FactoryApiError> {
    let state_clone = state.clone();
    let created = run_heavy_blocking(&state, move || {
        let model = req
            .model
            .unwrap_or_else(|| BimboModel::empty_site("site:main", &req.name));
        let author = req.author.as_deref().unwrap_or("architect");
        let (repo, branch, commit) = state_clone.lock_vcs()?.create_repo(
            &req.slug,
            &req.name,
            &req.description,
            &model,
            author,
            ActorType::Human,
            req.message.as_deref(),
        )?;
        state_clone.sync_workspace_to_model(&branch.workspace_doc_id, &model, author)?;
        state_clone.build_and_store_artifacts(
            &repo.id,
            &repo.slug,
            &commit.hash,
            Some(&branch.name),
            None,
            None,
            &model,
            author,
        )?;
        let branch_view = build_branch_view(&state_clone, &repo.id, branch)?;
        Ok(CreateRepoResponse {
            repo,
            branch: branch_view,
            commit,
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn get_repo(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
) -> Result<Json<RepoDetailResponse>, FactoryApiError> {
    let (
        repo,
        branches,
        recent_commits,
        standards,
        mrs,
        pipeline_count,
        total_commit_count,
        artifact_count,
        library_family_count,
        main_head_and_model,
    ) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branches = vcs.list_branches(&repo.id)?;
        let recent_commits = vcs.list_commits(&repo.id, None, 20)?;
        let standards = vcs.get_standards(&repo.id)?;
        let mrs = vcs.list_mrs(&repo.id)?;
        let pipeline_count = vcs.count_gate_runs_for_repo(&repo.id)?;
        let total_commit_count = vcs.count_commits_for_repo(&repo.id)?;
        let artifact_count = vcs.count_build_artifacts_for_repo(&repo.id)?;
        let library_family_count = vcs.count_families()?;
        let main_head_and_model = match branches.iter().find(|b| b.name == repo.default_branch) {
            Some(default_branch) => {
                let model = vcs.load_model_arc(&repo.id, &default_branch.head_commit)?;
                Some((default_branch.head_commit.clone(), model))
            }
            None => None,
        };
        (
            repo,
            branches,
            recent_commits,
            standards,
            mrs,
            pipeline_count,
            total_commit_count,
            artifact_count,
            library_family_count,
            main_head_and_model,
        )
    };
    let open_mr_count = mrs
        .iter()
        .filter(|m| m.status == MergeRequestStatus::Open)
        .count();
    let main_metrics = main_head_and_model.map(|(head_commit, model)| {
        let tep = compute_tep_diff(&model, &model);
        let storey_count = model
            .entities
            .values()
            .filter(|e| e.entity_type() == EntityType::Storey)
            .count();
        MainModelMetrics {
            head_commit,
            storey_count,
            room_count: tep.room_count.head,
            entity_count: tep.entity_count.head,
            gross_floor_area_m2: tep.gross_floor_area_m2.head,
            residential_area_m2: tep.residential_area_m2.head,
            common_area_m2: tep.common_area_m2.head,
            efficiency_k1: tep.efficiency_k1.head,
            mep_total_length_m: tep.mep_total_length_m.head,
        }
    });
    let mut branch_views = Vec::with_capacity(branches.len());
    for b in branches {
        branch_views.push(build_branch_view(&state, &repo.id, b)?);
    }
    Ok(Json(RepoDetailResponse {
        automatic_checks: state.automatic_checks,
        repo,
        branches: branch_views,
        recent_commits,
        standards,
        open_mr_count,
        pipeline_count,
        total_commit_count,
        artifact_count,
        library_family_count,
        main_metrics,
    }))
}

pub async fn get_standards(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
) -> Result<Json<StandardsConfig>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    Ok(Json(vcs.get_standards(&repo.id)?))
}

pub async fn put_standards(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(config): Json<StandardsConfig>,
) -> Result<Json<StandardsConfig>, FactoryApiError> {
    let (repo_id, saved, open_mrs) = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let saved = vcs.put_standards(&repo.id, &config)?;
        let mrs: Vec<u64> = if state.automatic_checks {
            vcs.list_mrs(&repo.id)?
                .into_iter()
                .filter(|m| m.status == MergeRequestStatus::Open)
                .map(|m| m.number)
                .collect()
        } else {
            Vec::new()
        };
        (repo.id, saved, mrs)
    };
    for mr_num in open_mrs {
        state.run_and_store_gates_for_mr(&repo_id, mr_num)?;
    }
    Ok(Json(saved))
}

pub async fn list_waivers(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<RuleWaiver>>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    Ok(Json(vcs.get_standards(&repo.id)?.waivers))
}

pub async fn add_waiver(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<CreateWaiverRequest>,
) -> Result<(StatusCode, Json<Vec<RuleWaiver>>), FactoryApiError> {
    let (repo_id, waivers, open_mrs) = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mut cfg = vcs.get_standards(&repo.id)?;
        let now = factory_vcs::store::now_ms();
        cfg.waivers.push(RuleWaiver {
            id: format!("waiv:{}", Uuid::new_v4().simple()),
            rule_code: req.rule_code.trim().to_owned(),
            entity_id: req.entity_id,
            reason: req.reason.trim().to_owned(),
            approved_by: req.approved_by.unwrap_or_else(|| "gip".to_owned()),
            expires_at_ms: req.expires_at_ms,
            created_at_ms: now,
        });
        let saved = vcs.put_standards(&repo.id, &cfg)?;
        let mrs: Vec<u64> = if state.automatic_checks {
            vcs.list_mrs(&repo.id)?
                .into_iter()
                .filter(|m| m.status == MergeRequestStatus::Open)
                .map(|m| m.number)
                .collect()
        } else {
            Vec::new()
        };
        (repo.id, saved.waivers, mrs)
    };
    for mr_num in open_mrs {
        state.run_and_store_gates_for_mr(&repo_id, mr_num)?;
    }
    Ok((StatusCode::CREATED, Json(waivers)))
}

pub async fn delete_waiver(
    State(state): State<FactoryState>,
    Path((slug, waiver_id)): Path<(String, String)>,
) -> Result<Json<Vec<RuleWaiver>>, FactoryApiError> {
    let (repo_id, waivers, open_mrs) = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mut cfg = vcs.get_standards(&repo.id)?;
        let before = cfg.waivers.len();
        cfg.waivers.retain(|w| w.id != waiver_id);
        if cfg.waivers.len() == before {
            return Err(VcsError::NotFound(format!("waiver '{waiver_id}' not found")).into());
        }
        let saved = vcs.put_standards(&repo.id, &cfg)?;
        let mrs: Vec<u64> = if state.automatic_checks {
            vcs.list_mrs(&repo.id)?
                .into_iter()
                .filter(|m| m.status == MergeRequestStatus::Open)
                .map(|m| m.number)
                .collect()
        } else {
            Vec::new()
        };
        (repo.id, saved.waivers, mrs)
    };
    for mr_num in open_mrs {
        state.run_and_store_gates_for_mr(&repo_id, mr_num)?;
    }
    Ok(Json(waivers))
}

pub async fn sync_branch(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<SyncBranchRequest>,
) -> Result<Json<SyncBranchResponse>, FactoryApiError> {
    let author = req.author.unwrap_or_else(|| "architect".to_owned());
    let (repo_id, target_name, mut branch, target_branch, src_model, tgt_model, lca_model) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        let target_name = req.target.unwrap_or_else(|| repo.default_branch.clone());
        let target_branch = vcs.get_branch(&repo.id, &target_name)?;
        if branch.protected {
            return Err(VcsError::ProtectedBranch(branch.name).into());
        }
        if branch.head_commit == target_branch.head_commit {
            let repo_id = repo.id;
            drop(vcs);
            let view = build_branch_view(&state, &repo_id, branch)?;
            return Ok(Json(SyncBranchResponse {
                status: "upToDate",
                branch: view,
                commit: None,
                conflicts: Vec::new(),
            }));
        }
        let lca_hash = find_lca(
            &vcs,
            &repo.id,
            &branch.head_commit,
            &target_branch.head_commit,
        )?;
        if lca_hash.as_deref() == Some(target_branch.head_commit.as_str()) {
            let repo_id = repo.id;
            drop(vcs);
            let view = build_branch_view(&state, &repo_id, branch)?;
            return Ok(Json(SyncBranchResponse {
                status: "upToDate",
                branch: view,
                commit: None,
                conflicts: Vec::new(),
            }));
        }
        let src_model = vcs.load_model_arc(&repo.id, &branch.head_commit)?;
        let tgt_model = vcs.load_model_arc(&repo.id, &target_branch.head_commit)?;
        let lca_model = match &lca_hash {
            Some(h) => vcs.load_model_arc(&repo.id, h)?,
            None => Arc::new(BimboModel::empty_site("site:main", "Site")),
        };
        (
            repo.id,
            target_name,
            branch,
            target_branch,
            src_model,
            tgt_model,
            lca_model,
        )
    };
    let dirty =
        state.branch_dirty_status(&repo_id, &branch.head_commit, &branch.workspace_doc_id)?;
    if dirty.is_dirty
        || req
            .expected_revision
            .is_some_and(|r| r != dirty.live_revision)
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "WORKSPACE_DIRTY",
            "The workspace has changed. Review and commit the draft before syncing.",
        ));
    }
    match three_way_merge(&lca_model, &src_model, &tgt_model, &BTreeMap::new())? {
        MergeOutcome::Clean { model } => {
            let commit = {
                let mut vcs = state.lock_vcs()?;
                if vcs.get_branch(&repo_id, &branch.name)? != branch
                    || vcs.get_branch(&repo_id, &target_name)? != target_branch
                {
                    return Err(VcsError::MergeBlocked(
                        "Branches have changed. Sync again.".into(),
                    )
                    .into());
                }
                state.sync_workspace_checked(
                    &branch.workspace_doc_id,
                    &model,
                    &author,
                    Some(dirty.live_revision),
                )?;
                vcs.commit_sync(&branch, &target_branch, &model, &author)?
            };
            branch.head_commit.clone_from(&commit.hash);
            state.refresh_open_mrs_for_branch(&repo_id, &branch.name)?;
            let view = build_branch_view(&state, &repo_id, branch)?;
            Ok(Json(SyncBranchResponse {
                status: "synced",
                branch: view,
                commit: Some(commit),
                conflicts: Vec::new(),
            }))
        }
        MergeOutcome::Conflicts { conflicts } => {
            let view = build_branch_view(&state, &repo_id, branch)?;
            Ok(Json(SyncBranchResponse {
                status: "conflicts",
                branch: view,
                commit: None,
                conflicts,
            }))
        }
        MergeOutcome::ValidationFailed { errors } => Err(FactoryApiError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            body: crate::error::ApiErrorBody {
                code: "MERGE_VALIDATION_FAILED".to_owned(),
                message: "The merge would violate model invariants.".to_owned(),
                errors,
                details: None,
            },
        }),
    }
}

#[derive(Deserialize)]
pub struct BranchFilter {
    name: Option<String>,
}

pub async fn list_branches(
    State(state): State<FactoryState>,
    Query(filter): Query<BranchFilter>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<BranchView>>, FactoryApiError> {
    let (repo_id, branches) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branches = if let Some(name) = filter.name {
            vec![vcs.get_branch(&repo.id, &name)?]
        } else {
            vcs.list_branches(&repo.id)?
        };
        (repo.id, branches)
    };
    let mut out = Vec::with_capacity(branches.len());
    for b in branches {
        out.push(build_branch_view(&state, &repo_id, b)?);
    }
    Ok(Json(out))
}

pub async fn create_branch(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<CreateBranchRequest>,
) -> Result<(StatusCode, Json<BranchView>), FactoryApiError> {
    let (repo, branch) = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let reference = req.from_ref.as_deref().unwrap_or(&repo.default_branch);
        let head_model = if let Some(rev) = req.from_workspace_revision {
            let source = vcs.get_branch(&repo.id, reference)?;
            let snapshot = state.engine.get_snapshot(&source.workspace_doc_id)?;
            if snapshot.revision != rev {
                return Err(FactoryApiError::new(
                    StatusCode::CONFLICT,
                    "REVISION_CONFLICT",
                    "The draft has changed. Refresh the branch list.",
                ));
            }
            snapshot
        } else {
            (*vcs.load_model_arc(&repo.id, &vcs.resolve_ref(&repo.id, reference)?)?).clone()
        };
        let branch = vcs.create_branch(&repo, &req.name, Some(reference))?;
        if let Err(err) = state
            .engine
            .import_model(Some(branch.workspace_doc_id.clone()), head_model)
        {
            vcs.delete_branch(&repo.id, &branch.name)?;
            return Err(err.into());
        }
        (repo, branch)
    };
    let view = build_branch_view(&state, &repo.id, branch)?;
    Ok((StatusCode::CREATED, Json(view)))
}

pub async fn reset_branch_workspace(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<ResetBranchRequest>,
) -> Result<Json<BranchView>, FactoryApiError> {
    let (repo_id, branch) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        let head_model = vcs.load_model_arc(&repo.id, &branch.head_commit)?;
        state.sync_workspace_checked(
            &branch.workspace_doc_id,
            &head_model,
            "reset",
            req.expected_revision,
        )?;
        (repo.id, branch)
    };
    Ok(Json(build_branch_view(&state, &repo_id, branch)?))
}

pub async fn delete_branch(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<DeleteBranchRequest>,
) -> Result<StatusCode, FactoryApiError> {
    let mut vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let branch = vcs.validate_branch_deletion(&repo.id, &req.branch)?;
    let head = vcs.load_model_arc(&repo.id, &branch.head_commit)?;
    let live = state.engine.get_snapshot(&branch.workspace_doc_id)?;
    if live.entities != head.entities {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "WORKSPACE_DIRTY",
            "Commit or discard the draft before deleting the branch.",
        ));
    }
    // Keep the VCS lock until deletion completes. A clean workspace can be
    // reconstructed from the branch if publication to the VCS database fails.
    if !state
        .engine
        .delete_document_at_revision(&branch.workspace_doc_id, live.revision)?
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "REVISION_CONFLICT",
            "A new Studio edit prevented branch deletion.",
        ));
    }
    vcs.delete_branch(&repo.id, &req.branch)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn apply_intent_to_branch(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<BranchIntentRequest>,
) -> Result<Json<BranchIntentResponse>, FactoryApiError> {
    let (repo_id, branch) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        (repo.id, branch)
    };
    if branch.protected {
        return Err(VcsError::ProtectedBranch(format!(
            "Branch '{}' is read-only. Create a working branch.",
            branch.name
        ))
        .into());
    }

    let live = state.edit_snapshot(&branch, req.commit)?;
    let mut id_gen = UuidIdGenerator::new();
    let tx_id = format!("tx:{}", Uuid::new_v4());
    let compiled = compile_intent(&live, &req.intent, &tx_id, &mut id_gen)?;
    let actor = req.actor.as_deref().unwrap_or("mcp-agent");
    let intent_json = serde_json::to_value(&req.intent).ok();
    let new_rev = commit_compiled_to_workspace(
        &state,
        &branch.workspace_doc_id,
        &compiled,
        actor,
        intent_json,
    )?;

    let mut vcs_commit = None;
    let mut updated_branch = branch;
    if req.commit {
        let next_snapshot = apply_patch(&live, &compiled.patch)
            .map_err(|e| VcsError::InvalidArgument(e.to_string()))?;
        let msg = req
            .message
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(&compiled.summary);
        let c = state.lock_vcs()?.commit_to_branch(
            &updated_branch,
            None,
            &next_snapshot,
            actor,
            ActorType::AiAgent,
            msg,
            Some(&compiled.summary),
        )?;
        updated_branch = state
            .lock_vcs()?
            .get_branch(&repo_id, &updated_branch.name)?;
        vcs_commit = Some(c);
        state.refresh_open_mrs_for_branch(&repo_id, &updated_branch.name)?;
    }

    let branch_view = build_branch_view(&state, &repo_id, updated_branch)?;
    Ok(Json(BranchIntentResponse {
        branch: branch_view,
        revision: new_rev,
        summary: compiled.summary,
        commit: vcs_commit,
    }))
}

pub async fn list_commits(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Query(query): Query<CommitsQuery>,
) -> Result<Json<Vec<CommitRecord>>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let head_hash = match &query.reference {
        Some(r) if !r.trim().is_empty() => Some(vcs.resolve_ref(&repo.id, r)?),
        _ => None,
    };
    let commits = vcs.list_commits(&repo.id, head_hash.as_deref(), query.limit.unwrap_or(50))?;
    Ok(Json(commits))
}

pub async fn create_commit(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<CreateCommitRequest>,
) -> Result<(StatusCode, Json<CommitRecord>), FactoryApiError> {
    let (repo_id, branch) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        (repo.id, branch)
    };
    if branch.protected {
        return Err(VcsError::ProtectedBranch(format!(
            "Branch '{}' is protected. Open a merge request.",
            branch.name
        ))
        .into());
    }

    if req
        .expected_head_commit
        .as_ref()
        .is_some_and(|h| h != &branch.head_commit)
    {
        return Err(stale_draft());
    }
    let live_model =
        state.ensure_branch_workspace(&repo_id, &branch.head_commit, &branch.workspace_doc_id)?;
    if req
        .expected_revision
        .is_some_and(|r| r != live_model.revision)
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "REVISION_CONFLICT",
            "The draft has changed since you opened this page. Review it before committing.",
        ));
    }

    if !req.allow_empty {
        let head_model = state
            .lock_vcs()?
            .load_model_arc(&repo_id, &branch.head_commit)?;
        let diff = diff_models(
            &head_model,
            &live_model,
            Some(branch.head_commit.clone()),
            "live".to_owned(),
        )?;
        if diff.summary.added == 0 && diff.summary.modified == 0 && diff.summary.deleted == 0 {
            return Err(FactoryApiError::new(
                StatusCode::BAD_REQUEST,
                "EMPTY_COMMIT",
                "The branch workspace has no uncommitted changes.",
            ));
        }
    }

    let author = req.author.as_deref().unwrap_or("architect");
    let actor_type = req.actor_type.unwrap_or(ActorType::Human);
    let commit = state.lock_vcs()?.commit_to_branch(
        &branch,
        None,
        &live_model,
        author,
        actor_type,
        &req.message,
        req.intent_summary.as_deref(),
    )?;
    state.refresh_open_mrs_for_branch(&repo_id, &branch.name)?;

    Ok((StatusCode::CREATED, Json(commit)))
}

pub async fn get_commit(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
) -> Result<Json<CommitDetailResponse>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
    let commit = vcs.get_commit(&repo.id, &full_hash)?;
    let model = vcs.load_model_arc(&repo.id, &full_hash)?;
    let summary = bimbo_engine::build_summary_view(&commit.hash, &model);
    Ok(Json(CommitDetailResponse { commit, summary }))
}

pub async fn get_commit_render_plan(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
    Query(query): Query<RenderQuery>,
    headers: HeaderMap,
) -> Result<Response, FactoryApiError> {
    let bmbp_version = parse_bmbp_version(query.v)?;
    let opts = RenderPlanOptions {
        include_spaces: query.spaces.unwrap_or(true),
        include_openings: query.openings.unwrap_or(true),
        include_grid: query.grid.unwrap_or(true),
        quality: query.quality.unwrap_or(GeometryQuality::Export),
        instanced: bmbp_version == 2,
        ..RenderPlanOptions::default()
    };
    let binary = query.binary.unwrap_or(false);

    let (repo_id, full_hash) = {
        let state_clone = state.clone();
        tokio::task::spawn_blocking(move || -> Result<(String, String), FactoryApiError> {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            Ok((repo.id, full_hash))
        })
        .await
        .map_err(|err| {
            FactoryApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                format!("blocking task failed: {err}"),
            )
        })??
    };

    if binary {
        let opts_key = render_opts_cache_key(&opts);
        let key = format!("commit:{repo_id}:{full_hash}:v{bmbp_version}:{opts_key}");
        if let Some(cached) = state.bmbp_cache.get(&key) {
            return Ok(binary_payload_response(&headers, &cached, true));
        }
        let state_clone = state.clone();
        let cached = run_heavy_blocking(&state, move || {
            let model = state_clone
                .lock_vcs()?
                .load_model_arc(&repo_id, &full_hash)?;
            let plan = build_render_plan(&model, &opts);
            cached_binary_from_plan(bmbp_version, &plan)
        })
        .await?;
        let stored = state.bmbp_cache.insert(key, cached);
        return Ok(binary_payload_response(&headers, &stored, true));
    }

    let state_clone = state.clone();
    let plan = run_heavy_blocking(&state, move || {
        let model = state_clone
            .lock_vcs()?
            .load_model_arc(&repo_id, &full_hash)?;
        Ok(build_render_plan(&model, &opts))
    })
    .await?;
    Ok(Json(plan).into_response())
}

pub async fn export_commit_ifc(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
) -> Result<Response, FactoryApiError> {
    let state_clone = state.clone();
    run_heavy_blocking(&state, move || {
        let (short_hash, model) = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            let model = vcs.load_model_arc(&repo.id, &full_hash)?;
            (full_hash[..full_hash.len().min(8)].to_owned(), model)
        };
        let opts = RenderPlanOptions {
            include_spaces: true,
            include_grid: false,
            quality: GeometryQuality::Export,
            ..RenderPlanOptions::default()
        };
        let plan = build_render_plan(&model, &opts);
        let step = export_model_to_ifc43(&model, &plan)?;
        let disp = format!("attachment; filename=\"{slug}-{short_hash}.ifc\"");
        Ok((
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    "application/x-step; charset=utf-8".to_owned(),
                ),
                (header::CONTENT_DISPOSITION, disp),
            ],
            step,
        )
            .into_response())
    })
    .await
}

pub async fn export_commit_glb(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
) -> Result<Response, FactoryApiError> {
    let state_clone = state.clone();
    run_heavy_blocking(&state, move || {
        let (short_hash, model) = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            let model = vcs.load_model_arc(&repo.id, &full_hash)?;
            (full_hash[..full_hash.len().min(8)].to_owned(), model)
        };
        let opts = RenderPlanOptions {
            include_grid: false,
            quality: GeometryQuality::Export,
            ..RenderPlanOptions::default()
        };
        let plan = build_render_plan(&model, &opts);
        let bytes = export_render_plan_to_glb(&plan)?;
        let disp = format!("attachment; filename=\"{slug}-{short_hash}.glb\"");
        Ok((
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "model/gltf-binary".to_owned()),
                (header::CONTENT_DISPOSITION, disp),
            ],
            bytes,
        )
            .into_response())
    })
    .await
}

pub async fn get_commit_quantities(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
) -> Result<Json<QuantityReport>, FactoryApiError> {
    let state_clone = state.clone();
    let report = run_heavy_blocking(&state, move || {
        let (full_hash, model) = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            let model = vcs.load_model_arc(&repo.id, &full_hash)?;
            (full_hash, model)
        };
        Ok(compute_quantities(&full_hash, &model, None))
    })
    .await?;
    Ok(Json(report))
}

pub async fn get_commit_norms(
    State(state): State<FactoryState>,
    Path((slug, hash)): Path<(String, String)>,
) -> Result<Json<bimbo_engine::NormsReport>, FactoryApiError> {
    let state_clone = state.clone();
    let report = run_heavy_blocking(&state, move || {
        let (model, cfg) = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            let model = vcs.load_model_arc(&repo.id, &full_hash)?;
            let cfg = vcs.get_standards(&repo.id)?;
            (model, cfg)
        };
        Ok(evaluate_norms(&model, &cfg.norms.config))
    })
    .await?;
    Ok(Json(report))
}

pub async fn get_commit_storey_svg(
    State(state): State<FactoryState>,
    Path((slug, hash, storey_id)): Path<(String, String, String)>,
    Query(query): Query<SvgStyleQuery>,
) -> Result<Response, FactoryApiError> {
    let state_clone = state.clone();
    run_heavy_blocking(&state, move || {
        let model = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let full_hash = vcs.resolve_ref(&repo.id, &hash)?;
            vcs.load_model_arc(&repo.id, &full_hash)?
        };
        storey_svg(&model, &storey_id, query.style.as_deref())
    })
    .await
}

fn storey_svg(
    model: &BimboModel,
    storey_id: &str,
    style: Option<&str>,
) -> Result<Response, FactoryApiError> {
    let opts = SvgOptions {
        drafting: style == Some("drafting"),
        ..SvgOptions::default()
    };
    let svg = render_storey_svg(model, storey_id, &opts)?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        svg,
    )
        .into_response())
}

pub async fn diff_refs(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Query(query): Query<DiffQuery>,
) -> Result<Json<DiffResponse>, FactoryApiError> {
    let state_clone = state.clone();
    let resp = run_heavy_blocking(&state, move || {
        let (base_commit, head_commit, base_model, head_model) = {
            let vcs = state_clone.lock_vcs()?;
            let repo = vcs.get_repo_by_slug(&slug)?;
            let base_commit = vcs.resolve_ref(&repo.id, &query.base)?;
            let head_commit = vcs.resolve_ref(&repo.id, &query.head)?;
            let base_model = vcs.load_model_arc(&repo.id, &base_commit)?;
            let head_model = vcs.load_model_arc(&repo.id, &head_commit)?;
            (base_commit, head_commit, base_model, head_model)
        };

        let diff = diff_models(
            &base_model,
            &head_model,
            Some(base_commit.clone()),
            head_commit.clone(),
        )?;
        let tep_diff = compute_tep_diff(&base_model, &head_model);
        let delta_clashes = compute_delta_clashes(&base_model, &head_model);

        Ok(DiffResponse {
            base_commit,
            head_commit,
            diff,
            tep_diff,
            delta_clashes,
        })
    })
    .await?;
    Ok(Json(resp))
}

pub async fn list_mrs(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<MrListItem>>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let mrs = vcs.list_mrs(&repo.id)?;
    let mut out = Vec::with_capacity(mrs.len());
    for mr in mrs {
        let latest_run = vcs
            .latest_gate_run(&mr.id)?
            .filter(|r| r.base_commit == mr.base_commit && r.head_commit == mr.head_commit);
        let gate_status = latest_run.as_ref().map(|g| g.overall_status);
        let latest_gates = latest_run
            .map(|g| {
                g.gates
                    .into_iter()
                    .map(|s| GateStageSummary {
                        id: s.id,
                        name: s.name,
                        status: s.status,
                        blocking: s.blocking,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut threads = vcs.list_threads(&mr.id)?;
        if !state.automatic_checks {
            threads.retain(|t| t.source == ReviewSource::Human);
        }
        let open_thread_count = threads
            .iter()
            .filter(|t| t.status == ThreadStatus::Open)
            .count();
        let unresolved_blocker_count = threads
            .iter()
            .filter(|t| t.status == ThreadStatus::Open && t.severity == ReviewSeverity::Blocker)
            .count();
        out.push(MrListItem {
            mr,
            gate_status,
            latest_gates,
            open_thread_count,
            unresolved_blocker_count,
        });
    }
    Ok(Json(out))
}

pub async fn list_repo_pipelines(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Query(query): Query<PipelinesQuery>,
) -> Result<Json<Vec<RepoPipelineRun>>, FactoryApiError> {
    let limit = query.limit.unwrap_or(50);
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    Ok(Json(vcs.list_gate_runs_for_repo(&repo.id, limit)?))
}

pub async fn list_mr_pipelines(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    Query(query): Query<PipelinesQuery>,
) -> Result<Json<Vec<GateRunRecord>>, FactoryApiError> {
    let limit = query.limit.unwrap_or(20);
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let mr = vcs.get_mr_by_number(&repo.id, number)?;
    Ok(Json(vcs.list_gate_runs_for_mr(&mr.id, limit)?))
}

pub async fn create_mr(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<CreateMrRequest>,
) -> Result<(StatusCode, Json<MrDetailResponse>), FactoryApiError> {
    let (repo_id, mr_num) = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let target = req.target_branch.as_deref().unwrap_or(&repo.default_branch);
        let author = req.author.as_deref().unwrap_or("architect");
        let mr = vcs.create_mr(
            &repo.id,
            &req.title,
            &req.description,
            &req.source_branch,
            target,
            author,
        )?;
        (repo.id, mr.number)
    };
    if state.automatic_checks {
        state.run_and_store_gates_for_mr(&repo_id, mr_num)?;
    }
    let detail = build_mr_detail(&state, &slug, mr_num)?;
    Ok((StatusCode::CREATED, Json(detail)))
}

fn stale_draft() -> FactoryApiError {
    FactoryApiError::new(
        StatusCode::CONFLICT,
        "STALE_REVIEW",
        "The branch or draft has changed. Refresh the comparison.",
    )
}

pub async fn get_mr(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    Query(query): Query<MrReadQuery>,
) -> Result<Json<MrDetailResponse>, FactoryApiError> {
    let state_clone = state.clone();
    let detail = run_heavy_blocking(&state, move || {
        read_mr_detail(&state_clone, &slug, number, query)
    })
    .await?;
    Ok(Json(detail))
}

pub async fn check_mr(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
) -> Result<Json<MrDetailResponse>, FactoryApiError> {
    let repo_id = state.lock_vcs()?.get_repo_by_slug(&slug)?.id;
    state.run_and_store_gates_for_mr(&repo_id, number)?;
    Ok(Json(build_mr_detail(&state, &slug, number)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignRequest {
    base_draft: Option<DraftRef>,
    head_draft: Option<DraftRef>,
    expected_draft_revision: Option<u64>,
    query: bimbo_engine::design::DesignQuery,
    base: Option<String>,
    head: Option<String>,
    mr: Option<u64>,
    expected_base_commit: Option<String>,
    expected_head_commit: Option<String>,
    expected_mode: Option<String>,
}

#[derive(Deserialize)]
struct DraftRef {
    branch: String,
    revision: u64,
}

fn design_snapshot(
    state: &FactoryState,
    repo_id: &str,
    reference: Option<&str>,
    draft: Option<DraftRef>,
) -> Result<Arc<BimboModel>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let hash = vcs.resolve_ref(repo_id, reference.unwrap_or("main"))?;
    if let Some(d) = draft {
        let branch = vcs.get_branch(repo_id, &d.branch)?;
        let live = state.engine.get_snapshot(&branch.workspace_doc_id)?;
        if hash != branch.head_commit || live.revision != d.revision {
            return Err(stale_draft());
        }
        return Ok(Arc::new(live));
    }
    Ok(vcs.load_model_arc(repo_id, &hash)?)
}

pub async fn design_refs(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<(String, String)>>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    Ok(Json(vcs.design_refs(&repo.id)?))
}

pub async fn design(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<DesignRequest>,
) -> Result<Json<Value>, FactoryApiError> {
    if req.query.revision.is_some() || req.query.base_revision.is_some() {
        return Err(VcsError::InvalidArgument(
            "Specify base and head or a merge request number.".into(),
        )
        .into());
    }
    let state_clone = state.clone();
    let val = run_heavy_blocking(&state, move || {
        let repo_id = state_clone.lock_vcs()?.get_repo_by_slug(&slug)?.id;
        let (base, head) = if let Some(number) = req.mr {
            let snap = state_clone.get_or_build_review_snapshot(
                &repo_id,
                number,
                req.expected_draft_revision.is_some(),
            )?;
            if req.expected_draft_revision != snap.ctx.draft_revision
                || req.expected_base_commit.as_deref() != Some(&snap.ctx.mr.base_commit)
                || req.expected_head_commit.as_deref() != Some(&snap.ctx.mr.head_commit)
                || req.expected_mode.as_deref() != Some(&snap.ctx.evaluation_mode)
            {
                return Err(FactoryApiError::new(
                    StatusCode::CONFLICT,
                    "STALE_REVIEW",
                    "The model has changed. Reopen the merge request.",
                ));
            }
            (
                Some(Arc::clone(&snap.ctx.base_model)),
                Arc::clone(&snap.ctx.eval_head_model),
            )
        } else {
            let same = req.base == req.head && req.base_draft.is_none() && req.head_draft.is_none();
            let base = if same {
                None
            } else {
                Some(design_snapshot(
                    &state_clone,
                    &repo_id,
                    req.base.as_deref(),
                    req.base_draft,
                )?)
            };
            (
                base,
                design_snapshot(&state_clone, &repo_id, req.head.as_deref(), req.head_draft)?,
            )
        };
        let cfg = state_clone
            .lock_vcs()?
            .get_standards(&repo_id)?
            .norms
            .config;
        Ok(bimbo_engine::design::analyze_with_norms(
            base.as_deref(),
            head.as_ref(),
            &req.query,
            &cfg,
        )?)
    })
    .await?;
    Ok(Json(val))
}

fn review_for_render(
    state: &FactoryState,
    slug: &str,
    number: u64,
    query: &MrRenderPlanQuery,
) -> Result<Arc<CachedReviewSnapshot>, FactoryApiError> {
    let repo_id = state.lock_vcs()?.get_repo_by_slug(slug)?.id;
    let snap = state.get_or_build_review_snapshot(
        &repo_id,
        number,
        query.expected_draft_revision.is_some(),
    )?;
    if query.expected_draft_revision != snap.ctx.draft_revision
        || query
            .expected_base_commit
            .as_ref()
            .is_some_and(|h| h != &snap.ctx.mr.base_commit)
        || query
            .expected_head_commit
            .as_ref()
            .is_some_and(|h| h != &snap.ctx.mr.head_commit)
        || query
            .expected_mode
            .as_ref()
            .is_some_and(|mode| mode != &snap.ctx.evaluation_mode)
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "STALE_REVIEW",
            "The model changed while loading the 3D view. Refresh the comparison.",
        ));
    }
    Ok(snap)
}

pub async fn get_mr_storey_svg(
    State(state): State<FactoryState>,
    Path((slug, number, storey_id)): Path<(String, u64, String)>,
    Query(query): Query<MrRenderPlanQuery>,
) -> Result<Response, FactoryApiError> {
    let state_clone = state.clone();
    run_heavy_blocking(&state, move || {
        let snap = review_for_render(&state_clone, &slug, number, &query)?;
        storey_svg(
            &snap.ctx.eval_head_model,
            &storey_id,
            query.style.as_deref(),
        )
    })
    .await
}

pub async fn get_mr_render_plan(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    Query(query): Query<MrRenderPlanQuery>,
    headers: HeaderMap,
) -> Result<Response, FactoryApiError> {
    let bmbp_version = parse_bmbp_version(query.v)?;
    let scope = parse_mr_scope(query.scope.as_deref())?;
    let side = if query.side.as_deref() == Some("base") {
        "base"
    } else {
        "head"
    };
    let opts = RenderPlanOptions {
        include_spaces: query.spaces.unwrap_or(true),
        include_openings: query.openings.unwrap_or(true),
        include_grid: query.grid.unwrap_or(true),
        quality: query.quality.unwrap_or(GeometryQuality::Export),
        instanced: bmbp_version == 2,
        ..RenderPlanOptions::default()
    };
    let binary = query.binary.unwrap_or(false);

    let snap = {
        let state_clone = state.clone();
        let slug_clone = slug.clone();
        let query_clone = MrRenderPlanQuery {
            style: query.style.clone(),
            binary: query.binary,
            expected_draft_revision: query.expected_draft_revision,
            side: query.side.clone(),
            expected_base_commit: query.expected_base_commit.clone(),
            expected_head_commit: query.expected_head_commit.clone(),
            expected_mode: query.expected_mode.clone(),
            spaces: query.spaces,
            grid: query.grid,
            openings: query.openings,
            v: query.v,
            quality: query.quality,
            scope: query.scope.clone(),
        };
        run_heavy_blocking(&state, move || {
            review_for_render(&state_clone, &slug_clone, number, &query_clone)
        })
        .await?
    };

    if binary {
        let opts_key = render_opts_cache_key(&opts);
        let key = format!(
            "mr:{}:{number}:{}:{}:{:?}:{side}:{scope}:v{bmbp_version}:{opts_key}",
            snap.ctx.mr.repo_id,
            snap.ctx.mr.base_commit,
            snap.ctx.mr.head_commit,
            snap.ctx.draft_revision
        );
        if let Some(cached) = state.bmbp_cache.get(&key) {
            return Ok(binary_payload_response(&headers, &cached, false));
        }
        let cached = run_heavy_blocking(&state, move || {
            let plan = build_mr_scoped_render_plan(&snap, side, scope, &opts);
            cached_binary_from_plan(bmbp_version, &plan)
        })
        .await?;
        let stored = state.bmbp_cache.insert(key, cached);
        return Ok(binary_payload_response(&headers, &stored, false));
    }

    let plan = run_heavy_blocking(&state, move || {
        Ok(build_mr_scoped_render_plan(&snap, side, scope, &opts))
    })
    .await?;
    Ok(Json(plan).into_response())
}

pub async fn set_mr_status(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    Json(req): Json<SetMrStatusRequest>,
) -> Result<Json<MrDetailResponse>, FactoryApiError> {
    let repo_id = {
        let mut vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mr = vcs.get_mr_by_number(&repo.id, number)?;
        vcs.set_mr_status(&repo.id, &mr.id, req.status)?;
        repo.id
    };
    state.invalidate_mr_caches(&repo_id, number);
    if state.automatic_checks && req.status == MergeRequestStatus::Open {
        state.run_and_store_gates_for_mr(&repo_id, number)?;
    }
    Ok(Json(build_mr_detail(&state, &slug, number)?))
}

pub async fn create_mr_thread(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    Json(req): Json<CreateThreadRequest>,
) -> Result<(StatusCode, Json<ReviewThreadRecord>), FactoryApiError> {
    let mut vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let mr = vcs.get_mr_by_number(&repo.id, number)?;
    let thread = vcs.create_thread(
        &mr.id,
        req.source.unwrap_or(ReviewSource::Human),
        req.severity.unwrap_or(ReviewSeverity::Info),
        &req.title,
        None,
        &req.anchor.unwrap_or_default(),
        req.author.as_deref().unwrap_or("reviewer"),
        req.actor_type.unwrap_or(ActorType::Human),
        &req.body,
        None,
        None,
    )?;
    Ok((StatusCode::CREATED, Json(thread)))
}

pub async fn add_thread_comment(
    State(state): State<FactoryState>,
    Path((slug, number, thread_id)): Path<(String, u64, String)>,
    Json(req): Json<AddCommentRequest>,
) -> Result<Json<ReviewThreadRecord>, FactoryApiError> {
    let mut vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let mr = vcs.get_mr_by_number(&repo.id, number)?;
    let updated = vcs.add_comment(
        &mr.id,
        &thread_id,
        req.author.as_deref().unwrap_or("reviewer"),
        req.actor_type.unwrap_or(ActorType::Human),
        &req.body,
    )?;
    Ok(Json(updated))
}

pub async fn resolve_mr_thread(
    State(state): State<FactoryState>,
    Path((slug, number, thread_id)): Path<(String, u64, String)>,
    req: Option<Json<ResolveThreadRequest>>,
) -> Result<Json<ReviewThreadRecord>, FactoryApiError> {
    let resolved = req.and_then(|r| r.resolved).unwrap_or(true);
    let status = if resolved {
        ThreadStatus::Resolved
    } else {
        ThreadStatus::Open
    };
    let mut vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let mr = vcs.get_mr_by_number(&repo.id, number)?;
    let updated = vcs.set_thread_status(&mr.id, &thread_id, status)?;
    Ok(Json(updated))
}

#[allow(clippy::too_many_arguments)]
fn publish_autofix(
    state: &FactoryState,
    mr: &MergeRequestRecord,
    branch: &BranchRecord,
    revision: u64,
    model: &BimboModel,
    actor: &str,
    description: (&str, &str),
    thread_ids: &[String],
) -> Result<(), FactoryApiError> {
    if branch.protected {
        return Err(VcsError::ProtectedBranch(branch.name.clone()).into());
    }
    let mut vcs = state.lock_vcs()?;
    let standards = vcs.get_standards(&mr.repo_id)?;
    crate::state::require_current_review(&vcs, mr, &standards)?;
    let current = vcs.latest_gate_run(&mr.id)?.is_some_and(|run| {
        run.base_commit == mr.base_commit
            && run.head_commit == mr.head_commit
            && run
                .gates
                .iter()
                .find(|g| g.id == "schema")
                .is_some_and(|g| g.details["standards"] == json!(standards))
    });
    if !current {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "STALE_REVIEW",
            "Run checks with the current versions and settings before applying fixes.",
        ));
    }
    if branch.head_commit != mr.head_commit {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "STALE_REVIEW",
            "Run checks again before applying fixes.",
        ));
    }
    state.sync_workspace_checked(&branch.workspace_doc_id, model, actor, Some(revision))?;
    let commit = vcs.commit_to_branch(
        branch,
        None,
        model,
        actor,
        ActorType::AiAgent,
        description.0,
        Some(description.1),
    )?;
    for id in thread_ids {
        vcs.mark_thread_fix_applied(&mr.id, id, &commit.hash, actor)?;
    }
    drop(vcs);
    state.refresh_open_mrs_for_branch(&mr.repo_id, &branch.name)
}

pub async fn apply_thread_fix(
    State(state): State<FactoryState>,
    Path((slug, number, thread_id)): Path<(String, u64, String)>,
    req: Option<Json<ApplyFixRequest>>,
) -> Result<Json<MrDetailResponse>, FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or_default();
    let actor = body.actor.unwrap_or_else(|| "ai-autofix-bot".to_owned());
    let (repo_id, mr, branch, thread, head_model) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mr = vcs.get_mr_by_number(&repo.id, number)?;
        let branch = vcs.get_branch(&repo.id, &mr.source_branch)?;
        let thread = vcs.get_thread(&mr.id, &thread_id)?;
        let head_model = vcs.load_model_arc(&repo.id, &branch.head_commit)?;
        (repo.id, mr, branch, thread, head_model)
    };

    if mr.status != MergeRequestStatus::Open {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MR_NOT_OPEN",
            "Only open merge requests can receive fixes.",
        ));
    }

    let dirty =
        state.branch_dirty_status(&repo_id, &branch.head_commit, &branch.workspace_doc_id)?;
    if dirty.is_dirty && !body.force {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "WORKSPACE_DIRTY",
            format!(
                "Branch '{}' has uncommitted Studio edits (+{} ~{} -{}). Commit or discard them before applying the fix.",
                branch.name, dirty.added, dirty.modified, dirty.deleted
            ),
        )
        .with_details(json!(dirty)));
    }

    if thread.status != ThreadStatus::Open {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "THREAD_NOT_OPEN",
            "This discussion is already resolved.",
        ));
    }
    let intent_val = thread.suggested_intent.ok_or_else(|| {
        FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "NO_SUGGESTED_FIX",
            "No automatic fix is available for this discussion.",
        )
    })?;
    let intent: Intent =
        serde_json::from_value(intent_val).map_err(|e| VcsError::Serialization(e.to_string()))?;

    let mut id_gen = UuidIdGenerator::new();
    let tx_id = format!("fix:{}", Uuid::new_v4());
    let compiled = compile_intent(&head_model, &intent, &tx_id, &mut id_gen)?;
    let fixed_model = apply_patch(&head_model, &compiled.patch)
        .map_err(|e| VcsError::InvalidArgument(e.to_string()))?;
    if let Err(errors) = validate_model(&fixed_model) {
        return Err(VcsError::Validation(errors).into());
    }

    let commit_msg = format!(
        "fix(ai): {} ({})",
        thread
            .suggested_fix_label
            .as_deref()
            .unwrap_or(&thread.title),
        thread.rule_code.as_deref().unwrap_or("review")
    );

    publish_autofix(
        &state,
        &mr,
        &branch,
        dirty.live_revision,
        &fixed_model,
        &actor,
        (&commit_msg, &compiled.summary),
        &[thread.id],
    )?;
    Ok(Json(build_mr_detail(&state, &slug, number)?))
}

pub async fn apply_all_fixes(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    req: Option<Json<ApplyFixRequest>>,
) -> Result<Json<MrDetailResponse>, FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or_default();
    let actor = body.actor.unwrap_or_else(|| "ai-autofix-bot".to_owned());
    let (repo_id, mr, branch, threads, mut working_model) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mr = vcs.get_mr_by_number(&repo.id, number)?;
        let branch = vcs.get_branch(&repo.id, &mr.source_branch)?;
        let threads = vcs.list_threads(&mr.id)?;
        let head_model = vcs.load_model_arc(&repo.id, &branch.head_commit)?;
        (repo.id, mr, branch, threads, (*head_model).clone())
    };

    if mr.status != MergeRequestStatus::Open {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MR_NOT_OPEN",
            "Only open merge requests can receive fixes.",
        ));
    }

    let dirty =
        state.branch_dirty_status(&repo_id, &branch.head_commit, &branch.workspace_doc_id)?;
    if dirty.is_dirty && !body.force {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "WORKSPACE_DIRTY",
            format!(
                "Branch '{}' has uncommitted Studio edits (+{} ~{} -{}). Commit or discard them before applying fixes.",
                branch.name, dirty.added, dirty.modified, dirty.deleted
            ),
        )
        .with_details(json!(dirty)));
    }

    let standards = {
        let vcs = state.lock_vcs()?;
        vcs.get_standards(&repo_id)?
    };
    let mut applied_thread_ids = Vec::new();
    let mut applied_summaries = Vec::new();

    for thread in &threads {
        if thread.status != ThreadStatus::Open {
            continue;
        }
        let mut active_intent: Option<Intent> = None;
        if thread.source == ReviewSource::CiClash && thread.anchor.entity_ids.len() == 2 {
            // Re-run clash detection on the updated working_model so sequentially shifted segments
            // never rely on stale clash points/offsets.
            let mut key_pair = [
                thread.anchor.entity_ids[0].clone(),
                thread.anchor.entity_ids[1].clone(),
            ];
            key_pair.sort();
            let current = detect_clashes(&working_model, standards.clearance_m)
                .into_iter()
                .find(|c| {
                    let k = clash_key(c);
                    k.a == key_pair[0] && k.b == key_pair[1]
                });
            let Some(current_clash) = current else {
                // Earlier fix already resolved this clash!
                continue;
            };
            if let Some((fresh_intent, _)) = suggest_mep_clash_fix(&working_model, &current_clash) {
                active_intent = serde_json::from_value::<Intent>(fresh_intent).ok();
            }
        }
        if active_intent.is_none() {
            if let Some(intent_val) = &thread.suggested_intent {
                active_intent = serde_json::from_value::<Intent>(intent_val.clone()).ok();
            }
        }
        let Some(intent) = active_intent else {
            continue;
        };
        let mut id_gen = UuidIdGenerator::new();
        let tx_id = format!("fix:{}", Uuid::new_v4());
        let Ok(compiled) = compile_intent(&working_model, &intent, &tx_id, &mut id_gen) else {
            continue;
        };
        let Ok(candidate) = apply_patch(&working_model, &compiled.patch) else {
            continue;
        };
        if validate_model(&candidate).is_ok() {
            working_model = candidate;
            applied_thread_ids.push(thread.id.clone());
            applied_summaries.push(
                thread
                    .suggested_fix_label
                    .clone()
                    .unwrap_or_else(|| thread.title.clone()),
            );
        }
    }

    if applied_thread_ids.is_empty() {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "NO_APPLICABLE_FIXES",
            "No automatic fixes are available for the open discussions.",
        ));
    }

    let commit_msg = format!(
        "fix(review): apply {} suggested fixes",
        applied_thread_ids.len()
    );
    let intent_summary = applied_summaries.join("; ");

    publish_autofix(
        &state,
        &mr,
        &branch,
        dirty.live_revision,
        &working_model,
        &actor,
        (&commit_msg, &intent_summary),
        &applied_thread_ids,
    )?;
    Ok(Json(build_mr_detail(&state, &slug, number)?))
}

pub async fn merge_mr(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    req: Option<Json<MergeMrRequest>>,
) -> Result<Json<MergeMrResponse>, FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or_default();
    let author = body.author.as_deref().unwrap_or("lead-architect");

    let repo_id = state.lock_vcs()?.get_repo_by_slug(&slug)?.id;
    let ctx = state.resolve_candidate(&repo_id, number, true, &body.conflict_resolutions, false)?;
    let mr = &ctx.mr;
    let Some((source, target)) = &ctx.branches else {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MR_NOT_OPEN",
            format!("MR !{number} is already {:?}", mr.status),
        ));
    };
    if body
        .expected_head_commit
        .as_ref()
        .is_some_and(|h| h != &mr.head_commit)
        || body
            .expected_base_commit
            .as_ref()
            .is_some_and(|h| h != &mr.base_commit)
    {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "STALE_REVIEW",
            "A branch changed after you opened the merge request. Refresh and review the changes.",
        ));
    }
    if !ctx.conflicts.is_empty() {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MERGE_CONFLICTS",
            format!(
                "Remaining conflicts ({}). Choose a resolution for each element.",
                ctx.conflicts.len()
            ),
        )
        .with_details(json!({"conflicts": ctx.conflicts})));
    }
    if !ctx.merge_validation_errors.is_empty() {
        return Err(VcsError::Validation(ctx.merge_validation_errors).into());
    }
    let dirty =
        state.branch_dirty_status(&repo_id, &target.head_commit, &target.workspace_doc_id)?;
    if dirty.is_dirty {
        return Err(FactoryApiError::new(StatusCode::CONFLICT, "WORKSPACE_DIRTY",
            format!("Merging would affect the draft on '{}'. Save it on a separate branch or discard it first.", target.name))
            .with_details(json!(dirty)));
    }
    let standards = state.lock_vcs()?.get_standards(&repo_id)?;
    state.edit_snapshot(source, true)?;
    if mr.base_commit == mr.head_commit {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "EMPTY_MERGE",
            "Both branches point to the same commit.",
        ));
    }
    if state.automatic_checks {
        // The source-only fallback is useful for review, never for publishing.
        // Re-evaluate the exact resolved model and use this run, not the latest
        // run of a possibly concurrent review.
        let run = state.run_context_gates(&ctx, &standards, &body.conflict_resolutions)?;
        let failed: Vec<_> = run
            .gates
            .iter()
            .filter(|g| g.blocking && g.status == GateStatus::Fail)
            .map(|g| format!("{}: {}", g.name, g.summary))
            .collect();
        if !failed.is_empty() {
            return Err(FactoryApiError::new(
                StatusCode::CONFLICT,
                "MERGE_BLOCKED_BY_GATES",
                format!(
                    "Checks on the merged model blocked the merge. {}",
                    failed.join("; ")
                ),
            )
            .with_details(json!({"failedGates":failed, "gateRunId":run.id})));
        }
    }
    let merged_model = &ctx.eval_head_model;
    let merge_message = body
        .message
        .as_deref()
        .filter(|m| !m.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            format!(
                "merge(!{number}): {} -> {}",
                mr.source_branch, mr.target_branch
            )
        });

    let merge_commit = {
        let mut vcs = state.lock_vcs()?;
        crate::state::require_current_review(&vcs, mr, &standards)?;
        if vcs.list_threads(&mr.id)?.iter().any(|t| {
            t.source == ReviewSource::Human
                && t.status == ThreadStatus::Open
                && t.severity == ReviewSeverity::Blocker
        }) {
            return Err(FactoryApiError::new(
                StatusCode::CONFLICT,
                "MERGE_BLOCKED_BY_THREADS",
                "A reviewer has an unresolved blocking comment.",
            ));
        }
        // Studio uses a separate mutex/database. The revision is compared again
        // inside commit_patch even if the VCS branch has not advanced.
        state.sync_workspace_checked(
            &target.workspace_doc_id,
            merged_model,
            author,
            Some(dirty.live_revision),
        )?;
        vcs.commit_to_branch(
            target,
            Some(mr),
            merged_model,
            author,
            ActorType::Human,
            &merge_message,
            Some(&format!("3-way merge of MR !{number}")),
        )?
    };

    state.invalidate_mr_caches(&repo_id, number);

    if state.automatic_checks {
        state.build_and_store_artifacts(
            &repo_id,
            &slug,
            &merge_commit.hash,
            Some(&target.name),
            Some(number),
            None,
            merged_model,
            author,
        )?;
        state.refresh_open_mrs_for_branch(&repo_id, &target.name)?;
    }

    let detail = build_mr_detail(&state, &slug, number)?;
    Ok(Json(MergeMrResponse {
        merge_commit,
        detail,
    }))
}

// ---------- Build Artifacts Routes ----------

pub async fn list_repo_artifacts(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Query(query): Query<ArtifactsQuery>,
) -> Result<Json<Vec<BuildArtifactRecord>>, FactoryApiError> {
    let kind = match query
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(ArtifactKind::parse(raw).ok_or_else(|| {
            FactoryApiError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_ARTIFACT_KIND",
                format!("unknown artifact kind '{raw}'"),
            )
        })?),
        None => None,
    };
    let gate_run_id = query
        .gate_run_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let limit = query.limit.unwrap_or(100);
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    Ok(Json(vcs.list_build_artifacts(
        &repo.id,
        kind,
        query.mr_number,
        gate_run_id,
        limit,
    )?))
}

pub async fn build_repo_artifacts(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    req: Option<Json<BuildArtifactsRequest>>,
) -> Result<(StatusCode, Json<Vec<BuildArtifactRecord>>), FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or_default();
    let actor = body.actor.as_deref().unwrap_or("manual-build");

    let (repo_id, branch_name, commit_hash, model) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let reference = body
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&repo.default_branch)
            .to_owned();
        let branch_opt = vcs.get_branch(&repo.id, &reference).ok().map(|b| b.name);
        let commit_hash = vcs.resolve_ref(&repo.id, &reference)?;
        let model = vcs.load_model_arc(&repo.id, &commit_hash)?;
        (repo.id, branch_opt, commit_hash, model)
    };

    let created = state.build_and_store_artifacts(
        &repo_id,
        &slug,
        &commit_hash,
        branch_name.as_deref(),
        None,
        None,
        &model,
        actor,
    )?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn download_repo_artifact(
    State(state): State<FactoryState>,
    Path((slug, artifact_id)): Path<(String, String)>,
) -> Result<Response, FactoryApiError> {
    let (meta, data) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        vcs.get_build_artifact_download(&repo.id, &artifact_id)?
    };
    let disp = format!(
        "attachment; filename=\"{}\"",
        meta.filename.replace('"', "_")
    );
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, meta.content_type),
            (header::CONTENT_DISPOSITION, disp),
            (header::ETAG, format!("\"{}\"", meta.sha256)),
        ],
        data,
    )
        .into_response())
}

// ---------- Global Asset Store Routes ----------

fn default_content_type_for_format(fmt: &str) -> &'static str {
    match fmt {
        "glb" => "model/gltf-binary",
        "step" | "ifc" => "application/x-step; charset=utf-8",
        "svg" => "image/svg+xml; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub async fn list_assets(
    State(state): State<FactoryState>,
) -> Result<Json<Vec<AssetRecord>>, FactoryApiError> {
    state.ensure_default_library_seeded()?;
    let vcs = state.lock_vcs()?;
    Ok(Json(vcs.list_factory_assets()?))
}

pub async fn upload_asset(
    State(state): State<FactoryState>,
    Query(query): Query<UploadAssetQuery>,
    body: Bytes,
) -> Result<(StatusCode, Json<AssetRecord>), FactoryApiError> {
    if body.is_empty() {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "EMPTY_ASSET",
            "Empty asset file",
        ));
    }
    let format = query
        .format
        .as_deref()
        .unwrap_or("glb")
        .trim()
        .to_ascii_lowercase();
    let name = query
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("asset.{format}"));
    let description = query.description.as_deref().unwrap_or("");
    let content_type = query
        .content_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_content_type_for_format(&format));
    let created_by = query.created_by.as_deref().unwrap_or("designer");
    let tags: Vec<String> = query
        .tags
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();

    if matches!(format.as_str(), "glb" | "step" | "brep") {
        // Sync directly with BimEngine asset store so Live Studio / FamilyType MeshRef can resolve it immediately.
        state.engine.put_asset(&format, &body)?;
    }

    let asset = state.lock_vcs()?.put_factory_asset(
        &name,
        description,
        &format,
        content_type,
        &tags,
        &body,
        created_by,
    )?;
    Ok((StatusCode::CREATED, Json(asset)))
}

pub async fn download_asset(
    State(state): State<FactoryState>,
    Path(sha256): Path<String>,
) -> Result<Response, FactoryApiError> {
    let blob = state
        .lock_vcs()?
        .get_factory_asset(&sha256)?
        .ok_or_else(|| {
            FactoryApiError::new(
                StatusCode::NOT_FOUND,
                "ASSET_NOT_FOUND",
                format!("asset '{sha256}' not found"),
            )
        })?;
    let disp = format!(
        "attachment; filename=\"{}\"",
        blob.meta.name.replace('"', "_")
    );
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, blob.meta.content_type),
            (header::CONTENT_DISPOSITION, disp),
            (header::ETAG, format!("\"{}\"", blob.meta.sha256)),
        ],
        blob.data,
    )
        .into_response())
}

// ---------- Global Family Library & Instantiation Routes ----------

fn build_family_intent_batch(
    live_opt: Option<&BimboModel>,
    family: &FamilyRecord,
    eval: &EvaluatedFamily,
    storey_id: &str,
    instance_id: Option<&str>,
    instance_name: &str,
    placement: HostPlacement,
) -> Intent {
    let (mut items, lib_meta) = library_definitions(live_opt, family, eval);
    items.push(BatchItem {
        as_ref: None,
        intent: Box::new(Intent::PlaceFamilyInstance {
            id: instance_id.map(ToOwned::to_owned),
            storey_id: storey_id.to_owned(),
            type_id: eval.type_id.clone(),
            name: instance_name.to_owned(),
            placement,
            mirrored: false,
            material_override_id: None,
            scale: None,
            meta: Some(lib_meta),
        }),
    });
    Intent::Batch { items }
}

pub(crate) fn library_definitions(
    live_opt: Option<&BimboModel>,
    family: &FamilyRecord,
    eval: &EvaluatedFamily,
) -> (Vec<BatchItem>, EntityMeta) {
    let mut items = Vec::new();

    for mat in &eval.required_materials {
        let already = live_opt.is_some_and(|m| m.entities.contains_key(&mat.id));
        if !already {
            items.push(BatchItem {
                as_ref: None,
                intent: Box::new(Intent::CreateMaterial {
                    id: Some(mat.id.clone()),
                    name: mat.name.clone(),
                    category: mat.category,
                    color: mat.color.clone(),
                    opacity: mat.opacity,
                    density_kg_m3: None,
                    thermal_conductivity_wmk: None,
                    fire_class: None,
                    strength_grade: None,
                    meta: None,
                }),
            });
        }
    }

    let lib_meta = EntityMeta {
        external_ref: Some(ExternalRef {
            ifc_guid: None,
            source_system: Some("bimbo-factory-library".to_owned()),
            source_id: Some(format!("{}@{}", family.id, family.version)),
        }),
        ..EntityMeta::default()
    };

    let has_type = live_opt.is_some_and(|m| m.entities.contains_key(&eval.type_id));
    if !has_type {
        items.push(BatchItem {
            as_ref: None,
            intent: Box::new(Intent::CreateFamilyType {
                id: Some(eval.type_id.clone()),
                name: eval.type_name.clone(),
                category: eval.category,
                hosting: eval.hosting,
                shape: eval.shape.clone(),
                connectors: eval.connectors.clone(),
                allow_scale_override: false,
                ifc_class_hint: eval.ifc_class_hint.clone(),
                meta: Some(lib_meta.clone()),
            }),
        });
    }
    (items, lib_meta)
}

pub async fn list_families(
    State(state): State<FactoryState>,
) -> Result<Json<Vec<FamilyRecord>>, FactoryApiError> {
    state.ensure_default_library_seeded()?;
    let vcs = state.lock_vcs()?;
    Ok(Json(vcs.list_families()?))
}

pub async fn get_family(
    State(state): State<FactoryState>,
    Path(id): Path<String>,
) -> Result<Json<FamilyRecord>, FactoryApiError> {
    state.ensure_default_library_seeded()?;
    let vcs = state.lock_vcs()?;
    Ok(Json(vcs.get_family(&id)?))
}

pub async fn create_family(
    State(state): State<FactoryState>,
    Json(req): Json<CreateFamilyRequest>,
) -> Result<(StatusCode, Json<FamilyRecord>), FactoryApiError> {
    if !req.bbox_min.iter().all(|v| v.is_finite())
        || !req.bbox_max.iter().all(|v| v.is_finite())
        || (0..3).any(|i| req.bbox_min[i] >= req.bbox_max[i])
    {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_BBOX",
            "bboxMin and bboxMax must be finite and satisfy bboxMin[i] < bboxMax[i]",
        ));
    }

    let asset = state
        .lock_vcs()?
        .get_factory_asset(&req.asset_sha256)?
        .ok_or_else(|| {
            FactoryApiError::new(
                StatusCode::NOT_FOUND,
                "ASSET_NOT_FOUND",
                format!("asset '{}' not found in factory store", req.asset_sha256),
            )
        })?;
    if asset.meta.format != "glb" {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "UNSUPPORTED_FAMILY_ASSET",
            "new library families from uploaded assets currently require format 'glb'",
        ));
    }

    let clean_slug = factory_vcs::validate_slug(&req.slug)?;
    let shape = ShapeAsset::MeshRef {
        sha256: asset.meta.sha256.clone(),
        format: MeshFormat::Glb,
        bbox_min: req.bbox_min,
        bbox_max: req.bbox_max,
    };
    let record = FamilyRecord {
        id: format!("fam:{clean_slug}"),
        slug: clean_slug,
        name: req.name,
        description: req.description,
        category: req.category,
        hosting: req.hosting,
        kind: FamilyKind::Static,
        version: req
            .version
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("1.0.0")
            .to_owned(),
        ifc_class_hint: req.ifc_class_hint,
        tags: req.tags,
        asset_sha256: Some(asset.meta.sha256),
        params_schema: Vec::new(),
        definition: json!({
            "shape": shape,
            "connectors": [],
            "requiredMaterials": [],
        }),
        created_by: req
            .created_by
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("designer")
            .to_owned(),
        created_at_ms: 0,
        updated_at_ms: 0,
    };

    let saved = state.lock_vcs()?.create_family(&record)?;
    Ok((StatusCode::CREATED, Json(saved)))
}

pub async fn preview_family(
    State(state): State<FactoryState>,
    Path(id): Path<String>,
    req: Option<Json<PreviewFamilyRequest>>,
) -> Result<Json<FamilyPreviewResponse>, FactoryApiError> {
    state.ensure_default_library_seeded()?;
    let body = req.map(|r| r.0).unwrap_or_default();
    let family = state
        .lock_vcs()?
        .family_version(&id, body.version.as_deref())?;
    let evaluated = evaluate_family(&family, &body.params)?;
    let intent_batch = build_family_intent_batch(
        None,
        &family,
        &evaluated,
        "storey:1",
        None,
        &evaluated.type_name,
        HostPlacement::Free {
            placement: Placement3 {
                position: [4.0, 2.0, 0.0],
                rotation: quat_from_z_angle(0.0),
            },
        },
    );
    Ok(Json(FamilyPreviewResponse {
        family,
        evaluated,
        intent_batch,
    }))
}

pub async fn instantiate_family_on_branch(
    State(state): State<FactoryState>,
    Path(slug): Path<String>,
    Json(req): Json<InstantiateFamilyRequest>,
) -> Result<Json<InstantiateFamilyResponse>, FactoryApiError> {
    if !req.position.iter().all(|v| v.is_finite()) || !req.rotation_deg.is_finite() {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_PLACEMENT",
            "position and rotationDeg must be finite numbers",
        ));
    }

    state.ensure_default_library_seeded()?;
    let (repo_id, branch, family) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let branch = vcs.get_branch(&repo.id, &req.branch)?;
        let family = vcs.family_version(&req.family_id, req.version.as_deref())?;
        (repo.id, branch, family)
    };
    if branch.protected {
        return Err(VcsError::ProtectedBranch(format!(
            "Branch '{}' is read-only. Create a working branch.",
            branch.name
        ))
        .into());
    }

    let evaluated = evaluate_family(&family, &req.params)?;
    let live = state.edit_snapshot(&branch, req.commit)?;

    if let Some(sha) = &family.asset_sha256 {
        if state.engine.get_asset(sha)?.is_none() {
            let blob = state
                .lock_vcs()?
                .get_factory_asset(sha)?
                .ok_or_else(|| VcsError::NotFound(format!("Family file {sha} not found")))?;
            state.engine.put_asset(&blob.meta.format, &blob.data)?;
        }
    }

    crate::versions::check_target(&live, &family, &evaluated)?;
    let instance_id = format!(
        "inst:lib_{}_{}",
        family.slug.replace('-', "_"),
        &Uuid::new_v4().simple().to_string()[..8]
    );
    let instance_name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&evaluated.type_name)
        .to_owned();
    let rot_rad = req.rotation_deg.to_radians();
    let placement = HostPlacement::Free {
        placement: Placement3 {
            position: req.position,
            rotation: quat_from_z_angle(rot_rad),
        },
    };
    let batch_intent = build_family_intent_batch(
        Some(&live),
        &family,
        &evaluated,
        &req.storey_id,
        Some(&instance_id),
        &instance_name,
        placement,
    );

    let mut id_gen = UuidIdGenerator::new();
    let tx_id = format!("tx:{}", Uuid::new_v4());
    let compiled = compile_intent(&live, &batch_intent, &tx_id, &mut id_gen)?;
    let actor = req.actor.as_deref().unwrap_or("library-ui");
    let intent_json = serde_json::to_value(&batch_intent).ok();
    let revision = commit_compiled_to_workspace(
        &state,
        &branch.workspace_doc_id,
        &compiled,
        actor,
        intent_json,
    )?;

    let mut updated_branch = branch.clone();
    let mut committed = None;
    if req.commit {
        let updated_model = apply_patch(&live, &compiled.patch)
            .map_err(|e| VcsError::InvalidArgument(e.to_string()))?;
        let msg = req
            .commit_message
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "feat(library): insert family '{}' ({})",
                    instance_name, family.slug
                )
            });
        let commit_rec = state.lock_vcs()?.commit_to_branch(
            &branch,
            None,
            &updated_model,
            actor,
            ActorType::Human,
            &msg,
            Some(&format!("Instantiate family {}", family.id)),
        )?;
        updated_branch = state.lock_vcs()?.get_branch(&repo_id, &branch.name)?;
        state.refresh_open_mrs_for_branch(&repo_id, &branch.name)?;
        committed = Some(commit_rec);
    }

    let branch_view = build_branch_view(&state, &repo_id, updated_branch)?;
    Ok(Json(InstantiateFamilyResponse {
        branch: branch_view,
        family_type_id: evaluated.type_id.clone(),
        instance_id,
        revision,
        commit: committed,
        evaluated,
    }))
}

pub(crate) fn commit_compiled_to_workspace(
    state: &FactoryState,
    workspace_doc_id: &str,
    compiled: &bimbo_intents::CompiledIntent,
    actor: &str,
    intent_json: Option<Value>,
) -> Result<u64, FactoryApiError> {
    let req_id = format!("req:{}", Uuid::new_v4());
    let commit_res = state.engine.commit_patch(
        workspace_doc_id,
        &req_id,
        compiled.patch.clone(),
        CommitMetadata {
            actor: actor.to_owned(),
            intent_json,
        },
    )?;

    match commit_res {
        CommitResult::Committed { change_set, .. } => {
            let rev = change_set.revision;
            let mut touched = compiled.created_ids.clone();
            touched.extend(compiled.updated_ids.clone());
            touched.extend(compiled.deleted_ids.clone());
            state
                .ws_hub
                .broadcast_change_set(workspace_doc_id, &change_set, touched);
            Ok(rev)
        }
        CommitResult::Conflict { current_revision } => Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "REVISION_CONFLICT",
            format!("workspace conflict at revision {current_revision}"),
        )),
        CommitResult::Rejected {
            message, errors, ..
        } => Err(FactoryApiError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            body: crate::error::ApiErrorBody {
                code: "PATCH_REJECTED".to_owned(),
                message,
                errors,
                details: None,
            },
        }),
    }
}
