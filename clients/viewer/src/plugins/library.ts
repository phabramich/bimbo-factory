import { t } from '../i18n';
import { definition, type Plugin } from './definition';
import { examples } from './examples';
import { checkSyntax } from './runtime';

export enum Scope {
  Sample = 'example',
  Draft = 'session',
  Saved = 'personal',
}
export interface Entry {
  plugin: Plugin;
  version: string;
  scope: Scope;
}
const prefix = 'bimbo.plugin.1.';
const changed = () => Error(t('Tool changed. Open the latest version.'));

// One record per tool. No project data, picks, run outputs or grants are persisted.
export class Library {
  private entries = new Map<string, Entry>();
  constructor(refresh: (id?: string) => void) {
    for (const plugin of examples)
      this.entries.set(plugin.id, { plugin: definition(plugin), scope: Scope.Sample, version: '1' });
    try {
      for (let i = 0; i < localStorage.length; i++) {
        const key = localStorage.key(i);
        if (key?.startsWith(prefix)) this.load(key);
      }
    } catch {
      /* Session tools remain available when storage is disabled. */
    }
    window.addEventListener('storage', (e) => {
      if (e.key?.startsWith(prefix)) {
        this.load(e.key);
        refresh(e.key.slice(prefix.length));
      } else if (e.key === null) {
        for (const entry of this.entries.values())
          if (entry.scope === Scope.Saved) this.entries.delete(entry.plugin.id);
        refresh();
      }
    });
  }
  private load(key: string) {
    const id = key.slice(prefix.length);
    if (id.startsWith('sample-')) return;
    try {
      const row = JSON.parse(localStorage.getItem(key) ?? 'null');
      if (!row) {
        if (this.entries.get(id)?.scope === Scope.Saved) this.entries.delete(id);
        return;
      }
      const plugin = definition(row.plugin);
      if (plugin.id === id && typeof row.version === 'string')
        this.entries.set(id, { plugin, version: row.version, scope: Scope.Saved });
    } catch {
      /* One unreadable file must not break the rest of the library. */
    }
  }
  all() {
    return [...this.entries.values()];
  }
  list() {
    return this.all().map(({ plugin, scope, version }) => ({
      id: plugin.id,
      title: plugin.title,
      scope,
      version,
      actions: plugin.actions.map(({ id, label }) => ({ id, label })),
    }));
  }
  get(id: string) {
    const entry = this.entries.get(id);
    if (!entry) throw Error(t('Unknown tool'));
    return entry;
  }
  private check(id: string, version?: string) {
    const current = this.entries.get(id);
    if (id.startsWith('sample-')) throw Error(t('Give your copy a different ID.'));
    if (version !== current?.version) throw changed();
    return current;
  }
  private persist(entry: Entry, previous?: Entry) {
    const key = prefix + entry.plugin.id;
    const disk = JSON.parse(localStorage.getItem(key) ?? 'null');
    if (disk?.version !== (previous?.scope === Scope.Saved ? previous.version : undefined)) throw changed();
    localStorage.setItem(key, JSON.stringify({ version: entry.version, plugin: entry.plugin }));
  }
  async install(raw: unknown, version?: string, save?: boolean, guard = () => {}) {
    const plugin = definition(JSON.parse(JSON.stringify(raw)));
    const current = this.check(plugin.id, version);
    if (current?.scope === Scope.Saved && save !== true) throw Error(t('Confirm saving the new version.'));
    await checkSyntax(plugin);
    guard();
    this.check(plugin.id, version);
    const entry = { plugin, version: crypto.randomUUID(), scope: save ? Scope.Saved : Scope.Draft };
    if (save) this.persist(entry, current);
    this.entries.set(plugin.id, entry);
    return entry;
  }
  remove(id: string, version: string) {
    const entry = this.check(id, version);
    if (!entry) throw changed();
    if (entry.scope === Scope.Saved) {
      const key = prefix + id;
      if (JSON.parse(localStorage.getItem(key) ?? 'null')?.version !== version) throw changed();
      localStorage.removeItem(key);
    }
    this.entries.delete(id);
  }
  reset() {
    for (const entry of this.entries.values())
      if (entry.scope === Scope.Draft) this.entries.delete(entry.plugin.id);
  }
}
