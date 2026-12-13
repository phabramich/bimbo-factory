import './style.css';
import { renderReposPage, type PageContext } from './pages/repos';
import { renderRepoPage } from './pages/repo';
import { renderMrPage } from './pages/mr';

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

async function route(): Promise<void> {
  if (currentCleanup) {
    currentCleanup();
    currentCleanup = null;
  }

  const raw = window.location.hash || '#/';
  const path = raw.replace(/^#/, '');

  const mrMatch = path.match(/^\/repos\/([^/]+)\/mr\/(\d+)$/);
  if (mrMatch) {
    const slug = decodeURIComponent(mrMatch[1]);
    const num = Number(mrMatch[2]);
    currentCleanup = await renderMrPage(pageRoot, slug, num, ctx);
    return;
  }

  const repoMatch = path.match(/^\/repos\/([^/]+)$/);
  if (repoMatch) {
    const slug = decodeURIComponent(repoMatch[1]);
    await renderRepoPage(pageRoot, slug, ctx);
    return;
  }

  await renderReposPage(pageRoot, ctx);
}

window.addEventListener('hashchange', () => {
  void route();
});

void route();
