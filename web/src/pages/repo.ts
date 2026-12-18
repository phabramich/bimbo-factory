import { tx } from '../i18n';
import { openCommit } from '../components/commit';
import {
  api,
  studioUrl,
  type ArtifactKind,
  type BranchView,
  type BuildArtifactRecord,
  type CommitRecord,
  type DiffResponse,
  type GateStatus,
  type MrListItem,
  type RepoDetailResponse,
  type RepoPipelineRun,
  type StandardsConfig,
} from '../api';
import {
  actorBadge,
  artifactKindBadge,
  deltaClass,
  esc,
  fmtBytes,
  fmtDate,
  fmtDelta,
} from '../components/format';
import { bindPackages, packageButton } from '../components/delivery';
import { overview, requestRows } from '../components/overview';
import { createPipelineCard } from '../components/pipelineCard';
import { renderRepoShell, type ForgeNavSection } from '../components/repoShell';
import type { PageContext } from './repos';

export type RepoSection = ForgeNavSection;

const SECTION_LABELS: Record<RepoSection, string> = {
  overview: tx("Overview"),
  mrs: tx("Merge requests"),
  pipelines: tx("Pipelines"),
  branches: tx("Branches"),
  commits: tx("Commits"),
  artifacts: tx("Build artifacts"),
  library: tx("Family library"),
  standards: tx("Standards"),
};

export async function renderRepoPage(
  root: HTMLElement,
  slug: string,
  ctx: PageContext,
  section: RepoSection = 'overview',
  initialQuery?: URLSearchParams,
): Promise<void> {
  root.innerHTML = `<div class="card">${tx("Loading project")} ${esc(slug)}…</div>`;

  let detail: RepoDetailResponse;
  let mrs: MrListItem[];
  let pipelines: RepoPipelineRun[];
  try {
    [detail, mrs, pipelines] = await Promise.all([
      api.getRepo(slug),
      ['overview','mrs','branches'].includes(section) ? api.listMrs(slug) : [],
      section === 'overview' || section === 'pipelines' ? api.listRepoPipelines(slug, section === 'overview' ? 5 : 50) : [],
    ]);
  } catch (err) {
    root.innerHTML = `<div class="card">${tx("Error")}: ${esc(String(err))}</div>`;
    return;
  }

  const encSlug = encodeURIComponent(slug);
  if (section === 'overview') {
    ctx.setBreadcrumbs([
      { label: tx("Projects"), href: '#/' },
      { label: detail.repo.name },
    ]);
  } else {
    ctx.setBreadcrumbs([
      { label: tx("Projects"), href: '#/' },
      { label: detail.repo.name, href: `#/repos/${encSlug}` },
      { label: SECTION_LABELS[section] },
    ]);
  }

  const { mainEl, modalEl } = renderRepoShell(root, {
    detail,
    activeSection: section,
    ctx,
  });

  const openBranchModal = (draft?: BranchView) => {
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">${draft ? tx("Copy draft to a new branch") : tx("Create branch")}</h3>
          ${draft ? `<p>${tx("The new branch will include edits from revision")} ${draft.dirty.liveRevision}. ${tx("Review and commit them there. The source branch will stay unchanged.")}</p>` : ''}
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("Branch name")}</div>
              <input class="input mono" id="br-name" placeholder="feat/level4-facade" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("Base branch / ref")}</div>
              <select class="select mono" id="br-from" ${draft ? 'disabled' : ''}>
                ${detail.branches.map((b) => `<option value="${esc(b.name)}" ${b.name === (draft?.name ?? detail.repo.defaultBranch) ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}
              </select>
            </label>
          </div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="m-cancel">${tx("Cancel")}</button>
            <button class="btn btn-primary" id="m-ok">${tx("Create")}</button>
          </div>
        </div>
      </div>
    `;
    modalEl.querySelector('#m-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    modalEl.querySelector('#m-ok')?.addEventListener('click', async () => {
      const name = (modalEl.querySelector<HTMLInputElement>('#br-name')?.value ?? '').trim();
      const fromRef = modalEl.querySelector<HTMLSelectElement>('#br-from')?.value ?? 'main';
      try {
        await api.createBranch(slug, { name, fromRef, fromWorkspaceRevision: draft?.dirty.liveRevision });
        modalEl.innerHTML = '';
        ctx.toast(`${tx("Branch")} ${name} ${tx("created")}`);
        if (section === 'branches') await renderRepoPage(root, slug, ctx, 'branches');
        else ctx.navigate(`#/repos/${encSlug}/branches`);
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  };

  const openCommitModal = (branchName: string) => {
    const branch = detail.branches.find(b => b.name === branchName);
    if (!branch) return;
    openCommit(modalEl, slug, branch, ctx, () => renderRepoPage(root, slug, ctx, 'branches'));
  };

  const openMrModal = (defaultSource = '') => {
    const featureBranches = detail.branches.filter((b) => b.name !== detail.repo.defaultBranch);
    if (!featureBranches.length) {
      ctx.toast(tx("Create a working branch before opening a merge request."));
      openBranchModal();
      return;
    }
    const suggested = featureBranches.find(b => !mrs.some(m => m.status === 'open' &&
      m.sourceBranch === b.name && m.targetBranch === detail.repo.defaultBranch));
    const selectedSource = defaultSource || suggested?.name;
    modalEl.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal">
          <h3 style="margin-top:0;">${tx("New merge request")}</h3>
          <div style="display:flex;flex-direction:column;gap:10px;">
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("Source branch")}</div>
              <select class="select mono" id="mr-src">
                ${featureBranches
                  .map(
                    (b) =>
                      `<option value="${esc(b.name)}" ${b.name === selectedSource ? 'selected' : ''}>${esc(b.name)}</option>`,
                  )
                  .join('')}
              </select>
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("Target branch")}</div>
              <select class="select mono" id="mr-tgt">
                ${detail.branches
                  .map(
                    (b) =>
                      `<option value="${esc(b.name)}" ${b.name === detail.repo.defaultBranch ? 'selected' : ''}>${esc(b.name)}</option>`,
                  )
                  .join('')}
              </select>
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("MR title")}</div>
              <input class="input" id="mr-title" placeholder="${tx("Revise floor layouts")}" />
            </label>
            <label>
              <div style="font-size:12px;color:var(--text-muted);">${tx("Description")}</div>
              <textarea class="textarea" id="mr-desc"></textarea>
            </label>
          </div>
          <div id="pair-status" role="status"></div>
          <div class="actions-row" style="justify-content:flex-end;margin-top:16px;">
            <button class="btn" id="m-cancel">${tx("Cancel")}</button>
            <button class="btn btn-primary" id="m-ok">${tx("Create MR")}</button>
          </div>
        </div>
      </div>
    `;
    modalEl.querySelector('#m-cancel')?.addEventListener('click', () => (modalEl.innerHTML = ''));
    const source = modalEl.querySelector<HTMLSelectElement>('#mr-src')!;
    const target = modalEl.querySelector<HTMLSelectElement>('#mr-tgt')!;
    const submit = modalEl.querySelector<HTMLButtonElement>('#m-ok')!;
    const status = modalEl.querySelector<HTMLElement>('#pair-status')!;
    const checkPair = () => {
      const existing = mrs.find(m=>m.status==='open' && m.sourceBranch===source.value && m.targetBranch===target.value);
      submit.disabled = source.value === target.value || !!existing;
      status.innerHTML = existing
        ? `<p>${tx("A request already exists for these branches")} <a class="item-title" href="#/repos/${encSlug}/mr/${existing.number}">MR !${existing.number} · ${esc(existing.title)}</a></p>`
        : source.value === target.value ? `<p>${tx("Select two different branches.")}</p>`
        : detail.branches.find(b => b.name === source.value)?.dirty.isDirty
          ? `<p>${tx("The MR will preview the Studio draft. Commit it before merging.")}</p>` : '';
    };
    source.onchange = target.onchange = checkPair;
    checkPair();
    submit.addEventListener('click', async () => {
      const sourceBranch = source.value;
      const targetBranch = target.value;
      const title = (modalEl.querySelector<HTMLInputElement>('#mr-title')?.value ?? '').trim();
      const description = (modalEl.querySelector<HTMLTextAreaElement>('#mr-desc')?.value ?? '').trim();
      try {
        submit.disabled = true;
        submit.textContent = tx("Creating…");
        const created = await api.createMr(slug, {
          title: title || sourceBranch,
          description,
          sourceBranch,
          targetBranch,
          author: 'architect',
        });
        modalEl.innerHTML = '';
        ctx.toast(`MR !${created.mr.number} ${tx("created")}`);
        ctx.navigate(`#/repos/${encSlug}/mr/${created.mr.number}`);
      } catch (err) {
        submit.disabled = false;
        submit.textContent = tx("Create MR");
        ctx.toast(String(err), true);
      }
    });
  };

  // ================= SECTION: OVERVIEW =================
  if (section === 'overview') {
    overview(mainEl, detail, mrs, pipelines);
    mainEl.querySelector('#ov-new-branch')?.addEventListener('click', () => openBranchModal());
    mainEl.querySelector('#ov-new-mr')?.addEventListener('click', () => openMrModal());
    return;
  }

  // ================= SECTION: MERGE REQUESTS =================
  if (section === 'mrs') {
    const hasOpen = mrs.some((m) => m.status === 'open');
    let statusFilter: 'open' | 'merged' | 'closed' | 'all' = hasOpen ? 'open' : 'all';
    let searchQuery = '';

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${tx("Merge requests")}</h1>
        </div>
        <div class="actions-row">
          <button class="btn btn-primary" id="mr-btn-new">+ ${tx("Create MR")}</button>
        </div>
      </div>

      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip ${(statusFilter as string) === 'open' ? 'active' : ''}" data-mr-filter="open">
            ${tx("Open MRs")} (${mrs.filter((m) => m.status === 'open').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'merged' ? 'active' : ''}" data-mr-filter="merged">
            ${tx("Merged")} (${mrs.filter((m) => m.status === 'merged').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'closed' ? 'active' : ''}" data-mr-filter="closed">
            ${tx("Closed")} (${mrs.filter((m) => m.status === 'closed').length})
          </button>
          <button class="filter-chip ${(statusFilter as string) === 'all' ? 'active' : ''}" data-mr-filter="all">
            ${tx("All")} (${mrs.length})
          </button>
        </div>
        <input class="input" id="mr-search" aria-label="${tx("Search requests")}" placeholder="${tx("Title, branch or author")}" style="max-width:300px;" />
      </div>

      <div id="mrs-list"></div>
    `;

    const drawList = () => {
      const listEl = mainEl.querySelector<HTMLElement>('#mrs-list')!;
      const q = searchQuery.trim().toLowerCase();
      const filtered = mrs.filter((m) => {
        if (statusFilter !== 'all' && m.status !== statusFilter) return false;
        if (!q) return true;
        return (
          m.title.toLowerCase().includes(q) ||
          m.sourceBranch.toLowerCase().includes(q) ||
          m.targetBranch.toLowerCase().includes(q) ||
          m.author.toLowerCase().includes(q) ||
          `!${m.number}` === q
        );
      });

      if (filtered.length === 0) {
        listEl.innerHTML = `<div class="card">${tx("No requests found.")}</div>`;
        return;
      }

      listEl.innerHTML = requestRows(`#/repos/${encSlug}`, filtered, statusFilter === 'all');
    };

    mainEl.querySelector('#mr-btn-new')?.addEventListener('click', () => openMrModal());
    mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-filter]').forEach((btn) => {
      btn.addEventListener('click', () => {
        statusFilter = btn.dataset.mrFilter as typeof statusFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-filter]').forEach((b) => {
          b.classList.toggle('active', b.dataset.mrFilter === statusFilter);
        });
        drawList();
      });
    });
    mainEl.querySelector<HTMLInputElement>('#mr-search')?.addEventListener('input', (e) => {
      searchQuery = (e.target as HTMLInputElement).value;
      drawList();
    });

    drawList();
    return;
  }

  // ================= SECTION: PIPELINES =================
  if (section === 'pipelines') {
    let statusFilter: 'all' | GateStatus = 'all';
    let mrFilter = 'all';

    const passCount = pipelines.filter((p) => p.overallStatus === 'pass').length;
    const warnCount = pipelines.filter((p) => p.overallStatus === 'warn').length;
    const failCount = pipelines.filter((p) => p.overallStatus === 'fail').length;
    const mrChoices = Array.from(
      new Map(pipelines.map((p) => [p.mrNumber, `!${p.mrNumber} ${p.mrTitle}`])).entries(),
    );

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${tx("Pipelines")}</h1>
          ${detail.pipelineCount > pipelines.length ? `<p class="page-subtitle">${tx("Recent")} ${pipelines.length} ${tx("of")} ${detail.pipelineCount} ${tx("runs")}</p>` : ''}
        </div>
      </div>
      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip active" data-p-status="all">${tx("All")} (${pipelines.length})</button>
          <button class="filter-chip" data-p-status="fail">${tx("Failed")} (${failCount})</button>
          <button class="filter-chip" data-p-status="warn">${tx("Warnings")} (${warnCount})</button>
          <button class="filter-chip" data-p-status="pass">${tx("Successful")} (${passCount})</button>
        </div>
        <select class="select" aria-label="${tx("Merge request")}" id="p-mr-filter" style="max-width:300px;">
          <option value="all">${tx("All merge requests")}</option>
          ${mrChoices.map(([num, label]) => `<option value="${num}">${esc(label)}</option>`).join('')}
        </select>
      </div>

      <div id="pipelines-list" style="display:flex;flex-direction:column;gap:12px;"></div>
    `;

    const drawPipelines = () => {
      const listEl = mainEl.querySelector<HTMLElement>('#pipelines-list')!;
      listEl.innerHTML = '';

      const filtered = pipelines.filter((p) => {
        if (statusFilter !== 'all' && p.overallStatus !== statusFilter) return false;
        if (mrFilter !== 'all' && String(p.mrNumber) !== mrFilter) return false;
        return true;
      });

      if (filtered.length === 0) {
        listEl.innerHTML = `<div class="card">${tx("No pipeline runs match these filters.")}</div>`;
        return;
      }

      const runId = initialQuery?.get('run');
      const selected = filtered.findIndex(r=>r.id===runId);
      if (runId && selected === -1 && statusFilter === 'all' && mrFilter === 'all') {
        listEl.innerHTML = `<p class="meta">${tx("Run missing from recent checks. See the relevant merge request history.")}</p>`;
      }
      const firstProblem = filtered.findIndex(p=>p.overallStatus!=='pass');
      const expandIdx = selected >= 0 ? selected : runId ? -1 : firstProblem;
      filtered.forEach((run, idx) => {
        const card = createPipelineCard({
          automaticChecks: detail.automaticChecks,
          slug,
          run,
          mrNumber: run.mrNumber,
          defaultExpanded: idx === expandIdx,
          initialGateId: idx === selected ? initialQuery?.get('stage') ?? undefined : undefined,
          canRerun: run.mrStatus === 'open',
          onRerun: async (mrNum) => {
            try {
              await api.checkMr(slug, mrNum);
              ctx.toast(`${tx("Pipeline for MR !")}${mrNum} ${tx("restarted")}`);
              await renderRepoPage(root, slug, ctx, 'pipelines');
            } catch (err) {
              ctx.toast(String(err), true);
            }
          },
        });
        listEl.appendChild(card);
        if (idx === selected) card.scrollIntoView({block: 'nearest'});
      });
    };

    mainEl.querySelectorAll<HTMLButtonElement>('[data-p-status]').forEach((btn) => {
      btn.addEventListener('click', () => {
        statusFilter = btn.dataset.pStatus as typeof statusFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-p-status]').forEach((b) => {
          b.classList.toggle('active', b.dataset.pStatus === statusFilter);
        });
        drawPipelines();
      });
    });

    mainEl.querySelector<HTMLSelectElement>('#p-mr-filter')?.addEventListener('change', (e) => {
      mrFilter = (e.target as HTMLSelectElement).value;
      drawPipelines();
    });

    drawPipelines();
    return;
  }

  // ================= SECTION: BRANCHES =================
  if (section === 'branches') {
    const open = mrs.filter((mr) => mr.status === 'open');
    const branchActions = (branch: BranchView) => {
      if (branch.protected) return '';
      // The server protects both sides of any open request from deletion.
      const linked = open.filter((mr) => mr.sourceBranch === branch.name || mr.targetBranch === branch.name);
      const actions = [
        `<button class="btn btn-sm" data-sync-branch="${esc(branch.name)}" ${branch.dirty.isDirty ? `disabled title="${tx("Commit the draft first")}"` : ''}>${tx("Sync")} ${esc(detail.repo.defaultBranch)}</button>`,
        ...linked.map((mr) =>
          `<a class="btn btn-sm" href="#/repos/${encSlug}/mr/${mr.number}" title="${esc(mr.title)}">MR !${mr.number}</a>`,
        ),
      ];
      if (!linked.some((mr) => mr.sourceBranch === branch.name && mr.targetBranch === detail.repo.defaultBranch)) {
        actions.push(`<button class="btn btn-sm" data-mr-branch="${esc(branch.name)}">${tx("Create MR")}</button>`);
      }
      if (!linked.length && !branch.dirty.isDirty) {
        actions.push(`<button class="btn btn-sm" style="color:var(--red)" data-delete-branch="${esc(branch.name)}">${tx("Delete")}</button>`);
      }
      return actions.join('');
    };
    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${tx("Branches")}</h1>
        </div>
        <div class="actions-row">
          <button class="btn btn-primary" id="br-btn-new">+ ${tx("Branch")}</button>
        </div>
      </div>

      <div class="table-wrap">
        <table class="table">
          <thead>
            <tr>
              <th>${tx("Branch")}</th>
              <th>${tx("Commit")}</th>
              <th>${tx("Studio document")}</th>
              <th>${tx("Draft")}</th>
              <th>${tx("Actions")}</th>
            </tr>
          </thead>
          <tbody>
            ${detail.branches
              .map(
                (b: BranchView) => `
              <tr>
                <td>
                  <div style="display:flex;align-items:center;gap:6px;">
                    <span class="mono" style="font-weight:700;">${esc(b.name)}</span>
                    ${b.protected ? `<span class="badge badge-info">${tx("Protected")}</span>` : ''}
                  </div>
                </td>
                <td class="mono">${esc(b.headCommit.slice(0, 8))}</td>
                <td>
                  <div style="display:flex;align-items:center;gap:6px;">
                    <code class="mono" >${esc(b.workspaceDocId)}</code>
                    <button class="btn btn-sm" data-copy-ws="${esc(b.workspaceDocId)}" title="${tx("Copy document ID for MCP")}">${tx("Copy")}</button>
                  </div>
                </td>
                <td>
                  ${
                    b.dirty.isDirty
                      ? `<span class="badge badge-warn">+${b.dirty.added} ~${b.dirty.modified} -${b.dirty.deleted} (rev ${b.dirty.liveRevision})</span>`
                      : `<span class="badge badge-pass">${tx("Clean · rev.")} ${b.dirty.liveRevision}</span>`
                  }
                </td>
                <td>
                  <div class="actions-row" style="gap:6px;">
                    <a class="btn btn-sm" href="${studioUrl(b.studioDocId ?? b.workspaceDocId, { repo: slug, branch: b.name, readonly: b.protected })}" target="_blank" rel="noreferrer">
                      ${tx("Open Studio ↗")}
                    </a>
                    ${
                      b.dirty.isDirty
                        ? `${b.protected ? '' : `<button class="btn btn-sm btn-emerald" data-commit-branch="${esc(b.name)}">${tx("Commit changes")}</button>`}
                           <button class="btn btn-sm" data-fork-draft="${esc(b.name)}">${tx("Copy to branch")}</button>
                           <button class="btn btn-sm" data-reset-branch="${esc(b.name)}">${tx("Reset")}</button>`
                        : ''
                    }
                    ${branchActions(b)}
                  </div>
                </td>
              </tr>
            `,
              )
              .join('')}
          </tbody>
        </table>
      </div>
    `;

    mainEl.querySelector('#br-btn-new')?.addEventListener('click', () => openBranchModal());
    mainEl.querySelectorAll<HTMLButtonElement>('[data-fork-draft]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const draft = detail.branches.find((b) => b.name === btn.dataset.forkDraft);
        if (draft) openBranchModal(draft);
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-copy-ws]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const val = btn.dataset.copyWs ?? '';
        await navigator.clipboard.writeText(val);
        ctx.toast(`${tx("Copied MCP document ID")}: ${val}`);
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-reset-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.resetBranch ?? '';
        const branch = detail.branches.find((b) => b.name === bname);
        if (!branch || !window.confirm(`${tx("Reset draft")} «${bname}» ${tx("to commit")} ${branch.headCommit.slice(0, 8)}? ${tx("This will replace the edits in Studio.")}`)) return;
        try {
          await api.resetBranch(slug, bname, branch.dirty.liveRevision);
          ctx.toast(`${tx("Branch draft")} ${bname} ${tx("reset to HEAD")}`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-commit-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openCommitModal(btn.dataset.commitBranch ?? ''));
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-mr-branch]').forEach((btn) => {
      btn.addEventListener('click', () => openMrModal(btn.dataset.mrBranch ?? ''));
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-sync-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.syncBranch ?? '';
        try {
          const res = await api.syncBranch(slug, { branch: bname, target: detail.repo.defaultBranch, expectedRevision: detail.branches.find(b => b.name === bname)?.dirty.liveRevision });
          if (res.status === 'upToDate') ctx.toast(`${tx("Branch")} ${bname} ${tx("already up to date")}`);
          else if (res.status === 'synced') ctx.toast(`${tx("Changes")} ${detail.repo.defaultBranch} ${tx("merged into")} ${bname}`);
          else ctx.toast(`${tx("Sync conflicts")} (${res.conflicts.length})`, true);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });

    mainEl.querySelectorAll<HTMLButtonElement>('[data-delete-branch]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const bname = btn.dataset.deleteBranch ?? '';
        if (!window.confirm(`${tx("Delete branch")} «${bname}» ${tx("and its Studio workspace?")}`)) return;
        try {
          await api.deleteBranch(slug, bname);
          ctx.toast(`${tx("Branch")} ${bname} ${tx("deleted")}`);
          await renderRepoPage(root, slug, ctx, 'branches');
        } catch (err) {
          ctx.toast(String(err), true);
        }
      });
    });
    return;
  }

  // ================= SECTION: COMMITS =================
  if (section === 'commits') {
    let selectedRef = '';
    let commits: CommitRecord[] = detail.recentCommits;
    const diffCache = new Map<string, DiffResponse>();
    const expandedDiffs = new Set<string>();

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${tx("Commit history")}</h1>
        </div>
        <div class="actions-row">
          <select class="select mono" aria-label="${tx("Branch")}" id="commit-ref-filter" style="min-width:220px;">
            <option value="">${tx("All branches")} (${detail.totalCommitCount} ${tx("commits)")}</option>
            ${detail.branches
              .map((b) => `<option value="${esc(b.name)}">${tx("branch")}: ${esc(b.name)}</option>`)
              .join('')}
          </select>
        </div>
      </div>

      <div class="table-wrap" id="commits-table-card"></div>
    `;

    const drawCommits = () => {
      const wrap = mainEl.querySelector<HTMLElement>('#commits-table-card')!;
      if (commits.length === 0) {
        wrap.innerHTML = `<div style="padding:16px;">${tx("No commits found.")}</div>`;
        return;
      }

      wrap.innerHTML = `
        <table class="table">
          <thead>
            <tr>
              <th>${tx("Commit")}</th>
              <th>${tx("Message and intents")}</th>
              <th>${tx("Author")}</th>
              <th>${tx("Parents")}</th>
              <th>${tx("Entities")}</th>
              <th>${tx("Actions / Export")}</th>
            </tr>
          </thead>
          <tbody>
            ${commits
              .map((c) => {
                const diffData = diffCache.get(c.hash);
                const isOpen = expandedDiffs.has(c.hash);
                return `
              <tr>
                <td class="mono">
                  <div><b>${esc(c.hash.slice(0, 8))}</b></div>
                  <div style="font-size:11px;color:var(--text-faint);">${fmtDate(c.createdAtMs)}</div>
                </td>
                <td>
                  <div style="font-weight:600;">${esc(c.message)}</div>
                  ${
                    c.intentSummary
                      ? `<div class="mono" style="font-size:11px;color:var(--text-faint);margin-top:2px;">${esc(c.intentSummary)}</div>`
                      : ''
                  }
                </td>
                <td>${actorBadge(c.actorType, c.author)}</td>
                <td class="mono" style="font-size:11px;">
                  ${c.parents.length === 0 ? 'root' : c.parents.map((p) => p.slice(0, 8)).join(', ')}
                </td>
                <td>${c.entityCount}</td>
                <td>
                  <div class="actions-row" style="gap:4px;">
                    ${
                      c.parents.length > 0
                        ? `<button class="btn btn-sm ${isOpen ? 'btn-primary' : ''}" data-commit-diff="${esc(c.hash)}">
                             ${isOpen ? tx("Hide diff") : 'Diff'}
                           </button>`
                        : ''
                    }
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/export.ifc">IFC</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/export.glb">GLB</a>
                    <a class="btn btn-sm" href="/factory/api/v1/repos/${encSlug}/commits/${c.hash}/quantities" target="_blank">${tx("Metrics")}</a>
                  </div>
                </td>
              </tr>
              ${
                isOpen && diffData
                  ? `<tr>
                       <td colspan="6" style="background:var(--surface-muted);padding:12px 16px;">
                         <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:8px;">
                           <div class="actions-row" style="gap:6px;">
                             <span class="badge badge-pass">+${diffData.diff.summary.added} ${tx("added")}</span>
                             <span class="badge badge-warn">~${diffData.diff.summary.modified} ${tx("changed")}</span>
                             <span class="badge badge-fail">-${diffData.diff.summary.deleted} ${tx("deleted")}</span>
                           </div>
                           <div class="mono" style="font-size:11.5px;color:var(--text-muted);">
                             GFA: <span class="${deltaClass(diffData.tepDiff.grossFloorAreaM2.delta)}">${fmtDelta(diffData.tepDiff.grossFloorAreaM2.delta)} ${tx("m²")}</span> ·
                             ${tx("Residential")}: <span class="${deltaClass(diffData.tepDiff.residentialAreaM2.delta)}">${fmtDelta(diffData.tepDiff.residentialAreaM2.delta)} ${tx("m²")}</span>
                           </div>
                         </div>
                         <div style="display:flex;flex-wrap:wrap;gap:6px;">
                           ${diffData.diff.added.slice(0, 12).map((a) => `<span class="badge badge-pass">+ ${esc(a.name)}</span>`).join('')}
                           ${diffData.diff.modified.slice(0, 12).map((m) => `<span class="badge badge-warn">~ ${esc(m.name)} (${m.fields.length} ${tx("fields)")}</span>`).join('')}
                           ${diffData.diff.deleted.slice(0, 12).map((d) => `<span class="badge badge-fail">- ${esc(d.name)}</span>`).join('')}
                         </div>
                       </td>
                     </tr>`
                  : ''
              }
            `;
              })
              .join('')}
          </tbody>
        </table>
      `;

      wrap.querySelectorAll<HTMLButtonElement>('[data-commit-diff]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const hash = btn.dataset.commitDiff ?? '';
          if (expandedDiffs.has(hash)) {
            expandedDiffs.delete(hash);
            drawCommits();
            return;
          }
          const commit = commits.find((c) => c.hash === hash);
          if (!commit || commit.parents.length === 0) return;
          if (!diffCache.has(hash)) {
            try {
              const res = await api.diffRefs(slug, commit.parents[0], commit.hash);
              diffCache.set(hash, res);
            } catch (err) {
              ctx.toast(String(err), true);
              return;
            }
          }
          expandedDiffs.add(hash);
          drawCommits();
        });
      });
    };

    mainEl.querySelector<HTMLSelectElement>('#commit-ref-filter')?.addEventListener('change', async (e) => {
      selectedRef = (e.target as HTMLSelectElement).value;
      try {
        commits = await api.listCommits(slug, selectedRef || undefined, 60);
        drawCommits();
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    drawCommits();
    return;
  }

  // ================= SECTION: BUILD ARTIFACTS =================
  if (section === 'artifacts') {
    let kindFilter: 'all' | ArtifactKind = 'all';
    const gateRunFilter = initialQuery?.get('gateRunId')?.trim() || '';
    let artifacts: BuildArtifactRecord[] = [];
    try {
      artifacts = await api.listRepoArtifacts(slug, { gateRunId: gateRunFilter || undefined, limit: 500 });
    } catch (err) {
      mainEl.innerHTML = `<div class="card">${tx("Could not load artifacts")}: ${esc(String(err))}</div>`;
      return;
    }

    mainEl.innerHTML = `
      <div class="page-header">
        <div>
          <h1 class="page-title">${tx("Build artifacts")}</h1>
          <p class="page-subtitle">
            ${tx("Choose Packages to download all files as a ZIP. The browser verifies the SHA-256 hash of each file.")}
          </p>
        </div>
        <div class="actions-row" style="gap:8px;">
          <select class="select mono" aria-label="${tx("Build from branch")}" id="art-build-ref" style="min-width:min(100%,190px);">
            ${detail.branches
              .map(
                (b) =>
                  `<option value="${esc(b.name)}" ${b.name === detail.repo.defaultBranch ? 'selected' : ''}>${esc(b.name)} (${esc(b.headCommit.slice(0, 8))})</option>`,
              )
              .join('')}
          </select>
          <button class="btn btn-primary" id="art-build-btn">${tx("Build package")}</button>
        </div>
      </div>

      <div class="filter-bar">
        <div class="actions-row" style="gap:6px;">
          <button class="filter-chip active" data-art-kind="all">${tx("All")} (${artifacts.length})</button>
          <button class="filter-chip" data-art-kind="manifest">${tx("Packages")} (${artifacts.filter(a => a.kind === 'manifest').length})</button>
          <button class="filter-chip" data-art-kind="scheduleCsv">${tx("CSV schedules")} (${artifacts.filter(a => a.kind === 'scheduleCsv').length})</button>
          <button class="filter-chip" data-art-kind="roomsCsv">${tx("Room schedule CSV")} (${artifacts.filter(a => a.kind === 'roomsCsv').length})</button>
          <button class="filter-chip" data-art-kind="model">BIMbo (${artifacts.filter(a => a.kind === 'model').length})</button>
          ${artifacts.some(a => a.kind === 'asset') ? `<button class="filter-chip" data-art-kind="asset">${tx("Assets")}</button>` : ''}
          <button class="filter-chip" data-art-kind="ifc43">IFC 4.3 (${artifacts.filter((a) => a.kind === 'ifc43').length})</button>
          <button class="filter-chip" data-art-kind="glb">GLB 3D (${artifacts.filter((a) => a.kind === 'glb').length})</button>
          <button class="filter-chip" data-art-kind="quantities">${tx("Metrics JSON")} (${artifacts.filter((a) => a.kind === 'quantities').length})</button>
          <button class="filter-chip" data-art-kind="storeySvg">2D SVG (${artifacts.filter((a) => a.kind === 'storeySvg').length})</button>
        </div>
        ${
          gateRunFilter
            ? `<div class="actions-row" style="gap:6px;" id="art-gate-pill">
                 <span class="badge badge-info mono">${tx("Pipeline")}: ${esc(gateRunFilter.slice(0, 14))}</span>
                 <button class="btn btn-sm" id="art-clear-gate">${tx("Clear filter")}</button>
               </div>`
            : ''
        }
      </div>

      <div class="table-wrap" id="artifacts-table-wrap"></div>
    `;

    const drawArtifacts = () => {
      const wrap = mainEl.querySelector<HTMLElement>('#artifacts-table-wrap')!;
      const filtered = artifacts.filter((a) => {
        if ((kindFilter as string) !== 'all' && a.kind !== kindFilter) return false;
        if (gateRunFilter && a.gateRunId !== gateRunFilter) return false;
        return true;
      });
      if (filtered.length === 0) {
        wrap.innerHTML = `<div style="padding:16px;color:var(--text-muted);">${tx("No matching artifacts. Build a package first.")}</div>`;
        return;
      }

      wrap.innerHTML = `
        <table class="table">
          <thead>
            <tr>
              <th>${tx("Type")}</th>
              <th>${tx("File and description")}</th>
              <th>${tx("Source / Commit")}</th>
              <th>${tx("Size")}</th>
              <th>SHA-256</th>
              <th>${tx("Date")}</th>
              <th>${tx("Actions")}</th>
            </tr>
          </thead>
          <tbody>
            ${filtered
              .map(
                (a) => `
              <tr>
                <td>${artifactKindBadge(a.kind)}</td>
                <td>
                  <div style="font-weight:600;">${esc(a.label)}</div>
                  <div class="mono" style="font-size:11.5px;color:var(--text-faint);">${esc(a.filename)}</div>
                </td>
                <td>
                  <div class="actions-row" style="gap:5px;">
                    ${a.branchName ? `<span class="badge badge-muted mono">${esc(a.branchName)}</span>` : ''}
                    ${a.mrNumber ? `<a class="badge badge-info" href="#/repos/${encSlug}/mr/${a.mrNumber}/artifacts">MR !${a.mrNumber}</a>` : ''}
                  </div>
                  <div class="mono" style="font-size:11px;color:var(--text-faint);margin-top:2px;">${esc(a.commitHash.slice(0, 8))} · ${esc(a.createdBy)}</div>
                </td>
                <td class="mono">${fmtBytes(a.sizeBytes)}</td>
                <td>
                  <button class="btn btn-sm mono" data-copy-sha="${esc(a.sha256)}" title="${esc(a.sha256)}">
                    ${esc(a.sha256.slice(0, 10))}…
                  </button>
                </td>
                <td style="font-size:12px;color:var(--text-muted);">${fmtDate(a.createdAtMs)}</td>
                <td>
                  <div class="actions-row" style="gap:6px;">
                    ${packageButton(a)}
                    <a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" download="${esc(a.filename)}">
                      ${tx("Download")}
                    </a>
                    ${
                      a.kind === 'storeySvg' || a.kind === 'quantities'
                        ? `<a class="btn btn-sm" href="${api.artifactDownloadUrl(slug, a.id)}" target="_blank" rel="noreferrer">↗</a>`
                        : ''
                    }
                  </div>
                </td>
              </tr>
            `,
              )
              .join('')}
          </tbody>
        </table>
      `;

      bindPackages(wrap, slug, filtered, msg => ctx.toast(msg, true));
      wrap.querySelectorAll<HTMLButtonElement>('[data-copy-sha]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const sha = btn.dataset.copySha ?? '';
          await navigator.clipboard.writeText(sha);
          ctx.toast(`SHA-256 ${tx("copied")}: ${sha}`);
        });
      });
    };

    mainEl.querySelectorAll<HTMLButtonElement>('[data-art-kind]').forEach((btn) => {
      btn.addEventListener('click', () => {
        kindFilter = btn.dataset.artKind as typeof kindFilter;
        mainEl.querySelectorAll<HTMLButtonElement>('[data-art-kind]').forEach((b) => {
          b.classList.toggle('active', b.dataset.artKind === kindFilter);
        });
        drawArtifacts();
      });
    });

    mainEl.querySelector('#art-clear-gate')?.addEventListener('click', () => {
      window.location.hash = `#/repos/${encSlug}/artifacts`;
    });

    mainEl.querySelector('#art-build-btn')?.addEventListener('click', async () => {
      const ref = mainEl.querySelector<HTMLSelectElement>('#art-build-ref')?.value;
      try {
        await api.buildRepoArtifacts(slug, { ref, actor: 'architect-ui' });
        ctx.toast(`${tx("Built IFC, GLB, metrics and SVG for")} ${ref ?? 'main'}`);
        if (gateRunFilter) window.location.hash = `#/repos/${encSlug}/artifacts`;
        else await renderRepoPage(root, slug, ctx, 'artifacts');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });

    drawArtifacts();
    return;
  }

  // ================= SECTION: STANDARDS =================
  const s: StandardsConfig = detail.standards;
  const solar = s.norms?.config?.insolation;
  const north = solar?.trueNorthRad;
  mainEl.innerHTML = `
    <div class="page-header">
      <div>
        <h1 class="page-title">${tx("Design standards")}</h1>
        <p class="page-subtitle">
          ${detail.automaticChecks ? tx("Open requests will be checked again.") : tx("Settings take effect the next time you run checks.")}
        </p>
      </div>
    </div>
    <div class="standards">
      <div class="standards-fields">
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min floor height (m)")}</div>
          <input class="input" type="number" step="0.05" id="std-min-h" value="${s.minStoreyHeightM}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Max floor height (m)")}</div>
          <input class="input" type="number" step="0.05" id="std-max-h" value="${s.maxStoreyHeightM}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min corridor width (m)")}</div>
          <input class="input" type="number" step="0.05" id="std-corr-w" value="${s.minCorridorWidthM}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Max new clashes")}</div>
          <input class="input" type="number" step="1" id="std-max-clashes" value="${s.maxNewClashes}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min living room area (m²)")}</div>
          <input class="input" type="number" step="0.5" id="std-area-living" value="${s.minAreaByFunction['living'] ?? 14}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min bedroom area (m²)")}</div>
          <input class="input" type="number" step="0.5" id="std-area-bedroom" value="${s.minAreaByFunction['bedroom'] ?? 9}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min kitchen area (m²)")}</div>
          <input class="input" type="number" step="0.5" id="std-area-kitchen" value="${s.minAreaByFunction['kitchen'] ?? 6}" />
        </label>
        <label>
          <div style="font-size:12px;color:var(--text-muted);">${tx("Min bathroom area (m²)")}</div>
          <input class="input" type="number" step="0.5" id="std-area-bathroom" value="${s.minAreaByFunction['bathroom'] ?? 3}" />
        </label>
      </div>
      <div style="display:flex;gap:18px;flex-wrap:wrap;margin-top:14px;">
        <label style="display:flex;align-items:center;gap:6px;">
          <input type="checkbox" id="std-mep" ${s.requireMepConnected ? 'checked' : ''} />
          <span>${tx("Require connected MEP systems")}</span>
        </label>
        <label style="display:flex;align-items:center;gap:6px;">
          <input type="checkbox" id="std-soft" ${s.includeSoftDiagnostics ? 'checked' : ''} />
          <span>${tx("Include BIMbo checks")}</span>
        </label>
        <label style="display:flex;align-items:center;gap:6px;">
          <input type="checkbox" id="std-soft-block" ${s.blockOnSoftDiagnostics ? 'checked' : ''} />
          <span>${tx("Block merge on failed automatic checks")}</span>
        </label>
        <label style="display:flex;align-items:center;gap:6px;">
          <input type="checkbox" id="std-norms-enabled" ${s.norms?.enabled !== false ? 'checked' : ''} />
          <span>${tx("Check sunlight, daylight, fire safety and parking")}</span>
        </label>
        <label style="display:flex;align-items:center;gap:6px;">
          <input type="checkbox" id="std-norms-block" ${s.norms?.blockOnRegressions ? 'checked' : ''} />
          <span>${tx("Block new and worsened violations")}</span>
        </label>
        <label><input type="checkbox" id="std-baseline" ${s.norms?.blockOnBaseline ? 'checked' : ''} /> ${tx("Also block existing violations")}</label>
      </div>
      <details style="margin-top:14px">
        <summary>${tx("Calculation settings")}</summary>
        <p class="meta">${tx("Blank fields use coordinates and north from the model. Without a site location, the preliminary sunlight calculation uses Moscow coordinates.")}</p>
        <div class="standards-fields">
          <label>${tx("Latitude, °")}<input class="input" type="number" step="any" min="-90" max="90" id="std-lat" value="${solar?.latitudeDeg ?? ''}" /></label>
          <label>${tx("Longitude, °")}<input class="input" type="number" step="any" min="-180" max="180" id="std-lon" value="${solar?.longitudeDeg ?? ''}" /></label>
          <label>${tx("North counterclockwise from +Y, °")}<input class="input" type="number" step="any" id="std-north" value="${north == null ? '' : north * 180 / Math.PI}" /></label>
          <label>${tx("Min exit door width, m")}<input class="input" type="number" min="0.001" step="any" id="std-door" required value="${s.norms?.config?.fire?.minEgressDoorWidthM ?? 0.9}" /></label>
        </div>
      </details>
      <div class="actions-row" style="margin-top:16px;">
        <button class="btn btn-primary" id="btn-save-standards">${tx("Save")}</button>
      </div>
      ${
        (s.waivers?.length ?? 0) > 0
          ? `<div style="margin-top:24px;">
               <h3 style="font-size:14.5px;margin-bottom:8px;">${tx("Active waivers")}</h3>
               <div class="table-wrap">
                 <table class="table">
                   <thead><tr><th>${tx("Rule")}</th><th>${tx("Entity")}</th><th>${tx("Reason")}</th><th>${tx("Approved by")}</th><th></th></tr></thead>
                   <tbody>
                     ${s.waivers!.map((w) => `
                       <tr>
                         <td class="mono">${esc(w.ruleCode)}</td>
                         <td class="mono">${w.entityId ? esc(w.entityId) : tx("All")}</td>
                         <td>${esc(w.reason)}</td>
                         <td>${esc(w.approvedBy)}</td>
                         <td><button class="btn btn-sm" data-del-waiver="${esc(w.id)}">${tx("Delete")}</button></td>
                       </tr>
                     `).join('')}
                   </tbody>
                 </table>
               </div>
             </div>`
          : ''
      }
    </div>
  `;

  mainEl.querySelectorAll<HTMLButtonElement>('[data-del-waiver]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const wid = btn.dataset.delWaiver ?? '';
      try {
        await api.deleteWaiver(slug, wid);
        ctx.toast(tx("Waiver removed"));
        await renderRepoPage(root, slug, ctx, 'standards');
      } catch (err) {
        ctx.toast(String(err), true);
      }
    });
  });

  mainEl.querySelector('#btn-save-standards')?.addEventListener('click', async () => {
    for (const field of Array.from(mainEl.querySelectorAll<HTMLInputElement>('details input[type=number]'))) {
      if (!field.checkValidity()) { field.closest('details')!.open = true; field.reportValidity(); return; }
    }
    const numberOrNull = (selector: string) => {
      const field = mainEl.querySelector<HTMLInputElement>(selector)!;
      return field.value ? field.valueAsNumber : null;
    };
    const northDegrees = numberOrNull('#std-north');
    const next: StandardsConfig = {
      ...s,
      minStoreyHeightM: Number(mainEl.querySelector<HTMLInputElement>('#std-min-h')?.value ?? 2.7),
      maxStoreyHeightM: Number(mainEl.querySelector<HTMLInputElement>('#std-max-h')?.value ?? 4.5),
      minCorridorWidthM: Number(mainEl.querySelector<HTMLInputElement>('#std-corr-w')?.value ?? 1.4),
      maxNewClashes: Number(mainEl.querySelector<HTMLInputElement>('#std-max-clashes')?.value ?? 0),
      minAreaByFunction: {
        ...s.minAreaByFunction,
        living: Number(mainEl.querySelector<HTMLInputElement>('#std-area-living')?.value ?? 14),
        bedroom: Number(mainEl.querySelector<HTMLInputElement>('#std-area-bedroom')?.value ?? 9),
        kitchen: Number(mainEl.querySelector<HTMLInputElement>('#std-area-kitchen')?.value ?? 6),
        bathroom: Number(mainEl.querySelector<HTMLInputElement>('#std-area-bathroom')?.value ?? 3),
      },
      requireMepConnected: mainEl.querySelector<HTMLInputElement>('#std-mep')?.checked ?? true,
      includeSoftDiagnostics: mainEl.querySelector<HTMLInputElement>('#std-soft')?.checked ?? true,
      blockOnSoftDiagnostics: mainEl.querySelector<HTMLInputElement>('#std-soft-block')?.checked ?? false,
      norms: {
        enabled: mainEl.querySelector<HTMLInputElement>('#std-norms-enabled')?.checked ?? true,
        blockOnRegressions: mainEl.querySelector<HTMLInputElement>('#std-norms-block')?.checked ?? false,
        blockOnBaseline: mainEl.querySelector<HTMLInputElement>('#std-baseline')!.checked,
        config: {
          ...s.norms?.config,
          insolation: {
            ...solar, latitudeDeg: numberOrNull('#std-lat'), longitudeDeg: numberOrNull('#std-lon'),
            trueNorthRad: northDegrees == null ? null : northDegrees * Math.PI / 180,
          },
          fire: { ...s.norms?.config?.fire, minEgressDoorWidthM: numberOrNull('#std-door') ?? 0.9 },
        },
      },
    };
    try {
      await api.putStandards(slug, next);
      ctx.toast(tx("Standards saved"));
      await renderRepoPage(root, slug, ctx, 'standards');
    } catch (err) {
      ctx.toast(String(err), true);
    }
  });
}
