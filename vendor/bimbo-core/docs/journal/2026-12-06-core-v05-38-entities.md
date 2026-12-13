# Core v0.1.0 → v0.5.0 (38 Canonical BIM Entities)

Status: done
Branch: `feature/core-v05-38-entities`
Baseline commit: `a27f05e`

## Decisions

- **Rust workspace (7 крейтов → 1 бинарник `bimbo`):** `bimbo-schema`, `bimbo-engine`, `bimbo-intents`, `bimbo-render-plan`, `bimbo-server`, `bimbo-mcp`, `bimbo-cli`. Строгие `[workspace.lints]` (`unsafe_code = "forbid"`, `unwrap_used/expect_used/panic/todo/unreachable = "deny"`).
- **Концепция BIM-as-OS** ([VISION.md](../VISION.md)): ядро гарантирует инварианты, CAS, идемпотентность, авто-`undo`/`redo` и чистый `RenderPlan`; прикладные инструменты вайбкодятся поверх `Intent` / `MCP` / `WS` без знания внутренностей БД.
- **38 канонических сущностей, 0 `IfcRel*`, 0 untyped `properties`-мешков:** 3 вида связей (`parent`, `typeId`, явные типизированные ссылки) + `Arc<Entity>` structural sharing + `BTreeMap` для детерминизма.
- **Единый `AssemblyType`** (`usage: wall | slab | roof | ceiling | covering | terrain`) заменил раздельные `WallType`/`SlabType` (миграция `migrate_to_current` с `v0.1.0` без потерь).
- **Вертикальная привязка:** `VerticalSpan::Fixed { height } | ToStorey { topStoreyId, topOffset }` без дублирования кэшированной высоты; `ModelIndex::spans_bound_to` отслеживает зависимые стены/колонны.
- **`Space`:** явный канонический `Region2` в схеме + `DetectSpacesFromWalls` в `bimbo-intents`.
- **`Opening`:** единая сущность для `Wall`, `Slab` и `Roof` с цепочкой `Opening → OpeningType → FamilyType`.
- **`Section`:** опциональный промежуточный уровень `Building → Section → Storey` (прямое `Building → Storey` тоже валидно).
- **MEP:** явный 3D-граф (`MepSystem` → `MepNode` + `MepSegment` + `PortRef` + `HostPlacement::Inline`) + pure-Rust 3D BVH clash detection (`clash.rs`) и Bishop-frame 3D sweeps.
- **Повторяющиеся узлы:** плоский `Group` + `SyncGroupFromTemplate` (без составных ID).
- **Кривые и 3D-геометрия:** `Curve2` (`Line`/`Arc` с `bulge`), `Curve3`, `Region2`, `Profile2` (9 сечений), `ShapeAsset` (`Primitives` + `MeshRef` `.glb` + задел `BrepRef`); `bimbo-schema` остаётся на 4 зависимостях (`schemars`, `serde`, `serde_json`, `thiserror`) без C++/OCCT.
- **Стыки стен/элементов:** чистые оси в схеме, подрезки и вычитание шахт — только в `bimbo-render-plan`.
- **2D-оформление (листы/размеры/штампы/PDF)** осознанно не включается в ядро модели.

## Progress

- [x] Epoch 0 (`v0.1.0`, 11 сущностей): каркас workspace, AR MVP, SQLite + Memory store, HTTP/WS, stdio MCP, CLI, E2E.
- [x] Epoch 2 (`v0.2.0`, 25 сущностей): `AssemblyType`, `Curve2/3`, `Region2`, `Profile2`, `VerticalSpan`, `Section`, `Zone`, полный АР + КР, миграция `v0.1→v0.2`, `bimbo migrate`, фикстура `multi-section-building`.
- [x] Epoch 3 (`v0.3.0`, 27 сущностей): `FamilyType`, `FamilyInstance`, `HostPlacement`, `ConnectorDef`, SQLite/Memory `AssetStore` (`sha256`), `InstanceMeshRef`, `/api/assets/*`, `bimbo asset put/get/gc`.
- [x] Epoch 4 (`v0.4.0`, 30 сущностей): `MepSystem`, `MepNode`, `MepSegment`, `HostPlacement::Inline`, pure-Rust 3D BVH clash detection, `trace_mep_system`, routing-интенты, Bishop-frame sweeps, 16 MCP tools.
- [x] Epoch 5 (`v0.5.0`, 38 сущностей): `Covering`, `Reinforcement`, `Group`, `Terrain` (Delaunay + excavations), `SiteElement`, `Mass` (extruded/lofted/freeform), `Phase` (4D), `ModelLink`, `compute_quantities`, 17 MCP tools.
- [ ] Epoch 1 (`clients/viewer`): Thin Live 3D Viewer (в работе у субагента).
- [ ] Epoch 6 (`v1.0.0`): `bimbo schema`, экспорт `glTF (.glb)` и `IFC 4.3`, `window.bimbo` микро-SDK для вайбкодинга инструментов.

## Verification

- `cargo fmt --check`: pass
- `cargo clippy --workspace --all-targets -- -D warnings`: pass (0 warnings)
- `cargo test --workspace`: **71 passed, 0 failed** (`schema` 11, `engine` 7, `intents` 18, `render-plan` 11, `server` 7, `mcp` 6, `cli` E2E 11)
- Зависимости `bimbo-schema`: 4 (`schemars`, `serde`, `serde_json`, `thiserror`); 0 новых крейтов добавлено за Эпохи 2–5.
