# Architectural review and services coordination

[Run Northlight Studio](../../examples/coordination.md) · [Task scope](../epochs/09-coordination.md) · [Model contract](../SPEC.md)

An architect needs to answer three questions together. Which spaces does the design provide? Where can the structure and services fit? When something moves, what else changes? The existing model already had the space boundaries, typed connectors, system graphs and revision history to answer much of this. The work here connects them in the viewer, in schedules and in the tools available to an agent.

The highest priority remaining is **keeping a room, its openings and its services coordinated when a partition moves**. The room boundaries are independent explicit geometry. A convincing rendered plan can still have stale room areas after architectural edits.

## What changed

### T9.1, T9.3 and T9.4 · Review by space and discipline

![Room use and area schedule](coordination/rooms.jpg)

The five rooms at Northlight Studio have a combined area of **102.759 m²**. The floor plate is **119.68 m²**. Those quantities describe different boundaries. The room schedule uses the explicit space polygons, including their holes. It does not infer a statutory area or subtract individual posts. Several zones can include the same room. The dashboard counts each space once by function. The Design team subset contains rooms 101 and 104 and totals 79.4922 m².

Choose **Rooms** to compare uses, locate a room, or filter by zone. Room colours match the use chart until a selected zone supplies its own colour. Use **Architecture** for the envelope and interior, **Structure** for explicitly structural entities and reinforcement, or **Services** for networks. A structural flag matters on walls and slabs. Rebar has a separate load toggle. X, Y and Z cuts affect viewing and picking. They leave the stored model and quantities intact.

The register exports the current list as CSV, including searchable IDs. The project quantities and use chart cover the selected phase across storeys. The system list can be filtered by presence on a storey and reports the full visible network length so a riser is never silently shortened to a floor height.

### T9.2, T9.7 and T9.10 · Drawing, quantity and revision consistency

- The plan, 3D view and inspector share entity IDs. Pick a wall or run on a plan, or export the sheet with the visible routes. SVG has its own layer selection and shows **all phases**. Rendered risers have symbols even when the projected length is zero. Storey filtering accounts for owning building or section, transformed coordinates, endpoint tags and intermediate storeys. Untagged site networks fall back to world elevation. Crossing segments are shown in full.
- Previously a shaft could reduce the wrong slab or deduct an overlapping area twice. Slab quantities now subtract the intersection with the union of eligible shaft footprints, respecting existing holes, phase, elevation, offsets and transforms. The engine and mesh builder share cutter selection. A use-specific planar opening is still included in gross floor area. Curves are polygonised at the 0.02 m sampling parameter. Sloped slabs use nominal elevation at the origin and a vertical overlap is treated as a through cut. Partial-depth recess volumes require a separate calculation.
- The viewer compares revisions across the binary scene, summary, phases, entity pages, schedules, quantities and clashes. If a change lands during reads, the client retries. Replaced segments invalidate previous and new endpoints, and incremental updates preserve unaffected axes. Filter changes clear hidden selections. Undo and redo retain the append-only history.
- The live view uses the existing batched meshes and packed edge buffer. Visibility is a local projection. Room tags use projected bounding-box centres with collision avoidance and an 80-tag limit. Narrow, concave or stacked rooms can have hidden or imperfectly positioned labels. The schedules remain navigable.

### T9.5, T9.6, T9.8, T9.9 and T9.11 · Draw and connect services

![Eight networks with the building in outline](coordination/networks.jpg)

The example contains **215 entities, 3 zones, 13 structural IDs, 12 devices with 16 bound connectors and 23 segments totalling 69.101 m**. Supply air and extract air share a unit. Water and waste share a sink. Power and lighting share a panel but carry separate example ratings of 850 VA and 72 VA. Fire suppression and data complete the eight networks. Each has one connected component and zero open ends. The default geometric check and advisory check returned empty lists for this revision. The open-top study omits upstream systems, coverage, supports, ceiling and roof.

| Family of systems | Available domains in Route |
| --- | --- |
| Ventilation | Supply, return, exhaust, outside air |
| Thermal | Heating, cooling |
| Plumbing and utilities | Cold water, hot water, sanitary drainage, stormwater, gas |
| Fire protection | Suppression, alarm |
| Electrical | Power, lighting, earthing |
| Communications | Data, low voltage |

**Place** uses an offset in metres above the chosen storey. **Route** creates pipes, ducts, cable trays, conduits, cables, wires or busbars. New round or rectangular profiles take millimetres. New material, profile, system and polyline can be one undoable transaction. The profiles are schematic outer envelopes. Review the default profile and height before drawing. Both tools resolve building and section transforms and enter an all-phase view. Choose a specific storey first in a multilevel document. With all storeys visible, the first available storey is used.

A run drawn into an existing system can start a disconnected component. Coincidence alone does not join it. Inspect the network to find open ends, cap an end or attach it to a free port in the same domain. The offered move distance is straight-line displacement. The operation changes the last segment and can introduce a clash or alter fall. Recheck after moving it. Geometric clashes are filtered by displayed members, while **Model checks** reports document-wide advisories.

Repeated equipment connections previously risked splitting topology and counting the same connector rating more than once. The compiler now reuses a unique coincident binding in the same system and rejects drifted or ambiguous matches. It can still create parallel runs. Existing duplicates stay readable and produce a soft advisory. Each system counts a distinct connector once. A new endpoint attachment preserves node identity and rejects occupied connectors even when another phase hides the binding. Connectivity and connected VA describe the graph. They do not prove capacity, direction, pressure, voltage drop or compliance.

## Read and write interfaces

The report derives from one immutable snapshot. The schema remains at 38 entity kinds. No migration, renderer fields, new persisted state or runtime dependencies are required. The server also returns a revision alongside clash results.

| Interface | Request |
| --- | --- |
| Engine | `bimbo_engine::coordination_report(&model, phase_id)` |
| CLI | `bimbo --db FILE coordination DOC [--phase PHASE]` |
| HTTP | `GET /api/v1/docs/{docId}/coordination?phaseId=PHASE` |
| MCP, direct or HTTP backend | `coordination` with `docId` and optional `asOfPhaseId` |
| Viewer SDK | `await window.bimbo.coordination(phaseId)` |

Omit the phase to see all phases. The response includes `revision`, `rooms`, `structuralIds`, `equipment` and `systems`. The latter includes node components, open ends, members, profiles, lengths and applicable electrical ratings. Use the same intent path from a tool or agent. For example, with actual IDs from the schedule, this updates one existing free endpoint.

```js
await window.bimbo.commit({
  type: 'attachMepPort',
  nodeId,
  portRef: { instanceId, connectorId },
});
```

## Next design priorities

These are follow-up proposals. Each row gives a concrete test for deciding whether the next capability works.

| Priority | Workflow | First acceptance case |
| --- | --- | --- |
| 1 | Move walls and preserve design intent | Preview the adjacent room area changes, hosted openings and affected equipment. Keep manually drawn regions until the architect accepts the new boundaries. Undo and reopen with the original IDs and coordinates. |
| 1 | Coordinate a ceiling and service zone | Show a reflected ceiling plan and a dimensioned cut through a beam, duct, terminal and ceiling. Flag occupied maintenance space, inadequate headroom and missing sleeves. Recheck after lowering the duct. |
| 1 | Edit a live network | Split a run, insert a tee or reducer, connect a branch, drag a terminal and keep topology and port identity. Preview the length and fall changes. Preserve unrelated branches across undo. |
| 1 | Check systems by discipline | Trace from supply to terminals and back. Distinguish flow direction, section changes and missing inputs. Compare drainage invert and fall, air and water demand, and circuit assignments against independently prepared reference cases. Keep engineering calculations in dedicated modules. |
| 2 | Plan a building from a brief | Compare target and actual area, room adjacency, door swings, circulation, accessibility, daylight and travel paths. Show assumptions for each metric and let the architect compare two options without overwriting either. |
| 2 | Review structure, envelope and site | Check column stacks, bearings, slab edges, stairs, facade modules, penetrations, terrain and external utility connections across rotated wings and linked models. Distinguish geometric conflicts from structural analysis. |
| 2 | Issue coordinated drawings | Save view direction, crop, phase and discipline. Support dimensions, elevations, symbols, schedules, title blocks, print scales and revision marks. Verify a changed object on every affected sheet. |
| 2 | Add specialist systems | Test a controls point list, security and access control, vertical transport, renewables and a specialist piping system. Separate classification, device behaviour and physical networks. Extend the format only where an existing domain cannot preserve semantics. |
| 2 | Manage review decisions with agents | Pin issues to entity IDs and viewpoints with a revision, owner and resolution. A concurrent human edit should invalidate a stale proposal and leave manual work intact. |
| 3 | Verify exchange and scale | Round-trip a multi-building case through an independent IFC reader. Check identities, units, placements, openings and port topology. Measure interaction latency, memory, full schedule reads and dense shaft intersections on large real projects. |

## Verification

Run the following from the repository root. Viewer dependencies must be installed. The optional browser test needs Playwright available on the module path and a Chrome installation. It launches its own server and removes its temporary database.

```sh
cargo build -p bimbo-cli
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir clients/viewer typecheck
pnpm --dir clients/viewer build
node clients/viewer/scripts/test-route.mjs
node clients/viewer/scripts/test-coordination.mjs
git diff --check
```

- Rust checks passed, 93 tests passed. The initial MCP response assertion missed the new empty equipment list. The corrected test compares the full response.
- Type checking, production build and both scripts passed. Vite warned about the 713.89 kB minified JavaScript chunk, 188.73 kB gzipped. The browser test used an already available Playwright installation via `NODE_PATH`.
- Headless Chrome exercised placement at 2.52 m, a connector at 2.60 m, route creation, selecting ends, snapping and capping, four keyboard undos, a second tab with a delayed response, and first-system creation and undo on a plain two-storey house. The isolated SDK test covers counter-rotated building and section frames.
- Additional local browser checks covered the two-segment route, undo/redo with identical IDs, grid retention, filtering, label review, model checks, section cuts, matching a plan click to the inspector, SVG route exclusion and the Design team CSV. A separate two-tab run delayed one response across undo, then verified redo and undo again. These checks cover the sample workflows in desktop Chrome. Mobile interaction and other browser engines remain unverified.
- `node clients/viewer/scripts/bench-scale.mjs --server http://127.0.0.1:17892 --doc bench500 --walls 500` on a disposable server returned 606,148 bytes for the full scene and 1,392 bytes for a single wall change (0.23%). This measures binary scene payload only. It excludes other requests and says nothing about frame rate or total refresh latency.

## Changed files

The checkout already contained work on Epoch 8. This inventory covers the coordination changes only. Paths with braces group files in the same directory.

- `README.md`, `docs/{ROADMAP,SPEC}.md`, `docs/epochs/09-coordination.md`, this journal entry and `docs/journal/coordination/{home,rooms,networks,plan}.jpg`
- `examples/coordination.{intent.json,md}`
- `clients/viewer/index.html`, `clients/viewer/scripts/{test-route,test-coordination}.mjs`, `clients/viewer/src/{api,coordination,main,ports,schedules,sdk,viewport}.ts`, `clients/viewer/src/style.css`, `clients/viewer/src/tools/{index,place,route,storey}.ts`
- `crates/bimbo-schema/src/index.rs`, `crates/bimbo-engine/src/{area,clash,coordination,lib,query}.rs`
- `crates/bimbo-intents/src/{compiler,diagnostics,intent,lib}.rs`, `crates/bimbo-render-plan/src/{lib,mesh,svg}.rs`
- `crates/bimbo-server/src/{dto,lib,routes}.rs`, `crates/bimbo-mcp/src/{backend,lib,tools}.rs`
- `crates/bimbo-cli/src/main.rs`, `crates/bimbo-cli/tests/{coordination,e2e}.rs`
