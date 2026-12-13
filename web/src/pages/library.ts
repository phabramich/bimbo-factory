import {
  api,
  studioUrl,
  type AssetRecord,
  type EvaluatedFamily,
  type FamilyPreviewResponse,
  type FamilyRecord,
  type Point3,
  type RepoDetailResponse,
  type RepoSummary,
} from '../api';
import { esc, fmtBytes, fmtDate } from '../components/format';
import { renderRepoShell } from '../components/repoShell';
import type { PageContext } from './repos';

type LibraryTab = 'families' | 'assets';

function matColorMap(evaluated: EvaluatedFamily): Map<string, string> {
  const m = new Map<string, string>();
  for (const spec of evaluated.requiredMaterials) {
    m.set(spec.id, spec.color);
  }
  return m;
}

function renderFamilyBlueprintSvg(evaluated: EvaluatedFamily): string {
  const colors = matColorMap(evaluated);
  const b = evaluated.bbox;
  const w = Math.max(b.max[0] - b.min[0], 0.2);
  const d = Math.max(b.max[1] - b.min[1], 0.2);
  const h = Math.max(b.max[2] - b.min[2], 0.2);

  // Two viewports side by side in 520x190 SVG: Left = Plan (X-Y), Right = Front Elevation (X-Z)
  const pad = 22;
  const panelW = 220;
  const panelH = 140;
  const topScale = Math.min((panelW - 16) / w, (panelH - 16) / d);
  const frontScale = Math.min((panelW - 16) / w, (panelH - 16) / h);

  const cxPlan = pad + panelW / 2;
  const cyPlan = 26 + panelH / 2;
  const cxFront = 276 + panelW / 2;
  const yFrontBottom = 26 + panelH - 12;

  const mapPlanX = (x: number) => cxPlan + (x - 0.5 * (b.min[0] + b.max[0])) * topScale;
  const mapPlanY = (y: number) => cyPlan - (y - 0.5 * (b.min[1] + b.max[1])) * topScale;

  const mapFrontX = (x: number) => cxFront + (x - 0.5 * (b.min[0] + b.max[0])) * frontScale;
  const mapFrontZ = (z: number) => yFrontBottom - (z - b.min[2]) * frontScale;

  const planShapes: string[] = [];
  const frontShapes: string[] = [];

  if (evaluated.shape.kind === 'primitives' && Array.isArray(evaluated.shape.items)) {
    for (const prim of evaluated.shape.items) {
      const fill = (prim.materialId && colors.get(prim.materialId)) || '#94a3b8';
      if (prim.kind === 'box' && prim.min && prim.max) {
        const px0 = mapPlanX(prim.min[0]);
        const px1 = mapPlanX(prim.max[0]);
        const py0 = mapPlanY(prim.max[1]);
        const py1 = mapPlanY(prim.min[1]);
        planShapes.push(
          `<rect x="${Math.min(px0, px1).toFixed(1)}" y="${Math.min(py0, py1).toFixed(1)}" width="${Math.max(Math.abs(px1 - px0), 1.5).toFixed(1)}" height="${Math.max(Math.abs(py1 - py0), 1.5).toFixed(1)}" fill="${esc(fill)}" fill-opacity="0.88" stroke="#1e293b" stroke-width="0.9" />`,
        );

        const fx0 = mapFrontX(prim.min[0]);
        const fx1 = mapFrontX(prim.max[0]);
        const fz0 = mapFrontZ(prim.max[2]);
        const fz1 = mapFrontZ(prim.min[2]);
        frontShapes.push(
          `<rect x="${Math.min(fx0, fx1).toFixed(1)}" y="${Math.min(fz0, fz1).toFixed(1)}" width="${Math.max(Math.abs(fx1 - fx0), 1.5).toFixed(1)}" height="${Math.max(Math.abs(fz1 - fz0), 1.5).toFixed(1)}" fill="${esc(fill)}" fill-opacity="0.9" stroke="#1e293b" stroke-width="0.9" />`,
        );
      } else if (prim.kind === 'cylinder' && prim.base && prim.radius) {
        const rPlan = Math.max(prim.radius * topScale, 2.5);
        planShapes.push(
          `<circle cx="${mapPlanX(prim.base[0]).toFixed(1)}" cy="${mapPlanY(prim.base[1]).toFixed(1)}" r="${rPlan.toFixed(1)}" fill="${esc(fill)}" stroke="#1e293b" stroke-width="0.9" />`,
        );
        const cylH = (prim.height ?? 0.2) * frontScale;
        const fx = mapFrontX(prim.base[0] - prim.radius);
        const fw = Math.max(2 * prim.radius * frontScale, 3);
        const fz = mapFrontZ(prim.base[2] + (prim.height ?? 0.2));
        frontShapes.push(
          `<rect x="${fx.toFixed(1)}" y="${fz.toFixed(1)}" width="${fw.toFixed(1)}" height="${Math.max(cylH, 2).toFixed(1)}" fill="${esc(fill)}" stroke="#1e293b" stroke-width="0.9" />`,
        );
      }
    }
  } else {
    // Fallback schematic bbox for external MeshRef (.glb) family
    const pw = w * topScale;
    const pd = d * topScale;
    planShapes.push(
      `<rect x="${(cxPlan - pw / 2).toFixed(1)}" y="${(cyPlan - pd / 2).toFixed(1)}" width="${pw.toFixed(1)}" height="${pd.toFixed(1)}" fill="#dbeafe" stroke="#2563eb" stroke-width="1.4" stroke-dasharray="4 3" />`,
    );
    const fw = w * frontScale;
    const fh = h * frontScale;
    frontShapes.push(
      `<rect x="${(cxFront - fw / 2).toFixed(1)}" y="${(yFrontBottom - fh).toFixed(1)}" width="${fw.toFixed(1)}" height="${fh.toFixed(1)}" fill="#dbeafe" stroke="#2563eb" stroke-width="1.4" stroke-dasharray="4 3" />`,
    );
  }

  for (const conn of evaluated.connectors) {
    planShapes.push(
      `<circle cx="${mapPlanX(conn.position[0]).toFixed(1)}" cy="${mapPlanY(conn.position[1]).toFixed(1)}" r="4.2" fill="#f59e0b" stroke="#fff" stroke-width="1.2"><title>${esc(conn.id)} (${esc(conn.domain)})</title></circle>`,
    );
    frontShapes.push(
      `<circle cx="${mapFrontX(conn.position[0]).toFixed(1)}" cy="${mapFrontZ(conn.position[2]).toFixed(1)}" r="4.2" fill="#f59e0b" stroke="#fff" stroke-width="1.2"><title>${esc(conn.id)} (${esc(conn.domain)})</title></circle>`,
    );
  }

  return `
    <svg class="family-preview-svg" viewBox="0 0 520 188" xmlns="http://www.w3.org/2000/svg">
      <rect x="0" y="0" width="520" height="188" rx="8" fill="#f8fafc" />
      <text x="${pad}" y="17" font-size="11" font-weight="700" fill="#475569">ПЛАН X–Y (${w.toFixed(2)} × ${d.toFixed(2)} м)</text>
      <text x="276" y="17" font-size="11" font-weight="700" fill="#475569">ФАСАД X–Z (H = ${h.toFixed(2)} м)</text>
      <line x1="260" y1="10" x2="260" y2="178" stroke="#e2e8f0" stroke-width="1" />
      <line x1="276" y1="${yFrontBottom}" x2="${276 + panelW}" y2="${yFrontBottom}" stroke="#cbd5e1" stroke-width="1" stroke-dasharray="3 3" />
      ${planShapes.join('')}
      ${frontShapes.join('')}
    </svg>
  `;
}

export async function renderLibraryPage(
  root: HTMLElement,
  ctx: PageContext,
  opts?: { repoSlug?: string; initialTab?: LibraryTab },
): Promise<void> {
  const repoSlug = opts?.repoSlug;
  let activeTab: LibraryTab = opts?.initialTab ?? 'families';
  let kindFilter: 'all' | 'parametric' | 'static' = 'all';

  root.innerHTML = `<div class="card">Загрузка библиотеки семейств и хранилища ассетов…</div>`;

  let repoDetail: RepoDetailResponse | null = null;
  let repos: RepoSummary[] = [];
  let families: FamilyRecord[] = [];
  let assets: AssetRecord[] = [];

  try {
    const [reposRes, familiesRes, assetsRes, repoDetailRes] = await Promise.all([
      api.listRepos(),
      api.listFamilies(),
      api.listAssets(),
      repoSlug ? api.getRepo(repoSlug) : Promise.resolve(null),
    ]);
    repos = reposRes;
    families = familiesRes;
    assets = assetsRes;
    repoDetail = repoDetailRes;
  } catch (err) {
    root.innerHTML = `<div class="card">Ошибка загрузки библиотеки: ${esc(String(err))}</div>`;
    return;
  }

  // Evaluate initial previews in parallel
  const previews = new Map<string, FamilyPreviewResponse>();
  const currentParams = new Map<string, Record<string, unknown>>();
  for (const fam of families) {
    const p: Record<string, unknown> = {};
    for (const def of fam.paramsSchema) {
      p[def.key] = def.defaultValue;
    }
    currentParams.set(fam.id, p);
  }
  await Promise.all(
    families.map(async (fam) => {
      try {
        const pv = await api.previewFamily(fam.id, currentParams.get(fam.id) ?? {},fam.version);
        previews.set(fam.id, pv);
      } catch {
        // leave empty on preview error
      }
    }),
  );

  let hostEl: HTMLElement;
  let modalEl: HTMLElement;
  if (repoDetail) {
    const encSlug = encodeURIComponent(repoDetail.repo.slug);
    ctx.setBreadcrumbs([
      { label: 'Объекты', href: '#/' },
      { label: repoDetail.repo.name, href: `#/repos/${encSlug}` },
      { label: 'Библиотека семейств и ассетов' },
    ]);
    const shell = renderRepoShell(root, {
      detail: repoDetail,
      activeSection: 'library',
      ctx,
    });
    hostEl = shell.mainEl;
    modalEl = shell.modalEl;
  } else {
    ctx.setBreadcrumbs([
      { label: 'Объекты', href: '#/' },
      { label: 'Библиотека семейств и ассетов' },
    ]);
    root.innerHTML = `<div id="lib-host"></div><div id="lib-modal"></div>`;
    hostEl = root.querySelector<HTMLElement>('#lib-host')!;
    modalEl = root.querySelector<HTMLElement>('#lib-modal')!;
  }

  const openIntentModal = (fam: FamilyRecord, pv: FamilyPreviewResponse) => {
    const jsonText = JSON.stringify(pv.intentBatch, null, 2);
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal" style="max-width:680px;">
          <h3 style="margin-top:0;">Intent JSON для MCP / агентов — ${esc(fam.name)}</h3>
          <p style="font-size:12.5px;color:var(--text-muted);">
            Передайте этот пакет в <code>/factory/api/v1/repos/{slug}/branches/intent</code> или в <code>commit_intent</code> BIMbo MCP:
          </p>
          <pre class="mono" style="background:var(--surface-muted);border:1px solid var(--border);border-radius:8px;padding:10px;max-height:360px;overflow:auto;font-size:11.5px;">${esc(jsonText)}</pre>
          <div class="actions-row" style="justify-content:flex-end;margin-top:14px;">
            <button class="btn" id="im-close">Закрыть</button>
            <button class="btn btn-primary" id="im-copy">Копировать JSON</button>
          </div>
        </div>
      </div>
    `;
    modalEl.querySelector('#im-close')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    modalEl.querySelector('#im-copy')?.addEventListener('click', async () => {
      await navigator.clipboard.writeText(jsonText);
      ctx.toast('Intent Batch JSON скопирован в буфер обмена');
    });
  };

  const openCreateFamilyModal = (asset: AssetRecord) => {
    const stem = asset.name
      .toLowerCase()
      .replace(/\.[^.]+$/, '')
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '').slice(0, 56) || 'custom-asset';
    const taken = new Set(families.map(f => f.slug));
    let baseSlug = stem;
    for (let n = 2; taken.has(baseSlug); n++) baseSlug = `${stem}-${n}`;
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">Создать семейство из ассета</h3>
          <div class="mono" style="font-size:11.5px;color:var(--text-muted);margin-bottom:10px;">
            ${esc(asset.name)} (${esc(asset.sha256.slice(0, 12))}…)
          </div>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Slug семейства (латиница)</div>
              <input class="input mono" id="cf-slug" value="${esc(baseSlug)}" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Название</div>
              <input class="input" id="cf-name" value="${esc(asset.name.replace(/\.[^.]+$/, ''))}" />
            </label>
            <div style="display:grid;grid-template-columns:1fr 1fr;gap:8px;">
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Категория</div>
                <select class="select" id="cf-cat">
                  <option value="hvacEquipment">HvacEquipment</option>
                  <option value="furniture">Furniture</option>
                  <option value="casework">Casework</option>
                  <option value="sanitary">Sanitary</option>
                  <option value="generic" selected>Generic</option>
                </select>
              </label>
              <label>
                <div style="font-size:12px;color:var(--text-muted);">IFC класс</div>
                <input class="input mono" id="cf-ifc" value="IFCBUILDINGELEMENTPROXY" />
              </label>
            </div>
            <div id="cf-measure" role="status" style="font-size:13px">Измеряем геометрию GLB…</div>
            <div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px;">
              ${['Ширина X', 'Глубина Y', 'Высота Z', 'Мин. X', 'Мин. Y', 'Мин. Z'].map((label, i) => `
                <label style="min-width:0;font-size:12px;color:var(--text-muted)">${label} (м)
                  <input class="input" type="number" step="any" style="width:100%" data-dimension="${i}" disabled />
                </label>`).join('')}
            </div>
            <small>Минимальные координаты отсчитываются от точки вставки. Правка габаритов не масштабирует геометрию.</small>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Описание</div>
              <textarea class="textarea" id="cf-desc">${esc(asset.description || 'Корпоративное 3D-семейство на основе GLB ассета')}</textarea>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:14px;">
            <button class="btn" id="cf-cancel">Отмена</button>
            <button class="btn btn-primary" id="cf-ok" disabled>Сохранить в библиотеку</button>
          </div>
        </div>
      </div>
    `;
    const controller = new AbortController();
    const save = modalEl.querySelector<HTMLButtonElement>('#cf-ok')!;
    const status = modalEl.querySelector<HTMLElement>('#cf-measure')!;
    const fields = Array.from(modalEl.querySelectorAll<HTMLInputElement>('[data-dimension]'));
    modalEl.querySelector('#cf-cancel')?.addEventListener('click', () => {
      controller.abort();
      modalEl.innerHTML = '';
    });
    void import('../viewer/reviewAssets').then(async ({ measureFamily }) => {
      const { min, max } = await measureFamily(asset.sha256, controller.signal);
      if (!save.isConnected) return;
      const dimensions = [...max.map((v, i) => v - min[i]), ...min];
      fields.forEach((field, i) => field.value = String(Number(dimensions[i].toFixed(6))));
      status.textContent = 'Габариты измерены по GLB в осях модели. Проверьте точку вставки.';
    }).catch(() => {
      status.textContent = 'Не удалось прочитать геометрию. Проверьте GLB или задайте габариты вручную.';
    }).finally(() => {
      fields.forEach(field => field.disabled = false);
      save.disabled = false;
    });
    save.addEventListener('click', async () => {
      const slugVal = (modalEl.querySelector<HTMLInputElement>('#cf-slug')?.value ?? '').trim();
      const nameVal = (modalEl.querySelector<HTMLInputElement>('#cf-name')?.value ?? '').trim();
      const category = modalEl.querySelector<HTMLSelectElement>('#cf-cat')?.value ?? 'generic';
      const ifcClassHint = (modalEl.querySelector<HTMLInputElement>('#cf-ifc')?.value ?? '').trim() || undefined;
      const values = fields.map(field => field.valueAsNumber);
      if (!values.every(Number.isFinite) || values.slice(0, 3).some(v => v <= 0)) {
        ctx.toast('Укажите положительные размеры и координаты нижнего угла в метрах.', true);
        return;
      }
      const [width, depth, height, x, y, z] = values;
      const description = (modalEl.querySelector<HTMLTextAreaElement>('#cf-desc')?.value ?? '').trim();
      try {
        await api.createFamily({
          slug: slugVal,
          name: nameVal,
          description,
          category,
          hosting: 'floor',
          assetSha256: asset.sha256,
          bboxMin: [x, y, z],
          bboxMax: [x + width, y + depth, z + height],
          ifcClassHint,
          tags: asset.tags,
        });
        modalEl.innerHTML = '';
        ctx.toast(`Семейство ${nameVal} добавлено в библиотеку`);
        await renderLibraryPage(root, ctx, { repoSlug, initialTab: 'families' });
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openInsertModal = async (fam: FamilyRecord, pv: FamilyPreviewResponse) => {
    if (repos.length === 0) {
      ctx.toast('Сначала создайте или загрузите объект (репозиторий)', true);
      return;
    }

    const defaultSlug = repoSlug ?? repos[0].slug;
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal" style="max-width:560px;">
          <h3 style="margin-top:0;">Вставить семейство в модель</h3>
          <div style="font-size:13px;color:var(--text-muted);margin-bottom:10px;">
            <b>${esc(pv.evaluated.typeName)} · v${esc(fam.version)}</b>
            <span class="mono" style="margin-left:6px;font-size:11.5px;">(${esc(pv.evaluated.typeId)})</span>
          </div>
          <div style="display:flex;flex-direction:column;gap:10px;" id="ins-form">
            <div style="display:grid;grid-template-columns:1fr 1fr;gap:10px;">
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Объект (репозиторий)</div>
                <select class="select" id="ins-repo">
                  ${repos
                    .map(
                      (r) =>
                        `<option value="${esc(r.slug)}" ${r.slug === defaultSlug ? 'selected' : ''}>${esc(r.name)}</option>`,
                    )
                    .join('')}
                </select>
              </label>
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Ветка</div>
                <select class="select mono" id="ins-branch"></select>
              </label>
            </div>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Этаж (Storey)</div>
              <select class="select" id="ins-storey"></select>
            </label>
            <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:8px;">
              <label>
                <div style="font-size:12px;color:var(--text-muted);">X (м)</div>
                <input class="input" type="number" step="0.2" id="ins-x" value="6.0" />
              </label>
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Y (м)</div>
                <input class="input" type="number" step="0.2" id="ins-y" value="2.5" />
              </label>
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Z локал (м)</div>
                <input class="input" type="number" step="0.1" id="ins-z" value="0.0" />
              </label>
              <label>
                <div style="font-size:12px;color:var(--text-muted);">Поворот (°)</div>
                <input class="input" type="number" step="15" id="ins-rot" value="0" />
              </label>
            </div>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">Имя экземпляра</div>
              <input class="input" id="ins-name" value="${esc(pv.evaluated.typeName)}" />
            </label>
            <label style="display:flex;align-items:center;gap:8px;font-size:13px;">
              <input type="checkbox" id="ins-commit" />
              <span>Сразу закоммитить в ветку (обновит открытые MR и гейты)</span>
            </label>
            <div id="ins-branch-note" style="font-size:12px;color:var(--amber);"></div>
          </div>
          <div id="ins-result"></div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:14px;" id="ins-actions">
            <button class="btn" id="ins-cancel">Отмена</button>
            <button class="btn btn-primary" id="ins-ok">Вставить в live workspace</button>
          </div>
        </div>
      </div>
    `;

    const repoSel = modalEl.querySelector<HTMLSelectElement>('#ins-repo')!;
    const branchSel = modalEl.querySelector<HTMLSelectElement>('#ins-branch')!;
    const storeySel = modalEl.querySelector<HTMLSelectElement>('#ins-storey')!;
    const commitChk = modalEl.querySelector<HTMLInputElement>('#ins-commit')!;
    const noteEl = modalEl.querySelector<HTMLElement>('#ins-branch-note')!;
    const okBtn = modalEl.querySelector<HTMLButtonElement>('#ins-ok')!;

    let loadedRepo: RepoDetailResponse | null = null;

    const loadStoreys = async () => {
      if (!loadedRepo) return;
      const br = loadedRepo.branches.find((b) => b.name === branchSel.value);
      if (!br) return;
      if (br.protected) {
        commitChk.checked = false;
        commitChk.disabled = true;
        noteEl.textContent = `Ветка ${br.name} защищена: экземпляр попадёт в live-просмотр без коммита. Выберите feature-ветку для коммита.`;
      } else {
        commitChk.disabled = false;
        commitChk.checked = true;
        noteEl.textContent = '';
      }
      storeySel.innerHTML = `<option value="">Загрузка этажей…</option>`;
      try {
        const c = await api.getCommit(loadedRepo.repo.slug, br.headCommit);
        const storeys = c.summary.buildings.flatMap((b) => b.storeys);
        storeySel.innerHTML = storeys
          .map(
            (st) =>
              `<option value="${esc(st.id)}">${esc(st.name)} (z=${st.elevation.toFixed(2)}м)</option>`,
          )
          .join('');
      } catch {
        storeySel.innerHTML = `<option value="storey:1">storey:1</option>`;
      }
    };

    const loadRepoBranches = async () => {
      const targetSlug = repoSel.value;
      try {
        loadedRepo = await api.getRepo(targetSlug);
        const preferred =
          loadedRepo.branches.find((b) => !b.protected) ?? loadedRepo.branches[0];
        branchSel.innerHTML = loadedRepo.branches
          .map(
            (b) =>
              `<option value="${esc(b.name)}" ${b.name === preferred?.name ? 'selected' : ''}>${esc(b.name)}${b.protected ? ' (protected)' : ''}</option>`,
          )
          .join('');
        await loadStoreys();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    };

    repoSel.addEventListener('change', () => void loadRepoBranches());
    branchSel.addEventListener('change', () => void loadStoreys());
    void loadRepoBranches();

    modalEl.querySelector('#ins-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    okBtn.addEventListener('click', async () => {
      const targetSlug = repoSel.value;
      const branch = branchSel.value;
      const storeyId = storeySel.value;
      const pos: Point3 = [
        Number(modalEl.querySelector<HTMLInputElement>('#ins-x')?.value ?? 6.0),
        Number(modalEl.querySelector<HTMLInputElement>('#ins-y')?.value ?? 2.5),
        Number(modalEl.querySelector<HTMLInputElement>('#ins-z')?.value ?? 0.0),
      ];
      const rotationDeg = Number(modalEl.querySelector<HTMLInputElement>('#ins-rot')?.value ?? 0);
      const name = (modalEl.querySelector<HTMLInputElement>('#ins-name')?.value ?? '').trim();
      const commit = commitChk.checked && !commitChk.disabled;

      try {
        okBtn.disabled = true;
        const res = await api.instantiateFamily(targetSlug, {
          branch,
          familyId: fam.id,
          version:fam.version,
          params: pv.evaluated.resolvedParams,
          storeyId,
          position: pos,
          rotationDeg,
          name,
          actor: 'architect-ui',
          commit,
        });
        const wsId = res.branch.workspaceDocId;
        const resEl = modalEl.querySelector<HTMLElement>('#ins-result')!;
        resEl.innerHTML = `
          <div class="job-ok-banner" style="margin-top:12px;">
            <div><b>✅ Экземпляр вставлен в ветку <span class="mono">${esc(branch)}</span>!</b></div>
            <div class="mono" style="font-size:11.5px;margin-top:4px;">
              Type: ${esc(res.familyTypeId)} · Instance: ${esc(res.instanceId)} · rev ${res.revision}
              ${res.commit ? ` · commit ${esc(res.commit.hash.slice(0, 8))}` : ''}
            </div>
            <div class="actions-row" style="margin-top:8px;">
              <a class="btn btn-sm btn-primary" href="${studioUrl(wsId)}" target="_blank" rel="noreferrer">
                Открыть в 3D Studio ↗
              </a>
              <a class="btn btn-sm" href="#/repos/${encodeURIComponent(targetSlug)}/branches">
                Перейти к веткам →
              </a>
            </div>
          </div>
        `;
        ctx.toast(`Семейство «${name || fam.name}» вставлено в ${branch}`);
      } catch (err) {
        okBtn.disabled = false;
        ctx.toast(String(err), true);
      }
    });
  };

  const chosenVersions = new Map<string,FamilyRecord>();
  const sequence = new Map<string,number>();
  const renderPage = () => {
    const paramCount = families.filter((f) => f.kind === 'parametric').length;
    const staticCount = families.filter((f) => f.kind === 'static').length;

    hostEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">Библиотека семейств и хранилище ассетов</h1>
          <p class="page-subtitle">
            Корпоративные переиспользуемые BIM-семейства (параметрические и на базе GLB/STEP-ассетов) для вставки в любую ветку объекта.
          </p>
        </div>
      </div>

      <div class="tabs">
        <button class="tab-btn ${(activeTab as string) === 'families' ? 'active' : ''}" data-lib-tab="families">
          🧩 Библиотека семейств (${families.length})
        </button>
        <button class="tab-btn ${(activeTab as string) === 'assets' ? 'active' : ''}" data-lib-tab="assets">
          🗄 Хранилище ассетов (${assets.length})
        </button>
      </div>

      <div id="lib-body"></div>
    `;

    hostEl.querySelectorAll<HTMLButtonElement>('[data-lib-tab]').forEach((btn) => {
      btn.addEventListener('click', () => {
        activeTab = btn.dataset.libTab as LibraryTab;
        renderPage();
      });
    });

    const body = hostEl.querySelector<HTMLElement>('#lib-body')!;

    if (activeTab === 'families') {
      const filtered = families.filter((f) => kindFilter === 'all' || f.kind === kindFilter);
      body.innerHTML = `
        <div class="filter-bar">
          <div class="actions-row" style="gap:6px;">
            <button class="filter-chip ${(kindFilter as string) === 'all' ? 'active' : ''}" data-fk="all">Все (${families.length})</button>
            <button class="filter-chip ${(kindFilter as string) === 'parametric' ? 'active' : ''}" data-fk="parametric">⚡ Параметрические (${paramCount})</button>
            <button class="filter-chip ${(kindFilter as string) === 'static' ? 'active' : ''}" data-fk="static">📦 Фиксированные (${staticCount})</button>
          </div>
        </div>
        <div class="family-grid" id="families-grid"></div>
      `;

      body.querySelectorAll<HTMLButtonElement>('[data-fk]').forEach((btn) => {
        btn.addEventListener('click', () => {
          kindFilter = btn.dataset.fk as typeof kindFilter;
          renderPage();
        });
      });

      const grid = body.querySelector<HTMLElement>('#families-grid')!;
      filtered.forEach((latest) => {
        const fam=chosenVersions.get(latest.id)??latest;
        const card = document.createElement('div');
        card.className = 'card family-card';

        const drawCard = () => {
          const pv = previews.get(fam.id);
          const ev = pv?.evaluated;
          const paramsObj = currentParams.get(fam.id) ?? {};
          const dimsStr = ev
            ? `${(ev.bbox.max[0] - ev.bbox.min[0]).toFixed(2)} × ${(ev.bbox.max[1] - ev.bbox.min[1]).toFixed(2)} × ${(ev.bbox.max[2] - ev.bbox.min[2]).toFixed(2)} м`
            : '—';

          card.innerHTML = `
            <div style="display:flex;justify-content:space-between;align-items:flex-start;gap:8px;flex-wrap:wrap;">
              <div>
                <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;">
                  ${
                    fam.kind === 'parametric'
                      ? `<span class="badge badge-info">⚡ Параметрическое</span>`
                      : `<span class="badge badge-pass">📦 Фиксированное</span>`
                  }
                  <span class="badge badge-muted mono">${esc(fam.category)}</span>
                  ${fam.ifcClassHint ? `<span class="badge badge-muted mono">${esc(fam.ifcClassHint)}</span>` : ''}
                  <button class="btn btn-sm" data-versions>Версии · v${esc(fam.version)}${fam.version===latest.version?'':' · архив'}</button>
                </div>
                <h3 style="margin:8px 0 4px;font-size:16px;">${esc(fam.name)}</h3>
              </div>
            </div>

            <p style="margin:0;color:var(--text-muted);font-size:13px;">${esc(fam.description)}</p>

            <div class="actions-row" style="gap:4px;">
              ${fam.tags.map((t) => `<span class="badge badge-muted">#${esc(t)}</span>`).join('')}
            </div>

            <div data-svg-wrap>
              ${ev ? renderFamilyBlueprintSvg(ev) : `<div class="card">Нет превью</div>`}
            </div>

            ${
              fam.paramsSchema.length > 0
                ? `<div class="param-grid">
                     ${fam.paramsSchema
                       .map((p) => {
                         const curVal = paramsObj[p.key] ?? p.defaultValue;
                         if (p.paramType === 'boolean') {
                           return `
                             <label class="param-control" style="grid-column:span 1;">
                               <div style="display:flex;justify-content:space-between;align-items:center;">
                                 <span style="font-weight:600;font-size:12.5px;">${esc(p.label)}</span>
                                 <input type="checkbox" data-param-bool="${esc(p.key)}" ${curVal ? 'checked' : ''} />
                               </div>
                               <div style="font-size:11px;color:var(--text-faint);">${esc(p.description)}</div>
                             </label>
                           `;
                         }
                         const num = Number(curVal);
                         return `
                           <label class="param-control">
                             <div style="display:flex;justify-content:space-between;align-items:center;gap:6px;">
                               <span style="font-weight:600;font-size:12.5px;">${esc(p.label)}</span>
                               <span class="mono badge badge-info" data-param-val="${esc(p.key)}">${num} ${esc(p.unit ?? '')}</span>
                             </div>
                             <input
                               type="range"
                               min="${p.min ?? 0}"
                               max="${p.max ?? 10}"
                               step="${p.step ?? 0.1}"
                               value="${num}"
                               data-param-range="${esc(p.key)}"
                             />
                           </label>
                         `;
                       })
                       .join('')}
                   </div>`
                : ''
            }

            ${
              ev
                ? `<div class="tep-mini-row" style="font-size:12px;">
                     <span><b>Габарит:</b> ${esc(dimsStr)}</span>
                     <span><b>Примитивов:</b> ${esc(String(ev.metrics['primCount'] ?? '—'))}</span>
                     <span><b>Коннекторы MEP:</b> ${
                       ev.connectors.length === 0
                         ? 'нет'
                         : ev.connectors.map((c) => `${esc(c.id)} (${esc(c.domain)})`).join(', ')
                     }</span>
                     <span class="mono" style="color:var(--text-faint);">Type: ${esc(ev.typeId)}</span>
                   </div>`
                : ''
            }

            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;padding-top:6px;border-top:1px solid var(--border);">
              <div class="actions-row" style="gap:6px;">
                ${
                  fam.assetSha256
                    ? `<a class="btn btn-sm" href="${api.assetDownloadUrl(fam.assetSha256)}" download="${esc(fam.slug)}.glb">⬇ GLB ассет</a>`
                    : ''
                }
                <button class="btn btn-sm" data-show-intent>📋 Intent JSON (MCP)</button>
              </div>
              ${repoSlug?'<button class="btn btn-sm" data-update-family>Заменить тип в ветке</button>':''}
              <button class="btn btn-primary btn-sm" data-insert-family>➕ Вставить в модель</button>
            </div>
          `;

          card.querySelector('[data-versions]')?.addEventListener('click',async()=>{
            if(!pv)return;
            try{
              const {showVersions}=await import('../components/versions');
              await showVersions(modalEl,fam,pv,assets,ctx,async chosen=>{
                const next=await api.previewFamily(chosen.id,{},chosen.version);
                previews.set(chosen.id,next);
                currentParams.set(chosen.id,{...next.evaluated.resolvedParams});
                chosenVersions.set(chosen.id,chosen);
                renderPage();
              },()=>renderLibraryPage(root,ctx,{repoSlug,initialTab:'families'}));
            }catch(err){ctx.toast(String(err),true)}
          });
          card.querySelector('[data-update-family]')?.addEventListener('click',async()=>{
            if(!repoSlug||!pv)return;
            try{
              const {showUpdate}=await import('../components/versions');
              await showUpdate(modalEl,repoSlug,pv,ctx);
            }catch(err){ctx.toast(String(err),true)}
          });
          let timer: number | null = null;
          const scheduleRefreshPreview = () => {
            if (timer !== null) window.clearTimeout(timer);
            const ticket=(sequence.get(fam.id)??0)+1;
            sequence.set(fam.id,ticket);
            card.querySelectorAll<HTMLButtonElement>('button').forEach(b=>b.disabled=true);
            timer = window.setTimeout(async () => {
              try {
                const nextPv = await api.previewFamily(fam.id, currentParams.get(fam.id) ?? {},fam.version);
                if(ticket!==sequence.get(fam.id)||!card.isConnected)return;
                previews.set(fam.id, nextPv);
                drawCard();
              } catch (err) {
                if(ticket!==sequence.get(fam.id)||!card.isConnected)return;
                currentParams.set(fam.id,{...pv?.evaluated.resolvedParams});
                drawCard();ctx.toast(String(err), true);
              }
            }, 90);
          };

          card.querySelectorAll<HTMLInputElement>('[data-param-range]').forEach((inp) => {
            inp.addEventListener('input', () => {
              const key = inp.dataset.paramRange ?? '';
              const schemaDef = fam.paramsSchema.find((s) => s.key === key);
              const val = Number(inp.value);
              paramsObj[key] = schemaDef?.paramType === 'integer' ? Math.round(val) : val;
              const badge = card.querySelector<HTMLElement>(`[data-param-val="${CSS.escape(key)}"]`);
              if (badge) badge.textContent = `${paramsObj[key]} ${schemaDef?.unit ?? ''}`;
              scheduleRefreshPreview();
            });
          });

          card.querySelectorAll<HTMLInputElement>('[data-param-bool]').forEach((chk) => {
            chk.addEventListener('change', () => {
              const key = chk.dataset.paramBool ?? '';
              paramsObj[key] = chk.checked;
              scheduleRefreshPreview();
            });
          });

          card.querySelector('[data-show-intent]')?.addEventListener('click', () => {
            const curPv = previews.get(fam.id);
            if (curPv) openIntentModal(fam, curPv);
          });

          card.querySelector('[data-insert-family]')?.addEventListener('click', () => {
            const curPv = previews.get(fam.id);
            if (curPv) void openInsertModal(fam, curPv);
          });
        };

        drawCard();
        grid.appendChild(card);
      });
      return;
    }

    // ================= TAB 2: GLOBAL ASSET STORE =================
    body.innerHTML = `
      <div class="card" style="margin-bottom:14px;">
        <h3 style="margin-top:0;font-size:15.5px;">Загрузить бинарный ассет в хранилище (Content-Addressed)</h3>
        <p style="font-size:12.5px;color:var(--text-muted);margin-top:0;">
          Ассеты форматов <code>.glb</code>, <code>.step</code> и <code>.brep</code> автоматически синхронизируются с BIMbo Engine (<code>/api/v1/assets/{sha256}</code>) и могут использоваться в <code>FamilyType</code>.
        </p>
        <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;align-items:end;">
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Файл (.glb, .step, .svg, .json)</div>
            <input class="input" type="file" id="as-file" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Имя ассета</div>
            <input class="input" id="as-name" placeholder="chillers-vrf.glb" />
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Формат</div>
            <select class="select mono" id="as-fmt">
              <option value="glb">glb</option>
              <option value="step">step</option>
              <option value="brep">brep</option>
              <option value="svg">svg</option>
              <option value="json">json</option>
            </select>
          </label>
          <label>
            <div style="font-size:12px;color:var(--text-muted);">Теги (через запятую)</div>
            <input class="input" id="as-tags" placeholder="mep,equipment" />
          </label>
        </div>
        <div style="display:flex;gap:10px;margin-top:10px;flex-wrap:wrap;align-items:center;">
          <input class="input" id="as-desc" placeholder="Описание ассета…" style="flex:1;min-width:240px;" />
          <button class="btn btn-primary" id="as-upload">⬆ Загрузить ассет</button>
        </div>
      </div>

      <div class="card" style="padding:0;overflow:hidden;">
        <table class="table">
          <thead>
            <tr>
              <th>Формат</th>
              <th>Имя и описание</th>
              <th>Связанные семейства</th>
              <th>Размер</th>
              <th>SHA-256 (BimEngine URI)</th>
              <th>Дата</th>
              <th>Действия</th>
            </tr>
          </thead>
          <tbody>
            ${
              assets.length === 0
                ? `<tr><td colspan="7" style="color:var(--text-muted);">Хранилище ассетов пусто.</td></tr>`
                : assets
                    .map((a) => {
                      const linkedFams = families.filter((f) => f.assetSha256 === a.sha256);
                      return `
                        <tr>
                          <td><span class="badge badge-info mono">${esc(a.format.toUpperCase())}</span></td>
                          <td>
                            <div style="font-weight:600;">${esc(a.name)}</div>
                            ${a.description ? `<div style="font-size:12px;color:var(--text-muted);">${esc(a.description)}</div>` : ''}
                            <div class="actions-row" style="gap:4px;margin-top:4px;">
                              ${a.tags.map((t) => `<span class="badge badge-muted">#${esc(t)}</span>`).join('')}
                            </div>
                          </td>
                          <td>
                            ${
                              linkedFams.length === 0
                                ? `<span style="color:var(--text-faint);font-size:12px;">не привязан</span>`
                                : linkedFams
                                    .map((f) => `<span class="badge badge-pass">${esc(f.slug)}</span>`)
                                    .join(' ')
                            }
                          </td>
                          <td class="mono">${fmtBytes(a.sizeBytes)}</td>
                          <td>
                            <button class="btn btn-sm mono" data-copy-asset-sha="${esc(a.sha256)}" title="${esc(a.sha256)}">
                              ${esc(a.sha256.slice(0, 12))}…
                            </button>
                            <div class="mono" style="font-size:10.5px;color:var(--text-faint);margin-top:2px;">/api/v1/assets/${esc(a.sha256.slice(0, 10))}…</div>
                          </td>
                          <td style="font-size:12px;color:var(--text-muted);">${fmtDate(a.createdAtMs)}</td>
                          <td>
                            <div class="actions-row" style="gap:6px;">
                              <a class="btn btn-sm btn-primary" href="${api.assetDownloadUrl(a.sha256)}" download="${esc(a.name)}">⬇ Скачать</a>
                              ${
                                a.format === 'glb'
                                  ? `<button class="btn btn-sm" data-create-fam="${esc(a.sha256)}">+ Семейство</button>`
                                  : ''
                              }
                            </div>
                          </td>
                        </tr>
                      `;
                    })
                    .join('')
            }
          </tbody>
        </table>
      </div>
    `;

    const fileInp = body.querySelector<HTMLInputElement>('#as-file')!;
    const nameInp = body.querySelector<HTMLInputElement>('#as-name')!;
    const fmtSel = body.querySelector<HTMLSelectElement>('#as-fmt')!;

    fileInp.addEventListener('change', () => {
      const f = fileInp.files?.[0];
      if (!f) return;
      if (!nameInp.value.trim()) nameInp.value = f.name;
      const ext = f.name.split('.').pop()?.toLowerCase();
      if (ext && ['glb', 'step', 'brep', 'svg', 'json'].includes(ext)) {
        fmtSel.value = ext;
      }
    });

    body.querySelector('#as-upload')?.addEventListener('click', async () => {
      const file = fileInp.files?.[0];
      if (!file) {
        ctx.toast('Выберите файл для загрузки', true);
        return;
      }
      const name = nameInp.value.trim() || file.name;
      const format = fmtSel.value;
      const tags = (body.querySelector<HTMLInputElement>('#as-tags')?.value ?? '').trim();
      const description = (body.querySelector<HTMLInputElement>('#as-desc')?.value ?? '').trim();
      try {
        await api.uploadAsset({ name, format, tags, description }, file);
        ctx.toast(`Ассет ${name} загружен`);
        await renderLibraryPage(root, ctx, { repoSlug, initialTab: 'assets' });
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    body.querySelectorAll<HTMLButtonElement>('[data-copy-asset-sha]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const sha = btn.dataset.copyAssetSha ?? '';
        await navigator.clipboard.writeText(sha);
        ctx.toast(`SHA-256 ассета скопирован: ${sha}`);
      });
    });

    body.querySelectorAll<HTMLButtonElement>('[data-create-fam]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const asset = assets.find((x) => x.sha256 === btn.dataset.createFam);
        if (asset) openCreateFamilyModal(asset);
      });
    });
  };

  renderPage();
}
