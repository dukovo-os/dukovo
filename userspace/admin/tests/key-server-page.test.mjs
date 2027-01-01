// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Key server page: the addresses and keys it shows, that turning it off
// asks first, and that a locked administrator sees nothing.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buttonOf, control, openSecurity, settle,
} from './security-view.mjs';

const status = (more) => ({
  ok: true,
  result: {
    on: true,
    running: true,
    port: 7500,
    complete: true,
    addresses: ['http://10.0.0.5:7500', 'http://[fd00::5]:7500'],
    keys: [
      { thumbprint: 'newkey', in_use: true, since: '2027-01-01T10:00:00Z', last_used: null, asked_today: 0 },
      { thumbprint: 'oldkey', in_use: false, since: '2026-01-01T10:00:00Z', last_used: '2026-12-01T10:00:00Z', asked_today: 2 },
    ],
    ...more,
  },
});

const open = (context, answers, options = {}) => openSecurity(context, {
  unlocked: true, module: '../pages/networking/key-server.js', world: { answers }, ...options,
});

test('the addresses and the keys are shown, and only an old key can be removed', async (context) => {
  const page = await open(context, { 'key-server.show': status() });
  const card = page.card('keys');
  assert.match(card.textContent, /http:\/\/\[fd00::5\]:7500/);
  assert.match(card.textContent, /Compare this with what the other computer shows\./);
  assert.match(card.textContent, /last used never, 0 today/);
  assert.equal(card.querySelectorAll('[data-action="key-server-forget"]').length, 1);
  assert.ok(control(card, 'key-server-off'));
});

test('turning it off asks first, and keeping it on runs nothing', async (context) => {
  const page = await open(context, { 'key-server.show': status() });
  control(page.card('keys'), 'key-server-off').click();
  await settle();
  buttonOf(page.dialog(), 'Cancel').click();
  await settle();
  assert.equal(page.ran('key-server.off').length, 0);
});

test('a locked administrator sees nothing of the server', async (context) => {
  const page = await open(context, {}, { unlocked: false });
  assert.match(page.card('keys').textContent, /Unlock to see the key server\./);
  assert.equal(page.ran('key-server.show').length, 0);
});
