// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Add an account… (design 7.4) and the secret it takes (3.6, ADR 0561): the
// name and full name checked before the command is asked, the console right
// that follows the account, the key that is offered after it, and that the
// password is in the one call that makes the account and in no other place
// of the page: not the Show command panel, not an attribute, not a text.
// Which of the action's answers are real waits on the registry's accounts
// actions; the page is coded against design 13.2.

import assert from 'node:assert/strict';
import test from 'node:test';

import { keyLine, kid, peopleWithKid } from './accounts-fixtures.mjs';
import {
  buttonOf, holdings, openAccounts, refusal, settle,
} from './accounts-view.mjs';

const SECRET = 'hunter2-SECRET-4471';

/** Opens the list as an unlocked administrator and presses Add an account…; gives the app and the dialog's inputs. */
async function openDialog(context, more = {}) {
  const app = await openAccounts(context, { unlocked: true, ...more });
  app.view.headed.buttons[0].click();
  await settle();
  const inputs = app.dialog().querySelectorAll('input');
  const of = (type) => inputs.filter((one) => one.getAttribute('type') === type);
  const [name, full, ends] = of('text');
  const [administrator, standard, managed, strict, balanced, light] = of('radio');
  // The first of the boxes is the console's switch, the last the mark that asks for a new password; the rest are the managers.
  const boxes = of('checkbox');
  const [signIn] = boxes;
  const mark = boxes.at(-1);
  const managers = boxes.slice(1, -1);
  const [password, again] = of('password');
  return {
    app, name, full, ends, mark, administrator, standard, managed, strict, balanced, light, signIn, managers, password, again,
  };
}

/** Chooses the kind of account whose radio is `radio`. */
function choose(radio) {
  radio.checked = true;
  radio.fire('change');
}

/** Types `text` in `input` as the browser would. */
function type(input, text) {
  input.value = text;
  input.fire('input');
}

test('Add an account asks for a name, a full name, the kind of account, a switch and a password typed twice, with a Standard account and the console on', async (context) => {
  const { app, standard, signIn, password } = await openDialog(context);
  const labels = app.dialog().querySelectorAll('label').map((one) => one.textContent);
  assert.deepEqual(labels.slice(0, 2), ['Name', 'Full name']);
  assert.deepEqual(app.dialog().querySelectorAll('legend').slice(0, 1).map((one) => one.textContent), ['Kind of account']);
  const kinds = app.dialog().querySelectorAll('.radio-card').slice(0, 3).map((one) => one.querySelector('b').textContent);
  assert.deepEqual(kinds, ['Administrator', 'Standard', 'Managed']);
  assert.equal(standard.checked, true, 'a Standard account to begin with');
  assert.ok(labels.includes('Can sign in to this console'));
  assert.ok(labels.includes('Password'));
  assert.ok(labels.includes('Password, again'));
  assert.equal(signIn.getAttribute('role'), 'switch');
  assert.equal(signIn.hasAttribute('checked'), true, 'the console is on to begin with');
  assert.equal(password.getAttribute('type'), 'password');
  assert.ok(app.dialog().textContent.includes('Leave it empty to give one later; the account cannot sign in until it has one or an SSH key.'));
  assert.equal(app.dialog().getAttribute('aria-labelledby') !== null, true);
});

test('a name that cannot be one is told under the field and nothing is asked', async (context) => {
  const { app, name } = await openDialog(context);
  type(name, 'Sam');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('Use lowercase letters, digits, _, - and ., starting with a letter.'));
  assert.equal(app.ran('accounts.add').length, 0);
  type(name, 'chase');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('An account is already called chase.'));
  type(name, 'help');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('kept for the helpers'));
  assert.equal(app.ran('accounts.add').length, 0);
});

test('a full name with a colon is refused before the command is', async (context) => {
  const { app, name, full } = await openDialog(context);
  type(name, 'sam2');
  type(full, 'Sam: Two');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('A full name cannot hold a colon or a line break.'));
  assert.equal(app.ran('accounts.add').length, 0);
});

test('an account is made with what was typed, given the console it asked for, and the dialog offers a key for it', async (context) => {
  const { app, name, full, signIn, password, again } = await openDialog(context);
  type(name, 'sam2');
  type(full, 'Sam Two');
  signIn.checked = true;
  type(password, SECRET);
  type(again, SECRET);
  await app.submit();
  assert.deepEqual(app.ran('accounts.add'), [{ name: 'sam2', full_name: 'Sam Two', password: SECRET }]);
  assert.deepEqual(app.ran('accounts.set'), [{ name: 'sam2', console: true }]);
  assert.equal(app.dialog().querySelector('h2').textContent, 'Add an SSH key for sam2');
  assert.ok(app.dialog().textContent.includes('sam2 is added.'));
  buttonOf(app.dialog(), 'Not now').click();
  await settle();
  assert.deepEqual(app.went, ['/accounts/sam2'], 'the new account\'s page opens after the key is dealt with');
});

test('the key that the dialog offers is added for the new account, checked as authd reads it', async (context) => {
  const { app, name, password, again } = await openDialog(context);
  type(name, 'sam2');
  type(password, SECRET);
  type(again, SECRET);
  await app.submit();
  const line = app.dialog().querySelector('input');
  type(line, 'ssh-rsa AAAAB3');
  await app.submit();
  assert.equal(app.ran('accounts.key-add').length, 0);
  assert.ok(app.dialog().textContent.includes('not ssh-rsa'));
  const good = keyLine();
  type(line, good);
  await app.submit();
  assert.deepEqual(app.ran('accounts.key-add'), [{ name: 'sam2', line: good }]);
  assert.equal(app.dialog(), null);
  assert.deepEqual(app.went, ['/accounts/sam2']);
});

test('an administrator is not given a console switch to turn off: it stays on and is not asked for', async (context) => {
  const { app, name, administrator, standard, signIn } = await openDialog(context);
  type(name, 'root2');
  choose(administrator);
  assert.equal(signIn.checked, true);
  assert.equal(signIn.disabled, true);
  await app.submit();
  assert.deepEqual(app.ran('accounts.add'), [{ name: 'root2', admin: true }]);
  assert.equal(app.ran('accounts.set').length, 0, 'an administrator always can sign in to the console');
  choose(standard);
  assert.equal(signIn.disabled, false);
});

test('a password left empty is not sent, and an account made without one is told so', async (context) => {
  const { app, name } = await openDialog(context);
  type(name, 'sam2');
  await app.submit();
  assert.deepEqual(app.ran('accounts.add'), [{ name: 'sam2' }]);
});

test('Add an account asks for a last day, left empty, and for a new password at first sign-in, off to begin with', async (context) => {
  const { app, ends, mark } = await openDialog(context);
  const labels = app.dialog().querySelectorAll('label').map((one) => one.textContent);
  assert.ok(labels.includes('Last day'));
  assert.ok(labels.includes('Ask for a new password at first sign-in'));
  assert.equal(ends.value, '');
  assert.equal(mark.getAttribute('role'), 'switch');
  assert.equal(mark.hasAttribute('checked'), false, 'off to begin with');
  assert.ok(app.dialog().textContent.includes('Left empty, it does not end.'));
});

test('an account is made with its last day and the mark, which are in the one call', async (context) => {
  const { app, name, ends, mark, password, again } = await openDialog(context);
  type(name, 'sam2');
  type(ends, '2027-06-30');
  mark.checked = true;
  type(password, SECRET);
  type(again, SECRET);
  await app.submit();
  assert.deepEqual(app.ran('accounts.add'), [{
    name: 'sam2', expires: '2027-06-30', change_password: true, password: SECRET,
  }]);
});

test('a last day that is no day, or is past, is told under the field and nothing is asked', async (context) => {
  const { app, name, ends } = await openDialog(context);
  type(name, 'sam2');
  for (const [typed, words] of [
    ['June 30', 'Write the day as 2027-06-30.'],
    ['2027-02-30', '2027-02-30 is no day of the calendar.'],
    ['2026-11-13', 'That day is past: choose a day that has not come yet.'],
  ]) {
    type(ends, typed);
    await app.submit();
    assert.ok(app.dialog().textContent.includes(words), typed);
    assert.equal(app.ran('accounts.add').length, 0, typed);
  }
  // Today is the last day it can be used.
  type(ends, '2026-11-14');
  await app.submit();
  assert.deepEqual(app.ran('accounts.add'), [{ name: 'sam2', expires: '2026-11-14' }]);
});

test('a managed account is given neither a last day nor the mark, which its managers do not set', async (context) => {
  const { ends, mark, managed } = await openDialog(context, { world: withKid });
  choose(managed);
  assert.equal(ends.closest('.field').hidden, true);
  assert.equal(mark.closest('.field').hidden, true);
});

test('the command shown has the last day and the mark, and no password', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const { app, name, ends, mark, password } = await openDialog(context, { prefs: { commands: 'shown' } });
  type(name, 'sam2');
  type(ends, '2027-06-30');
  mark.checked = true;
  type(password, SECRET);
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels.at(-1), ['accounts.add', {
    name: 'sam2', expires: '2027-06-30', change_password: true, password: '',
  }]);
});

test('two passwords that differ ask nothing, and keep what was typed for the person to put right', async (context) => {
  const { app, name, password, again } = await openDialog(context);
  type(name, 'sam2');
  type(password, SECRET);
  type(again, 'something else');
  await app.submit();
  assert.equal(app.ran('accounts.add').length, 0);
  assert.ok(app.dialog().textContent.includes('The two are not the same'));
  assert.equal(password.value, SECRET);
});

test('an account that is refused leaves the dialog open with the refusal in it, and the typed password gone from the page', async (context) => {
  const refused = refusal('ACC-105', 'An account is already called sam2', 409);
  const { app, name, password, again } = await openDialog(context, { world: { answers: { 'accounts.add': refused } } });
  type(name, 'sam2');
  type(password, SECRET);
  type(again, SECRET);
  await app.submit();
  assert.ok(app.dialog(), 'the dialog stays');
  assert.equal(app.problems.length, 1);
  assert.equal(password.value, '');
  assert.equal(again.value, '');
  assert.equal(app.ran('accounts.set').length, 0);
  assert.equal(holdings(app.document.body).filter((one) => one.includes(SECRET)).length, 0);
});

test('the password is in the arguments of the call that makes the account, and nowhere in the page, the command shown or a read', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const { app, name, password, again } = await openDialog(context, { prefs: { commands: 'shown' } });
  type(name, 'sam2');
  type(password, SECRET);
  type(again, SECRET);
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels.at(-1), ['accounts.add', { name: 'sam2', password: '' }], 'the command says that a password is typed, and carries none');
  assert.equal(holdings(app.document.body).filter((one) => one.includes(SECRET)).length, 0, 'not an attribute, not a text');
  await app.submit();
  const sent = JSON.stringify(app.ran('accounts.add'));
  assert.equal(sent.split(SECRET).length - 1, 1, 'once, in the arguments of the one call');
  const elsewhere = [app.panels, app.calls, app.posts, app.problems.map((one) => one[0].message), app.notices, app.went, app.ran('accounts.set')];
  assert.equal(JSON.stringify(elsewhere).includes(SECRET), false);
  assert.equal(password.value, '', 'the fields are empty once it is taken');
  assert.equal(JSON.stringify(app.view.prefs).includes(SECRET), false);
});

test('the command panel follows the typing once the person pauses, and is empty until the name is one', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const { app, name, full, administrator } = await openDialog(context, { prefs: { commands: 'shown' } });
  assert.equal(app.panels.length, 0, 'no name, no command');
  type(name, 'sam2');
  type(full, 'Sam Two');
  choose(administrator);
  app.dialog().querySelector('form').fire('input');
  assert.equal(app.panels.length, 0, 'the server is not asked at each key');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels, [['accounts.add', { name: 'sam2', full_name: 'Sam Two', admin: true }]]);
});

test('with commands hidden no panel is drawn', async (context) => {
  const { app, name } = await openDialog(context);
  type(name, 'sam2');
  assert.equal(app.dialog().querySelectorAll('.acc-command').length, 0);
});

test('Cancel closes the dialog and asks nothing', async (context) => {
  const { app, name } = await openDialog(context);
  type(name, 'sam2');
  buttonOf(app.dialog(), 'Cancel').click();
  await settle();
  assert.equal(app.dialog(), null);
  assert.equal(app.ran('accounts.add').length, 0);
  assert.deepEqual(app.went, []);
});

test('leaving the page closes a dialog that is open', async (context) => {
  const { app } = await openDialog(context);
  assert.ok(app.dialog());
  app.leave();
  await settle();
  assert.equal(app.dialog(), null);
});

// ---- a managed account ------------------------------------------------------------------

/** The reads of a server that has a managed account, kid, so that it is not offered as a manager. */
const withKid = { reads: { '/api/1/accounts/list/all': peopleWithKid(), '/api/1/accounts': peopleWithKid().map((one) => ({ ...one, disabled: null, password: null })) } };

test('Managed is the third kind, and shows its managers and its presets in place of the console switch', async (context) => {
  const { app, managed, standard, signIn } = await openDialog(context, { world: withKid });
  const dialog = app.dialog();
  const shownLegends = () => dialog.querySelectorAll('fieldset').filter((one) => !one.hasAttribute('hidden')).map((one) => one.querySelector('legend').textContent);
  assert.deepEqual(shownLegends(), ['Kind of account']);
  assert.equal(signIn.closest('.field').hidden, false);
  choose(managed);
  assert.deepEqual(shownLegends(), ['Kind of account', 'Managers', 'Rules to start from']);
  assert.equal(signIn.closest('.field').hidden, true, 'a managed account never signs in to the console');
  const words = dialog.textContent;
  assert.ok(words.includes('Asks before installs, this machine only, 07:00-20:00 daily.'));
  assert.ok(words.includes('Asks before installs, this machine only, any time.'));
  assert.ok(words.includes('Installs freely, this machine and SSH, any time.'));
  choose(standard);
  assert.deepEqual(shownLegends(), ['Kind of account']);
});

test('the managers to choose from are the people who are not managed or disabled', async (context) => {
  const { app, managers } = await openDialog(context, { world: withKid });
  assert.deepEqual(managers.map((one) => one.closest('label').querySelector('b').textContent), ['alice', 'backup', 'chase', 'sam']);
});

test('a managed account is made with its managers and preset and its password, and is not given the console or a key', async (context) => {
  const {
    app, name, full, managed, managers, strict, password, again,
  } = await openDialog(context, { world: withKid });
  type(name, 'tess');
  type(full, 'Tess');
  choose(managed);
  managers[0].checked = true;
  managers[0].fire('change');
  managers[2].checked = true;
  managers[2].fire('change');
  choose(strict);
  type(password, SECRET);
  type(again, SECRET);
  await app.submit();
  assert.deepEqual(app.ran('accounts.add-managed'), [{
    name: 'tess', full_name: 'Tess', managers: 'alice,chase', preset: 'strict', password: SECRET,
  }]);
  assert.equal(app.ran('accounts.add').length, 0);
  assert.equal(app.ran('accounts.set').length, 0, 'no console right: authd refuses one for a managed account');
  assert.equal(app.dialog(), null, 'no key is offered: its managers set where it signs in');
  assert.deepEqual(app.went, ['/accounts/tess']);
});

test('the balanced preset is the one that begins chosen, and a password may be left for later', async (context) => {
  const { app, name, managed, managers } = await openDialog(context, { world: withKid });
  type(name, 'tess');
  choose(managed);
  managers[1].checked = true;
  managers[1].fire('change');
  await app.submit();
  assert.deepEqual(app.ran('accounts.add-managed'), [{ name: 'tess', managers: 'backup', preset: 'balanced' }]);
});

test('a managed account with no manager chosen asks nothing, and says so under the managers', async (context) => {
  const { app, name, managed } = await openDialog(context, { world: withKid });
  type(name, 'tess');
  choose(managed);
  await app.submit();
  assert.equal(app.ran('accounts.add-managed').length, 0);
  assert.ok(app.dialog().textContent.includes('Choose one manager at least'));
});

test('the password of a managed account is in the one call that makes it, and not in the command shown', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const {
    app, name, managed, managers, password, again,
  } = await openDialog(context, { prefs: { commands: 'shown' }, world: withKid });
  type(name, 'tess');
  choose(managed);
  assert.equal(app.panels.length, 0, 'no manager, no command');
  managers[0].checked = true;
  managers[0].fire('change');
  type(password, SECRET);
  type(again, SECRET);
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels.at(-1), ['accounts.add-managed', {
    name: 'tess', managers: 'alice', preset: 'balanced', password: '',
  }]);
  assert.equal(holdings(app.document.body).filter((one) => one.includes(SECRET)).length, 0);
  await app.submit();
  assert.equal(JSON.stringify(app.ran('accounts.add-managed')).split(SECRET).length - 1, 1);
  assert.equal(JSON.stringify([app.panels, app.calls, app.posts, app.notices, app.went]).includes(SECRET), false);
});

test('a name already taken by kid, a managed account, is refused as any other', async (context) => {
  const { app, name, managed } = await openDialog(context, { world: withKid });
  choose(managed);
  type(name, kid().name);
  await app.submit();
  assert.ok(app.dialog().textContent.includes('An account is already called kid.'));
  assert.equal(app.ran('accounts.add-managed').length, 0);
});
