import type {
  ClashReport,
  GateResult,
  GateRunRecord,
  Point3,
  RepoPipelineRun,
  ReviewSeverity,
} from '../api';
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
): string {
  const details = (gate.details ?? {}) as Record<string, unknown>;

  if (gate.id === 'schema') {
    const errors = (Array.isArray(details['errors']) ? details['errors'] : []) as SchemaErrorItem[];
    const missing = Array.isArray(details.missingAssets) ? details.missingAssets : [];
    const resources = missing.length ? `<div class="card" style="background:var(--amber-bg);overflow-wrap:anywhere">
      Не найдены файлы по SHA-256. Загрузите их в библиотеку и повторите проверку.
      ${missing.map(hash => `<div class="mono">${esc(String(hash))}</div>`).join('')}
    </div>` : '';
    if (errors.length === 0) {
      if (gate.status !== 'pass') return `<p>${esc(gate.summary)}</p>${resources}`;
      return `
        <div class="job-ok-banner">
          ✅ Все инварианты схемы BIMbo пройдены (${esc(gate.summary)}).
        </div>
      `;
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
                    ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, { entityId: err.entityId })}">🎯 В 3D</a>`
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
    const resolvedCount = Array.isArray(report?.resolvedClashes) ? report.resolvedClashes.length : 0;
    const existingCount = Array.isArray(report?.existingClashes) ? report.existingClashes.length : 0;

    return `
      <div class="actions-row" style="margin-bottom:10px;gap:8px;">
        <span class="badge ${newClashes.length > 0 ? 'badge-fail' : 'badge-pass'}">Новых: ${newClashes.length}</span>
        <span class="badge badge-info">Устранено: ${resolvedCount}</span>
        <span class="badge badge-muted">Фоновых (target): ${existingCount}</span>
      </div>
      ${
        newClashes.length === 0
          ? `<div class="job-ok-banner">✅ Новых 3D-коллизий относительно целевой ветки не обнаружено.</div>`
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
                 ${newClashes
                   .map(
                     (c) => `
                   <tr>
                     <td><span class="badge badge-fail">${esc(c.kind)}</span></td>
                     <td class="mono">${esc(c.entityA)} × ${esc(c.entityB)}</td>
                     <td><b>${(c.penetrationM * 1000).toFixed(0)} мм</b> (${c.penetrationM.toFixed(3)} м)</td>
                     <td class="mono">[${c.point.map((p) => p.toFixed(2)).join(', ')}]</td>
                     <td>
                       <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                         point: c.point,
                         entityIds: [c.entityA, c.entityB],
                       })}">🎯 Показать в 3D</a>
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
    const findings = (
      Array.isArray(details['findings']) ? details['findings'] : []
    ) as StandardFindingItem[];
    if (findings.length === 0) {
      return `
        <div class="job-ok-banner">
          ✅ Все корпоративные стандарты и проектные допуски соблюдены.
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
            <th>3D</th>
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
                  ${f.blocking ? `<span class="badge badge-fail">Блокер</span>` : ''}
                </div>
              </td>
              <td class="mono">${esc(f.ruleCode)}</td>
              <td>
                <div style="font-weight:600;">${esc(f.title)}</div>
                <div style="font-size:12px;color:var(--text-muted);">${esc(f.message)}</div>
              </td>
              <td class="mono" style="font-size:11.5px;">${f.entityIds.map(esc).join(', ') || '—'}</td>
              <td>
                ${
                  f.point || f.entityIds.length > 0
                    ? `<a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber, {
                        point: f.point,
                        entityIds: f.entityIds,
                      })}">🎯 В 3D</a>`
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

  // gate.id === 'ai_review' (or custom fallback)
  const mode = typeof details['mode'] === 'string' ? details['mode'] : 'deterministic';
  const notes = (Array.isArray(details['notes']) ? details['notes'] : []) as AiNoteItem[];
  const tep = run.tepDiff;

  return `
    <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px;margin-bottom:10px;">
      <div>
        <span class="badge badge-info">Режим: ${esc(mode)}</span>
        <span style="margin-left:8px;font-weight:600;">${esc(gate.summary)}</span>
      </div>
    </div>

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
        ? `<div class="job-ok-banner" style="margin-top:8px;">🤖 AI-ревьювер замечаний не выявил.</div>`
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
                         })}">🎯 В 3D</a>`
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
  card.className = `card pipeline-card status-${run.overallStatus}`;

  let expanded = Boolean(opts.defaultExpanded);
  let selectedGateId = defaultSelectedGateId(run.gates, opts.initialGateId);

  const render = () => {
    const activeGate = run.gates.find((g) => g.id === selectedGateId) ?? run.gates[0];
    const clashCount = Array.isArray(run.deltaClashes?.newClashes)
      ? run.deltaClashes.newClashes.length
      : 0;

    card.innerHTML = `
      <div class="pipeline-header">
        <div>
          <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
            ${gateStatusBadge(run.overallStatus)}
            ${opts.runNumberLabel ? `<span class="mono badge badge-muted">${esc(opts.runNumberLabel)}</span>` : ''}
            <a href="#/repos/${encodeURIComponent(slug)}/mr/${mrNumber}" style="font-weight:700;font-size:14.5px;">
              !${mrNumber}${mrTitle ? ` — ${esc(mrTitle)}` : ''}
            </a>
            ${mrStatus ? mrStatusBadge(mrStatus) : ''}
          </div>
          <div style="margin-top:5px;display:flex;align-items:center;gap:10px;flex-wrap:wrap;font-size:12px;color:var(--text-muted);">
            ${
              sourceBranch && targetBranch
                ? `<span class="mono badge badge-muted">${esc(sourceBranch)} → ${esc(targetBranch)}</span>`
                : ''
            }
            <span class="mono" title="Коммиты (base .. head)">
              ${esc(run.baseCommit.slice(0, 8))} .. ${esc(run.headCommit.slice(0, 8))}
            </span>
            <span>🕒 ${fmtDate(run.createdAtMs)}</span>
            ${clashCount > 0 ? `<span style="color:var(--red);font-weight:600;">Коллизий: ${clashCount}</span>` : ''}
          </div>
        </div>
        <div class="actions-row" style="gap:6px;">
          ${
            opts.canRerun && opts.onRerun
              ? `<button class="btn btn-sm" data-rerun-pipeline>↻ Перезапустить</button>`
              : ''
          }
          <a class="btn btn-sm" href="#/repos/${encodeURIComponent(slug)}/mr/${mrNumber}">Обзор MR</a>
          <a class="btn btn-sm" href="#/repos/${encodeURIComponent(slug)}/artifacts?gateRunId=${encodeURIComponent(run.id)}">📦 Артефакты</a>
          <a class="btn btn-sm" href="${buildMr3dLink(slug, mrNumber)}">🧊 3D Ревью</a>
          <button class="btn btn-sm" data-toggle-details>
            ${expanded ? 'Скрыть отчёт ▲' : 'Отчёт этапов ▼'}
          </button>
        </div>
      </div>

      <div class="pipeline-stepper">
        ${run.gates
          .map((g, idx) => {
            const isSelected = expanded && activeGate?.id === g.id;
            return `
              ${idx > 0 ? `<div class="pipeline-connector">→</div>` : ''}
              <button
                type="button"
                class="pipeline-stage ${g.status} ${isSelected ? 'selected' : ''}"
                data-select-gate="${esc(g.id)}"
                title="${esc(g.summary)}"
              >
                <div class="stage-top">
                  <span>${gateIcon(g.status)} ${esc(shortGateName(g.id, g.name))}</span>
                  <span class="mono" style="font-size:10.5px;text-transform:uppercase;">${g.status}</span>
                </div>
                <div class="stage-summary">${esc(g.summary)}</div>
              </button>
            `;
          })
          .join('')}
      </div>

      ${
        expanded && activeGate
          ? `<div class="pipeline-job-panel">
               <div class="job-panel-header">
                 <div style="font-weight:700;">
                   ${gateIcon(activeGate.status)} Этап: ${esc(activeGate.name)}
                   ${activeGate.blocking ? `<span class="badge badge-muted" style="margin-left:6px;">Blocking Gate</span>` : `<span class="badge badge-muted" style="margin-left:6px;">Advisory</span>`}
                 </div>
                 <span class="mono" style="font-size:11.5px;color:var(--text-faint);">run: ${esc(run.id.slice(0, 14))}</span>
               </div>
               ${renderGateJobDetails(slug, mrNumber, run, activeGate)}
             </div>`
          : ''
      }
    `;

    card.querySelector<HTMLButtonElement>('[data-toggle-details]')?.addEventListener('click', () => {
      expanded = !expanded;
      render();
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
      });
    });

    card.querySelector<HTMLButtonElement>('[data-rerun-pipeline]')?.addEventListener('click', async () => {
      if (!opts.onRerun) return;
      await opts.onRerun(mrNumber);
    });
  };

  render();
  return card;
}
