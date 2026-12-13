import {
  api,
  studioUrl,
  type CommitDetailResponse,
  type ConflictChoice,
  type GateResult,
  type MrDetailResponse,
  type Point3,
  type RenderPlan,
  type ReviewSeverity,
  type ReviewThreadRecord,
} from '../api';
import { DiffViewport, type DiffViewMode, type ViewportPin } from '../viewer/diffViewport';
import type { PageContext } from './repos';

type SidebarTab = 'threads' | 'diff' | 'conflicts' | 'artifacts';

function esc(s: string): string {
  return s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function fmtDelta(v: number, digits = 1): string {
  const sign = v > 0 ? '+' : '';
  return `${sign}${v.toFixed(digits)}`;
}

function deltaClass(v: number): string {
  if (v > 0.0005) return 'delta-pos';
  if (v < -0.0005) return 'delta-neg';
  return '';
}

function sourceLabel(src: string): string {
  switch (src) {
    case 'ciClash':
      return '💥 3D Коллизия';
    case 'ciStandard':
      return '📏 Стандарт';
    case 'aiReviewer':
      return '🤖 AI Critic';
    default:
      return '💬 Ревьювер';
  }
}

function severityBadge(sev: ReviewSeverity): string {
  if (sev === 'blocker') return `<span class="badge badge-fail">Blocker</span>`;
  if (sev === 'warning') return `<span class="badge badge-warn">Warning</span>`;
  if (sev === 'suggestion') return `<span class="badge badge-info">Suggestion</span>`;
  return `<span class="badge badge-muted">Info</span>`;
}

function gateIcon(status: string): string {
  if (status === 'pass') return '✅';
  if (status === 'warn') return '🟡';
  return '❌';
}

export async function renderMrPage(
  root: HTMLElement,
  slug: string,
  mrNumber: number,
  ctx: PageContext,
): Promise<() => void> {
  root.innerHTML = `<div class="card">Загрузка Merge Request !${mrNumber} и 3D-геометрии…</div>`;

  let detail: MrDetailResponse;
  let basePlan: RenderPlan;
  let headPlan: RenderPlan;
  let headCommitInfo: CommitDetailResponse;

  const refreshPlans = async () => {
    [basePlan, headPlan, headCommitInfo] = await Promise.all([
      api.getMrRenderPlan(slug, mrNumber, 'base'),
      api.getMrRenderPlan(slug, mrNumber, 'head'),
      api.getCommit(slug, detail.mr.headCommit),
    ]);
  };

  const loadAll = async () => {
    detail = await api.getMr(slug, mrNumber);
    await refreshPlans();
  };

  try {
    await loadAll();
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка загрузки MR: ${esc(String(err))}</div>`;
    return () => {};
  }

  let viewport: DiffViewport | null = null;
  let sidebarTab: SidebarTab = detail!.mergeCheck.conflicts.length > 0 ? 'conflicts' : 'threads';
  let viewMode: DiffViewMode = 'diff';
  let showGhost = true;
  let showContext = true;
  let showPins = true;
  let selectedThreadId: string | null = null;
  let placePinActive = false;
  let pendingAnchor: { point: Point3; entityIds: string[] } | null = null;
  const conflictChoices: Record<string, ConflictChoice> = {};

  const renderPage = () => {
    viewport?.dispose();
    viewport = null;

    ctx.setBreadcrumbs([
      { label: 'Объекты', href: '#/' },
      { label: detail.repo.name, href: `#/repos/${encodeURIComponent(slug)}` },
      { label: `MR !${detail.mr.number}` },
    ]);

    const openFixesCount = detail.threads.filter(
      (t) => t.status === 'open' && Boolean(t.suggestedIntent),
    ).length;

    const gates = detail.latestGateRun?.gates ?? [];
    const tep = detail.tepDiff;
    const isMerged = detail.mr.status === 'merged';
    const isClosed = detail.mr.status === 'closed';
    const hasConflicts = detail.mergeCheck.conflicts.length > 0;
    const allConflictsChosen = detail.mergeCheck.conflicts.every(
      (c) => conflictChoices[c.entityId] !== undefined,
    );
    const blockingGateFailed = gates.some((g) => g.blocking && g.status === 'fail');
    const blockingHumanThread = detail.threads.some(
      (t) => t.source === 'human' && t.status === 'open' && t.severity === 'blocker',
    );
    const mergeReady =
      detail.mr.status === 'open' &&
      !blockingGateFailed &&
      !blockingHumanThread &&
      (!hasConflicts || allConflictsChosen);

    root.innerHTML = `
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
          <a class="btn" href="${studioUrl(detail.sourceWorkspaceDocId)}" target="_blank" rel="noreferrer">
            Править ветку в 3D Studio ↗
          </a>
          ${
            !isMerged
              ? `<button class="btn" id="btn-toggle-status">
                   ${isClosed ? 'Переоткрыть MR' : 'Закрыть MR'}
                 </button>`
              : ''
          }
          ${
            detail.mr.status === 'open'
              ? `<button class="btn btn-emerald" id="btn-merge" ${mergeReady ? '' : 'disabled'} title="${esc(detail.mergeCheck.blockedReasons.join(' | '))}">
                   Merge в ${esc(detail.mr.targetBranch)}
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
               Закоммитьте их на странице ветки, чтобы обновить MR и разблокировать авто-фиксы.
             </div>`
          : ''
      }

      ${
        !isMerged && detail.mergeCheck.blockedReasons.length > 0
          ? `<div class="card" style="padding:10px 14px;margin-bottom:12px;background:var(--red-bg);border-color:#fecaca;color:#991b1b;font-size:13px;">
               <b>Причины блокировки merge:</b> ${detail.mergeCheck.blockedReasons.map(esc).join(' · ')}
             </div>`
          : ''
      }

      <div class="gates-strip">
        ${gates
          .map(
            (g: GateResult) => `
          <div class="gate-card ${g.status}">
            <div style="display:flex;justify-content:space-between;align-items:center;">
              <span style="font-weight:700;font-size:13px;">${gateIcon(g.status)} ${esc(g.name)}</span>
              <span class="badge ${g.status === 'pass' ? 'badge-pass' : g.status === 'warn' ? 'badge-warn' : 'badge-fail'}">
                ${g.status.toUpperCase()}
              </span>
            </div>
            <div style="font-size:12px;color:var(--text-muted);">${esc(g.summary)}</div>
          </div>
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
          <div class="label">Полезная жилая</div>
          <div class="val">${tep.residentialAreaM2.head.toFixed(1)} м²</div>
          <div class="delta ${deltaClass(tep.residentialAreaM2.delta)}">${fmtDelta(tep.residentialAreaM2.delta)} м²</div>
        </div>
        <div class="tep-kpi">
          <div class="label">МОП и коридоры</div>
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

      <div class="mr-workspace">
        <div class="viewport-panel">
          <div class="viewport-toolbar">
            <div class="actions-row" style="gap:4px;">
              <button class="btn btn-sm ${viewMode === 'diff' ? 'btn-primary' : ''}" data-vmode="diff">3D Diff</button>
              <button class="btn btn-sm ${viewMode === 'head' ? 'btn-primary' : ''}" data-vmode="head">Стало</button>
              <button class="btn btn-sm ${viewMode === 'base' ? 'btn-primary' : ''}" data-vmode="base">Было</button>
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
              <span><i class="legend-dot" style="background:#16a34a;"></i>Добавлено (${detail.diff.summary.added})</span>
              <span><i class="legend-dot" style="background:#f59e0b;"></i>Изменено (${detail.diff.summary.modified})</span>
              <span><i class="legend-dot" style="background:#6366f1;"></i>Было (призрак)</span>
              <span><i class="legend-dot" style="background:#ef4444;"></i>Удалено (${detail.diff.summary.deleted})</span>
            </div>
          </div>
        </div>

        <div class="sidebar-panel">
          <div class="tabs" style="margin:0;padding:0 12px;background:var(--surface-muted);">
            <button class="tab-btn ${sidebarTab === 'threads' ? 'active' : ''}" data-stab="threads">
              Замечания (${detail.threads.length})
            </button>
            <button class="tab-btn ${sidebarTab === 'diff' ? 'active' : ''}" data-stab="diff">
              Изменения (+${detail.diff.summary.added} ~${detail.diff.summary.modified} -${detail.diff.summary.deleted})
            </button>
            ${
              hasConflicts
                ? `<button class="tab-btn ${sidebarTab === 'conflicts' ? 'active' : ''}" data-stab="conflicts" style="color:var(--red);">
                     Конфликты (${detail.mergeCheck.conflicts.length})
                   </button>`
                : ''
            }
            <button class="tab-btn ${sidebarTab === 'artifacts' ? 'active' : ''}" data-stab="artifacts">
              Артефакты
            </button>
          </div>
          <div class="sidebar-body" id="sidebar-body"></div>
        </div>
      </div>
    `;

    // Initialize 3D viewport
    const stage = root.querySelector<HTMLElement>('#vp-stage')!;
    const pinLayer = root.querySelector<HTMLElement>('#vp-pins')!;
    const vp = new DiffViewport(stage, pinLayer);
    viewport = vp;
    vp.setSceneData(basePlan, headPlan, detail.diff);
    vp.setViewMode(viewMode);
    vp.setToggles({ showGhost, showContext, showPins });

    const zBounds = vp.getZBounds();
    const clipSlider = root.querySelector<HTMLInputElement>('#clip-slider')!;
    const clipChk = root.querySelector<HTMLInputElement>('#chk-clip')!;
    const clipVal = root.querySelector<HTMLElement>('#clip-val')!;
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

    vp.setPins(pins, (pin) => {
      selectedThreadId = pin.id;
      sidebarTab = 'threads';
      vp.flyTo(pin.point, null, pin.entityIds);
      renderSidebar();
      const card = root.querySelector<HTMLElement>(`[data-thread-id="${CSS.escape(pin.id)}"]`);
      card?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
    });

    // Toolbar controls
    root.querySelectorAll<HTMLButtonElement>('[data-vmode]').forEach((btn) => {
      btn.addEventListener('click', () => {
        viewMode = btn.dataset.vmode as DiffViewMode;
        vp.setViewMode(viewMode);
        root.querySelectorAll<HTMLButtonElement>('[data-vmode]').forEach((b) => {
          b.classList.toggle('btn-primary', b.dataset.vmode === viewMode);
        });
      });
    });

    root.querySelector<HTMLInputElement>('#chk-ghost')?.addEventListener('change', (e) => {
      showGhost = (e.target as HTMLInputElement).checked;
      vp.setToggles({ showGhost });
    });
    root.querySelector<HTMLInputElement>('#chk-context')?.addEventListener('change', (e) => {
      showContext = (e.target as HTMLInputElement).checked;
      vp.setToggles({ showContext });
    });
    root.querySelector<HTMLInputElement>('#chk-pins')?.addEventListener('change', (e) => {
      showPins = (e.target as HTMLInputElement).checked;
      vp.setToggles({ showPins });
    });
    root.querySelector('#btn-fit')?.addEventListener('click', () => vp.fitAll());

    const placeBtn = root.querySelector<HTMLButtonElement>('#btn-place-pin')!;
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
        sidebarTab = 'threads';
        renderSidebar();
        ctx.toast(`Пин привязан к [${point.join(', ')}]`);
      });
    });

    // Top actions
    root.querySelector('#btn-recheck')?.addEventListener('click', async () => {
      try {
        detail = await api.checkMr(slug, mrNumber);
        await refreshPlans();
        ctx.toast('Гейты CI + AI перепроверены');
        renderPage();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    root.querySelector('#btn-toggle-status')?.addEventListener('click', async () => {
      const nextStatus = detail.mr.status === 'closed' ? 'open' : 'closed';
      try {
        detail = await api.setMrStatus(slug, mrNumber, nextStatus);
        await refreshPlans();
        ctx.toast(nextStatus === 'closed' ? `MR !${mrNumber} закрыт` : `MR !${mrNumber} переоткрыт`);
        renderPage();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    root.querySelector('#btn-apply-all')?.addEventListener('click', async () => {
      try {
        detail = await api.applyAllFixes(slug, mrNumber);
        await refreshPlans();
        ctx.toast('Все AI-фиксы применены в ветку, гейты обновлены');
        renderPage();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    root.querySelector('#btn-merge')?.addEventListener('click', async () => {
      try {
        const res = await api.mergeMr(slug, mrNumber, {
          author: 'gip-lead',
          conflictResolutions: conflictChoices,
        });
        detail = res.detail;
        await refreshPlans();
        ctx.toast(`MR !${mrNumber} успешно слит в ${detail.mr.targetBranch}!`);
        renderPage();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    root.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((btn) => {
      btn.addEventListener('click', () => {
        sidebarTab = btn.dataset.stab as SidebarTab;
        root.querySelectorAll<HTMLButtonElement>('[data-stab]').forEach((b) => {
          b.classList.toggle('active', b.dataset.stab === sidebarTab);
        });
        renderSidebar();
      });
    });

    const renderSidebar = () => {
      const body = root.querySelector<HTMLElement>('#sidebar-body')!;
      if (sidebarTab === 'threads') renderThreadsTab(body);
      if (sidebarTab === 'diff') renderDiffTab(body);
      if (sidebarTab === 'conflicts') renderConflictsTab(body);
      if (sidebarTab === 'artifacts') renderArtifactsTab(body);
    };

    const renderThreadsTab = (body: HTMLElement) => {
      body.innerHTML = `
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

        ${detail.threads
          .map(
            (t: ReviewThreadRecord) => `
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
                    ? `<button class="btn btn-sm" data-focus-thread="${esc(t.id)}">🎯 3D</button>`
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
              t.status === 'open' && t.suggestedIntent && !isMerged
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
        `,
          )
          .join('')}
      `;

      body.querySelector('#nt-clear-pin')?.addEventListener('click', () => {
        pendingAnchor = null;
        renderSidebar();
      });

      body.querySelector('#nt-submit')?.addEventListener('click', async () => {
        const title = (body.querySelector<HTMLInputElement>('#nt-title')?.value ?? '').trim();
        const text = (body.querySelector<HTMLTextAreaElement>('#nt-body')?.value ?? '').trim();
        const sev = (body.querySelector<HTMLSelectElement>('#nt-sev')?.value ?? 'info') as ReviewSeverity;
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
          detail = await api.getMr(slug, mrNumber);
          ctx.toast('Замечание добавлено');
          renderPage();
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });

      body.querySelectorAll<HTMLButtonElement>('[data-focus-thread]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const t = detail.threads.find((th) => th.id === btn.dataset.focusThread);
          if (!t) return;
          selectedThreadId = t.id;
          viewport?.setActivePin(t.id);
          viewport?.flyTo(t.anchor.point, null, t.anchor.entityIds);
          renderSidebar();
        });
      });

      body.querySelectorAll<HTMLButtonElement>('[data-resolve-thread]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const tid = btn.dataset.resolveThread ?? '';
          const resolved = btn.dataset.resolved === '1';
          try {
            await api.resolveThread(slug, mrNumber, tid, resolved);
            detail = await api.getMr(slug, mrNumber);
            renderPage();
          } catch (err) {
            ctx.toast(String(err), true);
          }
        });
      });

      body.querySelectorAll<HTMLButtonElement>('[data-fix-thread]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const tid = btn.dataset.fixThread ?? '';
          try {
            detail = await api.applyThreadFix(slug, mrNumber, tid);
            await refreshPlans();
            ctx.toast('Авто-фикс применён и проверен гейтами');
            renderPage();
          } catch (err) {
            ctx.toast(String(err), true);
          }
        });
      });

      body.querySelectorAll<HTMLButtonElement>('[data-reply-btn]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const tid = btn.dataset.replyBtn ?? '';
          const inp = body.querySelector<HTMLInputElement>(`[data-reply-input="${CSS.escape(tid)}"]`);
          const text = (inp?.value ?? '').trim();
          if (!text) return;
          try {
            await api.addComment(slug, mrNumber, tid, { body: text, author: 'reviewer' });
            detail = await api.getMr(slug, mrNumber);
            renderSidebar();
          } catch (err) {
            ctx.toast(String(err), true);
          }
        });
      });
    };

    const renderDiffTab = (body: HTMLElement) => {
      const { added, modified, deleted } = detail.diff;
      body.innerHTML = `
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

      body.querySelectorAll<HTMLElement>('[data-fly-entity]').forEach((card) => {
        card.addEventListener('click', () => {
          const eid = card.dataset.flyEntity ?? '';
          const item =
            detail.diff.added.find((x) => x.id === eid) ??
            detail.diff.modified.find((x) => x.id === eid) ??
            detail.diff.deleted.find((x) => x.id === eid);
          viewport?.flyTo(null, item?.aabb, [eid]);
        });
      });
    };

    const renderConflictsTab = (body: HTMLElement) => {
      body.innerHTML = `
        <div class="card" style="background:var(--amber-bg);border-color:#fde68a;font-size:12.5px;">
          Обнаружены конфликты 3-way merge на уровне сущностей. Выберите вариант для каждого элемента и выполните merge.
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
            <div style="display:grid;grid-template-columns:1fr 1fr;gap:6px;margin-bottom:8px;">
              <div style="background:var(--surface-muted);padding:6px;border-radius:6px;font-size:11px;">
                <div style="font-weight:700;">Target (${esc(detail.mr.targetBranch)})</div>
                <pre class="mono" style="margin:4px 0 0;white-space:pre-wrap;max-height:110px;overflow:auto;">${esc(JSON.stringify(c.ours, null, 2))}</pre>
              </div>
              <div style="background:var(--surface-muted);padding:6px;border-radius:6px;font-size:11px;">
                <div style="font-weight:700;">Source (${esc(detail.mr.sourceBranch)})</div>
                <pre class="mono" style="margin:4px 0 0;white-space:pre-wrap;max-height:110px;overflow:auto;">${esc(JSON.stringify(c.theirs, null, 2))}</pre>
              </div>
            </div>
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

      body.querySelectorAll<HTMLSelectElement>('[data-conflict-choice]').forEach((sel) => {
        sel.addEventListener('change', () => {
          const eid = sel.dataset.conflictChoice ?? '';
          const val = sel.value as ConflictChoice | '';
          if (val) {
            conflictChoices[eid] = val;
          } else {
            delete conflictChoices[eid];
          }
          const mergeBtn = root.querySelector<HTMLButtonElement>('#btn-merge');
          if (mergeBtn) {
            const ok =
              detail.mr.status === 'open' &&
              !blockingGateFailed &&
              detail.mergeCheck.conflicts.every((c) => conflictChoices[c.entityId] !== undefined);
            mergeBtn.disabled = !ok;
          }
        });
      });
    };

    const renderArtifactsTab = (body: HTMLElement) => {
      const h = detail.mr.headCommit;
      const storeys = headCommitInfo.summary.buildings.flatMap((b) => b.storeys);
      body.innerHTML = `
        <div class="card">
          <div style="font-weight:700;margin-bottom:8px;">Выгрузка модели HEAD (${esc(h.slice(0, 8))})</div>
          <div class="actions-row">
            <a class="btn btn-sm btn-primary" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${h}/export.ifc">
              ⬇ Скачать IFC 4.3
            </a>
            <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${h}/export.glb">
              ⬇ Скачать GLB
            </a>
            <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${h}/quantities" target="_blank">
              📊 ТЭП JSON
            </a>
          </div>
        </div>
        <div class="card">
          <div style="font-weight:700;margin-bottom:8px;">2D-планы этажей (SVG)</div>
          <div style="display:flex;flex-direction:column;gap:6px;">
            ${storeys
              .map(
                (st) => `
              <div style="display:flex;justify-content:space-between;align-items:center;padding:6px 0;border-bottom:1px solid var(--border);">
                <div>
                  <b>${esc(st.name)}</b>
                  <span class="mono" style="font-size:11px;color:var(--text-faint);"> z=${st.elevation.toFixed(2)}м, h=${st.height.toFixed(2)}м</span>
                </div>
                <a class="btn btn-sm" href="/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${h}/storeys/${encodeURIComponent(st.id)}/svg" target="_blank">
                  Открыть SVG ↗
                </a>
              </div>
            `,
              )
              .join('')}
          </div>
        </div>
      `;
    };

    renderSidebar();
  };

  renderPage();

  return () => {
    viewport?.dispose();
    viewport = null;
  };
}
