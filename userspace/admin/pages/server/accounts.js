// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The BMC accounts card, shown while the console is unlocked: the warning for
// an account that still has the maker's password, the accounts with what they
// may do, Change password and Turn off or on for each, and Add an account.
// A password is typed in lib/secret-field.js's field and goes only in the
// body of the action's own call (ADR 0561); it is never kept. What the card
// says is accounts-model.js's.

import { h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { stable } from '../../lib/redraw.js';
import { makeSecretField } from '../../lib/secret-field.js';
import { banner, button, makeCard, textField } from './cards.js';
import {
  accountRows, checkNew, factoryWarning, LOCKED_NOTE, MAY_CHOICES, NAME_RULE, NOTE, passwordProblem, SHOWN_UNLOCKED,
} from './accounts-model.js';

const ADD = 'hardware.bmc-user-add';
const PASSWORD = 'hardware.bmc-user-password';

/** The card, drawn from `ctx` (see page.js). Gives `{element, errors, draw, openAdd, openPassword}`. */
export function makeAccounts(ctx) {
  const { view } = ctx;
  const card = makeCard('accounts', 'BMC accounts');
  const set = stable(card.body);

  const toggle = (row) => button(row.on ? 'Turn off' : 'Turn on', (one) => ctx.change(row.on ? 'hardware.bmc-user-off' : 'hardware.bmc-user-on', { name: row.name }, {
    button: one,
    where: { slot: card.errors },
    words: row.on
      ? { unlock: `turn off the BMC account ${row.name}`, running: `Turning off ${row.name}`, busy: 'Turning off…', done: `${row.name} is turned off.` }
      : { unlock: `turn on the BMC account ${row.name}`, running: `Turning on ${row.name}`, busy: 'Turning on…', done: `${row.name} is turned on.` },
  }, ['admin']), 'link small', `toggle:${row.name}`);

  function draw() {
    const { users } = ctx.data;
    card.head(null, SHOWN_UNLOCKED);
    if (users === null) {
      set(['locked'], () => h('p', { class: 'muted' }, LOCKED_NOTE));
      return;
    }
    const warning = factoryWarning(users);
    const rows = accountRows(users);
    set([warning, rows], () => [
      warning && banner('warn', warning.lead, warning.rest, h('div', { class: 'btns' }, button(`Change ${warning.first}'s password…`, () => openPassword(warning.first), 'small default', 'factory'))),
      rows.length === 0
        ? h('p', { class: 'muted' }, 'The BMC has no accounts on its network channel.')
        : h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
          h('caption', { class: 'sr-only' }, 'Accounts on the BMC'),
          h('thead', {}, h('tr', {}, ['Name', 'May', 'State'].map((name) => h('th', { scope: 'col' }, name)), h('th', { scope: 'col' }, h('span', { class: 'sr-only' }, 'Actions')))),
          h('tbody', {}, rows.map((row) => h('tr', {},
            h('td', { 'data-label': 'Name' }, h('b', {}, row.name)),
            h('td', { 'data-label': 'May' }, row.may),
            h('td', { 'data-label': 'State' }, h('span', { class: `st ${row.tone}` }, row.state)),
            h('td', {}, h('div', { class: 'btns sv-rowbtns' }, button('Change password', () => openPassword(row.name), 'link small', `password:${row.name}`), toggle(row)))))))),
      h('div', { class: 'btns' }, button('Add an account…', () => openAdd(), '', 'add')),
      h('p', { class: 'hint' }, NOTE)]);
  }

  /** Asks for a password and gives it, or null when the person went away; `field` is the secret field. */
  async function openPassword(name) {
    const field = makeSecretField({ label: 'New password', confirm: true, hint: 'The BMC takes 1 to 20 letters, digits and signs.', signal: view.signal });
    await openFormDialog(view, {
      title: `Change the password of ${name}`,
      icon: 'info',
      lead: `${name} signs in to the BMC with it. The console sends it to the BMC and keeps nothing.`,
      fields: [field.element],
      label: 'Change the password',
      submit: async (one, slot) => {
        const typed = field.take();
        if (typed === null) return false;
        const problem = passwordProblem(typed);
        if (problem !== null) {
          field.fail({ id: null, title: problem, detail: '', fix: '', retryAfter: null });
          return false;
        }
        const result = await ctx.change(PASSWORD, { name, password: typed }, {
          button: one, where: { slot }, words: { unlock: `change the password of ${name}`, running: 'Changing the password', busy: 'Changing…', done: `The password of ${name} is changed.` },
        }, ['admin']);
        return result.ok;
      },
    });
    field.clear();
  }

  async function openAdd() {
    const name = textField('Name', { hint: NAME_RULE });
    const levels = MAY_CHOICES.map((choice, at) => h('label', { class: 'sv-choice' }, h('input', { type: 'radio', name: 'bmc-may', value: choice.value, checked: at === 0 }), choice.label, h('span', { class: 'hint' }, ` ${choice.hint}`)));
    const may = () => levels.map((one) => one.querySelector('input')).find((input) => input.checked)?.value ?? MAY_CHOICES[0].value;
    const field = makeSecretField({ label: 'Password', confirm: true, hint: 'The BMC takes 1 to 20 letters, digits and signs.', signal: view.signal });
    await openFormDialog(view, {
      title: 'Add a BMC account',
      icon: 'plus',
      lead: 'Someone who signs in to the BMC itself, at its address, with this name and password.',
      fields: [name.element, h('div', { class: 'field', role: 'radiogroup', 'aria-label': 'What the account may do' }, h('span', { class: 'label' }, 'May'), ...levels), field.element],
      label: 'Add the account',
      submit: async (one, slot) => {
        const found = checkNew(ctx.data.users, name.input.value, may());
        if (found.error) {
          name.fail(found.error);
          return false;
        }
        const typed = field.take();
        if (typed === null) return false;
        const problem = passwordProblem(typed);
        if (problem !== null) {
          field.fail({ id: null, title: problem, detail: '', fix: '', retryAfter: null });
          return false;
        }
        return (await ctx.change(ADD, { name: found.name, may: found.may, password: typed }, {
          button: one, where: { slot }, words: { unlock: 'add a BMC account', running: 'Adding the account', busy: 'Adding…', done: `${found.name} is added.` },
        }, ['admin'])).ok;
      },
    });
    field.clear();
  }

  return {
    element: card.element, errors: card.errors, draw, openAdd, openPassword,
  };
}
