use bimbo_schema::{PatchTransaction, ValidationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetBlob {
    pub sha256: String,
    pub format: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSummary {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub entity_count: usize,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RevisionKind {
    Commit,
    Undo,
    Redo,
}

impl RevisionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Undo => "undo",
            Self::Redo => "redo",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "commit" => Some(Self::Commit),
            "undo" => Some(Self::Undo),
            "redo" => Some(Self::Redo),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionRecord {
    pub doc_id: String,
    pub revision: u64,
    pub request_id: String,
    pub base_revision: u64,
    pub actor: String,
    pub kind: RevisionKind,
    pub target_revision: Option<u64>,
    pub forward_patch: PatchTransaction,
    pub inverse_patch: PatchTransaction,
    pub intent_json: Option<Value>,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    pub doc_id: String,
    pub request_id: String,
    pub revision: u64,
    pub actor: String,
    pub kind: RevisionKind,
    pub transaction: PatchTransaction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RejectCode {
    InvalidRequest,
    RequestIdConflict,
    EmptyPatch,
    PatchError,
    ValidationFailed,
    NothingToUndo,
    NothingToRedo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommitResult {
    Committed {
        change_set: ChangeSet,
        can_undo: bool,
        can_redo: bool,
    },
    Conflict {
        current_revision: u64,
    },
    Rejected {
        code: RejectCode,
        message: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        errors: Vec<ValidationError>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitMetadata {
    pub actor: String,
    pub intent_json: Option<Value>,
}

impl Default for CommitMetadata {
    fn default() -> Self {
        Self {
            actor: "system".to_owned(),
            intent_json: None,
        }
    }
}
