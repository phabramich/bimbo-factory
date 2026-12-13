use std::collections::BTreeMap;

use bimbo_schema::{
    Aabb3, ComponentCategory, ConnectorDef, EntityId, EntityType, HostingMode, MaterialCategory,
    ShapeAsset, ValidationError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActorType {
    Human,
    AiAgent,
    Pipeline,
}

impl ActorType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::AiAgent => "aiAgent",
            Self::Pipeline => "pipeline",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "human" => Some(Self::Human),
            "aiAgent" | "ai_agent" | "agent" => Some(Self::AiAgent),
            "pipeline" | "ci" => Some(Self::Pipeline),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoRecord {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub default_branch: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub default_branch: String,
    pub branch_count: usize,
    pub commit_count: usize,
    pub open_mr_count: usize,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitRecord {
    pub hash: String,
    pub repo_id: String,
    pub parents: Vec<String>,
    pub tree_hash: String,
    pub tree: BTreeMap<EntityId, String>,
    pub roots: Vec<EntityId>,
    pub format: String,
    pub version: String,
    pub author: String,
    pub actor_type: ActorType,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_summary: Option<String>,
    pub entity_count: usize,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchRecord {
    pub repo_id: String,
    pub name: String,
    pub head_commit: String,
    pub workspace_doc_id: String,
    pub protected: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirtyStatus {
    pub is_dirty: bool,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub live_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsConfig {
    pub min_storey_height_m: f64,
    pub max_storey_height_m: f64,
    pub min_corridor_width_m: f64,
    pub min_area_by_function: BTreeMap<String, f64>,
    pub max_new_clashes: usize,
    pub require_mep_connected: bool,
    pub include_soft_diagnostics: bool,
    pub block_on_soft_diagnostics: bool,
}

impl Default for StandardsConfig {
    fn default() -> Self {
        let mut min_area_by_function = BTreeMap::new();
        min_area_by_function.insert("living".to_owned(), 14.0);
        min_area_by_function.insert("bedroom".to_owned(), 9.0);
        min_area_by_function.insert("kitchen".to_owned(), 6.0);
        min_area_by_function.insert("bathroom".to_owned(), 3.0);
        Self {
            min_storey_height_m: 2.7,
            max_storey_height_m: 4.5,
            min_corridor_width_m: 1.4,
            min_area_by_function,
            max_new_clashes: 0,
            require_mep_connected: true,
            include_soft_diagnostics: true,
            block_on_soft_diagnostics: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MergeRequestStatus {
    Open,
    Merged,
    Closed,
}

impl MergeRequestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open" => Some(Self::Open),
            "merged" => Some(Self::Merged),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeRequestRecord {
    pub id: String,
    pub repo_id: String,
    pub number: u64,
    pub title: String,
    pub description: String,
    pub source_branch: String,
    pub target_branch: String,
    pub base_commit: String,
    pub head_commit: String,
    pub status: MergeRequestStatus,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_commit: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GateStatus {
    Pass,
    Warn,
    Fail,
}

impl GateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pass" => Some(Self::Pass),
            "warn" => Some(Self::Warn),
            "fail" => Some(Self::Fail),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateResult {
    pub id: String,
    pub name: String,
    pub status: GateStatus,
    pub blocking: bool,
    pub summary: String,
    pub details: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateRunRecord {
    pub id: String,
    pub mr_id: String,
    pub base_commit: String,
    pub head_commit: String,
    pub overall_status: GateStatus,
    pub gates: Vec<GateResult>,
    pub tep_diff: Value,
    pub delta_clashes: Value,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPipelineRun {
    #[serde(flatten)]
    pub run: GateRunRecord,
    pub mr_number: u64,
    pub mr_title: String,
    pub mr_status: MergeRequestStatus,
    pub source_branch: String,
    pub target_branch: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewSource {
    CiClash,
    CiStandard,
    AiReviewer,
    Human,
}

impl ReviewSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CiClash => "ciClash",
            Self::CiStandard => "ciStandard",
            Self::AiReviewer => "aiReviewer",
            Self::Human => "human",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ciClash" => Some(Self::CiClash),
            "ciStandard" => Some(Self::CiStandard),
            "aiReviewer" => Some(Self::AiReviewer),
            "human" => Some(Self::Human),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewSeverity {
    Blocker,
    Warning,
    Suggestion,
    Info,
}

impl ReviewSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocker => "blocker",
            Self::Warning => "warning",
            Self::Suggestion => "suggestion",
            Self::Info => "info",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "blocker" => Some(Self::Blocker),
            "warning" => Some(Self::Warning),
            "suggestion" => Some(Self::Suggestion),
            "info" => Some(Self::Info),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreadStatus {
    Open,
    Resolved,
}

impl ThreadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open" => Some(Self::Open),
            "resolved" => Some(Self::Resolved),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewAnchor {
    #[serde(default)]
    pub entity_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub id: String,
    pub thread_id: String,
    pub author: String,
    pub actor_type: ActorType,
    pub body: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewThreadRecord {
    pub id: String,
    pub mr_id: String,
    pub source: ReviewSource,
    pub severity: ReviewSeverity,
    pub status: ThreadStatus,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_key: Option<String>,
    pub anchor: ReviewAnchor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_intent: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_fix_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_commit: Option<String>,
    pub comments: Vec<ReviewComment>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewBotThread {
    pub bot_key: String,
    pub source: ReviewSource,
    pub severity: ReviewSeverity,
    pub title: String,
    pub rule_code: Option<String>,
    pub anchor: ReviewAnchor,
    pub body: String,
    pub author: String,
    pub actor_type: ActorType,
    pub suggested_intent: Option<Value>,
    pub suggested_fix_label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    ModifyModify,
    ModifyDelete,
    AddAdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictChoice {
    TakeOurs,
    TakeTheirs,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeConflict {
    pub entity_id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    pub kind: ConflictKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aabb: Option<Aabb3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theirs: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MergeOutcome {
    Clean { model: bimbo_schema::BimboModel },
    Conflicts { conflicts: Vec<MergeConflict> },
    ValidationFailed { errors: Vec<ValidationError> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactKind {
    Ifc43,
    Glb,
    Quantities,
    StoreySvg,
    RoomsCsv,
    ScheduleCsv,
    Model,
    Asset,
    Manifest,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ifc43 => "ifc43",
            Self::Glb => "glb",
            Self::Quantities => "quantities",
            Self::StoreySvg => "storeySvg",
            Self::ScheduleCsv => "scheduleCsv",
            Self::RoomsCsv => "roomsCsv",
            Self::Model => "model",
            Self::Asset => "asset",
            Self::Manifest => "manifest",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ifc43" => Some(Self::Ifc43),
            "glb" => Some(Self::Glb),
            "quantities" => Some(Self::Quantities),
            "storeySvg" => Some(Self::StoreySvg),
            "scheduleCsv" => Some(Self::ScheduleCsv),
            "roomsCsv" => Some(Self::RoomsCsv),
            "model" => Some(Self::Model),
            "asset" => Some(Self::Asset),
            "manifest" => Some(Self::Manifest),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildArtifactRecord {
    pub id: String,
    pub repo_id: String,
    pub commit_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mr_number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_run_id: Option<String>,
    pub kind: ArtifactKind,
    pub label: String,
    pub filename: String,
    pub content_type: String,
    pub sha256: String,
    pub size_bytes: usize,
    pub created_by: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRecord {
    pub sha256: String,
    pub name: String,
    pub description: String,
    pub format: String,
    pub content_type: String,
    pub size_bytes: usize,
    pub tags: Vec<String>,
    pub created_by: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetBlobRecord {
    pub meta: AssetRecord,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FamilyKind {
    Static,
    Parametric,
}

impl FamilyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Parametric => "parametric",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "static" => Some(Self::Static),
            "parametric" => Some(Self::Parametric),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FamilyParamType {
    Number,
    Integer,
    Boolean,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyParamDef {
    pub key: String,
    pub label: String,
    pub param_type: FamilyParamType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    pub default_value: Value,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyRecord {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: ComponentCategory,
    pub hosting: HostingMode,
    pub kind: FamilyKind,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifc_class_hint: Option<String>,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_sha256: Option<String>,
    pub params_schema: Vec<FamilyParamDef>,
    pub definition: Value,
    pub created_by: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryMaterialSpec {
    pub id: EntityId,
    pub name: String,
    pub category: MaterialCategory,
    pub color: String,
    pub opacity: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedFamily {
    pub family_id: String,
    pub family_slug: String,
    pub type_id: EntityId,
    pub type_name: String,
    pub category: ComponentCategory,
    pub hosting: HostingMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifc_class_hint: Option<String>,
    pub shape: ShapeAsset,
    pub connectors: Vec<ConnectorDef>,
    pub required_materials: Vec<LibraryMaterialSpec>,
    pub resolved_params: BTreeMap<String, Value>,
    pub bbox: Aabb3,
    pub metrics: BTreeMap<String, Value>,
}
