// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Groups of the Accounts page (ADR 1114): the table of the groups that
// administrators made, the dialogs that make one, rename it, set its members
// and remove it, and the five actions they call (`accounts.groups`,
// `accounts.group-add`, `accounts.group-remove`, `accounts.group-rename`,
// `accounts.group-members`). Every action is held to the input schema of
// admind's registry. The person picker offers names and nothing that says
// what kind of account one is (ADR 1110).

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  groupsShown, kid, people, peopleAsAPerson, peopleWithKid,
} from './accounts-fixtures.mjs';
import {
  buttonOf, control, openAccounts, refusal, settle,
} from './accounts-view.mjs';
import {
  groupAddCall, groupMembersCall, groupRemoveCall, groupRenameCall, memberChoices, membersArg, membersLine,
} from '../pages/accounts/model.js';
import { groupNameProblem } from '../pages/accounts/typed-model.js';

/** What the reads give when the groups are there and one of the accounts is managed. */
const withGroups = (groups = groupsShown(), more = {}) => ({
  reads: {
    '/api/1/groups': groups,
    '/api/1/accounts': [...peopleAsAPerson(), { ...kid(), disabled: null, password: null }],
    '/api/1/accounts/list/all': peopleWithKid(),
    ...more,
  },
});

/** Opens the list as an unlocked administrator, with the groups. */
const openGroups = (context, options = {}) => openAccounts(context, { unlocked: true, world: withGroups(), ...options });

/** The table of the groups: the words of each row's cells. */
const rowsOf = (app) => app.view.main.querySelector('#groups').querySelectorAll('tbody tr')
  .map((row) => row.querySelectorAll('td').map((cell) => cell.textContent));

/** Presses the button `id` of the row of the group `name`, and lets the dialog open. */
async function press(app, name, id) {
  const row = app.view.main.querySelector('#groups').querySelectorAll('tbody tr')
    .find((one) => one.querySelector('b').textContent === name);
  row.querySelector(`[data-action="${id}"]`).click();
  await settle();
}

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

/** The boxes of the picker in the open dialog, by the name beside each. */
const boxesOf = (app) => new Map(app.dialog().querySelectorAll('.radio-card').map((card) => [card.querySelector('b').textContent, card.querySelector('input')]));

// ---- the section ------------------------------------------------------------------------

test('the groups are a table of each name and its members, with the line about the next sign-in under it', async (context) => {
  const app = await openGroups(context);
  const section = app.view.main.querySelector('#groups');
  assert.equal(section.querySelector('h3').textContent, 'Groups');
  assert.deepEqual(section.querySelectorAll('th').map((one) => one.textContent), ['Group', 'Members', 'Change']);
  assert.deepEqual(rowsOf(app).map((row) => row.slice(0, 2)), [
    ['photos', 'sam'],
    ['family', 'alice, kid'],
    ['club', 'No members'],
  ]);
  assert.ok(section.textContent.includes('A change counts from each person\'s next sign-in.'));
  assert.ok(app.calls.includes('/api/1/groups'));
});

test('the section is below the accounts, and a server that has no groups says how to make one', async (context) => {
  const app = await openGroups(context, { world: withGroups(groupsShown([])) });
  const section = app.view.main.querySelector('#groups');
  assert.equal(section.querySelectorAll('table').length, 0);
  assert.ok(section.textContent.includes('No one has made a group yet.'));
  assert.ok(control(section, 'group-add'));
  assert.equal(section.textContent.includes('A change counts'), false, 'there is no change to count');
});

test('a reader sees the groups and no button, and a read that fails leaves the section out', async (context) => {
  const reader = await openAccounts(context, { session: { name: 'sam', admin: false }, world: withGroups() });
  assert.deepEqual(rowsOf(reader).map((row) => row.length), [2, 2, 2]);
  assert.equal(reader.view.main.querySelector('#groups').querySelectorAll('button').length, 0);
  assert.deepEqual(reader.view.main.querySelector('#groups').querySelectorAll('th').map((one) => one.textContent), ['Group', 'Members']);
  const failed = await openAccounts(context, { world: withGroups(new Error('no groups')) });
  assert.equal(failed.view.main.querySelector('#groups'), null);
  assert.equal(failed.problems.length, 0, 'the accounts are the page; the groups add to it');
});

test('a locked administrator has the buttons, and a press asks to unlock before any dialog or call', async (context) => {
  const app = await openAccounts(context, { session: { kinds: [] }, world: withGroups() });
  const section = app.view.main.querySelector('#groups');
  assert.deepEqual(section.querySelectorAll('tbody tr')[0].querySelectorAll('button').map((one) => one.textContent), ['Rename…', 'Members…', 'Remove…']);
  control(section, 'group-add').click();
  await settle();
  assert.equal(app.dialog()?.textContent.includes('New group') ?? false, false, 'the unlock comes first');
  assert.equal(app.ran('accounts.group-add').length, 0);
});

test('the buttons of a row name the group for a screen reader', async (context) => {
  const app = await openGroups(context);
  const labels = app.view.main.querySelector('#groups').querySelectorAll('tbody tr')[1].querySelectorAll('button').map((one) => one.getAttribute('aria-label'));
  assert.deepEqual(labels, ['Rename the group family', 'Change the members of family', 'Remove the group family']);
});

// ---- New group ---------------------------------------------------------------------------

test('New group asks for a name and the members, who are chosen from people by name and nothing else', async (context) => {
  const app = await openGroups(context);
  control(app.view.main, 'group-add').click();
  await settle();
  assert.ok(app.dialog().textContent.includes('New group'));
  assert.deepEqual(app.dialog().querySelectorAll('label').slice(0, 1).map((one) => one.textContent), ['Name']);
  const names = [...boxesOf(app).keys()];
  assert.deepEqual(names, ['alice', 'backup', 'chase', 'kid', 'old', 'sam']);
  // Nothing beside a name says what kind of account it is: not managed, not disabled, not an administrator.
  const cards = app.dialog().querySelectorAll('.radio-card');
  assert.deepEqual(cards.map((card) => card.textContent), names);
  assert.equal(/managed|manager|disabled|administrator|standard/i.test(app.dialog().textContent), false);
});

test('a group is made with the name and the members ticked, and the groups are read again', async (context) => {
  const app = await openGroups(context);
  control(app.view.main, 'group-add').click();
  await settle();
  type(app.dialog().querySelector('input[type="text"]'), 'friends');
  const boxes = boxesOf(app);
  tick(boxes.get('alice'), true);
  tick(boxes.get('kid'), true);
  tick(boxes.get('sam'), true);
  tick(boxes.get('sam'), false);
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-add'), [{ name: 'friends', members: 'alice,kid' }]);
  assert.equal(app.dialog(), null);
  assert.equal(app.calls.filter((path) => path === '/api/1/groups').length, 2);
});

test('a group with no one in it leaves the members out', async (context) => {
  const app = await openGroups(context);
  control(app.view.main, 'group-add').click();
  await settle();
  type(app.dialog().querySelector('input[type="text"]'), 'empty-club');
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-add'), [{ name: 'empty-club' }]);
});

test('a name that cannot be one, or that a group or an account has, is told under the field and nothing is asked', async (context) => {
  const app = await openGroups(context);
  control(app.view.main, 'group-add').click();
  await settle();
  const name = app.dialog().querySelector('input[type="text"]');
  for (const [typed, words] of [
    ['', 'A name needs a letter at least.'],
    ['Family', 'Use lowercase letters, digits, _, - and ., starting with a letter.'],
    ['help', 'kept for the helpers'],
    ['family', 'There is a group or an account called family already'],
    ['sam', 'There is a group or an account called sam already'],
    ['kid', 'There is a group or an account called kid already'],
    ['a'.repeat(33), 'A name has at most 32 characters.'],
  ]) {
    type(name, typed);
    await app.submit();
    assert.ok(app.dialog().textContent.includes(words), `${typed}: ${words}`);
  }
  assert.equal(app.ran('accounts.group-add').length, 0);
});

test('a refusal of the command, as a name that the system keeps, is shown and leaves the dialog open', async (context) => {
  const words = 'admins is kept for the system\'s own groups: choose another name';
  const app = await openGroups(context, { world: { ...withGroups(), answers: { 'accounts.group-add': refusal('ACC-111', words, 422) } } });
  control(app.view.main, 'group-add').click();
  await settle();
  type(app.dialog().querySelector('input[type="text"]'), 'admins');
  await app.submit();
  assert.ok(app.dialog());
  assert.equal(app.problems.length, 1);
  assert.equal(app.problems[0][0].id, 'ACC-111');
});

test('the command under the dialog is the one the fields make, and none while the name is wrong', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const app = await openGroups(context, { prefs: { commands: 'shown' } });
  control(app.view.main, 'group-add').click();
  await settle();
  assert.equal(app.panels.length, 0, 'no name yet');
  type(app.dialog().querySelector('input[type="text"]'), 'friends');
  tick(boxesOf(app).get('alice'), true);
  app.dialog().querySelector('form').fire('input');
  context.mock.timers.tick(400);
  assert.deepEqual(app.panels, [['accounts.group-add', { name: 'friends', members: 'alice' }]]);
});

// ---- Members -------------------------------------------------------------------------------

test('Members shows the people of the group ticked and sets them with one call', async (context) => {
  const app = await openGroups(context);
  await press(app, 'family', 'group-members');
  const boxes = boxesOf(app);
  assert.deepEqual([...boxes].map(([name, box]) => [name, box.checked]), [
    ['alice', true], ['backup', false], ['chase', false], ['kid', true], ['old', false], ['sam', false],
  ]);
  assert.ok(app.dialog().textContent.includes('A change counts from each person\'s next sign-in.'));
  tick(boxes.get('alice'), false);
  tick(boxes.get('sam'), true);
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-members'), [{ name: 'family', members: 'kid,sam' }]);
  assert.equal(app.calls.filter((path) => path === '/api/1/groups').length, 2);
});

test('every member can be taken out, and the call says so with an empty list', async (context) => {
  const app = await openGroups(context);
  await press(app, 'photos', 'group-members');
  tick(boxesOf(app).get('sam'), false);
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-members'), [{ name: 'photos', members: '' }]);
});

test('a member that no account of the list is called so is offered, so that saving never drops it', async (context) => {
  const odd = groupsShown([{ name: 'ghosts', number: 1010, members: ['gone', 'sam'] }]);
  const app = await openGroups(context, { world: withGroups(odd) });
  await press(app, 'ghosts', 'group-members');
  assert.equal(boxesOf(app).get('gone').checked, true);
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-members'), [{ name: 'ghosts', members: 'gone,sam' }]);
});

test('a refusal of the members, as a person in too many groups, is shown and the dialog stays', async (context) => {
  const words = 'sam would be in 33 groups, and a session takes 32 at most';
  const app = await openGroups(context, { world: { ...withGroups(), answers: { 'accounts.group-members': refusal('ACC-113', words, 422) } } });
  await press(app, 'club', 'group-members');
  tick(boxesOf(app).get('sam'), true);
  await app.submit();
  assert.ok(app.dialog());
  assert.equal(app.problems[0][0].id, 'ACC-113');
});

test('with no account to choose from, the picker says so', async (context) => {
  const app = await openGroups(context, { world: withGroups(groupsShown(), { '/api/1/accounts/list/all': [] }) });
  control(app.view.main, 'group-add').click();
  await settle();
  assert.ok(app.dialog().textContent.includes('No one has an account yet'));
});

// ---- Rename --------------------------------------------------------------------------------

test('Rename starts from the name it has, and one call gives it the new one', async (context) => {
  const app = await openGroups(context);
  await press(app, 'club', 'group-rename');
  const name = app.dialog().querySelector('input[type="text"]');
  assert.equal(name.value, 'club');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('The group is called club already.'));
  type(name, 'family');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('There is a group or an account called family already'));
  type(name, 'Society');
  await app.submit();
  assert.ok(app.dialog().textContent.includes('Use lowercase letters'));
  assert.equal(app.ran('accounts.group-rename').length, 0);
  type(name, 'society');
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-rename'), [{ name: 'club', new: 'society' }]);
  assert.equal(app.dialog(), null);
});

// ---- Remove --------------------------------------------------------------------------------

test('Remove asks first, says the number is never given again and that files keep it, and then runs the one call', async (context) => {
  const app = await openGroups(context);
  await press(app, 'family', 'group-remove');
  const words = app.dialog().textContent;
  assert.ok(words.includes('Remove family?'));
  assert.ok(words.includes('Its number, 1007, is never given again'));
  assert.ok(words.includes('files of the group keep it until chgrp gives them another group'));
  assert.equal(app.ran('accounts.group-remove').length, 0, 'nothing is done by the first press');
  assert.ok(buttonOf(app.dialog(), 'Remove the group'));
  await app.submit();
  assert.deepEqual(app.ran('accounts.group-remove'), [{ name: 'family' }]);
  assert.equal(app.calls.filter((path) => path === '/api/1/groups').length, 2);
});

test('Cancel in the question of Remove leaves the group', async (context) => {
  const app = await openGroups(context);
  await press(app, 'family', 'group-remove');
  buttonOf(app.dialog(), 'Cancel').click();
  await settle();
  assert.equal(app.ran('accounts.group-remove').length, 0);
});

// ---- the page does not say what kind of account a member is -------------------------------------

test('nothing on the groups says that an account is managed', async (context) => {
  const app = await openGroups(context);
  const section = app.view.main.querySelector('#groups');
  assert.equal(/managed|manager/i.test(section.textContent), false);
  for (const id of ['group-members', 'group-rename', 'group-remove']) {
    await press(app, 'family', id);
    assert.equal(/managed|manager/i.test(app.dialog().textContent), false, id);
    buttonOf(app.dialog(), 'Cancel').click();
    await settle();
  }
});

// ---- what is decided, as plain values ----------------------------------------------------------------

test('the people to choose from are the accounts of people, each by name, with the group\'s own members added', () => {
  const accounts = [...people(), kid(), { ...kid(), name: 'nginx', uid: 120 }, { ...kid(), name: 'nobody', uid: 65_534 }];
  assert.deepEqual(memberChoices(accounts), ['alice', 'backup', 'chase', 'kid', 'old', 'sam']);
  assert.deepEqual(memberChoices(accounts, ['sam', 'gone']), ['alice', 'backup', 'chase', 'gone', 'kid', 'old', 'sam']);
  assert.equal(membersArg(['alice', 'bob']), 'alice,bob');
  assert.equal(membersArg([]), '');
  assert.equal(membersLine({ members: ['a', 'b'] }), 'a, b');
  assert.equal(membersLine({ members: [] }), null);
});

test('a group\'s name is checked as an account\'s is, with the names of groups and accounts taken', () => {
  for (const name of ['family', 'a', '_x', 'a-b', 'a.b', 'a_1', 'helper', 'a'.repeat(32)]) {
    assert.equal(groupNameProblem(name, ['photos']), '', name);
  }
  for (const name of ['', 'Family', 'a b', 'a/b', '1a', '-x', '.x', 'a:b', 'help', 'a\n', 'é', 'a'.repeat(33), 'photos']) {
    assert.notEqual(groupNameProblem(name, ['photos']), '', JSON.stringify(name));
  }
});

test('each call is the action with the arguments the registry takes', () => {
  assert.deepEqual(groupAddCall({ name: 'friends', members: ['alice', 'bob'] }), { action: 'accounts.group-add', args: { name: 'friends', members: 'alice,bob' } });
  assert.deepEqual(groupAddCall({ name: 'friends' }), { action: 'accounts.group-add', args: { name: 'friends' } });
  assert.deepEqual(groupRemoveCall({ name: 'friends' }), { action: 'accounts.group-remove', args: { name: 'friends' } });
  assert.deepEqual(groupRenameCall({ name: 'friends', to: 'club' }), { action: 'accounts.group-rename', args: { name: 'friends', new: 'club' } });
  assert.deepEqual(groupMembersCall({ name: 'friends', members: [] }), { action: 'accounts.group-members', args: { name: 'friends', members: '' } });
});
