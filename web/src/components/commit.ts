import { api, type BranchView } from '../api';
import { esc } from './format';
import type { PageContext } from '../pages/repos';

export function openCommit(
  host: HTMLElement, slug: string, branch: Pick<BranchView, 'name' | 'headCommit' | 'dirty'>,
  ctx: PageContext, refresh: () => Promise<void>,
) {
  const d = branch.dirty;
  host.innerHTML = `<dialog class="modal commit-dialog" aria-labelledby="commit-title">
    <form>
      <h3 id="commit-title">Коммит в ${esc(branch.name)}</h3>
      <p class="meta">Изменения Studio · добавлено ${d.added}, изменено ${d.modified}, удалено ${d.deleted}</p>
      <label>Сообщение коммита<input class="input" id="cm-msg" required value="Правки из Studio" /></label>
      <label>Автор<input class="input" id="cm-author" value="architect" /></label>
      <div role="alert" class="blocked"></div>
      <div class="actions-row"><button type="button" class="btn" id="m-cancel">Отмена</button>
        <button type="submit" class="btn btn-primary" id="m-ok">Закоммитить</button></div>
    </form>
  </dialog>`;
  const dialog = host.querySelector('dialog')!;
  const message = dialog.querySelector<HTMLInputElement>('#cm-msg')!;
  const save = dialog.querySelector<HTMLButtonElement>('#m-ok')!;
  const cancel = dialog.querySelector<HTMLButtonElement>('#m-cancel')!;
  const error = dialog.querySelector<HTMLElement>('[role=alert]')!;
  dialog.onclose = () => dialog.remove();
  dialog.oncancel = event => { if (save.disabled) event.preventDefault(); };
  cancel.onclick = () => dialog.close();
  dialog.querySelector('form')!.onsubmit = async event => {
    event.preventDefault();
    if (save.disabled) return;
    if (!message.value.trim()) {
      error.textContent = 'Введите сообщение коммита.';
      message.focus();
      return;
    }
    error.textContent = '';
    save.disabled = cancel.disabled = true;
    save.textContent = 'Сохраняем…';
    try {
      const commit = await api.createCommit(slug, {
        branch: branch.name, message: message.value.trim(),
        author: dialog.querySelector<HTMLInputElement>('#cm-author')!.value.trim() || 'architect',
        expectedRevision: d.liveRevision, expectedHeadCommit: branch.headCommit,
      });
      dialog.close();
      ctx.toast(`Коммит ${commit.hash.slice(0, 8)} сохранён в ${branch.name}`);
    } catch (err) {
      error.textContent = String(err);
      save.disabled = cancel.disabled = false;
      save.textContent = 'Закоммитить';
      return;
    }
    if (host.isConnected) await refresh();
  };
  dialog.showModal();
  message.select();
}
