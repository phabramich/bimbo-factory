# BIMbo Factory

[Run the demo](#run-the-demo) · [Example data](examples/swiss-dwellings/) · [How it works](#how-it-works) · [BIMbo Core](https://github.com/phabramich/bimbo-core)

BIMbo Factory is version control and design review for building models. Give an agent a branch, inspect what it changed in 3D, discuss individual elements and decide which changes belong in the shared model.

[![Reviewing water supply and drainage on floor 5 in BIMbo Factory](docs/features/plumbing-review/review.jpg)](#run-the-demo)

## Where would you put the risers?

The building above has 116 apartments. We started with the architecture from Swiss Dwellings and asked an agent to lay out the water supply and drainage. The proposal splits the water supply into two pressure zones, one for floors 1–10 and another for floors 11–21. In the basement, part of an existing room becomes a pump room and a heat substation.

The proposal cuts **512 openings** through walls and slabs. A small detour on one floor might be fine. Repeat it up the building and it can mean cutting dozens of extra holes.

![Water supply branches and drainage stacks across several floors, with the building hidden](docs/features/plumbing-review/risers.jpg)

That gives us a question for the next branch. Could we move a riser closer to the bathrooms and cut fewer holes? Keep the apartment layouts and connection points fixed. Compare the number of wall penetrations, the length of the pipe runs and the space left for maintenance.

This is why we built Factory. In software, an agent can implement a second approach while the first is still under review. As modelling gets cheaper, architects and engineers can afford to do the same. The hard part is choosing what to try and recognising a better design when you see it.

A team needs to keep the alternatives, see where they diverged and run the same checks against each one. An engineer needs to be able to open a section, correct a route and leave a question at the exact crossing that prompted it. Factory keeps that discussion with the proposal.

## Run the demo

Install stable Rust, Node.js and pnpm. The repository includes [BIMbo Core](vendor/bimbo-core/) and Studio.

```sh
./scripts/build-web.sh
cargo run -p factory-cli -- serve --seed-plumbing --data-dir "$(mktemp -d)"
```

Open [Water supply and drainage · !1](http://127.0.0.1:4100/#/repos/swiss-dwellings-plumbing/mr/1/3d). Factory loads the saved result of the agent's work into a local repository. You can inspect and edit it without an API key. The demo does not rerun the routing process.

1. **Inspect the proposal.** The opening view highlights changes. Turn on **Context** to see the building around them. Search for `inst:plumbing-p1` and select the pump set to go to the basement.
2. **Follow a pipe.** Open [the fifth floor](http://127.0.0.1:4100/#/repos/swiss-dwellings-plumbing/mr/1/3d?point=0.4,-1,14.4). Choose **After**, then **Filters and section**. Leave only **MEP** enabled to see the routes in their own colours. Zoom in and search for `floor 5` to reproduce the first screenshot.
3. **Check the numbers.** [Metrics](http://127.0.0.1:4100/#/repos/swiss-dwellings-plumbing/mr/1/metrics) reports 2,281.6 m of pipe and two additional rooms. Expand **Room changes** to see which space they came from. Residential area stays at 6,457.4 m².
4. **Review a crossing.** In **3D changes**, filter by **Openings** and search for `open:plumbing-w-1`. Select it, turn on **Context** and use **Add pin** to leave a question. The proposal already includes the openings. The separate **Penetrations** tab is for generating new requests from clashes.

The two screenshots show a BIMbo design study based on [Swiss Dwellings v3.0.0](https://doi.org/10.5281/zenodo.7788422) by Matthias Standfest et al., [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The building was reconstructed from 2D data. The networks are our proposal. Hydraulic sizing and final connections inside apartments remain open. See [model details, changes and credits](examples/swiss-dwellings/README.md).

## How it works

- **Editing.** Each branch has a live workspace with undo and redo. A commit records the design at a point the team wants to keep. Intermediate edits stay in the workspace history.
- **Comparison.** Factory matches elements by stable ID and hashes their canonical data. A three-way merge compares the two branches with their common ancestor. If both changed the same element differently, a reviewer resolves the conflict.
- **Review.** Compare floor plans, view old geometry against new, pin comments to objects and inspect changes in room areas, quantities and clashes. Model validation always runs. Engineering checks are advisory by default. Start the server with `--automatic-checks` to enforce required checks at merge.
- **Delivery.** Export IFC, GLB, SVG plans and CSV schedules for a recorded version. The [user guide](docs/guide.md) covers the CLI, family library, optional language model integration and review workflow.


## Development

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-web.sh
```

[Architecture](docs/ARCHITECTURE.md) · [Interfaces](docs/seams.md) · [Engineering notes](docs/features/README.md)
