# Epoch 19. Проверка проектных решений

Продолжение T2, T9, T15 и T18. Структура связей остаётся производной от модели.

* T19.1. Явная привязка граней Space к прямым стенам на одном уровне. bimbo-schema/src/{entities,lib,boundary,validate}.rs, bimbo-intents/src/{intent,compiler,lib}.rs, конструкторы в тестах engine/render-plan и docs/SPEC.md. План и запись через существующие intent и CAS, отказ при потере опоры.
* T19.2. Кэш рамок этажей и шахт bimbo-schema/src/index.rs. Производные представления bimbo-engine/src/{design,lib}.rs и design/*, запросы bimbo-server/src/{lib,routes,dto}.rs, bimbo-cli/src/main.rs. Зависимости, наложение этажей и ревизий, ведомости и проверка вертикалей. Старые файлы читаются без пересохранения.
* T19.3. Общий интерфейс в clients/viewer/src/design/* и main.ts, api.ts, sdk.ts. Повторное использование из Factory. Проверка в браузере через clients/viewer/scripts.
* T19.4. Измерения на большом файле и синтетических копиях в crates/bimbo-engine/examples, журнал docs/journal/2026-12-14-design.md.

Проверки — fmt, clippy, workspace, typecheck, сборка, HTTP и браузер в изолированном окружении.
