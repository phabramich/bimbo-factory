import { t as tx } from './i18n';
import { el } from './tools/helpers';
import { words } from './coordination';

// Modal drafts live outside the inspector, which may refresh over WebSocket.
// Guard the revision immediately before sending, including after any await.
export function draft(title: string, submitLabel: string) {
  const dialog = el('dialog', 'edit-dialog');
  dialog.setAttribute('aria-label', title);
  const form = el('form');
  const body = el('fieldset');
  const actions = el('div', 'edit-actions');
  const feedback = el('div', 'edit-message');
  feedback.setAttribute('role', 'status');
  const cancel = button(tx('Cancel'), () => dialog.close());
  const save = el('button', 'btn primary-action', submitLabel);
  save.type = 'submit';
  actions.append(cancel, save);
  form.append(el('h2', '', title), body, feedback, actions);
  dialog.append(form);
  document.body.append(dialog);
  dialog.onclose = () => dialog.remove();
  dialog.oncancel = e => {
    if (cancel.disabled) e.preventDefault();
  };
  dialog.onkeydown = e => e.stopPropagation();
  form.oninput = () => feedback.replaceChildren();

  function field<T extends HTMLInputElement | HTMLSelectElement>(caption: string, control: T, wide = false) {
    const label = el('label', wide ? 'wide' : '', caption);
    control.setAttribute('aria-label', caption);
    label.append(control);
    body.append(label);
    return control;
  }
  function text(caption: string, value: string, required = true) {
    const input = el('input');
    input.type = 'text';
    input.value = value;
    input.maxLength = 256;
    input.required = required;
    if (required) input.pattern = '.*\\S.*';
    return field(caption, input, true);
  }
  function number(caption: string, value: number, min?: number) {
    const input = el('input');
    input.type = 'number';
    input.step = 'any';
    input.value = String(Number(value.toFixed(8)));
    input.required = true;
    if (min !== undefined) input.min = String(min);
    return field(caption, input);
  }
  function check(caption: string, value: boolean) {
    const input = el('input');
    input.type = 'checkbox';
    input.checked = value;
    return field(caption, input, true);
  }
  function select(caption: string, value: string, values: string[]) {
    const input = el('select');
    values.forEach(key => input.add(new Option(words(key), key)));
    input.value = value;
    return field(caption, input, true);
  }
  function note(message: string) {
    const note = el('div', 'wide edit-note', message);
    body.append(note);
    return note;
  }
  function open(commit: () => Promise<void>, preview?: () => Promise<string>) {
    const test = button(tx('Check changes'), () => void run(false));
    if (preview) actions.prepend(test);
    async function run(apply: boolean) {
      if (save.disabled || !form.reportValidity()) return;
      body.disabled = save.disabled = cancel.disabled = test.disabled = true;
      feedback.textContent = apply ? tx('Saving…') : tx('Checking…');
      try {
        if (apply) {
          await commit();
          dialog.close();
        } else if (preview) feedback.textContent = await preview();
      } catch (error) {
        feedback.textContent = error instanceof Error ? error.message : String(error);
      } finally {
        body.disabled = save.disabled = cancel.disabled = test.disabled = false;
      }
    }
    form.onsubmit = e => {
      e.preventDefault();
      void run(true);
    };
    dialog.showModal();
  }
  return { body, dialog, field, text, number, select, check, note, open };
}

export function button(text: string, action: () => void) {
  const b = el('button', 'btn', text);
  b.type = 'button';
  b.onclick = action;
  return b;
}

export const functions = [
  'living',
  'kitchen',
  'bedroom',
  'bathroom',
  'corridor',
  'lobby',
  'office',
  'retail',
  'technical',
  'stairwell',
  'elevator',
  'parking',
  'storage',
  'balcony',
  'terrace',
  'other',
];

// A final, explicit click is required even if a command was started by Enter.
// Cancel, Escape and Undo discard this proposal without sending a transaction.
export function review(title: string, detail: string): Promise<boolean> {
  const d = draft(title, tx('Apply'));
  d.dialog.classList.add('review');
  d.note(detail);
  return new Promise(resolve => {
    d.dialog.addEventListener('close', () => resolve(false));
    d.dialog.addEventListener('keydown', e => {
      if ((e.metaKey || e.ctrlKey) && (e.code === 'KeyZ' || e.key.toLowerCase() === 'z')) {
        e.preventDefault();
        d.dialog.close();
      }
    });
    d.open(async () => resolve(true));
  });
}
