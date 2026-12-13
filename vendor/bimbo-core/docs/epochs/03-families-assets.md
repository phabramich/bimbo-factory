# Epoch 3 — Tier 2: Families, Hosting & Binary Asset Store (`v0.3.0`)

**Goal:** Upgrade `bimbo` from `v0.2.0` (25 entities) to **`v0.3.0` (27 entities)** by introducing universal `FamilyType` (`Primitives` + `MeshRef` `.glb` + `ConnectorDef[]`) and `FamilyInstance` (`Placement3` + `HostPlacement`), linking `OpeningType.familyTypeId -> FamilyType`, and adding a content-addressed binary asset store (`sha256`).

**Immediate payoff:** Unlocks doors/windows detailing, furniture, casework, sanitary fixtures, electrical panels/outlets/switches/lighting, HVAC terminals/AHUs, valves/fittings, telecom racks, trees, and prefab facade modules — all with **2 entity types**.

**Canonical spec:** [../SPEC.md](../SPEC.md) (`§3.1`, `§3.6`, `§3.7`, `§3.8`, `§4.3 #14`, `§4.7 #32`, `§7`).

**Prerequisite:** Epoch 2 (`v0.2.0`).

---

## Execution DAG & Waves

```text
Wave 0:  [T3.1 bimbo-schema: Quat, Placement3, ShapeAsset, HostPlacement, ConnectorDef, FamilyType, FamilyInstance, validate_model, migrate v0.2->v0.3]
            ┌────────┼────────┐
Wave 1:  [T3.2]   [T3.3]   [T3.4]     <-- 3 parallel workers
         engine   intents  render-plan
            └────┬───┴───┬────┘
Wave 2:       [T3.5]  [T3.6]          <-- 2 parallel workers
              server   mcp
                 └───┬───┘
Wave 3:         [T3.7 cli + asset upload/glb fixture E2E]
```

| Task | Crate / Scope | Depends on | Wave | Size | Recommended Owner | Status |
|---|---|---|---|---|---|---|
| `T3.1` | `bimbo-schema` types, `ModelIndex`, `validate_model`, `migrate` | Epoch 2 | Wave 0 | M | **Architect (key)** | **done** |
| `T3.2` | `bimbo-engine` SQLite + Memory content-addressed `AssetStore` | `T3.1` | Wave 1 | M | **Architect / Subagent** | **done** |
| `T3.3` | `bimbo-intents` family CRUD + host placement intents + `$refs` | `T3.1` | Wave 1 | M | Subagent | **done** |
| `T3.4` | `bimbo-render-plan` `SolidPrim` meshes + `MeshRef` instance nodes + SVG symbols | `T3.1` | Wave 1 | M | Subagent | **done** |
| `T3.5` | `bimbo-server` `PUT/GET /api/assets/{sha256}` + doc sync | `T3.2`–`T3.4` | Wave 2 | S | Subagent | **done** |
| `T3.6` | `bimbo-mcp` family/asset tools | `T3.2`–`T3.4` | Wave 2 | S | Subagent | **done** |
| `T3.7` | `bimbo-cli` `bimbo asset put/get/gc` + E2E tests | `T3.5`, `T3.6` | Wave 3 | S | Subagent | **done** |

---

## Key Requirements & Invariants

1. **Zero mesh data inside `BimboModel` JSON (`T3.1`):**
   - `ShapeAsset::MeshRef` stores only `{ sha256, format: "glb", bboxMin, bboxMax }`.
   - `ShapeAsset::BrepRef` variant may be included or stubbed per `SPEC.md §3.6` (with validator checking `Sha256Hex` + `bbox_min <= bbox_max`).
   - `ShapeAsset::Primitives` supports `Box`, `Cylinder`, `Sphere`, `Extrude` so agents can author custom families inline without external `.glb` files.
2. **Quaternion & vector validation (`T3.1`):**
   - `Quat`: finite, `|‖q‖ - 1.0| <= 1e-4` (`INVALID_QUATERNION`).
   - `ConnectorDef.direction`: finite, unit length within `1e-4` (`NON_UNIT_VECTOR`).
   - `ConnectorDef.id`: unique within `FamilyType` (`DUPLICATE_CONNECTOR_ID`).
3. **Hosting & bounds validation (`T3.1`):**
   - Check `FamilyInstance.placement` matches `FamilyType.hosting` (`INVALID_HOST_MODE`).
   - `WallFace`: `wallId` exists in same `Storey`, `0 <= offsetAlongCurve <= curve_len`, `0 <= elevationFromBase <= resolved_wall_height`.
   - `Surface`: `hostId` is `Slab | Roof` (extended to `Terrain | Covering` in Epoch 5).
   - `Inline`: rejected with `INVALID_REF_TYPE` until Epoch 4 adds `MepSegment` (or enum variant enabled in Epoch 4).
   - `scale`: rejected with `SCALE_OVERRIDE_FORBIDDEN` if `!family_type.allow_scale_override`.
   - Wire `OpeningType.familyTypeId -> Option<EntityId>` (must reference `FamilyType` with `category ∈ { doorAssembly, windowAssembly, generic }`).
   - Enable `RoofForm::Freeform { shape: ShapeAsset }`.
4. **Content-addressed `AssetStore` (`T3.2`):**
   - SQLite table `assets(sha256 TEXT PRIMARY KEY, format TEXT NOT NULL, byte_len INTEGER NOT NULL, data BLOB NOT NULL, created_at TEXT NOT NULL)`.
   - `put_asset(format, bytes) -> sha256` computes digest server-side; deduplicates identically; rejects empty or oversized payloads (`MAX_ASSET_BYTES = 64 MiB` configurable).
   - `get_asset(sha256) -> Option<AssetBlob>`.
   - `find_missing_assets(model) -> Vec<String>` and `gc_unreferenced_assets()`.
   - Optional `glb` magic-byte check (`b"glTF"`) on upload.
5. **RenderPlan instancing (`T3.4`):**
   - Emit explicit `InstanceMeshRef { entityId, sha256, transform: [f64; 16], mirrored, materialOverride, bbox }` alongside triangulated `SolidPrim` meshes — viewers download each `.glb` once per `sha256` and GPU-instance hundreds of chairs/luminaires/doors!
   - When `Opening.typeId` has `OpeningType.familyTypeId`, emit the oriented door/window `InstanceMeshRef` inside the wall cutout frame (respecting `flipFacing` and `flipHand`).
   - Emit 2D SVG bounding-box/symbol footprints (`category`-aware icons/markers).
6. **Smart intents (`T3.3`):**
   - `createFamilyType`, `updateFamilyType`, `deleteFamilyType`.
   - `placeFamilyInstance`, `placeOnWallFace`, `placeOnSurface`, `moveFamilyInstance`, `deleteFamilyInstance`.
   - Auto-normalize non-unit quaternions / connector direction vectors in Layer 3 before creating the patch.
   - Soft diagnostic `MISSING_ASSET_BLOB` (returned via engine/check) and `INSTANCE_OVERLAP` (3D OBB/AABB overlap warning for same-category furniture/equipment).
