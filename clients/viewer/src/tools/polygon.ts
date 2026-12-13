import { t as tx } from '../i18n';
import type { BimboTool } from '../sdk';
import { el, sdk, previewBoxes, type Point3, vertexHistory } from './helpers';
import { storeyContext, toLocal } from './storey';

enum Shape {
  Wall = 'wall',
  Slab = 'slab',
  Room = 'space',
  Mass = 'mass',
}

export function createPolygonTool() {
  return outlineTool(false);
}

// One draft owns its vertices, history and original model revision.
// Nothing (including the fallback assembly) is written until Finish.
export function outlineTool(wall: boolean): BimboTool {
  const shape = el('select', 'tool-opt-select');
  shape.setAttribute('aria-label', tx('Draw'));
  for (const [text, value] of Object.entries(Shape)) {
    if ((value === Shape.Wall) === wall) shape.add(new Option(tx(text), value));
  }
  const assembly = el('select', 'tool-opt-select');
  assembly.setAttribute('aria-label', wall ? tx('Wall type') : tx('Slab type'));
  const height = el('input', 'tool-opt-input');
  height.type = 'number';
  height.min = '0.001';
  height.step = 'any';
  height.value = '3';
  const heightLabel = el('label', 'tool-opt-label', tx('Height (m)'));
  heightLabel.append(height);
  const offset = el('input', 'tool-opt-input');
  offset.type = 'number';
  offset.step = 'any';
  offset.value = '0';
  const planeLabel = el('label', 'tool-opt-label', tx('Plane offset (m)'));
  planeLabel.append(offset);
  const close = el('input');
  close.type = 'checkbox';
  const closedLabel = el('label', 'tool-opt-check');
  closedLabel.append(close, tx('Close loop'));
  const finish = el('button', 'btn primary-action', tx('Finish'));
  finish.title = tx('Save drawing (Enter)');
  finish.setAttribute('aria-keyshortcuts', 'Enter');
  const closed = () => !wall || close.checked;
  let session = 0;
  let historyStep: (redo: boolean) => boolean = () => false;
  async function activate() {
    const b = sdk(),
      token = ++session,
      rev = b.revision(),
      doc = b.docId();
    const storey = b.getActiveStorey();
    const previous = assembly.value;
    finish.disabled = assembly.disabled = true;
    const context = storey && (await storeyContext(storey.id, rev, ['AssemblyType']));
    const current = () => {
      if (token !== session) return false;
      if (doc === b.docId() && rev === b.revision() && storey?.id === b.getActiveStorey()?.id) return true;
      b.setActiveTool('select');
      b.showStatus(tx('Model changed · Restart drawing on the latest revision'));
      return false;
    };
    if (!current()) return;
    if (!context && wall) {
      b.showStatus(tx('Create a storey to draw walls'));
      return;
    }
    if (!context) shape.value = Shape.Mass;
    shape.disabled = !context;
    const usage = wall ? Shape.Wall : Shape.Slab;
    const thickness = wall ? 0.2 : 0.25;
    const types = context?.items.filter((t) => t.usage === usage) ?? [];
    const fallback = 'Default ' + usage + ' ' + thickness * 1000 + ' mm';
    const fallbackLabel = tx('Default ' + usage) + ' ' + thickness * 1000 + tx(' mm');
    assembly.replaceChildren(
      ...types.map((t) => new Option(t.name, t.id)),
      new Option('+ ' + fallbackLabel, ''),
    );
    if (types.some((t) => t.id === previous)) assembly.value = previous;
    assembly.disabled = false;
    offset.disabled = false;
    offset.value = '0';
    let elev = context?.elevation ?? 0;
    const frame = context?.frames.get(context.owner.id) ?? [];
    const draft = vertexHistory();
    const { points } = draft;
    let saving = false;
    const sync = (hover?: Point3) => {
      if (saving || token !== session) return;
      const isSlab = shape.value === Shape.Slab;
      assembly.hidden = !wall && !isSlab;
      heightLabel.hidden = isSlab;
      finish.disabled = points.length < (closed() ? 3 : 2) || (!isSlab && !(height.valueAsNumber > 0));
      const last = points.at(-1);
      const preview = last && hover ? [...points, hover] : points;
      const closeLoop = closed() && preview.length > 2;
      const edges = preview.length > 1 ? [{ points: preview, color: '#1464d2', closed: closeLoop }] : [];
      const boxes: Point3[][] = [];
      if (wall && edges.length && Number.isFinite(height.valueAsNumber)) {
        const top = preview.map<Point3>(([x, y, z]) => [x, y, z + height.valueAsNumber]);
        const layers = types.find((t) => t.id === assembly.value)?.layers as
          | { thickness: number }[]
          | undefined;
        const half = (layers?.reduce((sum, l) => sum + l.thickness, 0) ?? thickness) / 2;
        for (let i = 1; i < preview.length + Number(closeLoop); i++) {
          const a = preview[i - 1]!,
            b = preview[i % preview.length]!;
          const dx = b[0] - a[0],
            dy = b[1] - a[1],
            length = Math.hypot(dx, dy);
          if (length < 1e-4) continue;
          const nx = (-dy * half) / length,
            ny = (dx * half) / length;
          boxes.push(
            [elev, elev + height.valueAsNumber].flatMap<Point3>((z) => [
              [a[0] - nx, a[1] - ny, z],
              [b[0] - nx, b[1] - ny, z],
              [b[0] + nx, b[1] + ny, z],
              [a[0] + nx, a[1] + ny, z],
            ]),
          );
        }
        edges.push({ points: top, color: '#1464d2', closed: closeLoop });
        preview.forEach((p, i) => edges.push({ points: [p, top[i]!], color: '#1464d2', closed: false }));
      }
      if (wall) previewBoxes(boxes);
      b.setPreviewLines(edges);
      const dist =
        hover && last ? Math.hypot(hover[0] - last[0], hover[1] - last[1]).toFixed(3) + tx(' m · ') : '';
      b.showStatus(
        (context?.floor.name ?? tx('Site')) +
          ' · ' +
          dist +
          (points.length
            ? points.length +
              (points.length === 1 ? tx(' point · ') : tx(' points · ')) +
              (finish.disabled ? tx('Add point') : tx('Enter to finish'))
            : tx('Choose start')),
      );
    };
    const nextPoint = async () => {
      sync();
      offset.disabled = points.length > 0;
      elev = (context?.elevation ?? 0) + offset.valueAsNumber;
      if (!Number.isFinite(elev)) {
        b.cancelPick();
        b.showStatus(tx('Enter a height in metres'));
        return;
      }
      const p = await b.pickPoint(elev, sync, points);
      if (!p || saving || !current()) return;
      const last = points.at(-1);
      if (!last || Math.hypot(last[0] - p[0], last[1] - p[1]) > 1e-4) draft.push(p);
      void nextPoint();
    };
    offset.oninput = nextPoint;
    assembly.onchange = shape.onchange = close.onchange = height.oninput = () => sync();
    historyStep = (redo) => {
      if (!saving && current()) {
        draft.step(redo);
        if (points.length) offset.value = String(points[0]![2] - (context?.elevation ?? 0));
        void nextPoint();
      }
      return true;
    };
    finish.onclick = async () => {
      if (finish.disabled || saving || !current()) return;
      const mass = shape.value === Shape.Mass;
      const outer = points.map((p) => (mass ? p : toLocal(p, frame)).slice(0, 2));
      const geometry = { kind: 'polygon', outer, holes: [] };
      const h = height.valueAsNumber;
      const typeId = assembly.value || '$assembly';
      const storeyId = storey?.id;
      const intent = wall
        ? {
            type: 'createWallChain',
            storeyId,
            typeId,
            namePrefix: 'Wall',
            points: outer,
            baseOffset: offset.valueAsNumber,
            closed: closed(),
            height: h,
          }
        : mass
          ? {
              type: 'createMass',
              name: 'Mass',
              form: { mode: 'extruded', base: geometry, baseOffset: elev, height: h },
            }
          : shape.value === Shape.Room
            ? {
                type: 'createSpace',
                storeyId,
                name: 'Room',
                function: 'living',
                geometry,
                height: h,
                baseOffset: offset.valueAsNumber,
              }
            : {
                type: 'createSlab',
                storeyId,
                typeId,
                name: 'Slab',
                kind: 'floor',
                geometry,
                elevationOffset: offset.valueAsNumber,
              };
      const createType = !assembly.hidden && !assembly.value;
      const request = createType
        ? {
            type: 'batch',
            items: [
              {
                as: '$concrete',
                intent: {
                  type: 'createMaterial',
                  name: 'Concrete',
                  category: 'concrete',
                  color: '#cbd5e1',
                  opacity: 1,
                },
              },
              {
                as: typeId,
                intent: {
                  type: 'createAssemblyType',
                  name: fallback,
                  usage,
                  layers: [{ materialId: '$concrete', thickness, role: 'structure' }],
                },
              },
              { intent },
            ],
          }
        : intent;
      saving = true;
      b.cancelPick();
      syncControls(true);
      b.showStatus(tx('Saving…'));
      try {
        await b.commit(request);
        if (session !== token) return;
        b.setActiveTool('select');
        b.showStatus(tx('Drawing saved · Ctrl / ⌘ Z to undo'));
      } catch (error) {
        if (!current()) return;
        saving = false;
        syncControls(false);
        void nextPoint();
        b.showStatus(String(error));
      }
    };
    function syncControls(disabled: boolean) {
      assembly.disabled = close.disabled = height.disabled = finish.disabled = disabled;
      shape.disabled = disabled || !context;
    }
    syncControls(false);
    void nextPoint();
  }
  return {
    id: wall ? 'wall' : 'polygon',
    label: wall ? tx('Wall') : tx('Polygon'),
    hotkey: wall ? 'W' : 'S',
    hint: wall ? tx('Draw a wall chain on this storey') : tx('Draw a slab, room or mass'),
    onActivate: activate,
    onDeactivate: () => {
      ++session;
      finish.onclick = null;
      historyStep = () => false;
    },
    historyStep: (redo) => historyStep(redo),
    onKeyDown: (e) => {
      if (e.key === 'Enter' || e.key === 'Backspace') {
        e.preventDefault();
        if (e.key === 'Backspace') historyStep(false);
        else if (!e.repeat) finish.click();
      }
    },
    renderOptions: (container) => {
      if (!wall) container.append(shape);
      container.append(assembly, planeLabel, heightLabel);
      if (wall) container.append(closedLabel);
      container.append(finish);
    },
  };
}
