import { api, type RepoSummary } from '../api';

export interface PageContext {
  navigate: (hash: string) => void;
  toast: (msg: string, isError?: boolean) => void;
  setBreadcrumbs: (items: Array<{ label: string; href?: string }>) => void;
}

function escapeHtml(s: string): string {
  return s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

export async function renderReposPage(root: HTMLElement, ctx: PageContext): Promise<void> {
  ctx.setBreadcrumbs([{ label: 'Объекты (репозитории)' }]);
  root.innerHTML = `<div class="card">Загрузка объектов…</div>`;

  let repos: RepoSummary[] = [];
  try {
    repos = await api.listRepos();
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка загрузки: ${escapeHtml(String(err))}</div>`;
    return;
  }

  const hasDemo = repos.some((r) => r.slug === 'jk-rechnoy');

  root.innerHTML = `
    <div class="page-header">
      <div>
        <h1 class="page-title">BIM Design Factory — Объекты строительства</h1>
        <p class="page-subtitle">
          Каждый объект — отдельный репозиторий с живыми ветками (BIMbo 3D Studio + MCP), коммитами и Merge Request гейтами.
        </p>
      </div>
      <div class="actions-row">
        <button class="btn btn-primary" id="btn-seed-demo">
          ${hasDemo ? 'Пересоздать демо «ЖК Речной»' : 'Загрузить демо «ЖК Речной»'}
        </button>
        <button class="btn" id="btn-new-repo">+ Новый объект</button>
      </div>
    </div>

    <div id="repos-grid" class="grid-cards"></div>
    <div id="modal-root"></div>
  `;

  const grid = root.querySelector<HTMLElement>('#repos-grid')!;
  if (repos.length === 0) {
    grid.innerHTML = `
      <div class="card" style="grid-column: 1 / -1;">
        <h3 style="margin-top:0;">Пока нет ни одного объекта</h3>
        <p style="color:var(--text-muted);">
          Нажмите «Загрузить демо «ЖК Речной»», чтобы развернуть 2-этажную секцию с открытыми Merge Request, 3D-коллизией, нарушениями корпоративных стандартов и AI авто-фиксами в 1 клик.
        </p>
      </div>
    `;
  } else {
    grid.innerHTML = repos
      .map(
        (r) => `
      <div class="card" style="display:flex;flex-direction:column;justify-content:space-between;gap:12px;">
        <div>
          <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
            <a href="#/repos/${encodeURIComponent(r.slug)}" style="font-size:17px;font-weight:700;">
              ${escapeHtml(r.name)}
            </a>
            <span class="badge badge-muted mono">${escapeHtml(r.slug)}</span>
          </div>
          <p style="margin:6px 0 0;color:var(--text-muted);font-size:13px;">
            ${escapeHtml(r.description || 'BIM-репозиторий объекта строительства')}
          </p>
        </div>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap;padding-top:8px;border-top:1px solid var(--border);">
          <div class="actions-row" style="gap:6px;">
            <span class="badge badge-info">Веток: ${r.branchCount}</span>
            <span class="badge badge-muted">Коммитов: ${r.commitCount}</span>
            <span class="badge ${r.openMrCount > 0 ? 'badge-warn' : 'badge-pass'}">
              Открытых MR: ${r.openMrCount}
            </span>
          </div>
          <a class="btn btn-sm btn-primary" href="#/repos/${encodeURIComponent(r.slug)}">Открыть</a>
        </div>
      </div>
    `,
      )
      .join('');
  }

  root.querySelector<HTMLButtonElement>('#btn-seed-demo')?.addEventListener('click', async () => {
    try {
      const res = await api.seedDemo(hasDemo);
      ctx.toast(res.message);
      await renderReposPage(root, ctx);
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });

  root.querySelector<HTMLButtonElement>('#btn-new-repo')?.addEventListener('click', () => {
    const modalRoot = root.querySelector<HTMLElement>('#modal-root')!;
    modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">Создать новый объект (репозиторий)</h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">Slug (латиница, цифры, дефис)</div>
              <input class="input mono" id="new-slug" placeholder="jk-severny-s1" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">Название объекта</div>
              <input class="input" id="new-name" placeholder="ЖК Северный — Секция 1" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);margin-bottom:3px;">Описание</div>
              <textarea class="textarea" id="new-desc" placeholder="Корпус 2, монолитный каркас"></textarea>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="modal-cancel">Отмена</button>
            <button class="btn btn-primary" id="modal-submit">Создать</button>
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
        ctx.toast(`Репозиторий ${slug} создан`);
        ctx.navigate(`#/repos/${encodeURIComponent(slug)}`);
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  });
}
