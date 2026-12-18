import { tx } from '../i18n';
import { api, type RepoSummary } from '../api';
import { icon } from '../components/icons';
import { esc } from '../components/format';

export interface PageContext {
  navigate: (hash: string) => void;
  toast: (msg: string, isError?: boolean) => void;
  setBreadcrumbs: (items: Array<{ label: string; href?: string }>) => void;
}

export async function renderReposPage(root: HTMLElement, ctx: PageContext): Promise<void> {
  ctx.setBreadcrumbs([{ label: tx("Projects") }]);
  root.innerHTML = `<div class="card">${tx("Loading projects…")}</div>`;

  let repos: RepoSummary[] = [];
  try {
    repos = await api.listRepos();
  } catch (err) {
    root.innerHTML = `<div class="card">${tx("Could not load")}: ${esc(String(err))}</div>`;
    return;
  }

  const hasDemo = repos.some((r) => r.slug === 'swiss-dwellings-plumbing');

  root.innerHTML = `
    <div class="page-header">
      <h1 class="page-title">${tx("Projects")} <span class="count">${repos.length}</span></h1>
      <div class="actions-row">
        <button class="btn quiet" id="btn-seed-demo">
          ${hasDemo ? tx("Open demo") : tx("Load Swiss Dwellings")}
        </button>
        <button class="btn btn-primary" id="btn-new-repo">${icon('plus')} ${tx("New project")}</button>
      </div>
    </div>
    ${repos.length ? `<label class="find">${icon('search')}<input class="input" type="search" aria-label="${tx("Search projects")}" placeholder="${tx("Find a project")}"></label>` : ''}
    <div id="repos-grid"></div>
    <div id="modal-root"></div>
  `;

  const grid = root.querySelector<HTMLElement>('#repos-grid')!;
  function renderList(query: string) {
    const matches = repos.filter((r) =>
      [r.name, r.slug, r.description].join(' ').toLowerCase().includes(query),
    );
    if (!matches.length) {
      grid.innerHTML = `<p class="empty">${repos.length ? tx("No projects found.") : tx("Create a project or load the Swiss Dwellings example.")}</p>`;
      return;
    }
    grid.innerHTML = `<div class="project-list">
      <div class="list-label"><span>${tx("Project")}</span><span>${tx("Branches")}</span><span>${tx("Commits")}</span><span>${tx("Open MRs")}</span><span>${tx("Checks")}</span></div>
      ${matches
        .map((r) => {
          const path = '#/repos/' + encodeURIComponent(r.slug);
          return `<article class="project-row">
          <div>
            <a class="item-title" href="${path}">${esc(r.name)}</a>
            <span class="mono meta">${esc(r.slug)}</span>
            ${r.description ? `<div class="meta">${esc(r.description)}</div>` : ''}
          </div>
          <a href="${path}/branches"><span class="compact-label">${tx("Branches")} </span>${r.branchCount}</a>
          <a href="${path}/commits"><span class="compact-label">${tx("Commits")} </span>${r.commitCount}</a>
          <a href="${path}/mrs"><span class="compact-label">${tx("Open MRs")} </span>${r.openMrCount}</a>
          <a href="${path}/pipelines">${tx("Pipelines")}</a>
        </article>`;
        })
        .join('')}
    </div>`;
  }
  renderList('');
  root.querySelector<HTMLInputElement>('.find input')?.addEventListener('input', (e) => {
    renderList((e.target as HTMLInputElement).value.toLowerCase().trim());
  });

  root.querySelector<HTMLButtonElement>('#btn-seed-demo')?.addEventListener('click', async (event) => {
    const button = event.currentTarget as HTMLButtonElement;
    button.disabled = true;
    try {
      await api.seedPlumbingDemo();
      ctx.navigate('#/repos/swiss-dwellings-plumbing/mr/1/3d');
    } catch (err) {
      button.disabled = false;
      ctx.toast(String(err), true);
    }
  });

  root.querySelector<HTMLButtonElement>('#btn-new-repo')?.addEventListener('click', () => {
    const modalRoot = root.querySelector<HTMLElement>('#modal-root')!;
    modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">${tx("New project")}</h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">Slug (${tx("Latin letters, numbers, hyphens)")}</div>
              <input class="input mono" id="new-slug" placeholder="north-park-1" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">${tx("Project name")}</div>
              <input class="input" id="new-name" placeholder="${tx("North Park — Block 1")}" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">${tx("Description")}</div>
              <textarea class="textarea" id="new-desc" placeholder="${tx("Building 2, concrete frame")}"></textarea>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="modal-cancel">${tx("Cancel")}</button>
            <button class="btn btn-primary" id="modal-submit">${tx("Create")}</button>
          </div>
        </div>
      </div>
    `;
    modalRoot.querySelector('#modal-cancel')?.addEventListener('click', () => {
      modalRoot.innerHTML = '';
    });
    modalRoot.querySelector('#modal-submit')?.addEventListener('click', async () => {
      const slug = (modalRoot.querySelector<HTMLInputElement>('#new-slug')?.value ?? '').trim();
      const name = (modalRoot.querySelector<HTMLInputElement>('#new-name')?.value ?? '').trim();
      const description = (modalRoot.querySelector<HTMLTextAreaElement>('#new-desc')?.value ?? '').trim();
      try {
        await api.createRepo({ slug, name, description });
        modalRoot.innerHTML = '';
        ctx.toast(`${tx("Repository")} ${slug} ${tx("created")}`);
        ctx.navigate(`#/repos/${encodeURIComponent(slug)}`);
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  });
}
