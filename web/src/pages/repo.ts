import {
  api,
  studioUrl,
  type ArtifactKind,
  type BranchView,
  type BuildArtifactRecord,
  type CommitRecord,
  type DiffResponse,
  type GateStatus,
  type MrListItem,
  type RepoDetailResponse,
  type RepoPipelineRun,
  type StandardsConfig,
} from '../api';
import {
  actorBadge,
  artifactKindBadge,
  deltaClass,
  esc,
  fmtBytes,
  fmtDate,
  fmtDelta,
  gateBadge,
  gateStatusBadge,
  mrStatusBadge,
  renderMiniPipelineStepper,
} from '../components/format';
import { bindPackages, packageButton } from '../components/delivery';
import { createPipelineCard } from '../components/pipelineCard';
import { renderRepoShell, type ForgeNavSection } from '../components/repoShell';
import type { PageContext } from './repos';

export type RepoSection = ForgeNavSection;

const SECTION_LABELS: Record<RepoSection, string> = {
  overview: 'Обзор',
  mrs: 'Merge Requests',
  pipelines: 'Пайплайны',
  branches: 'Ветки',
  commits: 'Коммиты',
  artifacts: 'Артефакты сборки',
  library: 'Библиотека семейств',
  standards: 'Стандарты',
};

export async function renderRepoPage(
  root: HTMLElement,
  slug: string,
  ctx: PageContext,
  section: RepoSection = 'overview',
  initialQuery?: URLSearchParams,
): Promise<void> {
  root.innerHTML = `<div class="card">Загрузка объекта ${esc(slug)}…</div>`;

  let detail: RepoDetailResponse;
  let mrs: MrListItem[];
  let pipelines: RepoPipelineRun[];
  try {
    [detail, mrs, pipelines] = await Promise.all([
      api.getRepo(slug),
      api.listMrs(slug),
      api.listRepoPipelines(slug, 50),
    ]);
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка: ${esc(String(err))}</div>`;
    return;
  }

  const encSlug = encodeURIComponent(slug);
  if (section === 'overview') {
    ctx.setBreadcrumbs([
      { label: 'Объекты', href: '#/' },
      { label: detail.repo.name },
    ]);
  } else {
    ctx.setBreadcrumbs([
      { label: 'Объекты', href: '#/' },
      { label: detail.repo.name, href: `#/repos/${encSlug}` },
      { label: SECTION_LABELS[section] },
    ]);
  }

  const { mainEl, modalEl } = renderRepoShell(root, {
    detail,
    activeSection: section,
    ctx,
  });

  const openBranchModal = (draft?: BranchView) => {
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">${draft ? 'Скопировать черновик в новую ветку' : 'Создать ветку'}</h3>
          ${draft ? `<p>В новой ветке появится копия правок ревизии ${draft.dirty.liveRevision}. Закоммитьте её после проверки. Исходная ветка останется без изменений.</p>` : ''}
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Имя ветки</div>
              <input class="input mono" id="br-name" placeholder="feat/level4-facade" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Базовая ветка / ref</div>
              <select class="select mono" id="br-from" ${draft ? 'disabled' : ''}>
                ${detail.branches.map((b) => `<option value="${esc(b.name)}" ${b.name === (draft?.name ?? detail.repo.defaultBranch) ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}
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
    modalEl.querySelector('#m-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    modalEl.querySelector('#m-ok')?.addEventListener('click', async () => {
      const name = (modalEl.querySelector<HTMLInputElement>('#br-name')?.value ?? '').trim();
      const fromRef = modalEl.querySelector<HTMLSelectElement>('#br-from')?.value ?? 'main';
      try {
        await api.createBranch(slug, { name, fromRef, fromWorkspaceRevision: draft?.dirty.liveRevision });
        modalEl.innerHTML = '';
        ctx.toast(`Ветка ${name} создана`);
        await renderRepoPage(root, slug, ctx, 'branches');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openCommitModal = (branchName: string) => {
    modalEl.innerHTML = `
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
    modalEl.querySelector('#m-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    modalEl.querySelector('#m-ok')?.addEventListener('click', async () => {
      const message = (modalEl.querySelector<HTMLInputElement>('#cm-msg')?.value ?? '').trim();
      const author = (modalEl.querySelector<HTMLInputElement>('#cm-author')?.value ?? 'architect').trim();
      try {
        const expectedRevision = detail.branches.find((b) => b.name === branchName)?.dirty.liveRevision;
        await api.createCommit(slug, { branch: branchName, message, author, expectedRevision });
        modalEl.innerHTML = '';
        ctx.toast('Коммит создан, открытые MR обновлены');
        await renderRepoPage(root, slug, ctx, 'branches');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openMrModal = (defaultSource = '') => {
    const featureBranches = detail.branches.filter((b) => b.name !== detail.repo.defaultBranch);
    modalEl.innerHTML = `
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
    modalEl.querySelector('#m-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    modalEl.querySelector('#m-ok')?.addEventListener('click', async () => {
      const sourceBranch = modalEl.querySelector<HTMLSelectElement>('#mr-src')?.value ?? '';
      const targetBranch = modalEl.querySelector<HTMLSelectElement>('#mr-tgt')?.value ?? 'main';
      const title = (modalEl.querySelector<HTMLInputElement>('#mr-title')?.value ?? '').trim();
      const description = (modalEl.querySelector<HTMLTextAreaElement>('#mr-desc')?.value ?? '').trim();
      try {
        const created = await api.createMr(slug, {
          title,
          description,
          sourceBranch,
          targetBranch,
          author: 'architect',
        });
        modalEl.innerHTML = '';
        ctx.toast(`MR !${created.mr.number} создан`);
        ctx.navigate(`#/repos/${encSlug}/mr/${created.mr.number}`);
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  // ================= SECTION: OVERVIEW =================
  if (section === 'overview') {
    const metrics = detail.mainMetrics;
    const mainHeadHash = metrics?.headCommit ?? detail.branches[0]?.headCommit ?? 'main';
    const openMrs = mrs.filter((m) => m.status === 'open');
    const latestPipes = pipelines.slice(0, 5);

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${esc(detail.repo.name)}</h1>
          <p class="page-subtitle">${esc(detail.repo.description || 'BIM-репозиторий объекта строительства')}</p>
        </div>
        <div class="actions-row">
          <button class="btn" id="ov-new-branch">+ Ветка</button>
          <button class="btn btn-primary" id="ov-new-mr">+ Открыть MR</button>
        </div>
      </div>

      ${
        metrics
          ? `<div class="kpi-grid" style="margin-bottom:14px;">
               <div class="tep-kpi">
                 <div class="label">Этажность (${esc(detail.repo.defaultBranch)})</div>
                 <div class="val">${metrics.storeyCount} эт.</div>
                 <div class="delta">${metrics.roomCount} помещений</div>
               </div>
               <div class="tep-kpi">
                 <div class="label">Поэтажная (GFA)</div>
                 <div class="val">${metrics.grossFloorAreaM2.toFixed(1)} м²</div>
                 <div class="delta">Сети ОВ: ${metrics.mepTotalLengthM.toFixed(1)} м</div>
               </div>
               <div class="tep-kpi">
                 <div class="label">Жилое использование</div>
                 <div class="val">${metrics.residentialAreaM2.toFixed(1)} м²</div>
                 <div class="delta">МОП: ${metrics.commonAreaM2.toFixed(1)} м²</div>
               </div>
               <div class="tep-kpi">
                 <div class="label">Коэф. выхода K1</div>
                 <div class="val">${metrics.efficiencyK1.toFixed(3)}</div>
                 <div class="delta">Сущностей: ${metrics.entityCount}</div>
               </div>
             </div>`
          : ''
      }

      <div class="card" style="margin-bottom:14px;display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;padding:12px 16px;">
        <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;">
          <span class="badge badge-info mono">${esc(detail.repo.defaultBranch)}</span>
          <span class="mono" style="color:var(--text-muted);">HEAD ${esc(mainHeadHash.slice(0, 8))}</span>
          <span style="color:var(--text-muted);font-size:13px;">Артефакты актуальной утверждённой модели:</span>
        </div>
        <div class="actions-row" style="gap:6px;">
          <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${mainHeadHash}/export.ifc">⬇ IFC 4.3</a>
          <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${mainHeadHash}/export.glb">⬇ GLB</a>
          <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${mainHeadHash}/quantities" target="_blank">📊 ТЭП JSON</a>
        </div>
      </div>

      <div class="overview-grid">
        <div class="card">
          <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px;">
            <h3 style="margin:0;font-size:15px;">Открытые Merge Requests (${openMrs.length})</h3>
            <a href="#/repos/${encSlug}/mrs" style="font-size:12.5px;">Все MR (${mrs.length}) →</a>
          </div>
          ${
            openMrs.length === 0
              ? `<div style="color:var(--text-muted);font-size:13px;">Нет открытых Merge Requests.</div>`
              : `<div style="display:flex;flex-direction:column;gap:10px;">
                   ${openMrs
                     .slice(0, 5)
                     .map(
                       (m) => `
                     <div style="border:1px solid var(--border);border-radius:8px;padding:10px;">
                       <div style="display:flex;justify-content:space-between;align-items:flex-start;gap:8px;flex-wrap:wrap;">
                         <div>
                           <a href="#/repos/${encSlug}/mr/${m.number}" style="font-weight:700;">!${m.number} ${esc(m.title)}</a>
                           <div class="mono" style="font-size:11.5px;color:var(--text-muted);margin-top:2px;">
                             ${esc(m.sourceBranch)} → ${esc(m.targetBranch)}
                           </div>
                         </div>
                         ${gateBadge(m.gateStatus)}
                       </div>
                       <div style="margin-top:8px;display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                         ${renderMiniPipelineStepper(m.latestGates)}
                         <div class="actions-row" style="gap:4px;">
                           <a class="btn btn-sm" href="#/repos/${encSlug}/mr/${m.number}">Обзор</a>
                           <a class="btn btn-sm" href="#/repos/${encSlug}/mr/${m.number}/3d">🧊 3D</a>
                         </div>
                       </div>
                     </div>
                   `,
                     )
                     .join('')}
                 </div>`
          }
        </div>

        <div class="card">
          <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px;">
            <h3 style="margin:0;font-size:15px;">Последние пайплайны проверок</h3>
            <a href="#/repos/${encSlug}/pipelines" style="font-size:12.5px;">Все прогоны (${pipelines.length}) →</a>
          </div>
          ${
            latestPipes.length === 0
              ? `<div style="color:var(--text-muted);font-size:13px;">Пайплайны ещё не запускались.</div>`
              : `<div style="display:flex;flex-direction:column;gap:10px;">
                   ${latestPipes
                     .map(
                       (p) => `
                     <div style="border:1px solid var(--border);border-radius:8px;padding:10px;">
                       <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                         <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
                           ${gateStatusBadge(p.overallStatus)}
                           <a href="#/repos/${encSlug}/mr/${p.mrNumber}/pipelines" style="font-weight:700;">!${p.mrNumber}</a>
                           <span class="mono" style="font-size:11.5px;color:var(--text-muted);">${esc(p.sourceBranch)}</span>
                         </div>
                         <span style="font-size:11.5px;color:var(--text-faint);">${fmtDate(p.createdAtMs)}</span>
                       </div>
                       <div style="margin-top:7px;">
                         ${renderMiniPipelineStepper(p.gates)}
                       </div>
                     </div>
                   `,
                     )
                     .join('')}
                 </div>`
          }
        </div>
      </div>
    `;

    mainEl.querySelector('#ov-new-branch')?.addEventListener('click', () => openBranchModal());
    mainEl.querySelector('#ov-new-mr')?.addEventListener('click', () => openMrModal());
    return;
  }

  // ================= SECTION: MERGE REQUESTS =================
  if (section === 'mrs') {
    const hasOpen = mrs.some((m) => m.status === 'open');
    let statusFilter: 'open' | 'merged' | 'closed' | 'all' = hasOpen ? 'open' : 'all';
    let searchQuery = '';

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">Merge Requests</h1>
          <p class="page-subtitle">Ревью проектных изменений, результаты CI/AI-гейтов и обсуждения по модели.</p>
        </div>
        <div class="actions-row">
          <button class="btn btn-primary" id="mr-btn-new">+ Открыть MR</button>
        </div>
      </div>

      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip ${(statusFilter as string) === 'open' ? 'active' : ''}" data-mr-filter="open">
            Открытые (${mrs.filter((m) => m.status === 'open').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'merged' ? 'active' : ''}" data-mr-filter="merged">
            Слитые (${mrs.filter((m) => m.status === 'merged').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'closed' ? 'active' : ''}" data-mr-filter="closed">
            Закрытые (${mrs.filter((m) => m.status === 'closed').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'all' ? 'active' : ''}" data-mr-filter="all">
            Все (${mrs.length})
          </button>
        </div>
        <input class="input" id="mr-search" placeholder="Поиск по названию, ветке или автору…" style="max-width:300px;" />
      </div>

      <div id="mrs-list" style="display:flex;flex-direction:column;gap:10px;"></div>
    `;

    const drawList = () => {
      const listEl = mainEl.querySelector<HTMLElement>('#mrs-list')!;
      const q = searchQuery.trim().toLowerCase();
      const filtered = mrs.filter((m) => {
        if (statusFilter !== 'all' && m.status !== statusFilter) return false;
        if (!q) return true;
        return (
          m.title.toLowerCase().includes(q) ||
          m.sourceBranch.toLowerCase().includes(q) ||
          m.targetBranch.toLowerCase().includes(q) ||
          m.author.toLowerCase().includes(q) ||
          `!${m.number}` === q
        );
      });

      if (filtered.length === 0) {
        listEl.innerHTML = `<div class="card">Подходящих Merge Requests не найдено.</div>`;
        return;
      }

      listEl.innerHTML = filtered
        .map(
          (m) => `
        <div class="card" style="display:flex;justify-content:space-between;align-items:center;gap:16px;flex-wrap:wrap;">
          <div style="min-width:280px;flex:1;">
            <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
              <span class="mono" style="color:var(--text-faint);">!${m.number}</span>
              <a href="#/repos/${encSlug}/mr/${m.number}" style="font-size:15.5px;font-weight:700;">
                ${esc(m.title)}
              </a>
              ${mrStatusBadge(m.status)}
              ${gateBadge(m.gateStatus)}
            </div>
            <div style="margin-top:6px;display:flex;align-items:center;gap:10px;flex-wrap:wrap;font-size:12.5px;color:var(--text-muted);">
              <span class="mono badge badge-muted">${esc(m.sourceBranch)} → ${esc(m.targetBranch)}</span>
              <span>Автор: <b>${esc(m.author)}</b></span>
              <span>Замечаний: <b>${m.openThreadCount}</b> (блокеров: <b style="color:${m.unresolvedBlockerCount > 0 ? 'var(--red)' : 'inherit'}">${m.unresolvedBlockerCount}</b>)</span>
            </div>
            <div style="margin-top:8px;">
              ${renderMiniPipelineStepper(m.latestGates)}
            </div>
          </div>
          <div class="actions-row">
            <a class="btn btn-primary btn-sm" href="#/repos/${encSlug}/mr/${m.number}">
              Открыть MR
            </a>
            <a class="btn btn-sm" href="#/repos/${encSlug}/mr/${m.number}/pipelines">
              Пайплайны
            </a>
            <a class="btn btn-sm" href="#/repos/${encSlug}/mr/${m.number}/3d">
              🧊 3D Ревью
            </a>
          </div>
        </div>
      `,
        )
        .join('');
    };

    mainEl.querySelector('#mr-btn-new')?.addEventListener('click', () => openMrModal());
    mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-filter]').forEach((btn) => {
      btn.addEventListener('click', () => {
        statusFilter = btn.dataset.mrFilter as typeof statusFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-filter]').forEach((b) => {
          b.classList.toggle('active', b.dataset.mrFilter === statusFilter);
        });
        drawList();
      });
    });
    mainEl.querySelector<HTMLInputElement>('#mr-search')?.addEventListener('input', (e) => {
      searchQuery = (e.target as HTMLInputElement).value;
      drawList();
    });

    drawList();
    return;
  }

  // ================= SECTION: PIPELINES =================
  if (section === 'pipelines') {
    let statusFilter: 'all' | GateStatus = 'all';
    let mrFilter = 'all';

    const passCount = pipelines.filter((p) => p.overallStatus === 'pass').length;
    const warnCount = pipelines.filter((p) => p.overallStatus === 'warn').length;
    const failCount = pipelines.filter((p) => p.overallStatus === 'fail').length;
    const mrChoices = Array.from(
      new Map(pipelines.map((p) => [p.mrNumber, `!${p.mrNumber} ${p.mrTitle}`])).entries(),
    );

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">Пайплайны проверок (CI / AI Gates)</h1>
          <p class="page-subtitle">
            История всех запусков 4-этапного пайплайна (Схема → 3D BVH Коллизии → Корпоративные стандарты → AI и ТЭП) с детальными отчётами вне 3D.
          </p>
        </div>
      </div>

      <div class="kpi-grid" style="margin-bottom:14px;">
        <div class="tep-kpi">
          <div class="label">Всего запусков</div>
          <div class="val">${pipelines.length}</div>
        </div>
        <div class="tep-kpi">
          <div class="label">✅ Pass</div>
          <div class="val" style="color:var(--emerald);">${passCount}</div>
        </div>
        <div class="tep-kpi">
          <div class="label">🟡 Warn</div>
          <div class="val" style="color:var(--amber);">${warnCount}</div>
        </div>
        <div class="tep-kpi">
          <div class="label">❌ Fail</div>
          <div class="val" style="color:var(--red);">${failCount}</div>
        </div>
      </div>

      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip active" data-p-status="all">Все (${pipelines.length})</button>
          <button class="filter-chip" data-p-status="fail">❌ Fail (${failCount})</button>
          <button class="filter-chip" data-p-status="warn">🟡 Warn (${warnCount})</button>
          <button class="filter-chip" data-p-status="pass">✅ Pass (${passCount})</button>
        </div>
        <select class="select" id="p-mr-filter" style="max-width:300px;">
          <option value="all">Все Merge Requests</option>
          ${mrChoices.map(([num, label]) => `<option value="${num}">${esc(label)}</option>`).join('')}
        </select>
      </div>

      <div id="pipelines-list" style="display:flex;flex-direction:column;gap:12px;"></div>
    `;

    const drawPipelines = () => {
      const listEl = mainEl.querySelector<HTMLElement>('#pipelines-list')!;
      listEl.innerHTML = '';

      const filtered = pipelines.filter((p) => {
        if (statusFilter !== 'all' && p.overallStatus !== statusFilter) return false;
        if (mrFilter !== 'all' && String(p.mrNumber) !== mrFilter) return false;
        return true;
      });

      if (filtered.length === 0) {
        listEl.innerHTML = `<div class="card">Запусков пайплайнов по заданному фильтру пока нет.</div>`;
        return;
      }

      const firstProblemIdx = filtered.findIndex((p) => p.overallStatus !== 'pass');
      const expandIdx = firstProblemIdx >= 0 ? firstProblemIdx : 0;

      filtered.forEach((run, idx) => {
        const card = createPipelineCard({
          slug,
          run,
          mrNumber: run.mrNumber,
          defaultExpanded: idx === expandIdx,
          canRerun: run.mrStatus === 'open',
          onRerun: async (mrNum) => {
            try {
              await api.checkMr(slug, mrNum);
              ctx.toast(`Пайплайн MR !${mrNum} перезапущен`);
              await renderRepoPage(root, slug, ctx, 'pipelines');
            } catch (err) {
              ctx.toast(String(err), true);
            }
          },
        });
        listEl.appendChild(card);
      });
    };

    mainEl.querySelectorAll<HTMLButtonElement>('[data-p-status]').forEach((btn) => {
      btn.addEventListener('click', () => {
        statusFilter = btn.dataset.pStatus as typeof statusFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-p-status]').forEach((b) => {
          b.classList.toggle('active', b.dataset.pStatus === statusFilter);
        });
        drawPipelines();
      });
    });

    mainEl.querySelector<HTMLSelectElement>('#p-mr-filter')?.addEventListener('change', (e) => {
      mrFilter = (e.target as HTMLSelectElement).value;
      drawPipelines();
    });

    drawPipelines();
    return;
  }

  // ================= SECTION: BRANCHES =================
  if (section === 'branches') {
    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">Ветки и Live Workspaces</h1>
          <p class="page-subtitle">
            Каждая ветка имеет живое пространство BIMbo Engine для совместной работы в 3D Studio и по MCP.
          </p>
        </div>
        <div class="actions-row">
          <button class="btn btn-primary" id="br-btn-new">+ Ветка</button>
        </div>
      </div>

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
                      b.dirty.isDirty
                        ? `${b.protected ? '' : `<button class="btn btn-sm btn-emerald" data-commit-branch="${esc(b.name)}">Закоммитить</button>`}
                           <button class="btn btn-sm" data-fork-draft="${esc(b.name)}">Скопировать в ветку</button>
                           <button class="btn btn-sm" data-reset-branch="${esc(b.name)}">Сбросить</button>`
                        : ''
                    }
                    ${
                      !b.protected
                        ? `<button class="btn btn-sm" data-mr-branch="${esc(b.name)}">Открыть MR</button>
                           <button class="btn btn-sm" style="color:var(--red);" data-delete-branch="${esc(b.name)}" ${b.dirty.isDirty ? 'disabled' : ''}>Удалить</button>`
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

    mainEl.querySelector('#br-btn-new')?.addEventListener('click', () => openBranchModal());
    mainEl.querySelectorAll<HTMLButtonElement>('[data-fork-draft]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const draft = detail.branches.find((b) => b.name === btn.dataset.forkDraft);
        if (draft) openBranchModal(draft);
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-copy-ws]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const val = btn.dataset.copyWs ?? '';
        await navigator.clipboard.writeText(val);
        ctx.toast(`Скопирован docId для MCP: ${val}`);
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-reset-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.resetBranch ?? '';
        const branch = detail.branches.find((b) => b.name === bname);
        if (!branch || !window.confirm(`Сбросить черновик «${bname}» до коммита ${branch.headCommit.slice(0, 8)}? Изменения в Studio будут заменены.`)) return;
        try {
          await api.resetBranch(slug, bname, branch.dirty.liveRevision);
          ctx.toast(`Черновик ветки ${bname} сброшен к HEAD`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-commit-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openCommitModal(btn.dataset.commitBranch ?? ''));
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openMrModal(btn.dataset.mrBranch ?? ''));
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-delete-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.deleteBranch ?? '';
        if (!window.confirm(`Удалить ветку «${bname}» и её рабочую копию Studio?`)) return;
        try {
          await api.deleteBranch(slug, bname);
          ctx.toast(`Ветка ${bname} удалена`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });
    return;
  }

  // ================= SECTION: COMMITS =================
  if (section === 'commits') {
    let selectedRef = '';
    let commits: CommitRecord[] = detail.recentCommits;
    const diffCache = new Map<string, DiffResponse>();
    const expandedDiffs = new Set<string>();

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">История коммитов</h1>
          <p class="page-subtitle">Иммутабельный DAG-граф версий модели, семантический diff и выгрузки IFC / GLB / ТЭП.</p>
        </div>
        <div class="actions-row">
          <select class="select mono" id="commit-ref-filter" style="min-width:220px;">
            <option value="">Все ветки (${detail.totalCommitCount} комм.)</option>
            ${detail.branches
              .map((b) => `<option value="${esc(b.name)}">ветка: ${esc(b.name)}</option>`)
              .join('')}
          </select>
        </div>
      </div>

      <div class="card" style="padding:0;overflow:hidden;" id="commits-table-card"></div>
    `;

    const drawCommits = () => {
      const wrap = mainEl.querySelector<HTMLElement>('#commits-table-card')!;
      if (commits.length === 0) {
        wrap.innerHTML = `<div style="padding:16px;">Коммитов не найдено.</div>`;
        return;
      }

      wrap.innerHTML = `
        <table class="table">
          <thead>
            <tr>
              <th>Коммит</th>
              <th>Сообщение и интенты</th>
              <th>Автор</th>
              <th>Родители</th>
              <th>Сущности</th>
              <th>Действия / Экспорт</th>
            </tr>
          </thead>
          <tbody>
            ${commits
              .map((c) => {
                const diffData = diffCache.get(c.hash);
                const isOpen = expandedDiffs.has(c.hash);
                return `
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
                    ${
                      c.parents.length > 0
                        ? `<button class="btn btn-sm ${isOpen ? 'btn-primary' : ''}" data-commit-diff="${esc(c.hash)}">
                             ${isOpen ? 'Скрыть Diff' : 'Diff'}
                           </button>`
                        : ''
                    }
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/export.ifc">IFC</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/export.glb">GLB</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/quantities" target="_blank">ТЭП</a>
                  </div>
                </td>
              </tr>
              ${
                isOpen && diffData
                  ? `<tr>
                       <td colspan="6" style="background:var(--surface-muted);padding:12px 16px;">
                         <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:8px;">
                           <div class="actions-row" style="gap:6px;">
                             <span class="badge badge-pass">+${diffData.diff.summary.added} добавлено</span>
                             <span class="badge badge-warn">~${diffData.diff.summary.modified} изменено</span>
                             <span class="badge badge-fail">-${diffData.diff.summary.deleted} удалено</span>
                           </div>
                           <div class="mono" style="font-size:11.5px;color:var(--text-muted);">
                             GFA: <span class="${deltaClass(diffData.tepDiff.grossFloorAreaM2.delta)}">${fmtDelta(diffData.tepDiff.grossFloorAreaM2.delta)} м²</span> ·
                             Жилая: <span class="${deltaClass(diffData.tepDiff.residentialAreaM2.delta)}">${fmtDelta(diffData.tepDiff.residentialAreaM2.delta)} м²</span>
                           </div>
                         </div>
                         <div style="display:flex;flex-wrap:wrap;gap:6px;">
                           ${diffData.diff.added.slice(0, 12).map((a) => `<span class="badge badge-pass">+ ${esc(a.name)}</span>`).join('')}
                           ${diffData.diff.modified.slice(0, 12).map((m) => `<span class="badge badge-warn">~ ${esc(m.name)} (${m.fields.length} пол.)</span>`).join('')}
                           ${diffData.diff.deleted.slice(0, 12).map((d) => `<span class="badge badge-fail">- ${esc(d.name)}</span>`).join('')}
                         </div>
                       </td>
                     </tr>`
                  : ''
              }
            `;
              })
              .join('')}
          </tbody>
        </table>
      `;

      wrap.querySelectorAll<HTMLButtonElement>('[data-commit-diff]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const hash = btn.dataset.commitDiff ?? '';
          if (expandedDiffs.has(hash)) {
            expandedDiffs.delete(hash);
            drawCommits();
            return;
          }
          const commit = commits.find((c) => c.hash === hash);
          if (!commit || commit.parents.length === 0) return;
          if (!diffCache.has(hash)) {
            try {
              const res = await api.diffRefs(slug, commit.parents[0], commit.hash);
              diffCache.set(hash, res);
            } catch (err) {
              ctx.toast(String(err), true);
              return;
            }
          }
          expandedDiffs.add(hash);
          drawCommits();
        });
      });
    };

    mainEl.querySelector<HTMLSelectElement>('#commit-ref-filter')?.addEventListener('change', async (e) => {
      selectedRef = (e.target as HTMLSelectElement).value;
      try {
        commits = await api.listCommits(slug, selectedRef || undefined, 60);
        drawCommits();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    drawCommits();
    return;
  }

  // ================= SECTION: BUILD ARTIFACTS =================
  if (section === 'artifacts') {
    let kindFilter: 'all' | ArtifactKind = 'all';
    const gateRunFilter = initialQuery?.get('gateRunId')?.trim() || '';
    let artifacts: BuildArtifactRecord[] = [];
    try {
      artifacts = await api.listRepoArtifacts(slug, { gateRunId: gateRunFilter || undefined, limit: 500 });
    } catch (err) {
      mainEl.innerHTML = `<div class="card">Ошибка загрузки артефактов: ${esc(String(err))}</div>`;
      return;
    }

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">Артефакты сборки</h1>
          <p class="page-subtitle">
            Скачайте ZIP со всеми файлами через фильтр «Комплекты». При упаковке браузер проверит SHA-256 каждого файла.
          </p>
        </div>
        <div class="actions-row" style="gap:8px;">
          <select class="select mono" id="art-build-ref" style="min-width:190px;">
            ${detail.branches
              .map(
                (b) =>
                  `<option value="${esc(b.name)}" ${b.name === detail.repo.defaultBranch ? 'selected' : ''}>${esc(b.name)} (${esc(b.headCommit.slice(0, 8))})</option>`,
              )
              .join('')}
          </select>
          <button class="btn btn-primary" id="art-build-btn">Собрать комплект</button>
        </div>
      </div>

      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip active" data-art-kind="all">Все (${artifacts.length})</button>
          <button class="filter-chip" data-art-kind="manifest">Комплекты (${artifacts.filter(a => a.kind === 'manifest').length})</button>
          <button class="filter-chip" data-art-kind="scheduleCsv">Ведомости CSV (${artifacts.filter(a => a.kind === 'scheduleCsv').length})</button>
          <button class="filter-chip" data-art-kind="roomsCsv">Экспликация CSV (${artifacts.filter(a => a.kind === 'roomsCsv').length})</button>
          <button class="filter-chip" data-art-kind="model">BIMbo (${artifacts.filter(a => a.kind === 'model').length})</button>
          ${artifacts.some(a => a.kind === 'asset') ? '<button class="filter-chip" data-art-kind="asset">Ресурсы</button>' : ''}
          <button class="filter-chip" data-art-kind="ifc43">IFC 4.3 (${artifacts.filter((a) => a.kind === 'ifc43').length})</button>
          <button class="filter-chip" data-art-kind="glb">GLB 3D (${artifacts.filter((a) => a.kind === 'glb').length})</button>
          <button class="filter-chip" data-art-kind="quantities">ТЭП JSON (${artifacts.filter((a) => a.kind === 'quantities').length})</button>
          <button class="filter-chip" data-art-kind="storeySvg">2D SVG (${artifacts.filter((a) => a.kind === 'storeySvg').length})</button>
        </div>
        ${
          gateRunFilter
            ? `<div class="actions-row" style="gap:6px;" id="art-gate-pill">
                 <span class="badge badge-info mono">Пайплайн: ${esc(gateRunFilter.slice(0, 14))}</span>
                 <button class="btn btn-sm" id="art-clear-gate">Сбросить фильтр</button>
               </div>`
            : ''
        }
      </div>

      <div class="card" style="padding:0;overflow:hidden;" id="artifacts-table-wrap"></div>
    `;

    const drawArtifacts = () => {
      const wrap = mainEl.querySelector<HTMLElement>('#artifacts-table-wrap')!;
      const filtered = artifacts.filter((a) => {
        if ((kindFilter as string) !== 'all' && a.kind !== kindFilter) return false;
        if (gateRunFilter && a.gateRunId !== gateRunFilter) return false;
        return true;
      });
      if (filtered.length === 0) {
        wrap.innerHTML = `<div style="padding:16px;color:var(--text-muted);">Подходящих артефактов сборки не найдено. Нажмите «Собрать артефакты» выше.</div>`;
        return;
      }

      wrap.innerHTML = `
        <table class="table">
          <thead>
            <tr>
              <th>Тип</th>
              <th>Файл и описание</th>
              <th>Источник / Коммит</th>
              <th>Размер</th>
              <th>SHA-256</th>
              <th>Дата</th>
              <th>Действия</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map(
                (a) => `
              <tr>
                <td>${artifactKindBadge(a.kind)}</td>
                <td>
                  <div style="font-weight:600;">${esc(a.label)}</div>
                  <div class="mono" style="font-size:11.5px;color:var(--text-faint);">${esc(a.filename)}</div>
                </td>
                <td>
                  <div class="actions-row" style="gap:5px;">
                    ${a.branchName ? `<span class="badge badge-muted mono">${esc(a.branchName)}</span>` : ''}
                    ${a.mrNumber ? `<a class="badge badge-info" href="#/repos/${encSlug}/mr/${a.mrNumber}/artifacts">MR !${a.mrNumber}</a>` : ''}
                  </div>
                  <div class="mono" style="font-size:11px;color:var(--text-faint);margin-top:2px;">${esc(a.commitHash.slice(0, 8))} · ${esc(a.createdBy)}</div>
                </td>
                <td class="mono">${fmtBytes(a.sizeBytes)}</td>
                <td>
                  <button class="btn btn-sm mono" data-copy-sha="${esc(a.sha256)}" title="${esc(a.sha256)}">
                    ${esc(a.sha256.slice(0, 10))}…
                  </button>
                </td>
                <td style="font-size:12px;color:var(--text-muted);">${fmtDate(a.createdAtMs)}</td>
                <td>
                  <div class="actions-row" style="gap:6px;">
                    ${packageButton(a)}
                    <a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" download="${esc(a.filename)}">
                      ⬇ Скачать
                    </a>
                    ${
                      a.kind === 'storeySvg' || a.kind === 'quantities'
                        ? `<a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" target="_blank" rel="noreferrer">↗</a>`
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
      `;

      bindPackages(wrap, slug, filtered, msg => ctx.toast(msg, true));
      wrap.querySelectorAll<HTMLButtonElement>('[data-copy-sha]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const sha = btn.dataset.copySha ?? '';
          await navigator.clipboard.writeText(sha);
          ctx.toast(`SHA-256 скопирован: ${sha}`);
        });
      });
    };

    mainEl.querySelectorAll<HTMLButtonElement>('[data-art-kind]').forEach((btn) => {
      btn.addEventListener('click', () => {
        kindFilter = btn.dataset.artKind as typeof kindFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-art-kind]').forEach((b) => {
          b.classList.toggle('active', b.dataset.artKind === kindFilter);
        });
        drawArtifacts();
      });
    });

    mainEl.querySelector('#art-clear-gate')?.addEventListener('click', () => {
      window.location.hash = `#/repos/${encSlug}/artifacts`;
    });

    mainEl.querySelector('#art-build-btn')?.addEventListener('click', async () => {
      const ref = mainEl.querySelector<HTMLSelectElement>('#art-build-ref')?.value;
      try {
        await api.buildRepoArtifacts(slug, { ref, actor: 'architect-ui' });
        ctx.toast(`Собраны артефакты (IFC, GLB, ТЭП, SVG) для ${ref ?? 'main'}`);
        if (gateRunFilter) window.location.hash = `#/repos/${encSlug}/artifacts`;
        else await renderRepoPage(root, slug, ctx, 'artifacts');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    drawArtifacts();
    return;
  }

  // ================= SECTION: STANDARDS =================
  const s: StandardsConfig = detail.standards;
  mainEl.innerHTML = `
    <div class="page-header">
      <div>
        <h1 class="page-title">Корпоративные стандарты проектирования (Standards-as-Code)</h1>
        <p class="page-subtitle">
          Сохранение автоматически пересчитает гейты во всех открытых Merge Request.
        </p>
      </div>
    </div>
    <div class="card" style="max-width:760px;">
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

  mainEl.querySelector('#btn-save-standards')?.addEventListener('click', async () => {
    const next: StandardsConfig = {
      minStoreyHeightM: Number(mainEl.querySelector<HTMLInputElement>('#std-min-h')?.value ?? 2.7),
      maxStoreyHeightM: Number(mainEl.querySelector<HTMLInputElement>('#std-max-h')?.value ?? 4.5),
      minCorridorWidthM: Number(mainEl.querySelector<HTMLInputElement>('#std-corr-w')?.value ?? 1.4),
      maxNewClashes: Number(mainEl.querySelector<HTMLInputElement>('#std-max-clashes')?.value ?? 0),
      minAreaByFunction: {
        ...s.minAreaByFunction,
        living: Number(mainEl.querySelector<HTMLInputElement>('#std-area-living')?.value ?? 14),
        bedroom: Number(mainEl.querySelector<HTMLInputElement>('#std-area-bedroom')?.value ?? 9),
        kitchen: Number(mainEl.querySelector<HTMLInputElement>('#std-area-kitchen')?.value ?? 6),
        bathroom: Number(mainEl.querySelector<HTMLInputElement>('#std-area-bathroom')?.value ?? 3),
      },
      requireMepConnected: mainEl.querySelector<HTMLInputElement>('#std-mep')?.checked ?? true,
      includeSoftDiagnostics: mainEl.querySelector<HTMLInputElement>('#std-soft')?.checked ?? true,
      blockOnSoftDiagnostics: mainEl.querySelector<HTMLInputElement>('#std-soft-block')?.checked ?? false,
    };
    try {
      await api.putStandards(slug, next);
      ctx.toast('Стандарты сохранены, открытые MR перепроверены');
      await renderRepoPage(root, slug, ctx, 'standards');
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });
}
