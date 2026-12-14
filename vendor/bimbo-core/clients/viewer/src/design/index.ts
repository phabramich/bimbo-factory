import { add, button, input, select, table, row, type Open } from './ui';
import { draw, type Diff } from './plan';
import './style.css';

interface Options {
  title: string;
  request: (query: Record<string, unknown>, base: string, head: string) => Promise<unknown>;
  refs?: [string, string][];
  fromRef?: string;
  toRef?: string;
  revision?: number;
  initialLevel?: string;
  phase?: string;
  entity?: string;
  select?: (id: string) => void;
}
interface Level {
  id: string;
  name: string;
  parent: string;
  z: number;
}
interface Levels {
  base: Level[];
  head: Level[];
  phases: Level[];
}
interface Rank {
  id: string;
  score: number | null;
  left: number;
  right: number;
  same: number;
}
interface Finding {
  from: string;
  to: string;
  left: string;
  right: string;
  kind: string;
  deltaMm: number;
  dx: number;
  dy: number;
}
interface Vertical {
  rows: Finding[];
  checked: number;
  unmatched: number;
  ambiguous: number;
}
interface Edge {
  name: string;
  id: string;
  kind: string;
  reason: string;
  via: string;
  depth: number;
}
interface Graph {
  name: string;
  up: Edge[];
  down: Edge[];
}
interface Schedule {
  group: string;
  level: string;
  levelId: string;
  id: string;
  mark: string;
  name: string;
  spec: string;
  quantity: number;
  unit: string;
  detail: string;
}
const groups: Record<string, string> = {
  doors: 'Двери и ворота',
  windows: 'Окна и фонари',
  voids: 'Проёмы',
  materials: 'Материалы',
  structure: 'Конструкции',
  envelope: 'Оболочка и кровля',
  circulation: 'Лестницы и пандусы',
  mep: 'Инженерные сети',
  equipment: 'Семейства',
  spaces: 'Помещения',
};

interface NormFindingItem {
  domain: string;
  ruleCode: string;
  severity: string;
  title: string;
  message: string;
  entityIds: string[];
  storeyId?: string | null;
  measured?: number | null;
  limit?: number | null;
}

interface NormsReport {
  methodVersion: number;
  insolation: {
    status: string; worldSource: string; latitudeDeg: number; longitudeDeg: number;
    passedRooms: number; failedRooms: number;
    apartments: { status: string }[];
  };
  keo: { status: string; passedCount: number; failedCount: number };
  fire: { checkedEgressSpaces: number; uncheckedEgressSpaces: number; maxTravelDistanceM: number; status: string };
  parking: { checkedZones: number; checkedRamps: number; status: string };
  findings: NormFindingItem[];
}

function normsView(host: HTMLElement, rep: NormsReport, open: Open) {
  const statusLabel: Record<string, string> = {
    pass: 'Норма',
    warn: 'Предупреждение',
    fail: 'Нарушение',
    notApplicable: 'Неприменимо',
    insufficientData: 'Недостаточно данных',
  };
  const { insolation: sun, keo, fire, parking } = rep;
  const site = sun.worldSource === 'defaultMoscow' ? 'Координаты по умолчанию' : 'Участок';
  add(host, 'small', `Предварительная проверка · методика v${rep.methodVersion} · ${site} ${sun.latitudeDeg.toFixed(4)}°, ${sun.longitudeDeg.toFixed(4)}°`);
  const grid = add(host, 'div', '', 'bd-norms-grid');
  const rooms = sun.passedRooms + sun.failedRooms;
  const routes = fire.checkedEgressSpaces + fire.uncheckedEgressSpaces;
  const cards: [string, string, string][] = [
    ['Инсоляция', sun.apartments.length
      ? `Квартир в норме ${sun.apartments.filter(a => a.status === 'pass').length} / ${sun.apartments.length}`
      : `Комнат в норме ${sun.passedRooms} / ${rooms}`, sun.status],
    ['КЕО (СП 52)', `В норме ${keo.passedCount} / ${keo.passedCount + keo.failedCount}`, keo.status],
    ['Пути эвакуации', (routes ? `Проверено ${fire.checkedEgressSpaces} / ${routes}` : 'Нет помещений') +
      (fire.checkedEgressSpaces ? ` · до ${fire.maxTravelDistanceM.toFixed(1)} м` : ''), fire.status],
    ['Паркинг', `Зон ${parking.checkedZones} · рамп ${parking.checkedRamps}`, parking.status],
  ];
  for (const [title, val, st] of cards) {
    const c = add(grid, 'div', '', 'bd-norm-card');
    add(c, 'small', title);
    add(c, 'strong', val);
    add(c, 'span', statusLabel[st] ?? st, 'bd-badge ' + st);
  }
  const bar = add(host, 'div', '', 'bd-tools');
  const sev = select(bar, 'Статус', [
    ['', 'Все проверки'],
    ['fail', 'Нарушения'],
    ['warn', 'Предупреждения'],
  ]);
  const q = input(bar, 'Поиск', '');
  q.placeholder = 'Код, помещение, ID…';
  const summary = add(bar, 'strong');
  let offset = 0;
  const size = 100;
  const previous = button(bar, 'Назад', () => { offset -= size; drawTable(); });
  const next = button(bar, 'Далее', () => { offset += size; drawTable(); });
  const t = table(host, ['Раздел', 'Код', 'Статус', 'Проверка', 'Замер / Норма', '']);
  const drawTable = () => {
    const query = q.value.trim().toLowerCase();
    const list = rep.findings.filter(
      (f) =>
        (!sev.value || f.severity === sev.value) &&
        (!query || [f.domain, f.ruleCode, f.title, f.message, ...f.entityIds].join(' ').toLowerCase().includes(query)),
    );
    previous.hidden = next.hidden = list.length <= size;
    previous.disabled = offset === 0;
    next.disabled = offset + size >= list.length;
    summary.textContent = list.length > size
      ? `${offset + 1}–${Math.min(offset + size, list.length)} из ${list.length}`
      : `${list.length} из ${rep.findings.length}`;
    t.replaceChildren();
    t.closest('.bd-table')?.scrollTo(0, 0);
    for (const f of list.slice(offset, offset + size)) {
      const val = f.measured !== undefined && f.measured !== null
        ? `${f.measured}${f.limit !== undefined && f.limit !== null ? ' / ' + f.limit : ''}`
        : '—';
      const cell = row(t, [f.domain, f.ruleCode, statusLabel[f.severity] ?? f.severity, f.title + ' — ' + f.message, val]);
      const eid = f.entityIds[0];
      if (eid) {
        button(cell, 'Связи', () => open.impact(eid));
        if (open.select) button(cell, 'В модели', () => open.select?.(eid));
      }
    }
  };
  sev.onchange = q.oninput = () => { offset = 0; drawTable(); };
  drawTable();
}
const reasons: Record<string, string> = {
  owner: 'Вложенность',
  type: 'Тип',
  material: 'Материал',
  span: 'Высота',
  zone: 'Зона',
  group: 'Группа',
  host: 'Основание',
  port: 'Порт',
  carrier: 'Трасса',
  endpoint: 'Узел',
  boundary: 'Граница',
  cut: 'Возможный вырез',
  phase: 'Фаза',
  source: 'Источник',
  level: 'Этаж',
  panel: 'Панель',
  fitting: 'Фитинг',
};
const headers = [
  'Раздел',
  'Этаж',
  'ID этажа',
  'ID',
  'Марка',
  'Элемент',
  'Тип',
  'Количество',
  'Ед.',
  'Описание',
];
function values(r: Schedule) {
  return [
    groups[r.group] ?? r.group,
    r.level,
    r.levelId,
    r.id,
    r.mark,
    r.name,
    r.spec,
    String(+r.quantity.toFixed(6)).replace('.', ','),
    r.unit,
    r.detail,
  ];
}
function csv(rows: Schedule[]) {
  const quote = (s: string) =>
    '"' + (/^(?:\s*[=+@-]|[\t\r\n])/.test(s) ? "'" : '') + s.replaceAll('"', '""') + '"';
  const lines = [headers, ...rows.map(values)].map((line) => line.map(quote).join(';'));
  const link = document.createElement('a');
  link.href = URL.createObjectURL(
    new Blob(['\ufeff', lines.join('\r\n')], { type: 'text/csv;charset=utf-8' }),
  );
  link.download = 'schedule.csv';
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 2000);
}

function schedule(host: HTMLElement, rows: Schedule[], open: Open, levels: Level[]) {
  const bar = add(host, 'div', '', 'bd-tools');
  const group = select(bar, 'Ведомость', [['', 'Все разделы'], ...Object.entries(groups)]);
  const level = select(bar, 'Этаж', [['', 'Все этажи'], ...options(levels)]);
  const find = input(bar, 'Поиск', '');
  let chosen = rows;
  button(bar, 'Скачать CSV', () => csv(chosen));
  const summary = add(host, 'strong');
  const body = table(host, ['Раздел', 'Этаж', 'Марка', 'Элемент', 'Тип', 'Кол-во', 'Ед.', 'Описание', '']);
  const pages = add(host, 'div', '', 'bd-tools');
  function render(page = 0) {
    chosen = rows.filter(
      (r) =>
        (!group.value || group.value === r.group) &&
        (!level.value || level.value === r.levelId) &&
        (!find.value || values(r).join(' ').toLowerCase().includes(find.value.toLowerCase())),
    );
    const sum = new Map<string, number>();
    for (const r of chosen) sum.set(r.unit, (sum.get(r.unit) ?? 0) + r.quantity);
    summary.textContent =
      chosen.length +
      ' строк   ·   ' +
      [...sum]
        .map(([u, n]) => n.toLocaleString('ru', { maximumFractionDigits: 3 }) + ' ' + u)
        .join('   ·   ');
    body.replaceChildren();
    for (const r of chosen.slice(page * 100, page * 100 + 100)) {
      const cell = row(
        body,
        values(r).filter((_, i) => i !== 2 && i !== 3),
      );
      button(cell, r.id, () => open.impact(r.id));
    }
    pages.replaceChildren();
    if (page) button(pages, 'Назад', () => render(page - 1));
    add(pages, 'span', `${page + 1} / ${Math.max(1, Math.ceil(chosen.length / 100))}`);
    if ((page + 1) * 100 < chosen.length) button(pages, 'Далее', () => render(page + 1));
    body.parentElement!.parentElement!.scrollTop = 0;
  }
  group.onchange = level.onchange = find.oninput = () => render();
  render();
  add(
    host,
    'small',
    'Снимок Б. Материалы стен и перекрытий посчитаны по слоям за вычетом проёмов и шахт, без стыков и запаса. Помещения учтены по одному разу, включая состоящие в нескольких зонах.',
  );
}

function options(levels: Level[]): [string, string][] {
  return levels.map((l) => [l.id, l.name + ' · ' + l.z.toFixed(2) + ' м · ' + l.parent]);
}
enum Mode {
  Compare = 'compare',
  Rank = 'rank',
  Vertical = 'vertical',
  Schedules = 'schedules',
  Norms = 'norms',
  Impact = 'impact',
}
const modes: Record<Mode, string> = {
  [Mode.Compare]: 'Планы',
  [Mode.Rank]: 'Сходство этажей',
  [Mode.Vertical]: 'Вертикали',
  [Mode.Schedules]: 'Ведомости',
  [Mode.Norms]: 'Нормы',
  [Mode.Impact]: 'Связи',
};

export function openDesign(o: Options) {
  const dialog = add(document.body, 'dialog', '', 'bim-design');
  dialog.setAttribute('aria-label', 'Анализ модели');
  dialog.onclose = () => dialog.remove();
  dialog.addEventListener('keydown', (e) => e.stopPropagation());
  const top = add(dialog, 'div', '', 'bd-top');
  add(top, 'strong', 'Анализ модели');
  add(top, 'span', o.title);
  button(top, 'Закрыть', () => dialog.close());
  const tabs = add(dialog, 'div', '', 'bd-tabs');
  const sources = add(dialog, 'div', '', 'bd-tools');
  const filters = add(dialog, 'div', '', 'bd-tools');
  const body = add(dialog, 'section', '', 'bd-body');
  let mode = o.entity ? Mode.Impact : Mode.Compare;
  let seq = 0,
    focus = '',
    entity = o.entity ?? '',
    from = o.initialLevel ?? '',
    to = '',
    layer = '',
    phase = o.phase ?? '',
    tol = 5;
  let metadata: Levels = { base: [], head: [], phases: [] };
  const source = (side: string, initial?: string) => {
    if (o.refs) return select(sources, side, o.refs, initial);
    if (o.revision === undefined) return;
    const field = input(sources, side + ' · ревизия', String(o.revision));
    field.type = 'number';
    field.min = '0';
    field.max = String(o.revision);
    return field;
  };
  const a = source('А', o.fromRef),
    b = source('Б', o.toRef);
  if (a && b) a.onchange = b.onchange = () => void load(true);
  const hint = o.revision !== undefined ? add(sources, 'small') : undefined;
  const ask = async <T>(query: Record<string, unknown>): Promise<T> => {
    if (o.revision !== undefined && a && b) {
      if (!b.value || !b.checkValidity() || (mode !== Mode.Norms && (!a.value || !a.checkValidity())))
        throw Error('Проверьте номера ревизий.');
      query.revision = Number(b.value);
      if (query.action !== Mode.Norms && a.value && a.checkValidity() && a.value !== b.value)
        query.baseRevision = Number(a.value);
    }
    return (await o.request(query, a?.value ?? '', b?.value ?? '')) as T;
  };
  const open: Open = {
    impact: (id) => {
      entity = id;
      show(Mode.Impact);
    },
    select:
      o.select && (!b || o.revision !== undefined)
        ? (id) => {
            if (b && Number(b.value) !== o.revision) return;
            dialog.close();
            o.select?.(id);
          }
        : undefined,
  };
  function show(m: Mode) {
    mode = m;
    void load(false);
  }
  for (const key of Object.values(Mode)) button(tabs, modes[key], () => show(key));
  const navigate = (x: string, y: string, id = '') => {
    from = x;
    to = y;
    focus = id;
    layer = '';
    show(Mode.Compare);
  };
  function controls() {
    [...tabs.children].forEach((el, i) => {
      const active = Object.values(Mode)[i] === mode;
      el.classList.toggle('active', active);
      el.setAttribute('aria-pressed', String(active));
    });
    if (hint) {
      hint.textContent = mode === Mode.Norms
        ? 'Расчёт для всей модели в ревизии Б.'
        : mode === Mode.Compare ? 'Выберите одинаковый этаж для сравнения ревизий.' : '';
      if (a) a.disabled = mode === Mode.Norms;
    }
    filters.replaceChildren();
    const refresh = () => void load(false);
    if (mode === Mode.Compare || mode === Mode.Rank) {
      const f = select(filters, 'Этаж А', options(metadata.base), from);
      from = f.value;
      f.onchange = () => {
        from = f.value;
        refresh();
      };
      if (mode === Mode.Compare) {
        const same = o.revision === undefined ? a?.value !== b?.value || !a : a?.value !== b?.value;
        const t = select(
          filters,
          'Этаж Б',
          options(metadata.head),
          to || (same ? from : metadata.head.find((l) => l.id !== from)?.id),
        );
        to = t.value;
        t.onchange = () => {
          to = t.value;
          refresh();
        };
        button(filters, '⇄', () => {
          const prev = from;
          from = to;
          to = prev;
          refresh();
        }).title = 'Поменять этажи местами';
        const idx = metadata.head.findIndex((l) => l.id === from);
        const prevLvl = idx > 0 ? metadata.head[idx - 1] : undefined;
        if (prevLvl) {
          button(filters, '−1 эт.', () => {
            to = prevLvl.id;
            refresh();
          });
        }
        const nextLvl = idx >= 0 ? metadata.head[idx + 1] : undefined;
        if (nextLvl) {
          button(filters, '+1 эт.', () => {
            to = nextLvl.id;
            refresh();
          });
        }
      }
      const l = select(
        filters,
        'Слой',
        [
          ['', 'Все слои'],
          ['architecture', 'Архитектура'],
          ['structure', 'Конструкции'],
          ['openings', 'Все проёмы'],
          ['Door', 'Двери'],
          ['Window', 'Окна'],
          ['spaces', 'Помещения'],
          ['equipment', 'Семейства'],
          ['mep', 'Инженерные сети'],
        ],
        layer,
      );
      l.onchange = () => {
        layer = l.value;
        refresh();
      };
    }
    if (mode === Mode.Compare || mode === Mode.Rank || mode === Mode.Vertical) {
      const t = input(filters, 'Допуск, мм', String(tol));
      t.type = 'number';
      t.min = '0';
      t.max = '250';
      t.step = 'any';
      t.onchange = () => {
        if (!t.value || !t.reportValidity()) {
          t.value = String(tol);
          return;
        }
        tol = Number(t.value);
        refresh();
      };
    }
    if (mode === Mode.Impact) {
      const id = input(filters, 'ID элемента', entity || from);
      const run = () => {
        entity = id.value.trim();
        refresh();
      };
      id.onkeydown = (e) => {
        if (e.key === 'Enter') run();
      };
      button(filters, 'Показать', run);
    } else if (mode !== Mode.Norms && metadata.phases.length) {
      const p = select(
        filters,
        'Фаза',
        [['', 'Все фазы'], ...metadata.phases.map((l): [string, string] => [l.id, l.name])],
        phase,
      );
      phase = p.value;
      p.onchange = () => {
        phase = p.value;
        refresh();
      };
    } else if (mode !== Mode.Norms) phase = '';
  }
  async function load(meta: boolean) {
    const token = ++seq;
    body.replaceChildren();
    add(body, 'p', 'Расчёт…');
    try {
      if (meta || !metadata.base.length) {
        const levels = await ask<Levels>({ action: 'levels' });
        if (token !== seq) return;
        metadata = levels;
      }
      controls();
      const names = new Map([...metadata.base, ...metadata.head].map((l) => [l.id, l.name]));
      if (mode === Mode.Impact && !entity) entity = from;
      if (mode === Mode.Impact && !entity)
        throw Error('Введите ID элемента или откройте связи из ведомости.');
      if ((mode === Mode.Compare && (!from || !to)) || (mode === Mode.Rank && !from))
        throw Error('Для сравнения нужен этаж в каждом снимке.');
      const data = await ask<unknown>({
        action: mode,
        from,
        to,
        entity,
        layer: mode === Mode.Vertical ? '' : layer,
        phaseId: mode === Mode.Norms ? undefined : phase || undefined,
        toleranceMm: tol,
      });
      if (token !== seq || !dialog.open) return;
      body.replaceChildren();
      const actions =
        b && o.revision !== undefined && Number(b.value) !== o.revision ? { impact: open.impact } : open;
      if (mode === Mode.Compare) {
        draw(body, data as Diff, actions, focus);
        focus = '';
      }
      if (mode === Mode.Schedules)
        schedule(body, (data as { rows: Schedule[] }).rows, actions, metadata.head);
      if (mode === Mode.Norms) normsView(body, data as NormsReport, actions);
      if (mode === Mode.Rank) {
        add(
          body,
          'small',
          'Сходство = 2 × число совпавших пар / сумма элементов на двух этажах. Сравнение в общих осях проекта.',
        );
        const list = table(body, ['Этаж Б', 'Сходство', 'Совпало', 'Всего А / Б', '']);
        for (const r of (data as { ranks: Rank[] }).ranks.sort((x, y) => (y.score ?? -1) - (x.score ?? -1))) {
          const cell = row(list, [
            names.get(r.id) ?? r.id,
            r.score === null ? '—' : (100 * r.score).toFixed(1) + ' %',
            String(r.same),
            r.left + ' / ' + r.right,
          ]);
          button(cell, 'Наложить', () => {
            to = r.id;
            show(Mode.Compare);
          });
        }
      }
      if (mode === Mode.Vertical) {
        const v = data as Vertical;
        add(
          body,
          'strong',
          `Снимок Б   ·   Проверено ${v.checked} пар   ·   Смещений ${v.rows.length}   ·   Без пары ${v.unmatched}   ·   Неоднозначных ${v.ambiguous}`,
        );
        add(
          body,
          'small',
          'Соседние этажи одной секции. Сравниваются оси колонн и стояков, центры шахт и отверстий плит. Радиус поиска 250 мм. Проектные смещения допустимы.',
        );
        const list = table(body, ['Вид', 'Нижний этаж', 'Верхний этаж', 'Δ X / Y, мм', 'Сдвиг', '']);
        for (const r of v.rows) {
          const cell = row(list, [
            r.kind,
            (names.get(r.from) ?? '') + ' · ' + r.left,
            (names.get(r.to) ?? '') + ' · ' + r.right,
            r.dx.toFixed(1) + ' / ' + r.dy.toFixed(1),
            r.deltaMm.toFixed(1) + ' мм',
          ]);
          if ((a && b) || o.revision !== undefined)
            button(cell, 'На плане', () => {
              if (a && b) a.value = b.value;
              metadata.base = metadata.head;
              navigate(r.from, r.to, r.right);
            });
          else button(cell, 'Связи', () => open.impact(r.right));
        }
      }
      if (mode === Mode.Impact) {
        const graph = data as { before: Graph | null; after: Graph | null };
        const bar = add(body, 'div', '', 'bd-tools');
        const sides: [string, string][] = [];
        if (graph.after) sides.push(['after', 'Снимок Б']);
        if (graph.before) sides.push(['before', 'Снимок А']);
        const side = select(bar, 'Источник', sides);
        const dir = select(bar, 'Направление', [
          ['down', 'Что затронет'],
          ['up', 'От чего зависит'],
        ]);
        const label = add(bar, 'strong');
        const t = table(body, ['Шаг', 'Причина', 'Через', 'Объект', 'ID', '']);
        const render = () => {
          const g = side.value === 'after' ? graph.after : graph.before;
          if (!g) return;
          const edges = dir.value === 'up' ? g.up : g.down;
          label.textContent = g.name + ' · ' + edges.length;
          t.replaceChildren();
          for (const e of edges) {
            const cell = row(t, [
              String(e.depth),
              reasons[e.reason] ?? e.reason,
              e.via,
              e.kind + ' · ' + e.name,
              e.id,
            ]);
            button(cell, 'Связи', () => open.impact(e.id));
            if (side.value === 'after' && actions.select)
              button(cell, 'Выбрать', () => actions.select?.(e.id));
          }
        };
        side.onchange = dir.onchange = render;
        render();
        add(
          body,
          'small',
          'Показан один кратчайший путь для каждого объекта во всех фазах. Возможные вырезы показывают влияние на геометрию.',
        );
      }
    } catch (error) {
      if (seq === token) {
        body.replaceChildren();
        add(body, 'p', error instanceof Error ? error.message : String(error));
      }
    }
  }
  dialog.showModal();
  void load(true);
}
