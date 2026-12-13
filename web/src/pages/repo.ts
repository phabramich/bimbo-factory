import {
  api,
  studioUrl,
  type BranchView,
  type CommitRecord,
  type MrListItem,
  type RepoDetailResponse,
  type StandardsConfig,
} from '../api';
import type { PageContext } from './repos';

type RepoTab = 'mrs' | 'branches' | 'commits' | 'standards';

function esc(s: string): string {
  return s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function gateBadge(status?: string | null): string {
  if (status === 'pass') return `<span class="badge badge-pass">CI/AI ✅ Pass</span>`;
  if (status === 'warn') return `<span class="badge badge-warn">CI/AI 🟡 Warn</span>`;
  if (status === 'fail') return `<span class="badge badge-fail">CI/AI ❌ Fail</span>`;
  return `<span class="badge badge-muted">Не проверен</span>`;
}

function mrStatusBadge(status: string): string {
  if (status === 'merged') return `<span class="badge badge-info">Merged</span>`;
  if (status === 'closed') return `<span class="badge badge-muted">Closed</span>`;
  return `<span class="badge badge-pass">Open</span>`;
}

function actorBadge(actorType: string, author: string): string {
  const icon = actorType === 'aiAgent' ? '🤖' : actorType === 'pipeline' ? '⚙️' : '👤';
  return `<span class="badge badge-muted">${icon} ${esc(author)}</span>`;
}

function fmtDate(ms: number): string {
  if (!ms) return '';
  return new Date(ms).toLocaleString('ru-RU', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export async function renderRepoPage(
  root: HTMLElement,
  slug: string,
  ctx: PageContext,
  initialTab: RepoTab = 'mrs',
): Promise<void> {
  root.innerHTML = `<div class="card">Загрузка репозитория ${esc(slug)}…</div>`;

  let detail: RepoDetailResponse;
  let mrs: MrListItem[];
  try {
    [detail, mrs] = await Promise.all([api.getRepo(slug), api.listMrs(slug)]);
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка: ${esc(String(err))}</div>`;
    return;
  }

  ctx.setBreadcrumbs([
    { label: 'Объекты', href: '#/' },
    { label: detail.repo.name },
  ]);

  let activeTab: RepoTab = initialTab;

  const renderShell = () => {
    root.innerHTML = `
      <div class="page-header">
        <div>
          <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;">
            <h1 class="page-title">${esc(detail.repo.name)}</h1>
            <span class="badge badge-muted mono">${esc(detail.repo.slug)}</span>
            <span class="badge badge-info">default: ${esc(detail.repo.defaultBranch)}</span>
          </div>
          <p class="page-subtitle">${esc(detail.repo.description || 'BIM-репозиторий объекта строительства')}</p>
        </div>
        <div class="actions-row">
          <button class="btn" id="btn-new-branch">+ Ветка</button>
          <button class="btn btn-primary" id="btn-new-mr">+ Открыть MR</button>
        </div>
      </div>

      <div class="tabs">
        <button class="tab-btn ${activeTab === 'mrs' ? 'active' : ''}" data-tab="mrs">
          Merge Requests (${mrs.length})
        </button>
        <button class="tab-btn ${activeTab === 'branches' ? 'active' : ''}" data-tab="branches">
          Ветки и Workspaces (${detail.branches.length})
        </button>
        <button class="tab-btn ${activeTab === 'commits' ? 'active' : ''}" data-tab="commits">
          История коммитов (${detail.recentCommits.length})
        </button>
        <button class="tab-btn ${activeTab === 'standards' ? 'active' : ''}" data-tab="standards">
          Корпоративные стандарты
        </button>
      </div>

      <div id="tab-content"></div>
      <div id="modal-root"></div>
    `;

    root.querySelectorAll<HTMLButtonElement>('.tab-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        activeTab = btn.dataset.tab as RepoTab;
        renderShell();
      });
    });

    root.querySelector('#btn-new-branch')?.addEventListener('click', () => openBranchModal());
    root.querySelector('#btn-new-mr')?.addEventListener('click', () => openMrModal());

    const content = root.querySelector<HTMLElement>('#tab-content')!;
    if (activeTab === 'mrs') renderMrsTab(content);
    if (activeTab === 'branches') renderBranchesTab(content);
    if (activeTab === 'commits') renderCommitsTab(content);
    if (activeTab === 'standards') renderStandardsTab(content);
  };

  const renderMrsTab = (el: HTMLElement) => {
    if (mrs.length === 0) {
      el.innerHTML = `<div class="card">Merge Request-ов пока нет. Создайте ветку, внесите изменения в BIMbo Studio и откройте MR.</div>`;
      return;
    }
    el.innerHTML = `
      <div style="display:flex;flex-direction:column;gap:10px;">
        ${mrs
          .map(
            (m) => `
          <div class="card" style="display:flex;justify-content:space-between;align-items:center;gap:16px;flex-wrap:wrap;">
            <div style="min-width:280px;flex:1;">
              <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
                <span class="mono" style="color:var(--text-faint);">!${m.number}</span>
                <a href="#/repos/${encodeURIComponent(slug)}/mr/${m.number}" style="font-size:15.5px;font-weight:700;">
                  ${esc(m.title)}
                </a>
                ${mrStatusBadge(m.status)}
                ${gateBadge(m.gateStatus)}
              </div>
              <div style="margin-top:6px;display:flex;align-items:center;gap:8px;flex-wrap:wrap;font-size:12.5px;color:var(--text-muted);">
                <span class="mono badge badge-muted">${esc(m.sourceBranch)} → ${esc(m.targetBranch)}</span>
                <span>Автор: ${esc(m.author)}</span>
                <span>Открытых замечаний: <b>${m.openThreadCount}</b> (блокеров: <b style="color:${m.unresolvedBlockerCount > 0 ? 'var(--red)' : 'inherit'}">${m.unresolvedBlockerCount}</b>)</span>
              </div>
            </div>
            <div class="actions-row">
              <a class="btn btn-primary btn-sm" href="#/repos/${encodeURIComponent(slug)}/mr/${m.number}">
                3D Ревью MR →
              </a>
            </div>
          </div>
        `,
          )
          .join('')}
      </div>
    `;
  };

  const renderBranchesTab = (el: HTMLElement) => {
    el.innerHTML = `
      <div class="card" style="padding:0;overflow:hidden;">
        <table class="table">
          <thead>
            <tr>
              <th>Ветка</th>
              <th>HEAD коммит</th>
              <th>Live Workspace (Studio / MCP)</th>
              <th>Черновик</th>
              <th>Действия</th>
            </tr>
          </thead>
          <tbody>
            ${detail.branches
              .map(
                (b: BranchView) => `
              <tr>
                <td>
                  <div style="display:flex;align-items:center;gap:6px;">
                    <span class="mono" style="font-weight:700;">${esc(b.name)}</span>
                    ${b.protected ? `<span class="badge badge-info">protected</span>` : ''}
                  </div>
                </td>
                <td class="mono">${esc(b.headCommit.slice(0, 8))}</td>
                <td>
                  <div style="display:flex;align-items:center;gap:6px;">
                    <code class="mono" style="background:#f1f5f9;padding:2px 6px;border-radius:5px;">${esc(b.workspaceDocId)}</code>
                    <button class="btn btn-sm" data-copy-ws="${esc(b.workspaceDocId)}" title="Копировать docId для MCP">Копировать</button>
                  </div>
                </td>
                <td>
                  ${
                    b.dirty.isDirty
                      ? `<span class="badge badge-warn">+${b.dirty.added} ~${b.dirty.modified} -${b.dirty.deleted} (rev ${b.dirty.liveRevision})</span>`
                      : `<span class="badge badge-pass">Синхронизирован (rev ${b.dirty.liveRevision})</span>`
                  }
                </td>
                <td>
                  <div class="actions-row" style="gap:6px;">
                    <a class="btn btn-sm btn-primary" href="${studioUrl(b.workspaceDocId)}" target="_blank" rel="noreferrer">
                      Открыть в 3D Studio ↗
                    </a>
                    ${
                      !b.protected && b.dirty.isDirty
                        ? `<button class="btn btn-sm btn-emerald" data-commit-branch="${esc(b.name)}">Закоммитить</button>
                           <button class="btn btn-sm" data-reset-branch="${esc(b.name)}">Сбросить</button>`
                        : ''
                    }
                    ${
                      !b.protected
                        ? `<button class="btn btn-sm" data-mr-branch="${esc(b.name)}">Открыть MR</button>
                           <button class="btn btn-sm" style="color:var(--red);" data-delete-branch="${esc(b.name)}">Удалить</button>`
                        : ''
                    }
                  </div>
                </td>
              </tr>
            `,
              )
              .join('')}
          </tbody>
        </table>
      </div>
    `;

    el.querySelectorAll<HTMLButtonElement>('[data-copy-ws]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const val = btn.dataset.copyWs ?? '';
        await navigator.clipboard.writeText(val);
        ctx.toast(`Скопирован docId для MCP: ${val}`);
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-reset-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.resetBranch ?? '';
        try {
          await api.resetBranch(slug, bname);
          ctx.toast(`Черновик ветки ${bname} сброшен к HEAD`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    el.querySelectorAll<HTMLButtonElement>('[data-commit-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openCommitModal(btn.dataset.commitBranch ?? ''));
    });

    el.querySelectorAll<HTMLButtonElement>('[data-mr-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openMrModal(btn.dataset.mrBranch ?? ''));
    });

    el.querySelectorAll<HTMLButtonElement>('[data-delete-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.deleteBranch ?? '';
        try {
          await api.deleteBranch(slug, bname);
          ctx.toast(`Ветка ${bname} удалена`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });
  };

  const renderCommitsTab = (el: HTMLElement) => {
    el.innerHTML = `
      <div class="card" style="padding:0;overflow:hidden;">
        <table class="table">
          <thead>
            <tr>
              <th>Коммит</th>
              <th>Сообщение и интенты</th>
              <th>Автор</th>
              <th>Родители</th>
              <th>Сущности</th>
              <th>Экспорт</th>
            </tr>
          </thead>
          <tbody>
            ${detail.recentCommits
              .map(
                (c: CommitRecord) => `
              <tr>
                <td class="mono">
                  <div><b>${esc(c.hash.slice(0, 8))}</b></div>
                  <div style="font-size:11px;color:var(--text-faint);">${fmtDate(c.createdAtMs)}</div>
                </td>
                <td>
                  <div style="font-weight:600;">${esc(c.message)}</div>
                  ${
                    c.intentSummary
                      ? `<div class="mono" style="font-size:11px;color:var(--text-faint);margin-top:2px;">${esc(c.intentSummary)}</div>`
                      : ''
                  }
                </td>
                <td>${actorBadge(c.actorType, c.author)}</td>
                <td class="mono" style="font-size:11px;">
                  ${c.parents.length === 0 ? 'root' : c.parents.map((p) => p.slice(0, 8)).join(', ')}
                </td>
                <td>${c.entityCount}</td>
                <td>
                  <div class="actions-row" style="gap:4px;">
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${c.hash}/export.ifc">IFC</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${c.hash}/export.glb">GLB</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${c.hash}/quantities" target="_blank">ТЭП</a>
                  </div>
                </td>
              </tr>
            `,
              )
              .join('')}
          </tbody>
        </table>
      </div>
    `;
  };

  const renderStandardsTab = (el: HTMLElement) => {
    const s: StandardsConfig = detail.standards;
    el.innerHTML = `
      <div class="card" style="max-width:760px;">
        <h3 style="margin-top:0;">Корпоративные стандарты проектирования (Standards-as-Code)</h3>
        <p style="color:var(--text-muted);font-size:13px;">
          Сохранение автоматически пересчитает гейты во всех открытых Merge Request.
        </p>
        <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;">
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. высота этажа (м)</div>
            <input class="input" type="number" step="0.05" id="std-min-h" value="${s.minStoreyHeightM}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Макс. высота этажа (м)</div>
            <input class="input" type="number" step="0.05" id="std-max-h" value="${s.maxStoreyHeightM}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. ширина коридора (м)</div>
            <input class="input" type="number" step="0.05" id="std-corr-w" value="${s.minCorridorWidthM}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Макс. допустимых новых коллизий</div>
            <input class="input" type="number" step="1" id="std-max-clashes" value="${s.maxNewClashes}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. площадь гостиной (living, м²)</div>
            <input class="input" type="number" step="0.5" id="std-area-living" value="${s.minAreaByFunction['living'] ?? 14}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. площадь спальни (bedroom, м²)</div>
            <input class="input" type="number" step="0.5" id="std-area-bedroom" value="${s.minAreaByFunction['bedroom'] ?? 9}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. площадь кухни (kitchen, м²)</div>
            <input class="input" type="number" step="0.5" id="std-area-kitchen" value="${s.minAreaByFunction['kitchen'] ?? 6}" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Мин. площадь санузла (bathroom, м²)</div>
            <input class="input" type="number" step="0.5" id="std-area-bathroom" value="${s.minAreaByFunction['bathroom'] ?? 3}" />
          </label>
        </div>
        <div style="display:flex;gap:18px;flex-wrap:wrap;margin-top:14px;">
          <label style="display:flex;align-items:center;gap:6px;">
            <input type="checkbox" id="std-mep" ${s.requireMepConnected ? 'checked' : ''} />
            <span>Требовать связность сетей MEP</span>
          </label>
          <label style="display:flex;align-items:center;gap:6px;">
            <input type="checkbox" id="std-soft" ${s.includeSoftDiagnostics ? 'checked' : ''} />
            <span>Включать BIMbo check_model</span>
          </label>
          <label style="display:flex;align-items:center;gap:6px;">
            <input type="checkbox" id="std-soft-block" ${s.blockOnSoftDiagnostics ? 'checked' : ''} />
            <span>Блокировать merge по мягким проверкам</span>
          </label>
        </div>
        <div class="actions-row" style="margin-top:16px;">
          <button class="btn btn-primary" id="btn-save-standards">Сохранить и перепроверить MR</button>
        </div>
      </div>
    `;

    el.querySelector('#btn-save-standards')?.addEventListener('click', async () => {
      const next: StandardsConfig = {
        minStoreyHeightM: Number((el.querySelector<HTMLInputElement>('#std-min-h')?.value ?? 2.7)),
        maxStoreyHeightM: Number((el.querySelector<HTMLInputElement>('#std-max-h')?.value ?? 4.5)),
        minCorridorWidthM: Number((el.querySelector<HTMLInputElement>('#std-corr-w')?.value ?? 1.4)),
        maxNewClashes: Number((el.querySelector<HTMLInputElement>('#std-max-clashes')?.value ?? 0)),
        minAreaByFunction: {
          ...s.minAreaByFunction,
          living: Number((el.querySelector<HTMLInputElement>('#std-area-living')?.value ?? 14)),
          bedroom: Number((el.querySelector<HTMLInputElement>('#std-area-bedroom')?.value ?? 9)),
          kitchen: Number((el.querySelector<HTMLInputElement>('#std-area-kitchen')?.value ?? 6)),
          bathroom: Number((el.querySelector<HTMLInputElement>('#std-area-bathroom')?.value ?? 3)),
        },
        requireMepConnected: el.querySelector<HTMLInputElement>('#std-mep')?.checked ?? true,
        includeSoftDiagnostics: el.querySelector<HTMLInputElement>('#std-soft')?.checked ?? true,
        blockOnSoftDiagnostics: el.querySelector<HTMLInputElement>('#std-soft-block')?.checked ?? false,
      };
      try {
        await api.putStandards(slug, next);
        ctx.toast('Стандарты сохранены, открытые MR перепроверены');
        await renderRepoPage(root, slug, ctx, 'standards');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openBranchModal = () => {
    const mr = root.querySelector<HTMLElement>('#modal-root')!;
    mr.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">Создать ветку</h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Имя ветки</div>
              <input class="input mono" id="br-name" placeholder="feat/level4-facade" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Базовая ветка / ref</div>
              <select class="select mono" id="br-from">
                ${detail.branches.map((b) => `<option value="${esc(b.name)}">${esc(b.name)}</option>`).join('')}
              </select>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="m-cancel">Отмена</button>
            <button class="btn btn-primary" id="m-ok">Создать</button>
          </div>
        </div>
      </div>
    `;
    mr.querySelector('#m-cancel')?.addEventListener('click', () => (mr.innerHTML = ''));
    mr.querySelector('#m-ok')?.addEventListener('click', async () => {
      const name = (mr.querySelector<HTMLInputElement>('#br-name')?.value ?? '').trim();
      const fromRef = mr.querySelector<HTMLSelectElement>('#br-from')?.value ?? 'main';
      try {
        await api.createBranch(slug, { name, fromRef });
        mr.innerHTML = '';
        ctx.toast(`Ветка ${name} создана`);
        await renderRepoPage(root, slug, ctx, 'branches');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openCommitModal = (branchName: string) => {
    const mr = root.querySelector<HTMLElement>('#modal-root')!;
    mr.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">Закоммитить изменения ветки <span class="mono">${esc(branchName)}</span></h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Сообщение коммита</div>
              <input class="input" id="cm-msg" placeholder="feat: обновил планировку этажа" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Автор</div>
              <input class="input" id="cm-author" value="architect" />
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="m-cancel">Отмена</button>
            <button class="btn btn-emerald" id="m-ok">Закоммитить</button>
          </div>
        </div>
      </div>
    `;
    mr.querySelector('#m-cancel')?.addEventListener('click', () => (mr.innerHTML = ''));
    mr.querySelector('#m-ok')?.addEventListener('click', async () => {
      const message = (mr.querySelector<HTMLInputElement>('#cm-msg')?.value ?? '').trim();
      const author = (mr.querySelector<HTMLInputElement>('#cm-author')?.value ?? 'architect').trim();
      try {
        await api.createCommit(slug, { branch: branchName, message, author });
        mr.innerHTML = '';
        ctx.toast('Коммит создан, открытые MR обновлены');
        await renderRepoPage(root, slug, ctx, 'branches');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openMrModal = (defaultSource = '') => {
    const mr = root.querySelector<HTMLElement>('#modal-root')!;
    const featureBranches = detail.branches.filter((b) => b.name !== detail.repo.defaultBranch);
    mr.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">Открыть Merge Request</h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Source ветка</div>
              <select class="select mono" id="mr-src">
                ${featureBranches
                  .map(
                    (b) =>
                      `<option value="${esc(b.name)}" ${b.name === defaultSource ? 'selected' : ''}>${esc(b.name)}</option>`,
                  )
                  .join('')}
              </select>
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Target ветка</div>
              <select class="select mono" id="mr-tgt">
                ${detail.branches
                  .map(
                    (b) =>
                      `<option value="${esc(b.name)}" ${b.name === detail.repo.defaultBranch ? 'selected' : ''}>${esc(b.name)}</option>`,
                  )
                  .join('')}
              </select>
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Заголовок MR</div>
              <input class="input" id="mr-title" placeholder="feat: корректировка планировок" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Описание</div>
              <textarea class="textarea" id="mr-desc"></textarea>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="m-cancel">Отмена</button>
            <button class="btn btn-primary" id="m-ok">Создать MR и запустить гейты</button>
          </div>
        </div>
      </div>
    `;
    mr.querySelector('#m-cancel')?.addEventListener('click', () => (mr.innerHTML = ''));
    mr.querySelector('#m-ok')?.addEventListener('click', async () => {
      const sourceBranch = mr.querySelector<HTMLSelectElement>('#mr-src')?.value ?? '';
      const targetBranch = mr.querySelector<HTMLSelectElement>('#mr-tgt')?.value ?? 'main';
      const title = (mr.querySelector<HTMLInputElement>('#mr-title')?.value ?? '').trim();
      const description = (mr.querySelector<HTMLTextAreaElement>('#mr-desc')?.value ?? '').trim();
      try {
        const created = await api.createMr(slug, {
          title,
          description,
          sourceBranch,
          targetBranch,
          author: 'architect',
        });
        mr.innerHTML = '';
        ctx.toast(`MR !${created.mr.number} создан`);
        ctx.navigate(`#/repos/${encodeURIComponent(slug)}/mr/${created.mr.number}`);
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  renderShell();
}
