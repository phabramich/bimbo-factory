import { api, type MrListItem, type RepoDetailResponse, type RepoPipelineRun } from '../api';
import { esc, fmtDate, gateIcon, gateStatusBadge, mrStatusBadge, shortGateName } from './format';
import { icon } from './icons';

export function requestRows(path: string, items: MrListItem[], withStatus = false) {
  return items
    .map((m) => {
      const link = `${path}/mr/${m.number}`;
      const checks = m.latestGates.map((g) => shortGateName(g.id, g.name) + ' · ' + g.status).join('\n');
      return `<article class="request-row">
      <div>
        <a class="item-title" href="${link}"><span class="mono">!${m.number}</span> ${esc(m.title)}</a>
        <div class="meta">${withStatus ? mrStatusBadge(m.status) + ' · ' : ''}${esc(m.author)} ·
          <span class="mono">${esc(m.sourceBranch)} → ${esc(m.targetBranch)}</span>
        </div>
      </div>
      <div class="review-result">
        <a href="${link}/pipelines" title="${esc(checks)}">${gateStatusBadge(m.gateStatus)}</a>
        <div class="meta">Замечаний ${m.openThreadCount}${m.unresolvedBlockerCount ? ` · <b>блокеров ${m.unresolvedBlockerCount}</b>` : ''}</div>
      </div>
      <a class="view-link" href="${link}/3d" aria-label="Открыть MR !${m.number} в 3D">${icon('artifacts')} 3D</a>
    </article>`;
    })
    .join('');
}

function recentRuns(path: string, runs: RepoPipelineRun[]) {
  if (!runs.length) return '<p class="empty">Проверок пока нет.</p>';
  const columns = new Map(
    runs.flatMap((r) => r.gates.map((g) => [g.id, shortGateName(g.id, g.name)] as const)),
  );
  return `<div class="table-wrap">
    <table class="table runs" style="--gate-cols:${columns.size}">
      <thead><tr><th>Запуск</th>${[...columns.values()].map((name) => `<th>${esc(name)}</th>`).join('')}</tr></thead>
      <tbody>${runs
        .map((r) => {
          const link = `${path}/pipelines?run=${encodeURIComponent(r.id)}`;
          return `<tr><td>
          <a class="item-title" href="${link}">!${r.mrNumber} · <span class="time">${fmtDate(r.createdAtMs)}</span></a>
          <div class="mono meta branch-source">${esc(r.sourceBranch)} · ${esc(r.headCommit.slice(0, 8))}</div>
        </td>${[...columns]
          .map(([id, name]) => {
            const g = r.gates.find((g) => g.id === id);
            return g
              ? `<td><a href="${link}&amp;stage=${encodeURIComponent(id)}"
              title="${esc(g.summary)}" aria-label="!${r.mrNumber} ${esc(name)} · ${esc(g.summary)}">${gateIcon(g.status)}</a></td>`
              : '<td>—</td>';
          })
          .join('')}</tr>`;
        })
        .join('')}</tbody>
    </table>
  </div>`;
}

// Preview the exact committed snapshot used for metrics, even if a Studio draft exists.
async function planPreview(host: HTMLElement, slug: string, hash: string) {
  try {
    const { head } = (await api.design(slug, { action: 'levels' }, { base: hash, head: hash })) as {
      head: { id: string; name: string; parent: string; z: number }[];
    };
    if (!host.isConnected || !head.length) {
      host.remove();
      return;
    }
    const floors = document.createElement('select');
    floors.className = 'select';
    floors.setAttribute('aria-label', 'Этаж для просмотра');
    for (const f of head) floors.add(new Option(`${f.name} · ${f.z.toFixed(2)} м · ${f.parent}`, f.id));
    const controls = document.createElement('div');
    controls.className = 'floor-preview-bar';
    const draftingLabel = document.createElement('label');
    draftingLabel.className = 'floor-drafting-toggle';
    const draftingChk = document.createElement('input');
    draftingChk.type = 'checkbox';
    draftingLabel.append(draftingChk, ' Чертёж');
    controls.append(floors, draftingLabel);
    const area = document.createElement('div');
    const draw = () => {
      const baseSvg = `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${hash}/storeys/${encodeURIComponent(floors.value)}/svg`;
      const url = draftingChk.checked ? `${baseSvg}?style=drafting` : baseSvg;
      const link = document.createElement('a');
      link.href = url;
      link.target = '_blank';
      link.rel = 'noreferrer';
      link.title = 'Открыть план в новой вкладке';
      const img = document.createElement('img');
      img.alt = 'План · ' + floors.selectedOptions[0].text;
      img.onerror = () => link.replaceWith('План недоступен');
      img.src = url;
      link.append(img);
      area.replaceChildren(link);
    };
    host.replaceChildren(controls, area);
    floors.onchange = draw;
    draftingChk.onchange = draw;
    draw();
  } catch {
    host.textContent = 'Не удалось получить планы этажей.';
  }
}

export function overview(
  host: HTMLElement,
  detail: RepoDetailResponse,
  mrs: MrListItem[],
  runs: RepoPipelineRun[],
) {
  const { slug, defaultBranch, name, description } = detail.repo;
  const path = '#/repos/' + encodeURIComponent(slug);
  const m = detail.mainMetrics;
  const hash = m?.headCommit ?? detail.branches.find((b) => b.name === defaultBranch)?.headCommit;
  const base = `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${hash}`;
  const open = mrs.filter((m) => m.status === 'open');
  const metrics = m
    ? [
        ['Этажи', m.storeyCount],
        ['Помещения', m.roomCount],
        ['Поэтажная площадь (GFA)', m.grossFloorAreaM2.toFixed(1) + ' м²'],
        ['Жилое использование', m.residentialAreaM2.toFixed(1) + ' м²'],
        ['Общие помещения', m.commonAreaM2.toFixed(1) + ' м²'],
        ['Коэффициент K1', m.efficiencyK1.toFixed(3)],
        ['Инженерные сети', m.mepTotalLengthM.toFixed(1) + ' м'],
        ['Элементы', m.entityCount],
      ]
    : [];
  host.innerHTML = `<div class="page-header">
    <div><h1 class="page-title">${esc(name)}</h1>${description ? `<p class="page-subtitle">${esc(description)}</p>` : ''}</div>
    <div class="actions-row">
      <button class="btn" id="ov-new-branch">Новая ветка</button>
      <button class="btn btn-primary" id="ov-new-mr">${icon('plus')} Создать MR</button>
    </div>
  </div>
  <div class="work-split">
    <div>
      <section>
        <div class="section-title"><h2>Открытые запросы <span class="count">${open.length}</span></h2>
          <a href="${path}/mrs">Все MR</a></div>
        ${open.length ? requestRows(path, open.slice(0, 5)) : '<p class="empty">Нет открытых запросов на слияние.</p>'}
      </section>
      <section>
        <div class="section-title"><h2>Последние проверки</h2><a href="${path}/pipelines">Все запуски</a></div>
        ${recentRuns(path, runs.slice(0, 5))}
      </section>
    </div>
    <aside class="properties">
      <div class="section-title"><h2>Модель</h2><a href="${path}/commits" class="mono">${esc(defaultBranch)} ${esc(hash?.slice(0, 8) ?? '')}</a></div>
      ${m?.storeyCount ? '<div class="floor-preview">Загрузка плана…</div>' : ''}
      <dl class="facts">${metrics.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join('')}</dl>
      ${
        hash
          ? `<div class="exports">
        <a href="${base}/export.ifc">${icon('download')} IFC 4.3</a>
        <a href="${base}/export.glb">${icon('download')} GLB</a>
        <a href="${base}/quantities" target="_blank" rel="noreferrer">ТЭП JSON ${icon('external')}</a>
      </div>`
          : ''
      }
    </aside>
  </div>`;
  const preview = host.querySelector<HTMLElement>('.floor-preview');
  if (preview && hash) void planPreview(preview, slug, hash);
}
