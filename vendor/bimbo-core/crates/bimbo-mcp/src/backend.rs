use std::collections::BTreeMap;
use std::sync::Arc;

use bimbo_engine::{
    coordination_report, evaluate_norms, BimEngine, ClashReport, CommitMetadata, CommitResult,
    CoordinationReport, DocumentSummary, DocumentSummaryView, EngineError, EntityQuery,
    InspectOptions, InspectResult, MepSystemTrace, NormsConfig, NormsReport, QuantityReport,
    QueryResult, RejectCode,
};
use bimbo_intents::{
    check_model, compile_intent, intent_json_schema, CompiledIntent, Diagnostic, IdGenerator,
    Intent, IntentError, UuidIdGenerator,
};
use bimbo_render_plan::{render_storey_svg, RenderError, SvgOptions};
use bimbo_schema::{
    entity_json_schema, model_json_schema, patch_transaction_json_schema, EntityId,
    PatchTransaction, ValidationError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SchemaTarget {
    Model,
    Entity,
    Patch,
    #[default]
    Intent,
}

impl SchemaTarget {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Entity => "entity",
            Self::Patch => "patch",
            Self::Intent => "intent",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitIntentSummary {
    pub created_ids: Vec<EntityId>,
    pub updated_ids: Vec<EntityId>,
    pub deleted_ids: Vec<EntityId>,
    pub ref_map: BTreeMap<String, EntityId>,
    pub diagnostics: Vec<Diagnostic>,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitIntentResponse {
    pub commit: CommitResult,
    pub compiled: CommitIntentSummary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckModelResponse {
    pub revision: u64,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("already exists: {0}")]
    AlreadyExists(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("revision conflict: current revision is {current_revision}")]
    Conflict { current_revision: u64 },
    #[error("commit rejected ({code}): {message}")]
    Rejected {
        code: String,
        message: String,
        errors: Vec<ValidationError>,
    },
    #[error(transparent)]
    Intent(#[from] IntentError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("internal engine error: {0}")]
    Engine(String),
    #[error("http transport error: {0}")]
    Transport(String),
    #[error("remote server returned HTTP {status}")]
    Remote { status: u16, body: Value },
}

impl From<EngineError> for BackendError {
    fn from(err: EngineError) -> Self {
        match err {
            EngineError::DocumentNotFound(msg) => Self::NotFound(msg),
            EngineError::DocumentAlreadyExists(msg) => Self::AlreadyExists(msg),
            EngineError::InvalidArgument(msg) => Self::InvalidArgument(msg),
            EngineError::Validation(errors) => Self::Rejected {
                code: "VALIDATION_FAILED".to_owned(),
                message: format!("model validation failed ({} error(s))", errors.len()),
                errors,
            },
            EngineError::Storage(msg) | EngineError::Serialization(msg) => Self::Engine(msg),
        }
    }
}

impl BackendError {
    pub fn to_error_json(&self) -> Value {
        match self {
            Self::NotFound(message) => json!({
                "code": "NOT_FOUND",
                "message": message,
            }),
            Self::AlreadyExists(message) => json!({
                "code": "ALREADY_EXISTS",
                "message": message,
            }),
            Self::InvalidArgument(message) => json!({
                "code": "INVALID_ARGUMENT",
                "message": message,
            }),
            Self::Conflict { current_revision } => json!({
                "code": "CONFLICT",
                "message": self.to_string(),
                "currentRevision": current_revision,
            }),
            Self::Rejected {
                code,
                message,
                errors,
            } => {
                let mut obj = serde_json::Map::new();
                obj.insert("code".into(), json!(code));
                obj.insert("message".into(), json!(message));
                if !errors.is_empty() {
                    obj.insert("errors".into(), json!(errors));
                }
                Value::Object(obj)
            }
            Self::Intent(err) => match err {
                IntentError::ValidationFailed(errors) => json!({
                    "code": "VALIDATION_FAILED",
                    "message": err.to_string(),
                    "errors": errors,
                }),
                other => {
                    let mut obj = match serde_json::to_value(other) {
                        Ok(Value::Object(map)) => map,
                        _ => serde_json::Map::new(),
                    };
                    obj.entry("code".to_owned())
                        .or_insert_with(|| json!("INTENT_ERROR"));
                    obj.insert("message".to_owned(), json!(other.to_string()));
                    Value::Object(obj)
                }
            },
            Self::Render(err) => {
                let code = match err {
                    RenderError::StoreyNotFound(_) => "STOREY_NOT_FOUND",
                    RenderError::TriangulationFailed(_) => "RENDER_ERROR",
                    RenderError::ExportFailed(_) => "EXPORT_FAILED",
                };
                json!({
                    "code": code,
                    "message": err.to_string(),
                })
            }
            Self::Engine(message) => json!({
                "code": "INTERNAL_ERROR",
                "message": message,
            }),
            Self::Transport(message) => json!({
                "code": "TRANSPORT_ERROR",
                "message": message,
            }),
            Self::Remote { status, body } => normalize_remote_error(*status, body),
        }
    }
}

fn normalize_remote_error(status: u16, body: &Value) -> Value {
    let default_code = match status {
        400 => "BAD_REQUEST",
        404 => "NOT_FOUND",
        409 => "CONFLICT",
        422 => "UNPROCESSABLE_ENTITY",
        _ => "HTTP_ERROR",
    };

    if let Value::Object(map) = body {
        let mut out = map.clone();
        if !out.contains_key("code") {
            out.insert("code".to_owned(), json!(default_code));
        }
        if !out.contains_key("message") {
            let msg = if let Some(rev) = out.get("currentRevision").and_then(Value::as_u64) {
                format!("revision conflict: current revision is {rev}")
            } else {
                format!("remote server returned HTTP {status}")
            };
            out.insert("message".to_owned(), json!(msg));
        }
        Value::Object(out)
    } else {
        json!({
            "code": default_code,
            "message": body.as_str().map(str::to_owned).unwrap_or_else(|| format!("remote server returned HTTP {status}")),
            "details": body,
        })
    }
}

fn reject_code_str(code: RejectCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{code:?}"))
}

fn map_commit_result(res: CommitResult) -> Result<CommitResult, BackendError> {
    match res {
        CommitResult::Committed { .. } => Ok(res),
        CommitResult::Conflict { current_revision } => {
            Err(BackendError::Conflict { current_revision })
        }
        CommitResult::Rejected {
            code,
            message,
            errors,
        } => Err(BackendError::Rejected {
            code: reject_code_str(code),
            message,
            errors,
        }),
    }
}

pub trait McpBackend: Send {
    fn doc_list(&self) -> Result<Vec<DocumentSummary>, BackendError>;
    fn doc_create(&self, name: &str, id: Option<String>) -> Result<DocumentSummary, BackendError>;
    fn doc_summary(&self, doc_id: &str) -> Result<DocumentSummaryView, BackendError>;
    fn query_entities(
        &self,
        doc_id: &str,
        query: &EntityQuery,
    ) -> Result<QueryResult, BackendError>;
    fn inspect_entity(
        &self,
        doc_id: &str,
        entity_id: &str,
        opts: &InspectOptions,
    ) -> Result<InspectResult, BackendError>;
    fn schema_get(&self, target: SchemaTarget) -> Result<Value, BackendError>;
    fn plan_intent(&self, doc_id: &str, intent: &Intent) -> Result<CompiledIntent, BackendError>;
    fn commit_intent(
        &self,
        doc_id: &str,
        base_revision: u64,
        intent: &Intent,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitIntentResponse, BackendError>;
    fn commit_patch(
        &self,
        doc_id: &str,
        transaction: PatchTransaction,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError>;
    fn undo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError>;
    fn redo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError>;
    fn check_model(&self, doc_id: &str) -> Result<CheckModelResponse, BackendError>;
    fn list_missing_assets(&self, doc_id: &str) -> Result<Vec<String>, BackendError>;
    fn detect_clashes(
        &self,
        doc_id: &str,
        clearance_m: f64,
    ) -> Result<Vec<ClashReport>, BackendError>;
    fn trace_mep_system(
        &self,
        doc_id: &str,
        system_id: &str,
    ) -> Result<MepSystemTrace, BackendError>;
    fn compute_quantities(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<QuantityReport, BackendError>;
    fn coordination(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<CoordinationReport, BackendError>;
    fn check_norms(&self, doc_id: &str) -> Result<NormsReport, BackendError>;
    fn render_storey_svg(
        &self,
        doc_id: &str,
        storey_id: &str,
        opts: &SvgOptions,
    ) -> Result<String, BackendError>;
}

pub struct LocalBackend {
    engine: Arc<BimEngine>,
}

impl LocalBackend {
    pub fn new(engine: Arc<BimEngine>) -> Self {
        Self { engine }
    }
}

impl McpBackend for LocalBackend {
    fn doc_list(&self) -> Result<Vec<DocumentSummary>, BackendError> {
        Ok(self.engine.list_documents()?)
    }

    fn doc_create(&self, name: &str, id: Option<String>) -> Result<DocumentSummary, BackendError> {
        Ok(self.engine.create_document(id, name)?)
    }

    fn doc_summary(&self, doc_id: &str) -> Result<DocumentSummaryView, BackendError> {
        Ok(self.engine.summary(doc_id)?)
    }

    fn query_entities(
        &self,
        doc_id: &str,
        query: &EntityQuery,
    ) -> Result<QueryResult, BackendError> {
        Ok(self.engine.query(doc_id, query)?)
    }

    fn inspect_entity(
        &self,
        doc_id: &str,
        entity_id: &str,
        opts: &InspectOptions,
    ) -> Result<InspectResult, BackendError> {
        self.engine
            .inspect(doc_id, entity_id, opts)?
            .ok_or_else(|| BackendError::NotFound(format!("entity '{entity_id}' not found")))
    }

    fn schema_get(&self, target: SchemaTarget) -> Result<Value, BackendError> {
        let schema = match target {
            SchemaTarget::Model => model_json_schema(),
            SchemaTarget::Entity => entity_json_schema(),
            SchemaTarget::Patch => patch_transaction_json_schema(),
            SchemaTarget::Intent => intent_json_schema(),
        };
        Ok(schema)
    }

    fn plan_intent(&self, doc_id: &str, intent: &Intent) -> Result<CompiledIntent, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        let mut id_gen = UuidIdGenerator::new();
        let compiled = compile_intent(&snapshot, intent, "dry-run", &mut id_gen)?;
        Ok(compiled)
    }

    fn commit_intent(
        &self,
        doc_id: &str,
        base_revision: u64,
        intent: &Intent,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitIntentResponse, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        if snapshot.revision != base_revision {
            return Err(BackendError::Conflict {
                current_revision: snapshot.revision,
            });
        }

        let mut id_gen = UuidIdGenerator::new();
        let compiled = compile_intent(&snapshot, intent, request_id, &mut id_gen)?;
        let intent_json = serde_json::to_value(intent).ok();
        let meta = CommitMetadata {
            actor: actor.to_owned(),
            intent_json,
        };
        let commit_res = self
            .engine
            .commit_patch(doc_id, request_id, compiled.patch, meta)?;
        let commit = map_commit_result(commit_res)?;

        Ok(CommitIntentResponse {
            commit,
            compiled: CommitIntentSummary {
                created_ids: compiled.created_ids,
                updated_ids: compiled.updated_ids,
                deleted_ids: compiled.deleted_ids,
                ref_map: compiled.ref_map,
                diagnostics: compiled.diagnostics,
                summary: compiled.summary,
            },
        })
    }

    fn commit_patch(
        &self,
        doc_id: &str,
        transaction: PatchTransaction,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let meta = CommitMetadata {
            actor: actor.to_owned(),
            intent_json: None,
        };
        let res = self
            .engine
            .commit_patch(doc_id, request_id, transaction, meta)?;
        map_commit_result(res)
    }

    fn undo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let res = self.engine.undo(doc_id, request_id, base_revision, actor)?;
        map_commit_result(res)
    }

    fn redo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let res = self.engine.redo(doc_id, request_id, base_revision, actor)?;
        map_commit_result(res)
    }

    fn check_model(&self, doc_id: &str) -> Result<CheckModelResponse, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        let diagnostics = check_model(&snapshot);
        Ok(CheckModelResponse {
            revision: snapshot.revision,
            diagnostics,
        })
    }

    fn list_missing_assets(&self, doc_id: &str) -> Result<Vec<String>, BackendError> {
        Ok(self.engine.find_missing_assets_for_doc(doc_id)?)
    }

    fn detect_clashes(
        &self,
        doc_id: &str,
        clearance_m: f64,
    ) -> Result<Vec<ClashReport>, BackendError> {
        Ok(self.engine.detect_clashes(doc_id, clearance_m)?)
    }

    fn trace_mep_system(
        &self,
        doc_id: &str,
        system_id: &str,
    ) -> Result<MepSystemTrace, BackendError> {
        Ok(self.engine.trace_mep_system(doc_id, system_id)?)
    }

    fn compute_quantities(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<QuantityReport, BackendError> {
        Ok(self.engine.compute_quantities(doc_id, as_of_phase_id)?)
    }

    fn coordination(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<CoordinationReport, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        Ok(coordination_report(&snapshot, as_of_phase_id)?)
    }

    fn check_norms(&self, doc_id: &str) -> Result<NormsReport, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        Ok(evaluate_norms(&snapshot, &NormsConfig::default()))
    }

    fn render_storey_svg(
        &self,
        doc_id: &str,
        storey_id: &str,
        opts: &SvgOptions,
    ) -> Result<String, BackendError> {
        let snapshot = self.engine.get_snapshot(doc_id)?;
        let svg = render_storey_svg(&snapshot, storey_id, opts)?;
        Ok(svg)
    }
}

pub struct HttpBackend {
    base_url: String,
    agent: ureq::Agent,
}

impl HttpBackend {
    pub fn new(base_url: String) -> Self {
        let normalized = base_url.trim_end_matches('/').to_owned();
        Self {
            base_url: normalized,
            agent: ureq::AgentBuilder::new().build(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn parse_response_json<T: for<'de> Deserialize<'de>>(
        result: Result<ureq::Response, ureq::Error>,
    ) -> Result<T, BackendError> {
        let text = Self::parse_response_text(result)?;
        serde_json::from_str::<T>(&text)
            .map_err(|err| BackendError::Transport(format!("invalid JSON from server: {err}")))
    }

    fn parse_response_text(
        result: Result<ureq::Response, ureq::Error>,
    ) -> Result<String, BackendError> {
        match result {
            Ok(resp) => resp
                .into_string()
                .map_err(|err| BackendError::Transport(format!("failed reading response: {err}"))),
            Err(ureq::Error::Status(status, resp)) => {
                let raw = resp.into_string().unwrap_or_default();
                let body = match serde_json::from_str::<Value>(&raw) {
                    Ok(v) => v,
                    Err(_) => Value::String(raw),
                };
                Err(BackendError::Remote { status, body })
            }
            Err(ureq::Error::Transport(err)) => Err(BackendError::Transport(err.to_string())),
        }
    }
}

fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b':');
        if unreserved {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl McpBackend for HttpBackend {
    fn doc_list(&self) -> Result<Vec<DocumentSummary>, BackendError> {
        let resp = self.agent.get(&self.url("/api/v1/docs")).call();
        Self::parse_response_json(resp)
    }

    fn doc_create(&self, name: &str, id: Option<String>) -> Result<DocumentSummary, BackendError> {
        let mut body = serde_json::Map::new();
        body.insert("name".into(), json!(name));
        if let Some(doc_id) = id {
            body.insert("id".into(), json!(doc_id));
        }
        let resp = self
            .agent
            .post(&self.url("/api/v1/docs"))
            .send_json(Value::Object(body));
        Self::parse_response_json(resp)
    }

    fn doc_summary(&self, doc_id: &str) -> Result<DocumentSummaryView, BackendError> {
        let path = format!("/api/v1/docs/{}/summary", encode_path_segment(doc_id));
        let resp = self.agent.get(&self.url(&path)).call();
        Self::parse_response_json(resp)
    }

    fn query_entities(
        &self,
        doc_id: &str,
        query: &EntityQuery,
    ) -> Result<QueryResult, BackendError> {
        let path = format!("/api/v1/docs/{}/query", encode_path_segment(doc_id));
        let body = serde_json::to_value(query)
            .map_err(|err| BackendError::InvalidArgument(err.to_string()))?;
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        Self::parse_response_json(resp)
    }

    fn inspect_entity(
        &self,
        doc_id: &str,
        entity_id: &str,
        opts: &InspectOptions,
    ) -> Result<InspectResult, BackendError> {
        let path = format!(
            "/api/v1/docs/{}/entities/{}",
            encode_path_segment(doc_id),
            encode_path_segment(entity_id)
        );
        let resp = self
            .agent
            .get(&self.url(&path))
            .query("parent", if opts.include_parent { "true" } else { "false" })
            .query(
                "children",
                if opts.include_children {
                    "true"
                } else {
                    "false"
                },
            )
            .query("type", if opts.include_type { "true" } else { "false" })
            .query(
                "instances",
                if opts.include_instances {
                    "true"
                } else {
                    "false"
                },
            )
            .call();
        Self::parse_response_json(resp)
    }

    fn schema_get(&self, target: SchemaTarget) -> Result<Value, BackendError> {
        let resp = self.agent.get(&self.url("/api/v1/schema")).call();
        let all: Value = Self::parse_response_json(resp)?;
        let key = target.as_key();
        all.get(key).cloned().ok_or_else(|| {
            BackendError::Transport(format!("server schema response missing '{key}' key"))
        })
    }

    fn plan_intent(&self, doc_id: &str, intent: &Intent) -> Result<CompiledIntent, BackendError> {
        let path = format!("/api/v1/docs/{}/plan", encode_path_segment(doc_id));
        let body = json!({ "intent": intent });
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        Self::parse_response_json(resp)
    }

    fn commit_intent(
        &self,
        doc_id: &str,
        base_revision: u64,
        intent: &Intent,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitIntentResponse, BackendError> {
        let path = format!("/api/v1/docs/{}/commit/intent", encode_path_segment(doc_id));
        let body = json!({
            "requestId": request_id,
            "baseRevision": base_revision,
            "actor": actor,
            "intent": intent,
        });
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        Self::parse_response_json(resp)
    }

    fn commit_patch(
        &self,
        doc_id: &str,
        transaction: PatchTransaction,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let path = format!("/api/v1/docs/{}/commit/patch", encode_path_segment(doc_id));
        let body = json!({
            "requestId": request_id,
            "actor": actor,
            "transaction": transaction,
        });
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        let commit_res: CommitResult = Self::parse_response_json(resp)?;
        map_commit_result(commit_res)
    }

    fn undo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let path = format!("/api/v1/docs/{}/undo", encode_path_segment(doc_id));
        let body = json!({
            "requestId": request_id,
            "baseRevision": base_revision,
            "actor": actor,
        });
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        let commit_res: CommitResult = Self::parse_response_json(resp)?;
        map_commit_result(commit_res)
    }

    fn redo(
        &self,
        doc_id: &str,
        base_revision: u64,
        request_id: &str,
        actor: &str,
    ) -> Result<CommitResult, BackendError> {
        let path = format!("/api/v1/docs/{}/redo", encode_path_segment(doc_id));
        let body = json!({
            "requestId": request_id,
            "baseRevision": base_revision,
            "actor": actor,
        });
        let resp = self.agent.post(&self.url(&path)).send_json(body);
        let commit_res: CommitResult = Self::parse_response_json(resp)?;
        map_commit_result(commit_res)
    }

    fn check_model(&self, doc_id: &str) -> Result<CheckModelResponse, BackendError> {
        let path = format!("/api/v1/docs/{}/check", encode_path_segment(doc_id));
        let resp = self.agent.get(&self.url(&path)).call();
        Self::parse_response_json(resp)
    }

    fn list_missing_assets(&self, doc_id: &str) -> Result<Vec<String>, BackendError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct MissingAssetsPayload {
            missing_assets: Vec<String>,
        }
        let path = format!(
            "/api/v1/docs/{}/missing-assets",
            encode_path_segment(doc_id)
        );
        let resp = self.agent.get(&self.url(&path)).call();
        let payload: MissingAssetsPayload = Self::parse_response_json(resp)?;
        Ok(payload.missing_assets)
    }

    fn detect_clashes(
        &self,
        doc_id: &str,
        clearance_m: f64,
    ) -> Result<Vec<ClashReport>, BackendError> {
        #[derive(Deserialize)]
        struct ClashesPayload {
            clashes: Vec<ClashReport>,
        }
        let path = format!("/api/v1/docs/{}/clashes", encode_path_segment(doc_id));
        let clr = clearance_m.to_string();
        let resp = self
            .agent
            .get(&self.url(&path))
            .query("clearance", &clr)
            .call();
        let payload: ClashesPayload = Self::parse_response_json(resp)?;
        Ok(payload.clashes)
    }

    fn trace_mep_system(
        &self,
        doc_id: &str,
        system_id: &str,
    ) -> Result<MepSystemTrace, BackendError> {
        let path = format!(
            "/api/v1/docs/{}/systems/{}/trace",
            encode_path_segment(doc_id),
            encode_path_segment(system_id)
        );
        let resp = self.agent.get(&self.url(&path)).call();
        Self::parse_response_json(resp)
    }

    fn compute_quantities(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<QuantityReport, BackendError> {
        let path = format!("/api/v1/docs/{}/quantities", encode_path_segment(doc_id));
        let req = self.agent.get(&self.url(&path));
        let resp = match as_of_phase_id {
            Some(pid) => req.query("asOfPhaseId", pid).call(),
            None => req.call(),
        };
        Self::parse_response_json(resp)
    }

    fn coordination(
        &self,
        doc_id: &str,
        as_of_phase_id: Option<&str>,
    ) -> Result<CoordinationReport, BackendError> {
        let path = format!("/api/v1/docs/{}/coordination", encode_path_segment(doc_id));
        let req = self.agent.get(&self.url(&path));
        let resp = match as_of_phase_id {
            Some(pid) => req.query("phaseId", pid).call(),
            None => req.call(),
        };
        Self::parse_response_json(resp)
    }

    fn check_norms(&self, doc_id: &str) -> Result<NormsReport, BackendError> {
        let path = format!("/api/v1/docs/{}/norms", encode_path_segment(doc_id));
        let resp = self.agent.get(&self.url(&path)).call();
        Self::parse_response_json(resp)
    }

    fn render_storey_svg(
        &self,
        doc_id: &str,
        storey_id: &str,
        opts: &SvgOptions,
    ) -> Result<String, BackendError> {
        let path = format!(
            "/api/v1/docs/{}/storeys/{}/svg",
            encode_path_segment(doc_id),
            encode_path_segment(storey_id)
        );
        let width = opts.width_px.to_string();
        let height = opts.height_px.to_string();
        let resp = self
            .agent
            .get(&self.url(&path))
            .query("width", &width)
            .query("height", &height)
            .query("grid", if opts.show_grid { "true" } else { "false" })
            .query("spaces", if opts.show_spaces { "true" } else { "false" })
            .query("labels", if opts.show_labels { "true" } else { "false" })
            .query(
                "style",
                if opts.drafting {
                    "drafting"
                } else {
                    "standard"
                },
            )
            .call();
        Self::parse_response_text(resp)
    }
}

pub fn generate_request_id() -> String {
    let mut gen = UuidIdGenerator::new();
    gen.next_id("req")
}
