# `bimbo` Format Specification — Full Canonical Contract (38 Entities)

This document is the single canonical source of truth for the `bimbo` BIM format (`format: "bimbo"`), its geometry primitives, all **38 entity types**, transaction/engine semantics, validation invariants, and vertical rollout tiers (`v0.1.0` → `v0.5.0` / `v1.0`).

> **Implementation status note:**
> The workspace implements **all 5 tiers (`T0`–`T4`, `v0.5.0` — all 38 canonical entities)** end-to-end across `bimbo-schema`, `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan`, `bimbo-server`, `bimbo-mcp`, and `bimbo-cli`.
> - **`T0`** (`v0.1.0`, Epoch 0) — **done** (`11` entities).
> - **`T1`** (`v0.2.0`, Epoch 2) — **done** (`25` entities total).
> - **`T2`** (`v0.3.0`, Epoch 3) — **done** (`27` entities total).
> - **`T3`** (`v0.4.0`, Epoch 4) — **done** (`30` entities total).
> - **`T4`** (`v0.5.0`, Epoch 5) — **done** (`38` entities total).
>
> See **§11** for the exact `v0.1.0 → v0.2.0` migration rules.

---

## 0. Architectural Decisions (Frozen)

| # | Topic | Decision | Rationale |
|---|---|---|---|
| **ADR-1** | Layered assembly types | **Single `AssemblyType`** with `usage: AssemblyUsage` (`wall \| slab \| roof \| ceiling \| covering \| terrain`), unifying v0.1 `WallType` + `SlabType`. | All layered assemblies share identical layer math, thickness, thermal R-value, fire and acoustic specs. `validate_model` enforces `usage` compatibility. |
| **ADR-2** | Vertical span binding | **`VerticalSpan = Fixed { height } \| ToStorey { topStoreyId, topOffset }`** without storing a cached `height` on `ToStorey`. | Single source of truth; moving a `Storey` updates 1 row instead of 300 walls while `Fixed` walls (e.g. parapets) stay unchanged. `ModelIndex::spans_bound_to` tracks dependents for validation and incremental `RenderPlan`. |
| **ADR-3** | Spaces / rooms | Explicit canonical **`Region2`** (`Polygon2` / curved loop) in schema; optional `detectSpacesFromWalls` intent in Layer 3. | Works at LOD 100 before walls exist, validates deterministically in O(n), and avoids fragile 2D gap-sensitive flood-fill as primary state. |
| **ADR-4** | Openings, doors & windows | Single **`Opening`** entity (hosted by `Wall`, `Slab`, or `Roof`) with 3-step chain `Opening → OpeningType → FamilyType`. | 1 LLM call per door/window; scales cleanly from LOD 200 void to LOD 400 `.glb` door family. Multi-unit rough openings use `Opening(void)` + `FamilyInstance`s (or adjacent touching `Opening`s). |
| **ADR-5** | MEP topology | **Explicit 3D graph:** `MepSystem` → `MepNode` + `MepSegment`, linked to equipment via `portRef`. | Guarantees network connectivity, flow/slope/load traversal, and automatic fitting generation without coordinate-drift breaks. `routeMepPolyline` hides verbosity from callers. |
| **ADR-6** | Repeating units / typical floors | **Flat `Group`** (`memberIds` + optional `templateKey`) + explicit replication intent `syncGroupFromTemplate`. | Keeps every entity ID flat and directly editable; avoids compound `(groupInstId, memberId)` complexity across queries, hit-testing, MEP ports, and WS diffs. |
| **ADR-7** | Custom / extension attributes | **No untyped `properties` bags.** Core engineering data uses typed struct fields plus `EntityMeta` (`mark`, `classification[]`, `externalRef`). | Prevents LLM key hallucinations and preserves strict Rust + JSON Schema guarantees. If arbitrary key-value metadata is ever required later, add `BTreeMap<String, ScalarValue>` (`bool \| i64 \| f64 \| String`), never raw nested JSON or `IfcRel*`. |
| **ADR-8** | Curves, NURBS & BRep | Pure-Rust **`bimbo-schema`** with extensible tagged enums (`Curve2`, `Curve3`, `Region2`, `ShapeAsset`). `Line` + `Arc` in T1; `CubicBezier`, `Nurbs`, `BrepRef` (`step`/`brep` by `sha256`) reserved without C++ deps. | Any future NURBS/BRep engine (`curvo`, `monstertruck`, `vcad-kernel`, `manifold-rust`, or optional `opencascade-rs`) plugs in as a separate tessellation crate (`bimbo-brep`) emitting the same `RenderPlan`. |
| **ADR-9** | Wall / member joins | **Clean axes & contours in schema.** Mitre/butt cleanup and `LayerRole::Structure` priority run exclusively in `bimbo-render-plan` and quantity queries; controlled by `joinPolicy: Auto \| None`. | Preserves parametric editing; moving a wall never leaves baked miter artifacts in the database. |

**Explicitly excluded from `bimbo-schema`:**
- 2D drafting, views, sheets, viewports, title blocks, line weights, hatch patterns, dimensions, tags, annotations, PDF/DWG underlays, cameras, print sets → separate companion layer (`bimbo-docs`, outside core model truth).
- Derived quantities (areas, volumes, TEP, clash lists, pressure drops, panel totals) → pure computed queries.
- Rendered triangle buffers, BVH/R-tree caches, joined wall solids → disposable projections.
- Binary blobs (`.glb`, `.step`, `.brep`, textures, point clouds) → external content-addressed asset store keyed by lowercase `sha256`.

---

## 1. Conventions & Coordinate System

- **Format identifier:** `"bimbo"`
- **Format versions:** `"0.1.0"` (T0, current), `"0.2.0"` (T1), `"0.3.0"` (T2), `"0.4.0"` (T3), `"0.5.0"` (T4), `"1.0.0"` (stabilized full contract). Breaking changes bump minor while in `0.x`.
- **Coordinate system:** Right-handed **Z-up** Cartesian (`+X` East, `+Y` North, `+Z` Up).
- **Units:**
  - Linear dimensions: **meters** (`f64`).
  - Angles: **radians** (`f64`, positive = CCW viewed from `+Z`).
  - Density: **kg/m³** (`f64`).
  - Thermal conductivity λ: **W/(m·K)** (`f64`); U-value: **W/(m²·K)** (`f64`).
  - Acoustic rating $R_w$: **dB** (`f64`).
  - Temperature: **°C** (`f64`); pressure: **Pa** (`f64`); volumetric flow: **m³/s** (`f64`).
  - Electrical: voltage **V**, current **A**, apparent power **VA**, power factor **`0.0..=1.0`**.
- **Numeric tolerances:**
  - `EPS = 1e-6` (meters / radians / dimensionless).
  - `MIN_SEGMENT_LEN = 1e-4` m (0.1 mm).
  - `MIN_POLYGON_AREA = 1e-6` m².
  - `MAX_ARC_BULGE = 100.0` (excludes degenerate nearly-full circles; `|bulge| > EPS`).
  - Every `f64` in a model **must be finite** (`!is_nan() && !is_infinite()`).
- **JSON casing:**
  - Struct fields: `camelCase`.
  - `Entity` enum: internally tagged `#[serde(tag = "type")]` with `PascalCase` names (`"Site"`, `"Wall"`, ...).
  - Value enums: `camelCase` (`"center"`, `"door"`, `"hvacSupply"`, `"singleSwing"`).
  - Tagged geometry/placement enums: `#[serde(tag = "kind", rename_all = "camelCase")]` (except where noted in §3).
  - `PatchOp` enum: `#[serde(tag = "op", rename_all = "camelCase")]`.
  - `Intent` enum: `#[serde(tag = "type", rename_all = "camelCase")]`.
  - Deterministic serialization: `BTreeMap` everywhere; never `HashMap`; never `serde_json/preserve_order`.
- **Colors:** Hex string matching `^#[0-9A-Fa-f]{6}$` (canonical uppercase `#RRGGBB` emitted by intents; validator accepts both cases).
- **Entity IDs (`EntityId`):**
  - Non-empty ASCII string, length `1..=128`, allowed characters `[A-Za-z0-9:_-]`.
  - **Must NOT start with `$`** (`$` is reserved for temporary batch references in `bimbo-intents`).
- **SHA-256 digests (`Sha256Hex`):** 64 lowercase hex characters `^[0-9a-f]{64}$`.
- **Names:** Non-empty after trimming, length `1..=256` UTF-8 chars (no control characters except ordinary ASCII space `0x20`).

### Standard ID Prefixes (all 38 entities)

| Cluster | Entity → Prefix |
|---|---|
| Spatial & Datums (7) | `Site` `site:`, `Building` `bldg:`, `Section` `sect:`, `Storey` `storey:`, `GridAxis` `grid:`, `Space` `space:`, `Zone` `zone:` |
| Catalog / Types (7) | `Material` `mat:`, `AssemblyType` `asm:` *(v0.1: `wtype:`, `stype:`)*, `ProfileType` `prof:`, `OpeningType` `otype:`, `CurtainWallType` `cwtype:`, `StairType` `sttype:`, `FamilyType` `fam:` |
| Architecture (10) | `Wall` `wall:`, `Opening` `open:`, `Slab` `slab:`, `Roof` `roof:`, `CurtainWall` `cw:`, `Stair` `stair:`, `Ramp` `ramp:`, `Railing` `rail:`, `Shaft` `shaft:`, `Covering` `cov:` |
| Structure (4) | `Column` `col:`, `Member` `mem:`, `Footing` `foot:`, `Reinforcement` `rebar:` |
| MEP Graph (3) | `MepSystem` `sys:`, `MepNode` `mnode:`, `MepSegment` `mseg:` |
| Instances & Groups (2) | `FamilyInstance` `inst:`, `Group` `grp:` |
| Site & Massing (3) | `Terrain` `terr:`, `SiteElement` `selem:`, `Mass` `mass:` |
| Lifecycle & Federation (2) | `Phase` `phase:`, `ModelLink` `link:` |

---

## 2. Document Envelope & Three Relationship Rules

```json
{
  "format": "bimbo",
  "version": "0.1.0",
  "revision": 0,
  "roots": ["site:main"],
  "entities": {
    "site:main": {
      "id": "site:main",
      "type": "Site",
      "name": "My Site",
      "parent": null,
      "world": null,
      "boundary": null
    }
  }
}
```

**Hard document invariants:**
- `format == "bimbo"` and `version` equals the crate's supported `BIMBO_VERSION`.
- `roots.len() == 1`.
- `entities[roots[0]]` exists and is `Entity::Site` with `parent: None`.
- Every map key `k` equals `entities[k].id()`.
- Every entity stores `Arc<Entity>` in memory (`BTreeMap<EntityId, Arc<Entity>>`) for zero-copy structural sharing on patches.

**Three allowed relationship kinds (no `IfcRel*` join entities ever):**
1. **`parent: Option<EntityId>`** — strict ownership tree; `(child.type, parent.type)` must be in the allowlist (§4.1); walking `parent` reaches `roots[0]` without cycles.
2. **`typeId: EntityId`** (or `Option<EntityId>`) — instance → catalog entity under `Site`.
3. **Explicit typed references** — named ID fields pointing to a fixed target type set (e.g. `materialId`, `topStoreyId`, `spaceIds`, `startNodeId`, `endNodeId`, `portRef.instanceId`).

---

## 3. Geometry Primitives & Shared Value Types

### 3.1 Scalar / Vector / Transform Primitives

| Type | Tier | Rust shape | JSON shape | Hard rules |
|---|---|---|---|---|
| `Point2` | `T0` | `[f64; 2]` | `[x, y]` | Finite |
| `Point3` | `T0` | `[f64; 3]` | `[x, y, z]` | Finite |
| `Quat` | `T2` | `[f64; 4]` (`[x, y, z, w]`) | `[x, y, z, w]` | Finite; unit length `\|‖q‖ - 1.0\| <= 1e-4` |
| `Placement2` | `T0` | `{ position: Point3, rotation_z: f64 }` | `{ "position": [x,y,z], "rotationZ": 0.0 }` | All finite |
| `Placement3` | `T2` | `{ position: Point3, rotation: Quat }` | `{ "position": [x,y,z], "rotation": [0,0,0,1] }` | All finite, unit quaternion |
| `WorldPlacement` | `T0` | `{ latitude, longitude, elevation, true_north_rad }` | `camelCase` | `lat ∈ [-90, 90]`, `lon ∈ [-180, 180]`, all finite |
| `Aabb2` / `Aabb3` | `T0` | `{ min, max }` | `{ "min": [...], "max": [...] }` | Derived only (never stored except `MeshRef`/`BrepRef` bounds where `min <= max`) |

### 3.2 Curves & Regions (`Curve2`, `Curve3`, `Polygon2`, `Region2`)

- **`Polygon2`** (`T0`): `{ outer: Vec<Point2>, holes: Vec<Vec<Point2>> }` (`holes` omitted if empty).
  - Open rings (`dist(first, last) > EPS`), no consecutive duplicates (`dist > EPS`), `ring.len() >= 3`.
  - `outer` simple & **CCW** (`signed_area > MIN_POLYGON_AREA`).
  - Each `hole` simple & **CW** (`signed_area < -MIN_POLYGON_AREA`), strictly inside `outer` (no boundary crossing).
  - Holes mutually disjoint (non-overlapping, non-crossing).
  - No 180° zero-area spikes.

- **`Curve2`** (`T1`, internally tagged `#[serde(tag = "kind", rename_all = "camelCase")]`):
  - `Line { start: Point2, end: Point2 }` — `dist(start, end) > MIN_SEGMENT_LEN`.
  - `Arc { start: Point2, end: Point2, bulge: f64 }` — `dist(start, end) > MIN_SEGMENT_LEN`, `EPS < |bulge| <= MAX_ARC_BULGE`. **Bulge convention (DXF / `cavalier_contours`):** `bulge = tan(sweep_angle / 4.0)`; positive = CCW (`+1.0` = CCW semicircle), negative = CW (`-1.0` = CW semicircle).
  - *Reserved for `v0.6+` / BRep epoch:*
    - `CubicBezier { p0: Point2, p1: Point2, p2: Point2, p3: Point2 }`
    - `Nurbs { degree: u8, control_points: Vec<Point2>, weights: Vec<f64>, knots: Vec<f64> }` (`1 <= degree <= 7`, `weights.len() == control_points.len()`, all `weights > 0`, non-decreasing `knots` of length `control_points.len() + degree + 1`).

- **`CurveLoop2`** (`T1`): `{ outer: Vec<Curve2>, holes: Vec<Vec<Curve2>> }`.
  - Each loop has `>= 2` curves (or `>= 2` arcs forming a full circle; if all `Line`, `>= 3`).
  - End of curve `i` matches start of curve `(i + 1) % n` within `EPS`.
  - Simple closed boundary, CCW outer, CW holes, no self-intersection (checked analytically for `Line`/`Arc` pairs).

- **`Region2`** (`T1`, internally tagged `#[serde(tag = "kind", rename_all = "camelCase")]`):
  - `Polygon(Polygon2)` — compact default for 95% of slabs, rooms, shafts, masses.
  - `Curved(CurveLoop2)` — exact arc / (future) spline boundaries.

- **`Curve3`** (`T1`, internally tagged `#[serde(tag = "kind", rename_all = "camelCase")]`):
  - `Line { start: Point3, end: Point3 }` — `dist3(start, end) > MIN_SEGMENT_LEN`.
  - `Arc { start: Point3, mid: Point3, end: Point3 }` — 3 distinct non-collinear points (`triangle_area > EPS`).
  - *Reserved for `v0.6+`:* `CubicBezier3`, `Nurbs3`.

### 3.3 Cross-Section Profiles (`Profile2`, `T1`)

Internally tagged `#[serde(tag = "kind", rename_all = "camelCase")]`. Origin `(0, 0)` is the section centroid / reference axis in local cross-section XY:

| Variant | Fields (meters) | Hard rules |
|---|---|---|
| `Rect` | `width`, `height` | both `> 0` |
| `Circle` | `radius` | `> 0` |
| `HollowRect` | `width`, `height`, `wall_thickness` | `width > 0`, `height > 0`, `0 < 2 * wall_thickness < min(width, height)` |
| `Pipe` | `outer_diameter`, `wall_thickness` | `outer_diameter > 0`, `0 < 2 * wall_thickness < outer_diameter` |
| `IShape` | `width`, `height`, `web_thickness`, `flange_thickness`, `fillet_radius: Option<f64>` | positive, `web_thickness < width`, `2 * flange_thickness < height` |
| `CShape` | `width`, `height`, `web_thickness`, `flange_thickness` | positive, `web_thickness < width`, `2 * flange_thickness < height` |
| `LShape` | `width`, `height`, `thickness` | positive, `thickness < min(width, height)` |
| `TShape` | `width`, `height`, `web_thickness`, `flange_thickness` | positive, `web_thickness < width`, `flange_thickness < height` |
| `Custom` | `region: Region2` | valid `Region2` |

### 3.4 Vertical Span (`VerticalSpan`, `T1`)

```rust
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum VerticalSpan {
    Fixed { height: f64 },
    ToStorey { top_storey_id: EntityId, top_offset: f64 },
}
```

- `Fixed`: `height > 0.0`.
- `ToStorey`: `top_storey_id` must reference an existing `Entity::Storey` in the **same `Building`** with `top_storey_id != base_storey_id`.
- Effective resolved height:
  - `Fixed { height }` → `height`
  - `ToStorey { top_storey_id, top_offset }` → `(world_z(top_storey) + top_offset) - (world_z(base_storey) + base_offset)`.
- Hard invariant: `resolved_height > EPS`.

### 3.5 Terrain Surface (`HeightField`, `T4`)

```rust
pub struct HeightField {
    pub boundary: Region2,
    pub points: Vec<Point3>,           // interior/boundary elevation samples (in Site frame)
    pub breaklines: Vec<[Point3; 2]>,  // constrained edges (curbs, retaining walls, ridges)
}
```
- All coordinates finite; breakline segment length `> MIN_SEGMENT_LEN`; triangulation is derived in `bimbo-render-plan` (constrained Delaunay).

### 3.6 Family & Freeform Assets (`ShapeAsset`, `T2`)

Internally tagged `#[serde(tag = "kind", rename_all = "camelCase")]`:
- `Primitives { items: Vec<SolidPrim> }` — `!items.is_empty()`. Simple local-frame solids so agents can author custom families with zero external files:
  - `Box { min: Point3, max: Point3, material_id: Option<EntityId> }` (`min < max` on all axes)
  - `Cylinder { base: Point3, radius: f64, height: f64, axis: Point3, material_id: Option<EntityId> }`
  - `Sphere { center: Point3, radius: f64, material_id: Option<EntityId> }`
  - `Extrude { region: Region2, z_min: f64, z_max: f64, material_id: Option<EntityId> }` (`z_max > z_min`)
- `MeshRef { sha256: String, format: MeshFormat, bbox_min: Point3, bbox_max: Point3 }` (`MeshFormat = glb`, valid `Sha256Hex`, `bbox_min <= bbox_max`).
- `BrepRef { sha256: String, format: BrepFormat, bbox_min: Point3, bbox_max: Point3 }` *(reserved `v0.6+`, `BrepFormat = step | brep` — tessellated by optional `bimbo-brep` crate, never parsed inside `bimbo-schema`)*.

### 3.7 Host Placement (`HostPlacement`, `T2`)

Internally tagged `#[serde(tag = "mode", rename_all = "camelCase")]`:
- `Free { placement: Placement3 }` — in parent (`Storey` or `Site`) frame.
- `WallFace { wall_id: EntityId, offset_along_curve: f64, elevation_from_base: f64, side: WallSide, rotation_in_plane: f64 }` (`side = left | right | center`).
- `Surface { host_id: EntityId, xy: Point2, z_offset: f64, rotation_z: f64 }` (`host_id` → `Slab | Roof | Terrain | Covering`).
- `Inline { segment_id: EntityId, param_t: f64, roll_rad: f64 }` (`segment_id` → `MepSegment`, `0.0 < param_t < 1.0`). *(Enabled once `T3` adds `MepSegment`.)*

### 3.8 MEP Connector Definition (`ConnectorDef`, `T2`)

```rust
pub struct ConnectorDef {
    pub id: String,              // unique within FamilyType, [A-Za-z0-9_-]{1..=64}
    pub position: Point3,        // FamilyType local frame
    pub direction: Point3,       // unit vector pointing outward from family
    pub domain: MepDomain,
    pub flow: FlowDirection,     // in | out | bidirectional
    pub profile: Profile2,
    pub rated_specs: Option<ConnectorSpecs>,
}
```
`ConnectorSpecs`:
- `Fluid { design_flow_m3s: Option<f64>, nominal_pressure_pa: Option<f64> }`
- `Electrical { voltage_v: f64, phases: u8, poles: u8, load_va: f64, power_factor: f64 }` (`phases ∈ {1, 3}`, `poles ∈ 1..=4`, `0.0 < power_factor <= 1.0`)
- `Signal { protocol: Option<String> }`

### 3.9 Curve / BRep Capability Matrix

| Entity | Primitive | `Line` / `Polygon` | `Arc` | `Bezier` / `NURBS` (reserved) | `MeshRef` / `BrepRef` (reserved) |
|---|---|:---:|:---:|:---:|:---:|
| `GridAxis` | `Curve2` | T0 | T1 | — | — |
| `Wall`, `CurtainWall` | `Curve2` | T0/T1 | T1 | future | — |
| `Slab`, `Space`, `Shaft`, `SiteElement`, `Covering` | `Region2` | T0/T1/T4 | T1 | future | — |
| `Roof` | `Region2` + slopes \| `ShapeAsset` | T1 | T1 | future | T2+ |
| `Stair`, `Ramp` | `Curve2` + `Region2` | T1 | T1 | optional | — |
| `Railing` | `Vec<Curve3>` | T1 | T1 | future | — |
| `Column` | `Profile2` + axis | T1 | profile | optional | — |
| `Member` | `Profile2` + `Curve3` | T1 | T1 | future | — |
| `MepSegment` | `Profile2` + `Curve3` | T3 | T3 | future | — |
| `Reinforcement` | `Vec<Curve3>` | T4 | T4 | — | — |
| `Profile2` | parametric \| `Region2` | T1 | T1 | future | — |
| `Mass` | loft \| `ShapeAsset` | T4 | T4 | future | T4 |
| `FamilyType` | `ShapeAsset` | T2 | T2 | future | T2+ |
| `Terrain` | `HeightField` \| `MeshRef` | T4 | boundary | optional | T4 |

### 3.10 Common Optional Metadata (`EntityMeta`, `T1`)

Flattened (`#[serde(flatten)]`, all fields `default` + `skip_serializing_if` empty/None so compact v0.1-style JSON remains clean):

```rust
pub struct EntityMeta {
    pub mark: Option<String>,                     // schedule mark, e.g. "W-01", "D-03", "K-12" (1..=64 chars)
    pub phase: Option<PhaseSpan>,                 // T4: { created_phase_id, demolished_phase_id }
    pub classification: Vec<ClassificationRef>,   // { system: ClassificationSystem, code: String }
    pub external_ref: Option<ExternalRef>,        // { ifc_guid?, source_system?, source_id? }
}
```
- `ClassificationSystem = ksi | uniclass | omniclass | masterformat | ifc | custom`.
- `PhaseSpan` (`T4`): `{ created_phase_id: EntityId, demolished_phase_id: Option<EntityId> }` — if `demolished` is set, `demolished.order > created.order`.

### 3.11 Shared Value Enums

```text
MaterialCategory     = concrete | brick | timber | steel | glass | gypsum | insulation | finish
                     | earth | plastic | copper | aluminum | stone | membrane | other
LayerRole            = structure | insulation | finish | membrane | airGap | vaporBarrier | cladding | other
AssemblyUsage        = wall | slab | roof | ceiling | covering | terrain
ProfileUsage         = structural | mullion | railing | pipe | duct | cableTray | conduit | other
BuildingKind         = residential | commercial | industrial | mixed | parking | public | utility | other
StoreyKind           = basement | ground | typical | technical | mezzanine | attic | roof | other
WallAlignment        = center | left | right
WallSide             = left | right | center
JoinPolicy           = auto | none
OpeningKind          = door | window | gate | skylight | void
OpeningOperation     = singleSwing | doubleSwing | sliding | pocket | folding | tiltTurn
                     | casement | awning | fixed | revolving | overhead | other
SlabKind             = floor | ceiling | roof | foundation | balcony | landing
SpaceFunction        = living | kitchen | bedroom | bathroom | corridor | lobby | office | retail
                     | technical | stairwell | elevator | parking | storage | balcony | terrace | other
ZoneKind             = apartment | commercialUnit | commonArea | fireCompartment | hvacZone
                     | section | acoustic | security | tenancy | other
StairConstruction    = monolithic | precast | steelStringer | timber | cantilever | other
CoveringKind         = cladding | flooring | ceiling | screed | insulation | roofing | baseboard | plaster | other
MemberRole           = beam | girder | joist | brace | strut | purlin | trussChord | trussWeb | lintel | tie
SectionJustify       = top | center | bottom
FootingKind          = pad | strip | pile | pileCap
MepDomain            = hvacSupply | hvacExhaust | hvacReturn | hvacOutside
                     | coldWater | hotWater | sewage | stormDrain | heating | cooling | gas
                     | fireSuppression | power | lighting | data | fireAlarm | lowVoltage | earthing
MepNodeKind          = junction | elbow | tee | cross | reducer | cap | transition | riserAnchor | freeEnd | port
MepSegmentKind       = pipe | duct | cableTray | conduit | cable | wire | busbar
FlowDirection        = in | out | bidirectional
ComponentCategory    = furniture | casework | sanitary | drain | hvacTerminal | hvacEquipment
                     | plumbingEquipment | pipeFitting | ductFitting | valve | damper | meter
                     | electricalPanel | outlet | switch | lighting | sensor | actuator
                     | sprinkler | telecomRack | structuralConnection | doorAssembly | windowAssembly
                     | prefabModule | vegetation | siteFurniture | generic
HostingMode          = free | floor | wallFace | ceiling | surface | opening | inline
GroupKind            = typicalApartment | typicalFloor | prefabModule | truss | core | assembly | generic
SiteElementKind      = road | sidewalk | parking | plaza | landscape | water
                     | parcel | setback | fence | retainingWall | utilityZone
MassOperation        = solid | plus | minus
MassUsage            = residential | commercial | parking | social | technical | mixed | other
PhaseKind            = existing | demolition | newConstruction | stage
Discipline           = ar | kr | mep | site | master | other
```

---

## 4. Entities (All 38)

### 4.1 Complete Hierarchy & Parent Allowlist

```text
Site (1, root, parent = null)
├── Material (8)
├── AssemblyType (9)          [v0.1: WallType + SlabType]
├── ProfileType (10)
├── OpeningType (11)
├── CurtainWallType (12)
├── StairType (13)
├── FamilyType (14)
├── Phase (37)
├── ModelLink (38)            [also allowed under Building]
├── Terrain (34)
├── SiteElement (35)
├── Mass (36)                 [also allowed under Building | Section | Storey]
├── FamilyInstance (32)       [also allowed under Storey]
├── Group (33)                [also allowed under Building | Section | Storey]
├── MepSystem (29)            [also allowed under Building | Section]
│   ├── MepNode (30)
│   └── MepSegment (31)
└── Building (2)
    ├── GridAxis (5)          [also allowed under Section]
    ├── Zone (7)              [also allowed under Section]
    ├── Shaft (23)            [also allowed under Section]
    ├── Section (3)           [optional multi-section / entrance block]
    │   ├── GridAxis (5)
    │   ├── Zone (7)
    │   ├── Shaft (23)
    │   ├── MepSystem (29)
    │   ├── Group (33)
    │   ├── Mass (36)
    │   └── Storey (4)        [same children as Building -> Storey]
    └── Storey (4)
        ├── Space (6)
        ├── Mass (36)
        ├── Group (33)
        ├── Wall (15)
        │   ├── Opening (16)
        │   └── Reinforcement (28)
        ├── CurtainWall (19)
        ├── Slab (17)
        │   ├── Opening (16)
        │   └── Reinforcement (28)
        ├── Roof (18)
        │   └── Opening (16)
        ├── Stair (20)
        ├── Ramp (21)
        ├── Railing (22)
        ├── Covering (24)
        ├── Column (25)
        │   └── Reinforcement (28)
        ├── Member (26)
        │   └── Reinforcement (28)
        ├── Footing (27)
        │   └── Reinforcement (28)
        └── FamilyInstance (32)
```

Every entity carries base fields: `id: EntityId`, `name: String`, `parent: Option<EntityId>`, plus flattened optional `meta: EntityMeta` (introduced in `T1`).

---

### 4.2 Cluster 1 — Spatial Structure & Datums (`7`)

1. **`Site`** `[T0]` (`parent: None`)
   - `world: Option<WorldPlacement>`
   - `boundary: Option<Region2>` *(v0.1: `Option<Polygon2>`)*
   - Frame: world origin `(0, 0, 0)`.

2. **`Building`** `[T0]` (`parent: Site`)
   - `placement: Placement2`
   - `kind: BuildingKind` *(T1, default `other`)*
   - Frame: translated by `placement.position`, rotated around `+Z` by `placement.rotationZ`.

3. **`Section`** `[T1]` (`parent: Building`)
   - `placement: Placement2` (relative to `Building` frame; supports rotated wings, independent entrance blocks / подъезды, expansion joints / дефшвы)
   - `sectionCode: Option<String>` (e.g. `"С-1"`, `"Block A"`)
   - Frame: `Building * Section.placement`. Optional — simple buildings parent `Storey` directly to `Building`.

4. **`Storey`** `[T0]` (`parent: Building | Section`)
   - `elevation: f64` (finite; negative allowed for basements; relative to parent `Building` or `Section`)
   - `height: f64` (`> 0.0`, nominal floor-to-floor height)
   - `kind: StoreyKind` *(T1, default `typical`)*
   - Frame: parent frame translated by `(0, 0, elevation)`.

5. **`GridAxis`** `[T0]` (`parent: Building | Section`)
   - `curve: Curve2` *(v0.1: `start: Point2, end: Point2`)* — `Line` or `Arc` only (future NURBS forbidden on grids).
   - Frame: parent XY.

6. **`Space`** `[T0]` (`parent: Storey`)
   - `function: SpaceFunction`
   - `number: Option<String>` *(T1, e.g. `"101"`)*
   - `geometry: Region2` *(v0.1: `Polygon2`)*
   - `baseOffset: f64` (finite, typically `0.0`)
   - `height: f64` (`> 0.0`)
   - `unheated: bool` *(T1, default `false`)*
   - Vertical span: `[baseOffset, baseOffset + height]` in Storey frame.

7. **`Zone`** `[T1]` (`parent: Building | Section`)
   - `kind: ZoneKind`
   - `spaceIds: Vec<EntityId>` (non-empty, deduplicated; each must reference `Entity::Space` within the same `Building`)
   - `unitCode: Option<String>` (e.g. `"Apt-12"`, `"PO-1"`)
   - `color: Option<String>` (valid `#RRGGBB`)

---

### 4.3 Cluster 2 — Catalog & Definitions (`7`)

8. **`Material`** `[T0]` (`parent: Site`)
   - `category: MaterialCategory`
   - `color: String` (`^#[0-9A-Fa-f]{6}$`)
   - `opacity: f64` (`0.0..=1.0`)
   - `densityKgM3: Option<f64>` (`> 0.0`)
   - `thermalConductivityWMK: Option<f64>` *(T1, `> 0.0`)*
   - `fireClass: Option<String>` *(T1, e.g. `"НГ"`, `"A1"`, `"КМ0"`)*
   - `strengthGrade: Option<String>` *(T1, e.g. `"B25"`, `"C255"`, `"A500C"`)*

9. **`AssemblyType`** `[T1 — replaces v0.1 WallType & SlabType]` (`parent: Site`)
   - `usage: AssemblyUsage` (`wall | slab | roof | ceiling | covering | terrain`)
   - `layers: Vec<MaterialLayer>` (`!layers.is_empty()`, each `thickness > 0.0`, `materialId -> Material`)
   - `fireRating: Option<String>` (e.g. `"REI-90"`, `"EI-45"`)
   - `acousticRwDb: Option<f64>` (`> 0.0`)
   - Derived: `total_thickness() = sum(layer.thickness)` (`> 0.0`), `thermal_resistance_r()` when all layers carry `λ`.

10. **`ProfileType`** `[T1]` (`parent: Site`)
    - `usage: ProfileUsage`
    - `profile: Profile2`
    - `materialId: EntityId` (`-> Material`)
    - `roughnessM: Option<f64>` (`>= 0.0`, hydraulic/aero calculation)
    - `insulationMaterialId: Option<EntityId>` (`-> Material`)

11. **`OpeningType`** `[T1]` (`parent: Site`)
    - `kind: OpeningKind`
    - `defaultWidth: f64` (`> 0.0`)
    - `defaultHeight: f64` (`> 0.0`)
    - `defaultSill: f64` (`>= 0.0`)
    - `operation: OpeningOperation`
    - `frameMaterialId: Option<EntityId>` (`-> Material`)
    - `panelMaterialId: Option<EntityId>` (`-> Material`)
    - `familyTypeId: Option<EntityId>` *(T2, `-> FamilyType` with `doorAssembly | windowAssembly | generic`)*
    - `fireRating: Option<String>`
    - `uValueWM2K: Option<f64>` (`> 0.0`)
    - `acousticRwDb: Option<f64>` (`> 0.0`)

12. **`CurtainWallType`** `[T1]` (`parent: Site`)
    - `uGrid: GridLayoutRule` (`FixedDistance { spacing }` \| `FixedCount { count }` \| `MaxSpacing { max }`)
    - `vGrid: GridLayoutRule`
    - `mullionProfileId: EntityId` (`-> ProfileType`, `usage == mullion`)
    - `transomProfileId: EntityId` (`-> ProfileType`, `usage == mullion`)
    - `panelAssemblyId: EntityId` (`-> AssemblyType`, `usage == wall | covering`)

13. **`StairType`** `[T1]` (`parent: Site`)
    - `construction: StairConstruction`
    - `minTread: f64` (`> 0.0`, typical `0.28`)
    - `maxRiser: f64` (`> 0.0`, typical `0.18`)
    - `waistThickness: f64` (`> 0.0`, structural slab/stringer thickness)
    - `materialId: EntityId` (`-> Material`)
    - `defaultRailingProfileId: Option<EntityId>` (`-> ProfileType`, `usage == railing`)

14. **`FamilyType`** `[T2]` (`parent: Site`)
    - `category: ComponentCategory`
    - `hosting: HostingMode`
    - `shape: ShapeAsset` (`Primitives` \| `MeshRef` \| future `BrepRef`)
    - `connectors: Vec<ConnectorDef>` (unique `id`s inside type)
    - `allowScaleOverride: bool` (default `false`)
    - `ifcClassHint: Option<String>` (e.g. `"IfcSanitaryTerminal.TOILETPAN"`)

---

### 4.4 Cluster 3 — Architecture / АР (`10`)

15. **`Wall`** `[T0]` (`parent: Storey`)
    - `typeId: EntityId` (`-> AssemblyType(wall)`) *(v0.1: `WallType`)*
    - `curve: Curve2` *(v0.1: `start: Point2, end: Point2`)*
    - `baseOffset: f64` (finite)
    - `span: VerticalSpan` *(v0.1: `height: f64`)*
    - `alignment: WallAlignment` (`center | left | right`)
    - `structural: bool` *(T1, default `false`)*
    - `roomBounding: bool` *(T1, default `true`)*
    - `joinPolicy: JoinPolicy` *(T1, default `auto`)*
    - `slantRad: f64` *(T1, default `0.0`, `|slantRad| < π/4`)*
    - Layer order: from right side (`y_min`) to left side (`y_max`) along curve tangent `u`.

16. **`Opening`** `[T0]` (`parent: Wall | Slab | Roof`) *(v0.1: `Wall` only)*
    - `kind: OpeningKind`
    - `typeId: Option<EntityId>` *(T1, `-> OpeningType`; if set, `kind` must match `OpeningType.kind`)*
    - `placement: OpeningPlacement`:
      - `Wall { offsetAlongAxis: f64, sillHeight: f64, width: f64, height: f64 }` (required when `parent` is `Wall`; `offsetAlongAxis` measured as arc-length from `Wall.curve` start; `offset + width <= curve_len + EPS`; `sill + height <= resolved_wall_height + EPS`; sibling rectangles on the same wall may touch within `EPS` but must not strictly overlap).
      - `Planar { geometry: Region2 }` *(T1, required when `parent` is `Slab` or `Roof`; strictly inside host `geometry` boundary; sibling planar openings must not overlap).*
    - `flipFacing: bool` *(T1, default `false` — swing/facing side)*
    - `flipHand: bool` *(T1, default `false` — hinge left/right)*

17. **`Slab`** `[T0]` (`parent: Storey`)
    - `typeId: EntityId` (`-> AssemblyType(slab | ceiling | roof)`) *(v0.1: `SlabType`)*
    - `kind: SlabKind`
    - `geometry: Region2` *(v0.1: `Polygon2`)*
    - `elevationOffset: f64` (finite; **TOP surface Z** in Storey frame)
    - `slope: Option<SlabSlope>` *(T1: `{ origin: Point2, direction: Point2, grade: f64 }`, unit direction, `|grade| <= 2.0`)*
    - `structural: bool` *(T1, default `true` for `floor | foundation`, `false` for `ceiling`)*
    - **Extrusion convention:** extrudes **DOWNWARD** from `elevationOffset` (or sloped top plane) by `assembly.total_thickness()`. Layers ordered top → bottom.

18. **`Roof`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> AssemblyType(roof)`)
    - `elevationOffset: f64` (eave reference Z in Storey frame; thickness extrudes perpendicular/downward)
    - `form: RoofForm`:
      - `Footprint { geometry: Region2, defaultSlopeRad: f64, defaultOverhang: f64, edgeOverrides: Vec<RoofEdgeOverride> }` (`edgeIndex`, `slopeRad?`, `overhang?`, `isGable: bool`; `0.0 <= slopeRad < π/2 * 0.95`)
      - `Facets { planes: Vec<RoofFacet> }` (explicit 3D planar polygons for complex/butterfly/mansard roofs; `!planes.is_empty()`)
      - `Freeform { shape: ShapeAsset }` *(T2+, shells/vaults/domes)*

19. **`CurtainWall`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> CurtainWallType`)
    - `curve: Curve2`
    - `baseOffset: f64`
    - `span: VerticalSpan`
    - `overrides: CurtainOverrides` (`addedU: Vec<f64>`, `addedV: Vec<f64>`, `removedMullions: Vec<GridEdgeRef>`, `panelOverrides: Vec<PanelOverride>` mapping `(uIdx, vIdx)` to `AssemblyType` or `OpeningType` or `Empty`)

20. **`Stair`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> StairType`)
    - `baseOffset: f64`
    - `span: VerticalSpan` (total rise from bottom floor to top landing)
    - `parts: Vec<StairPart>` (`!parts.is_empty()`):
      - `Flight { path: Curve2, width: f64, riserCount: u32, startZ: f64, endZ: f64 }` (`width > 0`, `riserCount >= 1`, `endZ > startZ`)
      - `Landing { geometry: Region2, elevationZ: f64, thickness: Option<f64> }`
    - Hard invariant: flights/landings lie within `[baseOffset - EPS, baseOffset + resolved_height + EPS]`.
    - Soft checks: Blondel formula `0.59 <= 2*riser + tread <= 0.66`, `riser <= StairType.maxRiser`, `tread >= StairType.minTread`.

21. **`Ramp`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> AssemblyType(slab)`)
    - `baseOffset: f64`
    - `parts: Vec<RampPart>` (`!parts.is_empty()`):
      - `Run { path: Curve2, width: f64, startZ: f64, endZ: f64 }` (`width > 0`, `endZ >= startZ`)
      - `Landing { geometry: Region2, elevationZ: f64 }`
    - `maxAllowedSlope: Option<f64>` (`> 0.0`, used by soft diagnostic `RAMP_EXCEEDS_MAX_SLOPE`, e.g. `0.05` or `0.08` for accessibility).

22. **`Railing`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> ProfileType(railing)`)
    - `height: f64` (`> 0.0`, typical `0.9..=1.2`)
    - `source: RailingSource`:
      - `Path { curves: Vec<Curve3> }` (`!curves.is_empty()`, continuous within `EPS`)
      - `Hosted { hostId: EntityId, side: WallSide, offset: f64 }` (`hostId -> Stair | Ramp | Slab`)

23. **`Shaft`** `[T1]` (`parent: Building | Section`)
    - `geometry: Region2` (in parent XY)
    - `baseStoreyId: EntityId` (`-> Storey` in same `Building`)
    - `baseOffset: f64`
    - `topStoreyId: EntityId` (`-> Storey` in same `Building`)
    - `topOffset: f64`
    - Hard invariant: `world_z(top) > world_z(base) + EPS`.
    - Semantics: subtracts `geometry` from every intersected `Slab` and `Roof` inside `bimbo-render-plan` and quantity queries **without** duplicating holes into each floor's `Slab.geometry`.

24. **`Covering`** `[T4]` (`parent: Storey`)
    - `typeId: EntityId` (`-> AssemblyType(covering | ceiling)`)
    - `kind: CoveringKind`
    - `hostId: Option<EntityId>` (`-> Wall | Slab | Roof | Space | Column | Member`)
    - `surface: CoveringSurface`:
      - `Horizontal { geometry: Region2, elevationOffset: f64, extrudeUp: bool }`
      - `WallFace { wallId: EntityId, side: WallSide, uStart: f64, uEnd: f64, zStart: f64, zEnd: f64 }`

---

### 4.5 Cluster 4 — Structure / КР (`4`)

25. **`Column`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> ProfileType(structural)`)
    - `base: Point2`
    - `topDelta: Option<Point2>` (non-zero for inclined columns; default `None` = vertical)
    - `rotationZ: f64` (finite)
    - `baseOffset: f64`
    - `span: VerticalSpan`
    - `structural: bool` (default `true`)
    - `roomBounding: bool` (default `true`)

26. **`Member`** `[T1]` (`parent: Storey`)
    - `typeId: EntityId` (`-> ProfileType(structural)`)
    - `role: MemberRole` (`beam | girder | joist | brace | strut | purlin | trussChord | trussWeb | lintel | tie`)
    - `curve: Curve3` (`Line` or `Arc`, future `Nurbs3`)
    - `rollRad: f64` (finite, rotation around curve tangent)
    - `justify: SectionJustify` (`top | center | bottom`)
    - `startSetback: f64`, `endSetback: f64` (`>= 0.0`, `startSetback + endSetback < curve_length`)
    - `joinPolicy: JoinPolicy` (default `auto`)

27. **`Footing`** `[T1]` (`parent: Storey`)
    - `kind: FootingKind` (`pad | strip | pile | pileCap`)
    - `typeId: EntityId` (`-> ProfileType(structural)` for `pad | strip | pile`, or `AssemblyType(slab)` for `pileCap`)
    - `elevationOffset: f64` (**TOP** bearing Z in Storey frame; extrudes **DOWNWARD** by `depth` / thickness)
    - `geometry: FootingGeometry`:
      - `Point { at: Point2, rotationZ: f64, depth: f64 }` (`pad | pile`, `depth > 0`)
      - `Strip { curve: Curve2, depth: f64 }` (`strip`, `depth > 0`)
      - `Polygon { region: Region2 }` (`pileCap`, thickness from `AssemblyType`)
    - *Note: mat / raft foundations are modeled as `Slab(kind: foundation)`.*

28. **`Reinforcement`** `[T4]` (`parent: Wall | Slab | Column | Member | Footing`)
    - `materialId: EntityId` (`-> Material`, typically `steel`)
    - `diameter: f64` (`> 0.0`, e.g. `0.012` for Ø12)
    - `grade: String` (e.g. `"A500C"`, `"B500B"`)
    - `spec: RebarSpec` (coordinates in host's `Storey` frame):
      - `BarSet { path: Vec<Curve3>, bendRadius: f64, distribution: Option<LinearArray> }` (`LinearArray = { direction: Point3, spacing: f64, count: u32 }`, `count >= 1`, `spacing > 0`)
      - `MeshSheet { geometry: Region2, elevationZ: f64, stepX: f64, stepY: f64, diameterY: Option<f64> }`
    - **Why arrays, not individual bars:** avoids creating 50 000+ rows per slab while keeping exact tonnage and 3D renderability.

---

### 4.6 Cluster 5 — MEP Engineering Graph (`3` + `FamilyInstance`)

29. **`MepSystem`** `[T3]` (`parent: Site | Building | Section`)
    - `domain: MepDomain`
    - `color: String` (`^#[0-9A-Fa-f]{6}$`)
    - `sourceInstanceId: Option<EntityId>` (`-> FamilyInstance`, e.g. AHU, boiler, pump, electrical panel)
    - `specs: Option<MepSystemSpecs>`:
      - `Fluid { medium: String, designTempC: Option<f64>, designPressurePa: Option<f64>, minSlope: Option<f64> }`
      - `Electrical { voltageV: f64, phases: u8, breakerAmps: Option<f64>, poles: Option<u8>, circuitCode: Option<String> }`
      - `Data { category: Option<String> }`
    - Frame for child `MepNode`s: `MepSystem.parent`'s coordinate frame (`Site`, `Building`, or `Section`), so vertical risers cross storeys without frame switches.

30. **`MepNode`** `[T3]` (`parent: MepSystem`)
    - `position: Point3` (in `MepSystem.parent` frame)
    - `kind: MepNodeKind`
    - `storeyId: Option<EntityId>` (`-> Storey`, optional tag for floor filtering)
    - `portRef: Option<PortRef>` (`{ instanceId: EntityId, connectorId: String }` — links node to a `FamilyInstance`'s `ConnectorDef`; verified for existence + domain compatibility; `> 0.01 m` geometric drift emits soft diagnostic `PORT_POSITION_MISMATCH`)
    - `fittingInstanceId: Option<EntityId>` (`-> FamilyInstance` if explicit 3D fitting mesh is placed at this node)

31. **`MepSegment`** `[T3]` (`parent: MepSystem`)
    - `kind: MepSegmentKind` (`pipe | duct | cableTray | conduit | cable | wire | busbar`)
    - `typeId: EntityId` (`-> ProfileType`, usage compatible with `kind`)
    - `startNodeId: EntityId` (`-> MepNode` in **same `MepSystem`**)
    - `endNodeId: EntityId` (`-> MepNode` in **same `MepSystem`**, `endNodeId != startNodeId`)
    - `midPoint: Option<Point3>` (if `Some`, segment forms a 3-point `Curve3::Arc` between start and end node; `None` = straight `Line`)
    - `rollRad: f64` (rotation of rectangular duct/tray around axis)
    - `insulationThickness: Option<f64>` (`> 0.0`)
    - `hostedInCarrierId: Option<EntityId>` (`-> MepSegment(cableTray | conduit)` for cables/wires routed inside trays, must be acyclic)
    - Hard invariant: `dist3(start_node.position, end_node.position) > MIN_SEGMENT_LEN`.

---

### 4.7 Cluster 6 — Universal Placed Objects & Grouping (`2`)

32. **`FamilyInstance`** `[T2]` (`parent: Storey | Site`)
    - `typeId: EntityId` (`-> FamilyType`)
    - `placement: HostPlacement` (validated against `FamilyType.hosting` rules)
    - `mirrored: bool` (default `false`)
    - `materialOverrideId: Option<EntityId>` (`-> Material`)
    - `scale: Option<Point3>` (each component `> 0.0`; hard-rejected if `!family_type.allowScaleOverride`)

33. **`Group`** `[T4]` (`parent: Site | Building | Section | Storey`)
    - `kind: GroupKind`
    - `memberIds: Vec<EntityId>` (non-empty, deduplicated; must exist; cannot contain itself or form a `Group` cycle)
    - `templateKey: Option<String>` (logical identifier shared by instances replicated via `syncGroupFromTemplate`)

---

### 4.8 Cluster 7 — Site, Terrain & Early Massing (`3`)

34. **`Terrain`** `[T4]` (`parent: Site`)
    - `typeId: Option<EntityId>` (`-> AssemblyType(terrain)`)
    - `surface: HeightField` *(or optional `meshRef: MeshRef` for external dense TIN survey)*
    - `baseThickness: f64` (`> 0.0`, solid skirt depth below lowest sample if `typeId` is `None`)
    - `excavations: Vec<Excavation>` (`{ geometry: Region2, bottomElevation: f64 }`, building pits / котлованы)

35. **`SiteElement`** `[T4]` (`parent: Site`)
    - `kind: SiteElementKind`
    - `typeId: Option<EntityId>` (`-> AssemblyType(slab | terrain | covering)`)
    - `geometry: SiteGeometry` (`Area(Region2)` \| `Corridor { path: Vec<Curve2>, width: f64 }`)
    - `elevationOffset: f64` (finite)
    - `drapeOnTerrain: bool` (default `false`)

36. **`Mass`** `[T4]` (`parent: Site | Building | Section | Storey`)
    - `operation: MassOperation` (`solid | plus | minus` — directly supports early massing & facade plus/minus cutbacks)
    - `usage: MassUsage`
    - `form: MassForm`:
      - `Extruded { base: Region2, baseOffset: f64, height: f64 }` (`height > 0`)
      - `Lofted { base: Polygon2, top: Polygon2, baseOffset: f64, height: f64 }` (`base.outer.len() == top.outer.len()`, `height > 0`)
      - `Freeform { shape: ShapeAsset, placement: Placement3 }`
    - `nominalDepth: Option<f64>` (optional signed nominal module depth for pre-design / facade tooling)

---

### 4.9 Cluster 8 — Lifecycle & Federation (`2`)

37. **`Phase`** `[T4]` (`parent: Site`)
    - `order: u32` (unique across all `Phase` entities in the document)
    - `kind: PhaseKind`

38. **`ModelLink`** `[T4]` (`parent: Site | Building`)
    - `uri: String` (relative path or `docId` to external `.bimbo` document, non-empty, `1..=512` chars)
    - `discipline: Discipline`
    - `placement: Placement3`
    - `readOnly: bool` (default `true`)
    - `pinnedRevision: Option<u64>`

---

## 5. Patch Transactions (Layer 1 → Layer 2)

```json
{
  "id": "req-001",
  "baseRevision": 0,
  "ops": [
    {
      "op": "replaceEntities",
      "entities": {
        "bldg:1": { "id": "bldg:1", "type": "Building", "..." : "..." }
      }
    },
    {
      "op": "deleteEntities",
      "ids": ["wall:old"]
    }
  ]
}
```

- `ops` must be **non-empty**.
- `baseRevision` must equal `model.revision`; otherwise Engine returns `CommitResult::Conflict { currentRevision }`.
- Every key in `replaceEntities.entities` must equal `entity.id`.
- Operations execute sequentially; **full-entity replacement only** (no partial JSON-Patch).
- Valid transaction produces a new immutable `BimboModel` (`revision = model.revision + 1`), sharing untouched `Arc<Entity>` pointers.
- `bimbo-engine` runs `validate_model(&next)`. Any `ValidationError` aborts the commit (`CommitResult::Rejected { errors }`) leaving storage untouched.
- **Auto-inverse computation:** before applying `forward_patch`, collect every touched `EntityId`; for each touched ID, record exact `before` entity in `inverse.replaceEntities`, or add ID to `inverse.deleteEntities` if absent before.

---

## 6. Idempotency & Append-Only Undo/Redo (Layer 2)

- **Idempotency:** Every commit carries non-empty `requestId`. Engine computes `fingerprint = sha256(canonical_json({ docId, baseRevision, payload }))` (normalizing `-0.0 → 0.0`).
  - Same `(requestId, docId, fingerprint)` → return cached `CommitResult`.
  - Same `requestId` with different `docId` or `fingerprint` → `Rejected(REQUEST_ID_CONFLICT)`.
- **Append-only Undo / Redo:**
  - Normal commit `r`: `undo_stack.push(r); redo_stack.clear();`
  - `undo`: pops `target`, applies `target`'s `inverse_patch` as new revision `current + 1` (`kind = "undo"`), pushes `target` to `redo_stack`.
  - `redo`: pops `target`, applies `target`'s `forward_patch` as new revision `current + 1` (`kind = "redo"`), pushes `target` to `undo_stack`.
  - Empty stack → `Rejected(NOTHING_TO_UNDO | NOTHING_TO_REDO)`.

---

## 7. Content-Addressed Binary Asset Store (`T2`)

To keep JSON documents small and LLM contexts clean:
- `.glb` meshes (T2) and `.step`/`.brep` solids (future) are stored **outside** `BimboModel.entities`, indexed by lowercase `sha256` hex digest:
  - SQLite table `assets(sha256 TEXT PRIMARY KEY, format TEXT NOT NULL, byte_len INTEGER NOT NULL, data BLOB NOT NULL, created_at TEXT NOT NULL)` (or filesystem blob dir `<db>.assets/<ab>/<sha256>.<ext>`).
- `bimbo-schema` validates only `Sha256Hex` syntax and `bbox_min <= bbox_max` (pure, zero I/O).
- `bimbo-engine` optionally verifies asset presence on commit/export (`MISSING_ASSET` diagnostic or flag).
- GLB assets use metres, glTF Y-up axes and self-contained resources. The shape's local bounds and connectors are BIM Z-up. The column-major `InstanceMeshRef.transform` maps native GLB coordinates directly into the BIM world, including the inverse of the export conversion `(x, y, z) → (x, z, -y)`. Apply this matrix once. STEP/BREP coordinates remain Z-up. Since T18.4, clients that previously corrected GLB axes themselves must remove that correction and regenerate cached render plans. Legacy Z-up data packed directly into GLB must be re-exported as Y-up.

---

## 8. Hard Validation Errors vs Soft Diagnostics

### 8.1 Hard `ValidationError` (blocks commit)

`{ "code": "...", "entityId": "...", "field": "...", "message": "..." }`

`validate_model` returns **all** errors found in one pass.

- **Core (`T0`):** `INVALID_FORMAT`, `INVALID_VERSION`, `INVALID_ROOTS`, `KEY_ID_MISMATCH`, `INVALID_ENTITY_ID`, `INVALID_NAME`, `NON_FINITE_NUMBER`, `INVALID_COLOR`, `OUT_OF_RANGE`, `MISSING_PARENT`, `INVALID_PARENT_TYPE`, `PARENT_CYCLE`, `MISSING_REF`, `INVALID_REF_TYPE`, `EMPTY_COLLECTION`, `DEGENERATE_GEOMETRY`, `INVALID_POLYGON_WINDING`, `SELF_INTERSECTING_POLYGON`, `HOLE_OUTSIDE_OUTER`, `OVERLAPPING_HOLES`, `OPENING_OUT_OF_BOUNDS`, `OVERLAPPING_OPENINGS`.
- **Tier 1 (`T1`):** `INVALID_ASSEMBLY_USAGE`, `INVALID_PROFILE_USAGE`, `INVALID_ARC_BULGE`, `DISCONTINUOUS_CURVE_LOOP`, `SPAN_CROSS_BUILDING`, `SPAN_SELF_STOREY`, `NON_POSITIVE_RESOLVED_HEIGHT`, `OPENING_PLACEMENT_MISMATCH`, `OPENING_KIND_MISMATCH`, `INVALID_SETBACK`, `INVALID_ROOF_EDGE_INDEX`, `SHAFT_INVERTED_RANGE`, `DUPLICATE_REF_IN_LIST`, `ZONE_CROSS_BUILDING`, `INVALID_STAIR_PART_RANGE`, `INVALID_MARK`.
- **Tier 2 (`T2`):** `INVALID_QUATERNION`, `INVALID_SHA256`, `INVALID_BBOX`, `DUPLICATE_CONNECTOR_ID`, `NON_UNIT_VECTOR`, `INVALID_HOST_MODE`, `HOST_OUT_OF_BOUNDS`, `SCALE_OVERRIDE_FORBIDDEN`.
- **Tier 3 (`T3`):** `MEP_CROSS_SYSTEM_NODE`, `MEP_SELF_LOOP_SEGMENT`, `MEP_CONNECTOR_NOT_FOUND`, `MEP_DOMAIN_MISMATCH`, `MEP_CARRIER_CYCLE`.
- **Tier 4 (`T4`):** `GROUP_CYCLE`, `DUPLICATE_PHASE_ORDER`, `PHASE_DEMOLISHED_BEFORE_CREATED`, `LOFT_VERTEX_COUNT_MISMATCH`, `INVALID_ARRAY_DISTRIBUTION`, `INVALID_LINK_URI`.

### 8.2 Soft `Diagnostic` (advisory, never blocks commit)

`{ "severity": "info" | "warning" | "error", "code": "...", "entityIds": [...], "message": "..." }`

- **T0:** `WALL_EXCEEDS_STOREY_HEIGHT`, `OVERLAPPING_WALLS`, `SPACE_OUTSIDE_SLAB`, `OVERLAPPING_SPACES`, `DUPLICATE_SPACE_NUMBER`, `UNUSED_TYPE`, `UNUSED_MATERIAL`.
  - Room number checks compare nonblank, trimmed, lowercased numbers on the same storey in overlapping phase intervals. Overlap checks additionally require vertical overlap and positive shared plan area beyond tolerance, with 2 mm chord approximation for arcs. Room quantities use the analytic area of line and arc contours minus holes.
- **T1:** `STAIR_BLONDEL_OUT_OF_RANGE`, `STAIR_RISER_EXCEEDS_TYPE`, `STAIR_TREAD_BELOW_TYPE`, `RAMP_EXCEEDS_MAX_SLOPE`, `COLUMN_WALL_CLASH`, `BEAM_OPENING_CLASH`, `ZONE_EMPTY_STOREY`, `SLAB_NO_SUPPORT`.
- **T2:** `MISSING_ASSET_BLOB`, `INSTANCE_OVERLAP`, `DOOR_SWING_BLOCKED`.
- **T3:** `MEP_DISCONNECTED_SUBGRAPH`, `MEP_OPEN_FREE_END`, `MEP_INSUFFICIENT_SLOPE`, `PORT_POSITION_MISMATCH`, `MEP_DUPLICATE_PORT_BINDING`, `MEP_CLASH_STRUCTURAL`, `MEP_CLASH_ARCHITECTURAL`, `MEP_CLASH_MEP`, `CIRCUIT_BREAKER_OVERLOAD`, `CARRIER_OVERFILLED`.
  - `MEP_DUPLICATE_PORT_BINDING` warns when several nodes in one system reference the same `(instanceId, connectorId)`. Tracing and diagnostics count each connector's electrical rating once per system. All explicit nodes and edges retain their identities.
- **T4:** `MASS_OVERLAP`, `REBAR_OUTSIDE_HOST_BBOX`, `EXCAVATION_OUTSIDE_TERRAIN`, `BROKEN_MODEL_LINK`.

---

## 9. Intent Layer & Batch `$ref` Resolution (Layer 3)

- `compile_intent(model, intent, id_gen) -> Result<CompiledIntent, IntentError>` is **pure and deterministic**.
- `Batch` executes sequentially over a working copy with `"as": "$alias"` bindings (`$[A-Za-z0-9_-]{1..=64}`), rejecting duplicate aliases (`DUPLICATE_REF`) and unresolved refs (`UNKNOWN_REF`).
- Output merges all sequential mutations into **one minimal canonical `PatchTransaction`** via `diff_models_as_patch`, validates with `validate_model`, and returns `createdIds`, `updatedIds`, `deletedIds`, `refMap`, `diagnostics`, and `summary`.
- **Polygon/region normalization in Layer 3:** automatically strips duplicated closing vertices, flips CW `outer` → CCW, and flips CCW `holes` → CW.
- **High-level convenience intents** (never pollute schema):
  - `T1`: `createWallAlongGrid`, `createColumnAtGrid`, `createRoomWithWalls`, `detectSpacesFromWalls`, `resizeStorey` (`strict | cascadeAbove`), `cutOpeningInSlab`.
  - `T2`: `placeOnWallFace`, `placeOnCeiling`, `placeInlineOnSegment`, `registerFamilyAsset`.
  - `T3`: `routeMepPolyline`, `branchFromSegment`, `connectEquipment`, `attachMepPort`, `createRiserAcrossStoreys`.
    - `connectEquipment` creates a route and reuses an existing port node in the specified system when the binding is unique and its position matches the connector within `EPS`. Ambiguous or displaced bindings must be resolved first.
    - `attachMepPort { nodeId, portRef: { instanceId, connectorId } }` updates an uncapped node with no port and exactly one incident segment. Both entity IDs accept batch aliases. The node retains its identity and metadata, takes the connector position in the system frame, inherits the instance's optional storey tag, and receives `kind: "port"` and the resolved `portRef`. The connector must be unused across all systems and cannot be hosted inline on the incident segment. Domain mismatch and degenerate segment geometry fail validation.
  - `T4`: `syncGroupFromTemplate`, `addTerrainPoints`, `excavateForBuilding`.

---

## 10. Optional Pure-Rust Geometry Stack (Projection / Analysis Crates Only)

`bimbo-schema` keeps **zero geometry-kernel dependencies** (`serde`, `serde_json`, `schemars`, `thiserror` only). Downstream crates (`bimbo-render-plan`, `bimbo-intents`, future `bimbo-analysis` / `bimbo-brep`) compose focused pure-Rust crates (WASM-friendly):

| Need | Target pure-Rust crate | Where used |
|---|---|---|
| 2D triangulation | `earcutr` *(already in workspace)* | `bimbo-render-plan` |
| 2D exact polygon booleans (shafts, joins, rooms) | `i_overlay` / `cavalier_contours` (supports `bulge` arcs!) | `bimbo-render-plan`, `bimbo-intents` |
| 3D spatial index & BVH clash detection | `rstar` / `parry3d` | `bimbo-engine`, `bimbo-intents` |
| Watertight 3D mesh booleans (rare complex cuts) | `manifold-rust` (or `csgrs`) | `bimbo-render-plan` |
| NURBS curve & surface evaluation | `curvo` | future `bimbo-brep` |
| Full BRep / STEP AP214 tessellation | `monstertruck` (`truck`) / `vcad-kernel` *(or opt-in FFI `opencascade-rs` behind feature flag)* | future `bimbo-brep` |

---

## 11. Migration: `v0.1.0` (Epoch 0) → `v0.2.0` (Tier 1)

`bimbo-schema::migrate::migrate_v01_to_v02(json: Value) -> Result<BimboModel, MigrationError>` performs a lossless deterministic upgrade:

| `v0.1.0` field / entity | `v0.2.0` canonical form |
|---|---|
| `version: "0.1.0"` | `version: "0.2.0"` |
| `Entity::WallType { id, name, parent, layers }` | `Entity::AssemblyType { id, name, parent, usage: "wall", layers, ... }` (preserves exact `id` so existing `typeId` refs stay intact) |
| `Entity::SlabType { id, name, parent, layers }` | `Entity::AssemblyType { id, name, parent, usage: "slab", layers, ... }` (if referenced exclusively by `roof`/`ceiling` slabs, still valid because `Slab` accepts `slab \| ceiling \| roof`) |
| `Site.boundary: Polygon2` | `Region2::Polygon(boundary)` |
| `GridAxis { start, end }` | `GridAxis { curve: Curve2::Line { start, end } }` |
| `Wall { start, end, height, ... }` | `Wall { curve: Curve2::Line { start, end }, span: VerticalSpan::Fixed { height }, structural: false, roomBounding: true, joinPolicy: "auto", slantRad: 0.0, ... }` |
| `Opening { offsetAlongAxis, sillHeight, width, height, ... }` | `Opening { typeId: None, placement: OpeningPlacement::Wall { offsetAlongAxis, sillHeight, width, height }, flipFacing: false, flipHand: false, ... }` |
| `Slab.geometry: Polygon2` | `Region2::Polygon(geometry)` + `slope: None` + `structural` default |
| `Space.geometry: Polygon2` | `Region2::Polygon(geometry)` + `number: None` + `unheated: false` |
| `Building` / `Storey` | add defaults `kind: "other"` / `kind: "typical"` |
| All entities | empty `EntityMeta` (`mark: None`, `phase: None`, `classification: []`, `externalRef: None`) |

### T19.1 Optional Space constraints (0.5 additive extension)

An absent or empty `Space.boundaryWalls` leaves the explicit region manual. Reading never solves constraints. For a polygon, one ordered `{wallId, side}` per outer edge references a straight upright room-bounding wall on the same storey. Center follows the axis, left/right follow the corresponding physical face. Adjacent finite lines must intersect at the stored vertex within `BOUNDARY_TOL` (0.0001 m). The solver updates only the outer ring and preserves interior rings. The canonical region stays explicit. A raw transaction must include any necessary region replacements.

`bindSpaceWalls {id, enabled}` accepts exactly one matching host per edge or clears all links. Intent compilation resolves unchanged bound outlines once after a batch, before validation and diff. Missing support, a gap or an invalid loop requires repair or explicit detach. Interior partitions never create, merge or renumber spaces automatically. Older readers can display the region but can drop the constraint on write. Upgrade editors before using this opt-in field.
