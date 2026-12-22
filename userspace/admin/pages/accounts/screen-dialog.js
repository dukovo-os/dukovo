// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs of the sign-in screen's section and of the Guest: the settings
// in a form, and the question that comes before a guest session that runs is
// ended. Each resolves with whether a change was made. Read when one is
// opened.

import { h, uniqueId } from '../../dom.js';
import { formSwitch, textField } from './fields.js';
import { openForm } from './open.js';
import {
  guestCall, guestEndLead, LOCK_MINUTES_MAX, lockProblem, savedWords, screenCall,
} from './screen-model.js';

/** The minutes that `seconds` of idle time is, as the field holds them: empty for none, and for a time that is not whole minutes, rounded up. */
const minutesOf = (seconds) => (Number.isFinite(seconds) && seconds > 0 ? String(Math.ceil(seconds / 60)) : '');

/**
 * Opens the dialog of the sign-in screen's settings. `settings` is what
 * `session settings --json` says now; `accounts` are the accounts, for the
 * one that signs in at start.
 */
export async function openScreen(view, { settings, accounts }) {
  const show = formSwitch({
    label: 'Show the people',
    hint: 'A tile for each person. Off, the screen asks for a name and says nothing about whether the name exists.',
    on: settings.show_people !== false,
  });
  const admins = formSwitch({
    label: 'Only administrators shut down and restart from here',
    hint: 'Off, anyone at the sign-in screen can. On, it asks for an administrator\'s name and password first.',
    on: settings.power_at_sign_in === 'administrators',
  });
  const choiceId = uniqueId('acc-auto');
  const choice = h('select', { id: choiceId, class: 'input' },
    h('option', { value: '' }, 'No one'),
    ...accounts.filter((one) => one.name !== 'guest').map((one) => h('option', { value: one.name }, one.name)));
  choice.value = settings.auto_sign_in ?? '';
  const auto = h('div', { class: 'field' },
    h('label', { for: choiceId }, 'Signs in when the computer starts'),
    choice,
    h('span', { class: 'hint' }, 'This person signs in with no password, so choose one only for a computer that is in a place you trust.'));
  const lock = textField({
    label: 'Lock a session after, in minutes',
    mono: true,
    value: minutesOf(settings.lock_after_most),
    hint: `Whatever each person chose, a session locks after at most this long without input. From 1 to ${LOCK_MINUTES_MAX}. Empty leaves it to each person.`,
  });
  const wanted = () => ({
    showPeople: show.input.checked, adminsOnly: admins.input.checked, autoSignIn: choice.value, lockMinutes: lock.input.value,
  });
  return openForm(view, {
    title: 'Sign-in screen',
    icon: 'info',
    lead: ['What the screen shows before anyone has signed in. The people it shows and who signs in by themselves change the next time the computer starts.'],
    fields: [show.element, admins.element, auto, lock.element],
    label: 'Save',
    command: () => (lockProblem(lock.input.value) === '' ? screenCall(settings, wanted()) : null),
    async submit(confirm, errors) {
      const fault = lockProblem(lock.input.value);
      if (fault !== '') {
        lock.fault(fault);
        return false;
      }
      const call = screenCall(settings, wanted());
      if (call === null) {
        view.notice('The sign-in screen is set so already.', { kind: 'ok' });
        return true;
      }
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: { unlock: 'change the sign-in screen', running: 'Saving', done: savedWords(call.args) },
        where: { slot: errors, fields: { lock_after_most: lock.input } },
      });
      return done.ok;
    },
  });
}

/**
 * Asks before the guest is turned off while a guest session runs
 * (`running` is its number), and turns it off with that session ended.
 */
export async function openGuestOff(view, { running }) {
  return openForm(view, {
    title: 'Turn the guest off and end its session?',
    icon: 'warn',
    lead: guestEndLead(running),
    label: 'End it and turn off',
    danger: true,
    command: guestCall(false, { now: true }),
    async submit(confirm, errors) {
      const call = guestCall(false, { now: true });
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        words: { unlock: 'turn the guest off', running: 'Turning the guest off', done: 'The guest is off.' },
        where: { slot: errors },
      });
      return done.ok;
    },
  });
}
