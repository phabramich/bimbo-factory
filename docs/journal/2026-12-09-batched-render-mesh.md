# Batched Opaque Render Meshes (Epoch 8B)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- **Batch only opaque non-`Space` meshes.** Transparent meshes and spaces stay on the individual-object path; their transparency/depth behavior is more important than draw-call compaction in this slice.
- **Two material profiles:** standard opaque BIM material and reinforcement metal. Entity color is stored per BatchedMesh instance through `setColorAt`; the material itself stays white/shared.
- **Entity ownership remains explicit outside Three.js.** `entityId -> [{ geometryId, instanceId }]` and reverse `instanceId -> entityId` maps preserve incremental deletion/replacement and semantic picking despite geometry being physically merged.
- **Batched geometry uses world-space tessellation with identity instance matrices**, matching the existing `RenderMesh` projection. No server or BMBP wire changes were needed.
- **Per-object frustum culling and sorting are disabled** inside the batch. This keeps the incremental path simple and avoids per-frame CPU work that scales with entity count; the batch itself remains a single frustum-culled object.
- **WS `invalidatedIds` now includes touched IDs as well as dependents.** Previously direct-only edits produced an empty invalidation array, so the viewer could not know that an incremental render sync was needed without parsing the transaction. This additive contract fix makes Epoch 8A usable for the common single-entity edit case.

## Progress

- [x] `T8B.1`: Epoch contract documented in `docs/epochs/08b-batched-render-mesh.md`.
- [x] `T8B.2`: Opaque standard/reinforcement meshes render through `THREE.BatchedMesh`; transparent meshes, spaces, edges, grid lines, GLB instances and previews keep their existing paths.
- [x] `T8B.3`: Incremental diff replacement works inside batches with `deleteGeometry`/`addGeometry`, lazy `optimize`, and capacity growth through `setInstanceCount`/`setGeometrySize`.
- [x] `T8B.4`: Batched `batchId` raycast results resolve back to semantic entity IDs; selection coloring, selection box, focus box and HUD mesh counts remain correct.
- [x] `T8B.5`: Browser smoke test + full validation + documentation.

## Browser smoke evidence

Using a live server and Orca embedded browser:

- Two opaque walls rendered through one `BatchedMesh` record (`instanceCount=2`, `multiDrawCount=2`) with no browser console errors.
- Raycast probes returned distinct `batchId` values and resolved to the correct two wall entity IDs.
- After a wall update commit, network capture showed `/render-plan-diff.bin?...&sinceRevision=2` rather than a full plan fetch.
- The incremental update preserved two active instances, recorded exactly the replaced wall storage (`deletedVertices=24`, `deletedIndices=36`) and inserted replacement geometry at a new batch range; stale geometry was not visible.
- Selection internals contained the expected batched-instance highlight entry.

## Verification

- `cargo fmt --check` — pass.
- `cargo clippy --workspace --all-targets -- -D warnings` — pass.
- `cargo test -p bimbo-server` — pass (9/9).
- `clients/viewer`: `npm run typecheck` — pass; `npm run build` — pass (existing Vite >500 kB chunk warning only).

## Notes / follow-ups

- Edge lines remain one object per mesh and are the next draw-call scaling bottleneck when edges are enabled.
- `InstancedMesh` optimization for repeated family assets, edge batching and smarter aspect-aware fit remain future scale/viewer work.
- Small smoke-model framing exposed that the existing fit calculation is not aspect-correct in narrow portrait viewports; this is unrelated to batching and should be fixed separately.
