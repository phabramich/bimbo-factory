import { tx } from '../i18n';
import { api, studioUrl, type RepoDetailResponse } from '../api';
import type { PageContext } from '../pages/repos';
import { icon } from './icons';
import { esc } from './format';

export type ForgeNavSection =
  | 'overview'
  | 'mrs'
  | 'pipelines'
  | 'branches'
  | 'commits'
  | 'artifacts'
  | 'library'
  | 'standards';

export interface RepoShellOptions {
  detail: RepoDetailResponse;
  activeSection: ForgeNavSection;
  ctx: PageContext;
}

export interface RepoShellHandles {
  mainEl: HTMLElement;
  modalEl: HTMLElement;
}

export function renderRepoShell(root: HTMLElement, opts: RepoShellOptions): RepoShellHandles {
  const { detail, activeSection, ctx } = opts;
  const slug = detail.repo.slug;
  const encSlug = encodeURIComponent(slug);
  const dirtyCount = detail.branches.filter((b) => b.dirty.isDirty).length;
  const mainBranch = detail.branches.find((b) => b.name === detail.repo.defaultBranch) ?? detail.branches[0];
  const mainWsDocId = mainBranch?.workspaceDocId ?? `ws:${slug}:${detail.repo.defaultBranch}`;

  const navItems: [ForgeNavSection, string, number?][] = [
    ['overview', tx("Overview")],
    ['mrs', tx("Merge requests"), detail.openMrCount],
    ['pipelines', tx("Pipelines"), detail.pipelineCount],
    ['branches', tx("Branches"), detail.branches.length],
    ['commits', tx("Commits"), detail.totalCommitCount],
    ['artifacts', tx("Artifacts"), detail.artifactCount],
    ['library', tx("Families"), detail.libraryFamilyCount],
    ['standards', tx("Standards")],
  ];

  root.innerHTML = `
    <div class="forge-shell">
      <aside class="forge-sidebar">
        <button id="nav-toggle" aria-expanded="false" aria-controls="project-links">
           ${icon('menu')} <span>${tx("Sections")}</span> <b>${esc(detail.repo.name)}</b>
        </button>
        <div id="project-links">
          <div class="sidebar-head">
            <a href="#/">${tx("All projects")}</a>
            <strong>${esc(detail.repo.name)}</strong>
            <span class="mono">${esc(slug)}</span>
          </div>
          <nav class="forge-nav" aria-label="${tx("Project sections")}">
            ${navItems
              .map(
                ([key, label, count]) => `
              <a class="forge-nav-item" ${key === activeSection ? 'aria-current="page"' : ''}
                href="#/repos/${encSlug}${key === 'overview' ? '' : '/' + key}">
                ${icon(key)} ${esc(label)}
                ${key === 'branches' && dirtyCount ? `<span class="nav-dot" title="${tx("Branches with Studio edits")} · ${dirtyCount}"></span>` : ''}
                ${count === undefined ? '' : `<span class="nav-count">${count}</span>`}
              </a>`,
              )
              .join('')}
          </nav>
          <button id="analyze-project" class="forge-nav-item">${icon('analysis')} ${tx("Model analysis")}</button>
          <div class="sidebar-footer">
            <a class="forge-nav-item" target="_blank" rel="noreferrer" href="${studioUrl(mainWsDocId, { repo: slug, branch: mainBranch?.name ?? detail.repo.defaultBranch, readonly: mainBranch?.protected ?? true })}">
              ${icon('artifacts')} ${tx("Open in Studio")} ${icon('external')}
            </a>
            <button class="forge-nav-item" id="sidebar-copy-mcp" title="${tx("Copy document ID for MCP")} · ${esc(mainWsDocId)}">
              ${icon('copy')} MCP <span class="mono">${esc(detail.repo.defaultBranch)}</span>
            </button>
          </div>
        </div>
      </aside>
      <section class="forge-main" id="forge-main"></section>
    </div>
    <div id="modal-root"></div>
  `;

  const toggle = root.querySelector<HTMLButtonElement>('#nav-toggle')!;
  toggle.onclick = () =>
    toggle.setAttribute('aria-expanded', String(toggle.getAttribute('aria-expanded') !== 'true'));

  root.querySelector('#analyze-project')?.addEventListener('click', async () => {
    try {
      const [{ openDesign }, histories] = await Promise.all([
        import('../../../vendor/bimbo-core/clients/viewer/src/design'),
        api.designRefs(slug),
      ]);
      if (!root.isConnected || !root.querySelector('#analyze-project')) return;
      const refs: [string, string][] = detail.branches.map((b) => [
        b.headCommit,
        b.name + ' · ' + b.headCommit.slice(0, 8),
      ]);
      const drafts = new Map<string, { hash: string; branch: string; revision: number }>();
      for (const branch of detail.branches) {
        if (!branch.dirty.isDirty) continue;
        const key = 'draft:' + branch.name;
        drafts.set(key, { hash: branch.headCommit, branch: branch.name, revision: branch.dirty.liveRevision });
        refs.push([key, branch.name + ` · ${tx("Studio draft · rev.")} ` + branch.dirty.liveRevision]);
      }
      for (const [hash, message] of histories)
        refs.push([hash, hash.slice(0, 8) + ' · ' + message.slice(0, 75)]);
      openDesign({
        title: detail.repo.name,
        refs,
        fromRef: mainBranch.headCommit,
        toRef: drafts.size === 1 ? [...drafts.keys()][0] : mainBranch.headCommit,
        request: (query, base, head) => {
          const left = drafts.get(base);
          const right = drafts.get(head);
          return api.design(slug, query, { base: left?.hash ?? base, head: right?.hash ?? head,
            baseDraft: left, headDraft: right });
        },
      });
    } catch (e) {
      ctx.toast(String(e), true);
    }
  });

  root.querySelector<HTMLButtonElement>('#sidebar-copy-mcp')?.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(mainWsDocId);
      ctx.toast(`${tx("Copied MCP document ID")}: ${mainWsDocId}`);
    } catch {
      ctx.toast(`MCP docId: ${mainWsDocId}`);
    }
  });

  return {
    mainEl: root.querySelector<HTMLElement>('#forge-main')!,
    modalEl: root.querySelector<HTMLElement>('#modal-root')!,
  };
}
