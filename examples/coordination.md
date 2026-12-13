# Northlight Studio

[Load the model](coordination.intent.json) as one intent batch to explore an open-top design studio. The window walls face south and east. A steel and glulam frame spans the drafting benches, with a service room, tea point, review room and materials library across the north side. The roof and ceiling are omitted so the overhead routes remain visible.

## Start a disposable local model

Run from the repository root with Cargo, Node.js and pnpm installed. The temporary directory keeps this example separate from existing projects.

```sh
cargo build -p bimbo-cli
pnpm --dir clients/viewer install --frozen-lockfile
pnpm --dir clients/viewer build
db="$(mktemp -d)/studio.db"
target/debug/bimbo --db "$db" init --name "Northlight Studio" --id studio
target/debug/bimbo --db "$db" commit studio --base-rev 0 --file examples/coordination.intent.json
target/debug/bimbo --db "$db" serve --viewer-dir clients/viewer/dist --port 7331
```

Open [the studio](http://127.0.0.1:7331/?doc=studio). The document picker shows **Northlight Yard**, the site that contains Northlight Studio.

Drag to orbit, right-drag to pan and scroll to zoom. Click an element to see its details. **Browse** opens the schedules and model tree. **View** beside the storey selector opens the camera, discipline, section and visibility controls. The label changes with the active view. Click the compass to return to the isometric view. Use **⌘K** or **Ctrl+K** to find a command or object by name.

## Walk through the model

1. Compare rooms 101 to 105 in the ground floor plan. Their explicit space boundaries total 102.759 m², including the footprints of posts within those boundaries. The floor plate extends beyond the walls and measures 119.68 m². The comfort zone overlaps other zone memberships, so adding zone totals would count rooms twice.
2. Follow the supply duct from the suspended air unit to the studio diffuser. The same unit receives extract air from the review room. Look above the partitions to see how the two ducts pass beneath the beams.
3. Isolate the water and waste runs. Both connect the kitchenette sink to the riser through the low service opening. Waste falls 50 mm towards the riser over a 1.34 m horizontal run.
4. Compare the power and lighting conduits leaving a shared board. They have separate circuit codes and example loads. The data conduit follows the north wall to the wireless access point in the library. The sprinkler branch crosses the studio above the other services.

## Try a design change

1. Open **Browse → Rooms** and filter to **Design team**. Rooms 101 and 104 total 79.4922 m² before rounding. Export **CSV**. Choose **Overview** to see whole-project quantities in the selected phase.
2. Open **Browse → Systems** and select **Supply air**. Click the view control beside the storey selector and compare **Outline**, **Solid** and **Isolate**. Under **Floor plan**, click the cyan line to inspect its segment, then **Save SVG**. The sheet follows the selected phase. The route menu controls which networks are exported.
3. Return to **3D model**. Click the reset arrow beside the view name, choose **Edit model**, then **Route** or **R**. Choose a new supply air system, give it a distinct name and choose a duct profile. Click two points, change the next height in metres and place a third point. **Backspace** retracts a point, **Escape** cancels, and **Enter** saves the whole run. The tool uses the active storey and switches to all phases.
4. Open the new system under **Browse → Systems** and select an open end. Choose **Cap end** and confirm with **Apply**. The original 16 ports are already in use. For a free connector, press **F** to place a **Perforated supply plenum** at 2.52 m on the ground floor. Click a point, check the preview and choose **Apply**. The editor returns to Select. Return to the new system and click its other open end. Choose the plenum in **Available equipment ports** and review the proposed distance before choosing **Snap to port** and **Apply**. A snap moves the endpoint directly and changes the adjoining segment.
5. In **Browse → Checks**, choose **Model checks** to review remaining open ends. Undo each edit with **Cmd/Ctrl+Z**. The model revision advances on undo.

![Supply air selected on the ground floor plan](../docs/journal/coordination/plan.jpg)

To inspect the stored model after stopping the server with Ctrl+C, use the same shell and database.

```sh
target/debug/bimbo --db "$db" coordination studio
target/debug/bimbo --db "$db" quantities studio
target/debug/bimbo --db "$db" trace-system studio sys:power
target/debug/bimbo --db "$db" check studio
target/debug/bimbo --db "$db" clashes studio
target/debug/bimbo --db "$db" svg studio storey:ground --out "${db%/*}/ground.svg"
```

The eight networks illustrate coordination between selected endpoints. Rise, fall, colors, profiles, equipment and loads are example data. The model omits upstream services, complete coverage, supports, design calculations and compliance checks. An empty clash list means the modeled elements passed the engine's default geometric check.
