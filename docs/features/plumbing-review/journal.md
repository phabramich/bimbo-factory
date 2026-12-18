# Water supply and drainage review

## Goal
Review the agent's saved design for Swiss Dwellings building 18565 in Factory. Open in English, with the same six language choices as Studio.

## Status
Done. See the [walkthrough](../../../README.md#run-the-demo), [model and attribution](../../../examples/swiss-dwellings/README.md) and [review screenshot](review.jpg).

## Record
- 2026-12-18 — Read the base and second saved design revision without writing to the original workspace. Compared the public example to all 11,291 entities after mapping identifiers and excluding translated labels. Geometry and references agree within 1e-10 for numeric fields. Confirmed the CC BY 4.0 identifier in the Zenodo v3.0.0 record and DOI metadata.
- Published a base and a set of whole-entity replacements. Loading the demo creates a single review with 4,489 additions and two modifications. It omits original user and branch metadata. Reopening preserves existing work. The older two-request fixture remains available with `--seed-demo` for regression tests.
- Factory uses English UI strings as keys and static catalogs for the other five languages. The selection applies to Studio links and the embedded analysis panel. Server-generated review summaries and new built-in family metadata use English. Existing models, comments, stored reports and past versions retain their original text.
- Verified with `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (36 passed), `cargo build -p factory-cli`, `./scripts/build-web.sh`, `cd web && pnpm typecheck && pnpm build`, and `node web/scripts/test-delivery.mjs` with local Playwright. Checked repeat opening, pump and wall penetration selection, quantities, language persistence and Studio URLs. Captured both images in Chromium using the review's After view with only MEP enabled.
- This is a coordination example. No live agent, hydraulic simulation or engineering sign-off is bundled with it. Translations were assisted by local models. Language switching was tested, with no full linguistic review of the catalogs.
