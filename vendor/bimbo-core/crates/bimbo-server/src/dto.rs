use std::collections::BTreeMap;

use bimbo_engine::{ChangeSet, ClashReport, CommitResult};
use bimbo_intents::{Diagnostic, Intent};
use bimbo_schema::{BimboModel, EntityId, PatchTransaction, ValidationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    pub ok: bool,
    pub format: String,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaBundleResponse {
    pub model: Value,
    pub entity: Value,
    pub patch: Value,
    pub intent: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDocRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportDocRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub model: Value,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ImportQuery {
    pub migrate: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct InspectQuery {
    pub parent: Option<bool>,
    pub children: Option<bool>,
    #[serde(rename = "type")]
    pub include_type: Option<bool>,
    pub instances: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LogQuery {
    pub since: Option<u64>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResponse {
    pub revision: u64,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanIntentRequest {
    pub intent: Intent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitIntentRequest {
    pub request_id: String,
    pub base_revision: u64,
    #[serde(default)]
    pub actor: Option<String>,
    pub intent: Intent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledIntentSummary {
    pub created_ids: Vec<EntityId>,
    pub updated_ids: Vec<EntityId>,
    pub deleted_ids: Vec<EntityId>,
    pub ref_map: BTreeMap<String, EntityId>,
    pub diagnostics: Vec<Diagnostic>,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitIntentResponse {
    pub commit: CommitResult,
    pub compiled: CompiledIntentSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitPatchRequest {
    pub request_id: String,
    #[serde(default)]
    pub actor: Option<String>,
    pub transaction: PatchTransaction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoRedoRequest {
    pub request_id: String,
    pub base_revision: u64,
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AssetUploadQuery {
    pub format: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutAssetResponse {
    pub sha256: String,
    pub format: String,
    pub byte_len: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingAssetsResponse {
    pub doc_id: String,
    pub missing_assets: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPlanQuery {
    #[serde(alias = "storeyId")]
    pub storey_ids: Option<String>,
    pub spaces: Option<bool>,
    pub openings: Option<bool>,
    pub grid: Option<bool>,
    pub phase_id: Option<EntityId>,
    pub include_rebar: Option<bool>,
    pub max_chord_err: Option<f64>,
    #[serde(default)]
    pub quality: Option<bimbo_render_plan::GeometryQuality>,
    #[serde(default)]
    pub v: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPlanDiffQuery {
    pub since_revision: Option<u64>,
    #[serde(alias = "storeyId")]
    pub storey_ids: Option<String>,
    pub spaces: Option<bool>,
    pub openings: Option<bool>,
    pub grid: Option<bool>,
    pub phase_id: Option<EntityId>,
    pub include_rebar: Option<bool>,
    pub max_chord_err: Option<f64>,
    #[serde(default)]
    pub quality: Option<bimbo_render_plan::GeometryQuality>,
    #[serde(default)]
    pub v: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportQuery {
    #[serde(alias = "phase", alias = "asOfPhaseId")]
    pub phase_id: Option<EntityId>,
    pub include_rebar: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityQueryUrlParams {
    #[serde(alias = "as_of_phase_id")]
    pub as_of_phase_id: Option<EntityId>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuantitiesQuery {
    #[serde(alias = "phase", alias = "asOfPhaseId")]
    pub phase_id: Option<EntityId>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SvgQuery {
    pub working: Option<bool>,
    pub phase: Option<EntityId>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub margin: Option<f64>,
    pub grid: Option<bool>,
    pub spaces: Option<bool>,
    pub labels: Option<bool>,
    pub style: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClashesQuery {
    pub clearance: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashesResponse {
    pub revision: u64,
    pub doc_id: String,
    pub clearance_m: f64,
    pub total: usize,
    pub clashes: Vec<ClashReport>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WsClientMessage {
    Subscribe {
        doc_id: String,
        #[serde(default)]
        light: bool,
    },
    Unsubscribe {
        doc_id: String,
    },
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WsServerMessage {
    Snapshot {
        doc_id: String,
        model: BimboModel,
    },
    Subscribed {
        doc_id: String,
        revision: u64,
    },
    ChangeSet {
        doc_id: String,
        change_set: ChangeSet,
        #[serde(default)]
        invalidated_ids: Vec<EntityId>,
    },
    ResyncRequired {
        doc_id: String,
        current_revision: u64,
    },
    Pong,
    Error {
        code: String,
        message: String,
    },
}
