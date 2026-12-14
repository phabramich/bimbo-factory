use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bimbo_engine::{
    canonical_json_bytes, evaluate_norms, norms_summary_csv, BimEngine, ChangeSet, CommitMetadata,
    CommitResult, EngineError, EntityQuery, InspectOptions, NormsConfig, RejectCode,
};
use bimbo_intents::{
    check_model, compile_intent, intent_json_schema, IdGenerator, Intent, IntentError,
    UuidIdGenerator,
};
use bimbo_mcp::{HttpBackend, LocalBackend, McpBackend};
use bimbo_render_plan::{
    build_render_plan, export_ifc43_snapshot, export_render_plan_to_glb, render_storey_svg,
    RenderPlanOptions, SvgOptions,
};
use bimbo_schema::{
    entity_json_schema, migrate_to_current, model_json_schema, patch_transaction_json_schema,
    EntityType, MepDomain, MigrationError, PatchTransaction,
};
use bimbo_server::{
    serve_with_viewer, CheckResponse, CommitIntentResponse, CompiledIntentSummary,
    SchemaBundleResponse, ServerConfig,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use thiserror::Error;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

const DEFAULT_DB_PATH: &str = "./bimbo.db";
const DEFAULT_ACTOR: &str = "cli";
const DEFAULT_LOG_LIMIT: usize = 50;

const EXIT_OK: u8 = 0;
const EXIT_RUNTIME_ERROR: u8 = 1;
const EXIT_CONFLICT: u8 = 2;
const EXIT_REJECTED: u8 = 3;

#[derive(Debug, Parser)]
#[command(
    name = "bimbo",
    version,
    about = "Standalone BIM engine, server, and MCP CLI for the bimbo format"
)]
struct Cli {
    /// Path to SQLite database file (defaults to $BIMBO_DB or ./bimbo.db)
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Pretty-print JSON output
    #[arg(long, global = true)]
    pretty: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum CliSchemaTarget {
    Model,
    Entity,
    Patch,
    Intent,
    #[default]
    All,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Create a new document in the database
    Init {
        /// Human-readable site/document name
        #[arg(long)]
        name: String,
        /// Optional explicit document ID
        #[arg(long)]
        id: Option<String>,
    },
    /// List documents in the database
    List,
    /// Print document summary JSON
    Info {
        /// Document ID
        doc_id: String,
    },
    /// Print JSON Schema without touching the database, or write .schema.json files into OUT_DIR
    Schema {
        /// Optional output directory to write model/entity/patch/intent schema files
        #[arg(value_name = "OUT_DIR")]
        out_dir: Option<PathBuf>,
        /// Schema target to output when printing to stdout
        #[arg(long, value_enum, default_value_t = CliSchemaTarget::All)]
        target: CliSchemaTarget,
    },
    /// Export canonical .bim.json document
    Export {
        /// Document ID
        doc_id: String,
        /// Output file path (writes to stdout if omitted)
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Export 3D RenderPlan as a glTF 2.0 binary (.glb)
    ExportGlb {
        /// Document ID
        doc_id: String,
        /// Output .glb file path
        #[arg(value_name = "OUT.glb")]
        out: PathBuf,
        /// Filter to entities visible in this Phase ID
        #[arg(long)]
        phase: Option<String>,
        /// Include 3D reinforcement rebar meshes
        #[arg(long)]
        include_rebar: bool,
    },
    /// Export BIM model and 3D tessellation as an IFC 4.3 STEP (.ifc) file
    ExportIfc {
        /// Document ID
        doc_id: String,
        /// Output .ifc file path
        #[arg(value_name = "OUT.ifc")]
        out: PathBuf,
        /// Filter to entities visible in this Phase ID
        #[arg(long)]
        phase: Option<String>,
        /// Include 3D reinforcement rebar meshes
        #[arg(long)]
        include_rebar: bool,
    },
    /// Validate and import a .bim.json document ('-' reads stdin)
    Import {
        /// Input file path or '-' for stdin
        file: String,
        /// Optional explicit document ID
        #[arg(long)]
        id: Option<String>,
        /// Auto-migrate v0.1.0 documents to v0.2.0 during import
        #[arg(long)]
        migrate: bool,
    },
    /// Migrate a v0.1.0/v0.2.0 .bim.json document file to formatted v0.3.0 JSON
    Migrate {
        /// Input JSON file path (or '-' for stdin)
        input: String,
        /// Output v0.3.0 JSON file path
        output: PathBuf,
    },
    /// Manage content-addressed binary assets in the database
    Asset {
        #[command(subcommand)]
        command: AssetCommands,
    },
    /// Query entities in a document
    Query(Box<QueryArgs>),
    /// Inspect a single entity and its relationships
    Inspect {
        /// Document ID
        doc_id: String,
        /// Entity ID
        entity_id: String,
        /// Include child entities
        #[arg(long)]
        children: bool,
        /// Include parent entity
        #[arg(long)]
        parent: bool,
        /// Include referenced catalog type entity
        #[arg(long = "type")]
        include_type: bool,
        /// Include instance IDs referencing this catalog type
        #[arg(long)]
        instances: bool,
    },
    /// Dry-run compile an intent against a document ('-' reads stdin)
    Plan {
        /// Document ID
        doc_id: String,
        /// Intent JSON file path or '-' for stdin
        #[arg(long, value_name = "INTENT.json")]
        file: String,
    },
    /// Compile and commit an intent to a document ('-' reads stdin)
    Commit {
        /// Document ID
        doc_id: String,
        /// Expected current document revision
        #[arg(long = "base-rev")]
        base_rev: u64,
        /// Intent JSON file path or '-' for stdin
        #[arg(long, value_name = "INTENT.json")]
        file: String,
        /// Optional idempotency request ID (auto-generated if omitted)
        #[arg(long)]
        request_id: Option<String>,
        /// Actor name recorded in revision log
        #[arg(long, default_value = DEFAULT_ACTOR)]
        actor: String,
    },
    /// Commit a raw PatchTransaction to a document ('-' reads stdin)
    CommitPatch {
        /// Document ID
        doc_id: String,
        /// PatchTransaction JSON file path or '-' for stdin
        #[arg(long, value_name = "PATCH.json")]
        file: String,
        /// Optional idempotency request ID (auto-generated if omitted)
        #[arg(long)]
        request_id: Option<String>,
        /// Actor name recorded in revision log
        #[arg(long, default_value = DEFAULT_ACTOR)]
        actor: String,
    },
    /// Undo the latest revision on a document
    Undo {
        /// Document ID
        doc_id: String,
        /// Expected current document revision
        #[arg(long = "base-rev")]
        base_rev: u64,
        /// Optional idempotency request ID (auto-generated if omitted)
        #[arg(long)]
        request_id: Option<String>,
        /// Actor name recorded in revision log
        #[arg(long, default_value = DEFAULT_ACTOR)]
        actor: String,
    },
    /// Redo the latest undone revision on a document
    Redo {
        /// Document ID
        doc_id: String,
        /// Expected current document revision
        #[arg(long = "base-rev")]
        base_rev: u64,
        /// Optional idempotency request ID (auto-generated if omitted)
        #[arg(long)]
        request_id: Option<String>,
        /// Actor name recorded in revision log
        #[arg(long, default_value = DEFAULT_ACTOR)]
        actor: String,
    },
    /// Print revision log for a document
    Log {
        /// Document ID
        doc_id: String,
        /// Only include revisions strictly greater than this revision
        #[arg(long)]
        since: Option<u64>,
        /// Maximum number of revisions to return
        #[arg(long, default_value_t = DEFAULT_LOG_LIMIT)]
        limit: usize,
    },
    /// Run Russian engineering norms (insolation, daylight KEO, fire egress, parking)
    Norms {
        /// Document ID in SQLite DB or path to a .bim.json snapshot file
        target: String,
        /// Emit CSV summary instead of JSON report
        #[arg(long)]
        csv: bool,
    },
    /// Run soft diagnostics check on a document
    Check {
        /// Document ID
        doc_id: String,
    },
    /// Run 3D BVH clash detection across MEP, structural, and architectural elements
    Clashes {
        /// Document ID
        doc_id: String,
        /// Optional minimum clearance buffer in meters (default 0.0)
        #[arg(long, default_value_t = 0.0)]
        clearance: f64,
    },
    /// Trace MEP system connectivity, terminal nodes, total run length, and electrical load
    TraceSystem {
        /// Document ID
        doc_id: String,
        /// MepSystem entity ID
        system_id: String,
    },
    /// Query design views (levels, compare, rank, vertical, schedules or impact) with JSON
    Design {
        doc_id: String,
        #[arg(default_value = "{}")]
        query: String,
    },
    /// List rooms, zones, structural IDs and MEP system schedules
    Coordination {
        doc_id: String,
        #[arg(long)]
        phase: Option<String>,
    },
    /// Compute quantity takeoff (GFA, space area, massing volume, rebar tonnage, entity counts)
    Quantities {
        /// Document ID
        doc_id: String,
        /// Optional Phase entity ID for phased quantity takeoff
        #[arg(long)]
        phase: Option<String>,
    },
    /// Render a 2D SVG floorplan for a storey
    Svg {
        /// Document ID
        doc_id: String,
        /// Storey entity ID
        storey_id: String,
        /// Output SVG file path (writes to stdout if omitted)
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// SVG canvas width in pixels
        #[arg(long, default_value_t = 1200)]
        width: u32,
        /// SVG canvas height in pixels
        #[arg(long, default_value_t = 900)]
        height: u32,
        /// Render monochrome CAD drafting view with hatches, dimensions, north arrow, and stamp
        #[arg(long)]
        drafting: bool,
    },
    /// Build 3D RenderPlan JSON for a document
    RenderPlan {
        /// Document ID
        doc_id: String,
        /// Output JSON file path (writes to stdout if omitted)
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
        /// Include Space meshes in the render plan
        #[arg(long)]
        spaces: bool,
        /// Filter RenderPlan to entities visible in this Phase ID
        #[arg(long)]
        phase: Option<String>,
        /// Include 3D reinforcement rebar meshes in the render plan
        #[arg(long)]
        include_rebar: bool,
    },
    /// Start HTTP REST + WebSocket server
    Serve {
        /// Bind IP address
        #[arg(long, default_value = "127.0.0.1")]
        host: IpAddr,
        /// Bind TCP port
        #[arg(long, default_value_t = 7331)]
        port: u16,
        /// Optional static directory for the read-only 3D web viewer
        #[arg(long, value_name = "PATH")]
        viewer_dir: Option<PathBuf>,
    },
    /// Start stdio JSON-RPC 2.0 MCP server
    Mcp {
        /// Optional remote bimbo server URL (uses local SQLite DB if omitted)
        #[arg(long, value_name = "URL")]
        server: Option<String>,
    },
}

#[derive(Debug, clap::Args)]
struct QueryArgs {
    /// Document ID
    doc_id: String,
    /// Comma-separated entity types (e.g. Wall,Slab,Column)
    #[arg(long, value_delimiter = ',', value_parser = parse_entity_type)]
    types: Option<Vec<EntityType>>,
    /// Filter by parent entity ID
    #[arg(long)]
    parent: Option<String>,
    /// Filter by ancestor section ID
    #[arg(long, alias = "section")]
    section_id: Option<String>,
    /// Filter by storey ID
    #[arg(long)]
    storey: Option<String>,
    /// Filter by building ID
    #[arg(long)]
    building: Option<String>,
    /// Filter spaces belonging to a zone ID
    #[arg(long, alias = "zone")]
    zone_id: Option<String>,
    /// Filter MEP nodes, segments, and inline/connected instances by MepSystem ID
    #[arg(long)]
    system_id: Option<String>,
    /// Filter MEP entities and components by MepDomain (e.g. coldWater, sewage, power)
    #[arg(long, value_parser = parse_mep_domain)]
    domain: Option<MepDomain>,
    /// Filter to entities alive as of this Phase ID
    #[arg(long)]
    as_of_phase: Option<String>,
    /// Filter by catalog typeId
    #[arg(long)]
    type_id: Option<String>,
    /// Filter by EntityMeta.mark
    #[arg(long)]
    mark: Option<String>,
    /// Filter to structural elements only
    #[arg(long)]
    structural_only: bool,
    /// Case-insensitive substring filter on entity name
    #[arg(long)]
    name_contains: Option<String>,
    /// Return compact entity summaries
    #[arg(long)]
    compact: bool,
    /// Pagination offset
    #[arg(long)]
    offset: Option<usize>,
    /// Maximum number of items to return
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(Debug, Subcommand)]
enum AssetCommands {
    /// Upload a binary asset to the store and print its SHA-256 JSON metadata
    Put {
        /// Input binary file path (or '-' for stdin)
        file: String,
        /// Asset format tag (e.g. glb, step, brep)
        #[arg(long, default_value = "glb")]
        format: String,
    },
    /// Download a stored binary asset by SHA-256 to a file (or '-' for stdout)
    Get {
        /// Lowercase 64-hex SHA-256 digest
        sha256: String,
        /// Output file path (or '-' for raw stdout)
        out: PathBuf,
    },
    /// Delete unreferenced assets not used by any document snapshot
    Gc,
}

#[derive(Debug, Error)]
enum CliError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Intent(#[from] IntentError),
    #[error(transparent)]
    Migration(#[from] MigrationError),
    #[error(transparent)]
    Render(#[from] bimbo_render_plan::RenderError),
    #[error(transparent)]
    Server(#[from] bimbo_server::ServerError),
    #[error(transparent)]
    Mcp(#[from] bimbo_mcp::McpError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("JSON parse/serialize error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not found: {0}")]
    NotFound(String),
}

impl CliError {
    fn exit_code(&self) -> u8 {
        match self {
            Self::Engine(EngineError::Validation(_))
            | Self::Intent(_)
            | Self::Migration(MigrationError::Validation(_)) => EXIT_REJECTED,
            _ => EXIT_RUNTIME_ERROR,
        }
    }

    fn to_error_json(&self) -> Value {
        match self {
            Self::Engine(EngineError::Validation(errors)) => json!({
                "code": "VALIDATION_FAILED",
                "message": self.to_string(),
                "errors": errors,
            }),
            Self::Migration(MigrationError::Validation(errors)) => json!({
                "code": "VALIDATION_FAILED",
                "message": self.to_string(),
                "errors": errors,
            }),
            Self::Migration(err) => json!({
                "code": "MIGRATION_FAILED",
                "message": err.to_string(),
            }),
            Self::Intent(IntentError::ValidationFailed(errors)) => json!({
                "code": "VALIDATION_FAILED",
                "message": self.to_string(),
                "errors": errors,
            }),
            Self::Intent(err) => {
                let mut map = match serde_json::to_value(err) {
                    Ok(Value::Object(m)) => m,
                    _ => serde_json::Map::new(),
                };
                map.entry("code".to_owned())
                    .or_insert_with(|| json!("INTENT_ERROR"));
                map.insert("message".to_owned(), json!(err.to_string()));
                Value::Object(map)
            }
            Self::Engine(EngineError::DocumentNotFound(msg)) | Self::NotFound(msg) => json!({
                "code": "NOT_FOUND",
                "message": msg,
            }),
            Self::Engine(EngineError::DocumentAlreadyExists(msg)) => json!({
                "code": "ALREADY_EXISTS",
                "message": msg,
            }),
            Self::Engine(EngineError::InvalidArgument(msg)) => json!({
                "code": "INVALID_ARGUMENT",
                "message": msg,
            }),
            other => json!({
                "code": "ERROR",
                "message": other.to_string(),
            }),
        }
    }
}

fn parse_entity_type(raw: &str) -> Result<EntityType, String> {
    let trimmed = raw.trim();
    if let Ok(ty) = serde_json::from_value::<EntityType>(Value::String(trimmed.to_owned())) {
        return Ok(ty);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "site" => Ok(EntityType::Site),
        "building" => Ok(EntityType::Building),
        "section" => Ok(EntityType::Section),
        "storey" => Ok(EntityType::Storey),
        "gridaxis" => Ok(EntityType::GridAxis),
        "space" => Ok(EntityType::Space),
        "zone" => Ok(EntityType::Zone),
        "material" => Ok(EntityType::Material),
        "assemblytype" => Ok(EntityType::AssemblyType),
        "profiletype" => Ok(EntityType::ProfileType),
        "openingtype" => Ok(EntityType::OpeningType),
        "curtainwalltype" => Ok(EntityType::CurtainWallType),
        "stairtype" => Ok(EntityType::StairType),
        "familytype" => Ok(EntityType::FamilyType),
        "wall" => Ok(EntityType::Wall),
        "opening" => Ok(EntityType::Opening),
        "slab" => Ok(EntityType::Slab),
        "roof" => Ok(EntityType::Roof),
        "curtainwall" => Ok(EntityType::CurtainWall),
        "stair" => Ok(EntityType::Stair),
        "ramp" => Ok(EntityType::Ramp),
        "railing" => Ok(EntityType::Railing),
        "shaft" => Ok(EntityType::Shaft),
        "column" => Ok(EntityType::Column),
        "member" => Ok(EntityType::Member),
        "footing" => Ok(EntityType::Footing),
        "familyinstance" => Ok(EntityType::FamilyInstance),
        "mepsystem" => Ok(EntityType::MepSystem),
        "mepnode" => Ok(EntityType::MepNode),
        "mepsegment" => Ok(EntityType::MepSegment),
        "covering" => Ok(EntityType::Covering),
        "reinforcement" => Ok(EntityType::Reinforcement),
        "group" => Ok(EntityType::Group),
        "terrain" => Ok(EntityType::Terrain),
        "siteelement" => Ok(EntityType::SiteElement),
        "mass" => Ok(EntityType::Mass),
        "phase" => Ok(EntityType::Phase),
        "modellink" => Ok(EntityType::ModelLink),
        _ => Err(format!(
            "unknown entity type '{trimmed}' (expected one of: Site, Building, Section, Storey, GridAxis, Space, Zone, Material, AssemblyType, ProfileType, OpeningType, CurtainWallType, StairType, FamilyType, Wall, Opening, Slab, Roof, CurtainWall, Stair, Ramp, Railing, Shaft, Covering, Column, Member, Footing, Reinforcement, MepSystem, MepNode, MepSegment, FamilyInstance, Group, Terrain, SiteElement, Mass, Phase, ModelLink)"
        )),
    }
}

fn parse_mep_domain(raw: &str) -> Result<MepDomain, String> {
    let trimmed = raw.trim();
    if let Ok(dom) = serde_json::from_value::<MepDomain>(Value::String(trimmed.to_owned())) {
        return Ok(dom);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "hvacsupply" | "hvac_supply" => Ok(MepDomain::HvacSupply),
        "hvacexhaust" | "hvac_exhaust" => Ok(MepDomain::HvacExhaust),
        "hvacreturn" | "hvac_return" => Ok(MepDomain::HvacReturn),
        "hvacoutside" | "hvac_outside" => Ok(MepDomain::HvacOutside),
        "coldwater" | "cold_water" => Ok(MepDomain::ColdWater),
        "hotwater" | "hot_water" => Ok(MepDomain::HotWater),
        "sewage" => Ok(MepDomain::Sewage),
        "stormdrain" | "storm_drain" => Ok(MepDomain::StormDrain),
        "heating" => Ok(MepDomain::Heating),
        "cooling" => Ok(MepDomain::Cooling),
        "gas" => Ok(MepDomain::Gas),
        "firesuppression" | "fire_suppression" => Ok(MepDomain::FireSuppression),
        "power" => Ok(MepDomain::Power),
        "lighting" => Ok(MepDomain::Lighting),
        "data" => Ok(MepDomain::Data),
        "firealarm" | "fire_alarm" => Ok(MepDomain::FireAlarm),
        "lowvoltage" | "low_voltage" => Ok(MepDomain::LowVoltage),
        "earthing" => Ok(MepDomain::Earthing),
        _ => Err(format!("unknown MEP domain '{trimmed}'")),
    }
}

fn resolve_db_path(cli_db: Option<PathBuf>) -> PathBuf {
    cli_db
        .or_else(|| std::env::var_os("BIMBO_DB").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DB_PATH))
}

fn init_tracing(is_serve: bool) {
    let default_level = if is_serve { "info" } else { "warn" };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .try_init();
}

fn read_input_string(path: &str) -> Result<String, CliError> {
    if path == "-" {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        Ok(buf)
    } else {
        Ok(fs::read_to_string(path)?)
    }
}

fn write_output_string(out: Option<&Path>, content: &str) -> Result<(), CliError> {
    if let Some(path) = out {
        fs::write(path, content)?;
    } else {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        handle.write_all(content.as_bytes())?;
        if !content.ends_with('\n') {
            handle.write_all(b"\n")?;
        }
        handle.flush()?;
    }
    Ok(())
}

macro_rules! serialize_json {
    ($value:expr, $pretty:expr) => {
        if $pretty {
            serde_json::to_string_pretty($value)
        } else {
            serde_json::to_string($value)
        }
    };
}

macro_rules! write_json_stdout {
    ($value:expr, $pretty:expr) => {{
        let json = serialize_json!($value, $pretty)?;
        write_output_string(None, &json)
    }};
}

fn write_stderr_line(text: &str) {
    let stderr = io::stderr();
    let mut handle = stderr.lock();
    let _ = writeln!(handle, "{text}");
}

fn next_request_id(provided: Option<String>) -> String {
    provided.unwrap_or_else(|| {
        let mut gen = UuidIdGenerator::new();
        gen.next_id("req")
    })
}

fn emit_commit_result(result: &CommitResult, pretty: bool) -> Result<u8, CliError> {
    write_json_stdout!(result, pretty)?;
    match result {
        CommitResult::Committed { .. } => Ok(EXIT_OK),
        CommitResult::Conflict { current_revision } => {
            write_stderr_line(&format!(
                "revision conflict: current revision is {current_revision}"
            ));
            Ok(EXIT_CONFLICT)
        }
        CommitResult::Rejected { code, message, .. } => {
            write_stderr_line(&format!("commit rejected ({code:?}): {message}"));
            Ok(EXIT_REJECTED)
        }
    }
}

fn handle_schema(
    out_dir: Option<PathBuf>,
    target: CliSchemaTarget,
    pretty: bool,
) -> Result<u8, CliError> {
    if let Some(dir) = out_dir {
        fs::create_dir_all(&dir)?;
        let files = [
            ("model.schema.json", model_json_schema()),
            ("entity.schema.json", entity_json_schema()),
            ("patch.schema.json", patch_transaction_json_schema()),
            ("intent.schema.json", intent_json_schema()),
        ];
        let mut written = Vec::with_capacity(files.len());
        for (name, schema_val) in files {
            let path = dir.join(name);
            let json_text = serde_json::to_string_pretty(&schema_val)?;
            fs::write(&path, format!("{json_text}\n"))?;
            written.push(path.display().to_string());
        }
        write_json_stdout!(
            &json!({
                "outDir": dir.display().to_string(),
                "files": written,
            }),
            pretty
        )?;
        return Ok(EXIT_OK);
    }

    match target {
        CliSchemaTarget::Model => write_json_stdout!(&model_json_schema(), pretty)?,
        CliSchemaTarget::Entity => write_json_stdout!(&entity_json_schema(), pretty)?,
        CliSchemaTarget::Patch => write_json_stdout!(&patch_transaction_json_schema(), pretty)?,
        CliSchemaTarget::Intent => write_json_stdout!(&intent_json_schema(), pretty)?,
        CliSchemaTarget::All => {
            let bundle = SchemaBundleResponse {
                model: model_json_schema(),
                entity: entity_json_schema(),
                patch: patch_transaction_json_schema(),
                intent: intent_json_schema(),
            };
            write_json_stdout!(&bundle, pretty)?;
        }
    }
    Ok(EXIT_OK)
}

fn handle_commit_intent(
    engine: &BimEngine,
    doc_id: &str,
    base_rev: u64,
    file: &str,
    request_id: Option<String>,
    actor: String,
    pretty: bool,
) -> Result<u8, CliError> {
    let raw = read_input_string(file)?;
    let intent: Intent = serde_json::from_str(&raw)?;
    let req_id = next_request_id(request_id);
    let intent_json = serde_json::to_value(&intent)?;

    // Check idempotency against revision_log first so exact replays succeed even after
    // the document has advanced past base_rev, and mismatched payloads return Rejected (exit 3).
    let history = engine.revision_log(doc_id, None, usize::MAX)?;
    if let Some(existing) = history.into_iter().find(|rec| rec.request_id == req_id) {
        let same_payload = existing.base_revision == base_rev
            && existing.intent_json.as_ref().is_some_and(|prev| {
                canonical_json_bytes(prev) == canonical_json_bytes(&intent_json)
            });
        if same_payload {
            let replayed = CommitIntentResponse {
                commit: CommitResult::Committed {
                    change_set: ChangeSet {
                        doc_id: existing.doc_id,
                        request_id: existing.request_id,
                        revision: existing.revision,
                        actor: existing.actor,
                        kind: existing.kind,
                        transaction: existing.forward_patch,
                    },
                    can_undo: true,
                    can_redo: false,
                },
                compiled: CompiledIntentSummary {
                    created_ids: Vec::new(),
                    updated_ids: Vec::new(),
                    deleted_ids: Vec::new(),
                    ref_map: Default::default(),
                    diagnostics: Vec::new(),
                    summary: format!("idempotent replay of revision {}", existing.revision),
                },
            };
            write_json_stdout!(&replayed, pretty)?;
            return Ok(EXIT_OK);
        }
        let rejected = CommitResult::Rejected {
            code: RejectCode::RequestIdConflict,
            message: format!("requestId '{req_id}' was already used with a different payload"),
            errors: Vec::new(),
        };
        return emit_commit_result(&rejected, pretty);
    }

    let snapshot = engine.get_snapshot(doc_id)?;
    if snapshot.revision != base_rev {
        let conflict = CommitResult::Conflict {
            current_revision: snapshot.revision,
        };
        return emit_commit_result(&conflict, pretty);
    }

    let mut id_gen = UuidIdGenerator::new();
    let compiled = compile_intent(&snapshot, &intent, &req_id, &mut id_gen)?;
    let meta = CommitMetadata {
        actor,
        intent_json: Some(intent_json),
    };
    let commit = engine.commit_patch(doc_id, &req_id, compiled.patch, meta)?;

    match commit {
        CommitResult::Committed { .. } => {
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
            write_json_stdout!(&response, pretty)?;
            Ok(EXIT_OK)
        }
        other => emit_commit_result(&other, pretty),
    }
}

fn run(cli: Cli) -> Result<u8, CliError> {
    let pretty = cli.pretty;
    let db_path = resolve_db_path(cli.db);

    match cli.command {
        Commands::Schema { out_dir, target } => handle_schema(out_dir, target, pretty),
        Commands::Mcp { server } => {
            let backend: Box<dyn McpBackend> = if let Some(url) = server {
                Box::new(HttpBackend::new(url))
            } else {
                let engine = Arc::new(BimEngine::open_sqlite(&db_path)?);
                Box::new(LocalBackend::new(engine))
            };
            bimbo_mcp::run_stdio(backend)?;
            Ok(EXIT_OK)
        }
        Commands::Serve {
            host,
            port,
            viewer_dir,
        } => {
            let engine = Arc::new(BimEngine::open_sqlite(&db_path)?);
            let addr = SocketAddr::new(host, port);
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(async move {
                info!(
                    %addr,
                    db = %db_path.display(),
                    viewer_dir = ?viewer_dir,
                    "starting bimbo server"
                );
                serve_with_viewer(engine, addr, ServerConfig { viewer_dir }, async {
                    if let Err(err) = tokio::signal::ctrl_c().await {
                        error!(%err, "failed to listen for ctrl-c signal");
                    } else {
                        info!("received shutdown signal, stopping server");
                    }
                })
                .await
            })?;
            Ok(EXIT_OK)
        }
        Commands::Init { name, id } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let summary = engine.create_document(id, &name)?;
            write_json_stdout!(&summary, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::List => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let docs = engine.list_documents()?;
            write_json_stdout!(&docs, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Info { doc_id } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let view = engine.summary(&doc_id)?;
            write_json_stdout!(&view, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Export { doc_id, out } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let json = engine.export_json(&doc_id, pretty)?;
            write_output_string(out.as_deref(), &json)?;
            Ok(EXIT_OK)
        }
        Commands::ExportGlb {
            doc_id,
            out,
            phase,
            include_rebar,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let opts = RenderPlanOptions {
                phase_id: phase,
                include_rebar,
                include_grid: false,
                ..RenderPlanOptions::default()
            };
            let plan = build_render_plan(&snapshot, &opts);
            let glb_bytes = export_render_plan_to_glb(&plan)?;
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out, &glb_bytes)?;
            write_json_stdout!(
                &json!({
                    "docId": doc_id,
                    "out": out.display().to_string(),
                    "bytes": glb_bytes.len(),
                }),
                pretty
            )?;
            Ok(EXIT_OK)
        }
        Commands::ExportIfc {
            doc_id,
            out,
            phase,
            include_rebar,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let step = export_ifc43_snapshot(&snapshot, phase.as_deref(), include_rebar)?;
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out, step.as_bytes())?;
            write_json_stdout!(
                &json!({
                    "docId": doc_id,
                    "out": out.display().to_string(),
                    "bytes": step.len(),
                }),
                pretty
            )?;
            Ok(EXIT_OK)
        }
        Commands::Import { file, id, migrate } => {
            let raw = read_input_string(&file)?;
            let engine = BimEngine::open_sqlite(&db_path)?;
            let summary = engine.import_json_with_migration(id, &raw, migrate)?;
            write_json_stdout!(&summary, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Migrate { input, output } => {
            let raw = read_input_string(&input)?;
            let doc: Value = serde_json::from_str(&raw)?;
            let migrated = migrate_to_current(doc)?;
            let mut formatted = serde_json::to_string_pretty(&migrated)?;
            formatted.push('\n');
            fs::write(&output, formatted)?;
            Ok(EXIT_OK)
        }
        Commands::Asset { command } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            match command {
                AssetCommands::Put { file, format } => {
                    let bytes = if file == "-" {
                        let mut buf = Vec::new();
                        io::stdin().read_to_end(&mut buf)?;
                        buf
                    } else {
                        fs::read(&file)?
                    };
                    let byte_len = bytes.len();
                    let sha256 = engine.put_asset(&format, &bytes)?;
                    write_json_stdout!(
                        &json!({
                            "sha256": sha256,
                            "format": format.trim().to_ascii_lowercase(),
                            "byteLen": byte_len,
                        }),
                        pretty
                    )?;
                    Ok(EXIT_OK)
                }
                AssetCommands::Get { sha256, out } => {
                    let blob = engine
                        .get_asset(&sha256)?
                        .ok_or_else(|| CliError::NotFound(format!("asset '{sha256}' not found")))?;
                    if out == Path::new("-") {
                        let stdout = io::stdout();
                        let mut handle = stdout.lock();
                        handle.write_all(&blob.data)?;
                        handle.flush()?;
                    } else {
                        fs::write(&out, &blob.data)?;
                    }
                    Ok(EXIT_OK)
                }
                AssetCommands::Gc => {
                    let deleted_count = engine.gc_unreferenced_assets()?;
                    write_json_stdout!(&json!({ "deletedCount": deleted_count }), pretty)?;
                    Ok(EXIT_OK)
                }
            }
        }
        Commands::Query(q) => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let query = EntityQuery {
                types: q.types,
                parent_id: q.parent,
                section_id: q.section_id,
                storey_id: q.storey,
                building_id: q.building,
                zone_id: q.zone_id,
                system_id: q.system_id,
                domain: q.domain,
                as_of_phase_id: q.as_of_phase,
                type_id: q.type_id,
                mark: q.mark,
                structural_only: q.structural_only.then_some(true),
                name_contains: q.name_contains,
                bbox: None,
                offset: q.offset,
                limit: q.limit,
                compact: q.compact,
            };
            let result = engine.query(&q.doc_id, &query)?;
            write_json_stdout!(&result, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Inspect {
            doc_id,
            entity_id,
            children,
            parent,
            include_type,
            instances,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let any_flag = children || parent || include_type || instances;
            let opts = if any_flag {
                InspectOptions {
                    include_parent: parent,
                    include_children: children,
                    include_type,
                    include_instances: instances,
                }
            } else {
                InspectOptions::default()
            };
            let result = engine
                .inspect(&doc_id, &entity_id, &opts)?
                .ok_or_else(|| CliError::NotFound(format!("entity '{entity_id}' not found")))?;
            write_json_stdout!(&result, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Plan { doc_id, file } => {
            let raw = read_input_string(&file)?;
            let intent: Intent = serde_json::from_str(&raw)?;
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let mut id_gen = UuidIdGenerator::new();
            let compiled = compile_intent(&snapshot, &intent, "dry-run", &mut id_gen)?;
            write_json_stdout!(&compiled, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Commit {
            doc_id,
            base_rev,
            file,
            request_id,
            actor,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            handle_commit_intent(&engine, &doc_id, base_rev, &file, request_id, actor, pretty)
        }
        Commands::CommitPatch {
            doc_id,
            file,
            request_id,
            actor,
        } => {
            let raw = read_input_string(&file)?;
            let tx: PatchTransaction = serde_json::from_str(&raw)?;
            let req_id = next_request_id(request_id);
            let engine = BimEngine::open_sqlite(&db_path)?;
            let meta = CommitMetadata {
                actor,
                intent_json: None,
            };
            let result = engine.commit_patch(&doc_id, &req_id, tx, meta)?;
            emit_commit_result(&result, pretty)
        }
        Commands::Undo {
            doc_id,
            base_rev,
            request_id,
            actor,
        } => {
            let req_id = next_request_id(request_id);
            let engine = BimEngine::open_sqlite(&db_path)?;
            let result = engine.undo(&doc_id, &req_id, base_rev, &actor)?;
            emit_commit_result(&result, pretty)
        }
        Commands::Redo {
            doc_id,
            base_rev,
            request_id,
            actor,
        } => {
            let req_id = next_request_id(request_id);
            let engine = BimEngine::open_sqlite(&db_path)?;
            let result = engine.redo(&doc_id, &req_id, base_rev, &actor)?;
            emit_commit_result(&result, pretty)
        }
        Commands::Log {
            doc_id,
            since,
            limit,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let records = engine.revision_log(&doc_id, since, limit)?;
            write_json_stdout!(&records, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Norms { target, csv } => {
            let path = Path::new(&target);
            let snapshot = if path.exists() && path.is_file() {
                let raw = fs::read_to_string(path)?;
                let value: Value = serde_json::from_str(&raw)?;
                migrate_to_current(value)?
            } else {
                let engine = BimEngine::open_sqlite(&db_path)?;
                engine.get_snapshot(&target)?
            };
            let report = evaluate_norms(&snapshot, &NormsConfig::default());
            if csv {
                write_output_string(None, &norms_summary_csv(&report))?;
            } else {
                write_json_stdout!(&report, pretty)?;
            }
            Ok(EXIT_OK)
        }
        Commands::Check { doc_id } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let diagnostics = check_model(&snapshot);
            let response = CheckResponse {
                revision: snapshot.revision,
                diagnostics,
            };
            write_json_stdout!(&response, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Clashes { doc_id, clearance } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let clearance_m = clearance.max(0.0);
            let clashes = engine.detect_clashes(&doc_id, clearance_m)?;
            write_json_stdout!(
                &json!({
                    "docId": doc_id,
                    "clearanceM": clearance_m,
                    "total": clashes.len(),
                    "clashes": clashes,
                }),
                pretty
            )?;
            Ok(EXIT_OK)
        }
        Commands::TraceSystem { doc_id, system_id } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let trace = engine.trace_mep_system(&doc_id, &system_id)?;
            write_json_stdout!(&trace, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Design { doc_id, query } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let report = bimbo_engine::design::query_document(
                &engine,
                &doc_id,
                &serde_json::from_str(&query)?,
            )?;
            write_json_stdout!(&report, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Coordination { doc_id, phase } => {
            let snapshot = BimEngine::open_sqlite(&db_path)?.get_snapshot(&doc_id)?;
            let report = bimbo_engine::coordination_report(&snapshot, phase.as_deref())?;
            write_json_stdout!(&report, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Quantities { doc_id, phase } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let report = engine.compute_quantities(&doc_id, phase.as_deref())?;
            write_json_stdout!(&report, pretty)?;
            Ok(EXIT_OK)
        }
        Commands::Svg {
            doc_id,
            storey_id,
            out,
            width,
            height,
            drafting,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let opts = SvgOptions {
                width_px: width,
                height_px: height,
                drafting,
                ..SvgOptions::default()
            };
            let svg = render_storey_svg(&snapshot, &storey_id, &opts)?;
            write_output_string(out.as_deref(), &svg)?;
            Ok(EXIT_OK)
        }
        Commands::RenderPlan {
            doc_id,
            out,
            spaces,
            phase,
            include_rebar,
        } => {
            let engine = BimEngine::open_sqlite(&db_path)?;
            let snapshot = engine.get_snapshot(&doc_id)?;
            let opts = RenderPlanOptions {
                include_spaces: spaces,
                phase_id: phase,
                include_rebar,
                ..RenderPlanOptions::default()
            };
            let plan = build_render_plan(&snapshot, &opts);
            let json = serialize_json!(&plan, pretty)?;
            write_output_string(out.as_deref(), &json)?;
            Ok(EXIT_OK)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_tracing(matches!(cli.command, Commands::Serve { .. }));
    let pretty = cli.pretty;

    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            let payload = err.to_error_json();
            let text = if pretty {
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| err.to_string())
            } else {
                serde_json::to_string(&payload).unwrap_or_else(|_| err.to_string())
            };
            write_stderr_line(&text);
            ExitCode::from(err.exit_code())
        }
    }
}
