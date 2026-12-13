# Архитектура `bimbo-factory`

## Почему отдельная VCS, а не Git diff

Классический текстовый Git на JSON-файле BIM-модели ломается в трёх местах: перестановки массивов, отсутствие понимания `EntityId` как единицы владения и отсутствие семантики геометрии/топологии при merge.

`bimbo-factory` опирается на инварианты [`bimbo-core`](../bimbo-core):
- каноническая детерминированная сериализация (`BTreeMap`, нормализация `-0.0`);
- плоский набор из 38 типизированных сущностей (`Entity`) с явными ссылками (`parent`, `typeId`, `startNodeId/endNodeId`).

## Двухуровневая модель данных (Live Workspace + Commit DAG)

1. **Уровень 1 — Живой Workspace ветки (`BimEngine`, `workspaces.sqlite`)**
   Каждая ветка `(repo_id, branch_name)` привязана к детерминированному документу `ws:{slug}:{sanitized_branch}` в `BimEngine`.
   - Редактирование в браузере через **BIMbo 3D Studio** (`/studio/?doc=...`), через WebMCP или внешний `bimbo-mcp --server` идёт в реальном времени по WebSocket (`/ws`) с мгновенным `undo/redo`.
   - Промежуточные движения стен не засоряют историю проекта.

2. **Уровень 2 — Иммутабельный Commit DAG (`VcsStore`, `factory.sqlite`)**
   - `Commit` сохраняет контент-адресуемые блобы (`entity_blob`, ключ — SHA-256 канонического JSON сущности) и `commit_obj` (`parents`, `tree_hash`, `tree: BTreeMap<EntityId, sha256>`, `author`, `actorType`, `message`).
   - Ветка `main` защищена (`protected = true`): прямой коммит запрещён, изменения попадают в `main` только через Merge Request.
   - При успешном merge создаётся 2-родительский merge-коммит `[target_head, source_head]`, а дельта `PatchTransaction` накатывается в живой workspace `target_branch` с рассылкой `WsServerMessage::ChangeSet`.

## Сквозные крейты и слои

```text
  web/ (Three.js 3D Diff & Pins UI)        ../bimbo-core/clients/viewer (BIMbo 3D Studio)
                \                                         /
                 v                                       v
       crates/factory-cli  --->  crates/factory-server (Axum + bimbo-server)
                                      |            |
                                      v            v
                           crates/factory-gates   crates/factory-vcs
                                      \            /
                                       v          v
                    ../bimbo-core/crates/{bimbo-schema, bimbo-engine,
                                          bimbo-intents, bimbo-render-plan}
```

- `factory-vcs`: SQLite хранилище репозиториев, блобов, коммитов, веток, MR, гейтов, тредов с 3D-якорями (`ReviewAnchor`), семантический diff с field-level изменениями и `Aabb3`, BFS LCA и 3-way merge.
- `factory-gates`: вычисление `TepDiff`, `DeltaClashReport` (через 3D BVH `detect_clashes`), оценка корпоративных стандартов (`StandardsConfig`), синтез и dry-run проверка `suggestedIntent` (через `compile_intent` + `apply_patch` + `validate_model` + повторный `detect_clashes`) и опциональное обогащение через OpenAI-compatible LLM.
- `factory-server`: объединяет `bimbo_server::build_router_with_state` (`/api/v1/*`, `/api/assets/*`, `/ws`, `/health`), Factory API (`/factory/api/v1/*`), статику BIMbo Studio (`/studio/*`, `/assets/*`, `/presentation/*`) и Factory Web UI (`/`, `/factory-assets/*`).
- `factory-cli`: бинарник `bimbo-factory` (`serve` и удалённые команды через `ureq`).
