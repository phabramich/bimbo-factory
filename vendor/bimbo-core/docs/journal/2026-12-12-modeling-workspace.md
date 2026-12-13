# Light modeling workspace

[Run Northlight Studio](../../examples/coordination.md) · [Task scope](../epochs/10-modeling-workspace.md) · [Coordination features](2026-12-12-coordination.md)

## T10.1 · The building comes first

![Starting view](coordination/home.jpg)

A new session starts with the building on a light construction grid. Drag to orbit, right-drag to pan and scroll to zoom. The compass tracks the camera and returns it to an isometric view on click. The three buttons at lower right zoom in, zoom out and fit the model. The camera fits visible geometry instead of distant grid lines. Fitted views respond to resizing. The viewer leaves manual camera positions alone.

The ground shadow comes from opaque batches and is cached across camera moves. Cuts and outline views suppress the shadow. It is a presentation aid. It has no site, date or solar meaning.

## T10.2 · Tools and information appear in context

| Task | Where to go |
| --- | --- |
| Draw or edit | Pick a tool in the bottom dock. Its instructions, options and applicable units appear above the dock. **Esc** returns to Select. |
| Inspect a wall or window | Click it in the model or plan. The panel shows the type, authored measurements and relationships. A straight wall length follows its axis. It uses no bounding-box approximation for curves. |
| Find an object or command | Click the magnifying glass or press **⌘K** / **Ctrl+K**. Type a name, mark, object ID or tool. Use arrows and **Enter** to run a result. The object search returns up to 30 matches from the active phase. |
| Explore the model | **Browse** opens Rooms, Systems, Equipment and Tree. Selection replaces the list with Details. The back arrow returns to the list. The panel also has Overview and Checks. |
| Change what is visible | The control beside the storey selector opens the 3D view, context, phases, sections and camera. Its caption follows the selected view. The circular arrow resets filters while keeping the chosen storey. |
| Switch drawings | **3D model** and **Floor plan** share selection. The plan retains its own storey, all-phase scope, route filters, zoom and SVG export. |
| Check synchronization | Select the connection dot or expand **Model information** in Details. Revision, renderer counts, refresh and selected-object JSON live here. |
| Work on a small screen | The dock keeps the icons, the panel overlays the canvas and search includes Undo and Redo. |

A tool registered through the existing SDK appears in command search and the **More** list, including tools added after startup. More appears only when there are extensions. An extension can render its own inputs in the shared options area. Registering another tool leaves the active controls intact. For a minimal read-only example in a running viewer, use the browser console.

```js
window.bimbo.registerTool({
  id: 'room-count',
  label: 'Count rooms',
  async onActivate() {
    const report = await window.bimbo.coordination();
    if (window.bimbo.getActiveTool() === 'room-count') {
      window.bimbo.showStatus(report.rooms.length + ' rooms across all phases');
    }
  },
});
```

## T10.3 · Verification

Run the viewer tests at the repository root with the CLI built and viewer dependencies installed. The browser scripts use Playwright and Chrome. The first creates a disposable SQLite database and server. The second runs against the [example](../../examples/coordination.md) on the specified URL and blocks writes.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir clients/viewer typecheck
pnpm --dir clients/viewer build
node clients/viewer/scripts/test-route.mjs
node clients/viewer/scripts/test-coordination.mjs
BIMBO_VIEWER_URL='http://127.0.0.1:17893/?doc=studio' node clients/viewer/scripts/test-workspace.mjs
git diff --check
```

All passed, including 93 Rust tests. The browser run used the default URL shown above and an existing Playwright installation on `NODE_PATH`. Vite warned that the minified JavaScript chunk is 731.96 kB (195.75 kB gzipped). No dependencies or model changes were needed.

- The light workspace test checks actual rendered brightness, closed panels, the 13.2 m by 3.85 m studio frontage, room selection, storey and discipline changes, the plan, keyboard input isolation, a dynamically registered point picker and resizing from 1512 × 940 to 390 × 844. Screenshots were also reviewed at 1280 × 720.
- The initial extension test caught a room label intercepting a point pick. Labels now step aside while a tool is waiting for input. A drag leaves the pick pending and a click resolves it.
- The editing regression checks a new wall and toolbar undo/redo by wall count. It also checks equipment placement, routing, snap, cap, undo, live updates in another tab and first-system creation on a plain house.
- Browser checks used headless Chrome with software WebGL. The narrow viewport check does not exercise a physical touchscreen. Other browser engines and performance on large projects remain unverified. Wall, Polygon and Opening retain their earlier coordinate assumptions. The counter-rotated storey test covers Place and Route.

## Files

- `clients/viewer/index.html`, `clients/viewer/src/{actions,coordination,icons,main,schedules,viewport,workspace}.ts`, `clients/viewer/src/style.css`
- `clients/viewer/src/tools/{move,opening,place,polygon,pushpull,route,select,tape,wall}.ts`
- `clients/viewer/scripts/{test-coordination,test-workspace}.mjs`
- `README.md`, `examples/coordination.md`, `docs/ROADMAP.md`, `docs/epochs/10-modeling-workspace.md`, this journal entry and refreshed `docs/journal/coordination/{home,networks,plan,rooms}.jpg`
