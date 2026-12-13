# Технический долг и ограничения MVP (`docs/debt.md`)

| Slug | Описание | Где живёт | План закрытия |
|---|---|---|---|
| `debt:single-process-sqlite` | `VcsStore` и `BimEngine` используют локальные SQLite-файлы под `Mutex` в одном процессе сервера. | `crates/factory-server/src/state.rs` | Phase 4: миграция на PostgreSQL + S3/MinIO для блобов. |
| `debt:no-auth-rbac` | Авторство (`author`, `actorType`) передаётся доверительно в запросах без OIDC/RBAC и проверки `CODEOWNERS`. | `crates/factory-server/src/routes.rs` | Phase 4: OIDC-сессии и дисциплинарные права на merge. |
| `debt:no-remote-pack-sync` | Работа в MVP строится вокруг общего сервера и живых веток; `clone/push/pull` между локальной БД и сервером отложен. | `docs/ROADMAP.md` | Phase 2: pack-протокол обмена `commit_obj` + `entity_blob`. |
| `debt:relative-bimbo-core-path` | `Cargo.toml` ссылается на `../bimbo-core/crates/*` и `--studio-dir ../bimbo-core/clients/viewer/dist`. | `Cargo.toml`, `crates/factory-cli/src/main.rs` | Публикация crate-релизов / git submodule при отделении CI. |
| `debt:mr-3d-viewport-full-plan` | 3D Diff viewport загружает JSON `/render-plan` при открытии MR; для гигантских моделей (>50k мешей) стоит перейти на `BMBP` binary `/render-plan.bin` и `BatchedMesh`. | `web/src/viewer/diffViewport.ts` | Переключение на бинарный `BMBP`-декодер из `bimbo-core`. |
