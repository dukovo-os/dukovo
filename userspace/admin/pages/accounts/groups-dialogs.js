// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs of the Groups (ADR 1114): New group, Rename, Members and
// Remove. A name is checked as the command checks it before it is asked;
// the picker of members offers people's accounts by name and nothing else,
// so that it never says what kind of account one is (ADR 1110). Each resolves
// with whether a change was made. Read when the first of them is opened.

import { checkChoices } from './choices.js';
import { textField } from './fields.js';
import { NEXT_SIGN_IN } from './groups.js';
import {
  groupAddCall, groupMembersCall, groupRemoveCall, groupRenameCall, memberChoices,
} from './model.js';
import { openForm } from './open.js';
import { groupNameProblem } from './typed-model.js';

/** The picker of members: a box for each person's account, `chosen` of them ticked to begin with. */
function memberPicker({ accounts, members = [], chosen = members }) {
  return checkChoices({
    legend: 'Members',
    choices: memberChoices(accounts, members).map((name) => ({ value: name, label: name })),
    chosen,
    empty: 'No one has an account yet: add the people who use this server first.',
  });
}

/**
 * Opens New group. `accounts` are the accounts that there are, and `groups`
 * the groups that there are, whose names and the accounts' a new name is not.
 */
export async function openAddGroup(view, { accounts, groups }) {
  const taken = [...groups.map((group) => group.name), ...accounts.map((account) => account.name)];
  const name = textField({
    label: 'Name',
    mono: true,
    hint: 'Lowercase letters, digits, - _ and ., starting with a letter. It can be renamed later.',
  });
  const members = memberPicker({ accounts });
  const callOf = () => {
    const typed = name.input.value.trim();
    return groupNameProblem(typed, taken) === '' ? groupAddCall({ name: typed, members: members.values() }) : null;
  };
  return openForm(view, {
    title: 'New group',
    icon: 'accounts',
    lead: ['A group lets people share files: give a folder to the group, and everyone in it reaches it.', NEXT_SIGN_IN],
    fields: [name.element, members.element],
    label: 'Make the group',
    command: callOf,
    async submit(confirm, errors) {
      const typed = name.input.value.trim();
      const fault = groupNameProblem(typed, taken);
      if (fault !== '') {
        name.fault(fault);
        return false;
      }
      const call = callOf();
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: { unlock: 'make a group', running: 'Making the group', done: `The group ${typed} is made.` },
        where: { slot: errors, fields: { name: name.input, members: members.inputs[0] } },
      });
      return done.ok;
    },
  });
}

/** Opens Rename for `group`; `taken` are the names of the other groups and of the accounts. */
export async function openRenameGroup(view, { group, taken }) {
  const name = textField({
    label: 'New name',
    mono: true,
    value: group.name,
    hint: 'Its number stays, so the files of the group stay its own.',
  });
  const callOf = () => {
    const typed = name.input.value.trim();
    return typed !== group.name && groupNameProblem(typed, taken) === '' ? groupRenameCall({ name: group.name, to: typed }) : null;
  };
  return openForm(view, {
    title: `Rename ${group.name}`,
    icon: 'accounts',
    lead: [`The group keeps its members and its number, ${group.number}.`],
    fields: [name.element],
    label: 'Rename',
    command: callOf,
    async submit(confirm, errors) {
      const typed = name.input.value.trim();
      const fault = typed === group.name ? `The group is called ${typed} already.` : groupNameProblem(typed, taken);
      if (fault !== '') {
        name.fault(fault);
        return false;
      }
      const call = callOf();
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: { unlock: `rename ${group.name}`, running: 'Renaming the group', done: `${group.name} is now ${typed}.` },
        where: { slot: errors, fields: { new: name.input } },
      });
      return done.ok;
    },
  });
}

/** Opens Members for `group`: the people's accounts, those it has ticked. */
export async function openGroupMembers(view, { group, accounts }) {
  const members = memberPicker({ accounts, members: group.members });
  const callOf = () => groupMembersCall({ name: group.name, members: members.values() });
  return openForm(view, {
    title: `Members of ${group.name}`,
    icon: 'accounts',
    lead: [`The people ticked are the members of ${group.name}, and no one else.`, NEXT_SIGN_IN],
    fields: [members.element],
    label: 'Save',
    command: callOf,
    async submit(confirm, errors) {
      const call = callOf();
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: {
          unlock: `change the members of ${group.name}`,
          running: 'Saving the members',
          done: `The members of ${group.name} are saved.`,
          unchanged: `${group.name} has these members already.`,
        },
        where: { slot: errors, fields: { members: members.inputs[0] } },
      });
      return done.ok;
    },
  });
}

/** Opens the question before `group` is removed. */
export async function openRemoveGroup(view, { group }) {
  const call = groupRemoveCall({ name: group.name });
  return openForm(view, {
    title: `Remove ${group.name}?`,
    icon: 'warn',
    lead: [
      `The group ${group.name} goes, and its members lose it. Its number, ${group.number}, is never given again: files of the group keep it until chgrp gives them another group.`,
      NEXT_SIGN_IN,
    ],
    label: 'Remove the group',
    danger: true,
    command: call,
    submit: async (confirm, errors) => (await view.api.run(call.action, call.args, {
      button: confirm,
      words: { unlock: `remove ${group.name}`, running: 'Removing the group', done: `The group ${group.name} is removed.` },
      where: { slot: errors },
    })).ok,
  });
}
