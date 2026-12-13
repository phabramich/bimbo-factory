# Epoch 9 — Architectural review and services coordination

Keep the v0.5 format, all 38 entities, existing intents, and BMBP diff protocol. Derived views belong outside the model. Follow [SPEC](../SPEC.md) and [VISION](../VISION.md).

## T9.1 — Coordination schedules

Scope: bimbo-engine/src/{coordination,lib,clash}.rs, bimbo-server/src/{lib,routes,dto}.rs, bimbo-mcp/src/*.rs and related crate tests including crates/bimbo-cli/tests/e2e.rs. Pure read projection over one snapshot. GET /api/v1/docs/{docId}/coordination?phaseId=... returns camelCase { revision, rooms, systems, structuralIds, equipment }. Reuse the query from a read-only MCP tool (local and remote). Deterministic order, phase filtering, no extra dependencies. No per-row scans of whole model.

- rooms: { id, name, number?, storeyId, function, areaM2, height, unheated, zones: [{ id, name, kind, unitCode?, color? }] }. Area matches quantities including holes.
- systems: { id, name, domain, color, sourceInstanceId?, specs?, connectedComponents, electricalLoadVa?, segmentIds, equipmentIds, lengthM, componentCount, openEndIds, runs: [{ kind, typeId, name, count, lengthM }] }. Include port, fitting, inline, source equipment once per system, count isolated nodes, count open ends per check_model, use curve lengths, group runs by segment kind and profile. Empty systems are useful too.
- Verify mixed domains, disconnected graph, shared equipment, phase, data shape and endpoints.

## T9.2 — Storey and drawing fidelity

Scope: bimbo-render-plan/src/{mesh,svg}.rs and related render tests. Ensure consistent storey attribution of MEP for 3D and SVG including sibling buildings/sections, risers, transformed frames, tags and site systems. Share rules between projections. Ensure selectable floorplan shapes via data-entity-id on rooms, systems' nodes and segments (also data-system-id), equipment and common building elements. Improve plan readability for architectural and services review including symbols, labels and overlays. Retain safe escaping and current public APIs. Verify with regression tests.

## T9.3 — Reference building

Scope: examples/coordination.intent.json, examples/coordination.md, crates/bimbo-cli/tests/coordination.rs. Build a beautiful realistic small multi-room architect-designed single or two-level studio with tall glazing/openings, architectural detail, furniture, structural features, numbered spaces, zones, and coordinated example networks (air, water, drainage, power, fire and communications, colored, incl. equipment and routed ports). Use existing intents. Include verification of batch and render, and instructions to load into a fresh db. Illustrative only.

## T9.4 — Review workspace

Scope: clients/viewer/{index.html,src/*,src/tools/*,scripts/*}, docs/{ROADMAP.md,epochs/09-coordination.md,journal/*}, README.md. Combine schedules, entity picking, floor plans, live 3D, diagnostics and clash review. Support filtering and isolating networks, comparing to architectural context, and locating rooms. Preserve server filters, batching, diff ownership and SDK. Verify on the reference model, measure on larger fixture and document limitations and next priorities. Use pnpm typecheck/build plus workspace fmt, clippy and tests.

## T9.5 — System authoring and automation

Scope: clients/viewer/src/{sdk.ts,tools/*}, crates/bimbo-cli/src/main.rs. Provide CLI and SDK coordination query. Use only the SDK for a Route tool with live point preview, explicit profile and system choice, storey-relative height, new networks from all 18 domains, and atomic intent commits. Respect system coordinate frames. Verify on a temporary model with undo.

## T9.6 — Equipment port consistency

Scope: bimbo-intents/src/{compiler,diagnostics,lib}.rs, bimbo-engine/src/{clash,coordination}.rs and corresponding tests. Count one electrical rating per distinct instance/connector per system, across graph trace, schedule and check_model. Report duplicate port bindings within a system as a soft diagnostic. Reuse an unambiguous correctly positioned node on connectEquipment in the same system. Preserve explicit topology on read, avoid silent snapping of drifted or ambiguous nodes, no model migrations. Verify repeat equipment connections, isolation between systems, stale or ambiguous ports and advisory behavior.

## T9.7 — Floor areas and shafts

Scope: bimbo-schema/src/index.rs, bimbo-engine/src/{query,area,lib}.rs, bimbo-render-plan/src/mesh.rs, related tests. Fix shaft over-subtraction on offset, overlapping and partly intersecting slabs. Compute plan area of the slab region minus the union of intersecting visible shaft footprints in the same frame, respecting holes and storey elevation. Retain the existing gross area convention for explicit planar openings. Match slab projection's shaft selection for flat slabs and update affected tests. No new dependencies. Document remaining limits on slopes.

## T9.8 — Route creation from plain architectural files

Scope: clients/viewer/src/tools/route.ts, clients/viewer/scripts/test-route.mjs. Offer simple new round/rectangular profile and neutral material creation alongside existing profiles in one batch, with explicit dimensions and type names. Make all segment kinds available even with no existing profiles. Use a typed temporary alias for generated dependencies. Keep existing product defaults for existing kinds when possible.

## T9.9 — Finish open ends

Scope: bimbo-engine/src/coordination.rs, bimbo-intents/src/{compiler,intent,lib}.rs, clients/viewer/src/{main,schedules,ports}.ts, clients/viewer/src/style.css, docs/SPEC.md. Add attachMepPort { nodeId, portRef: { instanceId, connectorId } } for an open degree-one node. Resolve aliases, preserve node identity, snap to exact connector in the owning system's frame, update storey tag, kind and port. Reject an occupied port or a non-open node, inline self-dependency, degenerate geometry and domain mismatch. No new persisted fields. Expose compatible unbound connectors in the inspector and allow capping via updateMepNode. Validate in the UI with undo.

The coordination report includes equipment: [{id, name, category, storeyId?, ports: [{id, domain, flow, worldPosition?, occupied}]}]. Include all visible family instances with connectors. Occupancy counts bindings across all phases and systems, so attach cannot silently double bind a hidden port. Show equipment with unassigned connectors, even before a system is created.

## T9.10 — Live coordination consistency

Scope: bimbo-server/src/{lib,dto,routes}.rs, bimbo-engine/src/{query,lib}.rs, clients/viewer/src/{main,api,viewport}.ts and viewer scripts. Include a snapshot revision with clashes. Reconcile plan, paginated entity tree, phases, quantities and schedules on the same revision. Keep incremental grid lines and previous/next segment endpoints correct. Verify concurrent refresh, undo and redo with a browser.

## T9.11 — Equipment placement at design height

Scope: clients/viewer/src/{main.ts,tools/{storey,place,route}.ts}, clients/viewer/scripts/test-{route,coordination}.mjs. Allow free family placement above or below the active storey using an explicit metre offset. Share frame resolution with Route and preserve the original zero-height default. Verify a diffuser placed in Chrome, a snapped port with the connector offset included and undo. Exercise a transformed storey in the isolated SDK harness.
