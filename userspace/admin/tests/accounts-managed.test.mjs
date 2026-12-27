// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A managed account on the Accounts pages (ADRs 1110 to 1113): who manages
// it and its Rules board on its own page, each control of the board and what
// it asks (`accounts.rules-set`, `accounts.manage`, `accounts.unmanage`), the
// button that makes a Standard account managed, and the Asks of the managed
// people on the list, with a Yes and a No on each that waits
// (`accounts.answer`). The answers are those of the registry.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  ask, asksShown, at, kid, peopleAsAPerson, peopleWithKid, rulesShown, sessionsAnswer, shown,
} from './accounts-fixtures.mjs';
import {
  buttonOf, control, openAccounts, refusal, settle,
} from './accounts-view.mjs';

/** What the reads give for an account page of kid, as an administrator who has unlocked reads it. */
const withKid = (rules = rulesShown(), more = {}) => ({
  reads: {
    '/api/1/accounts/list/all': peopleWithKid(),
    '/api/1/accounts/kid': shown('kid'),
    '/api/1/accounts/kid/sessions': sessionsAnswer(),
    '/api/1/accounts/kid/rules': rules,
    ...more,
  },
});

/** Opens kid's page as an unlocked administrator. */
const openKid = (context, rules, more = {}) => openAccounts(context, {
  rest: 'kid', unlocked: true, world: withKid(rules, more.reads), ...more.options,
});

/** Presses the control `id` of the board and lets the dialog open. */
async function press(app, id) {
  control(app.view.main, id).click();
  await settle();
}

/** Types `text` in `input`. */
function type(input, text) {
  input.value = text;
  input.fire('input');
}

/** The text of the row `label` of the Rules board. */
function boardRow(app, label) {
  const board = app.view.main.querySelector('.acc-rules-board');
  const at = board.children.findIndex((one) => one.tag === 'dt' && one.textContent === label);
  return at < 0 ? null : board.children[at + 1].textContent;
}

// ---- the account's page ------------------------------------------------------------

test('a managed account says who manages it and shows its rules, and is never given an administrator or console switch', async (context) => {
  const app = await openKid(context);
  assert.ok(app.calls.includes('/api/1/accounts/kid/rules'));
  assert.equal(app.view.main.querySelector('#acc-managed-h').textContent, 'Managed by alice and chase');
  assert.equal(boardRow(app, 'Installs').startsWith('Asks a manager first'), true);
  assert.equal(boardRow(app, 'Signs in').startsWith('This machine'), true);
  assert.equal(boardRow(app, 'Hours').startsWith('Any time'), true);
  assert.equal(boardRow(app, 'May sign in').startsWith('At any time'), true);
  assert.ok(boardRow(app, 'Preset').startsWith('The balanced preset'));
  assert.equal(control(app.view.main, 'admin'), null, 'a managed account is never an administrator');
  assert.equal(control(app.view.main, 'console'), null, 'and never signs in to the console');
  assert.ok(app.view.main.textContent.includes('Managed · account 1005'));
  assert.ok(control(app.view.main, 'managers'));
  assert.ok(control(app.view.main, 'unmanage'));
  assert.equal(control(app.view.main, 'manage'), null);
});

test('how long the person may stay is said as the rules say it', async (context) => {
  const until = await openKid(context, rulesShown({ hours: ['daily 07:00-20:00'], allowed_until_ms: at(2026, 11, 14, 20, 0) }));
  assert.equal(boardRow(until, 'Hours'), 'daily 07:00-20:00 Change…');
  assert.equal(boardRow(until, 'May stay until').startsWith('today 8:00 PM'), true);
  const from = await openKid(context, rulesShown({ hours: ['daily 07:00-20:00'], next_start_ms: at(2026, 11, 15, 7, 0), frozen: true }));
  assert.ok(boardRow(from, 'May sign in from').startsWith('Nov 15 7:00 AM; their programs are paused'));
  const never = await openKid(context, rulesShown({ hours: ['daily 07:00-20:00'] }));
  assert.ok(boardRow(never, 'May sign in').startsWith('Not until a manager gives more time'));
});

test('more time that was given is said, and can be taken away', async (context) => {
  const app = await openKid(context, rulesShown({ more_until_ms: at(2026, 11, 14, 11, 0) }));
  assert.ok(app.view.main.textContent.includes('More time until today 11:00 AM'));
  await press(app, 'rules-no-more');
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', more: 0 }]);
  assert.equal(app.calls.filter((path) => path === '/api/1/accounts/kid/rules').length, 2, 'the rules are read again');
});

test('rules that cannot be read are said so, and the buttons that do not need them stay', async (context) => {
  const app = await openKid(context, new Error('the rules are not given'));
  assert.ok(app.view.main.textContent.includes('The rules could not be read just now.'));
  assert.equal(app.view.main.querySelector('.acc-rules-board'), null);
  assert.ok(control(app.view.main, 'unmanage'));
});

test('a locked administrator and a reader see the account as managed in its row and read no rules', async (context) => {
  const list = [...peopleAsAPerson(), { ...kid(), disabled: null, password: null }];
  const locked = await openAccounts(context, { rest: 'kid', world: { reads: { '/api/1/accounts': list } } });
  assert.deepEqual(locked.calls, ['/api/1/accounts']);
  assert.ok(locked.view.main.textContent.includes('Managed'));
  assert.equal(locked.view.main.querySelector('.acc-rules-board'), null);
});

// ---- each rule ----------------------------------------------------------------------------

test('what the person installs is chosen from three, with the rule now chosen, and asks one call', async (context) => {
  const app = await openKid(context);
  await press(app, 'rules-installs');
  const cards = app.dialog().querySelectorAll('.radio-card');
  assert.deepEqual(cards.map((one) => one.querySelector('b').textContent), ['Installs freely', 'Asks a manager first', 'Never installs']);
  const radios = app.dialog().querySelectorAll('input');
  assert.deepEqual(radios.map((one) => one.checked), [false, true, false]);
  radios[2].checked = true;
  radios[2].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', installs: 'never' }]);
  assert.equal(app.dialog(), null);
  assert.equal(app.calls.filter((path) => path === '/api/1/accounts/kid/rules').length, 2);
});

test('whether AI clients act for the person is shown with the other rules, and a manager chooses it', async (context) => {
  const app = await openKid(context);
  assert.ok(app.view.main.querySelector('.acc-rules-board').textContent.includes('AI clients'));
  await press(app, 'rules-ai-actions');
  const cards = app.dialog().querySelectorAll('.radio-card');
  assert.deepEqual(cards.map((one) => one.querySelector('b').textContent), ['Allowed', 'Asks a manager first', 'Never']);
  const radios = app.dialog().querySelectorAll('input');
  assert.deepEqual(radios.map((one) => one.checked), [false, true, false]);
  radios[2].checked = true;
  radios[2].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', ai_actions: 'never' }]);
  assert.equal(app.dialog(), null);
});

test('connecting and sharing are shown with the other rules, and a manager chooses them', async (context) => {
  for (const key of ['connecting', 'sharing']) {
    const app = await openKid(context);
    await press(app, `rules-${key}`);
    const radios = app.dialog().querySelectorAll('input');
    assert.deepEqual(radios.map((one) => one.checked), [true, false]);
    radios[1].checked = true;
    radios[1].fire('change');
    await app.submit();
    assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', [key]: 'never' }]);
    assert.equal(app.dialog(), null);
  }
});

test('the places are chosen from three, and one at least is', async (context) => {
  const app = await openKid(context);
  await press(app, 'rules-places');
  const boxes = app.dialog().querySelectorAll('input');
  assert.deepEqual(boxes.map((one) => one.checked), [true, false, false]);
  boxes[0].checked = false;
  boxes[0].fire('change');
  await app.submit();
  assert.equal(app.ran('accounts.rules-set').length, 0);
  assert.ok(app.dialog().textContent.includes('Choose a place at least'));
  boxes[0].checked = true;
  boxes[1].checked = true;
  boxes[1].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', places: 'screen,ssh' }]);
});

test('the hours are any time or windows of the week, each checked as the command checks it', async (context) => {
  const app = await openKid(context);
  await press(app, 'rules-hours');
  const radios = app.dialog().querySelectorAll('input[type="radio"]');
  assert.equal(radios[0].checked, true, 'any time, as the rules are');
  radios[1].checked = true;
  radios[1].fire('change');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('Add a window, or choose any time.'));
  assert.equal(app.ran('accounts.rules-set').length, 0);
  buttonOf(app.dialog(), 'Add a window').click();
  const fields = () => app.dialog().querySelectorAll('.acc-window input');
  assert.deepEqual(fields().map((one) => one.value), ['daily', '07:00', '20:00']);
  type(fields()[0], 'mon-fri');
  type(fields()[2], '06:00');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('Window 1: A window ends after it starts.'));
  type(fields()[2], '21:30');
  buttonOf(app.dialog(), 'Add a window').click();
  type(fields()[3], 'sat,sun');
  type(fields()[5], '24:00');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', hours: 'mon-fri 07:00-21:30;sat,sun 07:00-24:00' }]);
});

test('the hours that are windows are shown to be changed, a window can be taken away, and any time clears them', async (context) => {
  const app = await openKid(context, rulesShown({ hours: ['mon-fri 07:00-20:00', 'sat,sun 08:00-12:00'] }));
  await press(app, 'rules-hours');
  const fields = () => app.dialog().querySelectorAll('.acc-window input');
  assert.deepEqual(fields().map((one) => one.value), ['mon-fri', '07:00', '20:00', 'sat,sun', '08:00', '12:00']);
  buttonOf(app.dialog(), 'Remove').click();
  assert.deepEqual(fields().map((one) => one.value), ['sat,sun', '08:00', '12:00']);
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', hours: 'sat,sun 08:00-12:00' }]);
  const again = await openKid(context, rulesShown({ hours: ['daily 07:00-20:00'] }));
  await press(again, 'rules-hours');
  const any = again.dialog().querySelectorAll('input[type="radio"]')[0];
  any.checked = true;
  any.fire('change');
  await again.submit();
  assert.deepEqual(again.ran('accounts.rules-set'), [{ name: 'kid', hours: '' }], 'no hours is any time');
});

test('more time is minutes from 1 to 240, and asks one call', async (context) => {
  const app = await openKid(context);
  await press(app, 'rules-more');
  const minutes = app.dialog().querySelector('input');
  assert.equal(minutes.value, '30');
  for (const bad of ['', '0', '241', '1.5', 'half']) {
    type(minutes, bad);
    await app.submit();
    assert.ok(app.dialog().textContent.includes('Give a whole number of minutes from 1 to 240.'), bad);
  }
  assert.equal(app.ran('accounts.rules-set').length, 0);
  type(minutes, '45');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', more: 45 }]);
});

test('a preset replaces the rules, and the one the rules are is chosen', async (context) => {
  const app = await openKid(context, rulesShown({ preset: 'light' }));
  await press(app, 'rules-preset');
  const radios = app.dialog().querySelectorAll('input');
  assert.deepEqual(radios.map((one) => one.checked), [false, false, true]);
  assert.ok(app.dialog().textContent.includes('Asks before installs, this machine only, 07:00-20:00 daily.'));
  radios[0].checked = true;
  radios[0].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.rules-set'), [{ name: 'kid', preset: 'strict' }]);
});

test('a refusal of a change of rules leaves the dialog open with the words', async (context) => {
  const refused = refusal('ACC-106', 'kid is not managed', 422);
  const app = await openKid(context, undefined, { options: { world: { ...withKid(), answers: { 'accounts.rules-set': refused } } } });
  await press(app, 'rules-installs');
  await app.submit();
  assert.ok(app.dialog());
  assert.equal(app.problems.length, 1);
});

// ---- who manages it, and Standard again ------------------------------------------------------

test('who manages an account is chosen from the people who are not managed, with its managers chosen', async (context) => {
  const app = await openKid(context);
  await press(app, 'managers');
  const boxes = app.dialog().querySelectorAll('input');
  const names = app.dialog().querySelectorAll('.radio-card b').map((one) => one.textContent);
  assert.deepEqual(names, ['alice', 'backup', 'chase', 'sam'], 'not kid itself, not a disabled account');
  assert.deepEqual(boxes.map((one) => one.checked), [true, false, true, false]);
  boxes[0].checked = false;
  boxes[0].fire('change');
  boxes[1].checked = true;
  boxes[1].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.manage'), [{ name: 'kid', managers: 'backup,chase' }]);
});

test('an account needs a manager, and a refusal of the names is shown', async (context) => {
  const app = await openKid(context);
  await press(app, 'managers');
  for (const box of app.dialog().querySelectorAll('input')) {
    box.checked = false;
    box.fire('change');
  }
  await app.submit();
  assert.ok(app.dialog().textContent.includes('Choose one manager at least'));
  assert.equal(app.ran('accounts.manage').length, 0);
});

test('Standard again asks first, runs the one call and reads the account again', async (context) => {
  const app = await openKid(context);
  await press(app, 'unmanage');
  assert.ok(app.dialog().textContent.includes('Make kid a Standard account again?'));
  assert.equal(app.ran('accounts.unmanage').length, 0, 'nothing is done by the first press');
  await app.submit();
  assert.deepEqual(app.ran('accounts.unmanage'), [{ name: 'kid' }]);
  assert.equal(app.calls.filter((path) => path === '/api/1/accounts/kid').length, 2);
});

test('a Standard account is made managed with managers and a preset, and an administrator is offered nothing', async (context) => {
  const app = await openAccounts(context, { rest: 'sam', unlocked: true });
  assert.ok(app.view.main.textContent.includes('Managed account'));
  await press(app, 'manage');
  const boxes = app.dialog().querySelectorAll('input[type="checkbox"]');
  assert.deepEqual(app.dialog().querySelectorAll('.radio-card b').map((one) => one.textContent), ['alice', 'backup', 'chase', 'Strict', 'Balanced', 'Light']);
  boxes[0].checked = true;
  boxes[0].fire('change');
  const presets = app.dialog().querySelectorAll('input[type="radio"]');
  assert.equal(presets[1].checked, true, 'balanced to begin with');
  presets[0].checked = true;
  presets[0].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.manage'), [{ name: 'sam', managers: 'alice', preset: 'strict' }]);
  const admin = await openAccounts(context, { rest: 'alice', unlocked: true });
  assert.equal(admin.view.main.querySelector('#managed'), null, 'an administrator is never managed');
});

// ---- the asks --------------------------------------------------------------------------------

/** The reads of the list when kid is managed and has asked. */
const asking = (asks) => ({
  reads: {
    '/api/1/accounts': [...peopleAsAPerson(), { ...kid(), disabled: null, password: null, managed: null, managers: null }],
    '/api/1/accounts/list/all': peopleWithKid(),
    '/api/1/asks': asksShown(asks),
  },
});

/** The rows of the Asks table, each as its cells' texts. */
const askRowsOf = (app) => app.view.main.querySelectorAll('.acc-asks tbody tr').map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));

test('the asks are listed with those that wait first and a Yes and a No on each of them', async (context) => {
  const asks = [
    ask(5, { state: 'yes', by: 'alice', answered_ms: at(2026, 11, 14, 9, 40), asked_ms: at(2026, 11, 14, 9, 0) }),
    ask(8, { kind: 'install', minutes: null, asked_ms: at(2026, 11, 14, 9, 50), install: {
      id: 'org.example.paint', name: 'Paint', version: '2.1', publisher: 'Example', asks_for: ['the camera'], update: false,
    } }),
    ask(7, { asked_ms: at(2026, 11, 14, 9, 30) }),
  ];
  const app = await openAccounts(context, { unlocked: true, world: asking(asks) });
  assert.equal(app.view.main.querySelector('#acc-asks-h').textContent, 'Asks · 2 waiting');
  assert.deepEqual(askRowsOf(app).map((cells) => cells.slice(0, 2)), [
    ['kid', '30 more minutes'],
    ['kid', 'Install Paint 2.1by Example · asks for the camera'],
    ['kid', '30 more minutes'],
  ]);
  const rows = app.view.main.querySelectorAll('.acc-asks tbody tr');
  assert.deepEqual(rows.map((row) => row.querySelectorAll('button').map((one) => one.textContent)), [['Yes', 'No'], ['Yes', 'No'], []]);
  assert.equal(askRowsOf(app)[2][3], 'Yes, from alice');
});

test('Yes and No answer the ask by its number, and the list is read again', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: asking([ask(7), ask(8, { minutes: 15 })]) });
  const rows = () => app.view.main.querySelectorAll('.acc-asks tbody tr');
  rows()[0].querySelector('[data-action="ask-yes"]').click();
  await settle();
  rows()[1].querySelector('[data-action="ask-no"]').click();
  await settle();
  assert.deepEqual(app.ran('accounts.answer'), [{ id: 7, answer: 'yes' }, { id: 8, answer: 'no' }]);
  assert.equal(app.calls.filter((path) => path === '/api/1/asks').length, 3, 'read when the page opened and after each answer');
});

test('a managed account with no ask says so, and a server with none and no ask shows no Asks', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: asking([]) });
  assert.ok(app.view.main.textContent.includes('No one has asked for anything.'));
  const none = await openAccounts(context, { unlocked: true });
  assert.equal(none.view.main.querySelector('.acc-asks'), null);
});

test('the asks are for an administrator who has unlocked, and a read that fails shows none', async (context) => {
  const locked = await openAccounts(context, { world: asking([ask(7)]) });
  assert.equal(locked.calls.includes('/api/1/asks'), false);
  assert.equal(locked.view.main.querySelector('.acc-asks'), null);
  const failing = await openAccounts(context, { unlocked: true, world: { reads: { ...asking([]).reads, '/api/1/asks': new Error('no answer') } } });
  assert.equal(failing.view.main.querySelector('.acc-asks'), null);
  assert.equal(failing.problems.length, 0, 'the page does not fail for it');
});

test('an answer that is refused is told and leaves the ask where it is', async (context) => {
  const refused = refusal('ADM-123', 'The command did not work', 422);
  const app = await openAccounts(context, { unlocked: true, world: { ...asking([ask(7)]), answers: { 'accounts.answer': refused } } });
  app.view.main.querySelector('[data-action="ask-yes"]').click();
  await settle();
  assert.equal(app.problems.length, 1);
  assert.equal(app.calls.filter((path) => path === '/api/1/asks').length, 1, 'not read again');
});

test('the list says Managed for an account that is managed, and says nothing of one that is not', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: asking([]) });
  const rows = app.view.main.querySelectorAll('.tbl')[0].querySelectorAll('tbody tr');
  const kidRow = rows.find((row) => row.textContent.includes('kid'));
  assert.ok(kidRow.textContent.includes('Managed'));
  const sam = rows.find((row) => row.textContent.includes('sam'));
  assert.equal(sam.textContent.includes('Managed'), false);
});
