# Epoch 5 — Tier 4: Site, Terrain, Massing, Covering, Rebar & Lifecycle (`v0.5.0`)

**Goal:** Complete the full **38-entity** canonical `bimbo` contract by upgrading `v0.4.0` (30 entities) to **`v0.5.0` (38 entities)**: add `Terrain`, `SiteElement`, `Mass`, `Covering`, `Reinforcement`, `Group`, `Phase`, and `ModelLink`, plus `EntityMeta.phase` validation and phase/link-aware queries.

**Bridges LOD 100 → LOD 400:** Early feasibility / masterplan / massing / plus-minus cutbacks / TEP (`bimbo` & `kulman-bim-model` workflows) coexist in the same `.bimbo` format as detailed AR, KR, rebar arrays, and MEP.

**Canonical spec:** [../SPEC.md](../SPEC.md) (`§3.5`, `§3.10 PhaseSpan`, `§4.4 #24`, `§4.5 #28`, `§4.7 #33`, `§4.8 #34–36`, `§4.9 #37–38`).

**Prerequisite:** Epoch 4 (`v0.4.0`). *(Note: `Terrain`, `SiteElement`, `Mass`, `Group`, `Phase` have no MEP dependency and can be pulled earlier if needed.)*

---

## Execution DAG & Waves

```text
Wave 0:  [T5.1 bimbo-schema: HeightField, PhaseSpan, 8 new entities, validate_model, migrate v0.4->v0.5]
            ┌────────┼────────┐
Wave 1:  [T5.2]   [T5.3]   [T5.4]     <-- 3 parallel workers
         engine   intents  render-plan
            └────┬───┴───┬────┘
Wave 2:       [T5.5]  [T5.6]          <-- 2 parallel workers
              server   mcp
                 └───┬───┘
Wave 3:         [T5.7 cli + full 38-entity masterplan-to-rebar E2E + v1.0 schema freeze]
```

| Task | Crate / Scope | Depends on | Wave | Size | Recommended Owner | Status |
|---|---|---|---|---|---|---|
| `T5.1` | `bimbo-schema` 8 entities, `PhaseSpan`, `ModelIndex`, `validate_model` | Epoch 4 | Wave 0 | M | **Architect (key)** | **done** |
| `T5.2` | `bimbo-engine` phase filter, `ModelLink` federated read queries, TEP/quantity hooks | `T5.1` | Wave 1 | M | Subagent + Architect review | **done** |
| `T5.3` | `bimbo-intents` CRUD + `syncGroupFromTemplate` + terrain/massing/rebar intents | `T5.1` | Wave 1 | M | Subagent | **done** |
| `T5.4` | `bimbo-render-plan` constrained Delaunay terrain, excavations, lofted mass, rebar arrays, coverings, phase tinting | `T5.1` | Wave 1 | L | Subagent | **done** |
| `T5.5` | `bimbo-server` phase query param & link inspect routes | `T5.2`–`T5.4` | Wave 2 | S | Subagent | **done** |
| `T5.6` | `bimbo-mcp` phase/group/terrain/massing tools | `T5.2`–`T5.4` | Wave 2 | S | Subagent | **done** |
| `T5.7` | `bimbo-cli` + full 38-entity E2E + JSON Schema snapshot | `T5.5`, `T5.6` | Wave 3 | M | Subagent + Architect audit | **done** |

---

## Key Requirements & Invariants

1. **8 entities completing the 38-entity set (`T5.1`):**
   - `Covering` (`parent: Storey`, `typeId -> AssemblyType(covering | ceiling)`, `Horizontal` or `WallFace`).
   - `Reinforcement` (`parent: Wall | Slab | Column | Member | Footing` — cascade-deleted with concrete host; `BarSet` with optional `LinearArray` or `MeshSheet`).
   - `Group` (`parent: Site | Building | Section | Storey`, deduplicated `memberIds`, acyclic `GROUP_CYCLE`).
   - `Terrain` (`parent: Site`, `HeightField` + `excavations`).
   - `SiteElement` (`parent: Site`, `Area(Region2)` or `Corridor { path, width }`, `drapeOnTerrain`).
   - `Mass` (`parent: Site | Building | Section | Storey`, `solid | plus | minus`, `Extruded | Lofted | Freeform`).
   - `Phase` (`parent: Site`, unique `order`, `existing | demolition | newConstruction | stage`).
   - `ModelLink` (`parent: Site | Building`, non-empty `uri`, `discipline`, `Placement3`, `readOnly`, `pinnedRevision`).
   - Activate `EntityMeta.phase: Option<PhaseSpan>` (`created_phase_id`, optional `demolished_phase_id` with `demolished.order > created.order`).
   - Expand `HostPlacement::Surface` to accept `Terrain` and `Covering` hosts.
2. **Phase-filtered reads & projections (`T5.2`, `T5.4`):**
   - `QueryFilter.as_of_phase_id: Option<EntityId>`: returns entities where `created.order <= target.order` and `(demolished.is_none() || demolished.order > target.order)`.
   - `RenderOptions.phase_id`: optionally classify each mesh as `Existing | New | Demolished` for 4D visualization without polluting BIM state.
3. **Terrain & Excavations (`T5.4`):**
   - Pure-Rust constrained Delaunay triangulation (`spade` crate in `bimbo-render-plan` only) over `HeightField.boundary`, `points`, and `breaklines`; clip & depress `excavations` to `bottomElevation`; extrude skirt down by `baseThickness` (or `AssemblyType.total_thickness()`).
   - `SiteElement` with `drapeOnTerrain = true` projects vertices onto terrain `z(x, y) + elevationOffset`.
4. **Group replication intent (`T5.3`):**
   - `syncGroupFromTemplate { sourceGroupId, targetGroupIds | targetTransforms }`: deep-copies source member subtree with fresh flat `EntityId`s, rewires internal references (`Wall -> Opening`, `MepNode -> MepSegment`, `Zone -> Space`), preserves shared catalog `typeId`s, and replaces prior target group members atomically in one transaction.
5. **Rebar tonnage & rendering (`T5.4`):**
   - Expand `BarSet` `LinearArray` and `MeshSheet` into instanced cylindrical polylines on demand (LOD toggle `include_rebar: bool` in `RenderOptions` so coarse views stay lightweight).
6. **Federated `ModelLink` (`T5.2`):**
   - Read-only cross-document queries (and clash detection across linked AR/KR/MEP `.bimbo` files) resolved by `bimbo-engine` using `ModelLink.placement`, rejecting recursive link cycles (`A -> B -> A`).
7. **Post-Epoch 5 (`v1.0.0` freeze):**
   - Publish committed JSON Schema snapshots (`model.schema.json`, `entity.schema.json`, `intent.schema.json`, `patch.schema.json`) covering all **38 entities**.
   - Ready for optional `bimbo-brep` crate (`curvo` / `monstertruck` / `vcad-kernel` / opt-in `opencascade-rs`) implementing `CubicBezier`, `Nurbs`, and `BrepRef` tessellation without changing `bimbo-schema`'s core architecture.
