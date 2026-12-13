# Scale Instrumentation & Benchmark Harness (Epoch 8D initial slice)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- Measure the real public path rather than isolated microbenchmarks: create document → compile batch intent → fetch full binary plan → edit one wall → fetch revision diff.
- Keep the harness dependency-free Node so it can run against any compatible server without changing the app runtime.
- Expose renderer draw calls in the existing HUD instead of adding a separate debug panel.

## Progress

- [x] HUD now reports `calls` in addition to meshes/instances/axes.
- [x] Added executable `clients/viewer/scripts/bench-scale.mjs`.
- [x] 10-wall smoke passed against a local server.
- [x] Smoke result: full 12,176 bytes; one-wall diff 1,396 bytes; ratio 0.1147.

## Verification

- `node --check clients/viewer/scripts/bench-scale.mjs` — pass.
- `clients/viewer`: `npm run typecheck` — pass.
- Local HTTP smoke through public endpoints — pass.

## Follow-ups

- Use hundreds/thousands of entities for baseline tables.
- Record draw calls in automated browser smoke before implementing family `InstancedMesh` deduplication.
