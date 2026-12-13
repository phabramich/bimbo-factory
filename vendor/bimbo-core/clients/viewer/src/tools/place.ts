import { t as tx } from '../i18n';
import type { BimboTool } from '../sdk';
import { el, sdk, previewBoxes, type Point3 } from './helpers';
import { storeyContext, toLocal, toWorld } from './storey';

export function createPlaceTool(): BimboTool {
  const family = el('select', 'tool-opt-select');
  family.setAttribute('aria-label', tx('Family type'));
  family.title = tx('Choose a family type to place');
  const label = el('label', 'tool-opt-label', tx('Height (m)'));
  const height = el('input', 'tool-opt-input');
  height.type = 'number';
  height.step = 'any';
  height.setAttribute('aria-label', tx('Placement height above storey'));
  height.title = tx('Height above this storey in metres');
  label.append(height);
  let session = 0;

  async function activate() {
    const bimbo = sdk();
    const token = ++session;
    const doc = bimbo.docId();
    const storey = bimbo.getActiveStorey();
    const revision = bimbo.revision();
    const previous = family.value;
    family.disabled = height.disabled = true;
    family.replaceChildren();
    height.value = '0';
    if (!doc || !storey) {
      bimbo.showStatus(tx('Create a storey before placing a family'));
      return;
    }
    const current = () => {
      if (token !== session) return false;
      if (doc === bimbo.docId() && revision === bimbo.revision() && storey.id === bimbo.getActiveStorey()?.id)
        return true;
      bimbo.setActiveTool('select');
      bimbo.showStatus(tx('Model or storey changed. Press F to restart.'));
      return false;
    };
    const { frames, owner, elevation, items, floor } = await storeyContext(storey.id, revision, [
      'FamilyType',
    ]);
    if (!current()) return;
    const types = items.filter(t => ['free', 'floor'].includes(String(t.hosting ?? 'free')));
    if (!types.length) {
      bimbo.showStatus(tx('Add a family type that supports free placement'));
      return;
    }
    const counts = new Map<string, number>();
    for (const t of types) counts.set(t.name, (counts.get(t.name) ?? 0) + 1);
    family.replaceChildren(
      ...types.map(t => {
        const option = new Option(counts.get(t.name) === 1 ? t.name : `${t.name} · ${t.id}`, t.id);
        option.title = t.id;
        return option;
      }),
    );
    if (types.some(t => t.id === previous)) family.value = previous;
    family.disabled = height.disabled = false;
    let pick = 0;
    async function place() {
      const cursor = ++pick;
      bimbo.cancelPick();
      bimbo.clearPreview();
      const offset = height.valueAsNumber;
      const z = elevation + offset;
      if (!Number.isFinite(z)) {
        bimbo.showStatus(tx('Enter a height in metres'));
        return;
      }
      bimbo.showStatus(floor.name + tx(' · Click to preview · Esc to cancel'));
      const frame = frames.get(owner.id)!;
      const preview = (p: Point3) => {
        const shape = types.find(t => t.id === family.value)?.shape as
          | {
              items?: Array<{
                min?: Point3;
                max?: Point3;
                base?: Point3;
                radius?: number;
                height?: number;
              }>;
            }
          | undefined;
        const [x, y, h] = toLocal(p, frame);
        const lines = (shape?.items ?? []).slice(0, 40).flatMap(part => {
          const [a, c, l] = part.base ?? [0, 0, 0],
            r = part.radius ?? 0;
          const min = part.min ?? [a - r, c - r, l],
            max = part.max ?? [a + r, c + r, l + (part.height ?? 0)];
          return [min[2], max[2]].map(level => ({
            closed: true,
            color: '#125ee1',
            points: [
              [min[0], min[1]],
              [max[0], min[1]],
              [max[0], max[1]],
              [min[0], max[1]],
            ].map(([dx, dy]) => toWorld([x + dx!, y + dy!, h + level], frame)),
          }));
        });
        const boxes: Point3[][] = [];
        for (let i = 0; i < lines.length; i += 2) boxes.push([...lines[i]!.points, ...lines[i + 1]!.points]);
        previewBoxes(boxes);
        bimbo.setPreviewLines(
          lines.length ? lines : [{ start: p, end: [p[0], p[1], p[2] + 0.3], color: '#125ee1' }],
        );
      };
      const point = await bimbo.pickPoint(z, preview);
      if (!point || cursor !== pick || !current()) return;
      const [x, y] = toLocal(point, frames.get(owner.id)!);
      const type = types.find(t => t.id === family.value);
      if (!type) return;
      preview(point);
      family.disabled = height.disabled = true;
      try {
        const accepted = await bimbo.review(
          tx('Place ') + type.name + '?',
          floor.name +
            ' · X ' +
            x.toFixed(3) +
            ' · Y ' +
            y.toFixed(3) +
            tx(' · Height ') +
            offset.toFixed(3) +
            tx(' m'),
        );
        if (!current()) return;
        if (!accepted) {
          bimbo.setActiveTool('select');
          return;
        }
        await bimbo.commit({
          type: 'placeFamilyInstance',
          storeyId: floor.id,
          typeId: type.id,
          name: type.name,
          placement: { mode: 'free', placement: { position: [x, y, offset], rotation: [0, 0, 0, 1] } },
        });
        if (token !== session) return;
        bimbo.setActiveTool('select');
        bimbo.showStatus(tx('Placed ') + type.name + tx(' · Ctrl / ⌘ Z to undo'));
      } catch (error) {
        if (token !== session) return;
        bimbo.setActiveTool('select');
        bimbo.showStatus(tx('Could not place family · ') + String(error));
      }
    }
    family.onchange = height.oninput = place;
    height.onkeydown = event => {
      if (event.key === 'Escape') bimbo.setActiveTool('select');
      if (event.key === 'Enter') height.blur();
    };
    void place();
  }

  return {
    id: 'place',
    label: tx('Place'),
    hotkey: 'F',
    hint: tx('Choose a family type and height above this storey. Click to preview, then Apply.'),
    onActivate: activate,
    onDeactivate: () => {
      ++session;
    },
    renderOptions: container => container.append(family, label),
  };
}
