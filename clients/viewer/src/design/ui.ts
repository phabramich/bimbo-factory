export interface Open {
  impact: (id: string) => void;
  select?: (id: string) => void;
}
export function add<K extends keyof HTMLElementTagNameMap>(host: HTMLElement, tag: K, text = '', cls = '') {
  const item = document.createElement(tag);
  item.textContent = text;
  item.className = cls;
  host.append(item);
  return item;
}

export function button(host: HTMLElement, label: string, click: () => void) {
  const b = add(host, 'button', label);
  b.type = 'button';
  b.onclick = click;
  return b;
}
export function select(host: HTMLElement, title: string, values: [string, string][], initial?: string) {
  const field = add(host, 'label', title);
  const el = add(field, 'select');
  el.setAttribute('aria-label', title);
  for (const [id, name] of values) el.add(new Option(name, id));
  if (initial !== undefined && values.some(([id]) => id === initial)) el.value = initial;
  return el;
}
export function input(host: HTMLElement, title: string, value: string) {
  const f = add(host, 'label', title);
  const el = add(f, 'input');
  el.setAttribute('aria-label', title);
  el.value = value;
  return el;
}
export function table(host: HTMLElement, headers: string[]) {
  const wrap = add(host, 'div', '', 'bd-table');
  const table = add(wrap, 'table');
  const head = add(add(table, 'thead'), 'tr');
  headers.forEach((h) => add(head, 'th', h));
  return add(table, 'tbody');
}
export function row(body: HTMLTableSectionElement, values: string[]) {
  const r = add(body, 'tr');
  values.forEach((v) => add(r, 'td', v));
  return add(r, 'td');
}
