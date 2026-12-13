import { api, type AssetRecord, type FamilyRecord, type FamilyPreviewResponse, type Aabb3 } from '../api';
import { esc, fmtDate } from './format';
import type { PageContext } from '../pages/repos';

function modal(host: HTMLElement, label: string, content: string) {
  host.innerHTML = `<div class="modal-backdrop"><section class="modal" role="dialog" aria-label="${esc(label)}" style="max-width:660px;max-height:88vh;overflow:auto">
    <div style="display:flex;justify-content:space-between;align-items:center"><h3>${esc(label)}</h3>
    <button class="btn btn-sm" data-cancel>Закрыть</button></div>${content}</section></div>`;
  const panel = host.querySelector<HTMLElement>('.modal')!;
  panel.querySelector('[data-cancel]')!.addEventListener('click', () => host.replaceChildren());
  return panel;
}
function dimensions(bounds?: Aabb3) {
  if (!bounds) return '—';
  return bounds.max.map((x, i) => Math.round((x - bounds.min[i]) * 1000)).join(' × ') + ' мм';
}

export async function showVersions(
  host: HTMLElement,
  fam: FamilyRecord,
  preview: FamilyPreviewResponse,
  assets: AssetRecord[],
  ctx: PageContext,
  activate: (version: FamilyRecord) => Promise<void>,
  reload: () => Promise<void>,
) {
  const versions = await api.familyVersions(fam.id);
  const canPublish = versions[0].version === fam.version;
  const panel = modal(
    host,
    'Версии семейства',
    `
    <p>Публикация меняет каталог. Вставленные экземпляры остаются на выбранном выпуске.</p>
    ${versions
      .map(
        (v, i) => `<div style="margin:10px 0;padding:12px;background:var(--surface-muted);border-radius:8px">
      <strong>v${esc(v.version)} · ${esc(v.name)}</strong> ${i ? '' : '· текущая'} <small>${fmtDate(v.createdAtMs)}</small>
      <p>${esc(v.description)}</p>
      ${v.assetSha256 ? `<a class="btn btn-sm" href="${api.assetDownloadUrl(v.assetSha256)}">GLB · ${esc(v.assetSha256.slice(0, 10))}</a>` : ''}
      <button class="btn btn-sm" data-choose="${i}" ${v.version === fam.version ? 'disabled' : ''}>${v.version === fam.version ? 'Выбрана' : 'Выбрать версию'}</button>
    </div>`,
      )
      .join('')}
    ${
      canPublish
        ? `<form style="display:grid;gap:12px">
      <h3>Новый выпуск</h3>
      <label>Версия <input class="input" aria-label="Новая версия" name="version" placeholder="Например, 2.1.0" required maxlength="48"></label>
      <label>Название <input class="input" name="title" value="${esc(fam.name)}" required maxlength="256"></label>
      <label>Описание <textarea class="input" name="description">${esc(fam.description)}</textarea></label>
      ${
        preview.evaluated.shape.kind === 'meshRef'
          ? `<label>Файл GLB <select class="select" name="asset">
      <option value="">Оставить текущий</option>${assets
        .filter((a) => a.format === 'glb' && a.sha256 !== fam.assetSha256)
        .map((a) => `<option value="${esc(a.sha256)}">${esc(a.name)} · ${esc(a.sha256.slice(0, 8))}</option>`)
        .join('')}</select></label>`
          : ''
      }
      ${
        fam.kind === 'parametric'
          ? `<div>Начальные параметры из карточки · ${dimensions(preview.evaluated.bbox)}
        ${fam.paramsSchema.map((d) => `<br><small>${esc(d.label)} · ${esc(String(preview.evaluated.resolvedParams[d.key]))}</small>`).join('')}</div>`
          : ''
      }
      <button class="btn btn-primary" type="submit">Опубликовать версию</button>
    </form>`
        : '<small>Выберите текущую версию для следующей публикации.</small>'
    }`,
  );
  panel.querySelectorAll<HTMLButtonElement>('[data-choose]').forEach(
    (btn) =>
      (btn.onclick = async () => {
        try {
          await activate(versions[Number(btn.dataset.choose)]);
          host.replaceChildren();
        } catch (e) {
          ctx.toast(String(e), true);
        }
      }),
  );
  const form = panel.querySelector('form');
  if (!form) return;
  form.onsubmit = async (ev) => {
    ev.preventDefault();
    const data = new FormData(form);
    const submit = form.querySelector('button')!;
    submit.disabled = true;
    try {
      const payload: Record<string, unknown> = {
        expectedVersion: fam.version,
        version: String(data.get('version')).trim(),
        name: data.get('title'),
        description: data.get('description'),
        params: preview.evaluated.resolvedParams,
      };
      if (data.get('asset')) {
        const sha = String(data.get('asset'));
        const { measureFamily } = await import('../viewer/reviewAssets');
        const box = await measureFamily(sha, new AbortController().signal);
        Object.assign(payload, { assetSha256: sha, bboxMin: box.min, bboxMax: box.max });
      }
      if (!panel.isConnected) return;
      const saved = await api.publishFamily(fam.id, payload);
      ctx.toast('В библиотеке опубликована версия ' + saved.version);
      if (panel.isConnected) await reload();
    } catch (error) {
      ctx.toast(String(error), true);
      submit.disabled = false;
    }
  };
}

export async function showUpdate(
  host: HTMLElement,
  slug: string,
  preview: FamilyPreviewResponse,
  ctx: PageContext,
) {
  const project = await api.getRepo(slug);
  const { family, evaluated } = preview;
  const branches = [...project.branches].sort((a, b) => Number(a.protected) - Number(b.protected));
  const panel = modal(
    host,
    'Замена типа в ветке',
    `
    <p>Целевой тип <strong>${esc(evaluated.typeName)} · v${esc(family.version)}</strong> · ${dimensions(evaluated.bbox)}</p>
    <p>Все экземпляры одного выбранного типа получат параметры из карточки. Положение и ID сохранятся. Изменения попадут в рабочую копию без коммита.</p>
    <label>Ветка <select class="select" aria-label="Ветка" data-branch>${branches.map((b) => `<option value="${esc(b.name)}">${esc(b.name)}${b.dirty.isDirty ? ' · есть правки' : ''}</option>`).join('')}</select></label>
    <div data-types style="margin:16px 0"></div><div data-check></div>`,
  );
  const branch = panel.querySelector<HTMLSelectElement>('[data-branch]')!;
  const types = panel.querySelector<HTMLElement>('[data-types]')!;
  const report = panel.querySelector<HTMLElement>('[data-check]')!;
  let seq = 0;
  async function load() {
    const token = ++seq;
    report.replaceChildren();
    types.textContent = 'Поиск типов…';
    const query = {
      branch: branch.value,
      familyId: family.id,
      version: family.version,
      params: evaluated.resolvedParams,
    };
    try {
      const res = await api.updateFamily(slug, query);
      if (token !== seq) return;
      if (!res.types.length) {
        types.textContent = 'В ветке нет других типов этого семейства.';
        return;
      }
      types.innerHTML = `<label>Исходный тип <select class="select" aria-label="Исходный тип">${res.types.map((t) => `<option value="${esc(t.typeId)}">v${esc(t.version)} · ${esc(t.name)} · ${t.count} шт. · ${esc(t.typeId.slice(-8))}</option>`).join('')}</select></label>`;
      const select = types.querySelector('select')!;
      async function plan() {
        const ticket = ++seq;
        const params = { ...query, fromType: select.value };
        report.textContent = 'Проверка модели…';
        try {
          const review = await api.updateFamily(slug, params);
          if (ticket !== seq || !review.token) return;
          report.innerHTML = `
            <strong>Затронуто ${review.instances?.length} экз. · ревизия ${review.revision}</strong>
            <p>${dimensions(review.before?.bbox)} → ${dimensions(review.after?.bbox)} · соединители ${review.before?.ports} → ${review.after?.ports}</p>
            <ul>${review.instances?.map((i) => `<li>${esc(i.name)} · ${esc(i.storey)} · ${esc(i.id)}</li>`).join('')}</ul>
            <p>Диагностика модели после замены · ${review.diagnostics?.length ?? 0} замечаний</p>
            <button class="btn btn-primary" data-apply>Применить в рабочей копии</button>`;
          const apply = report.querySelector('button')!;
          apply.onclick = async () => {
            apply.disabled = branch.disabled = select.disabled = true;
            try {
              const saved = await api.updateFamily(slug, { ...params, applyToken: review.token });
              ctx.toast('Тип заменён. Ревизия ' + saved.appliedRevision);
              if (panel.isConnected) host.replaceChildren();
            } catch (e) {
              if (panel.isConnected) {
                report.textContent = String(e);
                branch.disabled = select.disabled = false;
              }
            }
          };
        } catch (e) {
          if (ticket === seq) report.textContent = String(e);
        }
      }
      select.onchange = () => void plan();
      await plan();
    } catch (e) {
      if (token === seq) types.textContent = String(e);
    }
  }
  branch.onchange = () => void load();
  await load();
}
