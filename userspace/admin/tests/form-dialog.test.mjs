// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs that ask before a change: lib/form-dialog.js and the dialogs of
// Apps and Accounts. A second press while the change runs runs nothing.

import assert from 'node:assert/strict';
import test from 'node:test';

import { openFormDialog } from '../lib/form-dialog.js';
import { openForm } from '../pages/accounts/dialog.js';
import { openQuestion } from '../pages/apps/dialog.js';
import { usePage } from './fake-dom.mjs';

const settle = () => new Promise((resolve) => setImmediate(resolve));

for (const [name, open] of [['the form dialog', openFormDialog], ['the Apps dialog', openQuestion], ['the Accounts dialog', openForm]]) {
  test(`${name} runs its change once however often it is submitted while it runs, and again after`, async (context) => {
    const { document } = usePage(context);
    const was = globalThis.MutationObserver;
    globalThis.MutationObserver = class { observe() {} disconnect() {} };
    context.after(() => { globalThis.MutationObserver = was; });
    const controller = new AbortController();
    context.after(() => controller.abort());
    const calls = [];
    const view = { signal: controller.signal, prefs: { commands: 'hidden' }, api: {} };
    open(view, {
      title: 'Do it', lead: 'It is done.', label: 'Do it', submit: () => new Promise((resolve) => calls.push(resolve)),
    });
    await settle();
    const form = document.body.querySelector('form');
    form.fire('submit');
    form.fire('submit');
    await settle();
    assert.equal(calls.length, 1);
    calls[0](false);
    await settle();
    form.fire('submit');
    await settle();
    assert.equal(calls.length, 2, 'a change that was not made may be tried again');
  });
}
