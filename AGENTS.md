# AGENTS.md — rules for bimbo-core

Read `docs/SPEC.md` and your assigned task in `docs/epochs/` **before** writing code. Follow the exact contract defined there.

## Core design principles (hard rules)

1. **Format name is `"bimbo"`.** Repository is `bimbo-core`; document `format` field is always `"bimbo"`.
2. **One canonical representation per entity.** `Entity` is a flat, internally tagged Rust enum (`#[serde(tag = "type")]`). No ECS, no component bags, no generic `properties: HashMap<String, Value>` bags, no renderer-owned fields inside `bimbo-schema`.
3. **Three relationship kinds only:**
   - `parent: Option<EntityId>` — strict ownership tree (cycles forbidden, single root `Site`).
   - `type_id: EntityId` — instance → catalog type reference (`Wall -> WallType`, `Slab -> SlabType`, later `FamilyInstance -> FamilyType`).
   - Explicit typed references (e.g. `material_id`, later `system_id`, `start_node_id`, `end_node_id`). Never add generic `IfcRel*` join entities.
4. **Full-entity replacement transactions.** `PatchTransaction` supports only `replaceEntities` and `deleteEntities`. No partial JSON-Patch / field-level patches.
5. **Hard vs soft validation separation:**
   - `bimbo-schema::validate_model` checks **hard invariants** only and returns **all** errors as structured `Vec<ValidationError>` (never stop at the first error unless impossible).
   - `bimbo-intents::check_model` checks **soft diagnostics** (warnings/advisories) and must **never** block a valid commit.
6. **Strict layer boundaries (dependency DAG):**
   - `bimbo-schema`: no I/O, no SQLite, no HTTP, no randomness, no wall-clock time.
   - `bimbo-intents`: depends **only** on `bimbo-schema`. Pure deterministic compilation (`IdGenerator` trait injected; no DB, no network).
   - `bimbo-render-plan`: depends **only** on `bimbo-schema`. Disposable one-way projection (no Three.js/WebGL/wgpu dependency).
   - `bimbo-engine`: depends **only** on `bimbo-schema`. Owns storage, CAS, idempotency, auto-inverse undo/redo, and read queries.
   - `bimbo-server`, `bimbo-mcp`: thin Layer 4 adapters; zero domain validation logic duplicated here.
   - `bimbo-cli`: thin entrypoint wiring clap subcommands to library crates.
7. **Deterministic serialization.** Use `BTreeMap` (never `HashMap`) in serialized structs and canonical JSON hashing. Do **not** enable `serde_json/preserve_order`.
8. **Append-only revision history.** `undo` and `redo` always emit a **new** revision (`current + 1`). Never mutate or delete historical revisions.
9. **MCP stdio cleanliness.** In `bimbo-mcp`, `stdout` is strictly reserved for newline-delimited JSON-RPC 2.0 messages. All logs/diagnostics go to `stderr` only.

## Rust code quality rules

- **Workspace lints are enforced by the compiler:** `unsafe_code = "forbid"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, `unimplemented = "deny"`, `unreachable = "deny"`. Return typed `Result<_, Error>` using `thiserror`. Every crate inherits `[lints] workspace = true`. Only `#[cfg(test)]` modules may allow `unwrap_used`/`expect_used`/`panic`.
- **Structural sharing:** `BimboModel.entities` and `PatchOp::ReplaceEntities.entities` store `Arc<Entity>` (`serde` feature `"rc"`). Do not deep-clone untouched entities when building new snapshots.
- **No `println!` / `eprintln!` inside library crates** (`schema`, `engine`, `intents`, `render-plan`). Use `tracing` in `server` / `mcp` / `cli` (configured to write to `stderr`).
- **No silent float corruption.** Every user-supplied `f64` must be validated with `.is_finite()`. Reject `NaN` and `±inf`.
- **Do not add extra crates** beyond what the epoch plan specifies unless strictly required and explicitly reported in your summary.
- **Minimal, targeted changes.** Only create/edit files listed in your assigned task scope. Do not refactor unrelated crates.
- **Do not create git commits** unless the user explicitly instructs you to.

## Required checks before finishing any task

Run for every modified crate (or workspace when applicable):

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p <your-crate>
```

If any check cannot run (for example missing toolchain) or fails, report the exact command and error output — never claim success without running it.

## Task completion report format

When reporting back after a task, include:
1. Task ID completed (e.g. `T0.2`) and list of created/modified files.
2. Exact commands run and their results (`fmt`, `clippy`, `test`).
3. Any deviations, assumptions, or edge cases noticed.
