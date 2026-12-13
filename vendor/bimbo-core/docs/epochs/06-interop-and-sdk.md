# Epoch 6 — Interop (`glTF .glb` + `IFC 4.3`), `bimbo schema` & Vibe-Tool Micro-SDK

**Goal:** Make `bimbo-core` immediately usable with external BIM/3D tools and effortless to vibe-code custom tools on top of:
1. Pure-Rust **glTF 2.0 (`.glb`)** export from `RenderPlan` (zero new external crates).
2. Pure-Rust **IFC 4.3 (`IFC4X3_ADD2` STEP)** export from `BimboModel` + `RenderPlan` (zero new external crates).
3. `bimbo schema <out_dir>` CLI command dumping canonical JSON Schemas (`model`, `entity`, `patch`, `intent`).
4. Minimal **`window.bimbo` micro-SDK** (~150 LOC in `clients/viewer/src/sdk.ts`) exposing `plan`, `commit`, `undo`, `redo`, `query`, `inspect`, `clashes`, `quantities`, `pickEntity`, `pickPoint`, and `setPreview`/`clearPreview` without adding editing UI bloat.

**Canonical spec:** [../SPEC.md](../SPEC.md), [../VISION.md](../VISION.md), [../../AGENTS.md](../../AGENTS.md).

---

## Task Plan

| Task | Scope | Size | Status |
|---|---|---|---|
| `T6.1` | `bimbo-render-plan`: pure-Rust `export_render_plan_to_glb` (glTF 2.0 binary, Z-up → Y-up conversion, PBR materials, named entity nodes) | M | **done** |
| `T6.2` | `bimbo-render-plan`: pure-Rust `export_model_to_ifc43` (`IFC4X3_ADD2` STEP, spatial hierarchy, semantic IFC classes, `IFCPOLYGONALFACESET` meshes, deterministic GlobalIds) | M | **done** |
| `T6.3` | `bimbo-server` (`/export.glb`, `/export.ifc`) + `bimbo-cli` (`bimbo schema`, `bimbo export-glb`, `bimbo export-ifc`) + E2E tests | M | **done** |
| `T6.4` | `clients/viewer`: `src/sdk.ts` (`window.bimbo` micro-SDK: `plan`, `commit`, `undo`, `redo`, `query`, `inspect`, `clashes`, `quantities`, `pickEntity`, `pickPoint`, `setPreview`, `clearPreview`) | S | **done** |
