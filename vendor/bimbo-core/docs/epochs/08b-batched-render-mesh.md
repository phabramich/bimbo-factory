# Epoch 8B — Batched Opaque Render Meshes

Status: done

**Goal:** reduce viewer draw-call count on large models without breaking the Epoch 8A incremental synchronization contract.

## Scope

- Batch opaque, non-`Space` `RenderMesh` output into `THREE.BatchedMesh` records grouped by material profile:
  - standard architectural/structural material;
  - reinforcement/metal material.
- Keep transparent meshes and `Space` volumes as individual scene objects because correct transparency and very low opacity are more important than batching them.
- Preserve exact incremental behavior:
  - every batched geometry instance remains keyed by owner `entityId`;
  - diff application deletes/re-adds only geometry owned by affected entities;
  - buffer growth uses `setInstanceCount`/`setGeometrySize`;
  - deleted geometry storage is compacted lazily only when needed or when fragmentation becomes significant.
- Preserve semantic interactions:
  - raycast `batchId` resolves back to `entityId`;
  - click selection, focus box and selection highlight continue to work;
  - per-entity render color is stored as BatchedMesh instance color.
- Edges, grid lines, GLB family instances, previews and clash markers remain outside this slice.

## Non-goals

- Merging/batching edge lines.
- Instancing repeated GLB assets beyond the existing `InstanceMeshRef` path.
- Changing the server or binary wire format.
- Multi-material batching beyond the two existing opaque material profiles.

## Acceptance checks

- Full bootstrap and incremental diff both render batchable opaque meshes through `BatchedMesh`.
- Updating or deleting one entity does not rebuild unrelated entity geometry.
- Picking a batched face selects the semantic owner entity, not the whole batch.
- Selection remains visible and is restored correctly after selection changes or incremental replacement.
- Transparent meshes and spaces retain the previous individual-object rendering path.
