import { t as tx } from './i18n';
import type {Cut} from './sections';
import { Context, View } from './coordination';
import { button, draft } from './forms';
import { el } from './tools/helpers';
import type { CameraPose } from './viewport';

interface SavedView {
  title: string;
  pose: CameraPose;
  spread?: { pose: CameraPose; floor: string; gap: number; open: boolean };
  storey: string;
  phase: string;
  cuts?: Cut[];
  axis?: number;
  cut?: number;
  view: View;
  system: string;
  context: Context;
  zone: string;
  edges: boolean;
  spaces: boolean;
  clashes: boolean;
  grid: boolean;
  rebar: boolean;
}

function valid(v: SavedView) {
  const pt = (p: number[]) => Array.isArray(p) && p.length === 3 && p.every(Number.isFinite);
  const pose = (p: CameraPose) => p && ['perspective', 'orthographic'].includes(p.mode) &&
    pt(p.position) && pt(p.target) && Number.isFinite(p.halfHeight) && p.halfHeight > 0;
  return (
    v && pose(v.pose) &&
    (v.spread === undefined || (v.spread && pose(v.spread.pose) && typeof v.spread.floor === 'string' &&
      Number.isFinite(v.spread.gap) && v.spread.gap >= 0 && v.spread.gap <= 5 && typeof v.spread.open === 'boolean')) &&
    [v.title, v.storey, v.phase, v.system, v.zone].every(s => typeof s === 'string') &&
    Object.values(View).includes(v.view) &&
    Object.values(Context).includes(v.context) &&
    (v.cuts === undefined ? [0,1,2,3].includes(v.axis!) && Number.isFinite(v.cut) :
      Array.isArray(v.cuts) && v.cuts.length <= 3 &&
      v.cuts.every(c => c && [0,1,2].includes(c.axis) && Number.isFinite(c.position) && typeof c.flip === 'boolean') &&
      new Set(v.cuts.map(c => c.axis)).size === v.cuts.length) &&
    [v.edges, v.spaces, v.clashes, v.grid, v.rebar].every(b => typeof b === 'boolean')
  );
}

export function savedViews(
  host: HTMLElement,
  capture: () => Omit<SavedView, 'title'>,
  restore: (v: SavedView) => void,
) {
  function load(doc: string | null) {
    host.replaceChildren();
    if (!doc) return;
    const key = 'bimbo.views.1.' + doc;
    let items: SavedView[] = [];
    try {
      const data = JSON.parse(localStorage.getItem(key) ?? '[]');
      if (!Array.isArray(data) || !data.every(valid)) throw Error();
      items = data;
    } catch {
      host.append(el('div', 'edit-note', tx('Local views unavailable in this browser.')));
      return;
    }
    const save = (next: SavedView[]) => {
      localStorage.setItem(key, JSON.stringify(next));
      load(doc);
    };
    const add = button(tx('Save view…'), () => {
      const v = capture();
      const d = draft(tx('Save 3D view'), tx('Save view'));
      const title = d.text(tx('View name'), tx(v.view) + ' ' + (items.length + 1));
      d.note(tx('Keeps the camera, section and filters for this project in this browser.'));
      d.open(async () => {
        const name = title.value.trim();
        if (items.some(s => s.title === name)) throw Error(tx('Choose a different name.'));
        save([...items, { ...v, title: name }]);
      });
    });
    host.append(add);
    for (const item of items) {
      const row = el('div', 'saved-view');
      const recall = button(item.title, () => restore(item));
      const remove = button('×', () => {
        const d = draft(tx('Remove saved view?'), tx('Remove'));
        d.note(item.title);
        d.open(async () => save(items.filter(v => v !== item)));
      });
      remove.setAttribute('aria-label', tx('Remove view ') + item.title);
      row.append(recall, remove);
      host.append(row);
    }
  }
  return load;
}
