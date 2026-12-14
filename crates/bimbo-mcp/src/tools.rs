use bimbo_engine::{EntityQuery, InspectOptions};
use bimbo_intents::Intent;
use bimbo_render_plan::SvgOptions;
use bimbo_schema::{Aabb3, EntityId, EntityType, MepDomain, PatchTransaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::backend::{generate_request_id, BackendError, McpBackend, SchemaTarget};

pub const DEFAULT_ACTOR: &str = "mcp-agent";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallOutcome {
    pub text: String,
    pub is_error: bool,
}

impl ToolCallOutcome {
    fn ok_json<T: Serialize>(value: &T) -> Self {
        match serde_json::to_string(value) {
            Ok(text) => Self {
                text,
                is_error: false,
            },
            Err(err) => Self::error_json(json!({
                "code": "SERIALIZATION_ERROR",
                "message": err.to_string(),
            })),
        }
    }

    fn ok_text(text: String) -> Self {
        Self {
            text,
            is_error: false,
        }
    }

    fn error_json(payload: Value) -> Self {
        let text = serde_json::to_string(&payload).unwrap_or_else(|_| {
            "{\"code\":\"INTERNAL_ERROR\",\"message\":\"failed to serialize error\"}".to_owned()
        });
        Self {
            text,
            is_error: true,
        }
    }

    fn from_backend_err(err: BackendError) -> Self {
        Self::error_json(err.to_error_json())
    }
}

pub fn tool_definitions() -> Vec<ToolDefinition> {
    let entity_types_enum = json!([
        "Site",
        "Building",
        "Section",
        "Storey",
        "GridAxis",
        "Space",
        "Zone",
        "Material",
        "AssemblyType",
        "ProfileType",
        "OpeningType",
        "CurtainWallType",
        "StairType",
        "FamilyType",
        "Wall",
        "Opening",
        "Slab",
        "Roof",
        "CurtainWall",
        "Stair",
        "Ramp",
        "Railing",
        "Shaft",
        "Column",
        "Member",
        "Footing",
        "FamilyInstance",
        "MepSystem",
        "MepNode",
        "MepSegment",
        "Covering",
        "Reinforcement",
        "Group",
        "Terrain",
        "SiteElement",
        "Mass",
        "Phase",
        "ModelLink"
    ]);

    vec![
        ToolDefinition {
            name: "doc_list",
            description: "List all BIM documents with their IDs, names, revisions, and entity counts.",
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "doc_create",
            description: "Create a new BIM document initialized with a root Site entity.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Human-readable name for the document / root Site."
                    },
                    "id": {
                        "type": "string",
                        "description": "Optional explicit document ID (ASCII [A-Za-z0-9:_-], 1..=128 chars, not starting with '$')."
                    }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "doc_summary",
            description: "Get a compact architectural overview of a document: revision, entity counts, sections, zones, buildings, storeys, and world AABB.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": {
                        "type": "string",
                        "description": "Target document ID."
                    }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "query_entities",
            description: "Filter and paginate entities in a document by type, hierarchy, zone, catalog type, mark, structural flag, name, or 3D bounding box.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "types": {
                        "type": "array",
                        "items": { "type": "string", "enum": entity_types_enum },
                        "description": "Optional list of entity types to include."
                    },
                    "parentId": { "type": "string", "description": "Filter by direct parent entity ID." },
                    "sectionId": { "type": "string", "description": "Filter by ancestor Section entity ID." },
                    "storeyId": { "type": "string", "description": "Filter by ancestor Storey entity ID." },
                    "buildingId": { "type": "string", "description": "Filter by ancestor Building entity ID." },
                    "zoneId": { "type": "string", "description": "Filter Space entities belonging to this Zone ID." },
                    "systemId": { "type": "string", "description": "Filter MEP nodes, segments, and connected/inline instances belonging to this MepSystem ID." },
                    "domain": {
                        "type": "string",
                        "enum": [
                            "hvacSupply", "hvacExhaust", "hvacReturn", "hvacOutside",
                            "coldWater", "hotWater", "sewage", "stormDrain",
                            "heating", "cooling", "gas", "fireSuppression",
                            "power", "lighting", "data", "fireAlarm", "lowVoltage", "earthing"
                        ],
                        "description": "Filter MEP entities and family components by MepDomain."
                    },
                    "asOfPhaseId": { "type": "string", "description": "Filter to entities alive as of this Phase entity ID." },
                    "typeId": { "type": "string", "description": "Filter instances referencing this catalog type ID (AssemblyType, ProfileType, OpeningType, CurtainWallType, StairType, or FamilyType)." },
                    "mark": { "type": "string", "description": "Filter by exact EntityMeta.mark tag." },
                    "structuralOnly": { "type": "boolean", "description": "If true, return only structural elements (structural: true)." },
                    "nameContains": { "type": "string", "description": "Case-insensitive substring match on entity name." },
                    "bbox": {
                        "type": "object",
                        "description": "3D world-space AABB filter.",
                        "properties": {
                            "min": {
                                "type": "array",
                                "items": { "type": "number" },
                                "minItems": 3,
                                "maxItems": 3
                            },
                            "max": {
                                "type": "array",
                                "items": { "type": "number" },
                                "minItems": 3,
                                "maxItems": 3
                            }
                        },
                        "required": ["min", "max"],
                        "additionalProperties": false
                    },
                    "offset": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 100 },
                    "compact": {
                        "type": "boolean",
                        "default": false,
                        "description": "If true, return compact summaries ({ id, type, name, parent, typeId?, aabb? }) instead of full entities."
                    }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "inspect_entity",
            description: "Inspect a single entity in detail along with its world AABB and optional parent, children, type, and instance references.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "entityId": { "type": "string", "description": "Entity ID to inspect." },
                    "includeParent": { "type": "boolean", "default": true },
                    "includeChildren": { "type": "boolean", "default": true },
                    "includeType": { "type": "boolean", "default": true },
                    "includeInstances": { "type": "boolean", "default": false }
                },
                "required": ["docId", "entityId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "schema_get",
            description: "Fetch the canonical JSON Schema for bimbo intents, models, entities, or patch transactions.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["model", "entity", "patch", "intent"],
                        "default": "intent",
                        "description": "Which schema to return (defaults to 'intent')."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "plan_intent",
            description: "Dry-run compile and validate an Intent (including Batch with $refs) without mutating the document.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "intent": {
                        "type": "object",
                        "description": "Intent object (call schema_get with target='intent' for the complete JSON Schema)."
                    }
                },
                "required": ["docId", "intent"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "commit_intent",
            description: "Compile, validate, and atomically commit an Intent at baseRevision. Returns revision, created/updated/deleted IDs, $ref map, and soft diagnostics.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "baseRevision": { "type": "integer", "minimum": 0, "description": "Expected current document revision for optimistic concurrency." },
                    "intent": {
                        "type": "object",
                        "description": "Intent object (call schema_get with target='intent' for the complete JSON Schema)."
                    },
                    "requestId": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "actor": { "type": "string", "default": DEFAULT_ACTOR, "description": "Actor identifier recorded in revision log." }
                },
                "required": ["docId", "baseRevision", "intent"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "commit_patch",
            description: "Atomically commit a low-level PatchTransaction (replaceEntities / deleteEntities) against a document.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "transaction": {
                        "type": "object",
                        "description": "PatchTransaction object (call schema_get with target='patch' for the complete JSON Schema)."
                    },
                    "requestId": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "actor": { "type": "string", "default": DEFAULT_ACTOR, "description": "Actor identifier recorded in revision log." }
                },
                "required": ["docId", "transaction"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "undo",
            description: "Undo the latest committed revision on the document's undo stack, emitting a new append-only revision.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "baseRevision": { "type": "integer", "minimum": 0, "description": "Expected current document revision." },
                    "requestId": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "actor": { "type": "string", "default": DEFAULT_ACTOR }
                },
                "required": ["docId", "baseRevision"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "redo",
            description: "Redo the most recently undone revision, emitting a new append-only revision.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "baseRevision": { "type": "integer", "minimum": 0, "description": "Expected current document revision." },
                    "requestId": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "actor": { "type": "string", "default": DEFAULT_ACTOR }
                },
                "required": ["docId", "baseRevision"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "check_model",
            description: "Run non-blocking soft diagnostics (advisory warnings and info checks) on a document.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "list_missing_assets",
            description: "List SHA-256 digests of MeshRef/BrepRef assets referenced by a document that are not present in the binary asset store.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "detect_clashes",
            description: "Run 3D BVH clash detection across MEP, structural, and architectural elements, returning MepStructural, MepArchitectural, and MepMep clashes with penetration depth and intersection point.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "clearanceM": { "type": "number", "minimum": 0.0, "default": 0.0, "description": "Optional minimum clearance buffer in meters (default 0.0)." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "trace_mep_system",
            description: "Trace connectivity, connected components, terminal nodes, total run length, and electrical load (VA) of a MepSystem graph.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "systemId": { "type": "string", "description": "Target MepSystem entity ID." }
                },
                "required": ["docId", "systemId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "coordination",
            description: "Read a phase-specific room and zone schedule, structural entity IDs, and MEP systems with equipment, connected components, open ends, profile lengths and electrical loads at one revision.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "asOfPhaseId": { "type": "string", "description": "Optional Phase entity ID. Omit for all phases." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "compute_quantities",
            description: "Compute gross floor area (GFA), space area, massing volume by usage, rebar tonnage (kg), and entity counts, optionally filtered as of a Phase.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "asOfPhaseId": { "type": "string", "description": "Optional Phase entity ID for phased quantity takeoff." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "check_norms",
            description: "Run Russian developer engineering norm checks (insolation, daylight factor KEO, fire egress, and parking clearances) against the document.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." }
                },
                "required": ["docId"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "render_storey_svg",
            description: "Render a 2D architectural SVG floorplan for a specific Storey.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "docId": { "type": "string", "description": "Target document ID." },
                    "storeyId": { "type": "string", "description": "Storey entity ID to render." },
                    "widthPx": { "type": "integer", "minimum": 100, "default": 1200 },
                    "heightPx": { "type": "integer", "minimum": 100, "default": 900 },
                    "showGrid": { "type": "boolean", "default": true },
                    "showSpaces": { "type": "boolean", "default": true },
                    "showLabels": { "type": "boolean", "default": true },
                    "drafting": { "type": "boolean", "default": false }
                },
                "required": ["docId", "storeyId"],
                "additionalProperties": false
            }),
        },
    ]
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocCreateArgs {
    name: String,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocIdArgs {
    doc_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryEntitiesArgs {
    doc_id: String,
    #[serde(default)]
    types: Option<Vec<EntityType>>,
    #[serde(default)]
    parent_id: Option<EntityId>,
    #[serde(default)]
    section_id: Option<EntityId>,
    #[serde(default)]
    storey_id: Option<EntityId>,
    #[serde(default)]
    building_id: Option<EntityId>,
    #[serde(default)]
    zone_id: Option<EntityId>,
    #[serde(default)]
    system_id: Option<EntityId>,
    #[serde(default)]
    domain: Option<MepDomain>,
    #[serde(default)]
    as_of_phase_id: Option<EntityId>,
    #[serde(default)]
    type_id: Option<EntityId>,
    #[serde(default)]
    mark: Option<String>,
    #[serde(default)]
    structural_only: Option<bool>,
    #[serde(default)]
    name_contains: Option<String>,
    #[serde(default)]
    bbox: Option<Aabb3>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    compact: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectEntityArgs {
    doc_id: String,
    entity_id: String,
    #[serde(default = "default_true")]
    include_parent: bool,
    #[serde(default = "default_true")]
    include_children: bool,
    #[serde(default = "default_true")]
    include_type: bool,
    #[serde(default)]
    include_instances: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SchemaGetArgs {
    #[serde(default)]
    target: SchemaTarget,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanIntentArgs {
    doc_id: String,
    intent: Intent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitIntentArgs {
    doc_id: String,
    base_revision: u64,
    intent: Intent,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    actor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitPatchArgs {
    doc_id: String,
    transaction: PatchTransaction,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    actor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UndoRedoArgs {
    doc_id: String,
    base_revision: u64,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    actor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetectClashesArgs {
    doc_id: String,
    #[serde(default)]
    clearance_m: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TraceMepSystemArgs {
    doc_id: String,
    system_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PhaseReportArgs {
    doc_id: String,
    #[serde(default)]
    as_of_phase_id: Option<EntityId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderStoreySvgArgs {
    doc_id: String,
    storey_id: String,
    #[serde(default)]
    width_px: Option<u32>,
    #[serde(default)]
    height_px: Option<u32>,
    #[serde(default)]
    show_grid: Option<bool>,
    #[serde(default)]
    show_spaces: Option<bool>,
    #[serde(default)]
    show_labels: Option<bool>,
    #[serde(default)]
    drafting: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: Value) -> Result<T, ToolCallOutcome> {
    serde_json::from_value(raw).map_err(|err| {
        ToolCallOutcome::error_json(json!({
            "code": "INVALID_ARGUMENTS",
            "message": format!("invalid tool arguments: {err}"),
        }))
    })
}

pub fn call_tool(backend: &dyn McpBackend, name: &str, arguments: Value) -> ToolCallOutcome {
    let args = if arguments.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        arguments
    };

    match name {
        "doc_list" => match backend.doc_list() {
            Ok(docs) => ToolCallOutcome::ok_json(&docs),
            Err(err) => ToolCallOutcome::from_backend_err(err),
        },
        "doc_create" => {
            let parsed: DocCreateArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.doc_create(&parsed.name, parsed.id) {
                Ok(doc) => ToolCallOutcome::ok_json(&doc),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "doc_summary" => {
            let parsed: DocIdArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.doc_summary(&parsed.doc_id) {
                Ok(summary) => ToolCallOutcome::ok_json(&summary),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "query_entities" => {
            let parsed: QueryEntitiesArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let query = EntityQuery {
                types: parsed.types,
                parent_id: parsed.parent_id,
                section_id: parsed.section_id,
                storey_id: parsed.storey_id,
                building_id: parsed.building_id,
                zone_id: parsed.zone_id,
                system_id: parsed.system_id,
                domain: parsed.domain,
                as_of_phase_id: parsed.as_of_phase_id,
                type_id: parsed.type_id,
                mark: parsed.mark,
                structural_only: parsed.structural_only,
                name_contains: parsed.name_contains,
                bbox: parsed.bbox,
                offset: parsed.offset,
                limit: parsed.limit,
                compact: parsed.compact,
            };
            match backend.query_entities(&parsed.doc_id, &query) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "inspect_entity" => {
            let parsed: InspectEntityArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let opts = InspectOptions {
                include_parent: parsed.include_parent,
                include_children: parsed.include_children,
                include_type: parsed.include_type,
                include_instances: parsed.include_instances,
            };
            match backend.inspect_entity(&parsed.doc_id, &parsed.entity_id, &opts) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "schema_get" => {
            let parsed: SchemaGetArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.schema_get(parsed.target) {
                Ok(schema) => ToolCallOutcome::ok_json(&schema),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "plan_intent" => {
            let parsed: PlanIntentArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.plan_intent(&parsed.doc_id, &parsed.intent) {
                Ok(compiled) => ToolCallOutcome::ok_json(&compiled),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "commit_intent" => {
            let parsed: CommitIntentArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let request_id = parsed.request_id.unwrap_or_else(generate_request_id);
            let actor = parsed.actor.as_deref().unwrap_or(DEFAULT_ACTOR);
            match backend.commit_intent(
                &parsed.doc_id,
                parsed.base_revision,
                &parsed.intent,
                &request_id,
                actor,
            ) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "commit_patch" => {
            let parsed: CommitPatchArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let request_id = parsed.request_id.unwrap_or_else(generate_request_id);
            let actor = parsed.actor.as_deref().unwrap_or(DEFAULT_ACTOR);
            match backend.commit_patch(&parsed.doc_id, parsed.transaction, &request_id, actor) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "undo" => {
            let parsed: UndoRedoArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let request_id = parsed.request_id.unwrap_or_else(generate_request_id);
            let actor = parsed.actor.as_deref().unwrap_or(DEFAULT_ACTOR);
            match backend.undo(&parsed.doc_id, parsed.base_revision, &request_id, actor) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "redo" => {
            let parsed: UndoRedoArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let request_id = parsed.request_id.unwrap_or_else(generate_request_id);
            let actor = parsed.actor.as_deref().unwrap_or(DEFAULT_ACTOR);
            match backend.redo(&parsed.doc_id, parsed.base_revision, &request_id, actor) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "check_model" => {
            let parsed: DocIdArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.check_model(&parsed.doc_id) {
                Ok(res) => ToolCallOutcome::ok_json(&res),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "list_missing_assets" => {
            let parsed: DocIdArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.list_missing_assets(&parsed.doc_id) {
                Ok(missing) => ToolCallOutcome::ok_json(&json!({
                    "docId": parsed.doc_id,
                    "missingAssets": missing,
                })),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "detect_clashes" => {
            let parsed: DetectClashesArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let clearance_m = parsed.clearance_m.unwrap_or(0.0).max(0.0);
            match backend.detect_clashes(&parsed.doc_id, clearance_m) {
                Ok(clashes) => ToolCallOutcome::ok_json(&json!({
                    "docId": parsed.doc_id,
                    "clearanceM": clearance_m,
                    "total": clashes.len(),
                    "clashes": clashes,
                })),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "trace_mep_system" => {
            let parsed: TraceMepSystemArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.trace_mep_system(&parsed.doc_id, &parsed.system_id) {
                Ok(trace) => ToolCallOutcome::ok_json(&trace),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "coordination" => {
            let parsed: PhaseReportArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.coordination(&parsed.doc_id, parsed.as_of_phase_id.as_deref()) {
                Ok(report) => ToolCallOutcome::ok_json(&report),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "compute_quantities" => {
            let parsed: PhaseReportArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.compute_quantities(&parsed.doc_id, parsed.as_of_phase_id.as_deref()) {
                Ok(rep) => ToolCallOutcome::ok_json(&rep),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "check_norms" => {
            let parsed: DocIdArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            match backend.check_norms(&parsed.doc_id) {
                Ok(rep) => ToolCallOutcome::ok_json(&rep),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        "render_storey_svg" => {
            let parsed: RenderStoreySvgArgs = match parse_args(args) {
                Ok(v) => v,
                Err(outcome) => return outcome,
            };
            let defaults = SvgOptions::default();
            let opts = SvgOptions {
                width_px: parsed.width_px.unwrap_or(defaults.width_px),
                height_px: parsed.height_px.unwrap_or(defaults.height_px),
                margin_m: defaults.margin_m,
                show_grid: parsed.show_grid.unwrap_or(defaults.show_grid),
                show_spaces: parsed.show_spaces.unwrap_or(defaults.show_spaces),
                show_labels: parsed.show_labels.unwrap_or(defaults.show_labels),
                drafting: parsed.drafting.unwrap_or(defaults.drafting),
            };
            match backend.render_storey_svg(&parsed.doc_id, &parsed.storey_id, &opts) {
                Ok(svg) => ToolCallOutcome::ok_text(svg),
                Err(err) => ToolCallOutcome::from_backend_err(err),
            }
        }
        other => ToolCallOutcome::error_json(json!({
            "code": "UNKNOWN_TOOL",
            "message": format!("unknown tool: '{other}'"),
        })),
    }
}
