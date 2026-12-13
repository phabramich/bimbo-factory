import type { ArtifactKind, GateStageSummary, GateStatus, Point3, ReviewSeverity } from '../api';

export function esc(s: string): string {
  return s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

export function fmtDate(ms: number): string {
  if (!ms) return '';
  return new Date(ms).toLocaleString('ru-RU', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function fmtDelta(v: number, digits = 1): string {
  const sign = v > 0 ? '+' : '';
  return `${sign}${v.toFixed(digits)}`;
}

export function deltaClass(v: number): string {
  if (v > 0.0005) return 'delta-pos';
  if (v < -0.0005) return 'delta-neg';
  return '';
}

export function gateIcon(status: string): string {
  if (status === 'pass') return '✅';
  if (status === 'warn') return '🟡';
  return '❌';
}

export function shortGateName(id: string, fallbackName?: string): string {
  switch (id) {
    case 'schema':
      return 'Схема';
    case 'clashes':
      return '3D Коллизии';
    case 'standards':
      return 'Стандарты';
    case 'ai_review':
      return 'AI и ТЭП';
    default:
      return fallbackName ?? id;
  }
}

export function gateBadge(status?: string | null): string {
  if (status === 'pass') return `<span class="badge badge-pass">CI/AI ✅ Pass</span>`;
  if (status === 'warn') return `<span class="badge badge-warn">CI/AI 🟡 Warn</span>`;
  if (status === 'fail') return `<span class="badge badge-fail">CI/AI ❌ Fail</span>`;
  return `<span class="badge badge-muted">Не проверен</span>`;
}

export function gateStatusBadge(status: GateStatus): string {
  if (status === 'pass') return `<span class="badge badge-pass">✅ PASS</span>`;
  if (status === 'warn') return `<span class="badge badge-warn">🟡 WARN</span>`;
  return `<span class="badge badge-fail">❌ FAIL</span>`;
}

export function mrStatusBadge(status: string): string {
  if (status === 'merged') return `<span class="badge badge-info">Merged</span>`;
  if (status === 'closed') return `<span class="badge badge-muted">Closed</span>`;
  return `<span class="badge badge-pass">Open</span>`;
}

export function actorBadge(actorType: string, author: string): string {
  const icon = actorType === 'aiAgent' ? '🤖' : actorType === 'pipeline' ? '⚙️' : '👤';
  return `<span class="badge badge-muted">${icon} ${esc(author)}</span>`;
}

export function sourceLabel(src: string): string {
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

export function severityBadge(sev: ReviewSeverity): string {
  if (sev === 'blocker') return `<span class="badge badge-fail">Blocker</span>`;
  if (sev === 'warning') return `<span class="badge badge-warn">Warning</span>`;
  if (sev === 'suggestion') return `<span class="badge badge-info">Suggestion</span>`;
  return `<span class="badge badge-muted">Info</span>`;
}

export function renderMiniPipelineStepper(gates: GateStageSummary[]): string {
  if (!gates || gates.length === 0) {
    return `<span class="badge badge-muted">Нет пайплайна</span>`;
  }
  return `
    <div class="pipeline-mini-stepper" title="Этапы проверки: ${esc(gates.map((g) => `${shortGateName(g.id, g.name)}: ${g.status}`).join(' → '))}">
      ${gates
        .map(
          (g) =>
            `<span class="mini-stage ${g.status}"><i>${gateIcon(g.status)}</i>${esc(shortGateName(g.id, g.name))}</span>`,
        )
        .join('<span class="mini-arrow">→</span>')}
    </div>
  `;
}

export function buildMr3dLink(
  slug: string,
  mrNumber: number,
  opts?: {
    threadId?: string;
    entityId?: string;
    entityIds?: string[];
    point?: Point3 | null;
  },
): string {
  const base = `#/repos/${encodeURIComponent(slug)}/mr/${mrNumber}/3d`;
  if (!opts) return base;
  const qs = new URLSearchParams();
  if (opts.threadId) qs.set('thread', opts.threadId);
  if (opts.entityId) qs.set('entity', opts.entityId);
  if (opts.entityIds && opts.entityIds.length > 0) qs.set('entities', opts.entityIds.join(','));
  if (opts.point) qs.set('point', opts.point.map((n) => n.toFixed(3)).join(','));
  const s = qs.toString();
  return s ? `${base}?${s}` : base;
}

export function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 Б';
  if (bytes < 1024) return `${bytes} Б`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} КБ`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} МБ`;
}

export function artifactKindBadge(kind: ArtifactKind): string {
  switch (kind) {
    case 'ifc43':
      return `<span class="badge badge-info">IFC 4.3</span>`;
    case 'glb':
      return `<span class="badge badge-pass">GLB 3D</span>`;
    case 'quantities':
      return `<span class="badge badge-warn">ТЭП JSON</span>`;
    case 'storeySvg':
      return `<span class="badge badge-muted">2D SVG</span>`;
    case 'model':
      return '<span class="badge badge-info">BIMbo</span>';
    case 'asset':
      return '<span class="badge badge-muted">Ресурс</span>';
    case 'scheduleCsv':
      return '<span class="badge badge-pass">Ведомость CSV</span>';
    case 'roomsCsv':
      return '<span class="badge badge-pass">Экспликация CSV</span>';
    case 'manifest':
      return '<span class="badge badge-info">Комплект</span>';
    default:
      return `<span class="badge badge-muted">${esc(kind)}</span>`;
  }
}
