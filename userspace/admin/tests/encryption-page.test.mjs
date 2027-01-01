// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Encryption page: what it offers in each state, encrypting with its
// recovery key typed back, and that no passphrase stays in the page.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buttonOf, control, fieldOf, openSecurity, settle, type,
} from './security-view.mjs';

const KEY = '100001-200002-300003-400004-500005-600006-700007-712345';

const status = (more) => ({
  ok: true,
  result: {
    disks: ['sda3'], state: 'plain', refusal: null, progress: null, passphrases: 0, recovery_key: false, tpm: false, pin: false, tpm_problem: null, ...more,
  },
});

/** Opens the page; the dialog of a form watches its errors, which the fake page has no observer for. */
const open = (context, answers, options = {}) => {
  globalThis.MutationObserver = class {
    observe() {}
  };
  context.after(() => {
    delete globalThis.MutationObserver;
  });
  return openSecurity(context, {
    unlocked: true, module: '../pages/storage/encryption.js', world: { answers }, ...options,
  });
};

const everything = (page) => [page.view.main, ...page.document.body.querySelectorAll('dialog')]
  .flatMap((node) => [node, ...node.descendants])
  .flatMap((node) => [...node.attributes.values(), node.textContent]);

test('a plain disk offers to encrypt, and one that cannot be says why and offers nothing', async (context) => {
  const page = await open(context, { 'encryption.show': status() });
  assert.match(page.card('disk').textContent, /Not encrypted \(sda3\)/);
  assert.ok(control(page.card('disk'), 'encryption-encrypt'));
  const bios = await open(context, { 'encryption.show': status({ refusal: 'only a computer that starts with UEFI' }) });
  assert.match(bios.card('disk').textContent, /It stays so: only a computer that starts with UEFI/);
  assert.equal(control(bios.card('disk'), 'encryption-encrypt'), null);
});

test('a disk being encrypted shows the bar and what opens it, and a TPM that will not at the next start says why', async (context) => {
  const page = await open(context, {
    'encryption.show': status({
      state: 'encrypting', progress: { left: 1e9, all: 4e9, seconds_left: 120, stopped: null }, passphrases: 1, recovery_key: true, tpm: true, pin: true, tpm_problem: 'the startup files changed',
    }),
  });
  const card = page.card('disk');
  assert.match(card.textContent, /75 percent done, 1 GB left, about 2 min/);
  assert.match(card.textContent, /Opens it at each start, with a PIN/);
  assert.match(card.textContent, /The next start asks for the passphrase: the startup files changed/);
  assert.ok(control(card, 'encryption-tpm-off'));
  assert.equal(control(card, 'encryption-encrypt'), null);
});

test('a locked administrator sees nothing of the disk', async (context) => {
  const page = await open(context, {}, { unlocked: false });
  assert.match(page.card('disk').textContent, /Unlock to see how the disk is encrypted\./);
  assert.equal(page.ran('encryption.show').length, 0);
});

test('encrypting sends the passphrase once, holds the recovery key until its last digits are typed, and keeps neither', async (context) => {
  const page = await open(context, {
    'encryption.show': status(),
    'encryption.encrypt': { ok: true, result: { done: true, output: [`{"format":1,"recovery_key":"${KEY}"}`] } },
  });
  control(page.card('disk'), 'encryption-encrypt').click();
  await settle();
  let dialog = page.dialog();
  type(fieldOf(dialog, 'Passphrase'), 'a long passphrase');
  type(fieldOf(dialog, 'Passphrase, again'), 'a long passphrase');
  buttonOf(dialog, 'Encrypt').click();
  await settle();
  assert.deepEqual(page.ran('encryption.encrypt'), [{ passphrase: 'a long passphrase', tpm: false }]);
  dialog = page.dialog();
  assert.match(dialog.textContent, /500005-600006-700007-712345/);
  assert.ok(!everything(page).some((text) => text.includes('a long passphrase')));
  const kept = buttonOf(dialog, 'I have kept it');
  assert.equal(kept.disabled, true);
  type(fieldOf(dialog, 'Type its last six digits'), '712346');
  assert.equal(kept.disabled, true);
  type(fieldOf(dialog, 'Type its last six digits'), '712345');
  assert.equal(kept.disabled, false);
  kept.click();
  await settle();
  assert.equal(page.dialog(), null);
  assert.ok(!everything(page).some((text) => text.includes('712345')));
});

test('key servers are listed with when they answered, added with the thumbprint and removed after asking', async (context) => {
  const page = await open(context, {
    'encryption.show': status({
      state: 'encrypted',
      key_servers: [{ url: 'http://10.0.0.2:7500', answered_seconds_ago: 700000, silent: true }],
    }),
    'encryption.key-server-add': { ok: true, result: { done: true, output: [] } },
  });
  const card = page.card('disk');
  assert.match(card.textContent, /http:\/\/10\.0\.0\.2:7500/);
  assert.match(card.textContent, /It has not answered for a week\./);
  assert.ok(control(card, 'encryption-key-server-remove'));
  control(card, 'encryption-key-server-add').click();
  await settle();
  const dialog = page.dialog();
  type(fieldOf(dialog, 'Address'), ' http://10.0.0.3:7500 ');
  type(fieldOf(dialog, 'Thumbprint'), 'NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs');
  buttonOf(dialog, 'Add').click();
  await settle();
  assert.deepEqual(page.ran('encryption.key-server-add'), [
    { url: 'http://10.0.0.3:7500', thumbprint: 'NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs' },
  ]);
});

test('security keys are listed with how each opens the disk, and one is removed after asking', async (context) => {
  const page = await open(context, {
    'encryption.show': status({
      state: 'encrypted',
      security_keys: [{ number: 1, added: 1_764_000_000, check: 'pin' }, { number: 2, added: null, check: null }],
    }),
    'encryption.security-key-remove': { ok: true, result: { done: true, output: [] } },
  });
  const card = page.card('disk');
  assert.match(card.textContent, /Security key 1 added Nov 24, 2025, opens it with its PIN/);
  assert.match(card.textContent, /Security key 2 added by Linux, not used, as it asks for no PIN Remove it and add it again\./);
  assert.match(card.textContent, /elevate encrypt security-key add/);
  control(card, 'encryption-security-key-remove').click();
  await settle();
  assert.match(page.dialog().textContent, /The passphrase and the recovery key still do\./);
  buttonOf(page.dialog(), 'Keep it').click();
  await settle();
  assert.deepEqual(page.ran('encryption.security-key-remove'), []);
  control(card, 'encryption-security-key-remove').click();
  await settle();
  buttonOf(page.dialog(), 'Remove it').click();
  await settle();
  assert.deepEqual(page.ran('encryption.security-key-remove'), [{ number: 1 }]);
});

test('secrets that the TPM cannot seal say why, and ones it has not opened offer no button', async (context) => {
  const secrets = (more) => ({ ok: true, result: { sealed: false, locked: false, why_not: null, files: [], ...more } });
  const page = await open(context, { 'encryption.show': status(), 'encryption.secrets': secrets() });
  assert.ok(control(page.card('secrets'), 'encryption-secrets-on'));
  const without = await open(context, { 'encryption.show': status(), 'encryption.secrets': secrets({ why_not: 'no TPM' }) });
  assert.match(without.card('secrets').textContent, /does not seal them: no TPM/);
  assert.equal(control(without.card('secrets'), 'encryption-secrets-on'), null);
  const locked = await open(context, { 'encryption.show': status(), 'encryption.secrets': secrets({ sealed: true, locked: true }) });
  assert.match(locked.card('secrets').textContent, /has not opened them/);
  assert.equal(control(locked.card('secrets'), 'encryption-secrets-off'), null);
});
