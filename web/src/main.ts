import './style.css';
import type { Point3 } from './api';
import { renderReposPage, type PageContext } from './pages/repos';
import { renderRepoPage, type RepoSection } from './pages/repo';
import { renderMrPage, type MrFocusTarget, type MrTab } from './pages/mr';
import { renderLibraryPage } from './pages/library';

const app = document.querySelector<HTMLElement>('#app')!;
app.innerHTML = `
  <header class="topbar">
    <div style="display:flex;align-items:center;gap:18px;flex-wrap:wrap;">
      <a class="brand" href="#/">
        <span class="brand-mark">BF</span>
        <span>BIMbo Design Factory</span>
      </a>
      <nav class="breadcrumbs" id="breadcrumbs"></nav>
    </div>
    <div class="actions-row">
      <a class="btn btn-sm" href="#/library">📚 Библиотека семейств и ассетов</a>
      <a class="btn btn-sm" href="/studio/?lang=ru" target="_blank" rel="noreferrer">BIMbo 3D Studio ↗</a>
    </div>
  </header>
  <main class="container" id="page-root"></main>
  <div id="toast-root"></div>
`;

const breadcrumbsEl = app.querySelector<HTMLElement>('#breadcrumbs')!;
const pageRoot = app.querySelector<HTMLElement>('#page-root')!;
const toastRoot = app.querySelector<HTMLElement>('#toast-root')!;

let currentCleanup: (() => void) | null = null;
let toastTimer: number | null = null;
let routeToken = 0;

const REPO_SECTIONS = new Set<RepoSection>([
  'overview',
  'mrs',
  'pipelines',
  'branches',
  'commits',
  'artifacts',
  'library',
  'standards',
]);

const MR_TABS = new Set<MrTab>([
  'overview',
  'pipelines',
  'diff',
  'conflicts',
  'artifacts',
  '3d',
]);

const ctx: PageContext = {
  navigate: (hash: string) => {
    window.location.hash = hash;
  },
  toast: (msg: string, isError = false) => {
    toastRoot.innerHTML = '';
    const el = document.createElement('div');
    el.className = 'toast';
    el.style.background = isError ? '#991b1b' : '#0f172a';
    el.textContent = msg;
    toastRoot.appendChild(el);
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      toastRoot.innerHTML = '';
    }, 3800);
  },
  setBreadcrumbs: (items) => {
    breadcrumbsEl.innerHTML = items
      .map((item, i) => {
        const sep = i > 0 ? `<span style="color:var(--border-strong);">/</span>` : '';
        const node = item.href
          ? `<a href="${item.href}">${item.label}</a>`
          : `<span style="color:var(--text);font-weight:600;">${item.label}</span>`;
        return `${sep}${node}`;
      })
      .join('');
  },
};

function parseFocusTarget(params: URLSearchParams): MrFocusTarget | undefined {
  const threadId = params.get('thread')?.trim() || undefined;
  const entityIds: string[] = [];
  const rawEntities = params.get('entities');
  if (rawEntities) {
    for (const part of rawEntities.split(',')) {
      const clean = part.trim();
      if (clean && !entityIds.includes(clean)) entityIds.push(clean);
    }
  }
  const singleEntity = params.get('entity')?.trim();
  if (singleEntity && !entityIds.includes(singleEntity)) {
    entityIds.push(singleEntity);
  }
  let point: Point3 | undefined;
  const rawPoint = params.get('point');
  if (rawPoint) {
    const nums = rawPoint.split(',').map((s) => Number(s.trim()));
    if (nums.length === 3 && nums.every((n) => Number.isFinite(n))) {
      point = [nums[0], nums[1], nums[2]];
    }
  }
  if (!threadId && entityIds.length === 0 && !point) {
    return undefined;
  }
  return {
    threadId,
    entityIds: entityIds.length > 0 ? entityIds : undefined,
    point,
  };
}

async function route(): Promise<void> {
  const token = ++routeToken;
  if (currentCleanup) {
    currentCleanup();
    currentCleanup = null;
  }

  const raw = window.location.hash || '#/';
  const noHash = raw.replace(/^#/, '');
  const qIdx = noHash.indexOf('?');
  const path = qIdx >= 0 ? noHash.slice(0, qIdx) : noHash;
  const query = new URLSearchParams(qIdx >= 0 ? noHash.slice(qIdx + 1) : '');

  const mrMatch = path.match(/^\/repos\/([^/]+)\/mr\/(\d+)(?:\/([^/]+))?$/);
  if (mrMatch) {
    pageRoot.classList.add('container-forge');
    const slug = decodeURIComponent(mrMatch[1]);
    const num = Number(mrMatch[2]);
    const tabRaw = (mrMatch[3] ?? 'overview') as MrTab;
    const tab: MrTab = MR_TABS.has(tabRaw) ? tabRaw : 'overview';
    const focusTarget = parseFocusTarget(query);
    const cleanup = await renderMrPage(pageRoot, slug, num, ctx, tab, focusTarget);
    if (token !== routeToken) {
      cleanup();
      return;
    }
    currentCleanup = cleanup;
    return;
  }

  const libGlobalMatch = path.match(/^\/library(?:\/(families|assets))?$/);
  if (libGlobalMatch) {
    pageRoot.classList.remove('container-forge');
    const initialTab = libGlobalMatch[1] === 'assets' ? 'assets' : 'families';
    await renderLibraryPage(pageRoot, ctx, { initialTab });
    return;
  }

  const repoLibMatch = path.match(/^\/repos\/([^/]+)\/library(?:\/(families|assets))?$/);
  if (repoLibMatch) {
    pageRoot.classList.add('container-forge');
    const slug = decodeURIComponent(repoLibMatch[1]);
    const initialTab = repoLibMatch[2] === 'assets' ? 'assets' : 'families';
    await renderLibraryPage(pageRoot, ctx, { repoSlug: slug, initialTab });
    return;
  }

  const repoMatch = path.match(/^\/repos\/([^/]+)(?:\/([^/]+))?$/);
  if (repoMatch) {
    pageRoot.classList.add('container-forge');
    const slug = decodeURIComponent(repoMatch[1]);
    const secRaw = (repoMatch[2] ?? 'overview') as RepoSection;
    const section: RepoSection = REPO_SECTIONS.has(secRaw) ? secRaw : 'overview';
    if (section === 'library') {
      await renderLibraryPage(pageRoot, ctx, { repoSlug: slug });
      return;
    }
    await renderRepoPage(pageRoot, slug, ctx, section, query);
    return;
  }

  pageRoot.classList.remove('container-forge');
  await renderReposPage(pageRoot, ctx);
}

window.addEventListener('hashchange', () => {
  void route();
});

void route();
