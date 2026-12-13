# Basic SketchUp-Style Toolset & Binary `RenderPlan` (Epoch 7)

Status: done
Branch: `feature/core-v05-38-entities`

## Decisions

- **`MoveEntity` (`stretchConnected: true`) + `PushPullEntity`** реализованы в `bimbo-intents`: вместо скрытого constraint-solver в БД примыкающие стены (в пределах `1e-3` м) растягиваются в той же атомарной `PatchTransaction`, откатываются одним `undo`.
- **Бинарный формат `BMBP` v1** (`crates/bimbo-render-plan/src/binary.rs`, `GET /api/v1/docs/{id}/render-plan.bin`): 12-байтный заголовок + выровненный по 4 байтам JSON-дескриптор + плотные little-endian `f32`/`u32` буферы. В браузере парсится zero-copy (`new Float32Array(buffer, offset, count)`), без JSON-парсинга миллионов чисел; MSRV 1.82 сохранён (`% 4` / `% 3` вместо `.is_multiple_of`).
- **Жёсткая изоляция инструментов:** все 8 базовых инструментов в `clients/viewer/src/tools/` (`Select`, `Wall`, `Opening`, `Polygon`, `Move`, `Push/Pull`, `Place`, `Tape`) **не импортируют** `three`, `viewport.ts` или `api.ts` — работают исключительно через `window.bimbo` (`registerTool`, `commit`, `undo`, `redo`, `pickEntity`, `pickPoint`, `setPreview`, `setPreviewLines`, `showStatus`). Любой пользовательский вайбкоженный инструмент подключается точно так же.

## Progress

- [x] `T7.1`: `MoveEntity` (со `stretchConnected`) + `PushPullEntity` + unit-тесты в `bimbo-intents` (`20/20`).
- [x] `T7.2`: `encode_render_plan_binary` / `decode_render_plan_binary` (`BMBP` v1) + HTTP `/render-plan.bin` + MSRV 1.82 фикс (`binary.rs`).
- [x] `T7.3`: Zero-copy `fetchRenderPlanBinary` в `api.ts` + реестр инструментов `registerTool`/`setActiveTool`/`listTools`/`onSelectionChange`/`setPreviewLines`/`showStatus` в `sdk.ts`.
- [x] `T7.4`: 8 базовых SketchUp-инструментов в `clients/viewer/src/tools/` + компактный нижний тулбар с хоткеями (`V/W/O/S/M/P/F/T`) и контекстными опциями.
- [x] `T7.5`: Полная проверка + журнал + коммит.

## Verification

- Rust workspace: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` — **79 passed, 0 failed** (`schema` 11, `engine` 7, `intents` 20, `render-plan` 14, `server` 9, `mcp` 6, `cli` E2E 12).
- `clients/viewer`: `pnpm typecheck` (`tsc --noEmit`) + `pnpm build` (`vite build`, 435 ms, 22 modules, 169.4 kB gzip) — pass.
- Аудит импортов `clients/viewer/src/tools/`: 0 прямых зависимостей на `three`/`viewport`/`api`; `println!` в библиотеках и `bimbo-mcp` = `CLEAN`.
