/// <reference types="vite/client" />
import type { CompactEntity, Coordination, RenderPlan, StoreyOverview } from '../api';
import { getSummary } from '../api';
import { el } from '../tools/helpers';
import { icon } from '../icons';
import { download } from '../schedules';
import { button } from '../forms';
import { language, t } from '../i18n';
import { area, describe, planImage } from './levels';
import { layout } from './layout';
import { render } from './render';
import template from './reader.html?raw';
import brand from '../brand.svg?raw';
import tab from '../wordmark-tab.svg?raw';

interface Snapshot {
  docId: string;
  project: string;
  phase: string;
  phaseName: string;
  plan: RenderPlan;
  report: Coordination;
  entities: CompactEntity[];
  levels: StoreyOverview[];
  selected: string;
}

export async function publish(data: Snapshot, signal: AbortSignal, progress: (value: string) => void) {
  const { docId, plan, levels, entities, report, project, phase, phaseName } = data;
  const revision = plan.revision;
  progress(t('Preparing presentation…'));
  const projection = layout(levels, entities, report, 1);
  const pictures = await render(
    plan,
    levels.map((x) => x.id),
    projection,
    signal,
  );
  const items = [];
  for (const [i, s] of levels.entries()) {
    signal.throwIfAborted();
    progress(t('Preparing sheets') + ' ' + (i + 1) + ' / ' + levels.length);
    const planSrc = await planImage(docId, revision, phase, s.id);
    const row = describe(s, report.rooms);
    const fields = s.name.split(' · ');
    const title = fields.length === 3 && /^[-+]?\d+$/.test(fields[0]!) ? fields[1] : s.name;
    items.push({
      title,
      full: s.name,
      caption: row.title,
      level: new Intl.NumberFormat(language, { maximumFractionDigits: 3 }).format(s.elevation) + ' ' + t('m'),
      inside: row.count ? area(row.internal) : '',
      outside: row.count ? area(row.external) : '',
      rooms: [...row.inside, ...row.outside].map((r) => [r.name, area(r.areaM2)]),
      rank: projection.offsets.get(s.id) ?? i,
      plan: planSrc,
    });
  }
  // The drawing endpoints don't take a revision. Verify the append-only head
  // after the last sheet, before enabling either preview or download.
  if ((await getSummary(docId)).revision !== revision)
    throw Error(t('Model updated. Reopen this view on the current revision.'));
  signal.throwIfAborted();
  const index = levels.findIndex((s) => s.id === data.selected);
  const words = [
    'Cutaway',
    'Facade',
    'Floor plan',
    'By floor',
    'Room list',
    'Inside',
    'Outside',
    'Previous storey',
    'Next storey',
    'Storey',
    'Revision ',
    'Close',
    'Missing assets',
  ];
  const packet = {
    ...pictures,
    items,
    project,
    phaseName,
    revision,
    index: index < 0 ? Math.floor(levels.length / 2) : index,
    lang: language,
    words: Object.fromEntries(words.map((k) => [k, t(k)])),
  };
  return template
    .replace('<!--BRAND-->', () => brand)
    .replace('FAVICON_SRC', () => 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(tab))
    .replace('/*SNAPSHOT*/', () => JSON.stringify(packet).replace(/</g, '\\u003c'));
}

export async function mount(dialog: HTMLDialogElement, data: Snapshot, signal: AbortSignal) {
  const html = await publish(data, signal, (msg) => {
    const wait = dialog.querySelector('.presentation-wait span');
    if (wait) wait.textContent = msg;
  });
  if (!dialog.open) return;
  const preview = el('iframe', 'showcase-preview');
  preview.title = t('Showcase');
  preview.setAttribute('sandbox', 'allow-scripts');
  preview.srcdoc = html;
  const toolbar = el('div', 'showcase-tools');
  const back = button(t('Back'), () => dialog.close());
  back.prepend(icon('back'));
  const save = button(t('Download HTML'), () => {
    const title =
      data.project
        .replace(/[^\p{L}\p{N} ._-]/gu, '')
        .trim()
        .slice(0, 90) || 'BIMbo';
    download(title + ' · r' + data.plan.revision + '.html', 'text/html;charset=utf-8', html);
  });
  save.prepend(icon('download'));
  const note = el('span', '', t('Showcase includes images, plans, room names and areas.'));
  save.title = note.textContent!;
  toolbar.append(back, note, save);
  dialog.replaceChildren(toolbar, preview);
  back.focus();
}
