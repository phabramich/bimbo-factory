# Thin Live 3D Viewer (Epoch 1) & BIM-as-OS Vision

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- Зафиксировали концепцию **BIM-as-OS** в [../VISION.md](../VISION.md) и завели лаб-журнал в `docs/journal/`.
- Вьюер (`clients/viewer`) — чистый TypeScript + Vite + Three.js (**Z-up**, без React/фреймворков), строго read-only потребитель `RenderPlan` + `/api/assets/:sha256` + WS `/ws`.
- `bimbo serve --viewer-dir <path>` раздаёт собранный `clients/viewer/dist` с того же порта, сохраняя JSON 404 для неизвестных `/api/*` роутов.

## Progress

- [x] `T1.1`: `tower-http` `fs` + `build_router_with_viewer` / `serve_with_viewer` + `--viewer-dir` в CLI + тест `static_viewer_serves_index_and_api_404`.
- [x] `T1.2`: Z-up Three.js viewport (`meshes`, `EdgesGeometry`, `GLTFLoader` с кэшем по `sha256` + wireframe fallback, `gridLines`, `spaces`, clash-маркеры, raycast picking, Persp/Ortho, Fit/Iso/Top/Front).
- [x] `T1.3`: Live WS-подписка с авто-переподключением, дерево сущностей, фильтры по этажам и 4D-фазам, тогглы Spaces/Grid/Rebar/Clashes/Edges, инспектор + JSON, блок Quantities/ТЭП, кликабельные коллизии, модалка 2D SVG.
- [x] `T1.4`: `pnpm typecheck`, `pnpm build`, `cargo fmt/clippy/test` (72/72).

## Verification

- `clients/viewer`: `pnpm typecheck` (`tsc --noEmit`) + `pnpm build` (`vite build`) — pass
- Rust workspace: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` — **72 passed, 0 failed**.
