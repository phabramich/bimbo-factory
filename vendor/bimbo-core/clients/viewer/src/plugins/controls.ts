import { t } from '../i18n';
import { button } from '../forms';
import { el } from '../tools/helpers';
import { Kind, type Field, type Plugin, type Values } from './definition';

export function controls(
  host: HTMLElement,
  plugin: Plugin,
  values: Values,
  name: (id: string) => string,
  changed: () => void,
  pick: (field: Field, done: (value: unknown) => void) => void,
  run: (id: string) => void,
  initialTab?: string,
) {
  const tabs = [...new Set([...plugin.fields, ...plugin.actions].flatMap((f) => (f.tab ? [f.tab] : [])))];
  let tab = initialTab && tabs.includes(initialTab) ? initialTab : tabs[0];
  const refresh: (() => void)[] = [];
  const update = () => refresh.forEach((f) => f());
  if (tabs.length) {
    const row = el('div', 'plugin-tabs');
    for (const key of tabs) {
      const choice = button(key, () => {
        if (tab !== key) changed();
        tab = key;
        update();
      });
      refresh.push(() => choice.setAttribute('aria-pressed', String(tab === key)));
      row.append(choice);
    }
    host.append(row);
  }
  const groups = new Map<string, HTMLDetailsElement>();
  for (const f of plugin.fields) {
    const field = el('div', 'plugin-field');
    const label = el('label', '', f.label);
    label.htmlFor = 'field-' + f.id;
    field.append(label);
    let parent = host;
    if (f.group) {
      let group = groups.get(f.group);
      if (!group) {
        group = el('details', 'plugin-group');
        group.open = true;
        group.append(el('summary', '', f.group));
        groups.set(f.group, group);
        host.append(group);
      }
      parent = group;
    }
    parent.append(field);
    refresh.push(() => {
      field.hidden = !!((f.tab && f.tab !== tab) || (f.when && values[f.when.field] !== f.when.equals));
    });
    const set = (v: unknown) => {
      values[f.id] = v;
      changed();
      update();
    };
    let control: HTMLButtonElement | HTMLInputElement | HTMLSelectElement;
    if (f.type === Kind.Entity || f.type === Kind.Point) {
      const choose = button('', () => pick(f, set));
      const clear = button('×', () => set(null));
      clear.setAttribute('aria-label', t('Clear') + ' · ' + f.label);
      const wrap = el('div', 'pick-field');
      wrap.append(choose, clear);
      field.append(wrap);
      refresh.push(() => {
        const v = values[f.id];
        clear.hidden = v === null;
        choose.textContent = Array.isArray(v)
          ? v.map((n) => n.toFixed(3)).join(' · ')
          : typeof v === 'string'
            ? name(v)
            : f.type === Kind.Entity
              ? t('Pick an element')
              : t('Pick a point');
        choose.title = choose.textContent;
      });
      control = choose;
    } else if (f.type === Kind.Select) {
      const drop = el('select');
      for (const option of f.options!) drop.add(new Option(option, option));
      drop.value = String(values[f.id]);
      drop.onchange = () => set(drop.value);
      field.append(drop);
      control = drop;
    } else {
      const input = el('input');
      input.type = f.type;
      if (f.type === Kind.Check) {
        field.classList.add('boolean');
        input.checked = values[f.id] === true;
        input.onchange = () => set(input.checked);
      } else {
        const numeric = f.type !== Kind.Text;
        if (numeric) {
          if (f.min !== undefined) input.min = String(f.min);
          if (f.max !== undefined) input.max = String(f.max);
          input.step = String(f.step ?? 'any');
        } else input.maxLength = 2048;
        input.value = String(values[f.id]);
        if (f.type === Kind.Range) {
          const out = el('output');
          refresh.push(() => (out.textContent = input.value));
          label.append(out);
        }
        input.oninput = () => set(numeric ? input.valueAsNumber : input.value);
      }
      field.append(input);
      control = input;
    }
    control.id = label.htmlFor;
    control.setAttribute('aria-label', f.label);
  }
  for (const group of groups.values()) {
    refresh.push(() => {
      group.hidden = !group.querySelector('.plugin-field:not([hidden])');
    });
  }
  for (const a of plugin.actions) {
    const item = button(a.label, () => run(a.id));
    item.classList.add('plugin-command');
    refresh.push(() => (item.hidden = !!a.tab && a.tab !== tab));
    host.append(item);
  }
  update();
  return () => tab;
}
