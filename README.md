# BIMbo Design Factory (`bimbo-factory`)

**Фабрика проектирования для строительства поверх канонического BIM-движка [`bimbo-core`](vendor/bimbo-core).**

Каждый объект строительства здесь — это отдельный BIM-репозиторий со своей историей коммитов, живыми ветками, 3-way merge на уровне сущностей и автоматическими Merge Request гейтами:

- **Два уровня истории без конфликта «Git vs реалтайм»:**
  - **Живая ветка (`BimEngine` workspace):** открывайте любую ветку в браузере в **BIMbo 3D Studio** (`/studio/?doc=...`), подключайте агентов через MCP и редактируйте модель в реальном времени по WebSocket с `undo/redo`.
  - **Иммутабельный Commit DAG (`factory-vcs`):** фиксируйте логические чекпоинты в контент-адресуемых блобах (`SHA-256` канонического JSON каждой из 38 BIM-сущностей). Ветка `main` защищена и принимает изменения только через Merge Request.
- **Семантический 3-way Merge:** слияние по `EntityId` и хешам сущностей вместо текстовых строк, с визуальным разрешением конфликтов (`Target / Source / Delete`).
- **4 уровня Merge Request гейтов (`factory-gates`):**
  1. **BIMbo Schema Compiler** — жёсткая проверка инвариантов модели (`validate_model`).
  2. **3D BVH Delta Clashes** — только *новые* пересечения ОВ/ВК/АР/КР, внесённые этим MR (`detect_clashes`).
  3. **Корпоративные стандарты (Standards-as-Code)** — высота этажей, ширина коридоров, минимальные площади комнат, связность сетей MEP, `check_model`.
  4. **AI-ревью и ТЭП-контроль** — продуктовая оценка (`GFA`, жилая, МОП, коэффициент `K1`) и **dry-run проверенные авто-фиксы в 1 клик** (плюс опциональный OpenAI-compatible LLM).
- **Zero-deploy 3D MR Review Viewport (`web/`):** по одной кнопке открывается интерактивный 3D Diff (`Добавлено` / `Изменено` / `Призрак «было»` / `Удалено`), разрез по `Z`, 3D-пины замечаний с перелётом камеры и выгрузкой `IFC 4.3`, `GLB` и `2D SVG`.

---

## Быстрый старт

Репозиторий самодостаточен: актуальный снимок `bimbo-core` подключён через `git subtree` в `vendor/bimbo-core/` и не требует соседней папки `../bimbo-core`.

### 1. Сборка веб-приложений (Factory Web UI + BIMbo 3D Studio)

```bash
./scripts/build-web.sh
```

*(Либо вручную: `cd web && pnpm install && pnpm typecheck && pnpm build` и `cd vendor/bimbo-core/clients/viewer && pnpm install && pnpm build`.)*

### 2. Запуск сервера и демо «ЖК Речной — Секция 1»

```bash
cargo run -p factory-cli -- serve --seed-demo
```

Откройте в браузере **`http://127.0.0.1:4100/`**:
- Репозиторий **`jk-rechnoy` («ЖК Речной — Секция 1»)** уже содержит ветку `main` и два открытых Merge Request:
  - **MR !1 (`feat/level3-and-mep`)**: надстройка 3-го этажа и трасса вентиляции с **1 новой 3D-коллизией** и **3 нарушениями стандартов** (для всех блокеров доступны авто-фиксы в 1 клик + пин от ГИПа).
  - **MR !2 (`opt/spacious-apartments`)**: продуктовый вариант с расширенными гостиными (`+6.0 м²` жилой, `+0.016 K1`), не конфликтующий с MR !1.
- На вкладке **«Ветки и Workspaces»** нажмите **«Открыть в 3D Studio ↗»**, чтобы редактировать любую ветку в живом 3D-редакторе (`/studio/?doc=...`).

---

## CLI и подключение LLM

```bash
# Список репозиториев и MR через CLI
cargo run -p factory-cli -- repos
cargo run -p factory-cli -- branches jk-rechnoy
cargo run -p factory-cli -- mrs jk-rechnoy
cargo run -p factory-cli -- mr-check jk-rechnoy 1
```

Опциональное подключение внешнего LLM для расширенного AI-ревью (если ключи не заданы, работает детерминированный инженерно-продуктовый критик):

```bash
export FACTORY_LLM_API_KEY="sk-..."   # или OPENAI_API_KEY
export FACTORY_LLM_BASE_URL="https://api.openai.com/v1"
export FACTORY_LLM_MODEL="gpt-4o-mini"
```

---

## Проверки и документация

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-web.sh
```

### Обновление `bimbo-core` (`git subtree`)

`bimbo-core` остаётся отдельным репозиторием и вендорится только для чтения в `vendor/bimbo-core/`. Для подтягивания новых коммитов из upstream запустите:

```bash
./scripts/sync-bimbo-core.sh                          # ветка feature/core-v05-38-entities (по умолчанию)
./scripts/sync-bimbo-core.sh main                     # или другая ветка/тег
cargo test --workspace && ./scripts/build-web.sh
```

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — архитектура двухуровневой модели и крейтов
- [docs/ROADMAP.md](docs/ROADMAP.md) — дорожная карта после MVP (`clone/push/pull`, генеративная фабрика вариантов, `kulman` и GitLab)
- [docs/README.md](docs/README.md) — система ведения журналов (перенесена из `kulman-all-in-one`)
- [docs/features/mvp-design-factory/journal.md](docs/features/mvp-design-factory/journal.md) — журнал реализации MVP
