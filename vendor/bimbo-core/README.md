# bimbo-core

Minimalist, **agent-first** standalone BIM format and engine (`format: "bimbo"`), written in Rust.

`bimbo` aims to model a complete building (architecture, structure, MEP systems, and families/external 3D assets) while keeping the document flat, canonical, small in tokens, and strictly validated under transactional CAS semantics.

## Local sample data

This repository ships the engine and viewer without building models. Click the **BIMbo** logo in the top left and choose **New project**. Click the project name beside it to switch documents. The Northlight walkthrough and viewer checks require a local `examples/coordination.intent.json`. The complete CLI integration suite also reads `two-storey-house.intent.json`, `multi-section-building.intent.json` and `legacy-v01.bimbo.json` from `examples/`.

To check a source-only checkout, run `cargo test --workspace --exclude bimbo-cli` and `cargo test -p bimbo-cli --bin bimbo`. Run `cargo test --workspace` with the local fixtures present.

## Walk through Northlight Studio

[Run the example](examples/coordination.md) to review a five-room workplace and eight connected service networks. Select rooms by use or zone, cut through the building, follow a system from its equipment to its endpoints and pick the same objects on a floor plan. Choose **Edit model**, then press **R** to draw a new route. Undo restores the previous model as another revision.

[![Northlight Studio in the live viewer](docs/journal/coordination/home.jpg)](examples/coordination.md)

The [light workspace](docs/journal/2026-12-12-modeling-workspace.md) opens to the building. Pick an object for its dimensions, open **Browse** for rooms and systems, or press **⌘K** / **Ctrl+K** to find an object or tool. In **Edit model**, use **Create** for drawing tools and extensions registered with `window.bimbo.registerTool`. They are also available in search.

### Review a model with an agent

The compact toolbar has **Select** (V), **Pan** (H), **Tape** (T), **Sections** and **Exploded view**. Find **Checks** beside **Browse** or in the sidebar. Click an active tool again to hide or reopen its right-hand settings without losing points. Use **Alt** to bypass snapping. **View settings** contains zoom, fit, camera presets and saved views. The **BIMbo** menu contains project overview and refresh, command search, full screen where supported, and the language selector. Switching languages reloads the document. Finish any drawing tool first.

Toggle **Exploded view** to separate storeys on the same canvas. Adjust the extra spacing between levels from 0 to 5 m, or toggle **Open facade**. Pick a level number for its rooms and plan. Pick an object to locate it on the mini-plan. Toggle the stack again to return to the original camera and storey filter. Measurement and drawing automatically restore model coordinates.

Open **WebMCP** to review recent edits or grant write access to the current project in this tab. The architect can stay in view mode. Edits save immediately. Changing projects or reloading revokes access. A compatible agent can use the native browser tools, or an automation client in the same page can use `window.bimbo.agent`. See [tool contracts, examples, limitations and verification](docs/journal/2026-12-13-review.md).

### Build personal tools

Click the puzzle icon for **My tools**. Try **Room areas**, **Wall height** or **Two-point mass**. Adapt an example, import a JSON tool or grant **Allow tool creation** in WebMCP and ask a compatible agent to build a side menu. Each tool can use tabs, form fields, model picks, JavaScript analysis and intent previews. Use **Save tool** to reuse it in this browser profile on the same origin. Export the definition for another browser.

The agent's model write permission is independent. A plugin action can propose a change. Review the affected objects before applying it. See [the plugin guide, WebMCP API and verification](docs/journal/2026-12-13-plugins.md).

### Present a model

Choose **Showcase → Download HTML** for a [standalone presentation](docs/journal/2026-12-13-islands.md) of all storeys in the current phase. The file opens offline. Use the arrow keys to browse storeys and switch between cutaway, facade, floor plan and separated levels. Drag to pan, scroll to zoom, press **0** to reset and use the browser's print command for the current sheet. Anyone with the file can see the drawings, project and room names and calculated areas.

Choose **Visualize** for a [read-only architectural view](docs/journal/2026-12-13-presentation.md). Try **Street** at **Sunset**, switch to **District** to see the neighbourhood, or press **F** to hide the controls. Copy the address to reopen the same camera preset and light. **Back** returns to the workspace with your draft intact.

[![Street view at sunset with example surroundings in Moscow. Map data © OpenStreetMap contributors](docs/journal/presentation/sunset.jpg)](docs/journal/2026-12-13-presentation.md)

**Scene** offers wall finishes, building services, landscaping and [OpenStreetMap](https://www.openstreetmap.org/copyright) surroundings. Without site coordinates the viewer starts with an offline Moscow example. **Load OSM** sends a bounding box to VK Maps Overpass only when clicked. **Open JSON…** loads a local extract. These choices last for the current presentation.

An offline presentation can include one OSM extract in its own copy of the built `index.html`. Use a `script` element with `type="application/json"` and `data-bimbo-osm` set to the Site ID. Serialize the extract as JSON and escape every `<` as `\u003c`. The viewer opens it as a local file for a matching georeferenced Site and turns off the sample garden. Anyone with access to that HTML can read the entire extract. Keep site-specific bundles outside this repository.

### Editing a model

Open an existing project in view mode. Use **New project** to create storeys and optionally a first room. **Edit model** enables drawing, property changes and history. Open **Create** to choose a tool. While drawing, use the arrow next to the active tool to switch. Select a 3D object for actions such as **Move**, **Push/Pull** or **Opening** in the sidebar. **Done editing** returns to viewing. Each applied change is already saved.

| Goal | Action |
| --- | --- |
| Draw on a level | Select a storey and choose **Wall**, **Polygon** or **Route**. Review the blue XY grid and cursor height. Optionally snap X and Y to 100 mm. Click **Finish** or press **Enter** to save. |
| Correct a point | **Ctrl+Z** / **⌘Z** retracts a point. Add **Shift** to restore it. **Esc** drops the draft. |
| Correct a saved change | Return to **Select**. Use the same shortcuts or the undo and redo buttons. Changes from another session require confirmation. |
| Change a component | Select it on the plan or in 3D. Use **Edit properties** and optionally **Check changes**. Changing an assembly layer makes a separate type for that instance. |
| Revisit a section | Open **View settings** and choose **Save view**. Saved views are local to this project and browser. |

See the [architect workflow notes](docs/journal/2026-12-12-architect-workflows.md) for limits and browser tests.

The [coordination review](docs/journal/2026-12-12-coordination.md) covers the workflows, read API, verified results, current limits and next design priorities.

## Architecture (4 layers)

```text
  [4. Interfaces]   bimbo-cli · bimbo-mcp (stdio MCP) · bimbo-server (HTTP/WS) · live 3D viewer
                          │  Intent (write)        ▲  Query / Summary / RenderPlan (read)
                          ▼                        │
  [3. Intents]      bimbo-intents — pure compile_intent(model, intent) -> CompiledIntent
                    Supports atomic batches, temporary $refs, dry-run preview, soft checks
                          │  PatchTransaction (replaceEntities / deleteEntities)
                          ▼
  [2. Engine]       bimbo-engine — CAS (baseRevision), requestId idempotency, validate_model,
                    auto-inverse undo/redo, append-only revision log, SQLite + InMemory stores
                          │  Immutable Snapshot
                          ▼
  [1. Contract]     bimbo-schema — envelope, geometry primitives, discriminated Entity enum,
                    ModelIndex, hard invariants, auto-generated JSON Schema
```

`bimbo-render-plan` is a disposable, renderer-neutral one-way projection (`BIM -> RenderPlan`) producing triangulated 3D meshes, AABBs, semantic `entityId` tags, and 2D SVG floorplans without tying the core to any GUI or graphics engine.

## Workspace layout

```text
crates/
├── bimbo-schema/        # Layer 1: format contract, patch apply, ModelIndex, validators, JSON Schema
├── bimbo-engine/        # Layer 2: storage (Memory + SQLite), CAS, idempotency, auto-undo/redo, query API
├── bimbo-intents/       # Layer 3: deterministic Intent -> Patch compiler, batch $refs, soft checks
├── bimbo-render-plan/   # Projection: 3D RenderPlan + 2D SVG floorplan
├── bimbo-server/        # Layer 4: Axum HTTP API + WebSocket live pub/sub
├── bimbo-mcp/           # Layer 4: stdio JSON-RPC 2.0 MCP server (local SQLite or --server HTTP)
└── bimbo-cli/           # Single standalone binary: `bimbo`
docs/
├── VISION.md                        # BIM-as-OS concept: rock-solid core + vibe-coded tools
├── SPEC.md                          # Canonical full BIM specification (38 entities, v0.1 -> v1.0)
├── ROADMAP.md                       # Vertical epochs 0 -> 10
├── journal/                         # Lightweight lab journal (decisions, progress, checks)
└── epochs/
    ├── 00-foundation.md             # Epoch 0 (v0.1.0, 11 entities) — done
    ├── 01-thin-viewer.md            # Epoch 1 (clients/viewer, Three.js live 3D viewer)
    ├── 02-ar-kr-core.md             # Epoch 2 / Tier 1 (v0.2.0, 25 entities) — done
    ├── 03-families-assets.md        # Epoch 3 / Tier 2 (v0.3.0, 27 entities) — done
    ├── 04-mep-graph.md                          # Epoch 4 / Tier 3 (v0.4.0, 30 entities) — done
    ├── 05-site-massing-lifecycle.md             # Epoch 5 / Tier 4 (v0.5.0, 38 entities) — done
    ├── 06-interop-and-sdk.md                    # Epoch 6 (glTF, IFC 4.3, bimbo schema, SDK) — done
    ├── 07-sketchup-tools-and-binary-render.md   # Epoch 7 (8 SketchUp tools + BMBP binary) — done
    ├── 08-incremental-render-plan.md            # Epoch 8 (incremental updates, batching and scale)
    ├── 09-coordination.md                      # Epoch 9 (room and MEP coordination)
    └── 10-modeling-workspace.md                # Epoch 10 (light modeling workspace)
```

## Prerequisites

- Rust toolchain via `rustup` (stable, `rustc >= 1.82`, `cargo`, `rustfmt`, `clippy`).
- No system SQLite required (`rusqlite` uses `bundled`).

## Development workflow

1. Architect produces an epoch plan in `docs/epochs/XX-name.md` with atomic tasks, DAG, exact contracts, and acceptance checks.
2. Worker agents implement tasks according to `AGENTS.md`, `docs/SPEC.md`, and the epoch plan.
3. Architect validates the completed tasks against the plan's checklist (`cargo clippy`, `cargo test`, contract invariants, and edge cases).
4. Repeat for the next epoch.
