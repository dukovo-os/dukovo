// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Password policy card of the Accounts page (ADR 1116): what an
// administrator reads of the policy, locked or not, that a reader is shown
// nothing of it, the dialog that turns it on and off, and that every call is
// held to the input schema of `accounts.password-policy-set` in admind's
// registry.

import assert from 'node:assert/strict';
import test from 'node:test';

import { policyOn, policyShown } from './accounts-fixtures.mjs';
import {
  control, openAccounts, refusal, settle,
} from './accounts-view.mjs';
import { LEAST, leastProblem, policyCall, policyWords } from '../pages/accounts/model.js';

/** What the policy read answers: `policy`, or an error. */
const withPolicy = (policy) => ({ reads: { '/api/1/password-policy': policy } });

/** The card of the page. */
const cardOf = (app) => app.view.main.querySelector('#password-policy');

/** Types `text` in `input` as the browser would. */
function type(input, text) {
  input.value = text;
  input.fire('input');
}

/** Ticks or clears `box`. */
function tick(box, on) {
  box.checked = on;
  box.fire('change');
}

/** Opens the dialog of the policy as an unlocked administrator; gives the app and the dialog's controls. */
async function openDialog(context, policy = policyShown(), more = {}) {
  const app = await openAccounts(context, { unlocked: true, world: withPolicy(policy), ...more });
  control(cardOf(app), 'policy-change').click();
  await settle();
  const [on, common, name] = app.dialog().querySelectorAll('input').filter((one) => one.getAttribute('type') === 'checkbox');
  const [least] = app.dialog().querySelectorAll('input').filter((one) => one.getAttribute('type') === 'text');
  return {
    app, on, common, name, least,
  };
}

// ---- the model --------------------------------------------------------------------------

test('the policy is said in words, on or off', () => {
  assert.equal(policyWords(policyShown()), 'Off: a new password gets a warning if it is empty, short or common, and its person decides.');
  assert.equal(policyWords(policyOn()), 'On: at least 15 characters, common passwords refused, passwords that hold the account\'s name refused.');
  assert.equal(
    policyWords(policyOn({ least: 8, common: false, name: false })),
    'On: at least 8 characters, common passwords allowed, passwords that hold the account\'s name allowed.',
  );
});

test('the least length is a whole number from 8 to 64, and 15 is the usual', () => {
  assert.deepEqual(LEAST, { min: 8, max: 64, usual: 15 });
  for (const good of ['8', '15', '64', ' 20 ']) assert.equal(leastProblem(good), '', good);
  for (const bad of ['7', '65', '0', '-8', '', 'many', '12.5', '1e1']) assert.equal(leastProblem(bad), 'Write a whole number from 8 to 64.', bad);
});

test('the call turns the policy on with its three rules, or off with none', () => {
  assert.deepEqual(policyCall({ least: 12, common: false, name: true }), {
    action: 'accounts.password-policy-set', args: { on: true, least: 12, common: false, name: true },
  });
  assert.deepEqual(policyCall(null), { action: 'accounts.password-policy-set', args: { on: false } });
});

// ---- the card --------------------------------------------------------------------------------

test('an administrator reads whether the policy is on and why it is what it is, with a button to change it', async (context) => {
  const off = await openAccounts(context, { unlocked: true, world: withPolicy(policyShown()) });
  assert.equal(cardOf(off).querySelector('h3').textContent, 'Password policy');
  assert.ok(cardOf(off).textContent.includes('Off: a new password gets a warning if it is empty, short or common, and its person decides.'));
  assert.ok(cardOf(off).textContent.includes('NIST SP 800-63B-4 says that length matters most, and that a list of common passwords stops the ones that are tried first; it asks for no changes on a schedule, and the policy forces none.'));
  assert.ok(off.calls.includes('/api/1/password-policy'));
  const on = await openAccounts(context, { unlocked: true, world: withPolicy(policyOn({ least: 20 })) });
  assert.ok(cardOf(on).textContent.includes('On: at least 20 characters, common passwords refused'));
  assert.ok(control(cardOf(on), 'policy-change'));
});

test('a reader is shown no card and does not read the policy, and a read that fails leaves the card out', async (context) => {
  const reader = await openAccounts(context, { session: { name: 'sam', admin: false }, world: withPolicy(policyOn()) });
  assert.equal(cardOf(reader), null);
  assert.equal(reader.calls.includes('/api/1/password-policy'), false);
  const failed = await openAccounts(context, { unlocked: true, world: withPolicy(new Error('no policy')) });
  assert.equal(cardOf(failed), null);
  assert.equal(failed.problems.length, 0, 'the accounts are the page; the card adds to it');
});

test('a locked administrator reads the policy, and a press on Change asks to unlock before any dialog or call', async (context) => {
  const app = await openAccounts(context, { session: { kinds: [] }, world: withPolicy(policyOn()) });
  assert.ok(cardOf(app).textContent.includes('On: at least 15 characters'));
  control(cardOf(app), 'policy-change').click();
  await settle();
  assert.equal(app.dialog()?.textContent.includes('Least length') ?? false, false, 'the unlock comes first');
  assert.equal(app.ran('accounts.password-policy-set').length, 0);
});

// ---- the dialog -------------------------------------------------------------------------------

test('the dialog of a policy that is off has the switch off and no rule to choose; turning it on shows them with the usual', async (context) => {
  const { app, on, common, name, least } = await openDialog(context);
  assert.equal(on.getAttribute('role'), 'switch');
  assert.equal(on.hasAttribute('checked'), false);
  assert.equal(least.closest('.field').hidden, true);
  tick(on, true);
  assert.equal(least.closest('.field').hidden, false);
  assert.equal(least.getAttribute('value'), '15');
  assert.equal(common.hasAttribute('checked'), true);
  assert.equal(name.hasAttribute('checked'), true);
  const labels = app.dialog().querySelectorAll('label').map((one) => one.textContent);
  for (const words of ['Turn the password policy on', 'Least length', 'Refuse common passwords', 'Refuse passwords that hold the account\'s name']) {
    assert.ok(labels.includes(words), words);
  }
  assert.ok(app.dialog().textContent.includes('From 8 to 64 characters.'));
});

test('the policy is turned on with the usual rules, and the page is read again', async (context) => {
  const { app, on } = await openDialog(context);
  tick(on, true);
  const reads = app.calls.filter((path) => path === '/api/1/password-policy').length;
  await app.submit();
  assert.deepEqual(app.ran('accounts.password-policy-set'), [{ on: true, least: 15, common: true, name: true }]);
  assert.equal(app.dialog(), null);
  assert.equal(app.calls.filter((path) => path === '/api/1/password-policy').length, reads + 1);
});

test('the dialog of a policy that is on starts with its rules, which are changed and sent', async (context) => {
  const { app, on, common, name, least } = await openDialog(context, policyOn({ least: 12, common: false, name: true }));
  assert.equal(on.hasAttribute('checked'), true);
  assert.equal(least.getAttribute('value'), '12');
  assert.equal(common.hasAttribute('checked'), false);
  assert.equal(name.hasAttribute('checked'), true);
  type(least, '64');
  tick(common, true);
  tick(name, false);
  await app.submit();
  assert.deepEqual(app.ran('accounts.password-policy-set'), [{ on: true, least: 64, common: true, name: false }]);
});

test('the policy is turned off with no other field', async (context) => {
  const { app, on } = await openDialog(context, policyOn());
  tick(on, false);
  await app.submit();
  assert.deepEqual(app.ran('accounts.password-policy-set'), [{ on: false }]);
});

test('a length that is not from 8 to 64 is told under the field and nothing is asked; with the policy off it is not read', async (context) => {
  const { app, on, least } = await openDialog(context, policyOn());
  for (const bad of ['7', '65', 'long', '']) {
    type(least, bad);
    await app.submit();
    assert.ok(app.dialog().textContent.includes('Write a whole number from 8 to 64.'), bad);
    assert.equal(app.ran('accounts.password-policy-set').length, 0, bad);
  }
  type(least, '');
  tick(on, false);
  await app.submit();
  assert.deepEqual(app.ran('accounts.password-policy-set'), [{ on: false }]);
});

test('a refusal leaves the dialog open with its words, and the command shown follows the rules', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const refused = refusal('ACC-116', 'The policy is refused', 409);
  const { app, on, least } = await openDialog(context, policyShown(), {
    prefs: { commands: 'shown' }, world: { ...withPolicy(policyShown()), answers: { 'accounts.password-policy-set': refused } },
  });
  tick(on, true);
  type(least, '20');
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels.at(-1), ['accounts.password-policy-set', { on: true, least: 20, common: true, name: true }]);
  await app.submit();
  assert.ok(app.dialog(), 'the dialog stays');
  assert.equal(app.problems[0][0], refused);
});
