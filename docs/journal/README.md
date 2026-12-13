# Lab Journal — `bimbo-core`

Лёгкий инженерный журнал по этапам и фичам (без воды).

## Правила

- Один файл на заметный этап или фичу: `YYYY-MM-DD-<slug>.md`.
- Формат: `Status`, `Commit / Branch`, короткий список `Decisions` (что и почему зафиксировали), чеклист `Progress`, строка `Verification`.
- Спецификация формата живёт в [../SPEC.md](../SPEC.md), концепция — в [../VISION.md](../VISION.md), планы эпох — в [../epochs/](../epochs/).

## Записи

- [2026-12-06-core-v05-38-entities.md](2026-12-06-core-v05-38-entities.md) — Старт `bimbo-core` и вертикальная реализация Эпох 0, 2, 3, 4, 5 (`v0.1.0 → v0.5.0`, все 38 канонических сущностей).
- [2026-12-07-thin-viewer-and-vision.md](2026-12-07-thin-viewer-and-vision.md) — Концепция BIM-as-OS (`VISION.md`) и реализация Эпохи 1 (`clients/viewer` + `bimbo serve --viewer-dir`).
- [2026-12-07-interop-and-sdk.md](2026-12-07-interop-and-sdk.md) — Эпоха 6: pure-Rust экспорт `glTF (.glb)` и `IFC 4.3`, `bimbo schema` и `window.bimbo` микро-SDK во вьюере.
- [2026-12-07-sketchup-tools-and-binary-render.md](2026-12-07-sketchup-tools-and-binary-render.md) — Эпоха 7: `MoveEntity`/`PushPullEntity`, бинарный `BMBP` `/render-plan.bin` и 8 базовых SketchUp-инструментов поверх `window.bimbo`.
