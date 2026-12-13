# Interop (glTF 2.0 & IFC 4.3), `bimbo schema` & `window.bimbo` Micro-SDK (Epoch 6)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- Pure-Rust экспортёры `export_render_plan_to_glb` и `export_model_to_ifc43` реализованы в `bimbo-render-plan` без единого нового внешнего крейта.
- `.glb` автоматически переводит Z-up `(x, y, z)` → glTF Y-up `(x, z, -y)` с сохранением CCW-ориентации, дедупликацией PBR-материалов и именованными узлами (`entityId`, `extras`).
- `IFC4X3_ADD2` генерирует детерминированные 22-символьные IFC Base64 GlobalId (или сохраняет `external_ref.ifc_guid`), полную пространственную иерархию и `IFCPOLYGONALFACESET` из `RenderPlan`.
- В `clients/viewer` добавлен `window.bimbo` микро-SDK (`sdk.ts`) для вайбкодинга инструментов (`plan`, `commit`, `undo`, `redo`, `query`, `inspect`, `clashes`, `quantities`, `pickEntity`, `pickPoint`, `setPreview`, `clearPreview`) при сохранении чистого read-only UI вьюера.
- Зафиксированы решения по геометрическому «прилипанию» через интент (`stretchConnected`) и параметрическим/Revit-семействам в [../VISION.md](../VISION.md).

## Progress

- [x] `T6.1`: `crates/bimbo-render-plan/src/glb.rs` + unit-тест.
- [x] `T6.2`: `crates/bimbo-render-plan/src/ifc.rs` + unit-тест.
- [x] `T6.3`: HTTP `/export.glb` и `/export.ifc`, CLI `bimbo schema <out_dir>`, `bimbo export-glb`, `bimbo export-ifc` + E2E.
- [x] `T6.4`: `clients/viewer/src/sdk.ts` (`window.bimbo`) + `pickEntity`/`pickPoint`/`setPreview` в `viewport.ts`.

## Verification

- `clients/viewer`: `pnpm typecheck` + `pnpm build` — pass.
- Rust workspace: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` — **75 passed, 0 failed**.
