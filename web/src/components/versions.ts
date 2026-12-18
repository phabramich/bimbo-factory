import { tx } from '../i18n';
import { api, type AssetRecord, type FamilyRecord, type FamilyPreviewResponse, type Aabb3 } from '../api';
import { esc, fmtDate } from './format';
import type { PageContext } from '../pages/repos';

function modal(host: HTMLElement, label: string, content: string) {
  host.innerHTML = `<div class="modal-backdrop"><section class="modal" role="dialog" aria-label="${esc(label)}" style="max-width:660px;max-height:88vh;overflow:auto">
    <div style="display:flex;justify-content:space-between;align-items:center"><h3>${esc(label)}</h3>
    <button class="btn btn-sm" data-cancel>${tx("Close")}</button></div>${content}</section></div>`;
  const panel = host.querySelector<HTMLElement>('.modal')!;
  panel.querySelector('[data-cancel]')!.addEventListener('click', () => host.replaceChildren());
  return panel;
}
function dimensions(bounds?: Aabb3) {
  if (!bounds) return '—';
  return bounds.max.map((x, i) => Math.round((x - bounds.min[i]) * 1000)).join(' × ') + ` ${tx("mm")}`;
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
    tx("Family versions"),
    `
    <p>${tx("Publishing updates the catalog. Existing instances keep their selected version.")}</p>
    ${versions
      .map(
        (v, i) => `<div class="version-row">
      <strong>v${esc(v.version)} · ${esc(v.name)}</strong> ${i ? '' : `· ${tx("current")}`} <small>${fmtDate(v.createdAtMs)}</small>
      <p>${esc(v.description)}</p>
      ${v.assetSha256 ? `<a class="btn btn-sm" href="${api.assetDownloadUrl(v.assetSha256)}">GLB · ${esc(v.assetSha256.slice(0, 10))}</a>` : ''}
      <button class="btn btn-sm" data-choose="${i}" ${v.version === fam.version ? 'disabled' : ''}>${v.version === fam.version ? tx("Selected") : tx("Select version")}</button>
    </div>`,
      )
      .join('')}
    ${
      canPublish
        ? `<form style="display:grid;gap:12px">
      <h3>${tx("New release")}</h3>
      <label>${tx("Version")} <input class="input" aria-label="${tx("New version")}" name="version" placeholder="${tx("e.g. 2.1.0")}" required maxlength="48"></label>
      <label>${tx("Name")} <input class="input" name="title" value="${esc(fam.name)}" required maxlength="256"></label>
      <label>${tx("Description")} <textarea class="input" name="description">${esc(fam.description)}</textarea></label>
      ${
        preview.evaluated.shape.kind === 'meshRef'
          ? `<label>${tx("GLB file")} <select class="select" name="asset">
      <option value="">${tx("Keep current")}</option>${assets
        .filter((a) => a.format === 'glb' && a.sha256 !== fam.assetSha256)
        .map((a) => `<option value="${esc(a.sha256)}">${esc(a.name)} · ${esc(a.sha256.slice(0, 8))}</option>`)
        .join('')}</select></label>`
          : ''
      }
      ${
        fam.kind === 'parametric'
          ? `<div>${tx("Initial values from the form")} · ${dimensions(preview.evaluated.bbox)}
        ${fam.paramsSchema.map((d) => `<br><small>${esc(d.label)} · ${esc(String(preview.evaluated.resolvedParams[d.key]))}</small>`).join('')}</div>`
          : ''
      }
      <button class="btn btn-primary" type="submit">${tx("Publish version")}</button>
    </form>`
        : `<small>${tx("Select the current version before publishing a new one.")}</small>`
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
      ctx.toast(`${tx("Published version")} ` + saved.version);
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
    tx("Replace type in branch"),
    `
    <p>${tx("Target type")} <strong>${esc(evaluated.typeName)} · v${esc(family.version)}</strong> · ${dimensions(evaluated.bbox)}</p>
    <p>${tx("All instances of the selected type will use these parameters. Their placement and IDs stay the same. Review the working copy before committing.")}</p>
    <label>${tx("Branch")} <select class="select" aria-label="${tx("Branch")}" data-branch>${branches.map((b) => `<option value="${esc(b.name)}">${esc(b.name)}${b.dirty.isDirty ? ` · ${tx("uncommitted edits")}` : ''}</option>`).join('')}</select></label>
    <div data-types style="margin:16px 0"></div><div data-check></div>`,
  );
  const branch = panel.querySelector<HTMLSelectElement>('[data-branch]')!;
  const types = panel.querySelector<HTMLElement>('[data-types]')!;
  const report = panel.querySelector<HTMLElement>('[data-check]')!;
  let seq = 0;
  async function load() {
    const token = ++seq;
    report.replaceChildren();
    types.textContent = tx("Finding types…");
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
        types.textContent = tx("No other types of this family on this branch.");
        return;
      }
      types.innerHTML = `<label>${tx("Source type")} <select class="select" aria-label="${tx("Source type")}">${res.types.map((t) => `<option value="${esc(t.typeId)}">v${esc(t.version)} · ${esc(t.name)} · ${t.count} ${tx("items")} · ${esc(t.typeId.slice(-8))}</option>`).join('')}</select></label>`;
      const select = types.querySelector('select')!;
      async function plan() {
        const ticket = ++seq;
        const params = { ...query, fromType: select.value };
        report.textContent = tx("Checking model…");
        try {
          const review = await api.updateFamily(slug, params);
          if (ticket !== seq || !review.token) return;
          report.innerHTML = `
            <strong>${tx("Affected")} ${review.instances?.length} ${tx("instances · revision")} ${review.revision}</strong>
            <p>${dimensions(review.before?.bbox)} → ${dimensions(review.after?.bbox)} · ${tx("connectors")} ${review.before?.ports} → ${review.after?.ports}</p>
            <ul>${review.instances?.map((i) => `<li>${esc(i.name)} · ${esc(i.storey)} · ${esc(i.id)}</li>`).join('')}</ul>
            <p>${tx("Model diagnostics after replacement")} · ${review.diagnostics?.length ?? 0} ${tx("findings")}</p>
            <button class="btn btn-primary" data-apply>${tx("Apply to working copy")}</button>`;
          const apply = report.querySelector('button')!;
          apply.onclick = async () => {
            apply.disabled = branch.disabled = select.disabled = true;
            try {
              const saved = await api.updateFamily(slug, { ...params, applyToken: review.token });
              ctx.toast(`${tx("Type replaced. Revision")} ` + saved.appliedRevision);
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
