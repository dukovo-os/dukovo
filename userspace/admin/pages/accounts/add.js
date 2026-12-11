// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Add an account… (design 7.4): a name, a full name, the kind of account
// (an administrator's, a Standard one or a managed one), whether a person who
// is not an administrator can sign in to the console, and a password typed
// twice that may be left for later. An account that is not managed may have a
// last day and the mark that has its person choose a new password at the
// first sign-in (ADR 1115); a day that is past is refused here as the command
// refuses it. A managed account has managers, chosen
// from the people whose accounts are not managed, and a preset of rules
// (ADRs 1110 to 1113); it never signs in to the console. The name and the
// full name are checked as the command checks them before it is asked. The
// password goes in the one call that makes the account and nowhere else, and
// the Show command panel is given none. After it the dialog offers an SSH key
// for the new account, unless it is managed: its managers set where it signs
// in.

import {
  KINDS, managerChoices, managersProblem, PRESET_DEFAULT, PRESETS,
} from '../../lib/managed-model.js';
import { makeSecretField } from '../../lib/secret-field.js';
import { checkChoices, radioChoices } from './choices.js';
import { openForm } from './dialog.js';
import { formSwitch, textField } from './fields.js';
import { openAddKey } from './keys.js';
import { rightsCall, todayIn } from './model.js';
import {
  addArgs, addManagedArgs, dayProblem, fullNameProblem, nameProblem, showAddArgs, showAddManagedArgs,
} from './typed-model.js';

/**
 * Opens Add an account…. `people` are the accounts that there are, as the
 * list gives them, so that a name that is one is refused before the command
 * is, and the managers of a managed account are chosen from them. Resolves
 * with the new account's name, or null when none was made.
 */
export async function openAdd(view, { people }) {
  const taken = people.map((account) => account.name);
  const name = textField({
    label: 'Name',
    mono: true,
    hint: 'Lowercase letters, digits, - _ and ., starting with a letter. It cannot be changed later.',
  });
  const full = textField({ label: 'Full name', hint: 'Optional.' });
  const kind = radioChoices({
    legend: 'Kind of account', choices: KINDS, value: 'standard', onChange: () => showKind(),
  });
  const signIn = formSwitch({
    label: 'Can sign in to this console',
    hint: 'Dukovo Admin, with the things their account may do.',
    on: true,
  });
  const managers = checkChoices({
    legend: 'Managers',
    choices: managerChoices(people, null).map((name) => ({
      value: name, label: name, words: people.find((account) => account.name === name)?.full_name ?? '',
    })),
    empty: 'Every account is managed or disabled: make a Standard account first, to manage this one.',
  });
  const preset = radioChoices({ legend: 'Rules to start from', choices: PRESETS, value: PRESET_DEFAULT });
  const ends = textField({
    label: 'Last day',
    mono: true,
    placeholder: '2027-06-30',
    hint: 'Optional. The last day the account can be used, written as 2027-06-30. Left empty, it does not end.',
  });
  const change = formSwitch({
    label: 'Ask for a new password at first sign-in',
    hint: 'The person types a new password of their own before anything else. Use it when you give them a password to start with.',
    on: false,
  });
  const password = makeSecretField({
    label: 'Password',
    kind: 'password',
    confirm: true,
    optional: true,
    hint: 'Leave it empty to give one later; the account cannot sign in until it has one or an SSH key.',
    signal: view.signal,
  });
  const choseConsole = { on: true };
  signIn.input.addEventListener('change', () => { choseConsole.on = signIn.input.checked; });
  /** What each kind shows: an administrator can always sign in to the console, so the switch says so and stays on, and a managed account never does. */
  function showKind() {
    const chosen = kind.value();
    signIn.input.checked = chosen === 'administrator' ? true : choseConsole.on;
    signIn.input.disabled = chosen === 'administrator';
    signIn.element.hidden = chosen === 'managed';
    managers.element.hidden = chosen !== 'managed';
    preset.element.hidden = chosen !== 'managed';
    // A managed account's managers set its rules; an end date and the mark are for the other kinds.
    ends.element.hidden = chosen === 'managed';
    change.element.hidden = chosen === 'managed';
  }
  showKind();

  /** What the fields say now, for the command shown under them: the password is not in it. */
  const shownCall = () => {
    const typed = name.input.value.trim();
    if (nameProblem(typed, taken) !== '') return null;
    const hasPassword = password.element.querySelector('input').value !== '';
    const fullName = full.input.value.trim();
    if (kind.value() === 'managed') {
      const chosen = managers.values();
      if (managersProblem(chosen) !== '') return null;
      return {
        action: 'accounts.add-managed',
        args: showAddManagedArgs({
          name: typed, fullName, managers: chosen, preset: preset.value(), hasPassword,
        }),
      };
    }
    return {
      action: 'accounts.add',
      args: showAddArgs({
        name: typed,
        fullName,
        admin: kind.value() === 'administrator',
        hasPassword,
        expires: dayProblem(ends.input.value.trim()) === '' ? ends.input.value.trim() : '',
        changePassword: change.input.checked,
      }),
    };
  };

  /** Makes the account the fields describe and gives how it went: `ok`. */
  async function make(confirm, errors, typed, secret) {
    const fullName = full.input.value.trim();
    const where = {
      slot: errors, fields: { name: name.input, full_name: full.input, expires: ends.input },
    };
    if (kind.value() === 'managed') {
      const args = addManagedArgs({
        name: typed, fullName, managers: managers.values(), preset: preset.value(), password: secret,
      });
      return view.api.run('accounts.add-managed', args, {
        button: confirm,
        words: { unlock: 'add a managed account', running: 'Adding the account', done: `${typed} is added.` },
        where,
      });
    }
    const wanted = {
      name: typed,
      fullName,
      admin: kind.value() === 'administrator',
      password: secret,
      expires: ends.input.value.trim(),
      changePassword: change.input.checked,
    };
    return view.api.run('accounts.add', addArgs(wanted), {
      button: confirm,
      words: { unlock: 'add an account', running: 'Adding the account', done: `${typed} is added.` },
      where,
    });
  }

  let made = null;
  await openForm(view, {
    title: 'Add an account',
    icon: 'accounts',
    lead: ['Each person who uses this server signs in as themselves, so that what they do is theirs.'],
    fields: [name.element, full.element, kind.element, signIn.element, managers.element, preset.element, password.element, ends.element, change.element],
    label: 'Add',
    command: shownCall,
    async submit(confirm, errors) {
      const typed = name.input.value.trim();
      const fault = nameProblem(typed, taken);
      if (fault !== '') {
        name.fault(fault);
        return false;
      }
      const fullFault = fullNameProblem(full.input.value.trim());
      if (fullFault !== '') {
        full.fault(fullFault);
        return false;
      }
      const typedDay = ends.input.value.trim();
      const dayFault = kind.value() !== 'managed' && typedDay !== '' ? dayProblem(typedDay, todayIn(view.time.zone)) : '';
      if (dayFault !== '') {
        ends.fault(dayFault);
        return false;
      }
      const managerFault = kind.value() === 'managed' ? managersProblem(managers.values()) : '';
      if (managerFault !== '') {
        managers.fault(managerFault);
        return false;
      }
      const secret = password.take();
      if (secret === null) return false;
      const done = await make(confirm, errors, typed, secret);
      if (!done.ok) return false;
      made = typed;
      if (kind.value() === 'standard') {
        const call = rightsCall({ name: typed, console: signIn.input.checked });
        const set = await view.api.run(call.action, call.args, { words: { unlock: `change whether ${typed} can sign in to Dukovo Admin`, done: 'Saved.' } });
        if (!set.ok) view.notice(`${typed} was added, but not given the console right asked for. Change it on the account's page.`, { kind: 'warn' });
      }
      return true;
    },
  });
  if (made === null) return null;
  if (kind.value() === 'managed') return made;

  await openAddKey(view, {
    name: made,
    own: false,
    title: `Add an SSH key for ${made}`,
    lead: [`${made} is added. If they sign in over SSH, add the key that goes with theirs now; it can be done later on their page.`],
    cancel: 'Not now',
  });
  return made;
}
