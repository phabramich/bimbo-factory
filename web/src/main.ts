import { language, languageSelect, tx } from './i18n';
import './style.css';
import { esc } from './components/format';
import { icon } from './components/icons';

import type { Point3 } from './api';
import { renderReposPage, type PageContext } from './pages/repos';
import { renderRepoPage, type RepoSection } from './pages/repo';
import { renderMrPage, type MrFocusTarget, type MrTab } from './pages/mr';
import { renderLibraryPage } from './pages/library';

const wordmark = new URL('../../vendor/bimbo-core/clients/viewer/src/brand.svg', import.meta.url).href;
const app = document.querySelector<HTMLElement>('#app')!;
app.innerHTML = `
  <header class="topbar">
    <a class="brand" href="#/" aria-label="BIMbo Factory">
      <img alt="BIMbo" width="76" height="19" src="${wordmark}">Factory
    </a>
    <nav class="breadcrumbs" id="breadcrumbs" aria-label="${tx("Breadcrumbs")}"></nav>
    <nav class="global-links" aria-label="${tx("Applications")}">
      <a href="#/library">${tx("Library")}</a>
      <a href="/studio/?lang=${language}" target="_blank" rel="noreferrer">3D Studio ${icon('external')}</a>
    </nav>
  </header>
  <main class="container" id="page-root"></main>
  <div id="toast-root" role="status"></div>
`;

app.querySelector('.global-links')!.append(languageSelect());

const breadcrumbsEl = app.querySelector<HTMLElement>('#breadcrumbs')!;
const main = app.querySelector<HTMLElement>('#page-root')!;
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

const MR_TABS = new Set<MrTab>(['metrics', 'overview', 'pipelines', 'diff', 'openings', 'conflicts', 'artifacts', '3d']);

const context: PageContext = {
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
    document.title = [...items]
      .reverse()
      .map((i) => i.label)
      .concat('BIMbo Factory')
      .join(' · ');
    breadcrumbsEl.innerHTML = items
      .map((item, i) => {
        const sep = i > 0 ? `<span aria-hidden="true" class="separator">/</span>` : '';
        const node = item.href
          ? `<a href="${item.href}">${esc(item.label)}</a>`
          : `<span aria-current="page">${esc(item.label)}</span>`;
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

  // Async pages must only update their own host after a fast navigation.
  const pageRoot = document.createElement('div');
  main.replaceChildren(pageRoot);
  main.classList.remove('container-forge');
  const ctx: PageContext = {
    ...context,
    setBreadcrumbs: (items) => {
      if (token === routeToken) context.setBreadcrumbs(items);
    },
  };
  const raw = window.location.hash || '#/';
  const noHash = raw.replace(/^#/, '');
  const qIdx = noHash.indexOf('?');
  const path = qIdx >= 0 ? noHash.slice(0, qIdx) : noHash;
  const query = new URLSearchParams(qIdx >= 0 ? noHash.slice(qIdx + 1) : '');

  const mrMatch = path.match(/^\/repos\/([^/]+)\/mr\/(\d+)(?:\/([^/]+))?$/);
  if (mrMatch) {
    main.classList.add('container-forge');
    const slug = decodeURIComponent(mrMatch[1]);
    const num = Number(mrMatch[2]);
    const tabRaw = (mrMatch[3] ?? '3d') as MrTab;
    const tab: MrTab = MR_TABS.has(tabRaw) ? tabRaw : '3d';
    const focusTarget = parseFocusTarget(query);
    const cleanup = await renderMrPage(pageRoot, slug, num, ctx, tab, focusTarget, query);
    if (token !== routeToken) {
      cleanup();
      return;
    }
    currentCleanup = cleanup;
    return;
  }

  const libGlobalMatch = path.match(/^\/library(?:\/(families|assets))?$/);
  if (libGlobalMatch) {
    const initialTab = libGlobalMatch[1] === 'assets' ? 'assets' : 'families';
    await renderLibraryPage(pageRoot, ctx, { initialTab });
    return;
  }

  const repoLibMatch = path.match(/^\/repos\/([^/]+)\/library(?:\/(families|assets))?$/);
  if (repoLibMatch) {
    main.classList.add('container-forge');
    const slug = decodeURIComponent(repoLibMatch[1]);
    const initialTab = repoLibMatch[2] === 'assets' ? 'assets' : 'families';
    await renderLibraryPage(pageRoot, ctx, { repoSlug: slug, initialTab });
    return;
  }

  const repoMatch = path.match(/^\/repos\/([^/]+)(?:\/([^/]+))?$/);
  if (repoMatch) {
    main.classList.add('container-forge');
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

  await renderReposPage(pageRoot, ctx);
}

window.addEventListener('hashchange', () => {
  void route();
});

void route();
