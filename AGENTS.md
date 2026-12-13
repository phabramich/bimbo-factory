# AGENTS.md — правила работы с `bimbo-factory`

Этот репозиторий развивает **BIM Design Factory** поверх вендоренного [`vendor/bimbo-core`](vendor/bimbo-core) (через `git subtree`, upstream — отдельный репозиторий `bimbo-core`) и использует правила журналирования и работы с PR/MR, перенесённые из `kulman-all-in-one`.

## Карта репозитория

| Путь | Назначение |
|---|---|
| `crates/factory-vcs/` | Контент-адресуемая BIM VCS поверх `bimbo-schema`: блобы сущностей, DAG коммитов, ветки, семантический diff, LCA и 3-way merge, MR и треды ревью с 3D-якорями. |
| `crates/factory-gates/` | Инженерный CI и AI-ревью: `TepDiff`, delta 3D BVH коллизии (`detect_clashes`), корпоративные стандарты (`StandardsConfig`), AI-критик и dry-run проверка `suggestedIntent`. |
| `crates/factory-server/` | Единый Axum-сервер: `bimbo-server` (`/api/v1/*`, `/ws`), Factory API (`/factory/api/v1/*`), живой редактор BIMbo 3D Studio (`/studio/`), Web UI (`/`) и демо «ЖК Речной». |
| `crates/factory-cli/` | Бинарник `bimbo-factory` (`serve` и CLI-команды работы с репозиториями, ветками и MR). |
| `web/` | Vite + TypeScript + Three.js Z-up веб-интерфейс (3D Diff / Ghost / Clip / 3D Pins viewport, ветки, стандарты, конфликты, артефакты). |
| `docs/` | Журналы задач (`docs/features/<slug>/journal.md`), архитектура, roadmap, стыки и долг (`docs/README.md`). |
| `vendor/bimbo-core/` | Read-only копия `bimbo-core` через `git subtree` (Rust-крейты движка + живой редактор `clients/viewer`). |
| `scripts/sync-bimbo-core.sh` | Обновление `vendor/bimbo-core/` из upstream через `git subtree pull --squash`. |
| `scripts/build-web.sh` | Сборка Factory Web UI (`web/`) и BIMbo 3D Studio (`vendor/bimbo-core/clients/viewer/`). |
| `scripts/mr-context.sh` | Дамп статуса PR/MR, незакрытых тредов и проверок (`gh` / `glab`). |

## Жёсткие архитектурные инварианты

1. **Не модифицируйте `vendor/bimbo-core/` (и `../bimbo-core`) из задач этого репозитория** без явного запроса. Зависимость идёт односторонне через `Cargo.toml` и `--studio-dir`; правки ядра вносятся в upstream `bimbo-core` и подтягиваются через `./scripts/sync-bimbo-core.sh`.
2. **Не используйте текстовый diff Git для BIM-моделей.** Все сравнения, коммиты и 3-way merge выполняются по `EntityId` и SHA-256 канонического JSON (`BTreeMap`, `normalize_json`).
3. **Изоляция маршрутов:** все API-ручки фабрики живут под `/factory/api/v1/*`, а бандл Web UI собирается в `/factory-assets/*`, чтобы не пересекаться с `/api/v1/*` и `/assets/*` из `bimbo-server` / Studio. Имена веток со слешами (`feat/...`) передаются только в JSON-теле или query-параметрах.
4. **Проверка авто-фиксов перед публикацией:** любой `suggestedIntent` от CI или AI-ревьювера обязан пройти `compile_intent` + `apply_patch` + `validate_model` (а для коллизий — повторный `detect_clashes`), прежде чем попасть в тред.

## Качество Rust-кода и проверки

Действуют workspace-линты из `Cargo.toml`:
- `unsafe_code = "forbid"`
- `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, `unimplemented = "deny"`, `unreachable = "deny"` (разрешены только в `#[cfg(test)]`).
- Детерминированная сериализация (`BTreeMap`/`BTreeSet`, не `HashMap`).

Перед завершением любой задачи запускайте:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

При изменениях в `web/`:

```bash
cd web && pnpm typecheck && pnpm build
```

## Git, PR/MR и журналирование (из `kulman-all-in-one`)

1. **Журнал значимой работы:** перед началом нетривиальной задачи прочитайте или создайте `docs/features/<slug>/journal.md` по шаблону из [docs/README.md](docs/README.md). Фиксируйте решения, факты, отвергнутые варианты и точные результаты выполненных проверок; обновляйте шапку при паузе и завершении.
2. **Conventional Commits:** `feat:`, `fix:`, `docs:`, `ci:`, `build:`, `chore:`, `refactor:`.
3. **PR/MR:** используйте шаблон `.github/pull_request_template.md` (или `.gitlab/merge_request_templates/Default.md` при переносе в GitLab). Для просмотра контекста PR/MR используйте `scripts/mr-context.sh <number | !iid | url>`. Ответы ботов/агентов в тредах ревью пишутся по-русски с подписью `— подготовлено агентом`. Агенты доводят PR/MR до готовности, но **не нажимают merge без человека**.
4. **Запрещено коммитить токены и локальные БД** (`.factory-data/`, `*.sqlite`, API-ключи).
