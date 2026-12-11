// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The rows of one account that are changed in place (design 7.5 and 7.6): the
// full name, the groups, the right to administer and to sign in to the
// console, the password and the shell, and for another account the last day
// and the mark that has its person choose a new password at the next
// sign-in (ADR 1115). On the person's own account the
// administrator right and the console are told and not switched: the
// console never takes away what the person is using (ADM-136), and says where
// it is done instead.

import { h } from '../../dom.js';
import { passwordWords } from '../../lib/account-model.js';
import {
  changedWords, endsWords, expiresCall, markCall, nameCall, passwordCall, rightsCall, SELF, showPasswordArgs, todayIn,
} from './model.js';
import { openForm } from './open.js';
import { rowSwitch } from './switch.js';

/** One row of the list: `label` and what it says. */
const row = (label, ...content) => [h('dt', {}, label), h('dd', {}, ...content)];

/** A button with `words` that calls `ask` when pressed; `label` is its name when the words alone do not say what it changes. */
function button(words, ask, label, action) {
  const one = h('button', {
    class: 'btn small', type: 'button', 'aria-label': label, 'data-action': action,
  }, words);
  one.addEventListener('click', ask);
  return one;
}

/** The full name's dialog. */
function changeName({ view, own, name, account, reload }) {
  return async () => {
    const [{ textField }, { fullNameProblem }] = await Promise.all([import('./fields.js'), import('./typed-model.js')]);
    const field = textField({ label: 'Full name', value: account.full_name ?? '', hint: 'As the person wants it written. It can be empty.' });
    const done = await openForm(view, {
      title: own ? 'Change your full name' : `Change the full name of ${name}`,
      icon: 'accounts',
      lead: [own ? 'Your full name is how others see you next to your account name.' : `${name}'s full name is shown next to the account name.`],
      fields: [field.element],
      label: 'Save',
      command: () => nameCall({ own, name, fullName: field.input.value.trim() }),
      async submit(confirm, errors) {
        const typed = field.input.value.trim();
        const problem = fullNameProblem(typed);
        if (problem !== '') {
          field.fault(problem);
          return false;
        }
        const call = nameCall({ own, name, fullName: typed });
        return (await view.api.run(call.action, call.args, {
          button: confirm, words: { unlock: `change the full name of ${name}`, done: 'The full name is saved.' }, where: { slot: errors, fields: { full_name: field.input } },
        })).ok;
      },
    });
    if (done) reload();
  };
}

/** The password's dialog: the person's own asks for the one they have, another's does not. */
function changePassword({ view, own, name, reload }) {
  return async () => {
    const { makeSecretField } = await import('../../lib/secret-field.js');
    const current = own ? makeSecretField({ label: 'Current password', kind: 'current', signal: view.signal }) : null;
    const next = makeSecretField({ label: 'New password', kind: 'password', confirm: true, signal: view.signal });
    const done = await openForm(view, {
      title: own ? 'Change your password' : `Change the password of ${name}`,
      icon: 'key',
      lead: own
        ? ['The new password is used from the next sign-in. Your other sessions stay signed in.']
        : [`${name} is not told the new password: give it to them yourself.`],
      fields: [current?.element, next.element].filter(Boolean),
      label: 'Change the password',
      command: showPasswordArgs({ own, name }),
      async submit(confirm, errors) {
        // The new one is taken first: two that differ leave both typed, for the person to put right.
        const password = next.take();
        if (password === null) return false;
        const had = current ? current.take() : '';
        if (had === null) return false;
        const call = passwordCall({
          own, name, current: had, password,
        });
        return (await view.api.run(call.action, call.args, {
          button: confirm, words: { unlock: `change the password of ${own ? 'your account' : name}`, done: 'The password is changed.' }, where: { slot: errors },
        })).ok;
      },
    });
    if (done) reload();
  };
}

/** What the dialog of the last day says when the day typed is past, which ends the account at once. */
export const ENDS_AT_ONCE = 'That day is past: the account ends at once, and what it runs stops now.';

/** The last day's dialog: a day, or nothing for an account that does not end. */
function changeEnds({ view, name, endsDay, reload }) {
  return async () => {
    const [{ textField }, { dayProblem }] = await Promise.all([import('./fields.js'), import('./typed-model.js')]);
    const field = textField({
      label: 'Last day',
      mono: true,
      value: endsDay ?? '',
      placeholder: '2027-06-30',
      hint: 'The last day the account can be used, written as 2027-06-30. Leave it empty for no end.',
    });
    const warning = h('div', { class: 'banner warn', role: 'status' }, h('div', {}, h('p', {}, ENDS_AT_ONCE)));
    warning.hidden = true;
    /** Whether the day typed is a real day that is past. */
    const past = () => {
      const typed = field.input.value.trim();
      return typed !== '' && dayProblem(typed) === '' && typed < todayIn(view.time.zone);
    };
    field.input.addEventListener('input', () => { warning.hidden = !past(); });
    const callOf = () => {
      const typed = field.input.value.trim();
      return typed === '' || dayProblem(typed) === '' ? expiresCall({ name, expires: typed }) : null;
    };
    const done = await openForm(view, {
      title: `Change when ${name} ends`,
      icon: 'accounts',
      lead: [`After its last day ${name}'s account is like a disabled one: nothing signs in to it. It does not end before then.`],
      fields: [field.element, warning],
      label: 'Save',
      command: callOf,
      async submit(confirm, errors) {
        const typed = field.input.value.trim();
        const problem = typed === '' ? '' : dayProblem(typed);
        if (problem !== '') {
          field.fault(problem);
          return false;
        }
        const call = callOf();
        return (await view.api.run(call.action, call.args, {
          button: confirm,
          words: {
            unlock: `change when ${name} ends`, running: 'Saving', done: typed === '' ? `${name} does not end.` : 'The last day is saved.',
          },
          where: { slot: errors, fields: { expires: field.input } },
        })).ok;
      },
    });
    if (done) reload();
  };
}

/** The switch that asks for a new password at the next sign-in, which an administrator sets for another account. */
function markSwitch({ view, name, account, reload }) {
  return rowSwitch({
    label: 'Ask for a new password at next sign-in',
    on: account.change_password === true,
    action: 'change-password',
    async toggle(switchButton) {
      const call = markCall({ name, on: account.change_password !== true });
      const done = await view.api.run(call.action, call.args, {
        button: switchButton, words: { unlock: `change whether ${name} is asked for a new password`, busy: 'Saving…', done: 'Saved.' },
      });
      if (done.ok) reload();
    },
  });
}

/** The question before the administrator right is given or taken away. */
function askAdmin({ view, name, reload }, on) {
  return async (switchButton) => {
    const call = rightsCall({ name, admin: on });
    const done = await openForm(view, {
      title: on ? `Make ${name} an administrator?` : `Take away ${name}'s administrator right?`,
      icon: on ? 'info' : 'warn',
      lead: on
        ? [`${name} can change everything on this server once they unlock the console, and run commands as root with elevate. Give this to a person you trust with the whole machine.`]
        : [`${name} keeps the account and its files, and can no longer change the server's settings. A server always keeps one administrator: if this is the last, it is refused.`],
      label: on ? 'Make administrator' : 'Take it away',
      danger: !on,
      command: call,
      submit: async (confirm, errors) => (await view.api.run(call.action, call.args, {
        button: confirm, words: { unlock: `${on ? 'give' : 'take away'} ${name}'s administrator right`, done: 'Saved.' }, where: { slot: errors },
      })).ok,
    });
    if (done) reload();
    else switchButton.focus();
  };
}

/** The switch for the console, for an account that is not an administrator's. */
function consoleSwitch({ view, name, account, reload }) {
  const fixed = account.admin === true;
  return rowSwitch({
    label: 'Can sign in to Dukovo Admin',
    on: fixed || account.console === true,
    fixed,
    why: fixed ? 'An administrator can always sign in to Dukovo Admin.' : null,
    action: 'console',
    async toggle(switchButton) {
      const call = rightsCall({ name, console: account.console !== true });
      const done = await view.api.run(call.action, call.args, {
        button: switchButton, words: { unlock: `change whether ${name} can sign in to Dukovo Admin`, busy: 'Saving…', done: 'Saved.' },
      });
      if (done.ok) reload();
    },
  });
}

/** What the row of the administrator right says on the account in use, which the console does not change. */
const selfNote = () => h('div', { class: 'small muted' }, `The console does not take this away from the account you are signed in with. ${SELF.words} `, h('code', {}, SELF.command), '.');

/**
 * The rows of the account, each as `[dt, dd]` for a `dl`: `{name, groups,
 * admin, console, password, shell}`. `ctx` is `{view, kind, own, name,
 * account, reload}` with `kind` `own` or `full`.
 */
export function accountRows(ctx) {
  const {
    view, kind, own, name, account,
  } = ctx;
  const full = kind === 'full';
  // A managed account is never an administrator's and never signs in to the console: authd refuses both.
  const managed = account.managed === true;
  const password = passwordWords(account);
  const changed = changedWords(account, view.time.zone);
  // authd tells an administrator, and the account itself, when it ends; the rows are not there when it does not.
  const ends = full ? endsWords(account, view.time.zone) : null;
  const groups = account.groups ?? [];
  return {
    name: row('Full name', account.full_name ? account.full_name : h('span', { class: 'muted' }, 'None'), ' ',
      button('Change', changeName(ctx), own ? 'Change your full name' : `Change the full name of ${name}`, 'full-name')),
    groups: row('Groups', groups.map((group) => h('span', { class: 'acc-chip' }, group)), groups.length === 0 && h('span', { class: 'muted' }, 'None')),
    admin: row('Administrator', full && !managed
      ? rowSwitch({
        label: 'Administrator', on: account.admin === true, action: 'admin', toggle: askAdmin(ctx, account.admin !== true),
      })
      : [account.admin ? 'Yes' : 'No', account.admin && selfNote(), managed && h('div', { class: 'small muted' }, 'A managed account is never an administrator\'s.')]),
    console: row('Console', full && !managed
      ? consoleSwitch(ctx)
      : (account.admin || account.console ? 'Can sign in to Dukovo Admin' : 'Cannot sign in to Dukovo Admin')),
    password: row('Password',
      password && [password, ' '],
      button('Change…', changePassword(ctx), own ? 'Change your password' : `Change the password of ${name}`, 'password'),
      h('div', { class: 'small muted' }, 'It does not expire on a schedule: it is changed when its person chooses to, or when an administrator asks for it.')),
    changed: changed === null ? [] : row('Password last changed', changed),
    ends: ends === null ? [] : row('Ends',
      ends.ended ? [h('span', { class: 'pill warn' }, 'Ended'), ' ', ends.words] : ends.words, ' ',
      button('Change…', changeEnds({ ...ctx, endsDay: account.expires ?? null }), `Change when ${name} ends`, 'ends'),
      ends.ended && h('div', { class: 'small muted' }, 'Nothing signs in to the account.')),
    mark: ends === null ? [] : row('New password', markSwitch(ctx),
      h('div', { class: 'small muted' }, 'It is asked for before anything else, and the mark is taken off once the person has chosen one.')),
    shell: row('Shell', h('span', { class: 'mono' }, account.shell || 'None')),
  };
}
