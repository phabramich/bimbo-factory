# BIMbo Factory

[Run the demo](#run-the-demo) · [How it works](#how-it-works) · [User guide](docs/guide.md) · [BIMbo Core](https://github.com/phabramich/bimbo-core)

BIMbo Factory is version control and design review for building models. Architects, engineers and AI agents can work on separate branches of the same building, compare plans and quantities, and review a proposed change in 3D before merging it.

## Where did the extra six square metres come from?

In the sample project, one proposal adds **6 m² of living space** without changing the gross floor area. Open the two plans and the figure gets more interesting. On each of two floors, the designer moved a corridor wall and the partition between a bedroom and a living room.

| Space on the first floor | Original | Proposed | Change |
| --- | ---: | ---: | ---: |
| Living room | 33.75 m² | 47.00 m² | +13.25 m² |
| Bedroom | 33.75 m² | 23.50 m² | −10.25 m² |
| Shared corridor | 26.01 m² | 22.95 m² | −3.06 m² |

The living room gained most of its space from the bedroom. The corridor narrowed from 1.70 m to 1.50 m. If the brief was to give a family more space to eat together, would a smaller change to the partition do just as well? Could we keep the wider corridor?

Those are good questions for the next two branches.

## Why branches for buildings?

Software teams can ask an AI agent to implement a second approach, run the same tests and put both versions side by side. We expect architects and engineers to work this way more often as the cost of modelling another option falls.

The scarce resource then is the time a team has to judge the options. A useful comparison starts with a hypothesis, holds the right things constant and makes the trade-offs visible. In Factory you can follow a number in a schedule back to the room on the plan, inspect the walls that moved and leave a comment at the point where a decision is needed.

## Run the demo

Install stable Rust, Node.js and pnpm. The repository includes its own snapshot of [BIMbo Core](vendor/bimbo-core/), including the Studio editor.

```sh
./scripts/build-web.sh
cargo run -p factory-cli -- serve --seed-demo --data-dir "$(mktemp -d)"
```

Open [Factory](http://127.0.0.1:4100/). The demo runs locally with a temporary database and needs no API key. The review interface is currently in Russian. Studio offers English, German, Spanish, French, Russian and Simplified Chinese.

1. [Review the apartment layout](http://127.0.0.1:4100/#/repos/jk-rechnoy/mr/2/metrics). Expand the room changes table, then choose the plan comparison action at the top. Switch to the spaces layer to see the old and new boundaries.
2. [Inspect a ventilation clash](http://127.0.0.1:4100/#/repos/jk-rechnoy/mr/1). A new duct crosses a column on a proposed third floor. Turn on the surrounding building for context and inspect the clash report.
3. Open a branch in Studio. Move a wall and return to the review. The draft can be inspected before you commit it.

## How it works

- **Editing.** Each branch has a live workspace with undo and redo. A commit records the design at a point the team wants to keep. Intermediate edits stay in the workspace history.
- **Comparison.** Factory matches elements by stable ID and hashes their canonical data. A three-way merge compares the two branches with their common ancestor. If both changed the same element differently, a reviewer resolves the conflict.
- **Review.** Compare floor plans, view old geometry against new, pin comments to objects and inspect changes in room areas, quantities and clashes. Model validation always runs. Engineering checks are advisory by default. Start the server with `--automatic-checks` to enforce required checks at merge.
- **Delivery.** Export IFC, GLB, SVG plans and CSV schedules for a recorded version. The [user guide](docs/guide.md) covers the CLI, family library, optional language model integration and review workflow.

The demo proposals are included as reproducible examples. Generating and ranking a whole set of alternatives from a brief is still on the [roadmap](docs/ROADMAP.md).

## Development

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-web.sh
```

[Architecture](docs/ARCHITECTURE.md) · [Interfaces](docs/seams.md) · [Engineering notes](docs/features/README.md)
