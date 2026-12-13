import { el } from './tools/helpers';
import { t as tx } from './i18n';
import { icon } from './icons';
import type { BimViewport } from './viewport';

export interface Cut {
  axis: number;
  position: number;
  flip: boolean;
}

export function sections(
  host: HTMLElement,
  trigger: HTMLButtonElement,
  viewport: BimViewport,
  update: () => void,
) {
  const keys = ['X', 'Y', 'Z'];
  let cuts: Cut[] = [];
  let active: Cut | undefined;
  const title = el('div', 'section-caption', tx('Section planes'));
  const axes = el('div', 'cut-axes');
  host.append(title, axes);
  const controls = el('div', 'cut-controls');
  const label = el('strong');
  const slider = el('input');
  slider.type = 'range';
  slider.step = '0.001';
  slider.setAttribute('aria-label', tx('Cut position'));
  const position = el('input');
  position.type = 'number';
  position.step = 'any';
  position.setAttribute('aria-label', tx('Cut coordinate (m)'));
  function action(name: string, key: string, run: () => void) {
    const button = el('button', 'action');
    button.title = name;
    button.setAttribute('aria-label', name);
    button.onclick = run;
    button.append(icon(key));
    return button;
  }
  const flip = action(tx('Reverse cut'), 'flip', () => {
    if (active) active.flip = !active.flip;
    update();
  });
  const remove = action(tx('Remove cut'), 'close', () => {
    cuts = cuts.filter((c) => c !== active);
    active = cuts.at(-1);
    update();
  });
  const clear = el('button', 'clear-section', tx('Clear all'));
  clear.onclick = () => {
    restore([]);
    update();
  };
  controls.append(label, position, tx('m'), flip, remove, slider);
  title.append(clear);
  const buttons = keys.map((key, axis) => {
    const button = el('button', 'axis-cut', key);
    button.title = tx('Cut ' + key);
    button.setAttribute('aria-label', button.title);
    button.onclick = () => {
      const bounds = viewport.getBounds();
      if (!bounds) return;
      const cut = cuts.find((c) => c.axis === axis);
      if (cut && active === cut) return;
      active = cut ?? { axis, position: (bounds.min[axis]! + bounds.max[axis]!) / 2, flip: false };
      if (!cut) cuts.push(active);
      update();
    };
    axes.append(button);
    return button;
  });
  host.append(controls);
  function set(value: number) {
    if (!active || !Number.isFinite(value)) return;
    slider.value = String(value);
    active.position = slider.valueAsNumber;
    position.value = active.position.toFixed(3);
    const detail = buttons[active.axis]?.querySelector('small');
    if (detail) detail.textContent = position.value + ' ' + tx('m');
    viewport.setSections(cuts);
  }
  slider.oninput = () => set(slider.valueAsNumber);
  slider.onchange = update;
  position.onchange = () => {
    set(position.valueAsNumber);
    update();
  };
  position.onkeydown = (e) => {
    if (e.key === 'Enter') position.blur();
  };
  function apply() {
    const bounds = viewport.getBounds();
    trigger.setAttribute('aria-pressed', String(cuts.length > 0));
    buttons.forEach((b, axis) => {
      b.disabled = !bounds || bounds.min[axis] === bounds.max[axis];
      b.setAttribute('aria-pressed', String(cuts.some((c) => c.axis === axis)));
      b.classList.toggle('current', active?.axis === axis);
      const cut = cuts.find((c) => c.axis === axis);
      b.textContent = (cut ? '' : '＋ ') + keys[axis];
      if (cut) b.append(el('small', '', cut.position.toFixed(3) + ' ' + tx('m')));
    });
    controls.hidden = !active || !bounds;
    clear.hidden = cuts.length < 2;
    if (active && bounds) {
      const axis = active.axis;
      label.textContent = tx('Cut ' + keys[axis]);
      slider.min = String(Math.floor(bounds.min[axis]! * 1000) / 1000);
      slider.max = String(Math.ceil(bounds.max[axis]! * 1000) / 1000);
      flip.setAttribute('aria-pressed', String(active.flip));
      set(active.position);
    } else viewport.setSections([]);
  }
  function restore(values: Cut[]) {
    cuts = values.map((value) => ({ ...value }));
    active = cuts.at(-1);
    apply();
  }
  return { apply, restore, read: () => cuts.map((c) => ({ ...c })) };
}
