# Epoch 2 — Tier 1: Full Architecture, Structure, Curves & Sections (`v0.2.0`)

**Goal:** Upgrade `bimbo` from `v0.1.0` (11 AR entities) to **`v0.2.0` (25 entities)** across all 4 layers: unify `WallType`/`SlabType` into `AssemblyType`, introduce `Curve2` (`Line` + `Arc`), `Curve3`, `Region2`, `Profile2`, `VerticalSpan` (`Fixed | ToStorey`), `EntityMeta`, `Section`, `Zone`, full AR (`Roof`, `CurtainWall`, `Stair`, `Ramp`, `Railing`, `Shaft`, planar `Opening`), and core KR (`Column`, `Member`, `Footing`), with deterministic `v0.1.0 → v0.2.0` migration.

**Can run independently of Epoch 1 (Thin 3D Viewer).**

**Canonical spec:** [../SPEC.md](../SPEC.md) (`T0` + `T1` items) and [../../AGENTS.md](../../AGENTS.md).

**Entity delta:** `11 - 2 (WallType, SlabType) + 1 (AssemblyType) + 15 new = 25 entities`.
- Unified: `WallType` + `SlabType` → `AssemblyType`.
- 15 new entities: `Section`, `Zone`, `ProfileType`, `OpeningType`, `CurtainWallType`, `StairType`, `Roof`, `CurtainWall`, `Stair`, `Ramp`, `Railing`, `Shaft`, `Column`, `Member`, `Footing`.

---

## Execution DAG & Waves

```text
Wave 0:  [T2.1 bimbo-schema: geometry (Curve2/Curve3/Region2/Profile2/VerticalSpan), enums, EntityMeta, 25 entities, migrate v0.1->v0.2]
                     │
Wave 1:  [T2.2 bimbo-schema: ModelIndex (Section frame, spans_bound_to, shaft/host indexes) + hard validate_model]
            ┌────────┼────────┐
Wave 2:  [T2.3]   [T2.4]   [T2.5]     <-- 3 parallel workers
         engine   intents  render-plan
            └────┬───┴───┬────┘
Wave 3:       [T2.6]  [T2.7]          <-- 2 parallel workers
              server   mcp
                 └───┬───┘
Wave 4:         [T2.8 cli + multi-section e2e tests + migrated fixture]
```

| Task | Crate / Scope | Depends on | Wave | Size | Recommended Owner | Status |
|---|---|---|---|---|---|---|
| `T2.1` | `bimbo-schema` types, geometry, `migrate` | Epoch 0 | Wave 0 | L | **Architect (key)** | **done** |
| `T2.2` | `bimbo-schema` `ModelIndex` + `validate_model` | `T2.1` | Wave 1 | L | **Architect (key)** | **done** |
| `T2.3` | `bimbo-engine` migration hook, `rstar` AABB query, filters | `T2.2` | Wave 2 | M | Architect / Subagent | **done** |
| `T2.4` | `bimbo-intents` CRUD + smart intents + T1 diagnostics | `T2.2` | Wave 2 | L | Subagent | **done** |
| `T2.5` | `bimbo-render-plan` 3D meshes + shafts + wall joins + SVG | `T2.2` | Wave 2 | L | Subagent | **done** |
| `T2.6` | `bimbo-server` routes/DTO sync for `v0.2.0` | `T2.3`–`T2.5` | Wave 3 | S | Subagent | **done** |
| `T2.7` | `bimbo-mcp` tools/schema sync for `v0.2.0` | `T2.3`–`T2.5` | Wave 3 | S | Subagent | **done** |
| `T2.8` | `bimbo-cli` + multi-section/arc/KR E2E + migration test | `T2.6`, `T2.7` | Wave 4 | M | Subagent + Architect audit | **done** |

### Subagent Prompt Template

> Implement task **`T2.X`** in `/Users/phabramich/dev/bimbo-core` following `AGENTS.md`, `docs/SPEC.md`, and `docs/epochs/02-ar-kr-core.md`. Touch only files inside your assigned crate. Preserve `[workspace.lints]` (zero `unsafe`, `unwrap`, `expect`, `panic` outside `#[cfg(test)]`). Finish with `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test -p <crate>`.

---

## Optional Workspace Dependencies to Add (Wave 2 only — NOT `bimbo-schema`!)

- `i_overlay` (or `cavalier_contours` if exact arc-boolean offsets are needed) — in `bimbo-render-plan` for `Shaft` subtraction and slab/roof planar `Opening` cutouts.
- `rstar` — in `bimbo-engine` for fast 3D bbox queries (optional in `T2.3` if linear AABB scan is replaced now).
- **`bimbo-schema` dependency list stays strictly unchanged:** `serde`, `serde_json`, `schemars`, `thiserror`.

---

## Task Specifications

### T2.1 — `bimbo-schema`: Geometry Primitives, Enums, 25 Entities & `v0.1 → v0.2` Migration

- Bump `BIMBO_VERSION = "0.2.0"`.
- **`geometry.rs`:**
  - `Curve2` (`Line { start, end }`, `Arc { start, end, bulge }`) with helpers: `length()`, `point_at_distance(s)`, `tangent_at_distance(s)`, `arc_center_radius()`, `sample_polyline(max_chord_err)` (deterministic subdivision), `aabb2()`.
  - `CurveLoop2` (`outer: Vec<Curve2>`, `holes: Vec<Vec<Curve2>>`).
  - `Region2` (`Polygon(Polygon2)`, `Curved(CurveLoop2)`).
  - `Curve3` (`Line { start, end }`, `Arc { start, mid, end }`) with `length()`, `sample_polyline(max_chord_err)`, `aabb3()`.
  - `Profile2` (all 9 variants from `SPEC.md §3.3`) with `outer_polygon(arc_segments)` / `section_area()` / `aabb2()`.
  - `VerticalSpan` (`Fixed { height }`, `ToStorey { top_storey_id, top_offset }`).
  - `compose_placement2(parent, child)` for `Building * Section` frames.
- **`enums.rs`:** add T1 enums (`AssemblyUsage`, `ProfileUsage`, `BuildingKind`, `StoreyKind`, `WallSide`, `JoinPolicy`, `OpeningOperation`, `ZoneKind`, `StairConstruction`, `MemberRole`, `SectionJustify`, `FootingKind`, `ClassificationSystem`) and expand `EntityType`, `MaterialCategory`, `LayerRole`, `OpeningKind`, `SlabKind`, `SpaceFunction`.
- **`entities.rs`:**
  - Add `EntityMeta` (`mark`, `classification`, `external_ref`; keep `phase` out or reserved until `T4`), flattened onto every entity with `#[serde(flatten, default)]`.
  - Replace `WallTypeEntity` + `SlabTypeEntity` with `AssemblyTypeEntity`.
  - Update `Site`, `Building`, `Storey`, `GridAxis`, `Space`, `Material`, `Wall`, `Opening` (`OpeningPlacement::Wall | Planar`), `Slab` (add `slope`, `structural`).
  - Add `Section`, `Zone`, `ProfileType`, `OpeningType`, `CurtainWallType`, `StairType`, `Roof`, `CurtainWall`, `Stair`, `Ramp`, `Railing`, `Shaft`, `Column`, `Member`, `Footing`.
  - Update `Entity` methods (`id`, `entity_type`, `name`, `parent`, `type_id`, `meta`).
- **`migrate.rs`:** implement `migrate_v01_to_v02(value: serde_json::Value) -> Result<BimboModel, MigrationError>` per `SPEC.md §11` (preserving all existing IDs, validating the migrated result via `validate_model`).
- **Tests:** round-trip serde JSON for all 25 entities, `Curve2::Arc` semicircle length (`π * r`), `bulge = ±1` sign check, `Profile2` area checks, `v0.1.0 → v0.2.0` migration test on two-storey house snapshot.

### T2.2 — `bimbo-schema`: `ModelIndex` & Hard `validate_model`

- **`index.rs`:**
  - `world_placement_of_storey(storey_id) -> Option<Placement2>` resolving both `Building -> Storey` and `Building -> Section -> Storey`.
  - `building_of(entity_id) -> Option<&str>` and `section_of(entity_id) -> Option<&str>`.
  - `resolve_vertical_span(base_storey_id, base_offset, &span) -> Option<f64>`.
  - Reverse indexes:
    - `spans_bound_to(top_storey_id)` (all `Wall`/`Column`/`CurtainWall`/`Stair` with `ToStorey` referencing this storey).
    - `openings_of(host_id)` (`Wall | Slab | Roof`).
    - `shafts_intersecting_storey(storey_id)`.
    - `zones_of_space(space_id)`.
    - `railings_hosted_on(host_id)`.
    - `instances_of_type_id(type_id)` updated for all typed entities (`AssemblyType`, `ProfileType`, `OpeningType`, `CurtainWallType`, `StairType`).
  - `world_aabb(entity_id)` for all 25 entities.
- **`validate.rs`:**
  - Complete parent allowlist for all 25 entities (`Section -> Building`, `Storey/GridAxis/Zone/Shaft -> Building | Section`, `Opening -> Wall | Slab | Roof`).
  - Validate `Curve2` (bulge bounds, chord length), `CurveLoop2` (continuity within `EPS`, CCW outer, CW holes, no self-intersection including `Line-Arc` and `Arc-Arc` pairs), `Curve3` (non-collinear arc), `Profile2` (positive wall/flange invariants).
  - Validate `VerticalSpan` (`SPAN_CROSS_BUILDING`, `SPAN_SELF_STOREY`, `NON_POSITIVE_RESOLVED_HEIGHT`).
  - Validate `AssemblyType.usage` & `ProfileType.usage` compatibility (`INVALID_ASSEMBLY_USAGE`, `INVALID_PROFILE_USAGE`).
  - Validate `Opening`: `Wall` host ↔ `OpeningPlacement::Wall` (arc-length + resolved wall height + sibling non-overlap); `Slab | Roof` host ↔ `OpeningPlacement::Planar` (inside host region + sibling non-overlap); if `type_id` set, `kind` matches `OpeningType.kind`.
  - Validate `Roof`, `CurtainWall`, `Stair`, `Ramp`, `Railing`, `Shaft` (`SHAFT_INVERTED_RANGE`), `Column`, `Member` (`INVALID_SETBACK`), `Footing`, `Zone` (`DUPLICATE_REF_IN_LIST`, `ZONE_CROSS_BUILDING`), `EntityMeta.mark` & `classification`.
  - **Every error collected in a single pass** (no early bailout on first invalid entity).
- **Tests:** dedicated negative tests for every new `ValidationErrorCode` (`>= 25` new tests), plus `Section` rotation & elevation propagation tests.

### T2.3 — `bimbo-engine`: Migration Import, Query Filters & Spatial Index

- Add `section_id: Option<EntityId>`, `zone_id: Option<EntityId>`, `mark: Option<String>`, `structural_only: Option<bool>` filters to `QueryFilter`.
- Update `import_json` with optional `auto_migrate: bool` (when `"version": "0.1.0"`, runs `migrate_v01_to_v02`).
- Update `summary()` to report counts across all 25 `EntityType` variants plus `sections` / `zones`.
- Add `dependent_ids` helper (using `ModelIndex::spans_bound_to` and `shafts_intersecting_storey`) so WS `changeSet` / projection callers know which entities need re-tessellation when a `Storey` or `Shaft` changes.
- *(Optional performance upgrade)* Build `rstar::RTree` over entity `Aabb3` inside cached snapshot metadata for `O(log N)` bbox queries.

### T2.4 — `bimbo-intents`: CRUD, Smart Authoring Intents & Soft Diagnostics

- Update existing v0.1 intents for `AssemblyType`, `Curve2` (keep ergonomic straight-wall fields or `Curve2` input), `VerticalSpan`, `Region2`, `EntityMeta`, `OpeningPlacement`.
- Add CRUD intents (`create*`, `update*`, `delete*` with cascade support) for all 15 new entities.
- Add **smart intents**:
  - `resizeStorey { storeyId, newElevation?, newHeight?, mode: "strict" | "cascadeAbove" }`
  - `createWallAlongGrid { storeyId, gridId, typeId, startT, endT, span, alignment }`
  - `createColumnAtGrid { storeyId, gridAId, gridBId, typeId, span, rotationZ? }` (computes line/arc intersection!)
  - `detectSpacesFromWalls { storeyId, defaultFunction, height? }` (2D half-edge minimal cycle detection from `roomBounding` walls)
  - `createRoomWithWalls { storeyId, polygon, wallTypeId, span, spaceName, spaceFunction }`
  - `cutOpeningInSlab { slabId, geometry, kind, typeId? }`
- Add polygon/curve-loop normalization (`normalize_region2`: strip duplicate closing points, enforce CCW outer / CW holes).
- Add `$ref` resolution for every new ID field (`sectionId`, `topStoreyId`, `spaceIds`, `typeId`, `mullionProfileId`, `hostId`, `baseStoreyId`, etc.).
- Add T1 soft diagnostics (`STAIR_BLONDEL_OUT_OF_RANGE`, `STAIR_RISER_EXCEEDS_TYPE`, `STAIR_TREAD_BELOW_TYPE`, `RAMP_EXCEEDS_MAX_SLOPE`, `COLUMN_WALL_CLASH`, `BEAM_OPENING_CLASH`).

### T2.5 — `bimbo-render-plan`: 3D Meshes, Arcs, Shafts, Wall Joins & 2D SVG

- **Arcs & regions:** deterministic chord-error tessellation (`default = 0.01 m` configurable in `RenderOptions`).
- **Wall:** curved wall slicing along arc-length for `Opening`s; `VerticalSpan` resolved height; `slantRad` top offset; **optional wall-to-wall endpoint join cleanup** (mitre/butt for `joinPolicy == Auto` when two co-planar/angled walls meet within `thickness`).
- **Slab & Roof:** subtract both child `Opening(Planar)` and intersecting `Shaft` polygons using `i_overlay`; single-slope plane evaluation for `Slab.slope`; multi-slope straight-skeleton or facet extrusion for `Roof`.
- **CurtainWall:** procedural U/V mullions, transoms, and panels respecting `overrides`.
- **Stair & Ramp:** stepped riser/tread + waist slab solids (straight and curved flights) + landing slabs; sloped ramp runs.
- **Railing:** polyline/arc sweep along `Path` or derived from hosted `Stair`/`Ramp`/`Slab`.
- **Column, Member, Footing:** sweep `Profile2` (using rotation-minimizing frame for 3D `Curve3::Arc` members), apply `rollRad`, `justify`, `startSetback`/`endSetback`, `topDelta`.
- **2D SVG floorplan:** draw curved walls, door swing arcs (`flipFacing`/`flipHand`), stair up-arrow & cut line, columns (filled section hatch), shafts (crossed `X`), curved grids, `Zone` tints/labels, `mark` tags.
- **Volume/winding sanity tests** on curved wall, sloped slab, slab with shaft cutout, I-beam `Member`, pad/strip `Footing`, and straight `Stair`.

### T2.6 & T2.7 — `bimbo-server` & `bimbo-mcp` (parallel)

- Expose `import_json` `?migrate=true` flag, new `QueryFilter` query params (`sectionId`, `zoneId`, `mark`, `structuralOnly`), `EntityType` expansion, and updated JSON Schema endpoints.
- Keep `stdout` in `bimbo-mcp` strictly NDJSON JSON-RPC 2.0.
- Include `invalidatedIds` (from `spans_bound_to` / `shafts_intersecting_storey`) in WS `changeSet` payload.

### T2.8 — `bimbo-cli` & E2E Tests

- Update `examples/two-storey-house.intent.json` (plus keep a `v0.1.0` snapshot fixture `examples/legacy-v01.bimbo.json` to test migration!).
- Add `examples/multi-section-building.intent.json`: 2 `Section`s (one rotated 30°), curved `Wall` with `Door`/`Window` (`OpeningType`), `ToStorey` walls + `resizeStorey(cascadeAbove)` check, `CurtainWall`, pitched `Roof`, `Stair` + `Railing`, `Shaft` cutting 3 slabs, `Column`s at grid intersections, steel I-beam `Member`, `Footing`s, `Zone` (apartment).
- Add CLI `bimbo migrate <in.json> <out.json>`.
- Verify `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo tree --depth 1 -p bimbo-schema`.

---

## Architect Validation Checklist (before marking Epoch 2 done)

- [ ] `bimbo-schema` still has **only** `serde`, `serde_json`, `schemars`, `thiserror`.
- [ ] `migrate_v01_to_v02` upgrades Epoch 0 fixtures with zero data loss and passes `validate_model`.
- [ ] Moving a `Storey.elevation` leaves `Fixed` walls unchanged, stretches `ToStorey` walls, and rejects the commit if an `Opening` overflows a shortened `ToStorey` wall.
- [ ] `Shaft` cuts all intersected `Slab` meshes in `RenderPlan` without mutating `Slab.geometry`.
- [ ] Curved `Wall` (`Arc`) with `Opening` matches expected analytical volume within `< 1%` tessellation tolerance.
- [ ] Zero `unwrap`/`expect`/`panic`/`unsafe` in non-test code.
