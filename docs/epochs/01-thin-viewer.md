# Epoch 1 — Thin Live 3D Viewer (`clients/viewer`)

**Goal:** Ship a fast, lightweight, strictly **read-only** Three.js web viewer at `clients/viewer` that connects to `bimbo serve` (HTTP + WebSocket), renders the full `v0.5.0` 38-entity `RenderPlan` (meshes, `.glb` `InstanceMeshRef`s, grid axes, spaces, 4D phases, rebar toggle, clash markers), and updates live as agents commit mutations.

**Out of scope:** Authoring/editing tools (reserved for Epoch 6+). Zero domain validation or geometry generation in the browser — Three.js is a disposable one-way consumer of `bimbo-render-plan`.

**Canonical spec:** [../SPEC.md](../SPEC.md), [../../AGENTS.md](../../AGENTS.md).

---

## Architecture

```text
  Browser (clients/viewer: TypeScript + Vite + Three.js, Z-up)
     ├── HTTP GET /api/v1/docs, /summary, /render-plan, /clashes, /quantities, /entities/:id, /svg
     ├── HTTP GET /api/assets/:sha256  (cached GLB loader for RenderPlan.instances)
     └── WS   /api/v1/docs/:id/ws      (live ChangeSet / ResyncRequired -> auto-refresh)
```

`bimbo serve` gains an optional `--viewer-dir <path>` flag (using `tower_http::services::ServeDir` with `index.html` fallback) so `bimbo serve --db house.db --viewer-dir clients/viewer/dist` serves the API, WebSocket, and 3D viewer from a single port.

---

## Task Plan

| Task | Scope | Depends on | Size | Status |
|---|---|---|---|---|
| `T1.1` | `bimbo-server` + `bimbo-cli`: optional static viewer serving (`--viewer-dir`) | Epoch 0–5 | S | **done** |
| `T1.2` | `clients/viewer`: TypeScript + Vite + Three.js Z-up viewport (`meshes`, `instances` GLB, `gridLines`, `spaces`, clash markers, raycast picking, ortho/persp camera, fit/presets) | `T1.1` | M | **done** |
| `T1.3` | `clients/viewer`: Live WS client + Left panel (doc selector, rev badge, collapsible entity tree, storey/phase/rebar/spaces/clashes filters, 2D SVG floorplan modal) + Right panel (click-to-inspect entity JSON, quantities strip, clickable clashes list) | `T1.2` | M | **done** |
| `T1.4` | Verification: `pnpm build`, `tsc --noEmit`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, server test verifying static viewer index served | `T1.1`–`T1.3` | S | **done** |

---

## Key Requirements

1. **Z-up coordinate system:** Configure Three.js `Object3D.DEFAULT_UP.set(0, 0, 1)` and camera `up.set(0, 0, 1)` so `RenderPlan` Z-up coordinates render with zero axis swapping.
2. **Exact semantic picking:** Tag every Three.js `Mesh` with `userData.entityId`; clicking highlights the selected entity (emissive tint / wireframe box) and loads `GET /api/v1/docs/:id/entities/:eid`.
3. **GLB instancing cache:** Load `RenderPlan.instances` from `/api/assets/{sha256}` via `GLTFLoader` (cached per `sha256`), applying the column-major 4x4 `transform` matrix (`Matrix4.fromArray(inst.transform)`); if an asset returns 404, render a clean translucent wireframe box from `inst.bbox`.
4. **Live WebSocket sync:** Subscribe to `/api/v1/docs/{docId}/ws` with exponential-backoff reconnect; on `changeSet` or `resyncRequired`, refresh `render-plan`, `summary`, `quantities`, and `clashes` (debounced ~100 ms) while preserving camera pose and current selection.
5. **Clean minimal aesthetic:** Dark architectural studio theme (slate/charcoal canvas, crisp thin borders, monospace coordinates/IDs, zero UI framework bloat — vanilla TypeScript + CSS).
6. **Clean Rust static serving (`T1.1`):** Enable `fs` feature on `tower-http` in root `Cargo.toml`; mount `ServeDir` as fallback only when `viewer_dir: Option<PathBuf>` is `Some`. Keep `/api/*` returning JSON 404s.
