# Epoch 8A — Incremental `RenderPlan` Diffs by `touchedIds`

**Goal:** make live updates scale beyond small demo models by replacing the current “download and rebuild the entire binary `RenderPlan` on every WebSocket change” path with a revision-correct incremental path end-to-end:

1. `bimbo-render-plan` can render a **subset of entity IDs** using the same projection code and filters as the full plan.
2. `bimbo-server` exposes `GET /api/v1/docs/{docId}/render-plan-diff.bin?sinceRevision=N`, which:
   - reads a consistent snapshot + revision log slice in one engine lock;
   - verifies that revisions `N+1..=current` are continuous (otherwise `409 RENDER_DIFF_RESYNC_REQUIRED`);
   - collects all touched IDs from every revision;
   - expands them through dependency relations in both post-state and reconstructed pre-state (required for deletions, e.g. a deleted `Opening` must invalidate its host `Wall`);
   - returns a compact `BMBP` binary payload containing only replacement meshes/lines/instances plus `baseRevision` and `affectedEntityIds` metadata.
3. `clients/viewer` applies that diff incrementally: removes only scene objects owned by affected entity IDs, inserts their replacements, updates logical `lastPlan`, model tree, inspector, quantities, and clashes. Any gap, stale revision, oversized diff range, or parse/protocol problem falls back to the existing full reload.
4. Keep the full `/render-plan.bin` endpoint unchanged as the bootstrap/resync path.

**Canonical spec:** [../SPEC.md](../SPEC.md), [../VISION.md](../VISION.md), [../../AGENTS.md](../../AGENTS.md).

**Explicit non-goals for 8A:** `BatchedMesh` draw-call compaction, IFC import, WASM, parametric/Revit family generators, BRep. They remain in Epoch 8B+.

---

## Wire contract (`BMBP` diff extension)

The binary envelope remains `BMBP` version `1`: 12-byte little-endian prefix, 4-byte-aligned JSON header, then raw `f32`/`u32` buffers. The JSON header gains optional backward-compatible fields:

```json
{
  "docId": "demo",
  "revision": 42,
  "baseRevision": 39,
  "affectedEntityIds": ["wall:1", "open:door"],
  "bbox": null,
  "instances": [],
  "gridLines": [],
  "meshes": []
}
```

Semantics:

- `revision` is the server snapshot revision used to build the diff.
- `baseRevision` is the client revision supplied as `sinceRevision`.
- Every scene/render object whose `entityId` is in `affectedEntityIds` must be removed before inserting objects contained in the diff payload.
- If an affected entity has no replacement object (deleted, hidden by current storey/phase/layer filters, or non-renderable), removal without insertion is correct.
- `bbox` is allowed to describe only the diff payload and must not be treated as full-model bounds by incremental clients.

Diff generation is capped at **256 revisions**; larger gaps return `409` and use full resync. This avoids quadratic dependency reconstruction on long-offline clients.

---

## Task Plan

| Task | Scope | Size | Status |
|---|---|---|---|
| `T8A.1` | `bimbo-render-plan`: `build_render_plan_partial(model, opts, entity_ids)` reusing the exact full projection logic + unit test | M | done |
| `T8A.2` | `bimbo-render-plan`: backward-compatible BMBP metadata (`baseRevision`, `affectedEntityIds`) encoder/decoder + round-trip test | S | done |
| `T8A.3` | `bimbo-engine` + `bimbo-server`: consistent snapshot/log read, revision continuity check, pre/post dependency expansion, `/render-plan-diff.bin` + HTTP integration test | L | done |
| `T8A.4` | `clients/viewer`: typed diff fetch/merge, incremental viewport object ownership/removal/reinsertion, WS uses incremental path with full-resync fallback | L | done |
| `T8A.5` | Verification (`cargo fmt/clippy/test`, `pnpm typecheck/build`), journal + roadmap update | S | done |

## Acceptance checks

- Moving one wall in a multi-entity model produces a diff whose affected IDs include that wall but not unrelated catalog/spatial entities.
- Deleting an opening produces an empty replacement for the opening and still invalidates/rebuilds its host wall.
- Missing/non-contiguous revision history or `sinceRevision > current` returns `409 RENDER_DIFF_RESYNC_REQUIRED`.
- Full bootstrap `/render-plan.bin` output is byte-compatible with the existing `BMBP` v1 parser.
- Viewer hotkeys/tools and selection continue to work after incremental updates.
