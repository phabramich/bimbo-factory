# Epoch 4 — Tier 3: Graph-Based MEP Systems & 3D BVH Clash Detection (`v0.4.0`)

**Goal:** Upgrade `bimbo` from `v0.3.0` (27 entities) to **`v0.4.0` (30 entities)** by adding the explicit 3D engineering graph (`MepSystem`, `MepNode`, `MepSegment`), equipment port connections (`portRef -> FamilyInstance.connector`), inline components (`HostPlacement::Inline`), routing intents, network checks (connectivity, gravity slope, electrical circuit load, carrier fill), and 3D BVH clash detection (`MEP vs AR / KR / MEP`).

**Covers with 3 entities:** HVAC (supply/exhaust/return/outside), cold/hot water, sewage, storm drain, heating, cooling, gas, fire suppression, power, lighting, low-voltage/data, fire alarm, earthing.

**Canonical spec:** [../SPEC.md](../SPEC.md) (`§4.6 #29–31`, `§3.7 Inline`, `§8`).

**Prerequisite:** Epoch 3 (`v0.3.0`).

---

## Execution DAG & Waves

```text
Wave 0:  [T4.1 bimbo-schema: MepSystem, MepNode, MepSegment, HostPlacement::Inline, graph ModelIndex, validate_model, migrate v0.3->v0.4]
            ┌────────┼────────┐
Wave 1:  [T4.2]   [T4.3]   [T4.4]     <-- 3 parallel workers
         engine   intents  render-plan
            └────┬───┴───┬────┘
Wave 2:       [T4.5]  [T4.6]          <-- 2 parallel workers
              server   mcp
                 └───┬───┘
Wave 3:         [T4.7 cli + apartment HVAC/plumbing/electrical E2E + clash test]
```

| Task | Crate / Scope | Depends on | Wave | Size | Recommended Owner | Status |
|---|---|---|---|---|---|---|
| `T4.1` | `bimbo-schema` MEP entities, graph index, validator, migration | Epoch 3 | Wave 0 | M | **Architect (key)** | **done** |
| `T4.2` | `bimbo-engine` domain/system queries + 3D BVH clash service | `T4.1` | Wave 1 | L | **Architect (key — perf)** | **done** |
| `T4.3` | `bimbo-intents` routing intents + graph/slope/load diagnostics | `T4.1` | Wave 1 | L | Subagent + Architect review | **done** |
| `T4.4` | `bimbo-render-plan` Bishop-frame 3D sweeps, node spheres/elbows, SVG single-line | `T4.1` | Wave 1 | M | Subagent | **done** |
| `T4.5` | `bimbo-server` `/clashes`, `/systems/{id}/trace` endpoints | `T4.2`–`T4.4` | Wave 2 | S | Subagent | **done** |
| `T4.6` | `bimbo-mcp` routing, trace & clash MCP tools | `T4.2`–`T4.4` | Wave 2 | S | Subagent | **done** |
| `T4.7` | `bimbo-cli` + full MEP house E2E fixture | `T4.5`, `T4.6` | Wave 3 | M | Subagent | **done** |

---

## Key Requirements & Performance Design

1. **Coordinate frame for risers (`T4.1`):**
   - `MepNode.position` is expressed in `MepSystem.parent`'s frame (`Site`, `Building`, or `Section`), so vertical risers cross multiple storeys seamlessly.
   - `MepNode.storeyId` is an optional indexing/filter tag.
2. **Hard graph invariants (`T4.1`):**
   - `MepSegment.startNodeId` and `endNodeId` must exist, be distinct (`MEP_SELF_LOOP_SEGMENT`), and share the **exact same parent `MepSystem`** (`MEP_CROSS_SYSTEM_NODE`).
   - `dist3(start.position, end.position) > MIN_SEGMENT_LEN`.
   - `MepNode.portRef`: `instanceId -> FamilyInstance`, `connectorId` exists in `FamilyType.connectors` (`MEP_CONNECTOR_NOT_FOUND`), `connector.domain` matches `MepSystem.domain` (`MEP_DOMAIN_MISMATCH`).
   - `MepSegment.typeId -> ProfileType` with `usage` compatible with `MepSegment.kind` (`pipe -> pipe`, `duct -> duct`, `cableTray -> cableTray`, `conduit -> conduit`).
   - `MepSegment.hostedInCarrierId` must reference `MepSegment(cableTray | conduit)` and have no cycles (`MEP_CARRIER_CYCLE`).
3. **Graph index helpers (`T4.1` `ModelIndex`):**
   - `nodes_of_system(sys_id)`, `segments_of_system(sys_id)`, `incident_segments(node_id)`, `nodes_connected_to_instance(inst_id)`, `cables_in_carrier(seg_id)`.
   - `world_pos_of_connector(instance_id, connector_id) -> Option<(Point3, Point3)>` (position + outward unit direction after `HostPlacement`, `mirrored`, `scale`, `Storey`, `Section`, `Building` transforms).
4. **3D BVH clash detection (`T4.2`):**
   - Pure-Rust `parry3d` or `rstar` broad-phase + exact OBB / capsule / mesh narrow-phase (optional tolerance `clearance_m: f64`, default `0.0`).
   - Group results by pair class: `MEP_CLASH_STRUCTURAL`, `MEP_CLASH_ARCHITECTURAL`, `MEP_CLASH_MEP` with exact penetration depth, intersection point, and clearance.
   - Exclude intentional connections (incident `MepSegment`s sharing a `MepNode`, `Inline` component on its own `MepSegment`, cable inside its `hostedInCarrierId`, pipe passing through an explicit `Opening` or `Shaft`).
   - Target benchmark: `< 50 ms` for 10 000 elements.
5. **High-level MEP routing intents (`T4.3`):**
   - `routeMepPolyline { systemId, kind, typeId, points: Vec<Point3>, startNodeId?, endNodeId?, insulationThickness?, rollRad? }` — creates intermediate `MepNode`s (`elbow`/`junction`) + `MepSegment`s atomically in 1 batch patch.
   - `branchFromSegment { segmentId, splitAtT | splitPoint, newNodeKind: "tee", branchPoints, branchTypeId }` — splits existing `MepSegment` at the new tee `MepNode`, updates any `Inline` hosts proportionally, and appends the branch!
   - `connectEquipment { systemId, from: PortRef, to: PortRef, waypoints?, kind, typeId }` — snaps end nodes to exact connector world positions (converted into `MepSystem.parent` frame).
   - `createRiserAcrossStoreys { systemId, xy, fromStoreyId, toStoreyId, kind, typeId, tapOffsetZ? }` — creates vertical `MepSegment` chain with a `riserAnchor`/`tee` node at each storey.
   - `placeInlineOnSegment { segmentId, paramT, familyTypeId, rollRad? }`.
6. **Engineering soft diagnostics (`T4.3`):**
   - `MEP_DISCONNECTED_SUBGRAPH`: BFS from `sourceInstanceId` (or connected components count `> 1`).
   - `MEP_OPEN_FREE_END`: degree-1 node with `kind != cap` and `portRef == None`.
   - `MEP_INSUFFICIENT_SLOPE`: gravity domains (`sewage`, `stormDrain`) where `|dz| / horiz_len < system.specs.fluid.minSlope` (excluding vertical risers).
   - `PORT_POSITION_MISMATCH`: `dist3(node_world_pos, connector_world_pos) > 0.01 m`.
   - `CIRCUIT_BREAKER_OVERLOAD`: sum of connected `ConnectorSpecs::Electrical.load_va` / voltage exceeds `breakerAmps`.
   - `CARRIER_OVERFILLED`: sum of cross-section areas of cables with `hostedInCarrierId == tray` exceeds 40% (configurable) of tray area.
7. **3D Sweeps without profile twist (`T4.4`):**
   - Use **Bishop / rotation-minimizing frames** for `Curve3::Arc` ducts/trays and vertical-to-horizontal transitions; render insulation as outer translucent shell when enabled; color by `MepSystem.color`; emit crisp single-line colored diagrams on 2D SVG floorplan with node markers.
