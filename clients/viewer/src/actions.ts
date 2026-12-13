import { t as tx } from './i18n';
import { icon } from './icons';
import { el } from './tools/helpers';

export interface Action {
  label: string;
  section: string;
  artwork: string;
  run: () => void;
  shortcut?: string;
  keywords?: string;
}

// Build the list on demand so tools registered after startup appear immediately.
export function commandMenu(actions: (query: string) => Action[]) {
  const dialog = el('dialog', 'command-menu');
  dialog.setAttribute('aria-label', tx('Commands'));
  const field = el('div', 'command-input');
  const input = el('input');
  input.placeholder = tx('Find a tool, view or object…');
  input.setAttribute('aria-label', tx('Search commands'));
  input.setAttribute('role', 'combobox');
  input.setAttribute('aria-expanded', 'true');
  input.autocomplete = 'off';
  const list = el('div', 'command-list');
  list.id = 'command-results';
  list.setAttribute('role', 'listbox');
  input.setAttribute('aria-controls', list.id);
  const close = el('button', 'btn', 'Esc');
  close.setAttribute('aria-label', tx('Close commands'));
  close.onclick = () => dialog.close();
  field.append(icon('search'), input, close);
  dialog.append(field, list);
  document.body.append(dialog);

  let cursor = 0;
  let rows: HTMLButtonElement[] = [];
  function choose(index: number) {
    rows[cursor]?.setAttribute('aria-selected', 'false');
    cursor = index;
    const row = rows[cursor];
    if (row) {
      row.setAttribute('aria-selected', 'true');
      input.setAttribute('aria-activedescendant', row.id);
      row.scrollIntoView({ block: 'nearest' });
    } else input.removeAttribute('aria-activedescendant');
  }

  function update() {
    const query = input.value.toLowerCase().trim();
    const matches = actions(query).filter(item =>
      [item.label, item.section, item.keywords, item.shortcut].join(' ').toLowerCase().includes(query));
    list.replaceChildren();
    rows = matches.map((action, index) => {
      const row = el('button', 'command-row');
      row.id = 'result-' + index;
      row.tabIndex = -1;
      row.setAttribute('role', 'option');
      row.append(icon(action.artwork), el('span', '', action.label), el('small', '', action.section));
      if (action.shortcut) row.append(el('kbd', '', action.shortcut));
      row.onclick = () => {
        dialog.close();
        action.run();
      };
      list.append(row);
      return row;
    });
    if (!rows.length) list.append(el('p', 'empty-hint', tx('No results. Try a tool or room name.')));
    choose(0);
  }

  input.oninput = update;
  dialog.onkeydown = event => {
    event.stopPropagation();
    if (event.target !== input) return;
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      rows[cursor]?.click();
    } else if (['ArrowDown', 'ArrowUp'].includes(event.key) && rows.length) {
      event.preventDefault();
      choose((cursor + (event.key === 'ArrowUp' ? -1 : 1) + rows.length) % rows.length);
    }
  };
  dialog.onclick = event => { if (event.target === dialog) dialog.close(); };
  return {
    show(query = '') {
      input.value = query;
      dialog.showModal();
      update();
      input.focus();
      input.select();
    },
    refresh() { if (dialog.open) update(); },
  };
}
