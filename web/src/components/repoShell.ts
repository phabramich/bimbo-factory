import { api, studioUrl, type RepoDetailResponse } from '../api';
import type { PageContext } from '../pages/repos';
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
  const mainBranch =
    detail.branches.find((b) => b.name === detail.repo.defaultBranch) ?? detail.branches[0];
  const mainWsDocId = mainBranch?.workspaceDocId ?? `ws:${slug}:${detail.repo.defaultBranch}`;

  const navItems: Array<{
    key: ForgeNavSection;
    label: string;
    icon: string;
    href: string;
    count?: number;
    accentDot?: 'amber' | 'blue';
  }> = [
    {
      key: 'overview',
      label: 'Обзор объекта',
      icon: '📊',
      href: `#/repos/${encSlug}`,
    },
    {
      key: 'mrs',
      label: 'Merge Requests',
      icon: '🔀',
      href: `#/repos/${encSlug}/mrs`,
      count: detail.openMrCount,
    },
    {
      key: 'pipelines',
      label: 'Пайплайны (CI/AI)',
      icon: '⚙️',
      href: `#/repos/${encSlug}/pipelines`,
      count: detail.pipelineCount,
    },
    {
      key: 'branches',
      label: 'Ветки и Workspaces',
      icon: '🌿',
      href: `#/repos/${encSlug}/branches`,
      count: detail.branches.length,
      accentDot: dirtyCount > 0 ? 'amber' : undefined,
    },
    {
      key: 'commits',
      label: 'Коммиты',
      icon: '📜',
      href: `#/repos/${encSlug}/commits`,
      count: detail.totalCommitCount,
    },
    {
      key: 'artifacts',
      label: 'Артефакты сборки',
      icon: '📦',
      href: `#/repos/${encSlug}/artifacts`,
      count: detail.artifactCount,
    },
    {
      key: 'library',
      label: 'Библиотека семейств',
      icon: '📚',
      href: `#/repos/${encSlug}/library`,
      count: detail.libraryFamilyCount,
    },
    {
      key: 'standards',
      label: 'Стандарты',
      icon: '📏',
      href: `#/repos/${encSlug}/standards`,
    },
  ];

  root.innerHTML = `
    <div class="forge-shell">
      <aside class="forge-sidebar">
        <a class="sidebar-back-link" href="#/">← Все объекты</a>

        <div class="sidebar-repo-head">
          <div class="sidebar-repo-name">${esc(detail.repo.name)}</div>
          <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin-top:4px;">
            <span class="badge badge-muted mono">${esc(slug)}</span>
            <span class="badge badge-info mono">${esc(detail.repo.defaultBranch)}</span>
          </div>
        </div>

        <nav class="forge-nav">
          ${navItems
            .map(
              (item) => `
            <a
              class="forge-nav-item ${activeSection === item.key ? 'active' : ''}"
              href="${item.href}"
            >
              <span class="nav-left">
                <span class="nav-icon">${item.icon}</span>
                <span>${esc(item.label)}</span>
              </span>
              <span style="display:flex;align-items:center;gap:5px;">
                ${item.accentDot ? `<span class="nav-dot ${item.accentDot}" title="Есть незакоммиченные правки в 3D Studio"></span>` : ''}
                ${typeof item.count === 'number' ? `<span class="nav-pill">${item.count}</span>` : ''}
              </span>
            </a>
          `,
            )
            .join('')}
        </nav>

        <button id="analyze-project" class="btn btn-sm">Анализ модели</button>
        <div class="sidebar-footer">
          <div style="font-size:11px;font-weight:700;text-transform:uppercase;color:var(--text-faint);margin-bottom:6px;">
            3D Рабочее место (${esc(detail.repo.defaultBranch)})
          </div>
          <a
            class="btn btn-sm btn-primary"
            style="width:100%;"
            href="${studioUrl(mainWsDocId)}"
            target="_blank"
            rel="noreferrer"
          >
            Открыть в 3D Studio ↗
          </a>
          <div style="display:flex;align-items:center;gap:6px;margin-top:8px;">
            <code class="mono" style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:11px;background:var(--surface-muted);padding:3px 6px;border-radius:5px;border:1px solid var(--border);">${esc(mainWsDocId)}</code>
            <button class="btn btn-sm" id="sidebar-copy-mcp" title="Копировать MCP docId">MCP</button>
          </div>
        </div>
      </aside>

      <section class="forge-main" id="forge-main"></section>
    </div>
    <div id="modal-root"></div>
  `;

  root.querySelector('#analyze-project')?.addEventListener('click',async()=>{
    try {
      const [{openDesign}, histories] = await Promise.all([
        import('../../../vendor/bimbo-core/clients/viewer/src/design'),
        Promise.all(detail.branches.map(b=>api.listCommits(slug,b.headCommit,60)))
      ]);
      if(!root.querySelector('#analyze-project'))return;
      const refs:[string,string][]=detail.branches.map(b=>[b.headCommit,b.name+' · '+b.headCommit.slice(0,8)]);
      const unique=new Map(histories.flat().map(c=>[c.hash,c.message]));
      for(const [hash,message] of unique)refs.push([hash,hash.slice(0,8)+' · '+message.slice(0,75)]);
      openDesign({title:detail.repo.name+' · зафиксированные версии',refs,
        fromRef:mainBranch.headCommit, toRef:mainBranch.headCommit,
        request:(query,base,head)=>api.design(slug,query,{base,head})});
    }catch(e){ctx.toast(String(e),true)}
  });

  root.querySelector<HTMLButtonElement>('#sidebar-copy-mcp')?.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(mainWsDocId);
      ctx.toast(`Скопирован docId для MCP: ${mainWsDocId}`);
    } catch {
      ctx.toast(`MCP docId: ${mainWsDocId}`);
    }
  });

  return {
    mainEl: root.querySelector<HTMLElement>('#forge-main')!,
    modalEl: root.querySelector<HTMLElement>('#modal-root')!,
  };
}
