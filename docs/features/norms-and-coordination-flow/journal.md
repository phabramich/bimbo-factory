# Журнал: инженерные нормы, задания на отверстия, чертёжный вид и усиление BIM flow

- **Статус:** `done`
- **Связанные коммиты:**
  - `bimbo-core`: `d348341` (расчёты инсоляции, КЕО, эвакуации и паркинга на pure-Rust BVH, чертёжный стиль SVG, углубление ведомостей/IFC и примыканий стен, доработки анализа планов и моста со Studio)
  - `bimbo-factory`: `33d6c87`, `158cab0` (синхронизация `vendor/bimbo-core`), финальный коммит этой задачи на `main`

## Что сделано

### `bimbo-core`
- **`bimbo-schema`**: уточнён допуск замкнутости контура (`BOUNDARY_TOL = 1e-4`), сохранены внутренние отверстия (`holes`) при трансформации контуров помещений.
- **`bimbo-engine`**:
  - добавлена классификация коллизий `StructuralArchitectural`, `ArchitecturalArchitectural`, `StructuralStructural`;
  - реализован модуль `norms` (`raycast`, `insolation`, `keo`, `fire`, `parking`) поверх 3D BVH: замер на 22-этажном доме Swiss Dwellings (6 802 сущности) в release — `0.58s` (`user 0.23s`);
  - расширены ведомости и фильтрация/пагинация, добавлены Т-образные и строгие L-образные вычеты примыканий стен.
- **`bimbo-render-plan`**: добавлены `IFCMATERIAL` / `IFCMATERIALLAYERSET`, свойства стен/помещений, fallback-геометрия для `MeshRef` и монохромный чертёжный стиль SVG (`SvgOptions.drafting`: CAD-штриховки, двойная рамка, штамп ГОСТ, стрелка севера, цепные размеры).
- **`bimbo-server` / `bimbo-mcp` / `bimbo-cli`**: добавлен расчёт норм (`/norms`, инструмент `check_norms`, команда `bimbo norms`) и флаг чертёжного SVG (`?style=drafting` / `--drafting`).
- **Studio Web UI**: обновлены панель анализа этажей (двустороннее подсвечивание без скачка камеры, вектор смещения, режимы «Наложение / Только А / Только Б», шаговое переключение этажей, поиск с затемнением, вкладка «Нормы»), переключатель «Чертёж» в 2D-плане и мост параметров (`repo`, `branch`, `mr`, `readonly=1`).

### `bimbo-factory`
- **`factory-vcs`**:
  - быстрые short-circuit-сравнения по `Arc::ptr_eq` / `PartialEq` в `diff` и `three_way_merge`, слияние `roots` и повторное разрешение `Space.boundaryWalls`;
  - миграция SQLite v4 с таблицей `opening_task` и операциями CRUD, поиск ветки по `workspace_doc_id`;
  - добавлены `RuleWaiver`, `NormsGateConfig`, `ReviewSource::CiNorm`, артефакты `NormsReport`/`NormsCsv` и безопасный декларативный генератор семейств `parametric_template_v1`.
- **`factory-gates`**:
  - учёт ухудшающихся коллизий (`worsenedClashes`), фильтры исключений (`waivers`), ширина коридоров и Гейт №5 (`norms`) для проверки инсоляции, КЕО, пожарной безопасности и паркинга.
- **`factory-server`**:
  - middleware защиты `main` от прямой записи со стороны Studio/REST при сохранении `GET` и read-only `/design`;
  - роуты заданий на отверстия (`/opening-tasks`), синхронизации ветки с `main` (`/branches/sync`), расчёта норм (`/norms`), чертёжного SVG (`?style=drafting`) и исключений (`/standards/waivers`);
  - добавлены `norms.json` и `norms-summary.csv` в пакет артефактов сборки (11 типов файлов в комплекте).
- **`factory-cli`**: добавлен MCP stdio сервер `bimbo-factory mcp` (12 инструментов в локальном режиме `--data-dir` или удалённом `--server`).
- **Factory Web UI**:
  - переключатель «Чертёж» на обзоре объекта (по умолчанию выключен) и ленивое превью чертежа в MR;
  - синхронизация ветки с `main`, передача параметров контекста в Studio (`readonly=1` для защищённых веток), бейдж шаблонных семейств;
  - вкладка «Отверстия» в MR, отчёт норм и кнопка «Исключить (Waiver)» в пайплайнах, раздел исключений в стандартах;
  - в 3D-вьювере MR: авто-масштабирование сетки и `camera.far`, клик-инспектор сущностей, фильтры дисциплин (`АР/КР/ИОС/Пом.`), разрез по X/Y/Z и 3D-линейка по 2 точкам.

## Проверки
- `bimbo-core`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (109/109), `pnpm typecheck && pnpm build`, Chromium `test-design.mjs` и `test-review.mjs` — пройдено на `d348341`.
- `bimbo-factory`: `./scripts/build-web.sh`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, Playwright `node web/scripts/test-delivery.mjs` — пройдено перед коммитом.
