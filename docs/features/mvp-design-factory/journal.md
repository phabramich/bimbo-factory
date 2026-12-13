# MVP BIM Design Factory (`bimbo-factory`)

## Задача
Создать отдельный R&D-репозиторий **BIM Design Factory** поверх движка `bimbo-core` (без модификации `bimbo-core`), объединяющий:
- модель репозитория, веток и иммутабельного DAG коммитов на уровне канонических BIM-сущностей (не текстовый diff Git);
- живые workspace-документы для каждой ветки с возможностью править модель в BIMbo 3D Studio в реальном времени или через MCP и затем фиксировать коммиты;
- Merge Request с жёсткими CI-гейтами (схема, 3D BVH delta-коллизии, корпоративные стандарты, ТЭП-дифф), AI-критиком с dry-run-проверенными авто-фиксами и zero-deploy 3D Diff & Pin вьювером;
- перенос системы журналирования и шаблонов/скриптов PR/MR из `kulman-all-in-one` после прохождения проверок MVP.

Источники: устное ТЗ и архитектурный брейншторм с Филом (2026-12-13), `../bimbo-core/docs/SPEC.md`, `../kulman-all-in-one/docs/README.md`.

## Сейчас
- Статус: `done`
- Итог / следующий шаг: MVP реализован и проверен (`cargo fmt/clippy/test`, `pnpm typecheck/build`, live HTTP smoke test). Следующий шаг — живая демонстрация демо-сценария «ЖК Речной» и старт Phase 2 (локальный `clone/push/pull`) или Phase 3 (параллельная генерация вариантов по ТЗ) из [docs/ROADMAP.md](../../ROADMAP.md).
- Открыто: нет блокеров; LLM-критик работает в детерминированном режиме по умолчанию и автоматически подключает OpenAI-compatible API при наличии `FACTORY_LLM_API_KEY` / `OPENAI_API_KEY`.

## Ход работы
- 2026-12-13 — Зафиксирована архитектура двухуровневой истории (Figma Branches + Dolt/Git): каждая ветка хранит живой документ `BimEngine` (`ws:{slug}:{sanitized_branch}`) для live-правок в Studio/MCP, а `commit` фиксирует иммутабельный контент-адресуемый снимок (`entity_blob` по SHA-256 канонического JSON + `commit_obj` DAG). Это снимает конфликт между реалтайм-редактированием и строгим ревью.
- 2026-12-13 — Принято решение не привязываться к текстовому diff Git, а реализовать 3-way merge на уровне `EntityId` и SHA-256 сущностей (`factory-vcs`) с переходом к LCA по DAG и разрешением конфликтов `TakeOurs` / `TakeTheirs` / `Delete`.
- 2026-12-13 — Разделены маршруты: API `bimbo-server` смонтировано на `/api/v1/*`, `/api/assets/*`, `/ws`, `/health`, Studio раздаётся на `/studio/`, а все ручки Factory вынесены в `/factory/api/v1/*` с ассетами Web UI в `/factory-assets/*`. Имена веток со слешами (например `feat/level3-and-mep`) передаются в JSON/query, а не в path segments.
- 2026-12-13 — Реализованы 4 гейта (`factory-gates`): компилятор схемы (`validate_model`), delta 3D BVH коллизии (`detect_clashes`), корпоративные стандарты (`StandardsConfig`) и AI/ТЭП-ревьювер. Каждый `suggestedIntent` проверяется через `compile_intent` + `apply_patch` + `validate_model` (а для коллизий — ещё и повторным `detect_clashes`), прежде чем попасть в тред.
- 2026-12-13 — Реализовано демо «ЖК Речной — Секция 1» (`jk-rechnoy`): `main` (2 этажа, 0 коллизий, 0 нарушений), `MR !1` (`feat/level3-and-mep`: 1 новая 3D-коллизия ОВ×колонна + 3 нарушения стандарта, все с рабочими авто-фиксами в 1 клик + комментарий ГИПа) и `MR !2` (`opt/spacious-apartments`: ортогональные правки планировок, `+6.0 м²` жилой площади, `+0.016 K1`, чисто мержится даже после `MR !1`).
- 2026-12-13 — Проверки:
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`: пройдено без предупреждений.
  - `cargo test --workspace`: пройдено 6/6 тестов (3 в `factory-vcs`, 1 в `factory-gates`, 2 E2E-теста в `factory-server`, включая полный цикл `seed -> MR #1 fail -> apply-all-fixes -> merge MR #1 -> merge MR #2 -> IFC/GLB/SVG` и 3-way merge conflict/resolution).
  - `web`: `pnpm install`, `pnpm typecheck`, `pnpm build` (Three.js Z-up 3D Diff/Ghost/Clip/Pins viewport + UI) пройдены без ошибок.
  - Live HTTP smoke test (`bimbo-factory serve --seed-demo` на порту 4199 / 4197): подтверждены `200 OK` на `/`, `/studio/`, `/factory/api/v1/health`, `/factory/api/v1/repos`, `/api/v1/docs`, `/factory/api/v1/repos/jk-rechnoy/mrs/1`, `/mrs/2` и `/render-plan`.
- 2026-12-13 — Перенесена система ведения журналов, шаблоны PR/MR (`.github/pull_request_template.md`, `.gitlab/merge_request_templates/Default.md`) и `scripts/mr-context.sh` из `kulman-all-in-one`.
- 2026-12-13 — Проведено внутреннее ревью MVP и исправлены ключевые пробелы:
  - **Merged Results Pipeline (`state.rs`, `routes.rs`):** открытые MR без 3-way конфликтов теперь оценивают `target -> three_way_merge(lca, target, source)`, а не изолированный `source`. Это ловит кросс-веточные 3D-коллизии и исключает ложные удаления после merge соседних MR. Добавлен эндпоинт `GET /mrs/{number}/render-plan?side=base|head`.
  - **Защита живого workspace (`apply_thread_fix` / `apply_all_fixes`):** добавлена проверка `branch_dirty_status` (409 `WORKSPACE_DIRTY` при наличии незакоммиченных правок в Studio, если не передан `force: true`) + предупреждающий баннер на странице MR.
  - **Ревью-гейты и жизненный цикл MR/веток:** открытые `Blocker`-треды ревьюверов (`Human`) блокируют merge (`409 MERGE_BLOCKED_BY_THREADS`); `sync_bot_threads` сохраняет статус `Resolved` у advisory-тредов `aiReviewer` при неизменном теле комментария; добавлены запрет дубликатов открытых MR на ту же пару веток (`409 ALREADY_EXISTS`), закрытие/переоткрытие MR (`POST /mrs/{number}/status`) и удаление не-protected веток (`DELETE /branches`).
  - **Демо и 3D-вьюпорт (`demo.rs`, `diffViewport.ts`, `mr.ts`):** убрано фоновое предупреждение `MEP_OPEN_FREE_END` на `main` (MR #2 теперь целиком `pass`); в `DiffViewport` добавлен отдельный `headOnlyGroup` с реальными материалами модели, а переключение `3D Diff / Стало / Было` больше не пересобирает сцену и не сбрасывает камеру.
  - **Повторная проверка:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**9/9 тестов пройдено**, включая новые E2E на кросс-веточную коллизию в Merged Results, `WORKSPACE_DIRTY`, human `Blocker` и жизненный цикл MR/веток), `cd web && pnpm typecheck && pnpm build` — всё зелёное.
