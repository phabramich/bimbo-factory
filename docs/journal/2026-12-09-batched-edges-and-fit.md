# Batched Edge Lines & Aspect-Correct Fit (Epoch 8C)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- **Edges are a visualization overlay, not semantic scene objects.** They are not pickable, so they can be packed into one dynamic position buffer without needing per-instance raycast metadata.
- **Incremental ownership is still mandatory.** Each edge range is recorded by entity ID. Diff removal turns its vertices into degenerate zero-length segments, insertion appends replacement vertices, and lazy compaction reclaims holes only when fragmentation or capacity requires it.
- **One shared line material** preserves the previous visual style (`#0f172a`, opacity `0.45`) while reducing edge rendering to a single draw call.
- **Fit must account for aspect ratio.** Perspective distance now uses both vertical and horizontal FOV; orthographic half-height is expanded in narrow viewports.
- **SDK-originated commits are incremental hints.** `commit`, `undo` and `redo` now call refresh with an explicit model-change hint, so local tool edits use the diff endpoint immediately instead of depending on WS timing. External changes still use WS `invalidatedIds`.

## Progress

- [x] Packed all mesh edge overlays into one dynamic `LineSegments` buffer.
- [x] Added owner-keyed incremental edge replacement, zero-length deletion, compaction and geometric capacity growth.
- [x] Kept Epoch 8B mesh batching intact; mesh and edge incremental paths now operate independently by entity ownership.
- [x] Corrected aspect-aware perspective/orthographic fit.
- [x] Browser smoke: updated viewer loaded live revision 3, meshes/edges visible, zero console errors.

## Verification

- `cargo fmt --check` — pass.
- `cargo clippy --workspace --all-targets -- -D warnings` — pass.
- `cargo test -p bimbo-server` — pass (9/9).
- `cargo build -p bimbo-cli` — pass.
- `clients/viewer`: `npm run typecheck` — pass; `npm run build` — pass (existing Vite >500 kB chunk warning only).

## Notes / follow-ups

- Edge compaction copies only packed line vertices, not mesh geometry; it is bounded by edge complexity rather than full BIM entity state.
- Remaining scale work: repeated-family `InstancedMesh` deduplication, optional edge-less far LOD, render-plan streaming/chunking and large-model benchmarks.
