# Swiss Dwellings · Water supply and drainage

[Run the review](../../README.md#run-the-demo) · [Base building](18565.bim.json) · [Proposed changes](plumbing.json)

The base is a copy of [building 18565 from BIMbo Core](https://github.com/phabramich/bimbo-core/tree/main/examples/swiss-dwellings), site 11891. Its 22 levels contain 956 spaces and 116 dwellings. The proposal is a saved routing study made with an agent in BIMbo. It represents one possible design for this building. Swiss Dwellings provided the architectural data only.

## Reconstructing the proposal

The [demo loader](../../crates/factory-server/src/demo.rs) creates `main` from the 6,802 entities in `18565.bim.json`. To reconstruct `design/water-and-drainage`, copy that entity map and replace or insert each complete entity in `plumbing.json` by ID. There are 4,489 additions and two replacements. The existing basement space changes shape and the common area zone gains two rooms. No entity is deleted. Both snapshots pass Core's model validation.

The changes come from the second saved revision of the routing study. We translated names and descriptions, renamed the added IDs and their references, and left geometry and network connections intact. The demo recreates one commit for review. It contains no local workspaces, user accounts or original discussion history.

| Scope | Proposed design |
| --- | --- |
| Distribution | Cold water, hot water and recirculation in two pressure zones |
| Drainage | Six vented stacks, three gravity outlets and separate pumped drainage |
| Networks | 12 systems, 1,974 nodes and 1,964 pipe segments |
| Openings | 309 wall penetrations, 203 slab penetrations and two doors |
| Plant | Two booster sets and two heat exchange units in two basement rooms |

The model stops at apartment connections. Equipment geometry is schematic. The example demonstrates coordination and review. Hydraulic performance, structural approval of openings and compliance with local codes require separate engineering work.

## How the base building was reconstructed

The source is a set of 2D footprints with heights in `geometries.csv`. The conversion fits wall axes to oriented rectangles, consolidates duplicate and nested boundaries and derives slab outlines from the union of space and boundary polygons. Eleven openings were adjusted by at most 7.66 mm to fit their hosts. The two openings above were left as recorded. Labels were translated into English. Entity IDs and space numbers retain source identifiers where available.

Slab thicknesses, material assemblies, colours, railing profiles and type assignments are illustrative. Stairwells and lifts are represented as spaces. The base model omits flights of stairs, the roof, part of the parking deck cover, building services, reinforcement and furniture. The CLI accepts the model and reports 369 informational notices for openings near wall ends. Use it as a software test case.

## Attribution

Adapted from [Swiss Dwellings, version 3.0.0](https://doi.org/10.5281/zenodo.7788422), published by Archilyse AG on Zenodo in 2023. Authors are Matthias Standfest, Michael Franzen, Yvonne Schröder, Luis Gonzalez Medina, Yarilo Villanueva Hernandez, Jan Hendrik Buck, Yen-Ling Tan, Milena Niedzwiecka and Rachele Colmegna.

The original data, converted model, proposed changes and screenshots are distributed under [Creative Commons Attribution 4.0 International](https://creativecommons.org/licenses/by/4.0/). Keep this credit, the source and license links, and a description of changes with copies of the model. This directory contains no Archilyse software.

[Zenodo lists CC BY 4.0 for the v3.0.0 archive](https://zenodo.org/records/7788422). [Sections 2–4 of the license](https://creativecommons.org/licenses/by/4.0/legalcode.en) permit redistribution, modification and commercial use of the data, including sharing the converted model and screenshots. Retain the attribution and indicate any further changes. Do not imply endorsement or impose additional restrictions on the licensed material. This notice covers the example data and images. The software is separate.
