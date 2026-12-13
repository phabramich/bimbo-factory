# Epoch 8C — Batched Edge Lines & Aspect-Correct Fit

Status: done

**Goal:** remove the next viewer scaling bottleneck after opaque mesh batching: one `LineSegments` draw call per render mesh edge overlay.

## Scope

- Pack all generated mesh edges into one dynamically updated `LineSegments` position buffer.
- Preserve incremental ownership:
  - edge ranges remain keyed by owner `entityId`;
  - diff deletion zeroes/deactivates only owned ranges;
  - insertion appends replacement vertices;
  - storage is compacted lazily and grown geometrically.
- Keep edge picking irrelevant (edges were never semantic pick targets); mesh/GLB picking remains unchanged.
- Correct perspective and orthographic fit distance for narrow viewports by accounting for horizontal FOV/aspect.

## Non-goals

- Per-edge color or semantic picking.
- GPU line tessellation/thickness.
- Family asset `InstancedMesh` deduplication.

## Acceptance checks

- Edges remain visible after full bootstrap and incremental updates.
- Updating one entity replaces only its edge range in the packed buffer; unrelated mesh geometry is not rebuilt.
- Viewer renders without console errors.
- Narrow portrait viewport fit frames the model instead of leaving most of it outside the horizontal view.
