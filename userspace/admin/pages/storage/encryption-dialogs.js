// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs of the Encryption page. A passphrase or a PIN goes only into
// the body of its action's own call (lib/secret-field.js), so none of these
// has a Show command panel. Read when the first is opened. `reader` is the
// card's read, `{read()}`.

import { h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { makeSecretField } from '../../lib/secret-field.js';
import { ask } from '../../shell/dialogs.js';
import { showRecoveryKey } from './encryption-key.js';
import { pinProblem, recoveryKeyOf } from './encryption-model.js';

const LOST_KEY = 'The answer held no recovery key. Make a new recovery key on this page.';

/** Shows the key that `answer` holds, or says that it held none. */
async function keep(view, answer) {
  const key = recoveryKeyOf(answer);
  if (key === null) {
    view.notice(LOST_KEY, { kind: 'warn' });
    return;
  }
  await showRecoveryKey(view, key);
}

/** Encrypt this computer: the passphrase twice, whether the TPM opens it, then the recovery key. */
export async function openEncrypt(view, reader) {
  const passphrase = makeSecretField({
    label: 'Passphrase', confirm: true, signal: view.signal, hint: 'It is asked at each start, unless the TPM opens the disk. Several words are better than one.',
  });
  const tpm = h('input', { type: 'checkbox', id: 'enc-tpm' });
  let answer = null;
  const done = await openFormDialog(view, {
    title: 'Encrypt this computer',
    icon: 'lock',
    lead: [
      'Nobody can read the disk without the passphrase, not even in another computer. The disk is encrypted after a restart, while you use the computer. Have a backup: a disk that is about to break may break.',
    ],
    fields: [
      passphrase.element,
      h('div', { class: 'field' },
        h('label', { class: 'check', for: 'enc-tpm' }, tpm, h('span', {}, 'Open it with this computer\'s TPM, without asking at each start, as long as nobody changes what starts it'))),
    ],
    label: 'Encrypt',
    async submit(button, slot) {
      const typed = passphrase.take();
      if (typed === null) return false;
      const result = await view.api.run('encryption.encrypt', { passphrase: typed, tpm: tpm.checked }, {
        button, where: { slot }, words: { unlock: 'encrypt this computer', busy: 'Preparing…', done: '' },
      });
      if (!result.ok) return false;
      answer = result.result;
      return true;
    },
  });
  if (!done) return;
  await keep(view, answer);
  answer = null;
  reader.read();
}

/** Turn the TPM on, with a PIN or without. */
export async function openTpm(view, reader) {
  const pin = makeSecretField({
    label: 'PIN', confirm: true, optional: true, signal: view.signal, hint: 'At least 6 characters, typed at each start. Leave both empty for none.',
  });
  await openFormDialog(view, {
    title: 'Turn the TPM on',
    icon: 'lock',
    lead: ['The TPM then opens the disk at each start, as long as nobody changes what starts this computer. Without a PIN, somebody with tools at the TPM\'s wires may read the key as it passes.'],
    fields: [pin.element],
    label: 'Turn on',
    async submit(button, slot) {
      const typed = pin.take();
      if (typed === null) return false;
      const problem = pinProblem(typed);
      if (problem) {
        pin.fail({ id: null, title: problem, detail: '', fix: '', retryAfter: null });
        return false;
      }
      const result = await view.api.run('encryption.tpm-on', typed === '' ? {} : { pin: typed }, {
        button, where: { slot }, words: { unlock: 'turn the TPM on', busy: 'Sealing…', done: 'The TPM opens the disk from the next start on.' },
      });
      if (result.ok) reader.read();
      return result.ok;
    },
  });
}

/** Turn the TPM off, after asking. */
export async function turnTpmOff(view, reader, { button, errors }) {
  const choice = await ask({
    title: 'Turn the TPM off?',
    words: 'Each start then asks for the passphrase or the recovery key, at the screen or a serial console.',
    iconName: 'warn',
    choices: [{ label: 'Keep it on', value: 'keep', kind: 'default', safe: true }, { label: 'Turn it off', value: 'off', kind: 'danger' }],
  });
  if (choice !== 'off') return;
  const result = await view.api.run('encryption.tpm-off', {}, {
    button, where: { slot: errors }, words: { unlock: 'turn the TPM off', done: 'The start asks for the passphrase from now on.' },
  });
  if (result.ok) reader.read();
}

/** Change the passphrase. */
export async function openPassphrase(view, reader) {
  const old = makeSecretField({ label: 'Passphrase that opens the disk now', kind: 'current', signal: view.signal });
  const fresh = makeSecretField({ label: 'New passphrase', confirm: true, signal: view.signal });
  await openFormDialog(view, {
    title: 'Change the passphrase',
    icon: 'key',
    lead: ['The new passphrase opens every disk of the system before the old one stops. The recovery key stays.'],
    fields: [old.element, fresh.element],
    label: 'Change',
    async submit(button, slot) {
      const oldTyped = old.take();
      if (oldTyped === null) return false;
      const newTyped = fresh.take();
      if (newTyped === null) return false;
      const result = await view.api.run('encryption.passphrase', { old: oldTyped, new: newTyped }, {
        button, where: { slot }, words: { unlock: 'change the disk\'s passphrase', busy: 'Changing…', done: 'The disk has the new passphrase.' },
      });
      if (result.ok) reader.read();
      return result.ok;
    },
  });
}

/** A new recovery key in place of the old, after asking. */
export async function newRecoveryKey(view, reader, { button, errors }) {
  const choice = await ask({
    title: 'Make a new recovery key?',
    words: 'The old one stops opening the disk. The new one is shown once.',
    iconName: 'warn',
    choices: [{ label: 'Keep the old one', value: 'keep', kind: 'default', safe: true }, { label: 'Make a new one', value: 'new' }],
  });
  if (choice !== 'new') return;
  const result = await view.api.run('encryption.recovery-key', {}, {
    button, where: { slot: errors }, words: { unlock: 'make a new recovery key', busy: 'Making…', done: '' },
  });
  if (!result.ok) return;
  await keep(view, result.result);
  reader.read();
}

/** Do not encrypt after all, before the restart. */
export async function cancelEncryption(view, reader, { button, errors }) {
  const choice = await ask({
    title: 'Keep the disk unencrypted?',
    words: 'The disk stays as it was. The recovery key that was shown is of no use then.',
    iconName: 'warn',
    choices: [{ label: 'Encrypt it', value: 'keep', kind: 'default', safe: true }, { label: 'Take it back', value: 'cancel' }],
  });
  if (choice !== 'cancel') return;
  const result = await view.api.run('encryption.cancel', {}, {
    button, where: { slot: errors }, words: { unlock: 'take the encryption back', done: 'The disk stays unencrypted.' },
  });
  if (result.ok) reader.read();
}

/** Add a key server, with the thumbprint its own computer shows. */
export async function openKeyServer(view, reader) {
  const url = h('input', { type: 'text', id: 'enc-key-server', autocomplete: 'off', spellcheck: 'false', placeholder: 'http://host:7500' });
  const thumbprint = h('input', { type: 'text', id: 'enc-thumbprint', autocomplete: 'off', spellcheck: 'false' });
  const field = (id, label, input, hint) => h('div', { class: 'field' }, h('label', { for: id }, label), input, h('p', { class: 'muted' }, hint));
  await openFormDialog(view, {
    title: 'Add a key server',
    icon: 'key',
    lead: ['The disk then opens at the start without a passphrase while the server answers. The passphrase and the recovery key still open it.'],
    fields: [
      field('enc-key-server', 'Address', url, 'Another computer on the wired network that has its key server on.'),
      field('enc-thumbprint', 'Thumbprint', thumbprint, 'Copy it from `key-server status` on that computer. The server is added only if its key has this thumbprint.'),
    ],
    label: 'Add',
    async submit(button, slot) {
      const result = await view.api.run('encryption.key-server-add', { url: url.value.trim(), thumbprint: thumbprint.value.trim() }, {
        button, where: { slot }, words: { unlock: 'add a key server', busy: 'Asking the server…', done: 'The key server was added.' },
      });
      if (result.ok) reader.read();
      return result.ok;
    },
  });
}

/** Remove a key server, after asking. */
export async function removeKeyServer(view, reader, url, { button, errors }) {
  const choice = await ask({
    title: 'Remove this key server?',
    words: `${url} no longer opens the disk.`,
    iconName: 'warn',
    choices: [{ label: 'Keep it', value: 'keep', kind: 'default', safe: true }, { label: 'Remove it', value: 'remove', kind: 'danger' }],
  });
  if (choice !== 'remove') return;
  const result = await view.api.run('encryption.key-server-remove', { url }, {
    button, where: { slot: errors }, words: { unlock: 'remove a key server', done: 'The key server was removed.' },
  });
  if (result.ok) reader.read();
}

/** Takes the security key `key` off the disk, after asking. */
export async function removeSecurityKey(view, reader, key, { button, errors }) {
  const choice = await ask({
    title: 'Remove this security key?',
    words: `${key.name} (${key.words}) no longer opens the disk. The passphrase and the recovery key still do.`,
    iconName: 'warn',
    choices: [{ label: 'Keep it', value: 'keep', kind: 'default', safe: true }, { label: 'Remove it', value: 'remove', kind: 'danger' }],
  });
  if (choice !== 'remove') return;
  const result = await view.api.run('encryption.security-key-remove', { number: key.number }, {
    button, where: { slot: errors }, words: { unlock: 'remove a security key', done: 'The security key was removed.' },
  });
  if (result.ok) reader.read();
}

/** Have the TPM seal the secrets, or stop, after asking. */
export async function sealSecrets(view, reader, on, { button, errors }) {
  const choice = await ask({
    title: on ? 'Seal the secrets?' : 'Keep the secrets without the TPM?',
    words: on
      ? 'A disk taken out or thrown away then does not hold the secrets of services and the keys of backups. If the TPM is cleared or changed, or the disk moves to another computer, they are lost and have to be set again. Backup recovery keys still open the backups. Plain copies from before stay on the disk, in its snapshots and its free space: change afterwards the secrets that matter most. Somebody who starts another system on this computer can still open them. If you may go back to an older version of the system, its services cannot read them.'
      : 'They are then plain files that only root reads.',
    iconName: 'warn',
    choices: [{ label: 'Cancel', value: 'keep', kind: 'default', safe: true }, { label: on ? 'Seal them' : 'Stop sealing', value: 'go', kind: 'danger' }],
  });
  if (choice !== 'go') return;
  const words = on
    ? { unlock: 'seal the secrets', done: 'The TPM seals the secrets. Restart the services that have secrets.' }
    : { unlock: 'stop sealing the secrets', done: 'The secrets are no longer sealed. Restart the services that have secrets.' };
  const result = await view.api.run(`encryption.secrets-${on ? 'on' : 'off'}`, {}, { button, where: { slot: errors }, words });
  if (result.ok) reader.read();
}
