# 2026-12-14 — Pure-Rust Engineering Norms, Coordination & Drafting View

## Branch Hygiene & Scope

- Consolidated `bimbo-core` onto `main` and removed the merged `feature/core-v05-38-entities` local branch.
- Kept scope focused on developer engineering norms, geometry/takeoff/IFC fixes, Drafting View CAD SVG sheets, and Studio↔Factory viewer ergonomics (no `kulman` connector, IFC/DXF import, or квартирография mix).

## Changes

### 1. Boundary & Clash Detection Resilience (`bimbo-schema`, `bimbo-engine`)
- `crates/bimbo-schema/src/boundary.rs`: introduced sub-millimeter `BOUNDARY_TOL = 1e-4` when snapping bound walls, and preserved interior polygon holes across `outline` / `resolve` with `point_in_ring` checks.
- `crates/bimbo-engine/src/clash.rs`: added `ClashKind::StructuralArchitectural`, `ArchitecturalArchitectural`, and `StructuralStructural`, symmetric narrow-phase checks for openings/stairs/columns/structural walls, and deterministic MEP-first/Structural-first entity ordering.

### 2. Pure-Rust Developer Engineering Norms (`bimbo-engine::norms`, `server`, `mcp`, `cli`)
- Implemented pure-Rust BVH raycasting & triangulation (`norms/raycast.rs`) with opening cutouts and shaft/hole subtractions, plus:
  - **Insolation** (`norms/insolation.rs`, ГОСТ Р 57795-2017 / СанПиН 1.2.3685-21) with 1-minute solar steps, reveal frustum, climate zones, 10° grazing cutoff, and Moscow fallback when `Site.world` is absent.
  - **КЕО / Daylight Factor** (`norms/keo.rs`, СП 52.13330.2016) with deterministic 8×8 CIE overcast sky window quadrature and Split-Flux IRC.
  - **Fire Egress** (`norms/fire.rs`, СП 1.13130.2020) including shortest-path exit graph, door/stair widths, and ridge-based `corridor_clear_width_m`.
  - **Parking** (`norms/parking.rs`, СП 113.13330.2023) for clear headroom under beams/MEP/slabs, ramp slope/width, and stall dimensions.
- Wired into `bimbo-engine::design::Action::Norms`, `GET /api/v1/docs/{doc_id}/norms`, MCP `check_norms`, and CLI `bimbo norms <file_or_doc_id> [--csv]`.
- Verified release performance on Swiss Dwellings 22-storey model (`sd18565.bim.json`, 6,802 entities, 1,140 openings): `real 0.58s, user 0.23s`.

### 3. Schedules, Wall Corner Trimming & IFC 4.3 (`bimbo-engine`, `bimbo-render-plan`)
- `crates/bimbo-engine/src/design/schedules.rs`: expanded schedules to cover `structure` (columns, members, footings, rebar kg), `envelope` (roofs, curtain walls, coverings), `circulation` (stairs, ramps, railings), and `mep` (segments, nodes), deducted T-junction and strict-priority L-junction wall overlaps, and added `filter_schedule_rows` + `DesignQuery` filter/grouping/pagination fields.
- `crates/bimbo-render-plan/src/mesh.rs`: added `wall_corner_setbacks` to cleanly trim T-junctions and strict-priority L-junctions in 3D without altering equal-priority exterior corner volumes.
- `crates/bimbo-render-plan/src/ifc.rs`: added `IFCMATERIAL` / `IFCMATERIALLAYER` / `IFCMATERIALLAYERSET` + `IFCRELASSOCIATESMATERIAL`, `Pset_WallCommon` / `Pset_SpaceCommon`, and 12-triangle bbox `IFCPOLYGONALFACESET` fallback for external `MeshRef`/`BrepRef` `FamilyInstance`s.

### 4. Drafting View SVG & Studio UI (`bimbo-render-plan`, `clients/viewer`)
- Added `SvgOptions.drafting` (`?style=drafting`, `--drafting`, MCP `drafting`) rendering monochrome CAD hatches (`hatch-struct`, `hatch-part`), double sheet border, mm chain dimensions, north arrow, and ГОСТ-style title stamp while keeping existing SVG layer selectors intact.
- Upgraded Studio `design/` (`plan.ts`, `index.ts`, `style.css`): bi-directional hover highlight without camera jump, displacement vector line, `Наложение | Только А | Только Б`, `⇄` swap and `−1 / +1` floor pills, search + «Подсветить список» dimming, and «Нормы» tab.
- Added «Чертёж» Drafting View toggle in Studio 2D plan toolbar and the non-intrusive Studio↔Factory bridge bar (`repo`, `branch`, `mr`, `readonly=1` with «Создать ветку» / «Закоммитить»).

## Verification

- `cargo fmt --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: **109/109 passed** (`15` schema, `24` intents, `20` engine, `22` render-plan, `9` server, `6` mcp, `13` cli).
- `cd clients/viewer && pnpm typecheck && pnpm build`: clean.
- Playwright Chromium verification: `test-design.mjs` on Swiss Dwellings and `test-review.mjs` passed.
