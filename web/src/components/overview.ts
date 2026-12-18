import { tx } from '../i18n';
import { api, type MrListItem, type RepoDetailResponse, type RepoPipelineRun } from '../api';
import { esc, fmtDate, gateIcon, mrStatusBadge, shortGateName } from './format';
import { icon } from './icons';

export function requestRows(path: string, items: MrListItem[], withStatus = false) {
  return items
    .map((m) => {
      const link = `${path}/mr/${m.number}`;
      return `<article class="request-row">
      <div>
        <a class="item-title" href="${link}"><span class="mono">!${m.number}</span> ${esc(m.title)}</a>
        <div class="meta">${withStatus ? mrStatusBadge(m.status) + ' · ' : ''}${esc(m.author)} ·
          <span class="mono">${esc(m.sourceBranch)} → ${esc(m.targetBranch)}</span>
        </div>
      </div>
      <div class="review-result">
        ${m.openThreadCount ? `<a href="${link}/overview">${tx("Comments")} ${m.openThreadCount}${m.unresolvedBlockerCount ? ` · ${tx("blockers")} ${m.unresolvedBlockerCount}` : ''}</a>` : ''}
      </div>
      <a class="view-link" href="${link}/3d" aria-label="${tx("Open MR !")}${m.number} ${tx("in 3D")}">${icon('artifacts')} 3D</a>
    </article>`;
    })
    .join('');
}

function recentRuns(path: string, runs: RepoPipelineRun[]) {
  if (!runs.length) return `<p class="empty">${tx("No checks yet.")}</p>`;
  const columns = new Map(
    runs.flatMap((r) => r.gates.map((g) => [g.id, shortGateName(g.id, g.name)] as const)),
  );
  return `<div class="table-wrap">
    <table class="table runs" style="--gate-cols:${columns.size}">
      <thead><tr><th>${tx("Run")}</th>${[...columns.values()].map((name) => `<th>${esc(name)}</th>`).join('')}</tr></thead>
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
    floors.setAttribute('aria-label', tx("Display floor"));
    for (const f of head) floors.add(new Option(`${f.name} · ${f.z.toFixed(2)} ${tx("m")} · ${f.parent}`, f.id));
    const controls = document.createElement('div');
    controls.className = 'floor-preview-bar';
    const draftingLabel = document.createElement('label');
    draftingLabel.className = 'floor-drafting-toggle';
    const draftingChk = document.createElement('input');
    draftingChk.type = 'checkbox';
    draftingLabel.append(draftingChk, ` ${tx("Drawing")}`);
    controls.append(floors, draftingLabel);
    const area = document.createElement('div');
    const draw = () => {
      const baseSvg = `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${hash}/storeys/${encodeURIComponent(floors.value)}/svg`;
      const url = draftingChk.checked ? `${baseSvg}?style=drafting` : baseSvg;
      const link = document.createElement('a');
      link.href = url;
      link.target = '_blank';
      link.rel = 'noreferrer';
      link.title = tx("Open plan in a new tab");
      const img = document.createElement('img');
      img.alt = `${tx("Plan")} · ` + floors.selectedOptions[0].text;
      img.onerror = () => link.replaceWith(tx("Plan unavailable"));
      img.src = url;
      link.append(img);
      area.replaceChildren(link);
    };
    host.replaceChildren(controls, area);
    floors.onchange = draw;
    draftingChk.onchange = draw;
    draw();
  } catch {
    host.textContent = tx("Could not load floor plans.");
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
        [tx("Floors"), m.storeyCount],
        [tx("Rooms"), m.roomCount],
        [tx("Gross floor area (GFA)"), m.grossFloorAreaM2.toFixed(1) + ` ${tx("m²")}`],
        [tx("Residential use"), m.residentialAreaM2.toFixed(1) + ` ${tx("m²")}`],
        [tx("Common areas"), m.commonAreaM2.toFixed(1) + ` ${tx("m²")}`],
        [tx("K1 ratio"), m.efficiencyK1.toFixed(3)],
        [tx("Building services"), m.mepTotalLengthM.toFixed(1) + ` ${tx("m")}`],
        [tx("Elements"), m.entityCount],
      ]
    : [];
  host.innerHTML = `<div class="page-header">
    <div><h1 class="page-title">${esc(name)}</h1>${description ? `<p class="page-subtitle">${esc(description)}</p>` : ''}</div>
    <div class="actions-row">
      <button class="btn" id="ov-new-branch">${tx("New branch")}</button>
      <button class="btn btn-primary" id="ov-new-mr">${icon('plus')} ${tx("Create MR")}</button>
    </div>
  </div>
  <div class="work-split">
    <div>
      <section>
        <div class="section-title"><h2>${tx("Open requests")} <span class="count">${open.length}</span></h2>
          <a href="${path}/mrs">${tx("All requests")}</a></div>
        ${open.length ? requestRows(path, open.slice(0, 5)) : `<p class="empty">${tx("No open merge requests.")}</p>`}
      </section>
      <section>
        <div class="section-title"><h2>${tx("Recent checks")}</h2><a href="${path}/pipelines">${tx("All runs")}</a></div>
        ${recentRuns(path, runs.slice(0, 5))}
      </section>
    </div>
    <aside class="properties">
      <div class="section-title"><h2>${tx("Model")}</h2><a href="${path}/commits" class="mono">${esc(defaultBranch)} ${esc(hash?.slice(0, 8) ?? '')}</a></div>
      ${m?.storeyCount ? `<div class="floor-preview">${tx("Loading plan…")}</div>` : ''}
      <dl class="facts">${metrics.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join('')}</dl>
      ${
        hash
          ? `<div class="exports">
        <a href="${base}/export.ifc">${icon('download')} IFC 4.3</a>
        <a href="${base}/export.glb">${icon('download')} GLB</a>
        <a href="${base}/quantities" target="_blank" rel="noreferrer">${tx("Metrics JSON")} ${icon('external')}</a>
      </div>`
          : ''
      }
    </aside>
  </div>`;
  const preview = host.querySelector<HTMLElement>('.floor-preview');
  if (preview && hash) void planPreview(preview, slug, hash);
}
