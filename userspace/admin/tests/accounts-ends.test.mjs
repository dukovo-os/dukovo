// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// An account's last day and the mark that has a new password asked for at
// the next sign-in (ADR 1115), on the account's page: what an administrator
// reads and changes of another account, that the person at their own account
// reads only when the password was last changed, and that every call is held
// to the input schema of `accounts.set` in admind's registry.

import assert from 'node:assert/strict';
import test from 'node:test';

import { shownWith } from './accounts-fixtures.mjs';
import {
  control, openAccounts, refusal, settle,
} from './accounts-view.mjs';
import { endsWords, expiresCall, markCall, todayIn } from '../pages/accounts/model.js';
import { dayProblem } from '../pages/accounts/typed-model.js';

/** The words of the row `label` of the account's list, or null where there is none. */
function rowOf(app, label) {
  const list = app.view.main.querySelector('dl');
  const at = list.children.findIndex((one) => one.tag === 'dt' && one.textContent === label);
  return at < 0 ? null : list.children[at + 1];
}

/** Types `text` in `input`. */
function type(input, text) {
  input.value = text;
  input.fire('input');
}

/** What an administrator reads of sam when it ends on `expires` and the mark is `change`. */
const sam = (expires, change = false) => ({
  reads: { '/api/1/accounts/sam': shownWith('sam', { expires, change_password: change }) },
});

// ---- the model -------------------------------------------------------------------------

test('today is the day of the zone it is asked in', () => {
  const noon = Date.UTC(2026, 10, 14, 10, 12);
  assert.equal(todayIn('UTC', noon), '2026-11-14');
  assert.equal(todayIn('Pacific/Auckland', noon), '2026-11-14');
  assert.equal(todayIn('America/Los_Angeles', Date.UTC(2026, 10, 14, 5, 0)), '2026-11-13');
  assert.equal(todayIn('Asia/Tokyo', Date.UTC(2026, 10, 14, 16, 0)), '2026-11-15');
});

test('an account ends after its last day: that day is not past, the day before it is', () => {
  const now = Date.UTC(2026, 10, 14, 10, 12);
  const at = (expires) => endsWords({ expires, change_password: false }, 'UTC', now);
  assert.deepEqual(at('2026-11-14'), { words: '2026-11-14', ended: false });
  assert.deepEqual(at('2026-11-13'), { words: '2026-11-13', ended: true });
  assert.deepEqual(at('2027-06-30'), { words: '2027-06-30', ended: false });
  assert.deepEqual(at(null), { words: 'Never', ended: false });
  // authd says nothing of it to a person who may not read it: the rows are left out.
  assert.equal(endsWords({ expires: null }, 'UTC', now), null);
  assert.equal(endsWords({ expires: null, change_password: null }, 'UTC', now), null);
});

test('the calls of a last day and of the mark', () => {
  assert.deepEqual(expiresCall({ name: 'sam', expires: '2027-06-30' }), { action: 'accounts.set', args: { name: 'sam', expires: '2027-06-30' } });
  assert.deepEqual(expiresCall({ name: 'sam', expires: '' }), { action: 'accounts.set', args: { name: 'sam', expires: 'never' } });
  assert.deepEqual(markCall({ name: 'sam', on: true }), { action: 'accounts.set', args: { name: 'sam', change_password: true } });
  assert.deepEqual(markCall({ name: 'sam', on: false }), { action: 'accounts.set', args: { name: 'sam', change_password: false } });
});

test('a last day is a real day of the calendar from the year 2000, and not past when it is for a new account', () => {
  assert.equal(dayProblem('2027-06-30'), '');
  assert.equal(dayProblem('2028-02-29'), '');
  assert.equal(dayProblem('2027-02-29'), '2027-02-29 is no day of the calendar.');
  assert.equal(dayProblem('2027-13-01'), '2027-13-01 is no day of the calendar.');
  assert.equal(dayProblem('2027-00-10'), '2027-00-10 is no day of the calendar.');
  assert.equal(dayProblem('1999-12-31'), 'Choose a day from the year 2000 on.');
  for (const wrong of ['', '2027-6-30', '30-06-2027', 'tomorrow', '2027-06-30 ']) {
    assert.equal(dayProblem(wrong), 'Write the day as 2027-06-30.', wrong);
  }
  assert.equal(dayProblem('2026-11-13', '2026-11-14'), 'That day is past: choose a day that has not come yet.');
  assert.equal(dayProblem('2026-11-14', '2026-11-14'), '');
});

// ---- the rows -------------------------------------------------------------------------

test('an administrator reads when another account ends, whether it is asked for a new password, and when the password was changed', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam('2027-06-30', true) });
  assert.ok(rowOf(app, 'Ends').textContent.startsWith('2027-06-30'));
  assert.equal(rowOf(app, 'Ends').querySelectorAll('.pill').length, 0);
  const mark = control(app.view.main, 'change-password');
  assert.equal(mark.getAttribute('role'), 'switch');
  assert.equal(mark.getAttribute('aria-checked'), 'true');
  assert.ok(mark.textContent.includes('Ask for a new password at next sign-in'));
  assert.equal(rowOf(app, 'Password last changed').textContent, 'Oct 19, 2025');
  assert.equal(rowOf(app, 'Password').textContent.startsWith('Set'), true);
});

test('an account with no end says Never, and one that is past says Ended', async (context) => {
  const never = await openAccounts(context, { rest: 'sam', unlocked: true });
  assert.ok(rowOf(never, 'Ends').textContent.startsWith('Never'));
  assert.equal(control(never.view.main, 'change-password').getAttribute('aria-checked'), 'false');
  const ended = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam('2026-11-13') });
  assert.ok(rowOf(ended, 'Ends').textContent.startsWith('Ended 2026-11-13'));
  assert.equal(rowOf(ended, 'Ends').querySelector('.pill').textContent, 'Ended');
  assert.ok(rowOf(ended, 'Ends').textContent.includes('Nothing signs in to the account.'));
  // The last day itself is not past.
  const today = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam('2026-11-14') });
  assert.equal(rowOf(today, 'Ends').querySelectorAll('.pill').length, 0);
});

test('the rows are not there when authd does not say, and a person at their own account reads only when the password was changed', async (context) => {
  const silent = await openAccounts(context, {
    rest: 'sam', unlocked: true, world: { reads: { '/api/1/accounts/sam': shownWith('sam', { expires: null, change_password: null }) } },
  });
  assert.equal(rowOf(silent, 'Ends'), null);
  assert.equal(control(silent.view.main, 'change-password'), null);
  for (const unlocked of [false, true]) {
    const own = await openAccounts(context, { route: 'account', session: { name: 'sam', admin: false }, unlocked });
    assert.equal(rowOf(own, 'Password last changed').textContent, 'Oct 19, 2025');
    assert.equal(rowOf(own, 'Ends'), null);
    assert.equal(control(own.view.main, 'change-password'), null);
    assert.equal(control(own.view.main, 'ends'), null);
  }
  const without = await openAccounts(context, {
    route: 'account', session: { name: 'sam', admin: false }, world: { reads: { '/api/1/account/show': shownWith('sam', { password_changed_ms: null }) } },
  });
  assert.equal(rowOf(without, 'Password last changed'), null);
});

test('the rows of a managed account are the same: they do not say that it is managed', async (context) => {
  const app = await openAccounts(context, {
    rest: 'kid', unlocked: true, world: { reads: { '/api/1/accounts/kid': shownWith('kid', { expires: '2027-06-30', change_password: false }) } },
  });
  assert.ok(rowOf(app, 'Ends').textContent.startsWith('2027-06-30'));
  assert.ok(control(app.view.main, 'change-password'));
});

// ---- the changes ---------------------------------------------------------------------------

test('the mark is set and cleared with the switch, in accounts.set', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true });
  control(app.view.main, 'change-password').click();
  await settle();
  assert.deepEqual(app.ran('accounts.set'), [{ name: 'sam', change_password: true }]);
  const set = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam(null, true) });
  control(set.view.main, 'change-password').click();
  await settle();
  assert.deepEqual(set.ran('accounts.set'), [{ name: 'sam', change_password: false }]);
});

test('a last day is set from a dialog that starts with the day it has, and an empty one takes it away', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam('2027-06-30') });
  control(app.view.main, 'ends').click();
  await settle();
  assert.equal(app.dialog().querySelector('h2').textContent, 'Change when sam ends');
  const input = app.dialog().querySelector('input');
  assert.equal(input.getAttribute('value'), '2027-06-30');
  type(input, '2028-01-31');
  await app.submit();
  assert.deepEqual(app.ran('accounts.set'), [{ name: 'sam', expires: '2028-01-31' }]);
  assert.equal(app.dialog(), null);

  const clear = await openAccounts(context, { rest: 'sam', unlocked: true, world: sam('2027-06-30') });
  control(clear.view.main, 'ends').click();
  await settle();
  type(clear.dialog().querySelector('input'), '');
  await clear.submit();
  assert.deepEqual(clear.ran('accounts.set'), [{ name: 'sam', expires: 'never' }]);
});

test('a last day that is no day is told under the field and nothing is asked', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true });
  control(app.view.main, 'ends').click();
  await settle();
  const input = app.dialog().querySelector('input');
  for (const [typed, words] of [['June 30', 'Write the day as 2027-06-30.'], ['2027-02-30', '2027-02-30 is no day of the calendar.']]) {
    type(input, typed);
    await app.submit();
    assert.ok(app.dialog().textContent.includes(words), typed);
    assert.equal(app.ran('accounts.set').length, 0, typed);
  }
});

test('a day that is past warns that the account ends at once, and is asked when it is said yes', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true });
  control(app.view.main, 'ends').click();
  await settle();
  const input = app.dialog().querySelector('input');
  const warning = app.dialog().querySelector('.banner');
  assert.equal(warning.hidden, true);
  type(input, '2026-11-13');
  assert.equal(warning.hidden, false);
  assert.ok(warning.textContent.includes('That day is past: the account ends at once, and what it runs stops now.'));
  type(input, '2026-11-14');
  assert.equal(warning.hidden, true, 'the last day itself is not past');
  type(input, '2026-11-13');
  await app.submit();
  assert.deepEqual(app.ran('accounts.set'), [{ name: 'sam', expires: '2026-11-13' }]);
});

test('a refusal of the change stays in the dialog with its words', async (context) => {
  const last = refusal('ACC-102', 'That would leave no administrator', 409);
  const app = await openAccounts(context, { rest: 'alice', unlocked: true, world: { answers: { 'accounts.set': last } } });
  control(app.view.main, 'ends').click();
  await settle();
  type(app.dialog().querySelector('input'), '2026-11-13');
  await app.submit();
  assert.ok(app.dialog(), 'the dialog stays with the refusal');
  assert.equal(app.problems[0][0], last);
  assert.deepEqual(app.ran('accounts.set'), [{ name: 'alice', expires: '2026-11-13' }]);
});

test('the command shown follows the day typed once the person pauses', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const app = await openAccounts(context, { rest: 'sam', unlocked: true, prefs: { commands: 'shown' } });
  control(app.view.main, 'ends').click();
  await settle();
  type(app.dialog().querySelector('input'), '2027-06-30');
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels.at(-1), ['accounts.set', { name: 'sam', expires: '2027-06-30' }]);
  type(app.dialog().querySelector('input'), 'June');
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.equal(app.panels.length, 2, 'a text that is no day shows no command');
});
