import { t as tx } from './i18n';
import type { StoreyOverview } from './api';
import { draft, functions } from './forms';
import { sdk } from './tools/helpers';

interface Step {
  as?: string;
  intent: Record<string, unknown>;
}
const rectangle = (x: number, y: number, w: number, h: number) => ({
  kind: 'polygon',
  outer: [
    [x, y],
    [x + w, y],
    [x + w, y + h],
    [x, y + h],
  ],
});

// All dimensions here are in the storey frame. Four separate walls leave
// their IDs available as opening hosts in the same transaction.
function roomFields(d: ReturnType<typeof draft>, newBuilding: boolean) {
  const name = d.text(tx('Room name'), 'Studio');
  const use = d.select(tx('Use'), 'office', functions);
  const w = d.number(tx('Inside width (m)'), 6, 0.5);
  const h = d.number(tx('Inside depth (m)'), 4, 0.5);
  const x = d.number(tx('Corner X (m)'), 0);
  const y = d.number(tx('Corner Y (m)'), 0);
  const area = d.note('');
  const update = () => {
    const size = w.valueAsNumber * h.valueAsNumber;
    area.textContent = Number.isFinite(size) && size > 0 ? size.toFixed(2) + tx(' m² inside the wall faces') : '';
  };
  w.oninput = h.oninput = update;
  update();
  const floor = d.check(tx('Add floor slab · 200 mm'), newBuilding);
  const walls = d.check(tx('Add enclosing walls · 200 mm'), newBuilding);
  const openings = d.check(tx('Include entrance and window'), newBuilding);
  walls.onchange = () => {
    openings.disabled = !walls.checked;
  };
  walls.onchange(new Event('change'));
  return (storeyId: string, height: number, items: Step[]) => {
    const [a, b, width, depth] = [
      x.valueAsNumber,
      y.valueAsNumber,
      w.valueAsNumber,
      h.valueAsNumber,
    ] as const;
    const label = name.value.trim();
    const host = { storeyId };
    const t = 0.2;
    const inset = walls.checked ? t : 0;
    const heightClear = height - (floor.checked ? t : 0);
    if (heightClear <= 0) throw Error(tx('The storey is lower than the floor thickness.'));
    items.push({
      intent: {
        type: 'createSpace',
        ...host,
        name: label,
        function: use.value,
        height: heightClear,
        geometry: rectangle(a, b, width, depth),
      },
    });
    if (!floor.checked && !walls.checked) return;
    const usage = walls.checked ? ['wall'] : [];
    if (floor.checked) usage.push('slab');
    items.push({
      as: '$finish',
      intent: {
        type: 'createMaterial',
        name: label + ' · mineral',
        category: 'concrete',
        color: '#E4E0DA',
        opacity: 1,
      },
    });
    for (const kind of usage)
      items.push({
        as: '$' + kind,
        intent: {
          type: 'createAssemblyType',
          name: label + ' · ' + kind + ' 200',
          usage: kind,
          layers: [{ materialId: '$finish', role: 'structure', thickness: t }],
        },
      });
    if (floor.checked)
      items.push({
        intent: {
          type: 'createSlab',
          ...host,
          name: label + ' · floor',
          kind: 'floor',
          typeId: '$slab',
          geometry: rectangle(a - inset, b - inset, width + 2 * inset, depth + 2 * inset),
        },
      });
    if (!walls.checked) return;
    const edges = [
      [
        [a - t, b - t / 2],
        [a + width + t, b - t / 2],
      ],
      [
        [a + width + t / 2, b],
        [a + width + t / 2, b + depth],
      ],
      [
        [a + width + t, b + depth + t / 2],
        [a - t, b + depth + t / 2],
      ],
      [
        [a - t / 2, b + depth],
        [a - t / 2, b],
      ],
    ];
    edges.forEach(([start, end], i) =>
      items.push({
        as: '$edge' + i,
        intent: {
          type: 'createWall',
          ...host,
          name: label + ' · ' + ['South', 'East', 'North', 'West'][i],
          typeId: '$wall',
          height: heightClear,
          start,
          end,
        },
      }),
    );
    if (openings.checked) {
      if (width < 1.6 || heightClear < 2.32)
        throw Error(tx('For these openings use at least 1.6 m width and 2.32 m clear height.'));
      items.push(
        {
          intent: {
            type: 'createOpening',
            wallId: '$edge0',
            kind: 'door',
            name: 'Entrance',
            width: 0.9,
            height: 2.1,
            offsetAlongAxis: 0.45,
            sillHeight: 0,
          },
        },
        {
          intent: {
            type: 'createOpening',
            wallId: '$edge2',
            kind: 'window',
            name: 'Window',
            width: 1.4,
            height: 1.4,
            sillHeight: 0.9,
            offsetAlongAxis: (width - 1.4) / 2 + t,
          },
        },
      );
    }
  };
}

export function projectSetup(create: (name: string, intent: unknown) => Promise<void>, emptyName?: string) {
  const d = draft(emptyName ? tx('Set up building') : tx('New project'), emptyName ? tx('Set up') : tx('Create project'));
  const name = d.text(emptyName ? tx('Building name') : tx('Project name'), emptyName ?? tx('Untitled project'));
  const count = d.number(tx('Storeys'), 1, 1);
  count.max = '100';
  count.step = '1';
  const height = d.number(tx('Floor to floor (m)'), 3.2, 0.3);
  const starter = d.check(tx('Start with a room on Level 1'), true);
  const start = d.body.childElementCount;
  const room = roomFields(d, true);
  const extra = Array.from(d.body.children).slice(start) as HTMLElement[];
  starter.onchange = () => {
    for (const child of extra) {
      child.hidden = !starter.checked;
      for (const input of child.querySelectorAll<HTMLInputElement | HTMLSelectElement>('input,select'))
        if (input.type !== 'checkbox') input.disabled = !starter.checked;
    }
  };
  d.open(async () => {
    const items: Step[] = [{ as: '$building', intent: { type: 'createBuilding', name: name.value.trim() } }];
    for (let i = 0; i < count.valueAsNumber; i++)
      items.push({
        as: '$level' + i,
        intent: {
          type: 'createStorey',
          buildingId: '$building',
          name: 'Level ' + (i + 1),
          height: height.valueAsNumber,
          elevation: i * height.valueAsNumber,
          kind: i ? 'typical' : 'ground',
        },
      });
    if (starter.checked) room('$level0', height.valueAsNumber, items);
    await create(name.value.trim(), { type: 'batch', items });
  });
}

export function addRoom(storey: StoreyOverview, done: () => void) {
  const b = sdk(),
    doc = b.docId(),
    rev = b.revision();
  const d = draft(tx('Add room'), tx('Create room'));
  d.dialog.classList.add('property-edit');
  d.note(storey.name + ' · corner is relative to the storey origin.');
  const room = roomFields(d, false);
  d.open(async () => {
    const items: Step[] = [];
    room(storey.id, storey.height, items);
    if (b.docId() !== doc || b.revision() !== rev) throw Error(tx('Project changed. Reopen Add room.'));
    await b.commit({ type: 'batch', items });
    if (b.docId() === doc) done();
  });
}
