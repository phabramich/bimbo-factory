# Epoch 7 — Basic SketchUp-Style Toolset & Binary `RenderPlan` Fast Path

**Goal:**
1. Add interactive authoring intents **`MoveEntity`** (including `stretchConnected: true` atomic corner stretching) and **`PushPullEntity`** in `bimbo-intents`.
2. Add a zero-overhead **binary `RenderPlan` wire format** (`BMBP` v1: compact JSON header + contiguous little-endian `f32`/`u32` buffers at `/api/v1/docs/{id}/render-plan.bin`) consumed directly into Three.js typed arrays.
3. Ship a minimal **8-tool SketchUp-style base toolset** (`Select`, `Wall`, `Opening`, `Polygon`, `Move`, `Push/Pull`, `Place`, `Tape`) inside `clients/viewer/src/tools/`, implemented **exclusively via `window.bimbo`** + `window.bimbo.registerTool(...)` so every built-in tool doubles as a template for user vibe-coded tools.

**Canonical spec:** [../SPEC.md](../SPEC.md), [../VISION.md](../VISION.md), [../../AGENTS.md](../../AGENTS.md).

---

## Task Plan

| Task | Scope | Size | Status |
|---|---|---|---|
| `T7.1` | `bimbo-intents`: `MoveEntity` (with `stretchConnected` wall corner stretching) + `PushPullEntity` + unit tests | M | **done** |
| `T7.2` | `bimbo-render-plan` (`binary.rs`) + `bimbo-server` (`/render-plan.bin`): packed `BMBP` binary wire format + round-trip & HTTP tests | M | **done** |
| `T7.3` | `clients/viewer`: binary `/render-plan.bin` zero-copy loader + `window.bimbo.registerTool` / `setActiveTool` / `listTools` / `onSelectionChange` | S | **done** |
| `T7.4` | `clients/viewer/src/tools/`: 8 base SketchUp-style tools (`Select`, `Wall`, `Opening`, `Polygon`, `Move`, `Push/Pull`, `Place`, `Tape`) + compact bottom toolbar & hotkeys | L | **done** |
| `T7.5` | Verification (`pnpm typecheck`, `pnpm build`, `cargo fmt/clippy/test`), journal & commit | S | **done** |
