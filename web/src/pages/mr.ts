import { tx } from '../i18n';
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
  living: tx("Living room"),
  bedroom: tx("Bedroom"),
  kitchen: tx("Kitchen"),
  bathroom: tx("Bathroom"),
  corridor: tx("Corridor"),
  lobby: tx("Lobby"),
  stairwell: tx("Stairwell"),
  elevator: tx("Lift lobby"),
  technical: tx("Plant room"),
  office: tx("Office"),
  retail: tx("Retail"),
  other: tx("Other"),
};

function roomCell(room: RoomRow | null) {
  if (!room) return '<span style="color:var(--text-muted)">—</span>';
  const context = [room.building, room.section, room.storey].filter(Boolean).join(' / ');
  const zones = room.zones.map(z => [z.unitCode, z.name].filter(Boolean).join(' ')).join(', ');
  const dimensions = [`${tx("Height")} ${room.height.toFixed(2)} ${tx("m")}`, room.baseOffset ? `${tx("offset")} ${room.baseOffset} ${tx("m")}` : '',
    room.unheated ? tx("unheated") : '', room.createdPhase && `${tx("from phase")} «${room.createdPhase}»`,
    room.demolishedPhase && `${tx("demolition")} «${room.demolishedPhase}»`].filter(Boolean).join(' · ');
  return `<div title="${esc(room.ifcGlobalId)}">
    <strong>${esc([room.number, room.name].filter(Boolean).join(' · '))}</strong> · ${room.areaM2.toFixed(3)} ${tx("m²")}
    <div>${esc(context)} · ${esc(FUNCTION_LABELS[room.function] ?? room.function)}</div>
    <div style="font-size:12px;color:var(--text-muted)">${esc([zones, dimensions].filter(Boolean).join(' · '))}</div>
  </div>`;
}

function roomReview(changes: MrDetailResponse['roomChanges'], slug: string, mrNumber: number) {
  if (!changes.length) return '';
  return `<details class="report-details rooms">
    <summary>${tx("Room changes")} (${changes.length})</summary>
    <div class="table-wrap"><table class="table"><thead><tr><th>${tx("Before")}</th><th>${tx("After")}</th><th>Δ ${tx("area")}</th><th>${tx("In model")}</th></tr></thead>
    <tbody>${changes.map(({ id, before, after, outlineChanged }) => {
      const delta = (after?.areaM2 ?? 0) - (before?.areaM2 ?? 0);
      const note = !before ? tx("Added") : !after ? tx("Removed") : outlineChanged ? tx("New boundary") : tx("Modified");
      return `<tr><td>${roomCell(before)}</td><td>${roomCell(after)}</td>
        <td><span class="mono ${deltaClass(delta)}">${fmtDelta(delta, 3)} ${tx("m²")}</span><br>${note}</td>
        <td><a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: id })}" title="${esc(id)}">${tx("View in 3D")}</a></td></tr>`;
    }).join('')}</tbody></table></div>
  </details>`;
}

const modeNames: Record<string, string> = {
  mergedResult: tx("Merge result"), resolvedResult: tx("Resolved merge"),
  conflictFallback: tx("Conflicts found. Showing source branch only"), historicalMerge: tx("Saved merge"),
  closedSnapshot: tx("Closed request snapshot"),
};

const TAB_LABELS: Record<MrTab, string> = {
  overview: tx("Discussion"),
  metrics: tx("Metrics"),
  pipelines: tx("Pipelines"),
  diff: tx("Changes"),
  openings: tx("Penetrations"),
  conflicts: tx("Conflicts"),
  artifacts: tx("Artifacts"),
  '3d': tx("3D changes"),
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
    root.innerHTML = `<div class="card">${tx("Loading merge request !")}${mrNumber}…</div>`;

    let repoDetail: RepoDetailResponse;
    let detail: MrDetailResponse;
    try {
      const preview = ['3d', 'metrics', 'diff', 'overview'].includes(tab);
      const compact = !target?.threadId && !['overview', 'artifacts'].includes(tab);
      [repoDetail, detail] = await Promise.all([api.getRepo(slug), api.getMr(slug, mrNumber, preview, compact)]);
    } catch (err) {
      if (disposed) return;
      root.innerHTML = `<div class="card">${tx("Could not load MR")}: ${esc(String(err))}</div>`;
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
    { label: tx("Projects"), href: '#/' },
    { label: repoDetail.repo.name, href: `#/repos/${encSlug}` },
    { label: tx("Merge requests"), href: `#/repos/${encSlug}/mrs` },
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
        <button id="mr-tools" class="btn btn-sm" aria-controls="mr-actions" aria-expanded="false">${tx("Actions")}</button>
        <span class="badge ${dirty ? 'badge-warn' : detail.mergeCheck.canMerge ? 'badge-pass' : 'badge-muted'}">
          ${isMerged ? tx("Merged") : isClosed ? tx("Closed") : dirty ? tx("Studio draft") : empty && !hasConflicts ? tx("No changes") : detail.mergeCheck.canMerge ? tx("Ready to merge") : tx("Needs resolution")}
        </span>
        <span class="meta"><span class="mono">${esc(detail.mr.sourceBranch)} → ${esc(detail.mr.targetBranch)}</span></span>
      </div>
      <div class="actions-row mr-actions" id="mr-actions">
        <button class="btn btn-sm" id="compare-plans">${tx("Compare plans")}</button>
        ${detail.sourceWorkspaceDocId ? `<a class="btn btn-sm" href="${studioUrl(detail.sourceWorkspaceDocId, { repo: slug, branch: detail.mr.sourceBranch, mr: mrNumber })}" target="_blank" rel="noreferrer">${tx("Open Studio ↗")}</a>` : ''}
        <button class="btn btn-sm" id="refresh-review">${tx("Refresh")}</button>
        ${currentTab === 'pipelines' && !dirty && !isClosed && !isMerged ? `<button class="btn" id="btn-recheck">${tx("Run checks")}</button>` : ''}
        ${currentTab === 'overview' && runIsCurrent && detail.mr.status === 'open' && openFixesCount > 0
            ? `<button class="btn" id="btn-apply-all">${tx("Apply fixes")} (${openFixesCount})</button>` : ''}
        ${!isMerged && (currentTab === 'overview' || isClosed) ? `<button class="btn quiet" id="btn-toggle-status">${isClosed ? tx("Reopen MR") : tx("Close MR")}</button>` : ''}
        ${detail.mr.status === 'open' && !dirty && (!empty || hasConflicts)
            ? `<button class="btn btn-primary" id="btn-merge" ${readyToSubmit() ? '' : 'disabled'} title="${esc(detail.mergeCheck.blockedReasons.join(' | '))}">
                 ${tx("Merge into")} ${esc(detail.mr.targetBranch)}
               </button>` : ''}
      </div>
    </div>
    ${dirty ? `<div class="draft-bar">
        <span>${draft ? tx("Showing Studio edits") : tx("This view uses commits. Studio has uncommitted changes")} · ${tx("rev.")} ${detail.sourceDirty.liveRevision}
        · +${detail.sourceDirty.added} ~${detail.sourceDirty.modified} −${detail.sourceDirty.deleted}</span>
        ${draft ? `<button class="btn btn-sm btn-primary" id="commit-draft">${tx("Commit changes")}</button>`
          : `<a href="${mrHrefBase}/3d">${tx("Preview draft in 3D")}</a>`}
      </div>` : ''}
    ${detail.targetDirty.isDirty ? `<p class="blocked">${tx("The target branch has a draft.")} <a href="#/repos/${encSlug}/branches">${tx("Open branches")}</a></p>` : ''}
    ${detail.mr.status === 'open' && !dirty && !detail.targetDirty.isDirty && (!empty || hasConflicts) && detail.mergeCheck.blockedReasons.length
      ? `<div class="blocked">${detail.mergeCheck.blockedReasons.map(esc).join(' · ')}</div>` : ''}
    <nav class="tabs mr-tabs" aria-label="${tx("Merge request")}">
      <a class="tab-btn ${currentTab === '3d' ? 'active' : ''}" href="${mrHrefBase}/3d">${tx("3D changes")}</a>
      <a class="tab-btn ${currentTab === 'metrics' ? 'active' : ''}" href="${mrHrefBase}/metrics">${tx("Metrics")}</a>
      <a class="tab-btn ${currentTab === 'overview' ? 'active' : ''}" href="${mrHrefBase}/overview">${tx("Discussion")}</a>
      ${hasConflicts ? `<a class="tab-btn ${currentTab === 'conflicts' ? 'active' : ''}" href="${mrHrefBase}/conflicts">${tx("Conflicts")} (${detail.mergeCheck.conflicts.length})</a>` : ''}
      <a class="tab-btn ${currentTab === 'pipelines' ? 'active' : ''}" href="${mrHrefBase}/pipelines">${tx("Checks")}</a>
      <details class="review-more"><summary class="tab-btn">${['diff','openings','artifacts'].includes(currentTab) ? TAB_LABELS[currentTab] : tx("More")}</summary>
        <div><a href="${mrHrefBase}/diff">${tx("Change list")}</a>
        <a href="${mrHrefBase}/openings">${tx("Penetrations")}</a>
        <a href="${mrHrefBase}/artifacts">${tx("Artifacts")}</a></div>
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
    button.textContent = tx("Checking…");
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.checkMr(slug, mrNumber);
      ctx.toast(tx("Checks complete"));
      await renderInner(currentTab);
    } catch (err) {
      button.disabled = false;
      button.textContent = tx("Run checks");
      ctx.toast(String(err), true);
    }
  });

  mainEl.querySelector('#btn-toggle-status')?.addEventListener('click', async () => {
    const nextStatus = detail.mr.status === 'closed' ? 'open' : 'closed';
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.setMrStatus(slug, mrNumber, nextStatus);
      ctx.toast(nextStatus === 'closed' ? `MR !${mrNumber} ${tx("closed")}` : `MR !${mrNumber} ${tx("reopened")}`);
      await renderInner(currentTab);
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });

  mainEl.querySelector('#btn-apply-all')?.addEventListener('click', async () => {
    try {
      invalidatePlanCache(slug, mrNumber);
      await api.applyAllFixes(slug, mrNumber);
      ctx.toast(tx("Fixes applied."));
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
      ctx.toast(`MR !${mrNumber} ${tx("merged into")} ${detail.mr.targetBranch}!`);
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
    openDesign({title:'MR !'+mrNumber+' · '+detail.mr.targetBranch+' → '+(draft ? `${tx("draft")} ` + detail.mr.sourceBranch : modeNames[detail.evaluationMode] ?? detail.evaluationMode),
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
            <span class="badge badge-muted">${t.ruleCode === 'AI_TEP_SUMMARY' ? tx("Calculate metrics") : sourceLabel(t.source)}</span>
            ${severityBadge(t.severity)}
            ${t.status === 'resolved' ? `<span class="badge badge-pass">${tx("Resolved")}</span>` : ''}
          </div>
          <div class="actions-row" style="gap:4px;">
            ${
              t.anchor.point || t.anchor.entityIds.length > 0
                ? compact3d
                  ? `<button class="btn btn-sm" data-focus-thread="${esc(t.id)}">3D</button>`
                  : `<a class="btn btn-sm" href="${focusLink}">${tx("Show in 3D")}</a>`
                : ''
            }
            <button class="btn btn-sm quiet" data-resolve-thread="${esc(t.id)}" data-resolved="${t.status === 'resolved' ? '0' : '1'}">
              ${t.status === 'resolved' ? tx("Reopen") : tx("Resolve")}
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
                   ${esc(t.suggestedFixLabel || tx("Apply fix"))}
                 </button>
               </div>`
            : ''
        }
        <details class="reply">
          <summary>${tx("Reply")}</summary>
          <div class="actions-row">
            <input class="input" data-reply-input="${esc(t.id)}" aria-label="${tx("Response")}" placeholder="${tx("Write a reply")}" />
            <button class="btn btn-sm" data-reply-btn="${esc(t.id)}">${tx("Send")}</button>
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
          ctx.toast(tx("Fix applied."));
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
      [tx("Gross floor area (GFA)"), tep.grossFloorAreaM2, tx("m²"), 1],
      [tx("Residential use"), tep.residentialAreaM2, tx("m²"), 1],
      [tx("Common areas"), tep.commonAreaM2, tx("m²"), 1],
      [tx("K1 ratio"), tep.efficiencyK1, '', 3],
      [tx("Rooms"), tep.roomCount, '', 0],
      [tx("Building services"), tep.mepTotalLengthM, tx("m"), 1],
    ];
    const coverage = tep.areaCoverage;
    bodyEl.innerHTML = `<section class="mr-metrics">
          <h2>${tx("Model metrics")}</h2>
          <p class="meta">${esc(detail.evaluationMode === 'conflictFallback' ? tx("Common ancestor") : detail.mr.targetBranch)} → ${esc(draft ? `${tx("Draft")} ` + detail.mr.sourceBranch : modeNames[detail.evaluationMode])}</p>
          <table class="table balance">
            <thead><tr><th>${tx("Metric")}</th><th>${tx("Before")}</th><th>${tx("After")}</th><th>${tx("Change")}</th></tr></thead>
            <tbody>${indicators.map(([label, m, unit, digits]) => `<tr>
              <td>${label}</td><td>${m.base.toFixed(digits)} ${unit}</td><td>${m.head.toFixed(digits)} ${unit}</td>
              <td title="${tx("Before")} ${m.base.toFixed(digits)} ${unit}">${fmtDelta(m.delta,digits)}</td>
            </tr>`).join('')}</tbody>
          </table>
          ${funcRows.length ? `<details class="report-details">
            <summary>${tx("Area by use, m²")}</summary>
            <table class="table balance">
              <thead><tr><th>${tx("Rooms")}</th><th>${tx("Before")}</th><th>${tx("After")}</th><th>Δ</th></tr></thead>
              <tbody>${funcRows.map(([fn,m])=>`<tr>
                <td title="${esc(fn)}">${esc(FUNCTION_LABELS[fn] ?? fn)}</td>
                <td>${m.base.toFixed(2)}</td><td>${m.head.toFixed(2)}</td><td>${fmtDelta(m.delta,2)}</td>
              </tr>`).join('')}</tbody>
            </table>
          </details>` : ''}
          ${coverage ? `<details class="report-details">
            <summary>${tx("Area breakdown")}</summary>
            <p>${tx("By assigned zone")} ${coverage.explicitM2.head.toFixed(1)} ${tx("m², including commercial")} ${coverage.commercialM2.head.toFixed(1)} ${tx("m².")}
              ${tx("Estimated by room use")} ${coverage.inferredM2.head.toFixed(1)} ${tx("m².")}
              ${tx("Unclassified")} ${coverage.unclassifiedM2.head.toFixed(1)} ${tx("m².")}
              ${tx("Conflicting zones")} ${coverage.conflictingM2.head.toFixed(1)} ${tx("m².")}</p>
            <p class="meta">${tx("Zone takes precedence over room use. K1 is the residential share of GFA. Regulatory and saleable areas require project-specific rules.")}</p>
          </details>` : ''}
          ${roomReview(detail.roomChanges,slug,mrNumber)}
          <details class="report-details"><summary>${tx("Element count by type")}</summary>
          <table class="table balance"><thead><tr><th>${tx("Type")}</th><th>${tx("Before")}</th><th>${tx("After")}</th><th>Δ</th></tr></thead>
          <tbody>${Object.entries(tep.entityCountsByType).map(([name,v]) =>
            `<tr><td>${esc(name)}</td><td>${v.base}</td><td>${v.head}</td><td>${fmtDelta(v.delta,0)}</td></tr>`).join('')}</tbody></table></details>
          <details class="report-details" id="mr-drafting-preview">
            <summary>${tx("Floor drawing")}</summary>
            <div id="mr-drafting-body" class="floor-preview">${tx("Click to load drawing…")}</div>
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
          box.textContent = tx("No floors found.");
          return;
        }
        const sel = document.createElement('select');
        sel.className = 'select';
        for (const l of levels) sel.add(new Option(`${l.name} (${l.z.toFixed(2)} ${tx("m)")}`, l.id));
        const imgWrap = document.createElement('div');
        imgWrap.style.marginTop = '8px';
        const params = new URLSearchParams({ style: 'drafting', expectedBaseCommit: detail.mr.baseCommit,
          expectedHeadCommit: detail.mr.headCommit, expectedMode: detail.evaluationMode });
        if (draft) params.set('expectedDraftRevision', String(detail.draftRevision));
        const draw = () => {
          const url = `/factory/api/v1/repos/${encSlug}/mrs/${mrNumber}/storeys/${encodeURIComponent(sel.value)}/svg?${params}`;
          imgWrap.innerHTML = `<a href="${url}" target="_blank" rel="noreferrer"><img src="${url}" alt="${tx("Drawing")} ${esc(sel.selectedOptions[0]?.text ?? '')}" style="width:100%;" /></a>`;
          imgWrap.querySelector('img')!.onerror = () => { imgWrap.textContent = tx("Plan unavailable. Refresh the comparison."); };
        };
        sel.onchange = draw;
        box.replaceChildren(sel, imgWrap);
        draw();
      } catch (err) {
        box.textContent = `${tx("Could not load drawing")}: ${String(err)}`;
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
            <h2>${tx("Comments")}</h2>
            <button id="new-note" class="btn btn-sm" aria-controls="note-form" aria-expanded="false">${tx("Add comment")}</button>
          </div>
          <div id="note-form" hidden>
          <div style="display:grid;grid-template-columns:1fr auto;gap:8px;margin-bottom:8px;">
            <input class="input" id="ov-nt-title" placeholder="${tx("Subject")}" />
            <select class="select" id="ov-nt-sev" style="width:140px;">
              <option value="info">${tx("Info")}</option>
              <option value="suggestion">${tx("Suggestion")}</option>
              <option value="warning">${tx("Warning")}</option>
              <option value="blocker">${tx("Blocking")}</option>
            </select>
          </div>
          <textarea class="textarea" id="ov-nt-body" placeholder="${tx("Describe the issue. To pin it to the model, open the 3D tab.")}" style="min-height:58px;margin-bottom:8px;"></textarea>
          <div class="actions-row" style="justify-content:flex-end;">
            <button class="btn btn-sm btn-primary" id="ov-nt-submit">${tx("Add comment")}</button>
          </div>
        </div>
          <div class="actions-row filters">
            <button class="filter-chip" data-tf="all">${tx("All")} (${detail.threads.length})</button>
            <button class="filter-chip" data-tf="open">${tx("Open comments")} (${counts(t=>t.status==='open')})</button>
            <button class="filter-chip" data-tf="blocker">${tx("Critical")} (${counts(blocker)})</button>
            <button class="filter-chip" data-tf="bots">${tx("Automated")} (${counts(t=>t.source!=='human')})</button>
            <button class="filter-chip active" data-tf="human">${tx("Reviewers")} (${counts(t=>t.source==='human')})</button>
          </div>
          <div id="ov-threads-list"></div>
        </section>

        <aside class="properties">
          <div class="section-title"><h2>${tx("Checks")}</h2><a href="${mrHrefBase}/pipelines">${tx("History")}</a></div>
          ${run && !runIsCurrent ? `<p class="meta">${tx("These results refer to an earlier version.")}</p>` : ''}
          ${run ? gates.map(g=>`<a class="stage-link" title="${esc(g.summary)}"
            href="${mrHrefBase}/pipelines?run=${encodeURIComponent(run.id)}&amp;stage=${encodeURIComponent(g.id)}">
            ${esc(shortGateName(g.id,g.name))} ${gateStatusBadge(g.status)}</a>`).join(''):`<p class="meta">${tx("No runs")}</p>`}
        </aside>
      </div>
    `;
    const addNote = bodyEl.querySelector<HTMLButtonElement>('#new-note')!;
    const form = bodyEl.querySelector<HTMLElement>('#note-form')!;
    addNote.onclick = () => {
      form.hidden = !form.hidden;
      addNote.setAttribute('aria-expanded', String(!form.hidden));
      addNote.textContent = form.hidden ? tx("Add comment") : tx("Collapse");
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
        listEl.innerHTML = `<div style="color:var(--text-muted);font-size:13px;">${tx("No comments match this filter.")}</div>`;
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
        ctx.toast(tx("Enter a subject and comment"), true);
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
        ctx.toast(tx("Comment added"));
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
    bodyEl.innerHTML = `<div class="card">${tx("Loading pipeline history for MR !")}${mrNumber}…</div>`;
    let runs: GateRunRecord[] = [];
    try {
      runs = await api.listMrPipelines(slug, mrNumber, 20);
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">${tx("Could not load pipelines")}: ${esc(String(err))}</div>`;
      return;
    }
    if (disposed) return;

    const note = repoDetail.automaticChecks ? '' : `<p class="meta">${tx("Run checks manually on commits. Results do not block merging.")}</p>`;
    if (runs.length === 0) {
      bodyEl.innerHTML = note + `<p>${tx("No checks yet.")}</p>`;
      return;
    }

    const previous = dirty || runs[0].headCommit !== detail.mr.headCommit || runs[0].baseCommit !== detail.mr.baseCommit;
    const warning = previous ? `<p class="blocked">${tx("The latest check is for another version.")}</p>` : '';
    bodyEl.innerHTML = note + warning + `<div id="mr-pipelines-wrap" style="display:flex;flex-direction:column;gap:12px;"></div>`;
    const wrap = bodyEl.querySelector<HTMLElement>('#mr-pipelines-wrap')!;

    const selectedRun = query?.get('run');
    if (selectedRun && !runs.some(r=>r.id===selectedRun)) {
      wrap.innerHTML = `<p class="meta">${tx("This run is missing from the recent checks for this MR.")}</p>`;
    }
    runs.forEach((run, idx) => {
      const card = createPipelineCard({
        automaticChecks: repoDetail.automaticChecks,
        slug,
        run,
        runNumberLabel: `${tx("Run")} #${runs.length - idx}${idx === 0 ? ` (${tx("latest)")}` : ''}`,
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
          ctx.toast(tx("Pipeline finished"));
          if (selectedRun) ctx.navigate(mrHrefBase+'/pipelines');
          else await renderInner('pipelines');
        },
        onWaive: detail.mr.status === 'open'
          ? async (ruleCode, entityId) => {
              const reason = window.prompt(
                `${tx("Reason for waiving")} ${ruleCode}${entityId ? ` (${entityId})` : ''}:`,
                tx("Approved by project lead"),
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
                ctx.toast(`${tx("Waiver for rule")} ${ruleCode} ${tx("added")}`);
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
            ${tx("All")} (${added.length + modified.length + deleted.length})
          </button>
          <button class="filter-chip" data-df="added">+ ${tx("Added")} (${added.length})</button>
          <button class="filter-chip" data-df="modified">~ ${tx("Modified")} (${modified.length})</button>
          <button class="filter-chip" data-df="deleted">- ${tx("Removed")} (${deleted.length})</button>
        </div>
        <input class="input" id="diff-search" placeholder="${tx("Search by ID, name or type…")}" style="max-width:300px;" />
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
                  <span class="badge badge-pass">+ ${tx("Added")}</span>
                  <b style="margin-left:6px;">${esc(a.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(a.id)} (${esc(a.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: a.id })}">${tx("Show in 3D")}</a>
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
                  <span class="badge badge-warn">~ ${tx("Modified")}</span>
                  <b style="margin-left:6px;">${esc(m.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(m.id)} (${esc(m.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: m.id })}">${tx("Show in 3D")}</a>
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
                  <span class="badge badge-fail">- ${tx("Removed")}</span>
                  <b style="margin-left:6px;">${esc(d.name)}</b>
                  <span class="mono" style="margin-left:8px;color:var(--text-faint);">${esc(d.id)} (${esc(d.entityType)})</span>
                </div>
                <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: d.id })}">${tx("Show in 3D")}</a>
              </div>
            </div>
          `);
        }
      }

      listEl.innerHTML =
        parts.length > 0 ? parts.join('') : `<div class="card">${tx("No matching changes.")}</div>`;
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
    bodyEl.innerHTML = `<div class="card">${tx("Loading penetration requests for MR !")}${mrNumber}…</div>`;
    let tasks: OpeningTaskRecord[] = [];
    try {
      tasks = await api.listOpeningTasks(slug, mrNumber);
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">${tx("Could not load requests")}: ${esc(String(err))}</div>`;
      return;
    }
    if (disposed || !bodyEl.isConnected) return;

    const taskStatusBadge = (st: OpeningTaskStatus): string => {
      if (st === 'approved') return `<span class="badge badge-info">${tx("Approved")}</span>`;
      if (st === 'obsolete') return `<span class="badge badge-muted">${tx("Outdated")}</span>`;
      if (st === 'applied') return `<span class="badge badge-pass">${tx("Cut")}</span>`;
      if (st === 'rejected') return `<span class="badge badge-fail">${tx("Rejected")}</span>`;
      return `<span class="badge badge-warn">${tx("In review")}</span>`;
    };

    const approvedCount = tasks.filter((t) => t.status === 'approved').length;
    bodyEl.innerHTML = `
      <div class="actions-row" style="justify-content:space-between;margin-bottom:12px;gap:8px;flex-wrap:wrap;">
        <div class="meta">${tx("Penetration requests come from clashes between building services and walls or slabs.")} ${detail.sourceDirty.isDirty ? tx("Commit the branch draft first.") : ''}</div>
        <div class="actions-row" style="gap:8px;">
          ${detail.mr.status === 'open' ? `<button class="btn" id="ot-generate">${tx("Generate from clashes")}</button>` : ''}
          ${
            detail.mr.status === 'open'
              ? `<button class="btn btn-primary" id="ot-apply" ${approvedCount > 0 && !detail.sourceDirty.isDirty ? '' : 'disabled'}>${tx("Cut approved openings")} (${approvedCount})</button>`
              : ''
          }
        </div>
      </div>
      ${
        tasks.length === 0
          ? `<div class="card">${tx("No requests yet. Choose “Generate from clashes”.")}</div>`
          : `<div class="table-wrap">
               <table class="table">
                 <thead>
                   <tr>
                     <th>${tx("Status")}</th>
                     <th>${tx("System")} × ${tx("Host")}</th>
                     <th>${tx("Size (W")}×${tx("H)")}</th>
                     <th>${tx("Coordinates")} [x, y, z]</th>
                     <th>3D / ${tx("Decision")}</th>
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
                       <td class="mono">${t.widthM.toFixed(2)} × ${t.heightM.toFixed(2)} ${tx("m")}</td>
                       <td class="mono">[${t.point.map((n) => n.toFixed(2)).join(', ')}]</td>
                       <td>
                         <div class="actions-row" style="gap:4px;">
                           <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                             point: t.point,
                             entityIds: [t.mepEntityId, t.hostEntityId],
                           })}">${tx("View in 3D")}</a>
                           ${
                             detail.mr.status === 'open' && t.status !== 'applied' && t.status !== 'obsolete'
                               ? `<button class="btn btn-sm" data-ot-decide="${esc(t.id)}" data-ot-status="approved">${tx("Approve")}</button>
                                  <button class="btn btn-sm quiet" data-ot-decide="${esc(t.id)}" data-ot-status="rejected">${tx("Reject")}</button>`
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
        ctx.toast(`${tx("Current requests")}: ${res.filter(t => t.status !== 'obsolete' && t.status !== 'applied').length}`);
        await renderInner('openings');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    bodyEl.querySelector('#ot-apply')?.addEventListener('click', async () => {
      try {
        invalidatePlanCache(slug, mrNumber);
        const res = await api.applyOpeningTasks(slug, mrNumber, { actor: 'konstr-ui', commit: true });
        ctx.toast(`${tx("Openings cut")}: ${res.appliedCount}`);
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
        ${tx("Three-way merge conflicts found. Resolve each entity, then merge into")} ${esc(detail.mr.targetBranch)}.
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
              <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: c.entityId })}">${tx("View in 3D")}</a>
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
              <option value="">-- ${tx("Choose resolution")} --</option>
              <option value="takeOurs" ${conflictChoices[c.entityId] === 'takeOurs' ? 'selected' : ''}>${tx("Keep target (ours)")}</option>
              <option value="takeTheirs" ${conflictChoices[c.entityId] === 'takeTheirs' ? 'selected' : ''}>${tx("Use source (theirs)")}</option>
              <option value="delete" ${conflictChoices[c.entityId] === 'delete' ? 'selected' : ''}>${tx("Delete entity")}</option>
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
    bodyEl.innerHTML = `<div class="card">${tx("Loading verified package…")}</div>`;
    const run = detail.latestGateRun;
    let persistedArtifacts: BuildArtifactRecord[] = [];
    try {
      if (run) persistedArtifacts = await api.listRepoArtifacts(slug, { mrNumber, gateRunId: run.id, limit: 500 });
    } catch (err) {
      if (disposed) return;
      bodyEl.innerHTML = `<div class="card">${tx("Could not load artifacts")} — ${esc(String(err))}</div>`;
      return;
    }
    if (disposed || !bodyEl.isConnected) return;
    const manifest = persistedArtifacts.find(a => a.kind === 'manifest');
    const info = run?.gates.find(g => g.id === 'schema')?.details as { treeHash?: string; evaluationMode?: string } | undefined;
    const stale = run && (run.baseCommit !== detail.mr.baseCommit || run.headCommit !== detail.mr.headCommit);
    const mode = modeNames[info?.evaluationMode ?? ''] ?? tx("Saved build");

    bodyEl.innerHTML = `
      <div class="table-wrap" style="margin-bottom:14px;">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:10px;">
          <div>
            <h3 style="margin:0;font-size:15.5px;">${esc(mode)} · MR !${mrNumber}</h3>
            <p style="margin:3px 0 0;font-size:12.5px;color:var(--text-muted);">
              ${run ? `${gateStatusBadge(run.overallStatus)} · ${fmtDate(run.createdAtMs)} · ${esc(run.baseCommit.slice(0,8))} ← ${esc(run.headCommit.slice(0,8))}` : tx("No checks run yet")}
              ${info?.treeHash ? ` · ${tx("Tree")} <code title="${esc(info.treeHash)}">${esc(info.treeHash.slice(0,12))}</code>` : ''}
              ${stale ? `<br><strong>${tx("Branches have changed. Run checks again before delivery.")}</strong>` : ''}
              ${run?.overallStatus === 'fail' ? `<br><strong>${tx("Checks failed. Use this package to review the findings.")}</strong>` : ''}
            </p>
          </div>
          <div class="actions-row" style="gap:6px;">
            <a class="btn btn-sm" href="#/repos/${encSlug}/artifacts">${tx("All project artifacts →")}</a>
            <button class="btn btn-sm" id="mr-build-artifacts">${tx("Check and rebuild")}</button>
            ${packageButton(manifest)}
          </div>
        </div>
        ${
          persistedArtifacts.length === 0
            ? `<div style="color:var(--text-muted);font-size:13px;">${tx("No saved artifacts yet for this run. Refresh or run checks again.")}</div>`
            : `<table class="table">
                 <thead>
                   <tr>
                     <th>${tx("Type")}</th>
                     <th>${tx("File")}</th>
                     <th>${tx("Size")}</th>
                     <th>SHA-256</th>
                     <th>${tx("Date")}</th>
                     <th>${tx("Download")}</th>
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
                         <a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" download="${esc(a.filename)}">${tx("Download")}</a>
                       </td>
                     </tr>
                   `,
                     )
                     .join('')}
                 </tbody>
               </table>`
        }
      </div>

      <a class="btn btn-sm" href="${mrHrefBase}/pipelines">${tx("All runs and artifacts →")}</a>
    `;
    bindPackages(bodyEl, slug, persistedArtifacts, msg => ctx.toast(msg, true));
    bodyEl.querySelector('#mr-build-artifacts')?.addEventListener('click', async () => {
      try {
        await api.checkMr(slug, mrNumber);
        ctx.toast(tx("Checks complete, package updated"));
        await renderInner('artifacts');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    return;
  }

  // ================= TAB 6: LAZY 3D REVIEW =================
  if (empty && !target && !hasConflicts) {
    bodyEl.innerHTML = `<section class="review-empty"><h2>${tx("No differences")}</h2>
      <p>${detail.mr.baseCommit === detail.mr.headCommit ? tx("Both branches point to the same commit.") : tx("The models are identical.")}</p>
      ${detail.sourceWorkspaceDocId ? `<p>${tx("Edit in Studio and refresh this page.")}</p>` : ''}</section>`;
    return;
  }
  bodyEl.innerHTML = `<div class="card">${tx("Loading geometry for both versions…")}</div>`;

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
      bodyEl.innerHTML = `<div class="card">${tx("Could not load 3D geometry")}: ${esc(String(err))}</div>`;
      return;
    }
  }
  if (disposed) return;

  bodyEl.innerHTML = `
    <div class="mr-workspace">
      <div class="viewport-panel">
        <div class="viewport-toolbar">
          <div class="actions-row" style="gap:4px;">
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'diff' ? 'btn-primary' : ''}" data-vmode="diff">${tx("Changes")}</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'head' ? 'btn-primary' : ''}" data-vmode="head">${tx("After")}</button>
            <button class="btn btn-sm ${(viewMode as DiffViewMode) === 'base' ? 'btn-primary' : ''}" data-vmode="base">${tx("Before")}</button>
          </div>
          <div class="actions-row" style="gap:10px;font-size:12px;">
            <button class="btn btn-sm" id="btn-changes">${tx("Fit changes")}</button>
            <button class="btn btn-sm" id="btn-fit">${tx("Fit building")}</button>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-ghost" ${showGhost ? 'checked' : ''} /> ${tx("Ghost original")}
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-context" ${showContext ? 'checked' : ''} /> ${tx("Context")}
            </label>
            <label style="display:flex;align-items:center;gap:4px;cursor:pointer;">
              <input type="checkbox" id="chk-pins" ${showPins ? 'checked' : ''} /> ${tx("Pins")}
            </label>
          </div>
          <details class="view-tools"><summary class="btn btn-sm">${tx("Filters and section")}</summary>
          <div class="actions-row" style="gap:6px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="arch" checked /> ${tx("Architecture")}</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="struct" checked /> ${tx("Structure")}</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="mep" checked /> ${tx("MEP")}</label>
            <label style="display:flex;align-items:center;gap:3px;cursor:pointer;"><input type="checkbox" data-disc="spaces" checked /> ${tx("Rooms")}</label>
          </div>
          <div class="actions-row" style="gap:6px;font-size:12px;">
            <label style="display:flex;align-items:center;gap:4px;">
              <input type="checkbox" id="chk-clip" /> ${tx("Section")}
            </label>
            <select class="select" id="clip-axis" aria-label="${tx("Section axis")}" style="width:auto;min-width:48px;padding:2px 6px;">
              <option value="z" selected>Z</option>
              <option value="x">X</option>
              <option value="y">Y</option>
            </select>
            <input type="range" id="clip-slider" min="0" max="15" step="0.1" value="8" style="width:90px;" disabled />
            <span id="clip-val" class="mono" style="min-width:40px;">${tx("off")}</span>
          </div></details><div class="actions-row">
            <button class="btn btn-sm" id="btn-measure">${tx("Measure")}</button>
            <button class="btn btn-sm ${placePinActive ? 'btn-primary' : ''}" id="btn-place-pin">
              ${placePinActive ? tx("Pick a point…") : tx("Add pin")}
            </button>
          </div>
        </div>
        <div class="meta" id="vp-empty" hidden>${tx("These changes have no separate geometry. Showing the whole model.")}</div>
        <div class="viewport-stage" id="vp-stage">
          <div class="pin-layer" id="vp-pins"></div>
        </div>
        <div class="viewport-legend">
            <span data-assets role="status" style="max-width:230px;color:#92400e"></span>
            <span><i class="legend-dot" style="background:#16a34a;"></i>${tx("Added")} (${detail.diff.summary.added})</span>
            <span><i class="legend-dot" style="background:#f59e0b;"></i>${tx("Modified")} (${detail.diff.summary.modified})</span>
            <span><i class="legend-dot" style="background:#6366f1;"></i>${tx("Original (ghost)")}</span>
            <span><i class="legend-dot" style="background:#ef4444;"></i>${tx("Removed")} (${detail.diff.summary.deleted})</span>
            <span id="vp-inspect" class="mono" style="margin-left:auto;color:var(--text-muted);"></span>
        </div>
      </div>

      <div class="sidebar-panel">
        <div class="tabs" style="margin:0;padding:0 12px;background:var(--surface-muted);">
          <button class="tab-btn" data-stab="diff">${tx("Changes")}</button>
          <button class="tab-btn" data-stab="threads">${tx("Comments")} (${detail.threads.length})</button>
          ${
            hasConflicts
              ? `<button class="tab-btn" data-stab="conflicts" style="color:var(--red);">
                   ${tx("Conflicts")} (${detail.mergeCheck.conflicts.length})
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
    bodyEl.innerHTML = `<p>${tx("Could not open 3D view.")} ${esc(String(error))}</p><a href="${mrHrefBase}/diff">${tx("Open changes")}</a>`;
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
      clipVal.textContent = `${val.toFixed(1)} ${tx("m")}`;
    } else {
      vp.setClip(clipAxisEl.value as ClipAxis, null);
      clipVal.textContent = tx("off");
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
    <summary>${tx("Add comment")}</summary>
    <div class="actions-row" id="nt-anchor" hidden>
      <span class="mono"></span>
      <button class="btn btn-sm" id="nt-clear-pin">${tx("Remove pin")}</button>
    </div>
    <input class="input" id="nt-title" aria-label="${tx("Subject")}" placeholder="${tx("Subject")}" />
    <textarea class="textarea" id="nt-body" aria-label="${tx("Comment details")}" placeholder="${tx("Describe the issue")}"></textarea>
    <div class="actions-row">
      <select class="select" aria-label="${tx("Severity")}" id="nt-sev">
        <option value="info">${tx("Info")}</option>
        <option value="suggestion">${tx("Suggestion")}</option>
        <option value="warning">${tx("Warning")}</option>
        <option value="blocker">${tx("Blocking")}</option>
      </select>
      <button class="btn btn-sm btn-primary" id="nt-submit">${tx("Add")}</button>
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
      ctx.toast(tx("Enter a subject and description"), true);
      return;
    }
    submitNote.disabled = true;
    try {
      await api.createThread(slug, mrNumber, {
        title, body: text, author: 'reviewer', severity,
        anchor: pendingAnchor ?? { entityIds: [] },
      });
      ctx.toast(tx("Comment added"));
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
      const typeNames: Record<string,string> = { MepNode:tx("Nodes"), MepSegment:tx("Segments"), Space:tx("Rooms"),
        Wall:tx("Walls"), Slab:tx("Slabs"), Opening:tx("Openings"), MepSystem:tx("Systems"), FamilyInstance:tx("Equipment") };
      sbody.innerHTML = `<select class="select" aria-label="${tx("Change type")}" style="margin-bottom:6px">
        <option value="">${tx("All types")}</option>${[...types].map(([type,n]) =>
          `<option value="${esc(type)}">${esc(typeNames[type] ?? type)} · ${n}</option>`).join('')}</select>
        <input class="input" type="search" aria-label="${tx("Search changes")}" placeholder="${tx("Name, type or ID")}" />
        <div class="change-summary meta"></div><div class="change-rows"></div>
        <a class="view-link" href="${mrHrefBase}/diff">${tx("All field changes →")}</a>`;
      const search = sbody.querySelector('input')!;
      const filter = sbody.querySelector('select')!;
      const list = sbody.querySelector<HTMLElement>('.change-rows')!;
      const summary = sbody.querySelector<HTMLElement>('.change-summary')!;
      const draw = (limit = 80) => {
        const q = search.value.toLowerCase().trim();
        const matches = items.filter(({item}) => (!filter.value || item.entityType === filter.value) &&
          (!q || [item.name, item.entityType, item.id].some(value => value.toLowerCase().includes(q))));
        summary.textContent = matches.length ? `${tx("Showing")} ${Math.min(limit, matches.length)} ${tx("of")} ${matches.length}` : tx("No matches");
        list.innerHTML = matches.slice(0,limit).map(({item,kind,symbol}) => {
          const visible = vp.hasGeometry(item.id);
          return `<button class="change-row ${kind}" data-fly-entity="${esc(item.id)}" ${visible ? '' : 'disabled'}>
            <b>${symbol}</b><span>${esc(item.name || item.id)}<small>${esc(item.entityType)} · ${esc(item.id)}${visible ? '' : ` · ${tx("no geometry")}`}</small></span></button>`;
        }).join('') + (matches.length > limit ? `<button class="btn btn-sm" data-next>${tx("More changes")}</button>` : '');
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
        ${tx("Resolve every conflict before merging.")}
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
            <option value="">-- ${tx("Choose resolution")} --</option>
            <option value="takeOurs" ${conflictChoices[c.entityId] === 'takeOurs' ? 'selected' : ''}>${tx("Keep target (ours)")}</option>
            <option value="takeTheirs" ${conflictChoices[c.entityId] === 'takeTheirs' ? 'selected' : ''}>${tx("Use source (theirs)")}</option>
            <option value="delete" ${conflictChoices[c.entityId] === 'delete' ? 'selected' : ''}>${tx("Delete entity")}</option>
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
      placeBtn.textContent = tx("Add pin");
      vp.setPlacePinMode(false);
    }
    measureBtn.classList.toggle('btn-primary', measureActive);
    inspectEl.textContent = measureActive ? tx("Pick the first point in 3D…") : '';
    vp.setMeasureMode(measureActive, (res) => {
      if (res.points.length === 1) {
        inspectEl.textContent = `${tx("P1")} [${res.points[0].join(', ')}] — ${tx("pick the second point…")}`;
      } else if (res.dist3d !== undefined) {
        inspectEl.textContent = `L=${res.dist3d.toFixed(3)} ${tx("m (ΔXY")}=${res.distXY?.toFixed(3)} ${tx("m, ΔZ")}=${res.distZ?.toFixed(3)} ${tx("m)")}`;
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
    placeBtn.textContent = placePinActive ? tx("Pick a point…") : tx("Add pin");
    vp.setPlacePinMode(placePinActive, (point, entityId) => {
      pendingAnchor = {
        point,
        entityIds: entityId ? [entityId] : [],
      };
      placePinActive = false;
      placeBtn.classList.remove('btn-primary');
      placeBtn.textContent = tx("Add pin");
      vp.setPlacePinMode(false);
      sidebar3dTab = 'threads';
      renderSidebar();
      anchorInfo.querySelector('span')!.textContent = `[${point.join(', ')}] ${tx("m")}`;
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
