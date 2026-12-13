import { t as tx } from './i18n';
import type { Coordination, RoomRow, SystemRow } from './api';
import { Context, View, csvText, domains, domainLabel, emptyReport, members, roomColor, words, scheduleCsv } from './coordination';
import { el } from './tools/helpers';

export enum Tab {
  Systems = 'Systems',
  Rooms = 'Rooms',
  Equipment = 'Equipment',
  Tree = 'Tree',
}

export function download(name: string, type: string, body: string) {
  const link = el('a');
  link.href = URL.createObjectURL(new Blob([body], { type }));
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 5000);
}

export function choice(label: string, values: string[]) {
  const select = el('select');
  select.setAttribute('aria-label', label);
  for (const value of values) select.add(new Option(tx(value), value));
  return select;
}

function swatch(color: string) {
  const mark = el('span', 'swatch');
  mark.style.backgroundColor = color;
  return mark;
}

export class Schedules {
  readonly tabs = el('div', 'tabs');
  readonly controls = el('div', 'schedule-controls');
  readonly view = choice(tx('3D view'), Object.values(View));
  readonly context = choice(tx('Architectural context'), Object.values(Context));
  private readonly zones = choice(tx('Zone'), []);
  tab = Tab.Systems;
  systemId = '';
  report: Coordination = emptyReport();
  set zoneId(value:string){ this.zones.value=value; if(this.zones.selectedIndex<0)this.zones.value=''; }
  get zoneId() { return this.zones.value; }
  get mode() { return this.view.value as View; }

  constructor(private readonly actions: {
    update: () => void;
    select: (id: string | null) => void;
    name: (id: string) => string;
    hasGeometry: (id: string) => boolean;
    focus: (ids: string[]) => void;
    search: HTMLInputElement;
  }) {
    for (const tab of [Tab.Rooms, Tab.Systems, Tab.Equipment, Tab.Tree]) {
      const btn = el('button', 'tab', tx(tab));
      btn.onclick = () => this.open(tab);
      this.tabs.append(btn);
    }
    this.view.onchange = () => {
      if (this.mode === View.Rooms) this.open(Tab.Rooms);
      else if (this.mode === View.Services) this.open(Tab.Systems);
      else this.actions.update();
    };
    this.context.onchange = () => this.actions.update();
    this.zones.onchange = () => {
      this.view.value = View.Rooms;
      this.actions.update();
    };
  }

  open(tab: Tab) {
    this.tab = tab;
    if (tab === Tab.Equipment) {
      this.systemId = '';
      this.view.value = View.Services;
    }
    this.actions.search.value = '';
    if (tab === Tab.Rooms) this.view.value = View.Rooms;
    if (tab === Tab.Systems) this.view.value = View.Services;
    this.actions.update();
  }

  reset() {
    this.tab = Tab.Systems;
    this.systemId = '';
    this.view.value = View.Model;
    this.context.value = Context.Outline;
    this.zones.value = '';
    this.actions.search.value = '';
  }

  load(report: Coordination) {
    this.report = report;
    if (!report.systems.some(s => s.id === this.systemId)) this.systemId = '';
    const prev = this.zoneId;
    const zones = new Map(report.rooms.flatMap(r => r.zones.map(z => [z.id, z] as const)));
    this.zones.replaceChildren(new Option(tx('All zones'), ''));
    for (const z of zones.values()) this.zones.add(new Option(z.name, z.id));
    if (zones.has(prev)) this.zones.value = prev;
  }

  clearZone() {
    this.zones.value = '';
    this.actions.update();
  }

  showSystem(system?: SystemRow) {
    this.systemId = system?.id ?? '';
    this.open(Tab.Systems);
    this.actions.select(system?.id ?? null);
  }

  render(host: HTMLElement, storey: string, selected: string | null) {
    const { search, name, hasGeometry } = this.actions;
    const q = search.value.trim().toLowerCase();
    for (const button of this.tabs.children) {
      button.setAttribute('aria-pressed', String(button.textContent === tx(this.tab)));
    }
    this.controls.replaceChildren();
    this.context.hidden = this.mode !== View.Services;
    search.placeholder = this.tab === Tab.Rooms ? tx('Room, number, zone or use') :
      this.tab === Tab.Equipment ? tx('Equipment, category or port') :
      this.tab === Tab.Systems ? tx('System, discipline or service') : tx('Find an entity');
    if (this.tab === Tab.Tree) return;
    const csv = el('button', 'btn', 'CSV');
    csv.title = tx('Download listed rows');
    if (this.tab === Tab.Equipment) {
      const equipment = this.report.equipment.filter(e =>
        (!storey || e.storeyId === storey || hasGeometry(e.id)) &&
        [e.name, words(e.category), ...e.ports.flatMap(p => [p.id, domainLabel(p.domain)])]
          .join(' ').toLowerCase().includes(q))
        .sort((a,b) => a.name.localeCompare(b.name));
      const ports = equipment.flatMap(e => e.ports);
      const free = ports.filter(port => !port.occupied).length;
      this.controls.append(el('div', 'summary-line', ports.length + tx(' ports · ') + free + tx(' available')), csv);
      csv.onclick = () => download('equipment.csv', 'text/csv', csvText([
        ['Equipment', 'Category', 'Storey', 'Port', 'Domain', 'Flow', 'Occupied', 'ID'],
        ...equipment.flatMap(e => e.ports.map(p => [e.name, words(e.category), e.storeyId ? name(e.storeyId) : '',
          p.id, domainLabel(p.domain), p.flow, String(p.occupied), e.id])),
      ]));
      if (!equipment.length) host.append(el('div', 'empty-hint', tx('No equipment with connectors in this selection.')));
      for (const e of equipment) {
        const row = el('button', 'schedule-row');
        row.setAttribute('aria-pressed', String(e.id === selected));
        const copy = el('span', 'row-copy');
        copy.append(el('strong', '', e.name), el('small', '', words(e.category)));
        const used = e.ports.filter(p => p.occupied).length;
        row.append(copy, el('span', 'measure', used + '/' + e.ports.length + tx(' bound')));
        row.onclick = () => {
          this.view.value = View.Services;
          this.systemId = '';
          this.actions.update();
          this.actions.select(e.id);
          this.actions.focus([e.id]);
        };
        host.append(row);
      }
      return;
    }
    if (this.tab === Tab.Rooms) {
      this.controls.append(this.zones, csv);
      const rooms = this.report.rooms.filter(r =>
        (!storey || r.storeyId === storey) &&
        (!this.zoneId || r.zones.some(z => z.id === this.zoneId)) &&
        [r.number, r.name, words(r.function), ...r.zones.flatMap(z => [z.name, z.unitCode])]
          .join(' ').toLowerCase().includes(q))
        .sort((a, b) => name(a.storeyId).localeCompare(name(b.storeyId)) ||
          (a.number || a.name).localeCompare(b.number || b.name, undefined, { numeric: true }));
      const area = rooms.reduce((sum, r) => sum + r.areaM2, 0);
      host.append(el('div', 'summary-line', rooms.length ? `${rooms.length}${tx(' rooms · ')}${area.toFixed(2)}${tx(' m²')}` : tx('No rooms in this selection')));
      csv.onclick = () => download('rooms.csv', 'text/csv', scheduleCsv(rooms));
      for (const r of rooms) host.append(this.roomRow(r, selected));
      return;
    }
    const all = el('button', 'btn', tx('All systems'));
    all.onclick = () => this.showSystem();
    this.controls.append(all, csv);
    const systems = this.report.systems.filter(s =>
      (!storey || members(s).some(hasGeometry)) &&
      [s.name, s.domain, domainLabel(s.domain), domains[s.domain]?.[0]].join(' ').toLowerCase().includes(q));
    csv.onclick = () => download('systems.csv', 'text/csv', scheduleCsv([], systems));
    host.append(el('div', 'summary-line', systems.length
      ? `${systems.length}${tx(' systems · ')}${systems.reduce((l, s) => l + s.lengthM, 0).toFixed(1)}${tx(' m · full runs')}`
      : tx('No systems in this selection')));
    const disciplines = new Set(Object.values(domains).map(([group]) => group));
    for (const group of disciplines) {
      const rows = systems.filter(s => domains[s.domain]?.[0] === group);
      if (!rows.length) continue;
      host.append(el('div', 'group-title', group));
      for (const s of rows.sort((a,b) => a.name.localeCompare(b.name))) {
        const row = el('button', 'schedule-row');
        row.setAttribute('aria-pressed', String(this.mode === View.Services && s.id === this.systemId));
        row.title = tx('Show ') + s.name;
        const copy = el('span', 'row-copy');
        const status = s.openEndIds.length ? ` · ${s.openEndIds.length}${tx(' open')}` : '';
        copy.append(el('strong', '', s.name), el('small', '', domainLabel(s.domain) + status));
        row.append(swatch(s.color), copy, el('span', 'measure', s.lengthM.toFixed(1) + tx(' m')));
        row.onclick = () => this.showSystem(s);
        host.append(row);
      }
    }
  }

  private roomRow(r: RoomRow, selected: string | null) {
    const row = el('button', 'schedule-row');
    row.setAttribute('aria-pressed', String(selected === r.id));
    const copy = el('span', 'row-copy');
    copy.append(el('strong', '', [r.number, r.name].filter(Boolean).join(' · ')),
      el('small', '', this.actions.name(r.storeyId) + ' · ' + words(r.function)));
    row.append(swatch(roomColor(r, this.zoneId)), copy, el('span', 'measure', r.areaM2.toFixed(2) + tx(' m²')));
    row.onclick = () => {
      this.view.value = View.Rooms;
      this.actions.update();
      this.actions.select(r.id);
      this.actions.focus([r.id]);
    };
    return row;
  }

  details(id: string, host: HTMLElement) {
    const room = this.report.rooms.find(r => r.id === id);
    const link = (target: string, label: string) => {
      const btn = el('button', 'entity-link', label);
      btn.onclick = () => {
        this.actions.select(target);
        this.actions.focus([target]);
      };
      return btn;
    };
    if (room) {
      host.append(el('div', 'result', room.areaM2.toFixed(2) + tx(' m²')),
        el('div', 'summary-line', [room.number, words(room.function), room.height + tx(' m high'), room.unheated ? tx('Unheated') : ''].filter(Boolean).join(' · ')));
      for (const z of room.zones) host.append(link(z.id, words(z.kind) + ' · ' + z.name));
    }
    for (const s of this.report.systems) {
      if (s.id !== id && !members(s).includes(id)) continue;
      const btn = el('button', 'schedule-row');
      btn.append(swatch(s.color), el('strong', 'row-copy', s.name), el('span', 'measure', tx('Show system')));
      btn.onclick = () => this.showSystem(s);
      if (s.id !== id || this.mode !== View.Services || this.systemId !== s.id) host.append(btn);
      if (s.id !== id) continue;
      host.append(el('div', 'result', s.lengthM.toFixed(2) + tx(' m')),
        el('div', 'summary-line', `${domainLabel(s.domain)} · ${s.segmentIds.length}${tx(' segments · ')}${s.componentCount}${tx(s.componentCount === 1 ? ' component' : ' components')}`));
      if (s.electricalLoadVa !== undefined) host.append(el('div', 'summary-line', s.electricalLoadVa + tx(' VA connected')));
      for (const [k,v] of Object.entries(s.specs ?? {})) {
        if (k !== 'kind') host.append(el('div', 'spec', words(k) + ' · ' + v));
      }
      for (const run of s.runs) host.append(link(run.typeId,
        `${run.count} × ${run.name} · ${words(run.kind)} · ${run.lengthM.toFixed(2)} m`));
      if (s.componentCount > 1) {
        host.append(el('div', 'group-title', tx('Disconnected components')));
        s.connectedComponents.forEach((ids, i) => {
          const part = el('button', 'entity-link', `#${i + 1} · ${ids.length}${tx(' nodes')}`);
          part.onclick = () => this.actions.focus(ids);
          host.append(part);
        });
      }
      if (s.openEndIds.length) host.append(el('div', 'group-title', tx('Open ends')));
      for (const end of s.openEndIds) host.append(link(end, this.actions.name(end)));
      if (s.equipmentIds.length) host.append(el('div', 'group-title', tx('Equipment')));
      for (const eq of s.equipmentIds) host.append(link(eq, (eq === s.sourceInstanceId ? tx('Source · ') : '') + this.actions.name(eq)));
    }
  }
}
