import {
  api,
  studioUrl,
  type Aabb3,
  type BuildArtifactRecord,
  type RoomRow,
  type ConflictChoice,
  type GateResult,
  type GateRunRecord,
  type MrDetailResponse,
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
  gateIcon,
  severityBadge,
  sourceLabel,
} from '../components/format';
import { createPipelineCard } from '../components/pipelineCard';
import { renderRepoShell } from '../components/repoShell';
import { bindPackages, packageButton } from '../components/delivery';
import type { DiffViewport, DiffViewMode, ViewportPin } from '../viewer/diffViewport';
import type { PageContext } from './repos';

export type MrTab = 'overview' | 'pipelines' | 'diff' | 'conflicts' | 'artifacts' | '3d';

export interface MrFocusTarget {
  threadId?: string;
  entityIds?: string[];
  point?: Point3;
}

const renderPlanCache = new Map<string, { basePlan: RenderPlan; headPlan: RenderPlan }>();

function planCacheKey(detail: MrDetailResponse, slug: string, mrNumber: number): string {
  return `${slug}:${mrNumber}:${detail.mr.baseCommit}:${detail.mr.headCommit}:${detail.evaluationMode}`;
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
  return `<details class="card" style="margin-bottom:14px;overflow:auto" ${changes.length <= 8 ? 'open' : ''}>
    <summary style="cursor:pointer;font-weight:700">Изменения по помещениям (${changes.length})</summary>
    <table class="table"><thead><tr><th>Было</th><th>Стало</th><th>Δ площади</th><th>В модели</th></tr></thead>
    <tbody>${changes.map(({ id, before, after, outlineChanged }) => {
      const delta = (after?.areaM2 ?? 0) - (before?.areaM2 ?? 0);
      const note = !before ? 'Добавлено' : !after ? 'Удалено' : outlineChanged ? 'Новый контур' : 'Изменено';
      return `<tr><td>${roomCell(before)}</td><td>${roomCell(after)}</td>
        <td><span class="mono ${deltaClass(delta)}">${fmtDelta(delta, 3)} м²</span><br>${note}</td>
        <td><a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: id })}" title="${esc(id)}">В 3D</a></td></tr>`;
    }).join('')}</tbody></table>
  </details>`;
}

const TAB_LABELS: Record<MrTab, string> = {
  overview: 'Обзор',
  pipelines: 'Пайплайны',
  diff: 'Изменения',
  conflicts: 'Конфликты',
  artifacts: 'Артефакты',
  '3d': '3D Ревью',
};

export async function renderMrPage(
  root: HTMLElement,
  slug: string,
  mrNumber: number,
  ctx: PageContext,
  initialTab: MrTab = 'overview',
  initialFocusTarget?: MrFocusTarget,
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
      [repoDetail, detail] = await Promise.all([api.getRepo(slug), api.getMr(slug, mrNumber)]);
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
    detail.mergeCheck.conflicts.length > 0 ? 'conflicts' : 'threads';
  let viewMode: DiffViewMode = 'diff';
  let showGhost = true;
  let showContext = true;
  let showPins = true;
  let selectedThreadId: string | null = target?.threadId ?? null;
  let placePinActive = false;
  let pendingAnchor: { point: Point3; entityIds: string[] } | null = null;

  ctx.setBreadcrumbs([
    { label: 'Объекты', href: '#/' },
    { label: repoDetail.repo.name, href: `#/repos/${encSlug}` },
    { label: 'Merge Requests', href: `#/repos/${encSlug}/mrs` },
    { label: `!${mrNumber} (${TAB_LABELS[currentTab]})` },
  ]);

  const { mainEl } = renderRepoShell(root, {
    detail: repoDetail,
    activeSection: 'mrs',
    ctx,
  });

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
      !detail.targetDirty.isDirty &&
      detail.mergeCheck.conflicts.every((c) => conflictChoices[c.entityId] !== undefined));

  const updateMergeButtonState = () => {
    const mergeBtn = mainEl.querySelector<HTMLButtonElement>('#btn-merge');
    if (!mergeBtn) return;
    mergeBtn.disabled = !readyToSubmit();
  };

  mainEl.innerHTML = `
    <div style="margin-bottom:8px;">
      <a href="#/repos/${encSlug}/mrs" style="font-size:12.5px;color:var(--text-muted);">← Ко всем Merge Requests</a>
    </div>

    <div class="page-header" style="margin-bottom:12px;">
      <div>
        <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
          <span class="mono badge badge-muted">!${detail.mr.number}</span>
          <h1 class="page-title" style="font-size:20px;">${esc(detail.mr.title)}</h1>
          <span class="badge ${isMerged ? 'badge-info' : isClosed ? 'badge-muted' : detail.mergeCheck.canMerge ? 'badge-pass' : 'badge-warn'}">
            ${isMerged ? 'Merged' : isClosed ? 'Closed' : detail.mergeCheck.canMerge ? 'Ready to Merge' : 'Review / Blocked'}
          </span>
          <span class="badge badge-muted mono">${esc(detail.evaluationMode)}</span>
        </div>
        <p class="page-subtitle">
          <span class="mono">${esc(detail.mr.sourceBranch)}</span> (${esc(detail.mr.headCommit.slice(0, 8))})
          → <span class="mono">${esc(detail.mr.targetBranch)}</span> (${esc(detail.mr.baseCommit.slice(0, 8))})
          · Автор: <b>${esc(detail.mr.author)}</b>
        </p>
      </div>
      <div class="actions-row">
        <button class="btn" id="btn-recheck">↻ Перезапустить CI + AI</button>
        ${
          detail.mr.status === 'open' && openFixesCount > 0
            ? `<button class="btn btn-amber" id="btn-apply-all">⚡ Применить все AI-фиксы (${openFixesCount})</button>`
            : ''
        }
        ${detail.sourceWorkspaceDocId ? `<a class="btn" href="${studioUrl(detail.sourceWorkspaceDocId)}" target="_blank" rel="noreferrer">
          Править в 3D Studio ↗
        </a>` : ''}
        ${
          !isMerged
            ? `<button class="btn" id="btn-toggle-status">${isClosed ? 'Переоткрыть MR' : 'Закрыть MR'}</button>`
            : ''
        }
        ${
          detail.mr.status === 'open'
            ? `<button class="btn btn-emerald" id="btn-merge" ${readyToSubmit() ? '' : 'disabled'} title="${esc(detail.mergeCheck.blockedReasons.join(' | '))}">
                 ${hasConflicts ? 'Проверить и слить' : 'Merge'} в ${esc(detail.mr.targetBranch)}
               </button>`
            : ''
        }
      </div>
    </div>

    ${
      !isMerged && detail.sourceDirty.isDirty
        ? `<div class="card" style="padding:10px 14px;margin-bottom:10px;background:var(--amber-bg);border-color:#fde68a;color:#92400e;font-size:13px;">
             <b>В 3D Studio есть незакоммиченные правки ветки ${esc(detail.mr.sourceBranch)}:</b>
             +${detail.sourceDirty.added} ~${detail.sourceDirty.modified} -${detail.sourceDirty.deleted} (rev ${detail.sourceDirty.liveRevision}).
             <a href="#/repos/${encSlug}/branches" style="font-weight:700;margin-left:6px;">Закоммитить на странице веток →</a>
           </div>`
        : ''
    }

    ${
      detail.targetDirty.isDirty
        ? `<div class="card" style="margin-bottom:10px;background:var(--amber-bg);">
             Черновик в <b>${esc(detail.mr.targetBranch)}</b> · +${detail.targetDirty.added} ~${detail.targetDirty.modified} −${detail.targetDirty.deleted}.
             <a href="#/repos/${encSlug}/branches">Скопируйте изменения в новую ветку</a> перед сбросом и слиянием.
           </div>`
        : ''
    }
    ${
      detail.mr.status === 'open' && detail.mergeCheck.blockedReasons.length > 0
        ? `<div class="card" style="padding:10px 14px;margin-bottom:12px;background:var(--red-bg);border-color:#fecaca;color:#991b1b;font-size:13px;">
             <b>Причины блокировки merge:</b> ${detail.mergeCheck.blockedReasons.map(esc).join(' · ')}
           </div>`
        : ''
    }

    <div class="tabs mr-tabs">
      <a class="tab-btn ${currentTab === 'overview' ? 'active' : ''}" href="${mrHrefBase}">
        📋 Обзор и обсуждение (${detail.threads.length})
      </a>
      <a class="tab-btn ${currentTab === 'pipelines' ? 'active' : ''}" href="${mrHrefBase}/pipelines">
        ⚙️ Пайплайны
      </a>
      <a class="tab-btn ${currentTab === 'diff' ? 'active' : ''}" href="${mrHrefBase}/diff">
        🧩 Изменения (+${detail.diff.summary.added} ~${detail.diff.summary.modified} -${detail.diff.summary.deleted})
      </a>
      ${
        hasConflicts
          ? `<a class="tab-btn ${currentTab === 'conflicts' ? 'active' : ''}" href="${mrHrefBase}/conflicts" style="color:var(--red);">
               ⚠️ Конфликты (${detail.mergeCheck.conflicts.length})
             </a>`
          : ''
      }
      <a class="tab-btn ${currentTab === 'artifacts' ? 'active' : ''}" href="${mrHrefBase}/artifacts">
        📦 Артефакты
      </a>
      <a class="tab-btn tab-3d ${currentTab === '3d' ? 'active' : ''}" href="${mrHrefBase}/3d">
        🧊 3D Ревью
      </a>
    </div>

    <div id="mr-tab-body"></div>
  `;

  // Wire top MR action buttons
  mainEl.querySelector('#btn-recheck')?.addEventListener('click', async () => {
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.checkMr(slug, mrNumber);
      ctx.toast('Гейты CI + AI перепроверены');
      await renderInner(currentTab);
    } catch (err) {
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
      ctx.toast('Все AI-фиксы применены в ветку, гейты обновлены');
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
  const comparison=document.createElement('button');
  comparison.className='btn btn-sm';
  comparison.textContent='Сравнить планы MR';
  comparison.style.marginBottom='12px';
  comparison.onclick=async()=>{
    const {openDesign}=await import('../../../vendor/bimbo-core/clients/viewer/src/design');
    openDesign({title:'MR !'+mrNumber+' · '+detail.mr.targetBranch+' → '+(detail.evaluationMode==='mergedResult'?'результат слияния':detail.evaluationMode),
      request:query=>api.design(slug,query,{mr:mrNumber,expectedBaseCommit:detail.mr.baseCommit,
        expectedHeadCommit:detail.mr.headCommit,expectedMode:detail.evaluationMode})});
  };
  bodyEl.before(comparison);

  const renderThreadCardHtml = (t: ReviewThreadRecord, compact3d: boolean): string => {
    const focusLink = buildMr3dLink(slug, mrNumber, { threadId: t.id });
    return `
      <div class="thread-card ${t.status === 'resolved' ? 'resolved' : ''} ${selectedThreadId === t.id ? 'selected' : ''}" data-thread-id="${esc(t.id)}">
        <div class="thread-header">
          <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
            <span class="badge badge-muted">${sourceLabel(t.source)}</span>
            ${severityBadge(t.severity)}
            ${t.status === 'resolved' ? `<span class="badge badge-pass">Resolved</span>` : ''}
          </div>
          <div class="actions-row" style="gap:4px;">
            ${
              t.anchor.point || t.anchor.entityIds.length > 0
                ? compact3d
                  ? `<button class="btn btn-sm" data-focus-thread="${esc(t.id)}">🎯 3D</button>`
                  : `<a class="btn btn-sm" href="${focusLink}">🎯 Показать в 3D</a>`
                : ''
            }
            <button class="btn btn-sm" data-resolve-thread="${esc(t.id)}" data-resolved="${t.status === 'resolved' ? '0' : '1'}">
              ${t.status === 'resolved' ? 'Открыть' : 'Резолв'}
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
          <div class="comment-item">
            <span style="font-weight:600;">${esc(c.author)}:</span> ${esc(c.body)}
          </div>
        `,
          )
          .join('')}
        ${
          t.status === 'open' && t.suggestedIntent && detail.mr.status === 'open'
            ? `<div style="margin-top:8px;">
                 <button class="btn btn-sm btn-amber" data-fix-thread="${esc(t.id)}">
                   ⚡ ${esc(t.suggestedFixLabel || 'Применить авто-фикс')}
                 </button>
               </div>`
            : ''
        }
        <div style="display:flex;gap:6px;margin-top:8px;">
          <input class="input" data-reply-input="${esc(t.id)}" placeholder="Ответить в тред…" style="padding:4px 8px;font-size:12px;" />
          <button class="btn btn-sm" data-reply-btn="${esc(t.id)}">Отправить</button>
        </div>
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
          ctx.toast('Авто-фикс применён и проверен гейтами');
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

  // ================= TAB 1: OVERVIEW (NON-3D DEFAULT) =================
  if (currentTab === 'overview') {
    let threadFilter: 'all' | 'open' | 'blocker' | 'bots' | 'human' = 'all';
    const funcRows = Object.entries(tep.areaByFunction ?? {});

    bodyEl.innerHTML = `
      ${
        detail.mr.description
          ? `<div class="card" style="margin-bottom:12px;font-size:13.5px;white-space:pre-line;">
               ${esc(detail.mr.description)}
             </div>`
          : ''
      }

      <div class="gates-strip">
        ${gates
          .map(
            (g: GateResult) => `
          <a href="${mrHrefBase}/pipelines" class="gate-card ${g.status}" style="color:inherit;text-decoration:none;">
            <div style="display:flex;justify-content:space-between;align-items:center;">
              <span style="font-weight:700;font-size:13px;">${gateIcon(g.status)} ${esc(g.name)}</span>
              <span class="badge ${g.status === 'pass' ? 'badge-pass' : g.status === 'warn' ? 'badge-warn' : 'badge-fail'}">
                ${g.status.toUpperCase()}
              </span>
            </div>
            <div style="font-size:12px;color:var(--text-muted);">${esc(g.summary)}</div>
          </a>
        `,
          )
          .join('')}
      </div>

      <div class="tep-strip">
        <div class="tep-kpi">
          <div class="label">Поэтажная (GFA)</div>
          <div class="val">${tep.grossFloorAreaM2.head.toFixed(1)} м²</div>
          <div class="delta ${deltaClass(tep.grossFloorAreaM2.delta)}">${fmtDelta(tep.grossFloorAreaM2.delta)} м²</div>
        </div>
        <div class="tep-kpi">
          <div class="label">Жилое использование</div>
          <div class="val">${tep.residentialAreaM2.head.toFixed(1)} м²</div>
          <div class="delta ${deltaClass(tep.residentialAreaM2.delta)}">${fmtDelta(tep.residentialAreaM2.delta)} м²</div>
        </div>
        <div class="tep-kpi">
          <div class="label">Общее пользование</div>
          <div class="val">${tep.commonAreaM2.head.toFixed(1)} м²</div>
          <div class="delta ${deltaClass(tep.commonAreaM2.delta)}">${fmtDelta(tep.commonAreaM2.delta)} м²</div>
        </div>
        <div class="tep-kpi">
          <div class="label">Коэф. выхода K1</div>
          <div class="val">${tep.efficiencyK1.head.toFixed(3)}</div>
          <div class="delta ${deltaClass(tep.efficiencyK1.delta)}">${fmtDelta(tep.efficiencyK1.delta, 3)}</div>
        </div>
        <div class="tep-kpi">
          <div class="label">Помещения / Сети ОВ</div>
          <div class="val">${tep.roomCount.head} комн · ${tep.mepTotalLengthM.head.toFixed(1)} м</div>
          <div class="delta">${fmtDelta(tep.roomCount.delta, 0)} комн · ${fmtDelta(tep.mepTotalLengthM.delta)} м</div>
        </div>
      </div>

      ${
        funcRows.length > 0
          ? `<div class="card" style="margin-bottom:14px;padding:0;overflow:hidden;">
               <div style="padding:10px 14px;border-bottom:1px solid var(--border);font-weight:700;font-size:13.5px;">
                 Баланс площадей по функциональному назначению (ТЭП)
               </div>
               <table class="table">
                 <thead>
                   <tr>
                     <th>Тип помещений</th>
                     <th>Было (м²)</th>
                     <th>Стало (м²)</th>
                     <th>Дельта</th>
                   </tr>
                 </thead>
                 <tbody>
                   ${funcRows
                     .map(
                       ([fn, m]) => `
                     <tr>
                       <td><b>${esc(FUNCTION_LABELS[fn] ?? fn)}</b> <span class="mono" style="color:var(--text-faint);">(${esc(fn)})</span></td>
                       <td class="mono">${m.base.toFixed(2)}</td>
                       <td class="mono">${m.head.toFixed(2)}</td>
                       <td class="mono ${deltaClass(m.delta)}"><b>${fmtDelta(m.delta, 2)} м²</b></td>
                     </tr>
                   `,
                     )
                     .join('')}
                 </tbody>
               </table>
             </div>`
          : ''
      }

      ${tep.areaCoverage ? `<div class="card">
        <h3>Как распределена площадь помещений</h3>
        <p>По явным зонам ${tep.areaCoverage.explicitM2.head.toFixed(1)} м², из них коммерческих ${tep.areaCoverage.commercialM2.head.toFixed(1)} м².
        Оценка по функции ${tep.areaCoverage.inferredM2.head.toFixed(1)} м².
        Без классификации ${tep.areaCoverage.unclassifiedM2.head.toFixed(1)} м².
        Конфликтующие зоны ${tep.areaCoverage.conflictingM2.head.toFixed(1)} м².</p>
        <small>Зона имеет приоритет над назначением комнаты. K1 здесь отражает долю жилого использования в GFA. Для нормативных и продаваемых площадей нужна методика проекта.</small></div>` : ''}
      ${roomReview(detail.roomChanges, slug, mrNumber)}
      <div class="card">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:12px;">
          <h3 style="margin:0;font-size:15.5px;">Замечания и обсуждение (${detail.threads.length})</h3>
          <div class="actions-row" style="gap:6px;">
            <button class="filter-chip active" data-tf="all">Все (${detail.threads.length})</button>
            <button class="filter-chip" data-tf="open">Открытые (${detail.threads.filter((t) => t.status === 'open').length})</button>
            <button class="filter-chip" data-tf="blocker">Блокеры (${detail.threads.filter((t) => t.severity === 'blocker').length})</button>
            <button class="filter-chip" data-tf="bots">CI / AI (${detail.threads.filter((t) => t.source !== 'human').length})</button>
            <button class="filter-chip" data-tf="human">Люди (${detail.threads.filter((t) => t.source === 'human').length})</button>
          </div>
        </div>

        <div class="card" style="padding:12px;background:var(--surface-muted);margin-bottom:12px;">
          <div style="font-weight:700;font-size:13px;margin-bottom:8px;">Новое замечание ревьювера</div>
          <div style="display:grid;grid-template-columns:1fr auto;gap:8px;margin-bottom:8px;">
            <input class="input" id="ov-nt-title" placeholder="Тема замечания" />
            <select class="select" id="ov-nt-sev" style="width:140px;">
              <option value="info">Info</option>
              <option value="suggestion">Suggestion</option>
              <option value="warning">Warning</option>
              <option value="blocker">Blocker</option>
            </select>
          </div>
          <textarea class="textarea" id="ov-nt-body" placeholder="Опишите замечание (для привязки пина в 3D откройте вкладку «3D Ревью»)" style="min-height:58px;margin-bottom:8px;"></textarea>
          <div class="actions-row" style="justify-content:flex-end;">
            <button class="btn btn-sm btn-primary" id="ov-nt-submit">Добавить замечание</button>
          </div>
        </div>

        <div id="ov-threads-list" style="display:flex;flex-direction:column;gap:10px;"></div>
      </div>
    `;

    const drawOverviewThreads = () => {
      const listEl = bodyEl.querySelector<HTMLElement>('#ov-threads-list')!;
      const filtered = detail.threads.filter((t) => {
        if (threadFilter === 'open') return t.status === 'open';
        if (threadFilter === 'blocker') return t.severity === 'blocker';
        if (threadFilter === 'bots') return t.source !== 'human';
        if (threadFilter === 'human') return t.source === 'human';
        return true;
      });
      if (filtered.length === 0) {
        listEl.innerHTML = `<div style="color:var(--text-muted);font-size:13px;">Замечаний по выбранному фильтру нет.</div>`;
        return;
      }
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

    if (runs.length === 0) {
      bodyEl.innerHTML = `<div class="card">Запусков пайплайна для этого MR ещё нет.</div>`;
      return;
    }

    bodyEl.innerHTML = `<div id="mr-pipelines-wrap" style="display:flex;flex-direction:column;gap:12px;"></div>`;
    const wrap = bodyEl.querySelector<HTMLElement>('#mr-pipelines-wrap')!;

    runs.forEach((run, idx) => {
      const card = createPipelineCard({
        slug,
        run,
        runNumberLabel: `Запуск #${runs.length - idx}${idx === 0 ? ' (последний)' : ''}`,
        mrNumber,
        mrTitle: detail.mr.title,
        mrStatus: detail.mr.status,
        sourceBranch: detail.mr.sourceBranch,
        targetBranch: detail.mr.targetBranch,
        defaultExpanded: idx === 0,
        canRerun: detail.mr.status === 'open' && idx === 0,
        onRerun: async () => {
          invalidatePlanCache(slug, mrNumber);
          await api.checkMr(slug, mrNumber);
          ctx.toast('Новый прогон пайплайна завершён');
          await renderInner('pipelines');
        },
      });
      wrap.appendChild(card);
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
      <div id="mr-diff-list" style="display:flex;flex-direction:column;gap:10px;"></div>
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
            <div class="card" style="padding:12px 14px;border-left:4px solid var(--emerald);">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-pass">+ Добавлено</span>
                  <b style="margin-left:6px;">${esc(a.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(a.id)} (${esc(a.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: a.id })}">🎯 Показать в 3D</a>
              </div>
            </div>
          `);
        }
      }

      if (diffFilter === 'all' || diffFilter === 'modified') {
        for (const m of modified.filter((x) => matches(x.id, x.name, x.entityType))) {
          parts.push(`
            <div class="card" style="padding:12px 14px;border-left:4px solid var(--amber);">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-warn">~ Изменено</span>
                  <b style="margin-left:6px;">${esc(m.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(m.id)} (${esc(m.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: m.id })}">🎯 Показать в 3D</a>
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
            <div class="card" style="padding:12px 14px;border-left:4px solid var(--red);">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                <div>
                  <span class="badge badge-fail">- Удалено</span>
                  <b style="margin-left:6px;">${esc(d.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(d.id)} (${esc(d.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: d.id })}">🎯 Показать в 3D</a>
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
              <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: c.entityId })}">🎯 В 3D</a>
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
    const modeNames: Record<string, string> = {
      mergedResult: 'Результат слияния', resolvedResult: 'Слияние с выбранными решениями',
      conflictFallback: 'Есть конфликт. Только исходная ветка', historicalMerge: 'Сохранённое слияние',
      closedSnapshot: 'Снимок закрытого запроса',
    };
    const mode = modeNames[info?.evaluationMode ?? ''] ?? 'Сохранённая сборка';

    bodyEl.innerHTML = `
      <div class="card" style="margin-bottom:14px;">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:10px;">
          <div>
            <h3 style="margin:0;font-size:15.5px;">${esc(mode)} · MR !${mrNumber}</h3>
            <p style="margin:3px 0 0;font-size:12.5px;color:var(--text-muted);">
              ${run ? `${gateIcon(run.overallStatus)} ${esc(run.overallStatus.toUpperCase())} · ${fmtDate(run.createdAtMs)} · ${esc(run.baseCommit.slice(0,8))} ← ${esc(run.headCommit.slice(0,8))}` : 'Проверка ещё не запускалась'}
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
                         <a class="btn btn-sm btn-primary" href="${api.artifactDownloadUrl(slug, a.id)}" download="${esc(a.filename)}">⬇ Скачать</a>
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
  bodyEl.innerHTML = `<div class="card">Загрузка 3D-геометрии Base &amp; Head…</div>`;

  const cacheKey = planCacheKey(detail, slug, mrNumber);
  let plans = renderPlanCache.get(cacheKey);
  if (!plans) {
    try {
      const [basePlan, headPlan] = await Promise.all([
        api.getMrRenderPlan(slug, mrNumber, 'base', detail),
        api.getMrRenderPlan(slug, mrNumber, 'head', detail),
      ]);
      plans = { basePlan, headPlan };
      if (disposed || !bodyEl.isConnected) return;
      renderPlanCache.clear();
      renderPlanCache.set(cacheKey, plans);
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
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'diff' ? 'btn-primary' : ''}" data-vmode="diff">3D Diff</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'head' ? 'btn-primary' : ''}" data-vmode="head">Стало</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'base' ? 'btn-primary' : ''}" data-vmode="base">Было</button>
          </div>
          <div class="actions-row" style="gap:10px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-ghost" ${showGhost ? 'checked' : ''} /> Призрак «было»
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-context" ${showContext ? 'checked' : ''} /> Контекст
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-pins" ${showPins ? 'checked' : ''} /> Пины
            </label>
          </div>
          <div class="actions-row" style="gap:6px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:4px;">
              <input type="checkbox" id="chk-clip" /> Разрез Z:
            </label>
            <input type="range" id="clip-slider" min="0" max="15" step="0.1" value="8" style="width:90px;" disabled />
            <span id="clip-val" class="mono" style="min-width:40px;">выкл</span>
            <button class="btn btn-sm" id="btn-fit">Весь объект</button>
            <button class="btn btn-sm ${placePinActive ? 'btn-primary' : ''}" id="btn-place-pin">
              📍 ${placePinActive ? 'Кликните на 3D…' : 'Поставить пин в 3D'}
            </button>
          </div>
        </div>
        <div class="viewport-stage" id="vp-stage">
          <div class="pin-layer" id="vp-pins"></div>
          <div class="viewport-legend">
            <span data-assets role="status" style="max-width:230px;color:#92400e"></span>
            <span><i class="legend-dot" style="background:#16a34a;"></i>Добавлено (${detail.diff.summary.added})</span>
            <span><i class="legend-dot" style="background:#f59e0b;"></i>Изменено (${detail.diff.summary.modified})</span>
            <span><i class="legend-dot" style="background:#6366f1;"></i>Было (призрак)</span>
            <span><i class="legend-dot" style="background:#ef4444;"></i>Удалено (${detail.diff.summary.deleted})</span>
          </div>
        </div>
      </div>

      <div class="sidebar-panel">
        <div class="tabs" style="margin:0;padding:0 12px;background:var(--surface-muted);">
          <button class="tab-btn ${(sidebar3dTab as string) === 'threads' ? 'active' : ''}" data-stab="threads">
            Замечания (${detail.threads.length})
          </button>
          <button class="tab-btn ${(sidebar3dTab as string) === 'diff' ? 'active' : ''}" data-stab="diff">
            Изменения (+${detail.diff.summary.added} ~${detail.diff.summary.modified} -${detail.diff.summary.deleted})
          </button>
          ${
            hasConflicts
              ? `<button class="tab-btn ${(sidebar3dTab as string) === 'conflicts' ? 'active' : ''}" data-stab="conflicts" style="color:var(--red);">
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
  const vp = new DiffViewport(stage, pinLayer);
  viewport = vp;
  vp.setSceneData(plans.basePlan, plans.headPlan, detail.diff);
  vp.setViewMode(viewMode);
  vp.setToggles({ showGhost, showContext, showPins });

  const zBounds = vp.getZBounds();
  const clipSlider = bodyEl.querySelector<HTMLInputElement>('#clip-slider')!;
  const clipChk = bodyEl.querySelector<HTMLInputElement>('#chk-clip')!;
  const clipVal = bodyEl.querySelector<HTMLElement>('#clip-val')!;
  clipSlider.min = String(Math.floor(zBounds.min));
  clipSlider.max = String(Math.ceil(zBounds.max + 0.5));
  clipSlider.value = String(Math.round((zBounds.max - 0.5) * 10) / 10);

  clipChk.addEventListener('change', () => {
    clipSlider.disabled = !clipChk.checked;
    if (clipChk.checked) {
      const z = Number(clipSlider.value);
      vp.setClipZ(z);
      clipVal.textContent = `${z.toFixed(1)} м`;
    } else {
      vp.setClipZ(null);
      clipVal.textContent = 'выкл';
    }
  });
  clipSlider.addEventListener('input', () => {
    if (clipChk.checked) {
      const z = Number(clipSlider.value);
      vp.setClipZ(z);
      clipVal.textContent = `${z.toFixed(1)} м`;
    }
  });

  const pins: ViewportPin[] = detail.threads
    .filter((t) => Boolean(t.anchor.point))
    .map((t, idx) => ({
      id: t.id,
      label:
        t.source === 'ciClash'
          ? `💥 #${idx + 1}`
          : t.source === 'ciStandard'
            ? `📏 #${idx + 1}`
            : t.source === 'aiReviewer'
              ? `🤖 #${idx + 1}`
              : `💬 #${idx + 1}`,
      severity: t.severity,
      status: t.status,
      point: t.anchor.point!,
      entityIds: t.anchor.entityIds,
    }));

  const renderSidebar = () => {
    const sbody = bodyEl.querySelector<HTMLElement>('#sidebar-body')!;
    if (sidebar3dTab === 'threads') {
      sbody.innerHTML = `
        <div class="card" style="padding:10px;background:var(--surface-muted);">
          <div style="font-weight:700;font-size:12.5px;margin-bottom:6px;">
            Новый комментарий ревьювера
            ${
              pendingAnchor
                ? `<span class="badge badge-info mono">📍 [${pendingAnchor.point.join(', ')}]</span>`
                : ''
            }
          </div>
          <input class="input" id="nt-title" placeholder="Тема замечания" style="margin-bottom:6px;" />
          <textarea class="textarea" id="nt-body" placeholder="Опишите замечание (можно поставить пин в 3D кнопкой выше)" style="min-height:52px;margin-bottom:6px;"></textarea>
          <div class="actions-row" style="justify-content:space-between;">
            <select class="select" id="nt-sev" style="width:auto;">
              <option value="info">Info</option>
              <option value="suggestion">Suggestion</option>
              <option value="warning">Warning</option>
              <option value="blocker">Blocker</option>
            </select>
            <div class="actions-row">
              ${pendingAnchor ? `<button class="btn btn-sm" id="nt-clear-pin">Снять пин</button>` : ''}
              <button class="btn btn-sm btn-primary" id="nt-submit">Добавить тред</button>
            </div>
          </div>
        </div>
        <div id="s3d-threads-list" style="display:flex;flex-direction:column;gap:8px;">
          ${detail.threads.map((t) => renderThreadCardHtml(t, true)).join('')}
        </div>
      `;

      sbody.querySelector('#nt-clear-pin')?.addEventListener('click', () => {
        pendingAnchor = null;
        renderSidebar();
      });

      sbody.querySelector('#nt-submit')?.addEventListener('click', async () => {
        const title = (sbody.querySelector<HTMLInputElement>('#nt-title')?.value ?? '').trim();
        const text = (sbody.querySelector<HTMLTextAreaElement>('#nt-body')?.value ?? '').trim();
        const sev = (sbody.querySelector<HTMLSelectElement>('#nt-sev')?.value ?? 'info') as ReviewSeverity;
        if (!title || !text) {
          ctx.toast('Заполните тему и текст комментария', true);
          return;
        }
        try {
          await api.createThread(slug, mrNumber, {
            title,
            body: text,
            author: 'reviewer',
            severity: sev,
            anchor: pendingAnchor ?? { entityIds: [] },
          });
          pendingAnchor = null;
          ctx.toast('Замечание добавлено');
          await renderInner('3d');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });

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
      sbody.innerHTML = `
        <div style="font-size:12px;color:var(--text-muted);margin-bottom:4px;">
          Кликните по элементу, чтобы подлететь камерой в 3D.
        </div>
        ${added
          .map(
            (a) => `
          <div class="thread-card" data-fly-entity="${esc(a.id)}" style="cursor:pointer;border-left:3px solid var(--emerald);">
            <div style="display:flex;justify-content:space-between;">
              <b>+ ${esc(a.name)}</b>
              <span class="badge badge-pass">${esc(a.entityType)}</span>
            </div>
            <div class="mono" style="font-size:11px;color:var(--text-faint);">${esc(a.id)}</div>
          </div>
        `,
          )
          .join('')}
        ${modified
          .map(
            (m) => `
          <div class="thread-card" data-fly-entity="${esc(m.id)}" style="cursor:pointer;border-left:3px solid var(--amber);">
            <div style="display:flex;justify-content:space-between;">
              <b>~ ${esc(m.name)}</b>
              <span class="badge badge-warn">${esc(m.entityType)}</span>
            </div>
            <div class="mono" style="font-size:11px;color:var(--text-faint);margin-bottom:4px;">${esc(m.id)}</div>
            ${m.fields
              .slice(0, 6)
              .map(
                (f) => `
              <div class="mono" style="font-size:11px;background:var(--surface-muted);padding:3px 6px;border-radius:4px;margin-top:3px;word-break:break-all;">
                <b>${esc(f.path)}</b>: ${esc(JSON.stringify(f.before))} → ${esc(JSON.stringify(f.after))}
              </div>
            `,
              )
              .join('')}
          </div>
        `,
          )
          .join('')}
        ${deleted
          .map(
            (d) => `
          <div class="thread-card" data-fly-entity="${esc(d.id)}" style="cursor:pointer;border-left:3px solid var(--red);">
            <div style="display:flex;justify-content:space-between;">
              <b>- ${esc(d.name)}</b>
              <span class="badge badge-fail">${esc(d.entityType)}</span>
            </div>
            <div class="mono" style="font-size:11px;color:var(--text-faint);">${esc(d.id)}</div>
          </div>
        `,
          )
          .join('')}
      `;
      sbody.querySelectorAll<HTMLElement>('[data-fly-entity]').forEach((card) => {
        card.addEventListener('click', () => {
          const eid = card.dataset.flyEntity ?? '';
          const item =
            detail.diff.added.find((x) => x.id === eid) ??
            detail.diff.modified.find((x) => x.id === eid) ??
            detail.diff.deleted.find((x) => x.id === eid);
          vp.flyTo(null, item?.aabb, [eid]);
        });
      });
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
    bodyEl.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((b) => {
      b.classList.toggle('active', b.dataset.stab === 'threads');
    });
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
  bodyEl.querySelector('#btn-fit')?.addEventListener('click', () => vp.fitAll());

  const placeBtn = bodyEl.querySelector<HTMLButtonElement>('#btn-place-pin')!;
  placeBtn.addEventListener('click', () => {
    placePinActive = !placePinActive;
    placeBtn.classList.toggle('btn-primary', placePinActive);
    placeBtn.textContent = placePinActive ? '📍 Кликните на 3D…' : '📍 Поставить пин в 3D';
    vp.setPlacePinMode(placePinActive, (point, entityId) => {
      pendingAnchor = {
        point,
        entityIds: entityId ? [entityId] : [],
      };
      placePinActive = false;
      placeBtn.classList.remove('btn-primary');
      placeBtn.textContent = '📍 Поставить пин в 3D';
      vp.setPlacePinMode(false);
      sidebar3dTab = 'threads';
      renderSidebar();
      ctx.toast(`Пин привязан к [${point.join(', ')}]`);
    });
  });

  bodyEl.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      sidebar3dTab = btn.dataset.stab as typeof sidebar3dTab;
      bodyEl.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((b) => {
        b.classList.toggle('active', b.dataset.stab === sidebar3dTab);
      });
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
