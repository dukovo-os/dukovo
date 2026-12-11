// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Groups of the Accounts page (ADR 1114): the groups that administrators
// make of people's accounts, each with its members and, for an administrator,
// Rename, Members and Remove, and New group. Anyone reads them, since the group
// file is public; the changes are an administrator's, who unlocks first. A
// change counts from each person's next sign-in, which the section says under
// the table.

import { h, icon } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { membersLine } from './model.js';

/** What the line under the table says, which is also what the dialogs say. */
export const NEXT_SIGN_IN = 'A change counts from each person\'s next sign-in.';

/** A button of a row, which asks for `words` of the group `name`: `label` is what a screen reader says. */
function rowButton({ words, label, action, press }) {
  const button = h('button', {
    class: 'btn small', type: 'button', 'aria-label': label, 'data-action': action,
  }, words);
  button.addEventListener('click', press);
  return button;
}

/**
 * The section "Groups". `groups` are the custom groups as `group list
 * --json` gives them; `change` is null when the person may not change them,
 * and otherwise `{add(), rename(group), members(group), remove(group)}`,
 * each of which opens its dialog once the console is unlocked.
 */
export function groupsSection({ groups, change, session }) {
  const unlocked = (words, work) => async () => {
    if (isUnlocked() || await askToUnlock(session, words)) work();
  };
  const rowOf = (group) => h('tr', {},
    h('td', { 'data-label': 'Group' }, h('b', {}, group.name)),
    h('td', { 'data-label': 'Members' }, membersLine(group) ?? h('span', { class: 'muted' }, 'No members')),
    change !== null && h('td', { class: 'end', 'data-label': 'Change' },
      h('div', { class: 'btns' },
        rowButton({
          words: 'Rename…', label: `Rename the group ${group.name}`, action: 'group-rename', press: unlocked(`rename ${group.name}`, () => change.rename(group)),
        }),
        rowButton({
          words: 'Members…', label: `Change the members of ${group.name}`, action: 'group-members', press: unlocked(`change the members of ${group.name}`, () => change.members(group)),
        }),
        rowButton({
          words: 'Remove…', label: `Remove the group ${group.name}`, action: 'group-remove', press: unlocked(`remove ${group.name}`, () => change.remove(group)),
        }))));
  const add = change !== null && h('button', { class: 'btn', type: 'button', 'data-action': 'group-add' }, icon('plus'), 'New group…');
  if (add) add.addEventListener('click', unlocked('make a group', () => change.add()));
  return h('section', { class: 'acc-section acc-groups-section', id: 'groups', 'aria-labelledby': 'acc-groups-h' },
    h('h3', { id: 'acc-groups-h' }, 'Groups'),
    groups.length === 0
      ? h('p', { class: 'muted' }, change === null
        ? 'No one has made a group yet.'
        : 'No one has made a group yet. A group lets people share files: make one, and choose who is in it.')
      : h('div', { class: 'tbl-box' },
        h('table', { class: 'tbl stack acc-mini' },
          h('caption', { class: 'sr-only' }, 'Groups and their members'),
          h('thead', {}, h('tr', {},
            h('th', { scope: 'col' }, 'Group'), h('th', { scope: 'col' }, 'Members'), change !== null && h('th', { scope: 'col' }, 'Change'))),
          h('tbody', {}, groups.map(rowOf)))),
    groups.length > 0 && h('p', { class: 'small muted' }, NEXT_SIGN_IN),
    add);
}
