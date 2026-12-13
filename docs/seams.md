# Внешние стыки (`docs/seams.md`)

| Стык | Протокол / Путь | Владелец контракта | Примечания |
|---|---|---|---|
| **Rust-библиотеки `bimbo-core`** | Path deps `../bimbo-core/crates/{bimbo-schema, bimbo-engine, bimbo-intents, bimbo-render-plan, bimbo-server}` | `bimbo-core` | Только чтение; `bimbo-factory` не изменяет `bimbo-core`. Инвариант: одинаковые версии `serde`, `axum`, `tokio`, `rusqlite`. |
| **BIMbo 3D Studio (живой редактор)** | Статика `../bimbo-core/clients/viewer/dist` смонтирована на `/studio/`, `/assets/`, `/presentation/` + API `/api/v1/docs/{doc_id}/*` и `/ws` | `bimbo-core` | Открытие ветки: `/studio/?doc=ws:{slug}:{branch}&lang=ru`. Конфликт маршрутов исключён префиксами `/factory/api/v1/*` и `/factory-assets/*`. |
| **MCP / AI-агенты** | HTTP/WS `/api/v1/docs/{workspaceDocId}/*` или `/factory/api/v1/repos/{slug}/branches/intent` | `bimbo-core` / `factory-server` | Внешний `bimbo-mcp --server http://127.0.0.1:4100` подключается напрямую к живому workspace ветки по её `workspaceDocId`. |
| **OpenAI-compatible LLM Critic** | HTTPS POST `{FACTORY_LLM_BASE_URL}/chat/completions` (`ureq`, таймаут 15с) | Внешний провайдер | Активируется при наличии `FACTORY_LLM_API_KEY` или `OPENAI_API_KEY`. При ошибке сети/парсинга безопасно откатывается к детерминированному критику. |
| **Экспорт во внешние BIM/CAD системы** | `GET /factory/api/v1/repos/{slug}/commits/{hash}/export.{ifc,glb}` и `.../storeys/{id}/svg` | `bimbo-render-plan` | Чистые односторонние проекции `IFC4X3_ADD2`, `glTF 2.0 (.glb)`, `2D SVG`. |
