import { language, tx } from '../i18n';
import { icon } from './icons';
import type { ArtifactKind, GateStatus, Point3, ReviewSeverity } from '../api';

export function esc(s: string): string {
  return s.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
}

export function fmtDate(ms: number): string {
  if (!ms) return '';
  return new Date(ms).toLocaleString(language, {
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

const results: Record<GateStatus, string> = {
  pass: tx("Passed"),
  warn: tx("Warnings"),
  fail: tx("Failures"),
};

export function gateIcon(status: GateStatus): string {
  return `<span class="result ${status}" role="img" aria-label="${results[status]}">${icon(status)}</span>`;
}

export function shortGateName(id: string, fallbackName?: string): string {
  switch (id) {
    case 'schema':
      return tx("Schema");
    case 'clashes':
      return tx("Clashes");
    case 'standards':
      return tx("Standards");
    case 'norms':
      return tx("Building codes");
    case 'ai_review':
      return tx("Design metrics");
    default:
      return fallbackName ?? id;
  }
}

export function gateStatusBadge(status?: GateStatus | null): string {
  if (!status) return `<span class="meta">${tx("No checks")}</span>`;
  return `<span class="result ${status}">${icon(status)}${results[status]}</span>`;
}

export function mrStatusBadge(status: string): string {
  return `<span class="meta">${status === 'merged' ? tx("Merged") : status === 'closed' ? tx("Closed") : tx("Open")}</span>`;
}

export function actorBadge(actorType: string, author: string): string {
  return `<span title="${esc(actorType)}">${esc(author)}</span>`;
}

export function sourceLabel(src: string): string {
  switch (src) {
    case 'ciClash':
      return tx("Clash");
    case 'ciStandard':
      return tx("Standard");
    case 'ciNorm':
      return tx("Building codes");
    case 'aiReviewer':
      return tx("AI review");
    default:
      return tx("Reviewer");
  }
}

export function severityBadge(sev: ReviewSeverity): string {
  if (sev === 'blocker') return `<span class="badge badge-fail">${tx("Blocker")}</span>`;
  if (sev === 'warning') return `<span class="badge badge-warn">${tx("Warning")}</span>`;
  if (sev === 'suggestion') return `<span class="badge badge-info">${tx("Suggestion")}</span>`;
  return `<span class="badge badge-muted">${tx("Info")}</span>`;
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
  if (!Number.isFinite(bytes) || bytes < 0) return `0 ${tx("B")}`;
  if (bytes < 1024) return `${bytes} ${tx("B")}`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} ${tx("KB")}`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} ${tx("MB")}`;
}

export function artifactKindBadge(kind: ArtifactKind): string {
  switch (kind) {
    case 'ifc43':
      return `<span class="badge badge-muted">IFC 4.3</span>`;
    case 'glb':
      return `<span class="badge badge-muted">GLB 3D</span>`;
    case 'quantities':
      return `<span class="badge badge-muted">${tx("Metrics JSON")}</span>`;
    case 'storeySvg':
      return `<span class="badge badge-muted">2D SVG</span>`;
    case 'model':
      return '<span class="badge badge-muted">BIMbo</span>';
    case 'asset':
      return `<span class="badge badge-muted">${tx("Asset")}</span>`;
    case 'scheduleCsv':
      return `<span class="badge badge-muted">${tx("Schedule CSV")}</span>`;
    case 'roomsCsv':
      return `<span class="badge badge-muted">${tx("Room schedule CSV")}</span>`;
    case 'normsReport':
      return `<span class="badge badge-muted">${tx("Code checks JSON")}</span>`;
    case 'normsCsv':
      return `<span class="badge badge-muted">${tx("Code checks CSV")}</span>`;
    case 'manifest':
      return `<span class="badge badge-muted">${tx("Package")}</span>`;
    default:
      return `<span class="badge badge-muted">${esc(kind)}</span>`;
  }
}
