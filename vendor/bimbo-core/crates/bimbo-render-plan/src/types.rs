use bimbo_schema::{Aabb3, EntityId, EntityType, Point3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

fn default_max_chord_err() -> f64 {
    0.01
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GeometryQuality {
    Interactive,
    Review,
    #[default]
    Export,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPlanOptions {
    pub storey_ids: Option<Vec<EntityId>>,
    pub include_spaces: bool,
    pub include_openings: bool,
    pub include_grid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_id: Option<EntityId>,
    #[serde(default)]
    pub include_rebar: bool,
    #[serde(default = "default_max_chord_err")]
    pub max_chord_err: f64,
    #[serde(default)]
    pub quality: GeometryQuality,
    #[serde(default)]
    pub instanced: bool,
}

impl Default for RenderPlanOptions {
    fn default() -> Self {
        Self {
            storey_ids: None,
            include_spaces: false,
            include_openings: true,
            include_grid: true,
            phase_id: None,
            include_rebar: false,
            max_chord_err: default_max_chord_err(),
            quality: GeometryQuality::Export,
            instanced: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMesh {
    pub entity_id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    pub building_id: Option<EntityId>,
    pub storey_id: Option<EntityId>,
    pub material_id: Option<EntityId>,
    pub color: String,
    pub opacity: f64,
    pub positions: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub indices: Vec<u32>,
    pub aabb: Aabb3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderLine {
    pub entity_id: EntityId,
    pub entity_type: EntityType,
    pub label: String,
    pub building_id: Option<EntityId>,
    pub start: Point3,
    pub end: Point3,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceMeshRef {
    pub entity_id: EntityId,
    pub sha256: String,
    pub format: String,
    /// Column-major asset-to-world matrix, including GLB Y-up to BIM Z-up.
    pub transform: [f64; 16],
    pub mirrored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_override_color: Option<String>,
    pub bbox: Aabb3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderTemplate {
    pub id: u32,
    pub positions: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderTemplateInstance {
    pub entity_id: EntityId,
    pub entity_type: EntityType,
    pub name: String,
    pub building_id: Option<EntityId>,
    pub storey_id: Option<EntityId>,
    pub material_id: Option<EntityId>,
    pub color: String,
    pub opacity: f64,
    pub template_id: u32,
    /// Column-major 4x4 local-to-world transform matrix (BIM Z-up).
    pub transform: [f64; 16],
    pub aabb: Aabb3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPlan {
    pub revision: u64,
    pub meshes: Vec<RenderMesh>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<InstanceMeshRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<RenderTemplate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub template_instances: Vec<RenderTemplateInstance>,
    pub lines: Vec<RenderLine>,
    pub world_aabb: Option<Aabb3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgOptions {
    pub width_px: u32,
    pub height_px: u32,
    pub margin_m: f64,
    pub show_grid: bool,
    pub show_spaces: bool,
    pub show_labels: bool,
    #[serde(default)]
    pub drafting: bool,
}

impl Default for SvgOptions {
    fn default() -> Self {
        Self {
            width_px: 1200,
            height_px: 900,
            margin_m: 2.0,
            show_grid: true,
            show_spaces: true,
            show_labels: true,
            drafting: false,
        }
    }
}

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("storey not found: {0}")]
    StoreyNotFound(String),
    #[error("triangulation failed: {0}")]
    TriangulationFailed(String),
    #[error("export failed: {0}")]
    ExportFailed(String),
}

pub type RenderPlanError = RenderError;
