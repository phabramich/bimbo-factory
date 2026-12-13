# Epoch 0 — Foundation (Standalone Rust Core)

**Goal:** Ship a fast, deterministic, standalone Rust binary `bimbo` implementing all 4 architecture layers (`bimbo-schema`, `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan`, `bimbo-server`, `bimbo-mcp`, `bimbo-cli`) for the `bimbo` v`0.1.0` architectural core format.

**Out of scope for Epoch 0:** Web/3D GUI viewer (Epoch 1), `Column`/`Beam`/`Stair`/`Roof` (Epoch 2), MEP graphs (Epoch 3), GLB asset families & Revit/IFC import (Epoch 4), authentication/multi-tenancy.

**Canonical spec:** Read [../SPEC.md](../SPEC.md) and [../../AGENTS.md](../../AGENTS.md) before starting any task.

---

## Prerequisite (Host Machine)

Rust toolchain is required before running any task:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustup component add rustfmt clippy
rustc --version && cargo --version && cargo clippy --version && cargo fmt --version
```

Minimum supported version: Rust `1.82` (edition `2021`).

---

## Execution DAG & Waves

Run tasks within the same wave **in parallel** (they touch disjoint crates/files). Do not start a wave until its upstream dependencies pass `cargo clippy` and `cargo test`.

```text
Wave 0:  [T0.1 Workspace bootstrap]
                     │
Wave 1:  [T0.2 bimbo-schema: model, geometry, patch, ModelIndex, JSON Schema]
                     │
Wave 2:  [T0.3 bimbo-schema: hard validator (validate_model)]
            ┌────────┼────────┐
Wave 3:  [T0.4]   [T0.5]   [T0.6]     <-- 3 parallel subagents
         engine   intents  render-plan
            └────┬───┴───┬────┘
Wave 4:       [T0.7]  [T0.8]          <-- 2 parallel subagents
              server   mcp
                 └───┬───┘
Wave 5:          [T0.9 cli]
                     │
Wave 6:          [T0.10 e2e integration tests]
```

| Task | Crate(s) | Depends on | Parallel group | Est. size | Status |
|---|---|---|---|---|---|
| `T0.1` | root + crate stubs | — | Wave 0 | S | **done** |
| `T0.2` | `bimbo-schema` | `T0.1` | Wave 1 | M | **done** |
| `T0.3` | `bimbo-schema` | `T0.2` | Wave 2 | M | **done** |
| `T0.4` | `bimbo-engine` | `T0.3` | Wave 3 | L | **done** |
| `T0.5` | `bimbo-intents` | `T0.3` | Wave 3 | L | **done** |
| `T0.6` | `bimbo-render-plan` | `T0.3` | Wave 3 | M | **done** |
| `T0.7` | `bimbo-server` | `T0.4`, `T0.5`, `T0.6` | Wave 4 | M | **done** |
| `T0.8` | `bimbo-mcp` | `T0.4`, `T0.5`, `T0.6`, (HTTP contract of `T0.7`) | Wave 4 | M | **done** |
| `T0.9` | `bimbo-cli` | `T0.7`, `T0.8` | Wave 5 | M | **done** |
| `T0.10` | `bimbo-cli/tests` | `T0.9` | Wave 6 | M | **done** |

### Subagent dispatch prompt template

```text
Implement task <T0.X> in /Users/phabramich/dev/bimbo-core.
Read AGENTS.md, docs/SPEC.md, and section <T0.X> of docs/epochs/00-foundation.md first.
Stay strictly within the listed file scope. Do not create git commits.
Before reporting completion, run cargo fmt --check, cargo clippy --workspace --all-targets -- -D warnings, and the task's cargo test command, and report the exact output.
```

---

## Pinned Workspace Dependencies

Define in root `Cargo.toml` under `[workspace.dependencies]` (in `T0.1`) so every crate uses identical versions:

```toml
[workspace]
resolver = "2"
members = [
  "crates/bimbo-schema",
  "crates/bimbo-engine",
  "crates/bimbo-intents",
  "crates/bimbo-render-plan",
  "crates/bimbo-server",
  "crates/bimbo-mcp",
  "crates/bimbo-cli",
]

[workspace.package]
version = "0.1.0"
edition = "2021"
rust-version = "1.82"
license = "MIT"

[workspace.dependencies]
bimbo-schema = { path = "crates/bimbo-schema" }
bimbo-engine = { path = "crates/bimbo-engine" }
bimbo-intents = { path = "crates/bimbo-intents" }
bimbo-render-plan = { path = "crates/bimbo-render-plan" }
bimbo-server = { path = "crates/bimbo-server" }
bimbo-mcp = { path = "crates/bimbo-mcp" }

serde = { version = "1", features = ["derive", "rc"] }
serde_json = "1"
schemars = "0.8"
thiserror = "2"
rusqlite = { version = "0.32", features = ["bundled"] }
sha2 = "0.10"
hex = "0.4"
uuid = { version = "1", features = ["v4"] }
earcutr = "0.4"
axum = { version = "0.8", features = ["ws"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread", "net", "sync", "signal", "time"] }
tower-http = { version = "0.6", features = ["cors"] }
futures-util = "0.3"
ureq = { version = "2", features = ["json"] }
clap = { version = "4", features = ["derive"] }
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
tempfile = "3"
tokio-tungstenite = "0.26"

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
unreachable = "deny"
dbg_macro = "warn"
```

Every workspace crate sets `[lints] workspace = true` in its `Cargo.toml`. In `#[cfg(test)]` modules only, tests may annotate `#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.

> **Important:** Do **not** enable `serde_json/preserve_order` anywhere in the workspace; canonical JSON hashing relies on `serde_json::Map` being `BTreeMap`-backed.

---

## Tasks

### T0.1 — Workspace Bootstrap

- **Depends on:** None
- **Files to create:**
  - `Cargo.toml` (workspace root with `[workspace.dependencies]` above + `[workspace.lints.clippy]` if desired)
  - `rustfmt.toml` (`edition = "2021"`, `max_width = 100`)
  - `crates/bimbo-schema/Cargo.toml` + `crates/bimbo-schema/src/lib.rs` (empty stub)
  - `crates/bimbo-engine/Cargo.toml` + `crates/bimbo-engine/src/lib.rs`
  - `crates/bimbo-intents/Cargo.toml` + `crates/bimbo-intents/src/lib.rs`
  - `crates/bimbo-render-plan/Cargo.toml` + `crates/bimbo-render-plan/src/lib.rs`
  - `crates/bimbo-server/Cargo.toml` + `crates/bimbo-server/src/lib.rs`
  - `crates/bimbo-mcp/Cargo.toml` + `crates/bimbo-mcp/src/lib.rs`
  - `crates/bimbo-cli/Cargo.toml` (`[[bin]] name = "bimbo" path = "src/main.rs"`) + `crates/bimbo-cli/src/main.rs`
- **Crate dependency wiring (strict DAG):**
  - `bimbo-schema`: `serde`, `serde_json`, `schemars`, `thiserror`
  - `bimbo-engine`: `bimbo-schema`, `rusqlite`, `sha2`, `hex`, `uuid`, `thiserror`, `serde`, `serde_json` (dev: `tempfile`)
  - `bimbo-intents`: `bimbo-schema`, `serde`, `serde_json`, `schemars`, `thiserror`, `uuid`
  - `bimbo-render-plan`: `bimbo-schema`, `serde`, `serde_json`, `thiserror`, `earcutr`
  - `bimbo-server`: `bimbo-schema`, `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan`, `axum`, `tokio`, `tower-http`, `futures-util`, `tracing`, `serde`, `serde_json`, `thiserror` (dev: `tokio-tungstenite`, `tempfile`)
  - `bimbo-mcp`: `bimbo-schema`, `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan`, `schemars`, `ureq`, `tracing`, `serde`, `serde_json`, `thiserror` (dev: `tempfile`)
  - `bimbo-cli`: all 6 library crates + `clap`, `tokio`, `tracing`, `tracing-subscriber`, `serde_json`, `thiserror` (dev: `tempfile`, `tokio-tungstenite`, `ureq`)
- **Note:** If any pinned crate version fails to resolve under the installed `rustc`, adjust only the minor version to the closest compatible release and document it.
- **Verify:**
  - `cargo check --workspace`
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`

---

### T0.2 — `bimbo-schema`: Model, Geometry, Entities, Patch Transactions, `ModelIndex`, JSON Schema

- **Depends on:** `T0.1`
- **Files to create/edit (only under `crates/bimbo-schema/`):**
  - `src/lib.rs` — public re-exports + constants `BIMBO_FORMAT = "bimbo"`, `BIMBO_VERSION = "0.1.0"`, `EPS = 1e-6`, `MIN_SEGMENT_LEN = 1e-4`, `MIN_POLYGON_AREA = 1e-6`.
  - `src/geometry.rs`:
    - `pub type Point2 = [f64; 2];`
    - `pub type Point3 = [f64; 3];`
    - `pub struct Polygon2 { pub outer: Vec<Point2>, #[serde(default, skip_serializing_if = "Vec::is_empty")] pub holes: Vec<Vec<Point2>> }`
    - `pub struct Placement2 { pub position: Point3, pub rotation_z: f64 }` (`camelCase`)
    - `pub struct WorldPlacement { pub latitude: f64, pub longitude: f64, pub elevation: f64, pub true_north_rad: f64 }` (`camelCase`)
    - `pub struct Aabb2 { pub min: Point2, pub max: Point2 }`
    - `pub struct Aabb3 { pub min: Point3, pub max: Point3 }` with `intersects(&self, other: &Aabb3) -> bool`, `expand_point(&mut self, p: Point3)`, `union(&self, other: &Aabb3) -> Aabb3`.
    - Pure 2D helpers: `dist2(a, b) -> f64`, `ring_signed_area(ring: &[Point2]) -> f64`, `polygon_area(poly: &Polygon2) -> f64`, `point_in_ring(p: Point2, ring: &[Point2]) -> bool`, `point_on_segment(p: Point2, a: Point2, b: Point2, eps: f64) -> bool`, `point_in_polygon(p: Point2, poly: &Polygon2) -> bool`, `segments_properly_intersect(a1, a2, b1, b2, eps: f64) -> bool`, `segments_touch_or_intersect(a1, a2, b1, b2, eps: f64) -> bool`, `transform_point2(local: Point2, placement: &Placement2) -> Point2`, `transform_point3(local: Point3, placement: &Placement2) -> Point3`.
  - `src/enums.rs`:
    - `EntityType` (`Site`, `Material`, `WallType`, `SlabType`, `Building`, `GridAxis`, `Storey`, `Wall`, `Opening`, `Slab`, `Space`) — `PascalCase` serde, `Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema`.
    - `MaterialCategory`, `LayerRole`, `WallAlignment`, `OpeningKind`, `SlabKind`, `SpaceFunction` — exact variants from `docs/SPEC.md` §4, `#[serde(rename_all = "camelCase")]`.
  - `src/entities.rs`:
    - `pub type EntityId = String;`
    - `pub struct MaterialLayer { pub material_id: EntityId, pub thickness: f64, pub role: LayerRole }`
    - Individual structs (`SiteEntity`, `MaterialEntity`, `WallTypeEntity`, `SlabTypeEntity`, `BuildingEntity`, `GridAxisEntity`, `StoreyEntity`, `WallEntity`, `OpeningEntity`, `SlabEntity`, `SpaceEntity`) with `#[serde(rename_all = "camelCase")]`, `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]`.
    - Helper methods:
      - `WallTypeEntity::total_thickness(&self) -> f64`
      - `SlabTypeEntity::total_thickness(&self) -> f64`
      - `WallEntity::length(&self) -> f64`
      - `WallEntity::footprint(&self, thickness: f64) -> [Point2; 4]` (CCW quad in Storey XY according to `alignment` in `SPEC.md` §4)
      - `GridAxisEntity::length(&self) -> f64`
    - `#[serde(tag = "type")] pub enum Entity { Site(SiteEntity), Material(MaterialEntity), ... }`
    - Accessors on `Entity`: `id(&self) -> &str`, `entity_type(&self) -> EntityType`, `name(&self) -> &str`, `parent(&self) -> Option<&str>`, `type_id(&self) -> Option<&str>`.
  - `src/model.rs`:
    - `pub struct BimboModel { pub format: String, pub version: String, pub revision: u64, pub roots: Vec<EntityId>, pub entities: BTreeMap<EntityId, Arc<Entity>> }` (`Arc<Entity>` enables cheap structural sharing on `apply_patch` while keeping JSON serialization identical via `serde/rc`)
    - `BimboModel::empty_site(site_id: impl Into<String>, site_name: impl Into<String>) -> Self` (sets `revision: 0`, `roots: vec![id]`, inserts `SiteEntity` with `parent: None, world: None, boundary: None`).
    - `BimboModel::root_site(&self) -> Option<&SiteEntity>`.
  - `src/index.rs`:
    - `pub struct ModelIndex<'a>` built in `O(N)` via `ModelIndex::build(model: &'a BimboModel)`:
      - `get(&self, id: &str) -> Option<&'a Entity>`
      - `children_of(&self, parent_id: &str) -> &[&'a Entity]`
      - `entities_of_type(&self, ty: EntityType) -> &[&'a Entity]`
      - `instances_of_type_id(&self, type_id: &str) -> &[&'a Entity]` (walls using a `WallType`, slabs using a `SlabType`)
      - `types_using_material(&self, material_id: &str) -> &[&'a Entity]` (`WallType`/`SlabType` referencing `material_id`)
      - `ancestor_of_type(&self, entity_id: &str, ty: EntityType) -> Option<&'a Entity>` (cycle-safe!)
      - `subtree_ids(&self, root_id: &str) -> Vec<EntityId>` (deterministic order, cycle-safe, includes `root_id`)
      - `world_aabb(&self, entity_id: &str) -> Option<Aabb3>` (computes exact world-space AABB for spatial entities: `Site` if boundary present, `Building` union of children, `GridAxis`, `Storey` union of children, `Wall`, `Opening`, `Slab`, `Space`; `None` for catalog types `Material`/`WallType`/`SlabType` or empty containers).
  - `src/transaction.rs`:
    - `PatchOp`: `#[serde(tag = "op", rename_all = "camelCase")]`:
      - `ReplaceEntities { entities: BTreeMap<EntityId, Arc<Entity>> }`
      - `DeleteEntities { ids: Vec<EntityId> }`
    - `PatchTransaction { pub id: String, pub base_revision: u64, pub ops: Vec<PatchOp> }` (`camelCase`)
    - `PatchError` (`thiserror`): `RevisionConflict { expected: u64, actual: u64 }`, `EmptyTransaction`, `KeyIdMismatch { key: String, entity_id: String }`.
    - `collect_touched_ids(ops: &[PatchOp]) -> BTreeSet<EntityId>`
    - `apply_patch(model: &BimboModel, tx: &PatchTransaction) -> Result<BimboModel, PatchError>` (returns new model with `revision + 1`).
    - `compute_inverse_patch(before: &BimboModel, tx: &PatchTransaction, inverse_id: String, inverse_base_revision: u64) -> PatchTransaction` (exact `before` snapshot for every touched ID; `replaceEntities` for IDs that existed in `before`, `deleteEntities` for IDs that did not exist in `before`).
    - `diff_models_as_patch(before: &BimboModel, after: &BimboModel, tx_id: String) -> Option<PatchTransaction>` (produces minimal canonical patch turning `before` into `after`, or `None` if `before.entities == after.entities`).
  - `src/json_schema.rs`:
    - `pub fn model_json_schema() -> serde_json::Value` (`schemars::schema_for!(BimboModel)`)
    - `pub fn entity_json_schema() -> serde_json::Value`
    - `pub fn patch_transaction_json_schema() -> serde_json::Value`
- **Unit tests (in `bimbo-schema`):**
  - Round-trip serde JSON test verifying exact `"type": "Wall"`, `"camelCase"` keys, omitted empty `holes`.
  - `WallEntity::footprint` for `center`, `left`, `right` (horizontal, vertical, diagonal walls) — verify CCW area equals `length * thickness`.
  - `apply_patch` + `compute_inverse_patch` round-trip returns identical `entities` map (including create, replace, delete, create+delete same ID in one tx, replace+delete same ID in one tx).
  - `diff_models_as_patch` produces `None` for unchanged model and minimal diff otherwise.
  - `ModelIndex` cycle-safety on malformed parent cycle.
  - `world_aabb` with rotated `Building` (`rotation_z = PI / 2.0`) and elevated `Storey` (`elevation = 3.0`), plus `Slab` downward extrusion check.
  - JSON schema functions return valid JSON objects containing `"$schema"` and entity definitions.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-schema`

---

### T0.3 — `bimbo-schema`: Hard Validator (`validate_model`)

- **Depends on:** `T0.2`
- **Files to create/edit (only under `crates/bimbo-schema/`):**
  - `src/validate.rs` (exported from `src/lib.rs`)
- **Public types:**
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
  #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
  pub enum ValidationErrorCode {
      UnsupportedFormat,
      UnsupportedVersion,
      InvalidRoots,
      MissingRootSite,
      KeyIdMismatch,
      InvalidId,
      InvalidName,
      NonFiniteNumber,
      OutOfRange,
      InvalidColor,
      EmptyLayers,
      DegenerateSegment,
      InvalidPolygon,
      InvalidParent,
      DanglingParent,
      ParentCycle,
      OrphanEntity,
      DanglingRef,
      WrongRefType,
      OpeningOutOfBounds,
      OpeningOverlap,
  }

  #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
  #[serde(rename_all = "camelCase")]
  pub struct ValidationError {
      pub code: ValidationErrorCode,
      pub entity_id: Option<String>,
      pub field: Option<String>,
      pub message: String,
  }

  pub fn validate_entity_id(id: &str) -> bool;
  pub fn validate_model(model: &BimboModel) -> Result<(), Vec<ValidationError>>;
  ```
- **Required hard checks (collect ALL errors into `Vec<ValidationError>`, never early-return on first entity error):**
  1. Envelope: `format == "bimbo"`, `version == "0.1.0"`, `roots.len() == 1`, `entities[roots[0]]` exists and is `Entity::Site` with `parent == None`.
  2. Keys & IDs: `key == entity.id()`, `validate_entity_id(id)` (`1..=128` ASCII `[A-Za-z0-9:_-]`, does NOT start with `$`).
  3. Names: `trimmed` non-empty, `1..=256` chars, no ASCII/Unicode control chars.
  4. Numbers: every `f64` finite; ranges match `SPEC.md` §3–§4:
     - `WorldPlacement`: `latitude ∈ [-90, 90]`, `longitude ∈ [-180, 180]`.
     - `Material`: `color` matches `^#[0-9A-Fa-f]{6}$`, `opacity ∈ [0.0, 1.0]`, `density_kg_m3` if `Some` is `> 0.0`.
     - `MaterialLayer`: `thickness > 0.0`, `material_id` exists and is `Entity::Material`.
     - `WallType` / `SlabType`: `!layers.is_empty()`.
     - `GridAxis`: `dist2(start, end) > MIN_SEGMENT_LEN`.
     - `Storey`: `height > 0.0` (`elevation` may be negative!).
     - `Wall`: `dist2(start, end) > MIN_SEGMENT_LEN`, `height > 0.0`, `type_id` exists and is `Entity::WallType`.
     - `Opening`: `offset_along_axis >= 0.0`, `sill_height >= 0.0`, `width > 0.0`, `height > 0.0`.
     - `Slab`: `type_id` exists and is `Entity::SlabType`, valid `geometry`.
     - `Space`: `height > 0.0`, valid `geometry`.
  5. `Polygon2` validation (for `Site.boundary`, `Slab.geometry`, `Space.geometry`):
     - `outer.len() >= 3`; all coords finite.
     - No duplicate consecutive points (including closing edge `last -> first`!) within `EPS`.
     - Simple ring: no pair of non-adjacent edges intersects or touches (within `EPS`).
     - `ring_signed_area(&outer) > MIN_POLYGON_AREA` (strictly CCW).
     - Each hole: `len >= 3`, no duplicate consecutive points, simple ring, `ring_signed_area(&hole) < -MIN_POLYGON_AREA` (strictly CW).
     - Each hole vertex strictly inside `outer` (`point_in_ring` and not on `outer` boundary), and no hole edge touches/intersects any `outer` edge.
     - No two holes intersect/touch edges or contain each other.
  6. Hierarchy (`parent` allowlist from `SPEC.md` §4):
     - Only root `Site` may have `parent: None` (a second `Site` is rejected via `InvalidParent`).
     - Parent exists (`DanglingParent`), parent type allowed (`InvalidParent`).
     - Cycle detection (`ParentCycle`) and root reachability (`OrphanEntity`).
  7. `Opening` vs parent `Wall`:
     - `offset_along_axis + width <= wall.length() + EPS` (`OpeningOutOfBounds`).
     - `sill_height + height <= wall.height + EPS` (`OpeningOutOfBounds`).
     - Sibling openings on the same wall: reject if `min(a_x2, b_x2) - max(a_x1, b_x1) > EPS && min(a_z2, b_z2) - max(a_z1, b_z1) > EPS` (`OpeningOverlap`). Touching edges are **allowed**.
  8. Sort errors deterministically (by `entity_id`, `field`, `code` or `BTreeMap` iteration order) so tests and agent outputs are stable.
- **Unit tests:** cover every single `ValidationErrorCode` variant (at least 20 unit tests), including: CW outer polygon rejected, CCW hole rejected, bow-tie self-intersecting polygon rejected, hole outside outer rejected, overlapping holes rejected, closed ring (duplicated last vertex) rejected, `$ref` ID rejected, NaN/Inf rejected, negative storey elevation accepted, touching sibling openings accepted, overlapping sibling openings rejected, multi-error aggregation in one call.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-schema`

---

### T0.4 — `bimbo-engine`: Storage (Memory + SQLite), CAS, Idempotency, Auto-Undo/Redo, Query API

- **Depends on:** `T0.3`
- **Files to create/edit (only under `crates/bimbo-engine/`):**
  - `src/lib.rs` — exports
  - `src/error.rs` — `EngineError` (`thiserror`: `DocumentNotFound`, `DocumentAlreadyExists`, `InvalidArgument`, `Storage`, `Serialization`, `Validation(Vec<ValidationError>)`)
  - `src/canonical.rs` — `canonical_json_bytes(value: &serde_json::Value) -> Vec<u8>` (normalizes `-0.0` floats to `0.0` recursively, keys sorted by `BTreeMap`) and `sha256_hex(&[u8]) -> String`.
  - `src/types.rs` (`Serialize, Deserialize`, `camelCase`):
    - `DocumentSummary { id, name, revision, entity_count, created_at_ms, updated_at_ms }`
    - `RevisionKind` (`Commit`, `Undo`, `Redo`)
    - `RevisionRecord { doc_id, revision, request_id, base_revision, actor, kind, target_revision: Option<u64>, forward_patch: PatchTransaction, inverse_patch: PatchTransaction, intent_json: Option<serde_json::Value>, created_at_ms: i64 }`
    - `ChangeSet { doc_id, request_id, revision, actor, kind, transaction: PatchTransaction }`
    - `RejectCode` (`InvalidRequest`, `RequestIdConflict`, `EmptyPatch`, `PatchError`, `ValidationFailed`, `NothingToUndo`, `NothingToRedo`)
    - `CommitResult` (`#[serde(tag = "status", rename_all = "camelCase")]`):
      - `Committed { change_set: ChangeSet, can_undo: bool, can_redo: bool }`
      - `Conflict { current_revision: u64 }`
      - `Rejected { code: RejectCode, message: String, errors: Vec<ValidationError> }`
    - `CommitMetadata { pub actor: String, pub intent_json: Option<serde_json::Value> }`
  - `src/query.rs` — Agent-friendly read API:
    - `DocumentSummaryView { doc_id, name, revision, counts_by_type: BTreeMap<EntityType, usize>, buildings: Vec<BuildingOverview>, world_aabb: Option<Aabb3> }`
    - `BuildingOverview { id, name, storeys: Vec<StoreyOverview>, grid_axis_count: usize }`
    - `StoreyOverview { id, name, elevation, height, counts_by_type: BTreeMap<EntityType, usize> }`
    - `EntityQuery { pub types: Option<Vec<EntityType>>, pub parent_id: Option<EntityId>, pub storey_id: Option<EntityId>, pub building_id: Option<EntityId>, pub type_id: Option<EntityId>, pub name_contains: Option<String>, pub bbox: Option<Aabb3>, pub offset: Option<usize>, pub limit: Option<usize>, pub compact: bool }`
    - `QueryItem`: either full `Entity` JSON or compact `{ id, type, name, parent, typeId?, aabb? }` when `compact == true`.
    - `QueryResult { revision: u64, total: usize, items: Vec<serde_json::Value> }`
    - `InspectOptions { pub include_parent: bool, pub include_children: bool, pub include_type: bool, pub include_instances: bool }`
    - `InspectResult { revision: u64, entity: Entity, aabb: Option<Aabb3>, parent: Option<Entity>, children: Vec<Entity>, type_entity: Option<Entity>, instance_ids: Vec<EntityId> }`
    - Defaults: `limit` defaults to `100`, capped at `1000`.
  - `src/store.rs` — `DocumentStore` trait (sync, `Send`) + `MemoryStore` implementation.
  - `src/sqlite.rs` — `SqliteStore` implementation (`rusqlite::Connection` with `bundled`):
    - Pragmas on open: `journal_mode = WAL`, `foreign_keys = ON`, `synchronous = NORMAL`, `busy_timeout = 5000`.
    - Check `PRAGMA user_version`: if `0` and tables don't exist, create schema and set `user_version = 1`; if non-zero and `!= 1`, return `EngineError::Storage`.
    - Tables:
      ```sql
      CREATE TABLE IF NOT EXISTS document (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        revision INTEGER NOT NULL,
        format TEXT NOT NULL,
        version TEXT NOT NULL,
        roots_json TEXT NOT NULL,
        undo_stack_json TEXT NOT NULL,
        redo_stack_json TEXT NOT NULL,
        created_at_ms INTEGER NOT NULL,
        updated_at_ms INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS entity (
        doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
        entity_id TEXT NOT NULL,
        entity_type TEXT NOT NULL,
        parent_id TEXT,
        data_json TEXT NOT NULL,
        PRIMARY KEY (doc_id, entity_id)
      );
      CREATE INDEX IF NOT EXISTS idx_entity_doc_type ON entity(doc_id, entity_type);
      CREATE INDEX IF NOT EXISTS idx_entity_doc_parent ON entity(doc_id, parent_id);

      CREATE TABLE IF NOT EXISTS processed_request (
        request_id TEXT PRIMARY KEY,
        doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
        fingerprint TEXT NOT NULL,
        response_json TEXT NOT NULL,
        created_at_ms INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS revision_log (
        doc_id TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
        revision INTEGER NOT NULL,
        request_id TEXT NOT NULL UNIQUE,
        base_revision INTEGER NOT NULL,
        actor TEXT NOT NULL,
        kind TEXT NOT NULL,
        target_revision INTEGER,
        forward_patch_json TEXT NOT NULL,
        inverse_patch_json TEXT NOT NULL,
        intent_json TEXT,
        created_at_ms INTEGER NOT NULL,
        PRIMARY KEY (doc_id, revision)
      );
      ```
    - All mutations (`create`, `import`, `commit_patch`, `undo`, `redo`) execute inside a single `IMMEDIATE` SQLite transaction with CAS `UPDATE document SET revision = ? ... WHERE id = ? AND revision = ?`.
    - Keep an in-memory snapshot cache per `doc_id` invalidated/updated only after commit succeeds.
  - `src/engine.rs` — `pub struct BimEngine { store: Mutex<Box<dyn DocumentStore>> }` (`Send + Sync`!):
    - Constructors: `BimEngine::in_memory()`, `BimEngine::open_sqlite(path: impl AsRef<Path>) -> Result<Self, EngineError>`.
    - Methods:
      - `list_documents(&self) -> Result<Vec<DocumentSummary>, EngineError>`
      - `create_document(&self, doc_id: Option<String>, name: &str) -> Result<DocumentSummary, EngineError>` (creates root `Site` with id `site:{doc_id}` or `site:main` — validate `doc_id` with `validate_entity_id`; auto-generate `doc:{uuid}` if `None`).
      - `delete_document(&self, doc_id: &str) -> Result<(), EngineError>`
      - `get_snapshot(&self, doc_id: &str) -> Result<BimboModel, EngineError>`
      - `export_json(&self, doc_id: &str, pretty: bool) -> Result<String, EngineError>`
      - `import_json(&self, doc_id: Option<String>, json: &str) -> Result<DocumentSummary, EngineError>` (parses + runs `validate_model` before saving).
      - `commit_patch(&self, doc_id: &str, request_id: &str, tx: PatchTransaction, meta: CommitMetadata) -> Result<CommitResult, EngineError>`
      - `undo(&self, doc_id: &str, request_id: &str, base_revision: u64, actor: &str) -> Result<CommitResult, EngineError>`
      - `redo(&self, doc_id: &str, request_id: &str, base_revision: u64, actor: &str) -> Result<CommitResult, EngineError>`
      - `revision_log(&self, doc_id: &str, since_revision: Option<u64>, limit: usize) -> Result<Vec<RevisionRecord>, EngineError>`
      - `summary(&self, doc_id: &str) -> Result<DocumentSummaryView, EngineError>`
      - `query(&self, doc_id: &str, q: &EntityQuery) -> Result<QueryResult, EngineError>`
      - `inspect(&self, doc_id: &str, entity_id: &str, opts: &InspectOptions) -> Result<Option<InspectResult>, EngineError>`
    - **Note:** Update `document.name` if root `Site.name` changed in a commit/undo/redo.
    - **Note on idempotency:** Cache only `Committed` responses? No — cache `Committed` (not `Conflict`, because a caller shouldn't get stuck on a stale `Conflict`, or document clearly: retry with same `requestId` after `Committed` returns the exact cached `Committed` result; retry with different payload returns `Rejected(RequestIdConflict)`). Enforce `request_id` non-empty (`1..=128` chars). Also make `undo` and `redo` idempotent on `request_id` using the same `processed_request` table!
- **Unit tests (run the SAME contract test suite against BOTH `MemoryStore` AND `SqliteStore`!):**
  - Create, list, open, reopen SQLite from disk (persistence across `drop`), delete.
  - Commit valid patch → revision increments; invalid patch → `Rejected(ValidationFailed)` and revision/entities untouched.
  - CAS mismatch → `Conflict { current_revision }`.
  - Idempotency: exact replay returns cached `Committed` without bumping revision; same `request_id` + different patch returns `Rejected(RequestIdConflict)`; `-0.0` vs `0.0` treated identically.
  - Undo/redo lifecycle: commit r1, commit r2, undo → r3 (equals r1), undo → r4 (equals r0), undo again → `NothingToUndo`, redo → r5 (equals r1), new commit → r6 clears redo stack, redo → `NothingToRedo`.
  - Import invalid JSON/model rejected; export → import round-trip identical.
  - `summary`, `query` (by `types`, `storey_id`, `building_id`, `type_id`, `name_contains`, `bbox`, `compact`, pagination), `inspect`.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-engine`

---

### T0.5 — `bimbo-intents`: Pure Intent Compiler, Batch `$refs`, Soft Diagnostics

- **Depends on:** `T0.3` (can run **in parallel** with `T0.4` and `T0.6`)
- **Files to create/edit (only under `crates/bimbo-intents/`):**
  - `src/lib.rs` — exports + `intent_json_schema() -> serde_json::Value`
  - `src/id_gen.rs`:
    - `pub trait IdGenerator { fn next_id(&mut self, prefix: &str) -> EntityId; }`
    - `UuidIdGenerator` (produces `"{prefix}:{uuid_v4_short_or_full}"`, e.g. `wall:{uuid}`).
    - `SequentialIdGenerator` (deterministic `"{prefix}:1"`, `"{prefix}:2"`, ... per prefix or global counter — great for tests!).
  - `src/normalize.rs`:
    - `normalize_polygon(poly: Polygon2) -> Polygon2`: strips duplicated closing vertex (`dist2(first, last) <= EPS`), reverses `outer` if `ring_signed_area < 0.0`, reverses each `hole` if `ring_signed_area > 0.0`.
    - `normalize_color(color: &str) -> String`: uppercase `#RRGGBB` if valid hex.
  - `src/intent.rs` — `#[serde(tag = "type", rename_all = "camelCase")] #[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)] pub enum Intent`:
    - Use a helper `double_option` for nullable patch fields on `Update*` intents (omitted = keep, `null` = clear, `value` = set; implement manual `JsonSchema` or derive-compatible `NullablePatch<T>` enum — **careful:** `schemars 0.8` handles `Option<Option<T>>` cleanly with `#[serde(default, deserialize_with = "deserialize_double_option")]`!).
    - Exact variants:
      1. `UpdateSite { name: Option<String>, world: Option<Option<WorldPlacement>>, boundary: Option<Option<Polygon2>> }`
      2. `CreateMaterial { id: Option<EntityId>, name: String, category: MaterialCategory, color: String, #[serde(default = "default_one")] opacity: f64, density_kg_m3: Option<f64> }`
      3. `UpdateMaterial { id: EntityId, name: Option<String>, category: Option<MaterialCategory>, color: Option<String>, opacity: Option<f64>, density_kg_m3: Option<Option<f64>> }`
      4. `CreateWallType { id: Option<EntityId>, name: String, layers: Vec<MaterialLayer> }`
      5. `UpdateWallType { id: EntityId, name: Option<String>, layers: Option<Vec<MaterialLayer>> }`
      6. `CreateSlabType { id: Option<EntityId>, name: String, layers: Vec<MaterialLayer> }`
      7. `UpdateSlabType { id: EntityId, name: Option<String>, layers: Option<Vec<MaterialLayer>> }`
      8. `CreateBuilding { id: Option<EntityId>, name: String, #[serde(default)] placement: Placement2 }` (implement `Default` for `Placement2` in `bimbo-schema` or default helper in `intents`: `[0,0,0], 0.0`!)
      9. `UpdateBuilding { id: EntityId, name: Option<String>, placement: Option<Placement2> }`
      10. `CreateGridAxis { id: Option<EntityId>, building_id: EntityId, name: String, start: Point2, end: Point2 }`
      11. `UpdateGridAxis { id: EntityId, name: Option<String>, start: Option<Point2>, end: Option<Point2> }`
      12. `CreateStorey { id: Option<EntityId>, building_id: EntityId, name: String, elevation: f64, height: f64 }`
      13. `UpdateStorey { id: EntityId, name: Option<String>, elevation: Option<f64>, height: Option<f64> }`
      14. `CreateWall { id: Option<EntityId>, storey_id: EntityId, type_id: EntityId, name: String, start: Point2, end: Point2, #[serde(default)] base_offset: f64, height: Option<f64>, #[serde(default = "default_alignment")] alignment: WallAlignment }` (if `height` is `None`, inherit `storey.height`!)
      15. `UpdateWall { id: EntityId, type_id: Option<EntityId>, name: Option<String>, start: Option<Point2>, end: Option<Point2>, base_offset: Option<f64>, height: Option<f64>, alignment: Option<WallAlignment> }`
      16. `CreateWallChain { storey_id: EntityId, type_id: EntityId, name_prefix: String, points: Vec<Point2>, #[serde(default)] closed: bool, #[serde(default)] base_offset: f64, height: Option<f64>, #[serde(default = "default_alignment")] alignment: WallAlignment }` (creates `points.len() - 1` walls, or `points.len()` if `closed`; requires `>= 2` pts when open, `>= 3` pts when closed; names `"{name_prefix} 1"`, `"{name_prefix} 2"`, ...; if `height` is `None`, inherits `storey.height`).
      17. `CreateOpening { id: Option<EntityId>, wall_id: EntityId, name: String, kind: OpeningKind, offset_along_axis: f64, #[serde(default)] sill_height: f64, width: f64, height: f64 }`
      18. `UpdateOpening { id: EntityId, name: Option<String>, kind: Option<OpeningKind>, offset_along_axis: Option<f64>, sill_height: Option<f64>, width: Option<f64>, height: Option<f64> }`
      19. `CreateSlab { id: Option<EntityId>, storey_id: EntityId, type_id: EntityId, name: String, kind: SlabKind, geometry: Polygon2, #[serde(default)] elevation_offset: f64 }`
      20. `UpdateSlab { id: EntityId, type_id: Option<EntityId>, name: Option<String>, kind: Option<SlabKind>, geometry: Option<Polygon2>, elevation_offset: Option<f64> }`
      21. `CreateSpace { id: Option<EntityId>, storey_id: EntityId, name: String, function: SpaceFunction, geometry: Polygon2, #[serde(default)] base_offset: f64, height: Option<f64> }` (if `height` is `None`, inherits `storey.height`!)
      22. `UpdateSpace { id: EntityId, name: Option<String>, function: Option<SpaceFunction>, geometry: Option<Polygon2>, base_offset: Option<f64>, height: Option<f64> }`
      23. `DeleteEntity { id: EntityId, #[serde(default = "default_true")] cascade: bool }` (cannot delete root `Site`; if `cascade == true`, deletes entire `subtree_ids`; if `cascade == false` and entity has children, returns `IntentError::HasChildren`; if deleting a `Material`/`WallType`/`SlabType` still referenced by remaining entities, returns `IntentError::EntityInUse`).
      24. `Batch { items: Vec<BatchItem> }` where `BatchItem { #[serde(rename = "as")] pub as_ref: Option<String>, pub intent: Box<Intent> }` (limit nesting depth to e.g. `8` and total expanded items to `10_000` to prevent runaway input).
  - `src/compiler.rs`:
    - `CompiledIntent { pub patch: PatchTransaction, pub created_ids: Vec<EntityId>, pub updated_ids: Vec<EntityId>, pub deleted_ids: Vec<EntityId>, pub ref_map: BTreeMap<String, EntityId>, pub diagnostics: Vec<Diagnostic>, pub summary: String }`
    - `IntentError` (`thiserror` + serializable error payload): `EntityNotFound`, `WrongEntityType`, `DuplicateEntityId`, `InvalidRefAlias`, `DuplicateRef`, `UnknownRef`, `CannotBindRef`, `CannotDeleteRoot`, `HasChildren`, `EntityInUse`, `InvalidInput`, `NoChanges`, `MaxBatchSizeExceeded`, `ValidationFailed(Vec<ValidationError>)`.
    - `pub fn compile_intent(model: &BimboModel, intent: &Intent, tx_id: impl Into<String>, id_gen: &mut dyn IdGenerator) -> Result<CompiledIntent, IntentError>`
    - Validates explicit `id: Some(...)` is not already present in working model and passes `validate_entity_id`.
    - Computes minimal `PatchTransaction` via `diff_models_as_patch(model, &working, tx_id)`. If `None`, returns `Err(IntentError::NoChanges)`.
    - Runs `validate_model(&working)` before returning.
    - Runs `check_model(&working)` and attaches `diagnostics` (advisory only!).
  - `src/diagnostics.rs`:
    - `DiagnosticSeverity` (`Info`, `Warning`, `Error`, `camelCase`)
    - `Diagnostic { pub severity: DiagnosticSeverity, pub code: String, pub entity_ids: Vec<EntityId>, pub message: String }`
    - `pub fn check_model(model: &BimboModel) -> Vec<Diagnostic>`:
      - `WALL_EXCEEDS_STOREY_HEIGHT` (`warning`): `wall.base_offset + wall.height > storey.height + EPS`
      - `WALL_BELOW_STOREY` (`info`): `wall.base_offset < -EPS`
      - `SPACE_EXCEEDS_STOREY_HEIGHT` (`warning`): `space.base_offset + space.height > storey.height + EPS`
      - `OPENING_NEAR_WALL_EDGE` (`info`): opening within `0.05` m of wall start or end (when not `0.0`)
      - `OVERLAPPING_SPACES` (`warning`): two spaces on the same storey have overlapping AABBs AND either a vertex strictly inside the other or intersecting edges
      - `UNUSED_MATERIAL` (`info`): `Material` referenced by zero `WallType`/`SlabType`
      - `UNUSED_WALL_TYPE` (`info`): `WallType` referenced by zero `Wall`
      - `UNUSED_SLAB_TYPE` (`info`): `SlabType` referenced by zero `Slab`
      - `EMPTY_STOREY` (`info`): `Storey` with zero children
    - Deterministic sort order on returned diagnostics.
- **Note on `Placement2::default()`:** If `T0.2` did not derive/impl `Default` for `Placement2`, define `fn default_placement2() -> Placement2` inside `bimbo-intents` so `T0.5` does not edit `bimbo-schema`.
- **Unit tests:**
  - Every single `Intent` variant happy path + key error cases.
  - `Batch` with `$ref` chain: `$mat -> $wt -> $bldg -> $st -> $w -> $open`, asserting exact `ref_map`, `created_ids`, and minimal single `PatchTransaction`.
  - `Batch` rejecting duplicate `$ref`, unknown `$ref`, invalid alias (missing `$`), binding `$ref` on `DeleteEntity` / `CreateWallChain` / `Batch`.
  - `UpdateSite` clearing `world: null` vs omitting `world` (preserved!).
  - `CreateWall` / `CreateSpace` inheriting `storey.height` when `height` omitted.
  - `CreateSlab` normalizing CW outer polygon and closed ring automatically.
  - `CreateWallChain` open vs closed (`4` points closed → `4` walls).
  - `DeleteEntity` cascade vs non-cascade vs `EntityInUse` vs root `Site`.
  - `check_model` triggering each diagnostic code cleanly.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-intents`

---

### T0.6 — `bimbo-render-plan`: 3D `RenderPlan` + 2D SVG Floorplan

- **Depends on:** `T0.3` (can run **in parallel** with `T0.4` and `T0.5`)
- **Files to create/edit (only under `crates/bimbo-render-plan/`):**
  - `src/lib.rs` — exports
  - `src/types.rs` (`Serialize, Deserialize`, `camelCase`):
    - `RenderPlanOptions { pub storey_ids: Option<Vec<EntityId>>, pub include_spaces: bool, pub include_openings: bool, pub include_grid: bool }` (`Default`: `None`, `false`, `true`, `true`)
    - `RenderMesh { pub entity_id: EntityId, pub entity_type: EntityType, pub name: String, pub building_id: Option<EntityId>, pub storey_id: Option<EntityId>, pub material_id: Option<EntityId>, pub color: String, pub opacity: f64, pub positions: Vec<[f64; 3]>, pub normals: Vec<[f64; 3]>, pub indices: Vec<u32>, pub aabb: Aabb3 }` (flat per-face normals, CCW outward winding!)
    - `RenderLine { pub entity_id: EntityId, pub entity_type: EntityType, pub label: String, pub building_id: Option<EntityId>, pub start: Point3, pub end: Point3, pub color: String }`
    - `RenderPlan { pub revision: u64, pub meshes: Vec<RenderMesh>, pub lines: Vec<RenderLine>, pub world_aabb: Option<Aabb3> }`
    - `SvgOptions { pub width_px: u32, pub height_px: u32, pub margin_m: f64, pub show_grid: bool, pub show_spaces: bool, pub show_labels: bool }` (`Default`: `1200, 900, 2.0, true, true, true`)
    - `RenderError` (`thiserror`: `StoreyNotFound(String)`, `TriangulationFailed(String)`).
  - `src/mesh.rs`:
    - `build_render_plan(model: &BimboModel, opts: &RenderPlanOptions) -> RenderPlan`:
      - Transforms every vertex from Storey local → Building local (`+ (0, 0, storey.elevation)`) → World (`Building.placement`: rotateZ + translate).
      - **Walls with opening cutouts (grid-slicing algorithm — NO boolean bugs!):**
        1. Collect unique sorted X stops along wall: `{0.0, len}` ∪ `{o.offset_along_axis, o.offset_along_axis + o.width}` clamped to `[0.0, len]`, deduped with `EPS`.
        2. Collect unique sorted Z stops along wall: `{0.0, wall.height}` ∪ `{o.sill_height, o.sill_height + o.height}` clamped to `[0.0, wall.height]`, deduped with `EPS`.
        3. For each cell `[x0, x1] × [z0, z1]` with width `> EPS` and height `> EPS`: test cell midpoint `((x0+x1)/2, (z0+z1)/2)` against all sibling `Opening` rects. If **not** covered by any opening, emit an oriented 3D box (6 quads = 12 triangles, 24 vertices with exact outward normals) across cross-axis `[y_min, y_max]`.
        4. Color/opacity: take primary material (`role == Structure`, fallback to first layer) from `WallType`.
      - **Openings (when `opts.include_openings`):**
        - Emit a thin box (thickness `min(0.06, wall_thickness * 0.4)` centered in the wall's cross-axis span) tagged with `opening.id` so viewers can select/hover doors & windows. Colors: window `#88CCEE` (`opacity: 0.35`), door `#A67C52` (`opacity: 0.65`); skip mesh for `OpeningKind::Void`.
      - **Slabs (with holes via `earcutr`):**
        - Extrude **downward** from `elevation_offset` (top) to `elevation_offset - slab_type.total_thickness()` (bottom).
        - Top cap (+Z normal), bottom cap (-Z normal, reversed triangle winding), outer vertical side walls (outward normals), hole vertical side walls (inward into hole = outward from solid).
        - Color/opacity: primary material (`Structure`, fallback to first layer) from `SlabType`.
      - **Spaces (when `opts.include_spaces`):**
        - Extrude **upward** from `base_offset` to `base_offset + height` via `earcutr`, `opacity: 0.22`, distinct pastel color per `SpaceFunction`.
      - **GridAxes (when `opts.include_grid`):**
        - Emit `RenderLine` at `z = 0.0` in Building frame (or minimum storey elevation if a storey exists), transformed to world.
      - Deterministic ordering (iterate entities in `BTreeMap` order).
  - `src/svg.rs`:
    - `render_storey_svg(model: &BimboModel, storey_id: &str, opts: &SvgOptions) -> Result<String, RenderError>`:
      - Verify `storey_id` is `Entity::Storey` (else `RenderError::StoreyNotFound`).
      - Compute 2D bounds across storey slabs, walls, spaces, and parent building grid axes (handle empty storey gracefully with default `[-5, 5] × [-5, 5]` box).
      - Map model `(x, y)` (Y-up) to SVG `(sx, sy)` (Y-down), uniform aspect ratio, padded by `margin_m`.
      - Escape XML characters in labels (`&`, `<`, `>`, `"`, `'`).
      - Render layers back-to-front: background (`#FFFFFF`), grid axes (dashed lines + circle bubble with axis name), slab polygons (light fill/stroke, SVG `fill-rule="evenodd"` for holes), spaces (soft tint + name + area `"18.4 m²"` at bbox/centroid), wall footprints (dark fill `#2C3038`), opening cuts along walls (white gap + blue double-line for `window`, amber arc/line for `door`, dashed gap for `void`), title bar (storey name, elevation, revision), simple scale bar in meters.
- **Unit tests:**
  - Wall without openings → 12 triangles, volume/AABB exact, unit outward normals, all indices `< positions.len()`.
  - Wall with 1 door + 1 window → exact cell count excluded, zero triangles inside opening interior, total solid volume equals `(len * h - door_area - window_area) * thickness` (check by signed tetrahedron volume sum!).
  - Slab with 1 rectangular hole → exact signed volume equals `(outer_area - hole_area) * thickness`, `aabb.max[2] == storey.elevation + elevation_offset`, `aabb.min[2] == aabb.max[2] - thickness`.
  - Rotated building transforms both vertices and normals accurately (normals remain unit length `|n| ≈ 1.0`).
  - `render_storey_svg` starts with `<svg`, ends with `</svg>`, escapes `<script>` in entity name, handles empty storey without NaN or panic.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-render-plan`

---

### T0.7 — `bimbo-server`: HTTP REST API + WebSocket Live Pub/Sub

- **Depends on:** `T0.4`, `T0.5`, `T0.6` (can run **in parallel** with `T0.8`)
- **Files to create/edit (only under `crates/bimbo-server/`):**
  - `src/lib.rs` — `ServerState`, `build_router(engine: Arc<BimEngine>) -> Router`, `serve(engine: Arc<BimEngine>, addr: SocketAddr) -> Result<(), ServerError>`.
  - `src/routes.rs` — HTTP handlers.
  - `src/ws.rs` — WebSocket handler + per-document `broadcast::Sender<String>` hub.
  - `src/dto.rs` — request/response structs (`Serialize, Deserialize`, `camelCase`).
- **Axum 0.8 reminder:** Path parameters use `/{doc_id}` syntax, **NOT** `/:doc_id`.
- **Exact HTTP endpoints (JSON unless noted):**
  - `GET /health` → `200 { "ok": true, "format": "bimbo", "version": "0.1.0" }`
  - `GET /api/v1/schema` → `200 { "model": ..., "entity": ..., "patch": ..., "intent": ... }`
  - `GET /api/v1/docs` → `200 Vec<DocumentSummary>`
  - `POST /api/v1/docs` body `{ "id"?: string, "name": string }` → `201 DocumentSummary`
  - `DELETE /api/v1/docs/{doc_id}` → `204`
  - `GET /api/v1/docs/{doc_id}` → `200 BimboModel` (full snapshot)
  - `POST /api/v1/docs/import` body `{ "id"?: string, "model": BimboModel }` → `201 DocumentSummary`
  - `GET /api/v1/docs/{doc_id}/summary` → `200 DocumentSummaryView`
  - `POST /api/v1/docs/{doc_id}/query` body `EntityQuery` → `200 QueryResult`
  - `GET /api/v1/docs/{doc_id}/entities/{entity_id}` query `?parent=true&children=true&type=true&instances=false` → `200 InspectResult` (or `404`)
  - `GET /api/v1/docs/{doc_id}/check` → `200 { "revision": u64, "diagnostics": Vec<Diagnostic> }`
  - `GET /api/v1/docs/{doc_id}/log` query `?since=0&limit=50` → `200 Vec<RevisionRecord>`
  - `POST /api/v1/docs/{doc_id}/plan` body `{ "intent": Intent }` → `200 CompiledIntent` (dry-run, no mutation, no broadcast; `422` on `IntentError`)
  - `POST /api/v1/docs/{doc_id}/commit/intent` body `{ "requestId": string, "baseRevision": u64, "actor"?: string, "intent": Intent }` → compiles intent against current snapshot (checking `baseRevision == snapshot.revision` first → `409 Conflict` if stale!), commits patch with `intent_json = Some(...)`, broadcasts WS `changeSet` on `Committed`, returns `200 { "commit": CommitResult, "compiled": { "createdIds", "updatedIds", "deletedIds", "refMap", "diagnostics", "summary" } }`. (`409` on `Conflict`, `422` on `Rejected` / `IntentError`).
  - `POST /api/v1/docs/{doc_id}/commit/patch` body `{ "requestId": string, "actor"?: string, "transaction": PatchTransaction }` → commits raw patch, broadcasts WS `changeSet` on `Committed`, returns `200 CommitResult` (`409` on `Conflict`, `422` on `Rejected`).
  - `POST /api/v1/docs/{doc_id}/undo` body `{ "requestId": string, "baseRevision": u64, "actor"?: string }` → commits undo, broadcasts WS `changeSet`, returns `200 CommitResult` (`409`/`422`).
  - `POST /api/v1/docs/{doc_id}/redo` body `{ "requestId": string, "baseRevision": u64, "actor"?: string }` → commits redo, broadcasts WS `changeSet`, returns `200 CommitResult` (`409`/`422`).
  - `GET /api/v1/docs/{doc_id}/render-plan` query `?storeyIds=a,b&spaces=false&openings=true&grid=true` → `200 RenderPlan`
  - `GET /api/v1/docs/{doc_id}/storeys/{storey_id}/svg` query `?width=1200&height=900&grid=true&spaces=true&labels=true` → `200 image/svg+xml`
  - `GET /ws` → WebSocket upgrade.
- **Exact WebSocket JSON protocol (`/ws`):**
  - Client → Server:
    - `{ "type": "subscribe", "docId": "..." }` → Server checks doc exists; sends `{ "type": "snapshot", "docId": "...", "model": BimboModel }` (or `{ "type": "error", "code": "NOT_FOUND", "message": "..." }`).
    - `{ "type": "unsubscribe", "docId": "..." }` → Server stops forwarding events for `docId`.
    - `{ "type": "ping" }` → Server replies `{ "type": "pong" }`.
  - Server → Client (on every committed patch/intent/undo/redo to subscribed `docId`):
    - `{ "type": "changeSet", "docId": "...", "changeSet": ChangeSet }`
  - Handle slow consumer `RecvError::Lagged` cleanly (send `{ "type": "resyncRequired", "docId": "...", "currentRevision": u64 }` instead of crashing).
- **Important race check on `commit/intent`:** If two requests call `commit/intent` concurrently at the same `baseRevision`, one wins and the other gets `Conflict` cleanly via `engine.commit_patch`'s atomic CAS check. Never hold a lock across `.await`. Use `tokio::task::spawn_blocking` only if needed or ensure locks are brief synchronous critical sections.
- **CORS:** Allow any localhost origin (`CorsLayer::permissive()`) so future local viewers connect effortlessly.
- **Tests:** Bind `127.0.0.1:0` in `tokio::test`; verify CRUD, `plan` does not bump revision, `commit/intent` returns `200` and pushes `changeSet` to a connected WebSocket subscriber (`tokio-tungstenite`), stale `baseRevision` returns `409`, `undo`/`redo` push `changeSet`, `render-plan` and `svg` return valid payloads.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-server`

---

### T0.8 — `bimbo-mcp`: Stdio JSON-RPC 2.0 MCP Server (Local SQLite & `--server` HTTP)

- **Depends on:** `T0.4`, `T0.5`, `T0.6` (and follows the exact HTTP contract specified in `T0.7`; can run **in parallel** with `T0.7`)
- **Files to create/edit (only under `crates/bimbo-mcp/`):**
  - `src/lib.rs` — `run_stdio(backend: Box<dyn McpBackend>) -> Result<(), McpError>`, `handle_message(backend: &dyn McpBackend, line: &str) -> Option<String>` (pure testable entrypoint!).
  - `src/backend.rs`:
    - `pub trait McpBackend: Send` covering the 13 operations below.
    - `LocalBackend::new(engine: Arc<BimEngine>)` — calls `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan` directly.
    - `HttpBackend::new(base_url: String)` — calls the `T0.7` HTTP endpoints via `ureq` (so commits go through `bimbo serve` and live viewers immediately receive WS broadcasts!). Properly parses `409` / `422` JSON bodies from `ureq::Error::Status(_, resp)` instead of dropping error details!
  - `src/tools.rs` — tool definitions (`name`, `description`, `inputSchema` generated or exact valid JSON Schema Draft 7) and dispatcher.
- **Transport framing:** Standard official MCP stdio transport: **newline-delimited JSON-RPC 2.0** (one compact JSON object per `\n` on `stdin` and `stdout`, flush `stdout` after every write). **Zero logs on `stdout`** — use `tracing` only (configured to `stderr` by `bimbo-cli`).
- **JSON-RPC methods:**
  - `initialize` → `{ "protocolVersion": "2024-11-05", "capabilities": { "tools": {} }, "serverInfo": { "name": "bimbo", "version": "0.1.0" } }`
  - `notifications/initialized`, `notifications/cancelled` → no response (`None`)
  - `ping` → `{}`
  - `tools/list` → `{ "tools": [...] }`
  - `tools/call` → `{ "content": [{ "type": "text", "text": "<json or svg>" }], "isError": bool }`
  - Unknown method with `id` → JSON-RPC error `-32601` (`Method not found`).
  - Malformed JSON → JSON-RPC error `-32700` (`Parse error`, `id: null`).
- **Exact MCP tools (13 total):**
  1. `doc_list` (`{}`)
  2. `doc_create` (`{ name, id? }`)
  3. `doc_summary` (`{ docId }`)
  4. `query_entities` (`{ docId, types?, parentId?, storeyId?, buildingId?, typeId?, nameContains?, bbox?, offset?, limit?, compact? }`)
  5. `inspect_entity` (`{ docId, entityId, includeParent?, includeChildren?, includeType?, includeInstances? }`)
  6. `schema_get` (`{ target?: "model" | "entity" | "patch" | "intent" }`, default `"intent"`)
  7. `plan_intent` (`{ docId, intent }`) — dry-run only
  8. `commit_intent` (`{ docId, baseRevision, intent, requestId?, actor? }`) — auto-generates UUID `requestId` if omitted, default `actor = "mcp-agent"`
  9. `commit_patch` (`{ docId, transaction, requestId?, actor? }`)
  10. `undo` (`{ docId, baseRevision, requestId?, actor? }`)
  11. `redo` (`{ docId, baseRevision, requestId?, actor? }`)
  12. `check_model` (`{ docId }`)
  13. `render_storey_svg` (`{ docId, storeyId, widthPx?, heightPx?, showGrid?, showSpaces?, showLabels? }`) — returns raw SVG string as text content.
- **Note:** On domain errors (conflict, rejected validation, unknown doc), return `tools/call` success with `"isError": true` and structured JSON text containing `{ code, message, errors / currentRevision }` so LLM agents can read and self-correct cleanly.
- **Unit tests:**
  - `initialize`, `notifications/initialized` returns `None`, `ping`, `tools/list` returns all 13 tools with valid `inputSchema`.
  - Full `LocalBackend` flow via `handle_message`: `doc_create` → `plan_intent` → `commit_intent` (batch with `$refs`) → `doc_summary` → `query_entities` → `inspect_entity` → `check_model` → `render_storey_svg` → `undo` → `redo`.
  - Invalid intent returns `isError: true` with structured errors.
  - Malformed JSON returns `-32700`; unknown method returns `-32601`.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p bimbo-mcp`

---

### T0.9 — `bimbo-cli`: Standalone `bimbo` Binary

- **Depends on:** `T0.7`, `T0.8`
- **Files to create/edit (only under `crates/bimbo-cli/src/`):**
  - `src/main.rs` — `clap` derive CLI, tracing configured to **`std::io::stderr`** (`RUST_LOG`, default `info` for `serve`, `warn` for other commands).
- **Global flags:**
  - `--db <PATH>` (default `./bimbo.db`, env `BIMBO_DB`)
  - `--pretty` (pretty-print JSON output)
- **Subcommands:**
  - `bimbo init --name <NAME> [--id <ID>]` — create new document in `--db`.
  - `bimbo list` — list documents.
  - `bimbo info <DOC_ID>` — print `DocumentSummaryView` JSON.
  - `bimbo schema [--target model|entity|patch|intent|all]` — print JSON Schema (does NOT touch/create DB!).
  - `bimbo export <DOC_ID> [--out <FILE>]` — export canonical `.bim.json` (`stdout` if `--out` omitted).
  - `bimbo import <FILE> [--id <ID>]` — validate & import `.bim.json` (`-` reads `stdin`).
  - `bimbo query <DOC_ID> [--types Wall,Slab] [--storey <ID>] [--compact] [--limit <N>]`
  - `bimbo inspect <DOC_ID> <ENTITY_ID> [--children] [--parent] [--type] [--instances]`
  - `bimbo plan <DOC_ID> --file <INTENT.json>` (`-` for `stdin`) — dry-run `compile_intent`.
  - `bimbo commit <DOC_ID> --base-rev <N> --file <INTENT.json> [--request-id <ID>] [--actor <NAME>]`
  - `bimbo commit-patch <DOC_ID> --file <PATCH.json> [--request-id <ID>] [--actor <NAME>]`
  - `bimbo undo <DOC_ID> --base-rev <N> [--request-id <ID>] [--actor <NAME>]`
  - `bimbo redo <DOC_ID> --base-rev <N> [--request-id <ID>] [--actor <NAME>]`
  - `bimbo log <DOC_ID> [--since <N>] [--limit <N>]`
  - `bimbo check <DOC_ID>` — print soft diagnostics JSON.
  - `bimbo svg <DOC_ID> <STOREY_ID> [--out <FILE>] [--width 1200] [--height 900]`
  - `bimbo render-plan <DOC_ID> [--out <FILE>] [--spaces]`
  - `bimbo serve [--host 127.0.0.1] [--port 7331]` — start HTTP + WS server with graceful Ctrl-C shutdown.
  - `bimbo mcp [--server <URL>]` — start stdio MCP server (if `--server` provided, uses `HttpBackend`; otherwise `LocalBackend` on `--db`).
- **Exit codes:** `0` on success / `Committed`; `2` on `Conflict`; `3` on `Rejected` / validation failure; `1` on runtime/I/O error. Always write clean JSON response to `stdout` for command outputs (and errors to `stderr`).
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo build --bin bimbo`

---

### T0.10 — End-to-End Integration Suite (2-Storey House Scenario)

- **Depends on:** `T0.9`
- **Files to create (only under `crates/bimbo-cli/tests/` and `examples/`):**
  - `examples/two-storey-house.intent.json` — clean, realistic batch intent creating a 2-storey house (`Site` update with boundary, 3 `Material`s, 2 `WallType`s [multi-layer exterior + interior], 2 `SlabType`s [floor + roof], `Building`, 6 `GridAxis` lines `A–C` / `1–3`, 2 `Storey`s, exterior + interior `Wall`s, front `Door` + multiple `Window`s, `Floor` slabs + `Roof` slab, 4 `Space`s using `$refs`!).
  - `crates/bimbo-cli/tests/e2e.rs` — tests exercising:
    1. CLI binary (`env!("CARGO_BIN_EXE_bimbo")`): `schema`, `init`, `plan`, `commit` of `examples/two-storey-house.intent.json`, `info`, `query --compact`, `inspect`, `check`, `export` → `import` round-trip, `svg` output checks, `render-plan` mesh sanity (all coords/normals finite, valid triangle indices, opening cutouts present).
    2. Idempotency replay via CLI (`--request-id fixed-1` twice → same revision; different intent with `fixed-1` → exit code `3`).
    3. CAS conflict via CLI (stale `--base-rev` → exit code `2`).
    4. `undo` + `redo` via CLI (monotonic revisions, restored entity counts).
    5. Live flow: start `bimbo-server` on `127.0.0.1:0`, subscribe via WebSocket, spawn `bimbo mcp --server http://127.0.0.1:<port>`, send NDJSON `initialize` + `tools/call` (`doc_create`, `commit_intent`, `undo`), verify WebSocket subscriber receives both `changeSet` pushes in real time, and verify `bimbo mcp` produced **zero** non-JSON bytes on `stdout`!
    6. Direct SQLite MCP mode (`bimbo mcp --db <tmp>`): `initialize` → `tools/list` (13 tools) → `doc_create` → `commit_intent` → `render_storey_svg` → clean EOF exit.
- **Verify:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`

---

## Architect Validation Checklist (Run After Epoch 0)

When all tasks `T0.1`–`T0.10` report done, the architect verifies:

1. **Clean build & hygiene:**
   - `cargo fmt --check` passes.
   - `cargo clippy --workspace --all-targets -- -D warnings` passes.
   - `cargo test --workspace` passes with zero ignored failures.
   - `grep` confirms no `.unwrap()` / `.expect()` in non-test library code, no `println!` in libraries, and `serde_json/preserve_order` is absent from `Cargo.lock`/`Cargo.toml`.
2. **Dependency boundaries:**
   - `cargo tree -p bimbo-schema` has no SQLite/tokio/axum/uuid.
   - `cargo tree -p bimbo-intents` and `cargo tree -p bimbo-render-plan` do **not** depend on `bimbo-engine`, `rusqlite`, `axum`, or `tokio`.
3. **Contract fidelity vs `docs/SPEC.md`:**
   - Exact `"format": "bimbo"`, `"version": "0.1.0"`, `camelCase` fields, `PascalCase` `Entity` tag.
   - Slab extrudes **downward** from `elevationOffset`.
   - Opening volume actually removed from wall mesh (`signed volume` test).
   - Hard validation collects all errors; soft diagnostics never block commit.
   - `undo` / `redo` are strictly append-only (`revision` always increases).
   - `BTreeMap` deterministic serialization on export.
4. **Live agent workflow:**
   - `bimbo mcp --server ...` writes strictly NDJSON to `stdout` and triggers live WebSocket `changeSet` push in `bimbo serve`.
   - `examples/two-storey-house.intent.json` compiles, commits, checks cleanly, and produces readable SVGs for both storeys.
