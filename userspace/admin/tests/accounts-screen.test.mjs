// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Guest and the Sign-in screen of the Accounts page (ADRs 1120 to 1127):
// what an administrator reads of them, the switch that turns the guest on and
// off, the question that comes before a guest session that runs is ended, the
// dialog of the settings, and that every call is held to the input schema of
// its action in admind's registry.

import assert from 'node:assert/strict';
import test from 'node:test';

import { account, people, screenLine, screenShown } from './accounts-fixtures.mjs';
import {
  buttonOf, control, openAccounts, settle,
} from './accounts-view.mjs';
import {
  guestCall, guestOf, lockProblem, lockWords, screenCall, screenRows,
} from '../pages/accounts/screen-model.js';

/** The accounts with the guest on, as an administrator's list says. */
const withGuest = () => [...people(), account('guest', { uid: 60_000, full_name: 'Guest', groups: ['guest'] })];

/** A world where the guest is on, and its session runs when `running` is a number. */
const guestWorld = (running = null) => ({
  reads: {
    '/api/1/accounts/list/all': withGuest(),
    '/api/1/accounts': withGuest(),
    '/api/1/screen/sessions': running === null ? [] : [screenLine(running, 'guest')],
  },
});

const guestSwitch = (app) => control(app.view.main.querySelector('#guest'), 'guest');

// ---- the model --------------------------------------------------------------------------

test('the guest is on when its account is there, and a guest session is told by its line of the list', () => {
  assert.deepEqual(guestOf(people(), []), { on: false, running: false });
  assert.deepEqual(guestOf(withGuest(), []), { on: true, running: false });
  assert.deepEqual(guestOf(withGuest(), [screenLine(7, 'ann'), screenLine(9, 'guest')]), { on: true, running: 9 });
  assert.deepEqual(guestOf(withGuest(), null), { on: true, running: null });
});

test('the calls turn the guest on, off, and off with its session ended', () => {
  assert.deepEqual(guestCall(true), { action: 'accounts.guest-set', args: { on: true } });
  assert.deepEqual(guestCall(false), { action: 'accounts.guest-set', args: { on: false } });
  assert.deepEqual(guestCall(false, { now: true }), { action: 'accounts.guest-set', args: { on: false, now: true } });
});

test('the idle time is said in minutes, or in seconds when it is not whole minutes, and none leaves it to each person', () => {
  assert.equal(lockWords(600), 'A session locks after at most 10 minutes without input.');
  assert.equal(lockWords(60), 'A session locks after at most 1 minute without input.');
  assert.equal(lockWords(90), 'A session locks after at most 90 seconds without input.');
  for (const none of [0, null, undefined, -5]) assert.equal(lockWords(none), 'Each person chooses when their session locks.');
});

test('the minutes typed are whole, from 1 to 1440, or empty', () => {
  for (const good of ['', ' ', '1', '10', '1440', ' 30 ']) assert.equal(lockProblem(good), '', good);
  for (const bad of ['0', '1441', '-1', '1.5', 'ten', '1e2', '+5']) {
    assert.equal(lockProblem(bad), 'Give a whole number of minutes from 1 to 1440, or leave it empty.', bad);
  }
});

test('the call sends only what differs from the settings, and none when nothing does', () => {
  const now = screenShown();
  const same = {
    showPeople: true, adminsOnly: false, autoSignIn: '', lockMinutes: '',
  };
  assert.equal(screenCall(now, same), null);
  assert.deepEqual(screenCall(now, { ...same, showPeople: false }).args, { show_people: false });
  assert.deepEqual(screenCall(now, { ...same, adminsOnly: true }).args, { power_at_sign_in: 'administrators' });
  assert.deepEqual(screenCall(now, { ...same, autoSignIn: 'ann' }).args, { auto_sign_in: 'ann' });
  assert.deepEqual(screenCall(now, { ...same, lockMinutes: ' 10 ' }).args, { lock_after_most: 600 });
  const set = screenShown({
    show_people: false, power_at_sign_in: 'administrators', auto_sign_in: 'ann', lock_after_most: 600,
  });
  assert.equal(screenCall(set, {
    showPeople: false, adminsOnly: true, autoSignIn: 'ann', lockMinutes: '10',
  }), null);
  assert.deepEqual(screenCall(set, {
    showPeople: true, adminsOnly: false, autoSignIn: '', lockMinutes: '',
  }), {
    action: 'accounts.sign-in-screen-set',
    args: {
      show_people: true, power_at_sign_in: 'anyone', auto_sign_in: 'off', lock_after_most: 0,
    },
  });
});

test('the settings are said in a row each', () => {
  assert.deepEqual(screenRows(screenShown()).map((row) => row[1]), [
    'The sign-in screen shows a tile for each person.',
    'Anyone can shut down or restart from the sign-in screen.',
    'No one signs in by themselves.',
    'Each person chooses when their session locks.',
  ]);
  assert.deepEqual(screenRows(screenShown({
    show_people: false, power_at_sign_in: 'administrators', auto_sign_in: 'ann', lock_after_most: 300,
  })).map((row) => row[1]), [
    'The sign-in screen asks for a name and a password.',
    'Only an administrator can shut down or restart from the sign-in screen.',
    'ann signs in when the computer starts, with no password.',
    'A session locks after at most 5 minutes without input.',
  ]);
});

// ---- the Guest --------------------------------------------------------------------------

test('a reader is shown neither the Guest nor the Sign-in screen', async (context) => {
  const app = await openAccounts(context, { session: { name: 'sam', admin: false } });
  assert.equal(app.view.main.querySelector('#guest'), null);
  assert.equal(app.view.main.querySelector('#sign-in-screen'), null);
});

test('the Guest says what it is, off at first, and an administrator who has not unlocked is shown it', async (context) => {
  const app = await openAccounts(context);
  const section = app.view.main.querySelector('#guest');
  assert.ok(section.textContent.includes('Guest: people can use this computer without an account. Everything they do is erased when they sign out.'));
  assert.equal(guestSwitch(app).getAttribute('aria-checked'), 'false');
  assert.ok(!app.calls.includes('/api/1/screen/sessions'), 'the sessions at the screens are an unlocked administrator\'s read');
});

test('turning the guest on runs session guest on and reads the accounts again', async (context) => {
  const app = await openAccounts(context, { unlocked: true });
  const before = app.calls.filter((path) => path === '/api/1/accounts').length;
  guestSwitch(app).click();
  await settle();
  assert.deepEqual(app.ran('accounts.guest-set'), [{ on: true }]);
  assert.equal(app.ranWith('accounts.guest-set')[0][2].words.done, 'The guest is on.');
  assert.equal(app.calls.filter((path) => path === '/api/1/accounts').length, before + 1);
});

test('the guest is shown on, and turned off with no question when no guest session runs', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: guestWorld() });
  assert.equal(guestSwitch(app).getAttribute('aria-checked'), 'true');
  assert.equal(app.view.main.querySelector('[data-part="guest-running"]'), null);
  guestSwitch(app).click();
  await settle();
  assert.equal(app.dialog(), null);
  assert.deepEqual(app.ran('accounts.guest-set'), [{ on: false }]);
});

test('a guest session that runs is named, and turning the guest off asks first, then ends it with --now', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: guestWorld(41) });
  assert.ok(app.view.main.querySelector('[data-part="guest-running"]').textContent.includes('session 41'));
  guestSwitch(app).click();
  await settle();
  assert.equal(app.dialog().querySelector('h2').textContent, 'Turn the guest off and end its session?');
  assert.ok(app.dialog().textContent.includes('Turning the guest off ends that session.'));
  assert.deepEqual(app.ran('accounts.guest-set'), [], 'nothing is run before it is said yes');
  await app.submit();
  assert.deepEqual(app.ran('accounts.guest-set'), [{ on: false, now: true }]);
  assert.equal(app.dialog(), null);
});

test('saying no to the question leaves the guest on and runs nothing', async (context) => {
  const app = await openAccounts(context, { unlocked: true, world: guestWorld(41) });
  guestSwitch(app).click();
  await settle();
  buttonOf(app.dialog(), 'Cancel').click();
  await settle();
  assert.deepEqual(app.ran('accounts.guest-set'), []);
});

// ---- the Sign-in screen -----------------------------------------------------------------

test('an unlocked administrator reads the settings of the screen, and one who has not unlocked is told to', async (context) => {
  const open = await openAccounts(context, { unlocked: true, world: { reads: { '/api/1/screen/settings': screenShown({ power_at_sign_in: 'administrators', auto_sign_in: 'sam', lock_after_most: 600 }) } } });
  const rows = open.view.main.querySelector('#sign-in-screen').querySelectorAll('dd').map((one) => one.textContent);
  assert.deepEqual(rows, [
    'The sign-in screen shows a tile for each person.',
    'Only an administrator can shut down or restart from the sign-in screen.',
    'sam signs in when the computer starts, with no password.',
    'A session locks after at most 10 minutes without input.',
  ]);
  const locked = await openAccounts(context);
  assert.ok(locked.view.main.querySelector('#sign-in-screen').textContent.includes('Unlock to see what the sign-in screen shows'));
  assert.ok(!locked.calls.includes('/api/1/screen/settings'));
});

/** Opens the dialog of the settings; gives the app and its controls. */
async function openDialog(context, settings = screenShown()) {
  const app = await openAccounts(context, { unlocked: true, world: { reads: { '/api/1/screen/settings': settings } } });
  control(app.view.main.querySelector('#sign-in-screen'), 'screen-change').click();
  await settle();
  const boxes = app.dialog().querySelectorAll('input').filter((one) => one.getAttribute('type') === 'checkbox');
  const [lock] = app.dialog().querySelectorAll('input').filter((one) => one.getAttribute('type') === 'text');
  const [auto] = app.dialog().querySelectorAll('select');
  return {
    app, show: boxes[0], admins: boxes[1], auto, lock,
  };
}

test('the dialog of the screen holds what the settings say, and the accounts that may sign in at start', async (context) => {
  const { auto, show, admins, lock } = await openDialog(context, screenShown({ power_at_sign_in: 'administrators', lock_after_most: 1200 }));
  assert.equal(show.checked, true);
  assert.equal(admins.checked, true);
  assert.equal(lock.value, '20');
  assert.deepEqual(auto.querySelectorAll('option').map((one) => one.getAttribute('value')), ['', 'chase', 'alice', 'sam', 'backup', 'old']);
});

test('Save runs session settings with only what was changed, and says when it takes effect', async (context) => {
  const { app, show, auto, lock } = await openDialog(context);
  show.checked = false;
  auto.value = 'sam';
  lock.value = '15';
  lock.fire('input');
  await app.submit();
  assert.deepEqual(app.ran('accounts.sign-in-screen-set'), [{ show_people: false, auto_sign_in: 'sam', lock_after_most: 900 }]);
  assert.equal(app.ranWith('accounts.sign-in-screen-set')[0][2].words.done,
    'Saved. The people the screen shows and who signs in by themselves change when the computer restarts.');
  assert.equal(app.dialog(), null);
});

test('who may shut down and the lock count at once, so the notice says nothing of a restart', async (context) => {
  const { app, lock } = await openDialog(context);
  lock.value = '15';
  lock.fire('input');
  await app.submit();
  assert.equal(app.ranWith('accounts.sign-in-screen-set')[0][2].words.done, 'Saved.');
});

test('minutes that are not a whole number from 1 to 1440 are refused under the field and nothing is run', async (context) => {
  const { app, lock } = await openDialog(context);
  lock.value = '2000';
  await app.submit();
  assert.deepEqual(app.ran('accounts.sign-in-screen-set'), []);
  assert.ok(app.dialog().textContent.includes('Give a whole number of minutes from 1 to 1440, or leave it empty.'));
});

test('Save with nothing changed runs nothing and closes', async (context) => {
  const { app } = await openDialog(context);
  await app.submit();
  assert.deepEqual(app.ran('accounts.sign-in-screen-set'), []);
  assert.equal(app.dialog(), null);
  assert.deepEqual(app.notices.map((one) => one[0]), ['The sign-in screen is set so already.']);
});
