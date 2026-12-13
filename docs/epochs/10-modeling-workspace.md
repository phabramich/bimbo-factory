# Epoch 10 — Light modeling workspace

Design a simple, light BIM workspace that remains powerful and extensible. Keep the 38-entity contract in [SPEC](../SPEC.md) and the [tool SDK](07-sketchup-tools-and-binary-render.md). Retain the [coordination workflows](09-coordination.md) including selection, checks, sections, plans, edit history and live updates. No new dependencies or saved model fields.

## T10.1 — Light model presentation

Scope: clients/viewer/src/viewport.ts. Light, neutral drafting surface, subtle grid, natural colours, readable model edges, architectural context outlines and selection in daylight. Balance framing with space for floating controls. Preserve incremental scene updates, camera navigation and picking.

## T10.2 — Workspace and actions

Scope: clients/viewer/index.html, clients/viewer/src/{main,workspace,icons,actions,schedules,ports,coordination,sdk,tools/*}.ts, clients/viewer/src/style.css. Make the model the default focus. Start with panels closed and show relevant settings when needed. Make drawing, undo/redo, navigation, storey changes and switching between plan and model easy. Preserve registered tools, support extension discovery, keyboard navigation and a compact layout. Keep engineering detail, technical status and raw data accessible on demand.

## T10.3 — Workflow verification

Scope: clients/viewer/scripts/{test-coordination,test-workspace,test-route}.mjs, README.md, docs/{ROADMAP.md,epochs/10-modeling-workspace.md,journal/*}, examples/coordination.md. Test using the viewer SDK and real browser workflows in an isolated database, including tool registration, editing and undo, schedules, details, plan, lightweight startup, and resizing. Check the viewer build and workspace, inspect screenshots, and document control locations and limitations.
