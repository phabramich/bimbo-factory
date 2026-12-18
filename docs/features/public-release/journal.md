# Public repositories and Studio languages

## Goal
Explain how BIMbo teams compare design options and publish the existing repositories with their history. Preserve the [Factory rendering changes](../perf-and-viewer-v2/journal.md) in the bundled Studio snapshot.

## Status
- Status: done
- Scope: English README, [user guide](../../guide.md), six Studio locales, example and verification.
- Limitations: the Factory review interface remains in Russian. New Studio translations have had a terminology pass but still need native-speaker review.

## Record
- 2026-12-18 — Checked the two-floor example against the running demo. Living area increases from 270 to 276 m² at the same gross floor area. The README shows room-level differences from proposal 2.
- 2026-12-18 — Applied the Studio language menu and analysis translations to the bundled viewer without replacing its rendering changes. The Factory host keeps the shared analysis dialog in its own language. Swiss Dwellings is distributed separately with [Core](https://github.com/phabramich/bimbo-core/tree/main/examples/swiss-dwellings).
- 2026-12-18 — Passed `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (36 tests), `./scripts/build-web.sh`, `pnpm --dir vendor/bimbo-core/clients/viewer typecheck` and `node web/scripts/test-delivery.mjs` with Chromium and an isolated database.
- 2026-12-18 — Replaced the six language buttons with a native select. Verified all six choices in Chromium and kept the control disabled while drawing.
