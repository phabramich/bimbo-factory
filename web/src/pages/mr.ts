import { openCommit } from '../components/commit';
import {
  api,
  studioUrl,
  type Aabb3,
  type BuildArtifactRecord,
  type RoomRow,
  type ConflictChoice,
  type MetricDelta,
  type GateRunRecord,
  type MrDetailResponse,
  type OpeningTaskRecord,
  type OpeningTaskStatus,
  type Point3,
  type RenderPlan,
  type RepoDetailResponse,
  type ReviewSeverity,
  type ReviewThreadRecord,
} from '../api';
import {
  artifactKindBadge,
  buildMr3dLink,
  deltaClass,
  esc,
  fmtBytes,
  fmtDate,
  fmtDelta,
  gateStatusBadge,
  shortGateName,
  severityBadge,
  sourceLabel,
} from '../components/format';
import { createPipelineCard } from '../components/pipelineCard';
import { renderRepoShell } from '../components/repoShell';
import { bindPackages, packageButton } from '../components/delivery';
import type {
  ClipAxis,
  DiffViewport,
  DiffViewMode,
  DisciplineKey,
  ViewportPin,
} from '../viewer/diffViewport';
import type { PageContext } from './repos';

export type MrTab = 'metrics' | 'overview' | 'pipelines' | 'diff' | 'openings' | 'conflicts' | 'artifacts' | '3d';

export interface MrFocusTarget {
  threadId?: string;
  entityIds?: string[];
  point?: Point3;
}

const renderPlanCache = new Map<string, { basePlan: RenderPlan; headPlan: RenderPlan }>();

function planCacheKey(detail: MrDetailResponse, slug: string, mrNumber: number): string {
  return `${slug}:${mrNumber}:${detail.mr.baseCommit}:${detail.mr.headCommit}:${detail.evaluationMode}:${detail.draftRevision ?? 'saved'}`;
}

function invalidatePlanCache(slug: string, mrNumber: number): void {
  const prefix = `${slug}:${mrNumber}:`;
  for (const key of renderPlanCache.keys()) {
    if (key.startsWith(prefix)) {
      renderPlanCache.delete(key);
    }
  }
}

const FUNCTION_LABELS: Record<string, string> = {
  living: 'Жилая / гостиная',
  bedroom: 'Спальня',
  kitchen: 'Кухня',
  bathroom: 'Санузел / ванная',
  corridor: 'Коридор',
  lobby: 'Вестибюль / холл',
  stairwell: 'Лестничная клетка',
  elevator: 'Лифтовой холл',
  technical: 'Техническое помещение',
  office: 'Офис / кабинет',
  retail: 'Коммерция / ритейл',
  other: 'Прочее',
};

function roomCell(room: RoomRow | null) {
  if (!room) return '<span style="color:var(--text-muted)">—</span>';
  const context = [room.building, room.section, room.storey].filter(Boolean).join(' / ');
  const zones = room.zones.map(z => [z.unitCode, z.name].filter(Boolean).join(' ')).join(', ');
  const dimensions = [`Высота ${room.height.toFixed(2)} м`, room.baseOffset ? `смещение ${room.baseOffset} м` : '',
    room.unheated ? 'без отопления' : '', room.createdPhase && `с фазы «${room.createdPhase}»`,
    room.demolishedPhase && `демонтаж «${room.demolishedPhase}»`].filter(Boolean).join(' · ');
  return `<div title="${esc(room.ifcGlobalId)}">
    <strong>${esc([room.number, room.name].filter(Boolean).join(' · '))}</strong> · ${room.areaM2.toFixed(3)} м²
    <div>${esc(context)} · ${esc(FUNCTION_LABELS[room.function] ?? room.function)}</div>
    <div style="font-size:12px;color:var(--text-muted)">${esc([zones, dimensions].filter(Boolean).join(' · '))}</div>
  </div>`;
}

function roomReview(changes: MrDetailResponse['roomChanges'], slug: string, mrNumber: number) {
  if (!changes.length) return '';
  return `<details class="report-details rooms">
    <summary>Изменения по помещениям (${changes.length})</summary>
    <div class="table-wrap"><table class="table"><thead><tr><th>Было</th><th>Стало</th><th>Δ площади</th><th>В модели</th></tr></thead>
    <tbody>${changes.map(({ id, before, after, outlineChanged }) => {
      const delta = (after?.areaM2 ?? 0) - (before?.areaM2 ?? 0);
      const note = !before ? 'Добавлено' : !after ? 'Удалено' : outlineChanged ? 'Новый контур' : 'Изменено';
      return `<tr><td>${roomCell(before)}</td><td>${roomCell(after)}</td>
        <td><span class="mono ${deltaClass(delta)}">${fmtDelta(delta, 3)} м²</span><br>${note}</td>
        <td><a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: id })}" title="${esc(id)}">В 3D</a></td></tr>`;
    }).join('')}</tbody></table></div>
  </details>`;
}

const modeNames: Record<string, string> = {
  mergedResult: 'Результат слияния', resolvedResult: 'Слияние с выбранными решениями',
  conflictFallback: 'Есть конфликт. Только исходная ветка', historicalMerge: 'Сохранённое слияние',
  closedSnapshot: 'Снимок закрытого запроса',
};

const TAB_LABELS: Record<MrTab, string> = {
  overview: 'Обсуждение',
  metrics: 'Показатели',
  pipelines: 'Пайплайны',
  diff: 'Изменения',
  openings: 'Отверстия',
  conflicts: 'Конфликты',
  artifacts: 'Артефакты',
  '3d': '3D-ревью',
};

export async function renderMrPage(
  root: HTMLElement,
  slug: string,
  mrNumber: number,
  ctx: PageContext,
  initialTab: MrTab = '3d',
  initialFocusTarget?: MrFocusTarget,
  query?: URLSearchParams,
): Promise<() => void> {
  let disposed = false;
  let viewport: DiffViewport | null = null;
  const activeTab: MrTab = initialTab;
  const focusTarget: MrFocusTarget | undefined = initialFocusTarget;

  const disposeViewport = () => {
    viewport?.dispose();
    viewport = null;
  };

  const renderInner = async (tab: MrTab, target?: MrFocusTarget): Promise<void> => {
    if (disposed) return;
    disposeViewport();
    root.innerHTML = `<div class="card">Загрузка Merge Request !${mrNumber}…</div>`;

    let repoDetail: RepoDetailResponse;
    let detail: MrDetailResponse;
    try {
      const preview = ['3d', 'metrics', 'diff', 'overview'].includes(tab);
      const compact = !target?.threadId && !['overview', 'artifacts'].includes(tab);
      [repoDetail, detail] = await Promise.all([api.getRepo(slug), api.getMr(slug, mrNumber, preview, compact)]);
    } catch (err) {
      if (disposed) return;
      root.innerHTML = `<div class="card">Ошибка загрузки MR: ${esc(String(err))}</div>`;
      return;
    }
    if (disposed) return;

    let currentTab: MrTab = tab;
    if (currentTab === 'conflicts' && detail.mergeCheck.conflicts.length === 0) {
      currentTab = 'overview';
    }

  const encSlug = encodeURIComponent(slug);
  const mrHrefBase = `#/repos/${encSlug}/mr/${mrNumber}`;
  const conflictChoices: Record<string, ConflictChoice> = {};

  // Persistent 3D state while staying inside 3D tab
  let sidebar3dTab: 'threads' | 'diff' | 'conflicts' =
    target?.threadId ? 'threads' : 'diff';
  let viewMode: DiffViewMode = 'diff';
  let showGhost = true;
  let showContext = Boolean(target?.threadId);
  let showPins = true;
  let selectedThreadId: string | null = target?.threadId ?? null;
  let placePinActive = false;
  let pendingAnchor: { point: Point3; entityIds: string[] } | null = null;

  ctx.setBreadcrumbs([
    { label: 'Объекты', href: '#/' },
    { label: repoDetail.repo.name, href: `#/repos/${encSlug}` },
    { label: 'Запросы на слияние', href: `#/repos/${encSlug}/mrs` },
    { label: `!${mrNumber} (${TAB_LABELS[currentTab]})` },
  ]);

  const { mainEl, modalEl } = renderRepoShell(root, {
    detail: repoDetail,
    activeSection: 'mrs',
    ctx,
  });

  const draft = detail.draftRevision !== undefined;
  const dirty = detail.sourceDirty.isDirty;
  const changes = detail.diff.summary;
  const empty = !changes.added && !changes.modified && !changes.deleted;
  const runIsCurrent = !dirty && detail.latestGateRun?.headCommit === detail.mr.headCommit &&
    detail.latestGateRun.baseCommit === detail.mr.baseCommit;
  const openFixesCount = detail.threads.filter(
    (t) => t.status === 'open' && Boolean(t.suggestedIntent),
  ).length;
  const gates = detail.latestGateRun?.gates ?? [];
  const tep = detail.tepDiff;
  const isMerged = detail.mr.status === 'merged';
  const isClosed = detail.mr.status === 'closed';
  const hasConflicts = detail.mergeCheck.conflicts.length > 0;
  const blockingHumanThread = detail.threads.some(
    (t) => t.source === 'human' && t.status === 'open' && t.severity === 'blocker',
  );
  const readyToSubmit = () =>
    detail.mergeCheck.canMerge ||
    (hasConflicts && detail.mr.status === 'open' && !blockingHumanThread &&
      !dirty && !detail.targetDirty.isDirty &&
      detail.mergeCheck.conflicts.every((c) => conflictChoices[c.entityId] !== undefined));

  const updateMergeButtonState = () => {
    const mergeBtn = mainEl.querySelector<HTMLButtonElement>('#btn-merge');
    if (!mergeBtn) return;
    mergeBtn.disabled = !readyToSubmit();
  };

  mainEl.innerHTML = `
    <div class="mr-head">
      <div class="actions-row">
        <h1 class="page-title"><span class="mono">!${detail.mr.number}</span> ${esc(detail.mr.title)}</h1>
        <button id="mr-tools" class="btn btn-sm" aria-controls="mr-actions" aria-expanded="false">Действия</button>
        <span class="badge ${dirty ? 'badge-warn' : detail.mergeCheck.canMerge ? 'badge-pass' : 'badge-muted'}">
          ${isMerged ? 'Слит' : isClosed ? 'Закрыт' : dirty ? 'Черновик Studio' : empty && !hasConflicts ? 'Нет изменений' : detail.mergeCheck.canMerge ? 'Можно слить' : 'Требует решения'}
        </span>
        <span class="meta"><span class="mono">${esc(detail.mr.sourceBranch)} → ${esc(detail.mr.targetBranch)}</span></span>
      </div>
      <div class="actions-row mr-actions" id="mr-actions">
        <button class="btn btn-sm" id="compare-plans">Сравнить планы MR</button>
        ${detail.sourceWorkspaceDocId ? `<a class="btn btn-sm" href="${studioUrl(detail.sourceWorkspaceDocId, { repo: slug, branch: detail.mr.sourceBranch, mr: mrNumber })}" target="_blank" rel="noreferrer">В Studio ↗</a>` : ''}
        <button class="btn btn-sm" id="refresh-review">Обновить</button>
        ${currentTab === 'pipelines' && !dirty && !isClosed && !isMerged ? '<button class="btn" id="btn-recheck">Запустить проверки</button>' : ''}
        ${currentTab === 'overview' && runIsCurrent && detail.mr.status === 'open' && openFixesCount > 0
            ? `<button class="btn" id="btn-apply-all">Применить исправления (${openFixesCount})</button>` : ''}
        ${!isMerged && (currentTab === 'overview' || isClosed) ? `<button class="btn quiet" id="btn-toggle-status">${isClosed ? 'Переоткрыть MR' : 'Закрыть MR'}</button>` : ''}
        ${detail.mr.status === 'open' && !dirty && (!empty || hasConflicts)
            ? `<button class="btn btn-primary" id="btn-merge" ${readyToSubmit() ? '' : 'disabled'} title="${esc(detail.mergeCheck.blockedReasons.join(' | '))}">
                 Слить в ${esc(detail.mr.targetBranch)}
               </button>` : ''}
      </div>
    </div>
    ${dirty ? `<div class="draft-bar">
        <span>${draft ? 'Показаны правки Studio' : 'Этот раздел использует коммиты. В Studio есть правки'} · рев. ${detail.sourceDirty.liveRevision}
        · +${detail.sourceDirty.added} ~${detail.sourceDirty.modified} −${detail.sourceDirty.deleted}</span>
        ${draft ? '<button class="btn btn-sm btn-primary" id="commit-draft">Закоммитить</button>'
          : `<a href="${mrHrefBase}/3d">Посмотреть черновик в 3D</a>`}
      </div>` : ''}
    ${detail.targetDirty.isDirty ? `<p class="blocked">В целевой ветке есть черновик. <a href="#/repos/${encSlug}/branches">Открыть ветки</a></p>` : ''}
    ${detail.mr.status === 'open' && !dirty && !detail.targetDirty.isDirty && (!empty || hasConflicts) && detail.mergeCheck.blockedReasons.length
      ? `<div class="blocked">${detail.mergeCheck.blockedReasons.map(esc).join(' · ')}</div>` : ''}
    <nav class="tabs mr-tabs" aria-label="Запрос на слияние">
      <a class="tab-btn ${currentTab === '3d' ? 'active' : ''}" href="${mrHrefBase}/3d">Изменения в 3D</a>
      <a class="tab-btn ${currentTab === 'metrics' ? 'active' : ''}" href="${mrHrefBase}/metrics">Показатели</a>
      <a class="tab-btn ${currentTab === 'overview' ? 'active' : ''}" href="${mrHrefBase}/overview">Обсуждение</a>
      ${hasConflicts ? `<a class="tab-btn ${currentTab === 'conflicts' ? 'active' : ''}" href="${mrHrefBase}/conflicts">Конфликты (${detail.mergeCheck.conflicts.length})</a>` : ''}
      <a class="tab-btn ${currentTab === 'pipelines' ? 'active' : ''}" href="${mrHrefBase}/pipelines">Проверки</a>
      <details class="review-more"><summary class="tab-btn">${['diff','openings','artifacts'].includes(currentTab) ? TAB_LABELS[currentTab] : 'Ещё'}</summary>
        <div><a href="${mrHrefBase}/diff">Список изменений</a>
        <a href="${mrHrefBase}/openings">Отверстия</a>
        <a href="${mrHrefBase}/artifacts">Артефакты</a></div>
      </details>
    </nav>
    <div id="mr-tab-body"></div>
  `;
  mainEl.querySelector('.mr-tabs .active')?.setAttribute('aria-current', 'page');
  const tools = mainEl.querySelector<HTMLButtonElement>('#mr-tools')!;
  tools.onclick = () => tools.setAttribute('aria-expanded', String(tools.getAttribute('aria-expanded') !== 'true'));
  mainEl.querySelector('#commit-draft')?.addEventListener('click', () => {
    openCommit(modalEl, slug, { name: detail.mr.sourceBranch, headCommit: detail.mr.headCommit, dirty: detail.sourceDirty },
      ctx, async () => { invalidatePlanCache(slug, mrNumber); await renderInner(currentTab); });
  });
  mainEl.querySelector('#refresh-review')?.addEventListener('click', () => {
    invalidatePlanCache(slug, mrNumber);
    void renderInner(currentTab);
  });

  // Wire top MR action buttons
  mainEl.querySelector('#btn-recheck')?.addEventListener('click', async event => {
    const button = event.currentTarget as HTMLButtonElement;
    button.disabled = true;
    button.textContent = 'Проверяем…';
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.checkMr(slug, mrNumber);
      ctx.toast('Проверки завершены');
      await renderInner(currentTab);
    } catch (err) {
      button.disabled = false;
      button.textContent = 'Запустить проверки';
      ctx.toast(String(err), true);
    }
  });

  mainEl.querySelector('#btn-toggle-status')?.addEventListener('click', async () => {
    const nextStatus = detail.mr.status === 'closed' ? 'open' : 'closed';
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.setMrStatus(slug, mrNumber, nextStatus);
      ctx.toast(nextStatus === 'closed' ? `MR !${mrNumber} закрыт` : `MR !${mrNumber} переоткрыт`);
      await renderInner(currentTab);
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });

  mainEl.querySelector('#btn-apply-all')?.addEventListener('click', async () => {
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.applyAllFixes(slug, mrNumber);
      ctx.toast('Исправления применены.');
      await renderInner(currentTab);
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });

  mainEl.querySelector('#btn-merge')?.addEventListener('click', async () => {
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.mergeMr(slug, mrNumber, {
        author: 'gip-lead',
        conflictResolutions: conflictChoices,
        expectedHeadCommit: detail.mr.headCommit,
        expectedBaseCommit: detail.mr.baseCommit,
      });
      ctx.toast(`MR !${mrNumber} успешно слит в ${detail.mr.targetBranch}!`);
      await renderInner(currentTab);
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });

  const bodyEl = mainEl.querySelector<HTMLElement>('#mr-tab-body')!;
  const comparison=mainEl.querySelector<HTMLButtonElement>('#compare-plans')!;
  comparison.onclick=async()=>{
    const {openDesign}=await import('../../../vendor/bimbo-core/clients/viewer/src/design');
    if(!comparison.isConnected) return;
    openDesign({title:'MR !'+mrNumber+' · '+detail.mr.targetBranch+' → '+(draft ? 'черновик ' + detail.mr.sourceBranch : modeNames[detail.evaluationMode] ?? detail.evaluationMode),
      request:query=>api.design(slug,query,{mr:mrNumber,expectedBaseCommit:detail.mr.baseCommit,
        expectedHeadCommit:detail.mr.headCommit,expectedDraftRevision:detail.draftRevision,expectedMode:detail.evaluationMode})});
  };


  const anchored = detail.threads.filter(t=>t.anchor.point);
  const pinNumbers = new Map(anchored.map((thread,index)=>[thread.id,index+1]));
  const renderThreadCardHtml = (t: ReviewThreadRecord, compact3d: boolean): string => {
    const focusLink = buildMr3dLink(slug, mrNumber, { threadId: t.id });
    return `
      <div class="thread-card ${t.status === 'resolved' ? 'resolved' : ''} ${selectedThreadId === t.id ? 'selected' : ''}" data-thread-id="${esc(t.id)}">
        <div class="thread-header">
          <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
            ${t.anchor.point ? `<span class="mono">№${pinNumbers.get(t.id)}</span>` : ''}
            <span class="badge badge-muted">${t.ruleCode === 'AI_TEP_SUMMARY' ? 'Расчёт ТЭП' : sourceLabel(t.source)}</span>
            ${severityBadge(t.severity)}
            ${t.status === 'resolved' ? `<span class="badge badge-pass">Снято</span>` : ''}
          </div>
          <div class="actions-row" style="gap:4px;">
            ${
              t.anchor.point || t.anchor.entityIds.length > 0
                ? compact3d
                  ? `<button class="btn btn-sm" data-focus-thread="${esc(t.id)}">3D</button>`
                  : `<a class="btn btn-sm" href="${focusLink}">Показать в 3D</a>`
                : ''
            }
            <button class="btn btn-sm quiet" data-resolve-thread="${esc(t.id)}" data-resolved="${t.status === 'resolved' ? '0' : '1'}">
              ${t.status === 'resolved' ? 'Открыть снова' : 'Снять'}
            </button>
          </div>
        </div>
        <div style="font-weight:700;font-size:13.5px;">${esc(t.title)}</div>
        ${
          t.anchor.entityIds.length > 0
            ? `<div class="mono" style="font-size:11px;color:var(--text-faint);margin-top:2px;">
                 ${t.anchor.entityIds.map(esc).join(', ')}
                 ${t.anchor.point ? ` @ [${t.anchor.point.map((n) => n.toFixed(2)).join(', ')}]` : ''}
               </div>`
            : ''
        }
        ${t.comments
          .map(
            (c) => `
          <div class="comment-item"><strong>${esc(c.author)}</strong> · ${esc(c.body)}</div>
        `,
          )
          .join('')}
        ${
          runIsCurrent && t.status === 'open' && t.suggestedIntent && detail.mr.status === 'open'
            ? `<div style="margin-top:8px;">
                 <button class="btn btn-sm btn-amber" data-fix-thread="${esc(t.id)}">
                   ${esc(t.suggestedFixLabel || 'Применить исправление')}
                 </button>
               </div>`
            : ''
        }
        <details class="reply">
          <summary>Ответить</summary>
          <div class="actions-row">
            <input class="input" data-reply-input="${esc(t.id)}" aria-label="Ответ" placeholder="Написать ответ" />
            <button class="btn btn-sm" data-reply-btn="${esc(t.id)}">Отправить</button>
          </div>
        </details>
      </div>
    `;
  };

  const wireThreadActions = (container: HTMLElement, onLocalRefresh: () => void) => {
    container.querySelectorAll<HTMLButtonElement>('[data-resolve-thread]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const tid = btn.dataset.resolveThread ?? '';
        const resolved = btn.dataset.resolved === '1';
        try {
          await api.resolveThread(slug, mrNumber, tid, resolved);
          await renderInner(currentTab);
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    container.querySelectorAll<HTMLButtonElement>('[data-fix-thread]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const tid = btn.dataset.fixThread ?? '';
        try {
          invalidatePlanCache(slug, mrNumber);
          await api.applyThreadFix(slug, mrNumber, tid);
          ctx.toast('Исправление применено.');
          await renderInner(currentTab);
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    container.querySelectorAll<HTMLButtonElement>('[data-reply-btn]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const tid = btn.dataset.replyBtn ?? '';
        const inp = container.querySelector<HTMLInputElement>(`[data-reply-input="${CSS.escape(tid)}"]`);
        const text = (inp?.value ?? '').trim();
        if (!text) return;
        try {
          const updated = await api.addComment(slug, mrNumber, tid, { body: text, author: 'reviewer' });
          const idx = detail.threads.findIndex((t) => t.id === updated.id);
          if (idx >= 0) detail.threads[idx] = updated;
          onLocalRefresh();
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });
  };

  if (currentTab === 'metrics') {
    const funcRows = Object.entries(tep.areaByFunction ?? {});
    const indicators: [string, MetricDelta, string, number][] = [
      ['Поэтажная (GFA)', tep.grossFloorAreaM2, 'м²', 1],
      ['Жилое использование', tep.residentialAreaM2, 'м²', 1],
      ['Общие помещения', tep.commonAreaM2, 'м²', 1],
      ['Коэффициент K1', tep.efficiencyK1, '', 3],
      ['Помещения', tep.roomCount, '', 0],
      ['Инженерные сети', tep.mepTotalLengthM, 'м', 1],
    ];
    const coverage = tep.areaCoverage;
    bodyEl.innerHTML = `<section class="mr-metrics">
          <h2>Показатели модели</h2>
          <p class="meta">${esc(detail.evaluationMode === 'conflictFallback' ? 'Общий предок' : detail.mr.targetBranch)} → ${esc(draft ? 'Черновик ' + detail.mr.sourceBranch : modeNames[detail.evaluationMode])}</p>
          <table class="table balance">
            <thead><tr><th>Показатель</th><th>Было</th><th>Стало</th><th>Изменение</th></tr></thead>
            <tbody>${indicators.map(([label, m, unit, digits]) => `<tr>
              <td>${label}</td><td>${m.base.toFixed(digits)} ${unit}</td><td>${m.head.toFixed(digits)} ${unit}</td>
              <td title="Было ${m.base.toFixed(digits)} ${unit}">${fmtDelta(m.delta,digits)}</td>
            </tr>`).join('')}</tbody>
          </table>
          ${funcRows.length ? `<details class="report-details">
            <summary>Площади по назначению, м²</summary>
            <table class="table balance">
              <thead><tr><th>Помещения</th><th>Было</th><th>Стало</th><th>Δ</th></tr></thead>
              <tbody>${funcRows.map(([fn,m])=>`<tr>
                <td title="${esc(fn)}">${esc(FUNCTION_LABELS[fn] ?? fn)}</td>
                <td>${m.base.toFixed(2)}</td><td>${m.head.toFixed(2)}</td><td>${fmtDelta(m.delta,2)}</td>
              </tr>`).join('')}</tbody>
            </table>
          </details>` : ''}
          ${coverage ? `<details class="report-details">
            <summary>Как распределена площадь</summary>
            <p>По явным зонам ${coverage.explicitM2.head.toFixed(1)} м², из них коммерческих ${coverage.commercialM2.head.toFixed(1)} м².
              Оценка по функции ${coverage.inferredM2.head.toFixed(1)} м².
              Без классификации ${coverage.unclassifiedM2.head.toFixed(1)} м².
              Конфликтующие зоны ${coverage.conflictingM2.head.toFixed(1)} м².</p>
            <p class="meta">Зона имеет приоритет над назначением комнаты. K1 отражает долю жилого использования в GFA. Для нормативных и продаваемых площадей нужна методика проекта.</p>
          </details>` : ''}
          ${roomReview(detail.roomChanges,slug,mrNumber)}
          <details class="report-details"><summary>Количество элементов по типам</summary>
          <table class="table balance"><thead><tr><th>Тип</th><th>Было</th><th>Стало</th><th>Δ</th></tr></thead>
          <tbody>${Object.entries(tep.entityCountsByType).map(([name,v]) =>
            `<tr><td>${esc(name)}</td><td>${v.base}</td><td>${v.head}</td><td>${fmtDelta(v.delta,0)}</td></tr>`).join('')}</tbody></table></details>
          <details class="report-details" id="mr-drafting-preview">
            <summary>Чертёжный вид этажа</summary>
            <div id="mr-drafting-body" class="floor-preview">Нажмите для загрузки чертежа…</div>
          </details>
        </section>`;
    const draftingDetails = bodyEl.querySelector<HTMLDetailsElement>('#mr-drafting-preview');
    let draftingLoaded = false;
    draftingDetails?.addEventListener('toggle', async () => {
      if (!draftingDetails.open || draftingLoaded) return;
      draftingLoaded = true;
      const box = bodyEl.querySelector<HTMLElement>('#mr-drafting-body')!;
      try {
        const res = (await api.design(
          slug,
          { action: 'levels' },
          {
            mr: mrNumber,
            expectedBaseCommit: detail.mr.baseCommit,
            expectedHeadCommit: detail.mr.headCommit,
            expectedMode: detail.evaluationMode,
            expectedDraftRevision: detail.draftRevision,
          },
        )) as { head: Array<{ id: string; name: string; z: number }> };
        if (!box.isConnected) return;
        const levels = res?.head ?? [];
        if (!levels.length) {
          box.textContent = 'Этажи не найдены.';
          return;
        }
        const sel = document.createElement('select');
        sel.className = 'select';
        for (const l of levels) sel.add(new Option(`${l.name} (${l.z.toFixed(2)} м)`, l.id));
        const imgWrap = document.createElement('div');
        imgWrap.style.marginTop = '8px';
        const params = new URLSearchParams({ style: 'drafting', expectedBaseCommit: detail.mr.baseCommit,
          expectedHeadCommit: detail.mr.headCommit, expectedMode: detail.evaluationMode });
        if (draft) params.set('expectedDraftRevision', String(detail.draftRevision));
        const draw = () => {
          const url = `/factory/api/v1/repos/${encSlug}/mrs/${mrNumber}/storeys/${encodeURIComponent(sel.value)}/svg?${params}`;
          imgWrap.innerHTML = `<a href="${url}" target="_blank" rel="noreferrer"><img src="${url}" alt="Чертёж ${esc(sel.selectedOptions[0]?.text ?? '')}" style="width:100%;" /></a>`;
          imgWrap.querySelector('img')!.onerror = () => { imgWrap.textContent = 'План недоступен. Обновите сравнение.'; };
        };
        sel.onchange = draw;
        box.replaceChildren(sel, imgWrap);
        draw();
      } catch (err) {
        box.textContent = `Ошибка загрузки чертежа: ${String(err)}`;
      }
    });

    return;
  }
  if (currentTab === 'overview') {
    let threadFilter: 'all' | 'open' | 'blocker' | 'bots' | 'human' = 'human';
    const run = detail.latestGateRun;
    const description = detail.mr.description.trim();
    const counts = (accept: (t: ReviewThreadRecord) => boolean) => detail.threads.filter(accept).length;
    const blocker = (t: ReviewThreadRecord) => t.status === 'open' && t.severity === 'blocker';

    bodyEl.innerHTML = `
      <div class="work-split review">
        <section>
          ${description ? `<div class="mr-description">${esc(description)}</div>` : ''}
          <div class="section-title">
            <h2>Замечания</h2>
            <button id="new-note" class="btn btn-sm" aria-controls="note-form" aria-expanded="false">Добавить замечание</button>
          </div>
          <div id="note-form" hidden>
          <div style="display:grid;grid-template-columns:1fr auto;gap:8px;margin-bottom:8px;">
            <input class="input" id="ov-nt-title" placeholder="Тема замечания" />
            <select class="select" id="ov-nt-sev" style="width:140px;">
              <option value="info">К сведению</option>
              <option value="suggestion">Предложение</option>
              <option value="warning">Предупреждение</option>
              <option value="blocker">Блокирует</option>
            </select>
          </div>
          <textarea class="textarea" id="ov-nt-body" placeholder="Опишите замечание (для привязки к модели откройте вкладку «3D-ревью»)" style="min-height:58px;margin-bottom:8px;"></textarea>
          <div class="actions-row" style="justify-content:flex-end;">
            <button class="btn btn-sm btn-primary" id="ov-nt-submit">Добавить замечание</button>
          </div>
        </div>
          <div class="actions-row filters">
            <button class="filter-chip" data-tf="all">Все (${detail.threads.length})</button>
            <button class="filter-chip" data-tf="open">Открытые (${counts(t=>t.status==='open')})</button>
            <button class="filter-chip" data-tf="blocker">Критичные (${counts(blocker)})</button>
            <button class="filter-chip" data-tf="bots">Автопроверки (${counts(t=>t.source!=='human')})</button>
            <button class="filter-chip active" data-tf="human">Рецензенты (${counts(t=>t.source==='human')})</button>
          </div>
          <div id="ov-threads-list"></div>
        </section>

        <aside class="properties">
          <div class="section-title"><h2>Проверки</h2><a href="${mrHrefBase}/pipelines">История</a></div>
          ${run && !runIsCurrent ? '<p class="meta">Результаты относятся к предыдущей версии.</p>' : ''}
          ${run ? gates.map(g=>`<a class="stage-link" title="${esc(g.summary)}"
            href="${mrHrefBase}/pipelines?run=${encodeURIComponent(run.id)}&amp;stage=${encodeURIComponent(g.id)}">
            ${esc(shortGateName(g.id,g.name))} ${gateStatusBadge(g.status)}</a>`).join(''):'<p class="meta">Нет запусков</p>'}
        </aside>
      </div>
    `;
    const addNote = bodyEl.querySelector<HTMLButtonElement>('#new-note')!;
    const form = bodyEl.querySelector<HTMLElement>('#note-form')!;
    addNote.onclick = () => {
      form.hidden = !form.hidden;
      addNote.setAttribute('aria-expanded', String(!form.hidden));
      addNote.textContent = form.hidden ? 'Добавить замечание' : 'Свернуть';
      if (!form.hidden) form.querySelector('input')?.focus();
    };

    const drawOverviewThreads = () => {
      const listEl = bodyEl.querySelector<HTMLElement>('#ov-threads-list')!;
      const filtered = detail.threads.filter((t) => {
        if (threadFilter === 'open') return t.status === 'open';
        if (threadFilter === 'blocker') return blocker(t);
        if (threadFilter === 'bots') return t.source !== 'human';
        if (threadFilter === 'human') return t.source === 'human';
        return true;
      });
      if (filtered.length === 0) {
        listEl.innerHTML = `<div style="color:var(--text-muted);font-size:13px;">Замечаний по выбранному фильтру нет.</div>`;
        return;
      }
      filtered.sort((a,b) => Number(blocker(b))-Number(blocker(a)) || Number(a.status==='resolved')-Number(b.status==='resolved'));
      listEl.innerHTML = filtered.map((t) => renderThreadCardHtml(t, false)).join('');
      wireThreadActions(listEl, drawOverviewThreads);
    };

    bodyEl.querySelectorAll<HTMLButtonElement>('[data-tf]').forEach((btn) => {
      btn.addEventListener('click', () => {
        threadFilter = btn.dataset.tf as typeof threadFilter;
        bodyEl.querySelectorAll<HTMLButtonElement>('[data-tf]').forEach((b) => {
          b.classList.toggle('active', b.dataset.tf === threadFilter);
        });
        drawOverviewThreads();
      });
    });

    bodyEl.querySelector('#ov-nt-submit')?.addEventListener('click', async () => {
      const title = (bodyEl.querySelector<HTMLInputElement>('#ov-nt-title')?.value ?? '').trim();
      const text = (bodyEl.querySelector<HTMLTextAreaElement>('#ov-nt-body')?.value ?? '').trim();
      const sev = (bodyEl.querySelector<HTMLSelectElement>('#ov-nt-sev')?.value ?? 'info') as ReviewSeverity;
      if (!title || !text) {
        ctx.toast('Заполните тему и текст замечания', true);
        return;
      }
      try {
        await api.createThread(slug, mrNumber, {
          title,
          body: text,
          author: 'reviewer',
          severity: sev,
          anchor: { entityIds: [] },
        });
        ctx.toast('Замечание добавлено');
        await renderInner('overview');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    drawOverviewThreads();
    return;
  }

  // ================= TAB 2: PIPELINES =================
  if (currentTab === 'pipelines') {
    bodyEl.innerHTML = `<div class="card">Загрузка истории пайплайнов MR !${mrNumber}…</div>`;
    let runs: GateRunRecord[] = [];
    try {
      runs = await api.listMrPipelines(slug, mrNumber, 20);
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">Ошибка загрузки пайплайнов: ${esc(String(err))}</div>`;
      return;
    }
    if (disposed) return;

    const note = repoDetail.automaticChecks ? '' : '<p class="meta">Проверки запускаются вручную по коммитам. Результаты не блокируют слияние.</p>';
    if (runs.length === 0) {
      bodyEl.innerHTML = note + `<p>Проверок пока нет.</p>`;
      return;
    }

    const previous = dirty || runs[0].headCommit !== detail.mr.headCommit || runs[0].baseCommit !== detail.mr.baseCommit;
    const warning = previous ? '<p class="blocked">Последняя проверка относится к другой версии модели.</p>' : '';
    bodyEl.innerHTML = note + warning + `<div id="mr-pipelines-wrap" style="display:flex;flex-direction:column;gap:12px;"></div>`;
    const wrap = bodyEl.querySelector<HTMLElement>('#mr-pipelines-wrap')!;

    const selectedRun = query?.get('run');
    if (selectedRun && !runs.some(r=>r.id===selectedRun)) {
      wrap.innerHTML = '<p class="meta">Запрошенного запуска нет среди последних проверок MR.</p>';
    }
    runs.forEach((run, idx) => {
      const card = createPipelineCard({
        automaticChecks: repoDetail.automaticChecks,
        slug,
        run,
        runNumberLabel: `Запуск #${runs.length - idx}${idx === 0 ? ' (последний)' : ''}`,
        mrNumber,
        mrTitle: detail.mr.title,
        mrStatus: detail.mr.status,
        sourceBranch: detail.mr.sourceBranch,
        targetBranch: detail.mr.targetBranch,
        defaultExpanded: selectedRun ? selectedRun === run.id : idx === 0,
        initialGateId: selectedRun === run.id ? query?.get('stage') ?? undefined : undefined,
        canRerun: false,
        onRerun: async () => {
          invalidatePlanCache(slug, mrNumber);
          await api.checkMr(slug, mrNumber);
          ctx.toast('Новый прогон пайплайна завершён');
          if (selectedRun) ctx.navigate(mrHrefBase+'/pipelines');
          else await renderInner('pipelines');
        },
        onWaive: detail.mr.status === 'open'
          ? async (ruleCode, entityId) => {
              const reason = window.prompt(
                `Обоснование исключения для ${ruleCode}${entityId ? ` (${entityId})` : ''}:`,
                'Согласовано ГИП',
              );
              if (!reason || !reason.trim()) return;
              try {
                await api.addWaiver(slug, {
                  ruleCode,
                  entityId,
                  reason: reason.trim(),
                  approvedBy: 'gip-ui',
                });
                invalidatePlanCache(slug, mrNumber);
                ctx.toast(`Исключение по правилу ${ruleCode} добавлено`);
                await renderInner('pipelines');
              } catch (err) {
                ctx.toast(String(err), true);
              }
            }
          : undefined,
      });
      wrap.appendChild(card);
      if (selectedRun===run.id) card.scrollIntoView({block: 'nearest'});
    });

    return;
  }

  // ================= TAB 3: SEMANTIC DIFF (NON-3D) =================
  if (currentTab === 'diff') {
    let diffFilter: 'all' | 'added' | 'modified' | 'deleted' = 'all';
    let diffSearch = '';
    const { added, modified, deleted } = detail.diff;

    bodyEl.innerHTML = `
      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip active" data-df="all">
            Все (${added.length + modified.length + deleted.length})
          </button>
          <button class="filter-chip" data-df="added">+ Добавлено (${added.length})</button>
          <button class="filter-chip" data-df="modified">~ Изменено (${modified.length})</button>
          <button class="filter-chip" data-df="deleted">- Удалено (${deleted.length})</button>
        </div>
        <input class="input" id="diff-search" placeholder="Поиск по id, имени или типу…" style="max-width:300px;" />
      </div>
      <div id="mr-diff-list"></div>
    `;

    const drawDiff = () => {
      const listEl = bodyEl.querySelector<HTMLElement>('#mr-diff-list')!;
      const q = diffSearch.trim().toLowerCase();
      const matches = (id: string, name: string, entityType: string) =>
        !q ||
        id.toLowerCase().includes(q) ||
        name.toLowerCase().includes(q) ||
        entityType.toLowerCase().includes(q);

      const parts: string[] = [];

      if (diffFilter === 'all' || diffFilter === 'added') {
        for (const a of added.filter((x) => matches(x.id, x.name, x.entityType))) {
          parts.push(`
            <div class="diff-line">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-pass">+ Добавлено</span>
                  <b style="margin-left:6px;">${esc(a.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(a.id)} (${esc(a.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: a.id })}">Показать в 3D</a>
              </div>
            </div>
          `);
        }
      }

      if (diffFilter === 'all' || diffFilter === 'modified') {
        for (const m of modified.filter((x) => matches(x.id, x.name, x.entityType))) {
          parts.push(`
            <div class="diff-line">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-warn">~ Изменено</span>
                  <b style="margin-left:6px;">${esc(m.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(m.id)} (${esc(m.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: m.id })}">Показать в 3D</a>
              </div>
              <div style="display:flex;flex-direction:column;gap:4px;margin-top:8px;">
                ${m.fields
                  .map(
                    (f) => `
                  <div class="mono" style="font-size:11.5px;background:var(--surface-muted);padding:4px 8px;border-radius:6px;word-break:break-all;">
                    <b>${esc(f.path)}</b>: ${esc(JSON.stringify(f.before))} → ${esc(JSON.stringify(f.after))}
                  </div>
                `,
                  )
                  .join('')}
              </div>
            </div>
          `);
        }
      }

      if (diffFilter === 'all' || diffFilter === 'deleted') {
        for (const d of deleted.filter((x) => matches(x.id, x.name, x.entityType))) {
          parts.push(`
            <div class="diff-line">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-fail">- Удалено</span>
                  <b style="margin-left:6px;">${esc(d.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(d.id)} (${esc(d.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: d.id })}">Показать в 3D</a>
              </div>
            </div>
          `);
        }
      }

      listEl.innerHTML =
        parts.length > 0 ? parts.join('') : `<div class="card">Изменений по фильтру не найдено.</div>`;
    };

    bodyEl.querySelectorAll<HTMLButtonElement>('[data-df]').forEach((btn) => {
      btn.addEventListener('click', () => {
        diffFilter = btn.dataset.df as typeof diffFilter;
        bodyEl.querySelectorAll<HTMLButtonElement>('[data-df]').forEach((b) => {
          b.classList.toggle('active', b.dataset.df === diffFilter);
        });
        drawDiff();
      });
    });

    bodyEl.querySelector<HTMLInputElement>('#diff-search')?.addEventListener('input', (e) => {
      diffSearch = (e.target as HTMLInputElement).value;
      drawDiff();
    });

    drawDiff();
    return;
  }

  // ================= TAB 3B: OPENING TASKS =================
  if (currentTab === 'openings') {
    bodyEl.innerHTML = `<div class="card">Загрузка заданий на отверстия MR !${mrNumber}…</div>`;
    let tasks: OpeningTaskRecord[] = [];
    try {
      tasks = await api.listOpeningTasks(slug, mrNumber);
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">Ошибка загрузки заданий: ${esc(String(err))}</div>`;
      return;
    }
    if (disposed || !bodyEl.isConnected) return;

    const taskStatusBadge = (st: OpeningTaskStatus): string => {
      if (st === 'approved') return '<span class="badge badge-info">Согласовано</span>';
      if (st === 'obsolete') return '<span class="badge badge-muted">Устарело</span>';
      if (st === 'applied') return '<span class="badge badge-pass">Вырезано</span>';
      if (st === 'rejected') return '<span class="badge badge-fail">Отклонено</span>';
      return '<span class="badge badge-warn">На проверке</span>';
    };

    const approvedCount = tasks.filter((t) => t.status === 'approved').length;
    bodyEl.innerHTML = `
      <div class="actions-row" style="justify-content:space-between;margin-bottom:12px;gap:8px;flex-wrap:wrap;">
        <div class="meta">Задания на отверстия формируются по пересечениям сетей (ОВ/ВК) со стенами и перекрытиями. ${detail.sourceDirty.isDirty ? 'Сначала сохраните черновик ветки.' : ''}</div>
        <div class="actions-row" style="gap:8px;">
          ${detail.mr.status === 'open' ? '<button class="btn" id="ot-generate">Сформировать по коллизиям</button>' : ''}
          ${
            detail.mr.status === 'open'
              ? `<button class="btn btn-primary" id="ot-apply" ${approvedCount > 0 && !detail.sourceDirty.isDirty ? '' : 'disabled'}>Вырезать согласованные (${approvedCount})</button>`
              : ''
          }
        </div>
      </div>
      ${
        tasks.length === 0
          ? `<div class="card">Заданий на отверстия пока нет. Нажмите «Сформировать по коллизиям».</div>`
          : `<div class="table-wrap">
               <table class="table">
                 <thead>
                   <tr>
                     <th>Статус</th>
                     <th>Сеть × Конструкция</th>
                     <th>Размер (Ш×В)</th>
                     <th>Координаты [x, y, z]</th>
                     <th>3D / Решение</th>
                   </tr>
                 </thead>
                 <tbody>
                   ${tasks
                     .map(
                       (t) => `
                     <tr>
                       <td>${taskStatusBadge(t.status)}</td>
                       <td>
                         <div class="mono" style="font-size:12px;">${esc(t.mepEntityId)} × ${esc(t.hostEntityId)}</div>
                         <div class="meta">${esc(t.hostKind)}${t.appliedOpeningId ? ` · <span class="mono">${esc(t.appliedOpeningId)}</span>` : ''}</div>
                       </td>
                       <td class="mono">${t.widthM.toFixed(2)} × ${t.heightM.toFixed(2)} м</td>
                       <td class="mono">[${t.point.map((n) => n.toFixed(2)).join(', ')}]</td>
                       <td>
                         <div class="actions-row" style="gap:4px;">
                           <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                             point: t.point,
                             entityIds: [t.mepEntityId, t.hostEntityId],
                           })}">В 3D</a>
                           ${
                             detail.mr.status === 'open' && t.status !== 'applied' && t.status !== 'obsolete'
                               ? `<button class="btn btn-sm" data-ot-decide="${esc(t.id)}" data-ot-status="approved">Согласовать</button>
                                  <button class="btn btn-sm quiet" data-ot-decide="${esc(t.id)}" data-ot-status="rejected">Отклонить</button>`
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
             </div>`
      }
    `;

    bodyEl.querySelector('#ot-generate')?.addEventListener('click', async () => {
      try {
        const res = await api.generateOpeningTasks(slug, mrNumber, { marginM: 0.05 });
        ctx.toast(`Актуальных заданий: ${res.filter(t => t.status !== 'obsolete' && t.status !== 'applied').length}`);
        await renderInner('openings');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    bodyEl.querySelector('#ot-apply')?.addEventListener('click', async () => {
      try {
        invalidatePlanCache(slug, mrNumber);
        const res = await api.applyOpeningTasks(slug, mrNumber, { actor: 'konstr-ui', commit: true });
        ctx.toast(`Вырезано отверстий: ${res.appliedCount}`);
        await renderInner('openings');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    bodyEl.querySelectorAll<HTMLButtonElement>('[data-ot-decide]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const tid = btn.dataset.otDecide ?? '';
        const st = (btn.dataset.otStatus ?? 'approved') as OpeningTaskStatus;
        try {
          await api.decideOpeningTask(slug, mrNumber, tid, { status: st, decidedBy: 'konstr-ui' });
          await renderInner('openings');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    return;
  }

  // ================= TAB 4: CONFLICTS (NON-3D) =================
  if (currentTab === 'conflicts') {
    bodyEl.innerHTML = `
      <div class="card" style="background:var(--amber-bg);border-color:#fde68a;font-size:13px;margin-bottom:12px;">
        Обнаружены конфликты 3-way merge на уровне сущностей. Выберите разрешение для каждой сущности, затем нажмите «Merge в ${esc(detail.mr.targetBranch)}».
      </div>
      <div style="display:flex;flex-direction:column;gap:12px;">
        ${detail.mergeCheck.conflicts
          .map(
            (c) => `
          <div class="card" style="border-left:4px solid var(--red);">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;margin-bottom:8px;">
              <div>
                <b>${esc(c.name)}</b>
                <span class="badge badge-fail" style="margin-left:6px;">${esc(c.kind)}</span>
                <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(c.entityId)} (${esc(c.entityType)})</span>
              </div>
              <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: c.entityId })}">В 3D</a>
            </div>
            <div style="display:grid;grid-template-columns:1fr 1fr;gap:10px;margin-bottom:10px;">
              <div style="background:var(--surface-muted);padding:8px;border-radius:6px;font-size:11.5px;">
                <div style="font-weight:700;">Target (${esc(detail.mr.targetBranch)})</div>
                <pre class="mono" style="margin:6px 0 0;white-space:pre-wrap;max-height:180px;overflow:auto;">${esc(JSON.stringify(c.ours, null, 2))}</pre>
              </div>
              <div style="background:var(--surface-muted);padding:8px;border-radius:6px;font-size:11.5px;">
                <div style="font-weight:700;">Source (${esc(detail.mr.sourceBranch)})</div>
                <pre class="mono" style="margin:6px 0 0;white-space:pre-wrap;max-height:180px;overflow:auto;">${esc(JSON.stringify(c.theirs, null, 2))}</pre>
              </div>
            </div>
            <select class="select" style="max-width:340px;" data-conflict-choice="${esc(c.entityId)}">
              <option value="">-- Выбрать разрешение --</option>
              <option value="takeOurs" ${conflictChoices[c.entityId] === 'takeOurs' ? 'selected' : ''}>Взять Target (Ours)</option>
              <option value="takeTheirs" ${conflictChoices[c.entityId] === 'takeTheirs' ? 'selected' : ''}>Взять Source (Theirs)</option>
              <option value="delete" ${conflictChoices[c.entityId] === 'delete' ? 'selected' : ''}>Удалить сущность</option>
            </select>
          </div>
        `,
          )
          .join('')}
      </div>
    `;

    bodyEl.querySelectorAll<HTMLSelectElement>('[data-conflict-choice]').forEach((sel) => {
      sel.addEventListener('change', () => {
        const eid = sel.dataset.conflictChoice ?? '';
        const val = sel.value as ConflictChoice | '';
        if (val) {
          conflictChoices[eid] = val;
        } else {
          delete conflictChoices[eid];
        }
        updateMergeButtonState();
      });
    });

    return;
  }

  // ================= TAB 5: ARTIFACTS (NON-3D) =================
  if (currentTab === 'artifacts') {
    bodyEl.innerHTML = `<div class="card">Загрузка проверенного комплекта…</div>`;
    const run = detail.latestGateRun;
    let persistedArtifacts: BuildArtifactRecord[] = [];
    try {
      if (run) persistedArtifacts = await api.listRepoArtifacts(slug, { mrNumber, gateRunId: run.id, limit: 500 });
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">Ошибка загрузки артефактов — ${esc(String(err))}</div>`;
      return;
    }
    if (disposed || !bodyEl.isConnected) return;
    const manifest = persistedArtifacts.find(a => a.kind === 'manifest');
    const info = run?.gates.find(g => g.id === 'schema')?.details as { treeHash?: string; evaluationMode?: string } | undefined;
    const stale = run && (run.baseCommit !== detail.mr.baseCommit || run.headCommit !== detail.mr.headCommit);
    const mode = modeNames[info?.evaluationMode ?? ''] ?? 'Сохранённая сборка';

    bodyEl.innerHTML = `
      <div class="table-wrap" style="margin-bottom:14px;">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:10px;">
          <div>
            <h3 style="margin:0;font-size:15.5px;">${esc(mode)} · MR !${mrNumber}</h3>
            <p style="margin:3px 0 0;font-size:12.5px;color:var(--text-muted);">
              ${run ? `${gateStatusBadge(run.overallStatus)} · ${fmtDate(run.createdAtMs)} · ${esc(run.baseCommit.slice(0,8))} ← ${esc(run.headCommit.slice(0,8))}` : 'Проверка ещё не запускалась'}
              ${info?.treeHash ? ` · Дерево <code title="${esc(info.treeHash)}">${esc(info.treeHash.slice(0,12))}</code>` : ''}
              ${stale ? '<br><strong>Ветки изменились. Обновите проверку перед выдачей.</strong>' : ''}
              ${run?.overallStatus === 'fail' ? '<br><strong>Проверки не пройдены. Комплект предназначен для разбора замечаний.</strong>' : ''}
            </p>
          </div>
          <div class="actions-row" style="gap:6px;">
            <a class="btn btn-sm" href="#/repos/${encSlug}/artifacts">Весь реестр объекта →</a>
            <button class="btn btn-sm" id="mr-build-artifacts">Проверить и пересобрать</button>
            ${packageButton(manifest)}
          </div>
        </div>
        ${
          persistedArtifacts.length === 0
            ? `<div style="color:var(--text-muted);font-size:13px;">Артефакты этого прогона ещё не сохранены. Обновите страницу или повторите проверку.</div>`
            : `<table class="table">
                 <thead>
                   <tr>
                     <th>Тип</th>
                     <th>Файл</th>
                     <th>Размер</th>
                     <th>SHA-256</th>
                     <th>Дата</th>
                     <th>Скачать</th>
                   </tr>
                 </thead>
                 <tbody>
                   ${persistedArtifacts
                     .map(
                       (a) => `
                     <tr>
                       <td>${artifactKindBadge(a.kind)}</td>
                       <td>
                         <div style="font-weight:600;">${esc(a.label)}</div>
                         <div class="mono" style="font-size:11px;color:var(--text-faint);">${esc(a.filename)}</div>
                       </td>
                       <td class="mono">${fmtBytes(a.sizeBytes)}</td>
                       <td class="mono" title="${esc(a.sha256)}">${esc(a.sha256.slice(0, 12))}…</td>
                       <td style="font-size:12px;color:var(--text-muted);">${fmtDate(a.createdAtMs)}</td>
                       <td>
                         <a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" download="${esc(a.filename)}">Скачать</a>
                       </td>
                     </tr>
                   `,
                     )
                     .join('')}
                 </tbody>
               </table>`
        }
      </div>

      <a class="btn btn-sm" href="${mrHrefBase}/pipelines">Все прогоны и их артефакты →</a>
    `;
    bindPackages(bodyEl, slug, persistedArtifacts, msg => ctx.toast(msg, true));
    bodyEl.querySelector('#mr-build-artifacts')?.addEventListener('click', async () => {
      try {
        await api.checkMr(slug, mrNumber);
        ctx.toast('Проверка завершена, комплект обновлён');
        await renderInner('artifacts');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    return;
  }

  // ================= TAB 6: LAZY 3D REVIEW =================
  if (empty && !target && !hasConflicts) {
    bodyEl.innerHTML = `<section class="review-empty"><h2>Изменений нет</h2>
      <p>${detail.mr.baseCommit === detail.mr.headCommit ? 'Обе ветки указывают на один коммит.' : 'Сравниваемые модели совпадают.'}</p>
      ${detail.sourceWorkspaceDocId ? '<p>Внесите правки в Studio и нажмите «Обновить».</p>' : ''}</section>`;
    return;
  }
  bodyEl.innerHTML = `<div class="card">Загружаем геометрию обеих версий…</div>`;

  const cacheKey = planCacheKey(detail, slug, mrNumber);
  let plans = draft ? undefined : renderPlanCache.get(cacheKey);
  if (!plans) {
    try {
      const [basePlan, headPlan] = await Promise.all([
        api.getMrRenderPlan(slug, mrNumber, 'base', detail, {
          scope: 'changes',
          v: 2,
          quality: 'review',
        }),
        api.getMrRenderPlan(slug, mrNumber, 'head', detail, {
          scope: 'changes',
          v: 2,
          quality: 'review',
        }),
      ]);
      plans = { basePlan, headPlan };
      if (disposed || !bodyEl.isConnected) return;
      renderPlanCache.clear();
      if (!draft) renderPlanCache.set(cacheKey, plans);
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">Ошибка загрузки 3D RenderPlan: ${esc(String(err))}</div>`;
      return;
    }
  }
  if (disposed) return;

  bodyEl.innerHTML = `
    <div class="mr-workspace">
      <div class="viewport-panel">
        <div class="viewport-toolbar">
          <div class="actions-row" style="gap:4px;">
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'diff' ? 'btn-primary' : ''}" data-vmode="diff">Изменения</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'head' ? 'btn-primary' : ''}" data-vmode="head">Стало</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'base' ? 'btn-primary' : ''}" data-vmode="base">Было</button>
          </div>
          <div class="actions-row" style="gap:10px;font-size:12px;">
            <button class="btn btn-sm" id="btn-changes">К изменениям</button>
            <button class="btn btn-sm" id="btn-fit">Весь объект</button>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-ghost" ${showGhost ? 'checked' : ''} /> Призрак «было»
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-context" ${showContext ? 'checked' : ''} /> Контекст
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-pins" ${showPins ? 'checked' : ''} /> Метки
            </label>
          </div>
          <details class="view-tools"><summary class="btn btn-sm">Фильтры и разрез</summary>
          <div class="actions-row" style="gap:6px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="arch" checked /> АР</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="struct" checked /> КР</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="mep" checked /> ИОС</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="spaces" checked /> Пом.</label>
          </div>
          <div class="actions-row" style="gap:6px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:4px;">
              <input type="checkbox" id="chk-clip" /> Разрез
            </label>
            <select class="select" id="clip-axis" aria-label="Ось разреза" style="width:auto;min-width:48px;padding:2px 6px;">
              <option value="z" selected>Z</option>
              <option value="x">X</option>
              <option value="y">Y</option>
            </select>
            <input type="range" id="clip-slider" min="0" max="15" step="0.1" value="8" style="width:90px;" disabled />
            <span id="clip-val" class="mono" style="min-width:40px;">выкл</span>
          </div></details><div class="actions-row">
            <button class="btn btn-sm" id="btn-measure">Линейка</button>
            <button class="btn btn-sm ${placePinActive ? 'btn-primary' : ''}" id="btn-place-pin">
              ${placePinActive ? 'Укажите точку…' : 'Поставить метку'}
            </button>
          </div>
        </div>
        <div class="meta" id="vp-empty" hidden>У этих изменений нет отдельной 3D-геометрии. Показана вся модель.</div>
        <div class="viewport-stage" id="vp-stage">
          <div class="pin-layer" id="vp-pins"></div>
        </div>
        <div class="viewport-legend">
            <span data-assets role="status" style="max-width:230px;color:#92400e"></span>
            <span><i class="legend-dot" style="background:#16a34a;"></i>Добавлено (${detail.diff.summary.added})</span>
            <span><i class="legend-dot" style="background:#f59e0b;"></i>Изменено (${detail.diff.summary.modified})</span>
            <span><i class="legend-dot" style="background:#6366f1;"></i>Было (призрак)</span>
            <span><i class="legend-dot" style="background:#ef4444;"></i>Удалено (${detail.diff.summary.deleted})</span>
            <span id="vp-inspect" class="mono" style="margin-left:auto;color:var(--text-muted);"></span>
        </div>
      </div>

      <div class="sidebar-panel">
        <div class="tabs" style="margin:0;padding:0 12px;background:var(--surface-muted);">
          <button class="tab-btn" data-stab="diff">Изменения</button>
          <button class="tab-btn" data-stab="threads">Замечания (${detail.threads.length})</button>
          ${
            hasConflicts
              ? `<button class="tab-btn" data-stab="conflicts" style="color:var(--red);">
                   Конфликты (${detail.mergeCheck.conflicts.length})
                 </button>`
              : ''
          }
        </div>
        <div class="sidebar-body" id="sidebar-body"></div>
      </div>
    </div>
  `;

  const stage = bodyEl.querySelector<HTMLElement>('#vp-stage')!;
  const pinLayer = bodyEl.querySelector<HTMLElement>('#vp-pins')!;
  const { DiffViewport } = await import('../viewer/diffViewport');
  if (disposed || !stage.isConnected) return;
  let vp: DiffViewport;
  try {
    vp = new DiffViewport(stage, pinLayer, bodyEl.querySelector<HTMLElement>('[data-assets]')!);
    viewport = vp;
    const contextCommit =
      detail.evaluationMode === 'conflictFallback'
        ? detail.mergeCheck.lcaCommit
        : detail.mr.baseCommit;
    const contextLoader = (signal: AbortSignal) =>
      contextCommit
        ? api.getCommitRenderPlanBinary(slug, contextCommit, {
            spaces: true,
            grid: true,
            openings: true,
            v: 2,
            quality: 'review',
            signal,
          })
        : api.getMrRenderPlan(slug, mrNumber, 'base', detail, {
            scope: 'context',
            spaces: true,
            grid: true,
            openings: true,
            v: 2,
            quality: 'review',
            signal,
          });
    vp.loadDiff(plans.basePlan, plans.headPlan, detail.diff, { contextLoader });
  } catch (error) {
    disposeViewport();
    bodyEl.innerHTML = `<p>Не удалось открыть 3D. ${esc(String(error))}</p><a href="${mrHrefBase}/diff">Открыть список изменений</a>`;
    return;
  }
  if (!vp.hasChanges()) {
    showContext = true;
    bodyEl.querySelector<HTMLInputElement>('#chk-context')!.checked = true;
    bodyEl.querySelector<HTMLElement>('#vp-empty')!.hidden = false;
  }
  vp.setViewMode(viewMode);
  vp.setToggles({ showGhost, showContext, showPins });

  const clipAxisEl = bodyEl.querySelector<HTMLSelectElement>('#clip-axis')!;
  const clipSlider = bodyEl.querySelector<HTMLInputElement>('#clip-slider')!;
  const clipChk = bodyEl.querySelector<HTMLInputElement>('#chk-clip')!;
  const clipVal = bodyEl.querySelector<HTMLElement>('#clip-val')!;
  const inspectEl = bodyEl.querySelector<HTMLElement>('#vp-inspect')!;
  const syncClipRange = (preserveValue = false) => {
    const axis = clipAxisEl.value as ClipAxis;
    const b = vp.getAxisBounds(axis);
    clipSlider.min = String(Math.floor(b.min));
    clipSlider.max = String(Math.ceil(b.max + 0.5));
    if (!preserveValue) {
      clipSlider.value = String(Math.round((b.max - 0.5) * 10) / 10);
    }
  };
  syncClipRange();
  vp.setOnWorldBoundsChange(() => {
    syncClipRange(clipChk.checked);
  });

  const applyClip = () => {
    clipSlider.disabled = !clipChk.checked;
    if (clipChk.checked) {
      const axis = clipAxisEl.value as ClipAxis;
      const val = Number(clipSlider.value);
      vp.setClip(axis, val);
      clipVal.textContent = `${val.toFixed(1)} м`;
    } else {
      vp.setClip(clipAxisEl.value as ClipAxis, null);
      clipVal.textContent = 'выкл';
    }
  };
  clipChk.addEventListener('change', applyClip);
  clipSlider.addEventListener('input', applyClip);
  clipAxisEl.addEventListener('change', () => {
    syncClipRange();
    applyClip();
  });

  bodyEl.querySelectorAll<HTMLInputElement>('[data-disc]').forEach((chk) => {
    chk.addEventListener('change', () => {
      const key = chk.dataset.disc as DisciplineKey;
      vp.setDisciplineFilter({ [key]: chk.checked });
    });
  });

  vp.setOnSelectEntity((info) => {
    inspectEl.textContent = info
      ? `${info.name} (${info.entityType}) · ${info.entityId} @ [${info.point.join(', ')}]`
      : '';
  });

  const pins: ViewportPin[] = anchored.map((t, idx) => ({
      id: t.id,
      label: `№${idx + 1}`,
      title: t.title,
      severity: t.severity,
      status: t.status,
      point: t.anchor.point!,
      entityIds: t.anchor.entityIds,
    }));

  // Keep the draft DOM across pin changes, camera jumps and sidebar tabs.
  const composer = document.createElement('details');
  composer.className = 'report-details pin-note';
  composer.innerHTML = `
    <summary>Добавить замечание</summary>
    <div class="actions-row" id="nt-anchor" hidden>
      <span class="mono"></span>
      <button class="btn btn-sm" id="nt-clear-pin">Убрать метку</button>
    </div>
    <input class="input" id="nt-title" aria-label="Тема замечания" placeholder="Тема замечания" />
    <textarea class="textarea" id="nt-body" aria-label="Описание замечания" placeholder="Опишите замечание"></textarea>
    <div class="actions-row">
      <select class="select" aria-label="Важность" id="nt-sev">
        <option value="info">К сведению</option>
        <option value="suggestion">Предложение</option>
        <option value="warning">Предупреждение</option>
        <option value="blocker">Блокирует</option>
      </select>
      <button class="btn btn-sm btn-primary" id="nt-submit">Добавить</button>
    </div>`;

  const anchorInfo = composer.querySelector<HTMLElement>('#nt-anchor')!;
  composer.querySelector('#nt-clear-pin')!.addEventListener('click', () => {
    pendingAnchor = null;
    anchorInfo.hidden = true;
  });
  const submitNote = composer.querySelector<HTMLButtonElement>('#nt-submit')!;
  submitNote.addEventListener('click', async () => {
    const title = composer.querySelector<HTMLInputElement>('#nt-title')!.value.trim();
    const text = composer.querySelector<HTMLTextAreaElement>('#nt-body')!.value.trim();
    const severity = composer.querySelector<HTMLSelectElement>('#nt-sev')!.value as ReviewSeverity;
    if (!title || !text) {
      ctx.toast('Заполните тему и описание замечания', true);
      return;
    }
    submitNote.disabled = true;
    try {
      await api.createThread(slug, mrNumber, {
        title, body: text, author: 'reviewer', severity,
        anchor: pendingAnchor ?? { entityIds: [] },
      });
      ctx.toast('Замечание добавлено');
      await renderInner('3d');
    } catch (err) {
      ctx.toast(String(err), true);
    } finally {
      submitNote.disabled = false;
    }
  });

  const renderSidebar = () => {
    bodyEl.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((btn) => {
      const current = btn.dataset.stab === sidebar3dTab;
      btn.classList.toggle('active', current);
      btn.setAttribute('aria-pressed', String(current));
    });
    const sbody = bodyEl.querySelector<HTMLElement>('#sidebar-body')!;
    if (sidebar3dTab === 'threads') {
      sbody.innerHTML = `<div id="s3d-threads-list">
        ${detail.threads.map((t) => renderThreadCardHtml(t, true)).join('')}
      </div>`;
      sbody.prepend(composer);

      sbody.querySelectorAll<HTMLButtonElement>('[data-focus-thread]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const t = detail.threads.find((th) => th.id === btn.dataset.focusThread);
          if (!t) return;
          selectedThreadId = t.id;
          vp.setActivePin(t.id);
          vp.flyTo(t.anchor.point, null, t.anchor.entityIds);
          renderSidebar();
        });
      });

      wireThreadActions(sbody, renderSidebar);
      return;
    }

    if (sidebar3dTab === 'diff') {
      const { added, modified, deleted } = detail.diff;
      const items = [
        ...modified.map(item => ({ item, kind: 'modified', symbol: '~' })),
        ...added.map(item => ({ item, kind: 'added', symbol: '+' })),
        ...deleted.map(item => ({ item, kind: 'deleted', symbol: '−' })),
      ].sort((a,b) => Number(vp.hasGeometry(b.item.id)) - Number(vp.hasGeometry(a.item.id)));
      const types = new Map<string, number>();
      for (const { item } of items) types.set(item.entityType, (types.get(item.entityType) ?? 0) + 1);
      const typeNames: Record<string,string> = { MepNode:'Узлы', MepSegment:'Участки сети', Space:'Помещения',
        Wall:'Стены', Slab:'Перекрытия', Opening:'Проёмы', MepSystem:'Системы', FamilyInstance:'Оборудование' };
      sbody.innerHTML = `<select class="select" aria-label="Тип изменения в списке" style="margin-bottom:6px">
        <option value="">Все типы</option>${[...types].map(([type,n]) =>
          `<option value="${esc(type)}">${esc(typeNames[type] ?? type)} · ${n}</option>`).join('')}</select>
        <input class="input" type="search" aria-label="Поиск изменений" placeholder="Название, тип или ID" />
        <div class="change-summary meta"></div><div class="change-rows"></div>
        <a class="view-link" href="${mrHrefBase}/diff">Все изменения по полям →</a>`;
      const search = sbody.querySelector('input')!;
      const filter = sbody.querySelector('select')!;
      const list = sbody.querySelector<HTMLElement>('.change-rows')!;
      const summary = sbody.querySelector<HTMLElement>('.change-summary')!;
      const draw = (limit = 80) => {
        const q = search.value.toLowerCase().trim();
        const matches = items.filter(({item}) => (!filter.value || item.entityType === filter.value) &&
          (!q || [item.name, item.entityType, item.id].some(value => value.toLowerCase().includes(q))));
        summary.textContent = matches.length ? `Показано ${Math.min(limit, matches.length)} из ${matches.length}` : 'Совпадений нет';
        list.innerHTML = matches.slice(0,limit).map(({item,kind,symbol}) => {
          const visible = vp.hasGeometry(item.id);
          return `<button class="change-row ${kind}" data-fly-entity="${esc(item.id)}" ${visible ? '' : 'disabled'}>
            <b>${symbol}</b><span>${esc(item.name || item.id)}<small>${esc(item.entityType)} · ${esc(item.id)}${visible ? '' : ' · без геометрии'}</small></span></button>`;
        }).join('') + (matches.length > limit ? '<button class="btn btn-sm" data-next>Ещё изменения</button>' : '');
        list.querySelector('[data-next]')?.addEventListener('click', () => draw(limit + 80));
      };
      search.oninput = filter.onchange = () => draw();
      list.onclick = event => {
        const button = (event.target as Element).closest<HTMLButtonElement>('[data-fly-entity]');
        if (!button) return;
        const id = button.dataset.flyEntity!;
        list.querySelector('.selected')?.classList.remove('selected');
        button.classList.add('selected');
        bodyEl.querySelector<HTMLButtonElement>('[data-vmode="diff"]')?.click();
        vp.flyTo(null, null, [id]);
      };
      draw();
      return;
    }

    sbody.innerHTML = `
      <div class="card" style="background:var(--amber-bg);border-color:#fde68a;font-size:12.5px;">
        Выберите разрешение для каждого конфликта и выполните merge.
      </div>
      ${detail.mergeCheck.conflicts
        .map(
          (c) => `
        <div class="thread-card" style="border-left:3px solid var(--red);">
          <div style="display:flex;justify-content:space-between;align-items:center;">
            <b>${esc(c.name)}</b>
            <span class="badge badge-fail">${esc(c.kind)}</span>
          </div>
          <div class="mono" style="font-size:11px;color:var(--text-faint);margin-bottom:6px;">${esc(c.entityId)} (${esc(c.entityType)})</div>
          <select class="select" data-conflict-choice="${esc(c.entityId)}">
            <option value="">-- Выбрать разрешение --</option>
            <option value="takeOurs" ${conflictChoices[c.entityId] === 'takeOurs' ? 'selected' : ''}>Взять Target (Ours)</option>
            <option value="takeTheirs" ${conflictChoices[c.entityId] === 'takeTheirs' ? 'selected' : ''}>Взять Source (Theirs)</option>
            <option value="delete" ${conflictChoices[c.entityId] === 'delete' ? 'selected' : ''}>Удалить сущность</option>
          </select>
        </div>
      `,
        )
        .join('')}
    `;
    sbody.querySelectorAll<HTMLSelectElement>('[data-conflict-choice]').forEach((sel) => {
      sel.addEventListener('change', () => {
        const eid = sel.dataset.conflictChoice ?? '';
        const val = sel.value as ConflictChoice | '';
        if (val) {
          conflictChoices[eid] = val;
        } else {
          delete conflictChoices[eid];
        }
        updateMergeButtonState();
      });
    });
  };

  vp.setPins(pins, (pin) => {
    selectedThreadId = pin.id;
    sidebar3dTab = 'threads';
    vp.flyTo(pin.point, null, pin.entityIds);
    renderSidebar();
    const card = bodyEl.querySelector<HTMLElement>(`[data-thread-id="${CSS.escape(pin.id)}"]`);
    card?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  });

  bodyEl.querySelectorAll<HTMLButtonElement>('[data-vmode]').forEach((btn) => {
    btn.addEventListener('click', () => {
      viewMode = btn.dataset.vmode as DiffViewMode;
      vp.setViewMode(viewMode);
      bodyEl.querySelectorAll<HTMLButtonElement>('[data-vmode]').forEach((b) => {
        b.classList.toggle('btn-primary', b.dataset.vmode === viewMode);
      });
    });
  });

  bodyEl.querySelector<HTMLInputElement>('#chk-ghost')?.addEventListener('change', (e) => {
    showGhost = (e.target as HTMLInputElement).checked;
    vp.setToggles({ showGhost });
  });
  bodyEl.querySelector<HTMLInputElement>('#chk-context')?.addEventListener('change', (e) => {
    showContext = (e.target as HTMLInputElement).checked;
    vp.setToggles({ showContext });
  });
  bodyEl.querySelector<HTMLInputElement>('#chk-pins')?.addEventListener('change', (e) => {
    showPins = (e.target as HTMLInputElement).checked;
    vp.setToggles({ showPins });
  });
  bodyEl.querySelector('#btn-changes')?.addEventListener('click', () => {
    bodyEl.querySelector<HTMLButtonElement>('[data-vmode="diff"]')?.click();
    vp.fitChanges();
  });
  bodyEl.querySelector('#btn-fit')?.addEventListener('click', () => {
    if (viewMode === 'diff') {
      showContext = true;
      bodyEl.querySelector<HTMLInputElement>('#chk-context')!.checked = true;
      vp.setToggles({ showContext });
    }
    vp.fitAll();
  });

  const measureBtn = bodyEl.querySelector<HTMLButtonElement>('#btn-measure')!;
  let measureActive = false;
  const placeBtn = bodyEl.querySelector<HTMLButtonElement>('#btn-place-pin')!;
  measureBtn.addEventListener('click', () => {
    measureActive = !measureActive;
    if (measureActive) {
      placePinActive = false;
      placeBtn.classList.remove('btn-primary');
      placeBtn.textContent = 'Поставить метку';
      vp.setPlacePinMode(false);
    }
    measureBtn.classList.toggle('btn-primary', measureActive);
    inspectEl.textContent = measureActive ? 'Укажите 1-ю точку в 3D…' : '';
    vp.setMeasureMode(measureActive, (res) => {
      if (res.points.length === 1) {
        inspectEl.textContent = `Т1 [${res.points[0].join(', ')}] — укажите 2-ю точку…`;
      } else if (res.dist3d !== undefined) {
        inspectEl.textContent = `L=${res.dist3d.toFixed(3)} м (ΔXY=${res.distXY?.toFixed(3)} м, ΔZ=${res.distZ?.toFixed(3)} м)`;
      }
    });
  });

  placeBtn.addEventListener('click', () => {
    placePinActive = !placePinActive;
    if (placePinActive && measureActive) {
      measureActive = false;
      measureBtn.classList.remove('btn-primary');
      vp.setMeasureMode(false);
    }
    placeBtn.classList.toggle('btn-primary', placePinActive);
    placeBtn.textContent = placePinActive ? 'Укажите точку…' : 'Поставить метку';
    vp.setPlacePinMode(placePinActive, (point, entityId) => {
      pendingAnchor = {
        point,
        entityIds: entityId ? [entityId] : [],
      };
      placePinActive = false;
      placeBtn.classList.remove('btn-primary');
      placeBtn.textContent = 'Поставить метку';
      vp.setPlacePinMode(false);
      sidebar3dTab = 'threads';
      renderSidebar();
      anchorInfo.querySelector('span')!.textContent = `[${point.join(', ')}] м`;
      anchorInfo.hidden = false;
      composer.open = true;
      composer.scrollIntoView({ block: 'nearest' });
      composer.querySelector<HTMLInputElement>('#nt-title')!.focus({ preventScroll: true });
    });
  });

  bodyEl.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      sidebar3dTab = btn.dataset.stab as typeof sidebar3dTab;
      renderSidebar();
    });
  });

  renderSidebar();

  // Apply deep-link camera focus if navigated via "Показать в 3D"
  if (target) {
    if (target.threadId) {
      const th = detail.threads.find((t) => t.id === target.threadId);
      if (th) {
        selectedThreadId = th.id;
        vp.setActivePin(th.id);
        vp.flyTo(th.anchor.point, null, th.anchor.entityIds);
        const card = bodyEl.querySelector<HTMLElement>(`[data-thread-id="${CSS.escape(th.id)}"]`);
        card?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      }
    } else if (target.point || (target.entityIds && target.entityIds.length > 0)) {
      const eids = target.entityIds ?? [];
      let matchedAabb: Aabb3 | null = null;
      if (eids.length > 0) {
        const eid = eids[0];
        matchedAabb =
          detail.diff.added.find((x) => x.id === eid)?.aabb ??
          detail.diff.modified.find((x) => x.id === eid)?.aabb ??
          detail.diff.deleted.find((x) => x.id === eid)?.aabb ??
          null;
      }
      vp.flyTo(target.point ?? null, matchedAabb, eids);
    }
  }
  };

  await renderInner(activeTab, focusTarget);

  return () => {
    disposed = true;
    disposeViewport();
  };
}
