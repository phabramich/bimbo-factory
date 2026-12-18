# Оптимизация производительности, тесселяции и рендеринга (BMBP v2 + BatchedSceneRenderer)

## Задача
Ускорить открытие, передачу и 3D-отрисовку крупных BIM-моделей (на примере 22-этажной Swiss Dwellings с ВК: 11 291 сущность) в `bimbo-core` и `bimbo-factory` без смены канонического формата модели и без потери точности экспорта IFC/GLB.

Этапы:
- **0. Замеры:** воспроизводимый скрипт [scripts/bench-perf.mjs](../../../scripts/bench-perf.mjs) и фиксация baseline.
- **1Б. Сервер:** gzip-сжатие, лимит импорта, пакетный `load_model`, bounded LRU-кеши (`CommitModel`, `ReviewSnapshot`, `BMBP`), `ETag`/`immutable`, `spawn_blocking`, компактный `MR diff`, лёгкий WS `Subscribe { light: true }`.
- **1В. Геометрия:** индексирование вершин в `MeshBuilder`, гладкие нормали, `GeometryQuality::{Interactive, Review, Export}`, оптимизация `MepNode`/`MepSegment`.
- **1А. Клиент:** отключение `EdgesGeometry` на `MepNode`/`MepSegment` с семантическим снэппингом осей/узлов, `forceSinglePass` + прозрачные `BatchedMesh`, починка `deleteInstance` vs `deleteGeometry`, render-on-demand в Studio, развязка старта и гонки WS; ленивые `baseOnly`/`headOnly` и пул материалов в Factory MR.
- **2А. Транспорт:** BMBP v2 (шаблоны + бинарные инстансы `templates[]` / `instances[]`, `u16`-индексы, обратная совместимость с BMBP v1) и инкрементальная загрузка MR (сначала изменения + зависимости, контекст по требованию из иммутабельного кеша).
- **2Б. Общий рендерер:** тонкое переиспользуемое ядро `BatchedSceneRenderer` поверх `THREE.BatchedMesh` для Studio и Factory MR.

## Сейчас
- Статус: done
- Итог: реализованы и проверены все этапы, включая развёртывание с обеими тестовыми моделями.
- Открыто: нет

## Ход работы
- 2026-12-14 — Зафиксирован план после архитектурного ревью и A/B-проверок на Swiss Dwellings (`bimbo-core@b8df990`, `bimbo-factory@ec7e427`).
- 2026-12-14 — **Этап 0 (baseline)** снят на `127.0.0.1:4100` скриптом `scripts/bench-perf.mjs` (сырые данные `/tmp/bimbo-perf-baseline.json`):
  - `swiss MR !1 (compact+preview)`: `2 230 400 B` wire/raw, `158.2 ms` cold / `136.4 ms` warm, без gzip/ETag.
  - `swiss MR !1 base BMBP`: `15 036 452 B` (v1, `155 820` tri, `6 104` мешей), `72.2 ms` cold / `68.2 ms` warm.
  - `swiss MR !1 head BMBP`: `87 043 056 B` (v1, `981 096` tri, `11 681` мешей, header `5 363 364 B`), `158.0 ms` cold / `155.0 ms` warm.
  - `swiss Studio vk-1 BMBP`: `87 043 084 B`, `101.8 ms` cold / `107.2 ms` warm.
  - Chromium MR !1: API `104.89 MB` (4 запроса), diff-кадр `t=1981 ms` / `6 099` draw calls / `67.20 MB` GPU upload / `348 MB` heap; с контекстом `18 305` draw calls (`303 ms`/кадр, `82.20 MB` upload).
  - Chromium Studio `vk-1`: первый кадр `t=1774 ms` (`148 ms`), `4 084` regular + `2` multi draw calls, `102.14 MB` GPU upload, `310 MB` heap, `2` idle-кадра/сек (непрерывный RAF), WS snapshot `3 519 308 B`, `28` API-запросов (`90.57 MB`, дубли `summary/clashes/coordination/quantities/branches` ×2, `query` ×15).
- 2026-12-15 — **Реализация этапов 1В + 1Б + 1А + 2А + 2Б:**
  - `bimbo-render-plan`: `GeometryQuality::{Interactive, Review, Export}` (экспорт IFC/GLB остался `Export`), дедупликация вершин и индексированный `MeshBuilder`, гладкие нормали сфер/труб, инстансинг шаблонов (`UnitSphere`, `UnitCylinder`, `UnitBox`) для `MepNode` и прямых `MepSegment` (`Circle`, `Pipe`, `Rect`, `HollowRect`, включая изоляцию), BMBP v2 (`u16`/`u32` индексы, таблица строк, бинарные `transforms`/`aabbs`, обратная совместимость с v1).
  - `bimbo-server`: zero-dep gzip-мидлварь (`flate2`, `Compression::fast()`), bounded LRU `BinaryPayloadCache` (64 МБ) с `ETag`/`304`/pre-gzip, `v=2`/`quality`, `spawn_blocking` + семафор, `DefaultBodyLimit` 64 МБ на `/import`, лёгкий WS `Subscribe { light: true } -> Subscribed`.
  - `clients/viewer`: общие `render/bmbp.ts` (v1+v2) и `render/batchedScene.ts` (`BatchedSceneRenderer`: непрозрачные и прозрачные `BatchedMesh` с `forceSinglePass: true`, refcounted `deleteInstance` для шаблонов, `spacesRoot`, clipping/raycast), отключение `EdgesGeometry` на `MepNode`/`MepSegment` + семантический снэппинг осей/узлов в `SnapIndex`, render-on-demand в Studio, развязка старта и гонки WS.
  - `factory-vcs` + `factory-server`: пакетная загрузка `load_model_arc` (чанки по 500) + LRU-кеш 16 коммитов, `parent` на diff-элементах и `SemanticDiff::to_compact()`, bounded LRU `ReviewSnapshotCache` (8) + `BinaryPayloadCache` (96 МБ), gzip-мидлварь, `ETag` + `Cache-Control: immutable` на коммитных BMBP, `scope=changes|context|full` + `v=2`/`quality` в MR, `spawn_blocking` + семафор, `DefaultBodyLimit` 64 МБ на `POST /repos`.
  - `bimbo-factory/web`: перевод `diffViewport.ts` на общий `BatchedSceneRenderer` (дедупликация `three` в `vite.config.ts`), инкрементальная загрузка MR `scope=changes` + ленивый иммутабельный контекст из `/commits/{base}/render-plan`, ленивые `baseOnly`/`headOnly`, объединение рамок отверстий в 1 `InstancedMesh`.
- 2026-12-15 — **Проверки и финальные замеры «До vs После» (`/tmp/bimbo-perf-final.json`):**
  - `bimbo-core`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (`125/125`), `pnpm typecheck && pnpm build`, Chromium `test-review.mjs` + `test-coordination.mjs` — всё пройдено.
  - `bimbo-factory`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (`36/36`), `./scripts/build-web.sh`, Chromium `test-delivery.mjs` — всё пройдено.
  - **Swiss Dwellings MR !1 (`vk-1`):** трафик при открытии `104.89 МБ → 1.17 МБ` (**89.4×**), `head changes` BMBP v2 `570 КБ` (`tmpl=2, inst=5 558`, warm `2.5 мс`), первый кадр `933 → 429 мс`, draw calls diff `6 099 → 6` (`1 мс`), с контекстом `18 305 → 8` (`13 мс`), GPU upload `67.2 → 1.19 МБ` (с контекстом `82.2 → 13.45 МБ`), JS heap `348 → 27.5 МБ`, ошибок `0`.
  - **Swiss Dwellings Studio (`vk-1`):** трафик при старте `90.57 МБ → 2.75 МБ` (**33.0×**), `render-plan.bin` v2 `2.11 МБ` (warm `2.9 мс`), первый кадр `1 774 → 1 045 мс`, draw calls `4 085 → 6` (`2 мс`), GPU upload `102.14 → 13.00 МБ`, JS heap `310 → 84.1 МБ`, idle `2 → 0` кадров/с, WS приветствие `3 519 308 → 74 Б`, ошибок `0`.
- 2026-12-15 — **Проверка на удалённом стенде:**
  - Кросс-собран статический бинарник `x86_64-unknown-linux-musl` (`bimbo-factory`, 26 МБ) через `zig cc`.
  - Развёрнуты Factory, Studio и согласованный снимок двух демонстрационных проектов. На прокси увеличен лимит импорта до 64 МБ и сохранены заголовки кеширования.
  - Проверен живой прогон `scripts/bench-perf.mjs` по публичному HTTPS/WSS: MR !1 `1.17 МБ`, `6`/`8` draw calls (`1`/`10 мс`), Studio `2.53 МБ`, `6` draw calls (`2 мс`), WS `74 Б`, `0` ошибок, память сервиса `332.7 МБ` (пик `362 МБ`, `1.2 GiB` свободно).
