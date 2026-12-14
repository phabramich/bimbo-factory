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

## Follow-up P0/P1 for T9.7, T9.10 and T19.1–3

Local changes against `d348341`. No BIM document migration and no new dependencies.

- The slab clash test now includes planar openings and shaft cutters. A crossing must fit the void with its insulation and clearance. Daylight rays and area calculations share the same polygon subtraction sweep. A test checks rays through a void, its inner island and the uncut slab.
- Slab cuts produced long, narrow triangles. Selecting balanced BVH splits by surface area and triangle count reduced the cost of the new geometry. Rays now identify the nearest occluder, with ties broken by entity ID. A regression test reverses the traversal direction and also checks an axis-parallel ray on the boundary.
- The mesh and material schedule share the wall interval calculation. An opening near a junction limits the trim. Existing centered straight-wall rules still apply. The spec now reflects the boundary tolerance and the solver's treatment of holes.
- Report method v2 records its config. Window measurements are retained. The insolation decision is made for an apartment or an unzoned habitable room. Review any earlier window-specific exceptions before relying on them. Missing coordinates and disconnected paths are reported. `notApplicable` and `insufficientData` extend the status vocabulary. Consumers with closed enums need to recognize both. These are preliminary estimates without independent engineering validation.
- Studio uses the project's settings in Factory, labels missing data, filters by severity and pages findings. The branch indicator follows the live workspace diff and requests a guarded commit. A failed search is distinguishable from identical plans.

### Files

- `crates/bimbo-schema/src/{area,index,lib}.rs`, `crates/bimbo-render-plan/src/mesh.rs`
- `crates/bimbo-engine/src/{clash,design,design/schedules,norms}.rs`, `crates/bimbo-engine/src/norms/{fire,insolation,keo,parking,raycast}.rs`, `crates/bimbo-server/src/routes.rs`
- `clients/viewer/src/main.ts`, `clients/viewer/src/design/{index.ts,plan.ts,style.css}`, `clients/viewer/scripts/test-design.mjs`
- `docs/SPEC.md` and this journal

### Checks on local changes

- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (114 passed) and `cargo build -p bimbo-cli` succeeded.
- Under `clients/viewer`, `pnpm typecheck`, `pnpm build`, `node scripts/test-design.mjs ../../examples/swiss-dwellings-18565/sd18565.bim.json` and `node scripts/test-review.mjs` passed. Vite warns about the main bundle size. One earlier debug run exceeded the 30 s wait for the full model report. Its dedicated 90 s wait leaves the default timeout for the other checks unchanged.

## T19.3 · Коммит из Studio в Factory

На копии Swiss Dwellings при открытом MR сервер уже записал коммит, пока кнопка ждала ответа от автоматических проверок. В clients/viewer/src/main.ts используется общая форма Studio с индикатором сохранения, защитой от повторной отправки и выводом ошибки. Вместе с ревизией отправляется ожидаемый коммит ветки для проверки в Factory. Сервер прежней версии игнорирует дополнительное поле.
