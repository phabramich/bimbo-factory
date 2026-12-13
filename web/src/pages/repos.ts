import { api, type RepoSummary } from '../api';
import { icon } from '../components/icons';
import { esc } from '../components/format';

export interface PageContext {
  navigate: (hash: string) => void;
  toast: (msg: string, isError?: boolean) => void;
  setBreadcrumbs: (items: Array<{ label: string; href?: string }>) => void;
}

export async function renderReposPage(root: HTMLElement, ctx: PageContext): Promise<void> {
  ctx.setBreadcrumbs([{ label: 'Объекты' }]);
  root.innerHTML = `<div class="card">Загрузка объектов…</div>`;

  let repos: RepoSummary[] = [];
  try {
    repos = await api.listRepos();
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка загрузки: ${esc(String(err))}</div>`;
    return;
  }

  const hasDemo = repos.some((r) => r.slug === 'jk-rechnoy');

  root.innerHTML = `
    <div class="page-header">
      <h1 class="page-title">Объекты <span class="count">${repos.length}</span></h1>
      <div class="actions-row">
        <button class="btn quiet" id="btn-seed-demo">
          ${hasDemo ? 'Пересоздать демо' : 'Загрузить демо «ЖК Речной»'}
        </button>
        <button class="btn btn-primary" id="btn-new-repo">${icon('plus')} Новый объект</button>
      </div>
    </div>
    ${repos.length ? `<label class="find">${icon('search')}<input class="input" type="search" aria-label="Поиск объектов" placeholder="Найти объект"></label>` : ''}
    <div id="repos-grid"></div>
    <div id="modal-root"></div>
  `;

  const grid = root.querySelector<HTMLElement>('#repos-grid')!;
  function renderList(query: string) {
    const matches = repos.filter((r) =>
      [r.name, r.slug, r.description].join(' ').toLowerCase().includes(query),
    );
    if (!matches.length) {
      grid.innerHTML = `<p class="empty">${repos.length ? 'Объекты не найдены.' : 'Создайте первый объект или загрузите демо, чтобы проверить модель «ЖК Речной».'}</p>`;
      return;
    }
    grid.innerHTML = `<div class="project-list">
      <div class="list-label"><span>Объект</span><span>Ветки</span><span>Коммиты</span><span>Открытые MR</span><span>Проверки</span></div>
      ${matches
        .map((r) => {
          const path = '#/repos/' + encodeURIComponent(r.slug);
          return `<article class="project-row">
          <div>
            <a class="item-title" href="${path}">${esc(r.name)}</a>
            <span class="mono meta">${esc(r.slug)}</span>
            ${r.description ? `<div class="meta">${esc(r.description)}</div>` : ''}
          </div>
          <a href="${path}/branches"><span class="compact-label">Ветки </span>${r.branchCount}</a>
          <a href="${path}/commits"><span class="compact-label">Коммиты </span>${r.commitCount}</a>
          <a href="${path}/mrs"><span class="compact-label">Открытые MR </span>${r.openMrCount}</a>
          <a href="${path}/pipelines">Пайплайны</a>
        </article>`;
        })
        .join('')}
    </div>`;
  }
  renderList('');
  root.querySelector<HTMLInputElement>('.find input')?.addEventListener('input', (e) => {
    renderList((e.target as HTMLInputElement).value.toLowerCase().trim());
  });

  root.querySelector<HTMLButtonElement>('#btn-seed-demo')?.addEventListener('click', async () => {
    try {
      if (
        hasDemo &&
        !window.confirm('Пересоздать «ЖК Речной»? Текущие ветки и изменения демо будут потеряны.')
      )
        return;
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
          <h3 style="margin-top:0;">Новый объект</h3>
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
