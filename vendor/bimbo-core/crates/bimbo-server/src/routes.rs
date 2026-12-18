use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bimbo_engine::{
    coordination_report, dependent_entity_ids, evaluate_norms, BimEngine, ChangeSet,
    CommitMetadata, CommitResult, CoordinationReport, DocumentSummary, DocumentSummaryView,
    EngineError, EntityQuery, InspectOptions, InspectResult, MepSystemTrace, NormsConfig,
    NormsReport, QuantityReport, QueryResult, RevisionRecord,
};
use bimbo_intents::{
    check_model, compile_intent, intent_json_schema, CompiledIntent, IntentError, UuidIdGenerator,
};
use bimbo_render_plan::{
    build_render_plan, build_render_plan_partial, encode_render_plan_binary_for_doc,
    encode_render_plan_binary_v2_for_doc, encode_render_plan_diff_binary_for_doc,
    encode_render_plan_diff_binary_v2_for_doc, export_ifc43_snapshot, export_render_plan_to_glb,
    render_storey_svg, GeometryQuality, RenderError, RenderPlan, RenderPlanOptions, SvgOptions,
};
use bimbo_schema::{
    apply_patch, collect_touched_ids as collect_patch_touched_set, entity_json_schema,
    model_json_schema, patch_transaction_json_schema, BimboModel, EntityId, PatchOp, BIMBO_FORMAT,
    BIMBO_VERSION,
};

use crate::cache::{binary_payload_response, CachedBinaryPayload};

use crate::dto::{
    ApiErrorBody, AssetUploadQuery, CheckResponse, ClashesQuery, ClashesResponse,
    CommitIntentRequest, CommitIntentResponse, CommitPatchRequest, CompiledIntentSummary,
    CreateDocRequest, EntityQueryUrlParams, ExportQuery, HealthResponse, ImportDocRequest,
    ImportQuery, InspectQuery, LogQuery, MissingAssetsResponse, PlanIntentRequest,
    PutAssetResponse, QuantitiesQuery, RenderPlanDiffQuery, RenderPlanQuery, SchemaBundleResponse,
    SvgQuery, UndoRedoRequest,
};
use crate::ServerState;

const DEFAULT_LOG_LIMIT: usize = 50;

pub struct ApiError {
    status: StatusCode,
    body: ApiErrorBody,
}

impl ApiError {
    fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ApiErrorBody {
                code: code.into(),
                message: message.into(),
                errors: Vec::new(),
                details: None,
            },
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<EngineError> for ApiError {
    fn from(err: EngineError) -> Self {
        match err {
            EngineError::DocumentNotFound(msg) => {
                Self::new(StatusCode::NOT_FOUND, "DOCUMENT_NOT_FOUND", msg)
            }
            EngineError::DocumentAlreadyExists(msg) => {
                Self::new(StatusCode::CONFLICT, "DOCUMENT_ALREADY_EXISTS", msg)
            }
            EngineError::InvalidArgument(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", msg)
            }
            EngineError::Validation(errors) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                body: ApiErrorBody {
                    code: "VALIDATION_FAILED".to_owned(),
                    message: format!("model validation failed ({} error(s))", errors.len()),
                    errors,
                    details: None,
                },
            },
            EngineError::Serialization(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "SERIALIZATION_ERROR", msg)
            }
            EngineError::Storage(msg) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR", msg)
            }
        }
    }
}

impl From<IntentError> for ApiError {
    fn from(err: IntentError) -> Self {
        let message = err.to_string();
        match err {
            IntentError::ValidationFailed(errors) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                body: ApiErrorBody {
                    code: "VALIDATION_FAILED".to_owned(),
                    message,
                    errors,
                    details: None,
                },
            },
            other => {
                let serialized = serde_json::to_value(&other).ok();
                let code = serialized
                    .as_ref()
                    .and_then(|v| v.get("code"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("INTENT_ERROR")
                    .to_owned();
                let details = serialized.as_ref().and_then(|v| v.get("details")).cloned();
                Self {
                    status: StatusCode::UNPROCESSABLE_ENTITY,
                    body: ApiErrorBody {
                        code,
                        message,
                        errors: Vec::new(),
                        details,
                    },
                }
            }
        }
    }
}

impl From<RenderError> for ApiError {
    fn from(err: RenderError) -> Self {
        match err {
            RenderError::StoreyNotFound(id) => Self::new(
                StatusCode::NOT_FOUND,
                "STOREY_NOT_FOUND",
                format!("storey not found: {id}"),
            ),
            RenderError::TriangulationFailed(msg) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "TRIANGULATION_FAILED",
                msg,
            ),
            RenderError::ExportFailed(msg) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "EXPORT_FAILED", msg)
            }
        }
    }
}

fn commit_result_response(result: CommitResult) -> Response {
    let status = match &result {
        CommitResult::Committed { .. } => StatusCode::OK,
        CommitResult::Conflict { .. } => StatusCode::CONFLICT,
        CommitResult::Rejected { .. } => StatusCode::UNPROCESSABLE_ENTITY,
    };
    (status, Json(result)).into_response()
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        ok: true,
        format: BIMBO_FORMAT.to_owned(),
        version: BIMBO_VERSION.to_owned(),
    })
}

pub async fn get_schema() -> Json<SchemaBundleResponse> {
    Json(SchemaBundleResponse {
        model: model_json_schema(),
        entity: entity_json_schema(),
        patch: patch_transaction_json_schema(),
        intent: intent_json_schema(),
    })
}

pub async fn list_docs(
    State(state): State<ServerState>,
) -> Result<Json<Vec<DocumentSummary>>, ApiError> {
    let docs = state.engine.list_documents()?;
    Ok(Json(docs))
}

pub async fn create_doc(
    State(state): State<ServerState>,
    Json(req): Json<CreateDocRequest>,
) -> Result<(StatusCode, Json<DocumentSummary>), ApiError> {
    let summary = state.engine.create_document(req.id, &req.name)?;
    Ok((StatusCode::CREATED, Json(summary)))
}

pub async fn delete_doc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.engine.delete_document(&doc_id)?;
    if let Ok(quoted_id) = serde_json::to_string(&doc_id) {
        let prefix = format!("[{quoted_id},");
        state.render_cache.remove_where(|k| k.starts_with(&prefix));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_doc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
) -> Result<Json<BimboModel>, ApiError> {
    let model = state.engine.get_snapshot(&doc_id)?;
    Ok(Json(model))
}

fn collect_touched_ids(ops: &[PatchOp]) -> Vec<EntityId> {
    let mut touched = BTreeSet::new();
    for op in ops {
        match op {
            PatchOp::ReplaceEntities { entities } => {
                touched.extend(entities.keys().cloned());
            }
            PatchOp::DeleteEntities { ids } => {
                touched.extend(ids.iter().cloned());
            }
        }
    }
    touched.into_iter().collect()
}

fn compute_invalidated_ids(
    engine: &BimEngine,
    doc_id: &str,
    pre_snapshot: Option<&BimboModel>,
    change_set: &ChangeSet,
) -> Vec<EntityId> {
    let touched = collect_touched_ids(&change_set.transaction.ops);
    if touched.is_empty() {
        return Vec::new();
    }
    let mut deps = BTreeSet::new();
    if let Some(pre) = pre_snapshot {
        deps.extend(dependent_entity_ids(pre, &touched));
    }
    if let Ok(post) = engine.get_snapshot(doc_id) {
        deps.extend(dependent_entity_ids(&post, &touched));
    }
    deps.extend(touched);
    deps.into_iter().collect()
}

pub async fn import_doc(
    State(state): State<ServerState>,
    Query(query): Query<ImportQuery>,
    Json(req): Json<ImportDocRequest>,
) -> Result<(StatusCode, Json<DocumentSummary>), ApiError> {
    let raw = serde_json::to_string(&req.model).map_err(|err| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "SERIALIZATION_ERROR",
            err.to_string(),
        )
    })?;
    let summary =
        state
            .engine
            .import_json_with_migration(req.id, &raw, query.migrate.unwrap_or(false))?;
    Ok((StatusCode::CREATED, Json(summary)))
}

pub async fn get_summary(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
) -> Result<Json<DocumentSummaryView>, ApiError> {
    let view = state.engine.summary(&doc_id)?;
    Ok(Json(view))
}

pub async fn query_entities(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(url_params): Query<EntityQueryUrlParams>,
    Json(mut query): Json<EntityQuery>,
) -> Result<Json<QueryResult>, ApiError> {
    if query.as_of_phase_id.is_none() {
        query.as_of_phase_id = url_params.as_of_phase_id;
    }
    let result = state.engine.query(&doc_id, &query)?;
    Ok(Json(result))
}

pub async fn inspect_entity(
    State(state): State<ServerState>,
    Path((doc_id, entity_id)): Path<(String, String)>,
    Query(query): Query<InspectQuery>,
) -> Result<Json<InspectResult>, ApiError> {
    let defaults = InspectOptions::default();
    let opts = InspectOptions {
        include_parent: query.parent.unwrap_or(defaults.include_parent),
        include_children: query.children.unwrap_or(defaults.include_children),
        include_type: query.include_type.unwrap_or(defaults.include_type),
        include_instances: query.instances.unwrap_or(defaults.include_instances),
    };
    let result = state.engine.inspect(&doc_id, &entity_id, &opts)?;
    match result {
        Some(res) => Ok(Json(res)),
        None => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "ENTITY_NOT_FOUND",
            format!("entity '{entity_id}' not found in document '{doc_id}'"),
        )),
    }
}

pub async fn check_doc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
) -> Result<Json<CheckResponse>, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let diagnostics = check_model(&snapshot);
    Ok(Json(CheckResponse {
        revision: snapshot.revision,
        diagnostics,
    }))
}

pub async fn get_log(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<RevisionRecord>>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LOG_LIMIT);
    let records = state.engine.revision_log(&doc_id, query.since, limit)?;
    Ok(Json(records))
}

pub async fn plan_intent(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Json(req): Json<PlanIntentRequest>,
) -> Result<Json<CompiledIntent>, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let mut id_gen = UuidIdGenerator;
    let compiled = compile_intent(&snapshot, &req.intent, "plan", &mut id_gen)?;
    Ok(Json(compiled))
}

pub async fn commit_intent(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Json(req): Json<CommitIntentRequest>,
) -> Result<Response, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    if req.base_revision != snapshot.revision {
        return Ok(commit_result_response(CommitResult::Conflict {
            current_revision: snapshot.revision,
        }));
    }

    let mut id_gen = UuidIdGenerator;
    let compiled = compile_intent(&snapshot, &req.intent, &req.request_id, &mut id_gen)?;
    let intent_json = serde_json::to_value(&req.intent).ok();
    let actor = req.actor.unwrap_or_else(|| "api".to_owned());

    let commit = state.engine.commit_patch(
        &doc_id,
        &req.request_id,
        compiled.patch,
        CommitMetadata { actor, intent_json },
    )?;

    match commit {
        CommitResult::Committed { ref change_set, .. } => {
            let invalidated_ids =
                compute_invalidated_ids(&state.engine, &doc_id, Some(&snapshot), change_set);
            state
                .ws_hub
                .broadcast_change_set(&doc_id, change_set, invalidated_ids);
            let response = CommitIntentResponse {
                commit,
                compiled: CompiledIntentSummary {
                    created_ids: compiled.created_ids,
                    updated_ids: compiled.updated_ids,
                    deleted_ids: compiled.deleted_ids,
                    ref_map: compiled.ref_map,
                    diagnostics: compiled.diagnostics,
                    summary: compiled.summary,
                },
            };
            Ok((StatusCode::OK, Json(response)).into_response())
        }
        other => Ok(commit_result_response(other)),
    }
}

pub async fn commit_patch(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Json(req): Json<CommitPatchRequest>,
) -> Result<Response, ApiError> {
    let pre_snapshot = state.engine.get_snapshot(&doc_id).ok();
    let actor = req.actor.unwrap_or_else(|| "api".to_owned());
    let commit = state.engine.commit_patch(
        &doc_id,
        &req.request_id,
        req.transaction,
        CommitMetadata {
            actor,
            intent_json: None,
        },
    )?;

    if let CommitResult::Committed { ref change_set, .. } = commit {
        let invalidated_ids =
            compute_invalidated_ids(&state.engine, &doc_id, pre_snapshot.as_ref(), change_set);
        state
            .ws_hub
            .broadcast_change_set(&doc_id, change_set, invalidated_ids);
    }

    Ok(commit_result_response(commit))
}

pub async fn undo_doc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Json(req): Json<UndoRedoRequest>,
) -> Result<Response, ApiError> {
    let pre_snapshot = state.engine.get_snapshot(&doc_id).ok();
    let actor = req.actor.unwrap_or_else(|| "api".to_owned());
    let commit = state
        .engine
        .undo(&doc_id, &req.request_id, req.base_revision, &actor)?;

    if let CommitResult::Committed { ref change_set, .. } = commit {
        let invalidated_ids =
            compute_invalidated_ids(&state.engine, &doc_id, pre_snapshot.as_ref(), change_set);
        state
            .ws_hub
            .broadcast_change_set(&doc_id, change_set, invalidated_ids);
    }

    Ok(commit_result_response(commit))
}

pub async fn redo_doc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Json(req): Json<UndoRedoRequest>,
) -> Result<Response, ApiError> {
    let pre_snapshot = state.engine.get_snapshot(&doc_id).ok();
    let actor = req.actor.unwrap_or_else(|| "api".to_owned());
    let commit = state
        .engine
        .redo(&doc_id, &req.request_id, req.base_revision, &actor)?;

    if let CommitResult::Committed { ref change_set, .. } = commit {
        let invalidated_ids =
            compute_invalidated_ids(&state.engine, &doc_id, pre_snapshot.as_ref(), change_set);
        state
            .ws_hub
            .broadcast_change_set(&doc_id, change_set, invalidated_ids);
    }

    Ok(commit_result_response(commit))
}

fn validate_finite_f64(value: Option<f64>, name: &str) -> Result<Option<f64>, ApiError> {
    match value {
        Some(v) if !v.is_finite() => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            format!("{name} must be a finite number"),
        )),
        Some(0.0) => Ok(Some(0.0)),
        other => Ok(other),
    }
}

fn parse_bmbp_version(v: Option<u32>) -> Result<u32, ApiError> {
    match v.unwrap_or(1) {
        1 => Ok(1),
        2 => Ok(2),
        other => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            format!("unsupported BMBP version {other}; expected 1 or 2"),
        )),
    }
}

async fn run_heavy_blocking<F, T>(state: &ServerState, f: F) -> Result<T, ApiError>
where
    F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    T: Send + 'static,
{
    let permit = Arc::clone(&state.heavy_semaphore)
        .acquire_owned()
        .await
        .map_err(|_| {
            ApiError::new(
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
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            format!("blocking task failed: {err}"),
        )
    })?
}

fn build_render_plan_options(query: RenderPlanQuery) -> Result<RenderPlanOptions, ApiError> {
    let defaults = RenderPlanOptions::default();
    let max_chord_err =
        validate_finite_f64(query.max_chord_err, "maxChordErr")?.unwrap_or(defaults.max_chord_err);
    let storey_ids = query.storey_ids.and_then(|raw| {
        let ids: Vec<String> = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            None
        } else {
            Some(ids)
        }
    });
    Ok(RenderPlanOptions {
        storey_ids,
        include_spaces: query.spaces.unwrap_or(defaults.include_spaces),
        include_openings: query.openings.unwrap_or(defaults.include_openings),
        include_grid: query.grid.unwrap_or(defaults.include_grid),
        phase_id: query.phase_id,
        include_rebar: query.include_rebar.unwrap_or(defaults.include_rebar),
        max_chord_err,
        quality: query.quality.unwrap_or(GeometryQuality::Export),
        instanced: query.v == Some(2),
    })
}

fn render_cache_key(
    doc_id: &str,
    revision: u64,
    bmbp_version: u32,
    opts: &RenderPlanOptions,
) -> String {
    serde_json::to_string(&(doc_id, revision, bmbp_version, opts)).unwrap_or_else(|_| {
        format!(
            "{doc_id}:{revision}:{bmbp_version}:{:?}:{}",
            opts.quality, opts.instanced
        )
    })
}

const MAX_RENDER_DIFF_REVISIONS: u64 = 256;

fn render_diff_resync_error(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "RENDER_DIFF_RESYNC_REQUIRED", message)
}

fn revision_tail_is_continuous(
    since_revision: u64,
    current_revision: u64,
    records: &[bimbo_engine::RevisionRecord],
) -> bool {
    if since_revision > current_revision {
        return false;
    }
    let expected_len = usize::try_from(current_revision - since_revision).unwrap_or(usize::MAX);
    if records.len() != expected_len {
        return false;
    }
    records.iter().enumerate().all(|(idx, rec)| {
        rec.revision == since_revision.saturating_add(u64::try_from(idx).unwrap_or(0) + 1)
    })
}

fn expand_render_diff_affected_ids(
    current_snapshot: &BimboModel,
    records: &[bimbo_engine::RevisionRecord],
) -> Result<BTreeSet<EntityId>, ApiError> {
    let mut affected = BTreeSet::new();
    let mut cursor = current_snapshot.clone();

    // Walk backwards through the exact applied transitions. Expanding dependencies in both the
    // post-state and reconstructed pre-state is required for deletion cases: for example, only
    // the pre-state still knows that a deleted Opening was hosted by a Wall that now needs a rebuild.
    for record in records.iter().rev() {
        let touched = collect_patch_touched_set(&record.forward_patch.ops);
        affected.extend(touched.iter().cloned());
        affected.extend(dependent_entity_ids(&cursor, &touched));

        let mut inverse = record.inverse_patch.clone();
        inverse.base_revision = cursor.revision;
        cursor = apply_patch(&cursor, &inverse).map_err(|err| {
            render_diff_resync_error(format!(
                "failed to reconstruct revision {} pre-state: {err}",
                record.revision
            ))
        })?;
        affected.extend(dependent_entity_ids(&cursor, &touched));
    }

    Ok(affected)
}

fn render_plan_options_from_diff_query(
    query: &RenderPlanDiffQuery,
) -> Result<RenderPlanOptions, ApiError> {
    build_render_plan_options(RenderPlanQuery {
        storey_ids: query.storey_ids.clone(),
        spaces: query.spaces,
        openings: query.openings,
        grid: query.grid,
        phase_id: query.phase_id.clone(),
        include_rebar: query.include_rebar,
        max_chord_err: query.max_chord_err,
        quality: query.quality,
        v: query.v,
    })
}

pub async fn get_render_plan_diff_binary(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<RenderPlanDiffQuery>,
) -> Result<Response, ApiError> {
    let since_revision = query.since_revision.ok_or_else(|| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            "sinceRevision query parameter is required",
        )
    })?;
    let bmbp_version = parse_bmbp_version(query.v)?;
    let opts = render_plan_options_from_diff_query(&query)?;

    let (snapshot, records) = state
        .engine
        .snapshot_with_revision_log_since(&doc_id, since_revision)?;

    if snapshot.revision.saturating_sub(since_revision) > MAX_RENDER_DIFF_REVISIONS {
        return Err(render_diff_resync_error(format!(
            "render diff range {} exceeds maximum {} revisions",
            snapshot.revision.saturating_sub(since_revision),
            MAX_RENDER_DIFF_REVISIONS
        )));
    }
    if !revision_tail_is_continuous(since_revision, snapshot.revision, &records) {
        return Err(render_diff_resync_error(format!(
            "revision history is not continuous for {since_revision}..={} in document '{doc_id}'",
            snapshot.revision
        )));
    }

    let bytes = run_heavy_blocking(&state, move || {
        let affected = expand_render_diff_affected_ids(&snapshot, &records)?;
        let affected_ids: Vec<EntityId> = affected.iter().cloned().collect();
        let mut plan = build_render_plan_partial(&snapshot, &opts, &affected);
        // A diff bbox covers only replacement geometry, not the full model. Keep it explicit rather
        // than letting clients accidentally treat it as full-model bounds.
        plan.world_aabb = None;

        let encoded = if bmbp_version == 2 {
            encode_render_plan_diff_binary_v2_for_doc(
                &doc_id,
                since_revision,
                &affected_ids,
                &plan,
            )?
        } else {
            encode_render_plan_diff_binary_for_doc(&doc_id, since_revision, &affected_ids, &plan)?
        };
        Ok(encoded)
    })
    .await?;

    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/octet-stream")],
        bytes,
    )
        .into_response())
}

pub async fn get_render_plan(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<RenderPlanQuery>,
) -> Result<Json<RenderPlan>, ApiError> {
    let opts = build_render_plan_options(query)?;
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let plan = run_heavy_blocking(&state, move || Ok(build_render_plan(&snapshot, &opts))).await?;
    Ok(Json(plan))
}

pub async fn get_render_plan_binary(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<RenderPlanQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let bmbp_version = parse_bmbp_version(query.v)?;
    let opts = build_render_plan_options(query)?;
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let cache_key = render_cache_key(&doc_id, snapshot.revision, bmbp_version, &opts);

    if let Some(cached) = state.render_cache.get(&cache_key) {
        return Ok(binary_payload_response(&headers, &cached, false));
    }

    let doc_id_for_encode = doc_id.clone();
    let cached = run_heavy_blocking(&state, move || {
        let plan = build_render_plan(&snapshot, &opts);
        let raw = if bmbp_version == 2 {
            encode_render_plan_binary_v2_for_doc(&doc_id_for_encode, &plan)?
        } else {
            encode_render_plan_binary_for_doc(&doc_id_for_encode, &plan)?
        };
        CachedBinaryPayload::from_raw(raw).map_err(|err| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "COMPRESSION_ERROR",
                format!("failed to gzip render plan payload: {err}"),
            )
        })
    })
    .await?;

    let stored = state.render_cache.insert(cache_key, cached);
    Ok(binary_payload_response(&headers, &stored, false))
}

pub async fn get_storey_svg(
    State(state): State<ServerState>,
    Path((doc_id, storey_id)): Path<(String, String)>,
    Query(query): Query<SvgQuery>,
) -> Result<Response, ApiError> {
    let defaults = SvgOptions::default();
    let margin_m = validate_finite_f64(query.margin, "margin")?.unwrap_or(defaults.margin_m);
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let opts = SvgOptions {
        width_px: query.width.unwrap_or(defaults.width_px),
        height_px: query.height.unwrap_or(defaults.height_px),
        margin_m,
        show_grid: query.grid.unwrap_or(defaults.show_grid),
        show_spaces: query.spaces.unwrap_or(defaults.show_spaces),
        show_labels: query.labels.unwrap_or(defaults.show_labels),
        drafting: query.style.as_deref() == Some("drafting"),
    };
    let working = query.working.unwrap_or(false);
    let phase = query.phase;
    let svg = run_heavy_blocking(&state, move || {
        if working {
            Ok(bimbo_render_plan::svg::render_working_plan(
                &snapshot,
                &storey_id,
                &opts,
                phase.as_deref(),
            )?)
        } else {
            Ok(render_storey_svg(&snapshot, &storey_id, &opts)?)
        }
    })
    .await?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        svg,
    )
        .into_response())
}

pub async fn put_asset(
    State(state): State<ServerState>,
    Path(format): Path<String>,
    body: Bytes,
) -> Result<Json<PutAssetResponse>, ApiError> {
    let clean_fmt = format.trim().to_ascii_lowercase();
    let byte_len = body.len();
    let sha256 = state.engine.put_asset(&clean_fmt, &body)?;
    Ok(Json(PutAssetResponse {
        sha256,
        format: clean_fmt,
        byte_len,
    }))
}

pub async fn post_asset(
    State(state): State<ServerState>,
    Query(query): Query<AssetUploadQuery>,
    body: Bytes,
) -> Result<Json<PutAssetResponse>, ApiError> {
    let clean_fmt = query
        .format
        .as_deref()
        .unwrap_or("glb")
        .trim()
        .to_ascii_lowercase();
    let byte_len = body.len();
    let sha256 = state.engine.put_asset(&clean_fmt, &body)?;
    Ok(Json(PutAssetResponse {
        sha256,
        format: clean_fmt,
        byte_len,
    }))
}

pub async fn get_asset(
    State(state): State<ServerState>,
    Path(sha256): Path<String>,
) -> Result<Response, ApiError> {
    let Some(blob) = state.engine.get_asset(&sha256)? else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "ASSET_NOT_FOUND",
            format!("asset '{sha256}' not found"),
        ));
    };
    let content_type = if blob.format == "glb" {
        "model/gltf-binary"
    } else {
        "application/octet-stream"
    };
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, content_type)],
        blob.data,
    )
        .into_response())
}

pub async fn get_missing_assets(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
) -> Result<Json<MissingAssetsResponse>, ApiError> {
    let missing_assets = state.engine.find_missing_assets_for_doc(&doc_id)?;
    Ok(Json(MissingAssetsResponse {
        doc_id,
        missing_assets,
    }))
}

pub async fn get_clashes(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<ClashesQuery>,
) -> Result<Json<ClashesResponse>, ApiError> {
    let clearance_m = validate_finite_f64(query.clearance, "clearance")?
        .unwrap_or(0.0)
        .max(0.0);
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let revision = snapshot.revision;
    let clashes = run_heavy_blocking(&state, move || {
        Ok(bimbo_engine::detect_clashes(&snapshot, clearance_m))
    })
    .await?;
    let total = clashes.len();
    Ok(Json(ClashesResponse {
        revision,
        doc_id,
        clearance_m,
        total,
        clashes,
    }))
}

pub async fn trace_mep_system(
    State(state): State<ServerState>,
    Path((doc_id, system_id)): Path<(String, String)>,
) -> Result<Json<MepSystemTrace>, ApiError> {
    let trace = state.engine.trace_mep_system(&doc_id, &system_id)?;
    Ok(Json(trace))
}

pub async fn design(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    config: Option<axum::Extension<NormsConfig>>,
    Json(query): Json<bimbo_engine::design::DesignQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(bimbo_engine::design::query_document_with_norms(
        &state.engine,
        &doc_id,
        &query,
        &config.map(|c| c.0).unwrap_or_default(),
    )?))
}

pub async fn get_coordination(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<QuantitiesQuery>,
) -> Result<Json<CoordinationReport>, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let phase_id = query.phase_id;
    let report = run_heavy_blocking(&state, move || {
        Ok(coordination_report(&snapshot, phase_id.as_deref())?)
    })
    .await?;
    Ok(Json(report))
}

pub async fn get_quantities(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<QuantitiesQuery>,
) -> Result<Json<QuantityReport>, ApiError> {
    let report = state
        .engine
        .compute_quantities(&doc_id, query.phase_id.as_deref())?;
    Ok(Json(report))
}

pub async fn get_norms(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    config: Option<axum::Extension<NormsConfig>>,
) -> Result<Json<NormsReport>, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let norms_config = config.map(|c| c.0).unwrap_or_default();
    let report =
        run_heavy_blocking(&state, move || Ok(evaluate_norms(&snapshot, &norms_config))).await?;
    Ok(Json(report))
}

pub async fn export_glb(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let opts = RenderPlanOptions {
        phase_id: query.phase_id,
        include_rebar: query.include_rebar.unwrap_or(false),
        include_grid: false,
        ..RenderPlanOptions::default()
    };
    let bytes = run_heavy_blocking(&state, move || {
        let plan = build_render_plan(&snapshot, &opts);
        Ok(export_render_plan_to_glb(&plan)?)
    })
    .await?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "model/gltf-binary")],
        bytes,
    )
        .into_response())
}

pub async fn export_ifc(
    State(state): State<ServerState>,
    Path(doc_id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let snapshot = state.engine.get_snapshot(&doc_id)?;
    let phase_id = query.phase_id;
    let include_rebar = query.include_rebar.unwrap_or(false);
    let step = run_heavy_blocking(&state, move || {
        Ok(export_ifc43_snapshot(
            &snapshot,
            phase_id.as_deref(),
            include_rebar,
        )?)
    })
    .await?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/x-step; charset=utf-8")],
        step,
    )
        .into_response())
}
