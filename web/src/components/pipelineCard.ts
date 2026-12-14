import type { ClashReport, GateResult, GateRunRecord, NormFindingItem, NormsReport, Point3, RepoPipelineRun, ReviewSeverity } from '../api';
import {
  buildMr3dLink,
  deltaClass,
  esc,
  fmtDate,
  fmtDelta,
  gateIcon,
  gateStatusBadge,
  mrStatusBadge,
  severityBadge,
  shortGateName,
} from './format';

interface SchemaErrorItem {
  code?: string;
  entityId?: string | null;
  message?: string;
}

interface StandardFindingItem {
  ruleCode: string;
  severity: ReviewSeverity;
  title: string;
  message: string;
  entityIds: string[];
  point?: Point3 | null;
  storeyId?: string | null;
  introducedInMr: boolean;
  blocking: boolean;
}

interface AiNoteItem {
  discipline: string;
  severity: ReviewSeverity;
  title: string;
  body: string;
  entityIds: string[];
  point?: Point3 | null;
}

export interface PipelineCardOptions {
  automaticChecks: boolean;
  slug: string;
  run: GateRunRecord | RepoPipelineRun;
  runNumberLabel?: string;
  mrNumber: number;
  mrTitle?: string;
  mrStatus?: string;
  sourceBranch?: string;
  targetBranch?: string;
  defaultExpanded?: boolean;
  initialGateId?: string;
  canRerun?: boolean;
  onRerun?: (mrNumber: number) => Promise<void>;
  onWaive?: (ruleCode: string, entityId: string | null) => Promise<void>;
}

function isRepoRun(run: GateRunRecord | RepoPipelineRun): run is RepoPipelineRun {
  return 'mrNumber' in run;
}

function defaultSelectedGateId(gates: GateResult[], preferred?: string): string {
  if (preferred && gates.some((g) => g.id === preferred)) {
    return preferred;
  }
  const failed = gates.find((g) => g.status === 'fail');
  if (failed) return failed.id;
  const warned = gates.find((g) => g.status === 'warn');
  if (warned) return warned.id;
  return gates[0]?.id ?? '';
}

function renderGateJobDetails(
  slug: string,
  mrNumber: number,
  run: GateRunRecord,
  gate: GateResult,
  hasWaive: boolean,
): string {
  const details = (gate.details ?? {}) as Record<string, unknown>;

  if (gate.id === 'schema') {
    const errors = (Array.isArray(details['errors']) ? details['errors'] : []) as SchemaErrorItem[];
    const missing = Array.isArray(details.missingAssets) ? details.missingAssets : [];
    const resources = missing.length
      ? `<div class="card" style="background:var(--amber-bg);overflow-wrap:anywhere">
      Не найдены файлы по SHA-256. Загрузите их в библиотеку и повторите проверку.
      ${missing.map((hash) => `<div class="mono">${esc(String(hash))}</div>`).join('')}
    </div>`
      : '';
    if (errors.length === 0) {
      return resources;
    }
    return `
      ${resources}
      <table class="table">
        <thead>
          <tr>
            <th>Код ошибки</th>
            <th>Сущность</th>
            <th>Описание</th>
            <th>3D</th>
          </tr>
        </thead>
        <tbody>
          ${errors
            .map(
              (err) => `
            <tr>
              <td class="mono">${esc(String(err.code ?? 'SCHEMA_ERROR'))}</td>
              <td class="mono">${err.entityId ? esc(err.entityId) : '—'}</td>
              <td>${esc(String(err.message ?? ''))}</td>
              <td>
                ${
                  err.entityId
                    ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: err.entityId })}">В 3D</a>`
                    : '—'
                }
              </td>
            </tr>
          `,
            )
            .join('')}
        </tbody>
      </table>
    `;
  }

  if (gate.id === 'clashes') {
    const report = run.deltaClashes;
    const newClashes: ClashReport[] = Array.isArray(report?.newClashes) ? report.newClashes : [];
    const worsenedClashes: ClashReport[] = Array.isArray(report?.worsenedClashes) ? report.worsenedClashes : [];
    const resolvedCount = Array.isArray(report?.resolvedClashes) ? report.resolvedClashes.length : 0;
    const existingCount = Array.isArray(report?.existingClashes) ? report.existingClashes.length : 0;
    const activeClashes = [
      ...newClashes.map((c) => ({ c, label: 'Новая' })),
      ...worsenedClashes.map((c) => ({ c, label: 'Ухудшилась' })),
    ];

    return `
      <div class="actions-row" style="margin-bottom:10px;gap:8px;">
        <span class="badge ${newClashes.length > 0 ? 'badge-fail' : 'badge-pass'}">Новых: ${newClashes.length}</span>
        ${worsenedClashes.length > 0 ? `<span class="badge badge-fail">Ухудшилось: ${worsenedClashes.length}</span>` : ''}
        <span class="badge badge-info">Устранено: ${resolvedCount}</span>
        <span class="badge badge-muted">Уже были: ${existingCount}</span>
      </div>
      ${
        activeClashes.length === 0
          ? `<div class="job-ok-banner">Новых и ухудшившихся 3D-коллизий относительно целевой ветки не обнаружено.</div>`
          : `<table class="table">
               <thead>
                 <tr>
                   <th>Тип</th>
                   <th>Элементы</th>
                   <th>Проникновение</th>
                   <th>Координаты [x, y, z]</th>
                   <th>3D</th>
                 </tr>
               </thead>
               <tbody>
                 ${activeClashes
                   .map(
                     ({ c, label }) => `
                   <tr>
                     <td><span class="badge badge-fail">${esc(c.kind)} · ${label}</span></td>
                     <td class="mono">${esc(c.entityA)} × ${esc(c.entityB)}</td>
                     <td><b>${(c.penetrationM * 1000).toFixed(0)} мм</b> (${c.penetrationM.toFixed(3)} м)</td>
                     <td class="mono">[${c.point.map((p) => p.toFixed(2)).join(', ')}]</td>
                     <td>
                       <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                         point: c.point,
                         entityIds: [c.entityA, c.entityB],
                       })}">Показать в 3D</a>
                     </td>
                   </tr>
                 `,
                   )
                   .join('')}
               </tbody>
             </table>`
      }
    `;
  }

  if (gate.id === 'standards') {
    const findings = (Array.isArray(details['findings']) ? details['findings'] : []) as StandardFindingItem[];
    if (findings.length === 0) {
      return `
        <div class="job-ok-banner">
          Нарушений по настроенным правилам нет.
        </div>
      `;
    }
    return `
      <table class="table">
        <thead>
          <tr>
            <th>Статус</th>
            <th>Правило</th>
            <th>Нарушение / диагностика</th>
            <th>Сущности</th>
            <th>3D / Действия</th>
          </tr>
        </thead>
        <tbody>
          ${findings
            .map(
              (f) => `
            <tr>
              <td>
                <div class="actions-row" style="gap:4px;">
                  ${severityBadge(f.severity)}
                  ${f.blocking && f.severity !== 'blocker' ? `<span class="badge badge-fail">Блокирует</span>` : ''}
                </div>
              </td>
              <td class="mono">${esc(f.ruleCode)}</td>
              <td>
                <div style="font-weight:600;">${esc(f.title)}</div>
                <div style="font-size:12px;color:var(--text-muted);">${esc(f.message)}</div>
              </td>
              <td class="mono" style="font-size:11.5px;">${f.entityIds.map(esc).join(', ') || '—'}</td>
              <td>
                <div class="actions-row" style="gap:4px;">
                  ${
                    f.point || f.entityIds.length > 0
                      ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                          point: f.point,
                          entityIds: f.entityIds,
                        })}">В 3D</a>`
                      : '—'
                  }
                  ${
                    hasWaive
                      ? `<button class="btn btn-sm quiet" data-waive-rule="${esc(f.ruleCode)}" data-waive-entity="${esc(f.entityIds[0] ?? '')}">Исключить</button>`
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
  }

  if (gate.id === 'norms') {
    if (details.enabled === false) return '<div class="meta">Проверка отключена в стандартах проекта.</div>';
    const report = details['report'] as NormsReport | undefined;
    if (report?.overallStatus === 'notApplicable') return '<div class="meta">Нет применимых проверок для этой модели.</div>';
    const regressions = (Array.isArray(details['regressions']) ? details['regressions'] : []) as NormFindingItem[];
    const baseline = (Array.isArray(details['baselineFailures']) ? details['baselineFailures'] : []) as NormFindingItem[];
    const allFindings = report?.findings ?? [...regressions, ...baseline];
    const key = (f: NormFindingItem) => JSON.stringify([f.ruleCode, f.entityIds, f.measured, f.limit]);
    const regKeys = new Set(regressions.map(key));
    const waived = new Set(((details.waived ?? []) as NormFindingItem[]).map(key));
    const worsened = new Map(((details.worsened ?? []) as { before: NormFindingItem; after: NormFindingItem }[])
      .map(row => [key(row.after), row.before.measured]));
    const sun = report?.insolation;
    const site = sun?.worldSource === 'defaultMoscow' ? 'Координаты по умолчанию' : 'Участок';
    const location = sun && Number.isFinite(sun.latitudeDeg) && Number.isFinite(sun.longitudeDeg)
      ? ' · ' + site + ' ' + sun.latitudeDeg.toFixed(4) + '°, ' + sun.longitudeDeg.toFixed(4) + '°' : '';
    const method = report?.methodVersion ? ' · методика v' + report.methodVersion : '';

    return `
      ${
        report
          ? `<div class="meta">Предварительная проверка${esc(method + location)}</div>
             <div class="actions-row" style="margin-bottom:10px;gap:8px;flex-wrap:wrap;">
               <span class="badge badge-muted">Инсоляция: ${report.insolation?.windows?.length ?? 0} окон</span>
               <span class="badge badge-muted">КЕО: ${report.keo?.spaces?.length ?? 0} помещений</span>
               <span class="badge badge-muted">Пути эвакуации · проверено ${report.fire.checkedEgressSpaces} · без данных ${report.fire.uncheckedEgressSpaces ?? '—'}</span>
               <span class="badge badge-muted">Паркинг · зон ${report.parking.checkedZones} · рамп ${report.parking.checkedRamps}</span>
               <span class="badge ${regressions.length > 0 ? 'badge-fail' : 'badge-pass'}">Новых и ухудшившихся: ${regressions.length}</span>
             </div>`
          : ''
      }
      ${
        allFindings.length === 0
          ? `<div class="job-ok-banner">Нарушений инженерных норм (Инсоляция · КЕО · Пожарка · Паркинг) не выявлено.</div>`
          : `<table class="table">
               <thead>
                 <tr>
                   <th>Статус</th>
                   <th>Раздел / Код</th>
                   <th>Показатель</th>
                   <th>Сущность</th>
                   <th>Действия</th>
                 </tr>
               </thead>
               <tbody>
                 ${allFindings
                   .map((f) => {
                     const isReg = regKeys.has(key(f));
                     const before = worsened.get(key(f));
                     const isWaived = waived.has(key(f));
                     const badge = isWaived ? '<span class="badge badge-muted">Исключено</span>'
                       : before != null ? `<span class="badge badge-fail">Ухудшилось · было ${before.toFixed(2)}</span>`
                       : f.severity === 'fail'
                         ? `<span class="badge badge-fail">${isReg ? 'Регрессия' : 'Нарушение'}</span>`
                         : f.severity === 'warn'
                           ? `<span class="badge badge-warn">Предупреждение</span>`
                           : `<span class="badge badge-pass">Ок</span>`;
                     const metric =
                       f.measured !== undefined && f.measured !== null && f.limit !== undefined && f.limit !== null
                         ? `<div class="mono" style="font-size:11.5px;">${f.measured.toFixed(2)} / норма ${f.limit.toFixed(2)}</div>`
                         : '';
                     return `
                       <tr>
                         <td>${badge}</td>
                         <td><div style="font-weight:600;">${esc(f.domain)}</div><div class="mono" style="font-size:11px;color:var(--text-muted);">${esc(f.ruleCode)}</div></td>
                         <td><div style="font-weight:600;">${esc(f.title)}</div><div style="font-size:12px;color:var(--text-muted);">${esc(f.message)}</div>${metric}</td>
                         <td class="mono" style="font-size:11.5px;">${f.entityIds.map(esc).join(', ') || '—'}</td>
                         <td>
                           <div class="actions-row" style="gap:4px;">
                             ${
                               f.point || f.entityIds.length > 0
                                 ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                                     point: f.point,
                                     entityIds: f.entityIds,
                                   })}">В 3D</a>`
                                 : ''
                             }
                             ${
                               hasWaive && !isWaived && f.severity === 'fail'
                                 ? `<button class="btn btn-sm quiet" data-waive-rule="${esc(f.ruleCode)}" data-waive-entity="${esc(f.entityIds[0] ?? '')}">Исключить</button>`
                                 : ''
                             }
                           </div>
                         </td>
                       </tr>
                     `;
                   })
                   .join('')}
               </tbody>
             </table>`
      }
    `;
  }

  // gate.id === 'ai_review' (or custom fallback)
  const mode = details['mode'];
  const method =
    mode === 'deterministic-heuristic' || mode === 'deterministic'
      ? 'Расчёт по правилам без языковой модели'
      : mode === 'llm+deterministic'
        ? 'Расчёт по правилам и комментарии языковой модели'
        : '';
  const notes = (Array.isArray(details['notes']) ? details['notes'] : []) as AiNoteItem[];
  const tep = run.tepDiff;

  return `
    ${method ? `<p class="meta">${method}</p>` : ''}
    ${
      tep?.grossFloorAreaM2
        ? `<div class="tep-mini-row">
             <span><b>GFA:</b> ${tep.grossFloorAreaM2.head.toFixed(1)} м² (<span class="${deltaClass(tep.grossFloorAreaM2.delta)}">${fmtDelta(tep.grossFloorAreaM2.delta)}</span>)</span>
             <span><b>Жилое использование</b> ${tep.residentialAreaM2.head.toFixed(1)} м² (<span class="${deltaClass(tep.residentialAreaM2.delta)}">${fmtDelta(tep.residentialAreaM2.delta)}</span>)</span>
             <span><b>МОП:</b> ${tep.commonAreaM2.head.toFixed(1)} м² (<span class="${deltaClass(tep.commonAreaM2.delta)}">${fmtDelta(tep.commonAreaM2.delta)}</span>)</span>
             ${tep.areaCoverage ? `<span>По зонам ${tep.areaCoverage.explicitM2.head.toFixed(1)} м² · по функциям ${tep.areaCoverage.inferredM2.head.toFixed(1)} м² · конфликты ${tep.areaCoverage.conflictingM2.head.toFixed(1)} м²</span>` : ''}
             <span><b>K1:</b> ${tep.efficiencyK1.head.toFixed(3)} (<span class="${deltaClass(tep.efficiencyK1.delta)}">${fmtDelta(tep.efficiencyK1.delta, 3)}</span>)</span>
             <span><b>Сети ОВ:</b> ${tep.mepTotalLengthM.head.toFixed(1)} м (<span class="${deltaClass(tep.mepTotalLengthM.delta)}">${fmtDelta(tep.mepTotalLengthM.delta)}</span>)</span>
           </div>`
        : ''
    }

    ${
      notes.length === 0
        ? `<div class="job-ok-banner" style="margin-top:8px;">Дополнительных замечаний нет.</div>`
        : `<div style="display:flex;flex-direction:column;gap:8px;margin-top:10px;">
             ${notes
               .map(
                 (n) => `
               <div class="thread-card" style="padding:10px;">
                 <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">
                   <div class="actions-row" style="gap:6px;">
                     <span class="badge badge-muted">${esc(n.discipline)}</span>
                     ${severityBadge(n.severity)}
                     <b>${esc(n.title)}</b>
                   </div>
                   ${
                     n.point || n.entityIds.length > 0
                       ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                           point: n.point,
                           entityIds: n.entityIds,
                         })}">В 3D</a>`
                       : ''
                   }
                 </div>
                 <div style="font-size:12.5px;color:var(--text-muted);margin-top:4px;white-space:pre-line;">${esc(n.body)}</div>
               </div>
             `,
               )
               .join('')}
           </div>`
    }
  `;
}

export function createPipelineCard(opts: PipelineCardOptions): HTMLElement {
  const { slug, run, mrNumber } = opts;
  const mrTitle = isRepoRun(run) ? run.mrTitle : opts.mrTitle;
  const mrStatus = isRepoRun(run) ? run.mrStatus : opts.mrStatus;
  const sourceBranch = isRepoRun(run) ? run.sourceBranch : opts.sourceBranch;
  const targetBranch = isRepoRun(run) ? run.targetBranch : opts.targetBranch;

  const card = document.createElement('div');
  card.className = 'pipeline-card';

  let expanded = Boolean(opts.defaultExpanded);
  let selectedGateId = defaultSelectedGateId(run.gates, opts.initialGateId);

  const render = () => {
    const activeGate = run.gates.find((g) => g.id === selectedGateId) ?? run.gates[0];
    const path = `#/repos/${encodeURIComponent(slug)}`;
    const show = expanded && activeGate;
    card.innerHTML = `
      <div class="pipeline-header">
        <div>
          <div class="actions-row">
            ${gateStatusBadge(run.overallStatus)}
            <a class="item-title" href="${path}/mr/${mrNumber}">
              !${mrNumber} ${esc(opts.runNumberLabel || mrTitle || '')}
            </a>
            ${mrStatus && !opts.runNumberLabel ? mrStatusBadge(mrStatus) : ''}
          </div>
          <div class="meta">
            ${fmtDate(run.createdAtMs)} ·
            <span class="mono">
              ${sourceBranch && targetBranch ? `${esc(sourceBranch)} → ${esc(targetBranch)} · ` : ''}
              ${esc(run.baseCommit.slice(0, 8))} … ${esc(run.headCommit.slice(0, 8))}
            </span>
          </div>
        </div>
        <div class="actions-row">
          ${
            opts.canRerun && opts.onRerun
              ? '<button class="btn btn-sm quiet" data-rerun-pipeline>Запустить заново</button>'
              : ''
          }
          <a class="btn btn-sm quiet" href="${path}/artifacts?gateRunId=${encodeURIComponent(run.id)}">Артефакты</a>
          <a class="btn btn-sm quiet" href="${buildMr3dLink(slug, mrNumber)}">В 3D</a>
          <button class="btn btn-sm" data-toggle-details aria-expanded="${expanded}">
            ${expanded ? 'Скрыть отчёт' : 'Отчёт'}
          </button>
        </div>
      </div>
      <div class="pipeline-stepper">
        ${run.gates
          .map(
            (g) => `<button
            class="pipeline-stage" data-select-gate="${esc(g.id)}"
            aria-expanded="${expanded && activeGate?.id === g.id}"
            title="${esc(g.summary)}">
            ${gateIcon(g.status)} ${esc(shortGateName(g.id, g.name))}
          </button>`,
          )
          .join('')}
      </div>
      ${
        show
          ? `<div class="pipeline-job-panel">
          <div class="job-panel-header">
            <strong>${esc(activeGate.summary)}</strong>
            <span class="meta" title="${esc(run.id)}">${opts.automaticChecks && activeGate.blocking ? 'Обязательная проверка' : 'Рекомендации'} · ${esc(run.id.slice(0, 13))}</span>
          </div>
          <div class="table-wrap">${renderGateJobDetails(slug, mrNumber, run, activeGate, Boolean(opts.onWaive))}</div>
        </div>`
          : ''
      }
    `;

    card.querySelector<HTMLButtonElement>('[data-toggle-details]')?.addEventListener('click', () => {
      expanded = !expanded;
      render();
      card.querySelector<HTMLButtonElement>('[data-toggle-details]')?.focus({ preventScroll: true });
    });

    card.querySelectorAll<HTMLButtonElement>('[data-select-gate]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const gid = btn.dataset.selectGate ?? '';
        if (expanded && selectedGateId === gid) {
          expanded = false;
        } else {
          selectedGateId = gid;
          expanded = true;
        }
        render();
        card
          .querySelector<HTMLButtonElement>(`[data-select-gate="${CSS.escape(gid)}"]`)
          ?.focus({ preventScroll: true });
      });
    });

    card.querySelector<HTMLButtonElement>('[data-rerun-pipeline]')?.addEventListener('click', async () => {
      if (!opts.onRerun) return;
      await opts.onRerun(mrNumber);
    });

    card.querySelectorAll<HTMLButtonElement>('[data-waive-rule]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        if (!opts.onWaive) return;
        const rule = btn.dataset.waiveRule ?? '';
        const entity = btn.dataset.waiveEntity || null;
        await opts.onWaive(rule, entity);
      });
    });
  };

  render();
  return card;
}
