// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A new recovery key, shown once. The dialog stays until its last six
// digits are typed back, so that a person who goes on has looked at it:
// Escape does not close it. The key leaves the page with the dialog.

import { h, icon, uniqueId } from '../../dom.js';
import { openModal } from '../../shell/dialogs.js';
import { keyRows, lastDigits } from './encryption-model.js';

/** The QR code of `key`, for a phone to take a picture of, or null. */
async function pictureOf(key) {
  const { qrSvg } = await import('../../qr.js');
  try {
    return qrSvg(key, 'QR code of the recovery key. The same digits are written beside it.');
  } catch (error) {
    if (error instanceof RangeError) return null;
    throw error;
  }
}

/** Shows `key` and resolves when its last six digits have been typed back, or the page is left. */
export async function showRecoveryKey(view, key) {
  const picture = await pictureOf(key);
  if (view.signal.aborted) return;
  const id = uniqueId('enc-key');
  const last = lastDigits(key);
  const pre = h('pre', { class: 'cmdtext', tabindex: '0' }, keyRows(key).join('\n'));
  const typed = h('input', {
    id: `${id}-typed`, class: 'input mono', type: 'text', inputmode: 'numeric', autocomplete: 'off', spellcheck: 'false', 'aria-describedby': `${id}-why`,
  });
  const done = h('button', { class: 'btn default', type: 'submit' }, 'I have kept it');
  done.disabled = true;
  typed.addEventListener('input', () => {
    done.disabled = typed.value.trim() !== last;
  });
  const dialog = h('dialog', { class: 'dialog medium', 'aria-labelledby': `${id}-h` },
    h('form', { method: 'dialog' },
      h('div', { class: 'dialog-head' }, icon('key'), h('h2', { id: `${id}-h`, tabindex: '-1', autofocus: true }, 'Your recovery key')),
      h('div', { class: 'dialog-body' },
        h('div', { class: 'banner warn' }, icon('warn'), h('div', {}, h('p', {}, 'Write it down or take a picture, and keep it away from this computer. It opens the disk if the passphrase is forgotten or the TPM does not open it. It is shown only now.'))),
        picture && h('div', { class: 'qr-row' }, picture),
        pre,
        h('div', { class: 'field' },
          h('label', { for: typed.id }, 'Type its last six digits'),
          typed,
          h('span', { id: `${id}-why`, class: 'hint' }, 'The button works once they match.'))),
      h('div', { class: 'dialog-foot' }, done)));
  const drop = () => {
    pre.replaceChildren();
    picture?.remove();
  };
  dialog.addEventListener('cancel', (event) => event.preventDefault());
  dialog.querySelector('form').addEventListener('submit', (event) => {
    if (done.disabled) event.preventDefault();
    else drop();
  });
  view.signal.addEventListener('abort', () => {
    drop();
    dialog.close('');
  }, { once: true });
  await openModal(dialog);
}
