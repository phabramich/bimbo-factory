# Incremental `RenderPlan` Diffs (Epoch 8A)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- **Diff identity is entity ownership, not mesh identity.** `RenderMesh`, `RenderLine` and `InstanceMeshRef` already carry `entityId`; viewer replacement removes every scene object owned by each affected entity, including multi-mesh curtain walls, mixed mesh/line output and GLB/fallback family instances.
- **Server is authoritative for invalidation.** The endpoint unions touched IDs across the exact revision range and expands them with `dependent_entity_ids` in both post-state and reconstructed pre-state. This covers deletion-only relationships (for example deleted `Opening` -> host `Wall`) and undo/redo as ordinary append-only revisions.
- **Snapshot and log tail are read in one engine lock** via `snapshot_with_revision_log_since`, avoiding a race where separate reads straddle another commit.
- **`BMBP` remains v1 and backward-compatible.** Full `/render-plan.bin` payloads omit diff metadata. Diff payloads add optional JSON-header `baseRevision` and `affectedEntityIds`; `bbox` is explicitly `null` in diffs so clients cannot mistake partial bounds for model bounds.
- **Incremental sync is opportunistic with full fallback.** Any HTTP 409/non-contiguous history, malformed diff, stale base revision, filter/bootstrap state, or transport failure uses the existing full binary reload.

## Progress

- [x] `T8A.1`: `build_render_plan_partial` shares the full projection implementation and filters output by a `BTreeSet<EntityId>`; unit test proves unrelated walls are excluded.
- [x] `T8A.2`: BMBP encoder/decoder now round-trips optional `baseRevision` + `affectedEntityIds` metadata while preserving full-payload compatibility.
- [x] `T8A.3`: `GET /api/v1/docs/{doc}/render-plan-diff.bin?sinceRevision=N` (plus legacy `/api` alias) implements continuity validation, 256-revision cap, pre/post dependency reconstruction and binary diff emission.
- [x] `T8A.4`: viewer parses typed BMBP diffs, tracks object ownership in the scene, applies surgical delete/reinsert updates, keeps selection/HUD bounds current, consumes WS `invalidatedIds`, and falls back to full sync on any diff failure.
- [x] `T8A.5`: integration coverage includes update diff, wall deletion, undo-as-diff, opening deletion invalidating host wall, missing `sinceRevision` (400), and non-continuous/future revision (409).

## Verification

- `cargo fmt --check` — pass.
- `cargo clippy --workspace --all-targets -- -D warnings` — pass.
- `cargo test -p bimbo-render-plan -p bimbo-engine -p bimbo-server` — pass (`render-plan` 15/15, `engine` 7/7, `server` 9/9).
- `clients/viewer`: `npm run typecheck` — pass; `npm run build` — pass (Vite production build; existing >500 kB chunk warning only).

## Notes / follow-ups

- Epoch 8A is only the incremental-render slice. `BatchedMesh`, WASM, IFC import/parametric families and BRep remain Epoch 8B+ work.
- Diff reconstruction intentionally walks inverse patches backward and is capped at 256 revisions; long-offline clients use full resync by design.
