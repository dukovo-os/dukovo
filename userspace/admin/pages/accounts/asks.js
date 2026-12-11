// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Asks of the Accounts page (ADRs 1111 and 1113): what managed people ask
// for, more time or an app, with those that wait first and a Yes and a No
// on each. An answer is an administrator's, as the managers' is: a person who
// is not root types their password for it at a terminal, and the console runs
// it as root for an unlocked administrator.

import { h } from '../../dom.js';
import { answerCall } from './model.js';

/** One ask's row of the table. `answer(row, yes, button)` is called when Yes or No is pressed. */
function rowOf(row, answer) {
  const press = (yes) => {
    const one = h('button', {
      class: yes ? 'btn small default' : 'btn small',
      type: 'button',
      'data-action': yes ? 'ask-yes' : 'ask-no',
      'aria-label': `Say ${yes ? 'yes' : 'no'} to ${row.account}: ${row.title}`,
    }, yes ? 'Yes' : 'No');
    one.addEventListener('click', () => answer(row, yes, one));
    return one;
  };
  return h('tr', { class: row.waiting ? 'sel' : null },
    h('td', { 'data-label': 'Account' }, h('b', {}, row.account)),
    h('td', { 'data-label': 'Asks for' }, row.title, row.detail && h('small', {}, row.detail)),
    h('td', { 'data-label': 'Asked' }, row.asked),
    h('td', { 'data-label': 'Answer' }, row.waiting ? h('div', { class: 'btns' }, press(true), press(false)) : row.state));
}

/**
 * The section "Asks". `rows` are `askRows`' (waiting first); `answer` is
 * called with the row, whether it is a yes, and the button pressed.
 */
export function asksSection({ rows, answer }) {
  const waiting = rows.filter((row) => row.waiting).length;
  return h('section', { class: 'acc-section acc-asks', id: 'asks', 'aria-labelledby': 'acc-asks-h' },
    h('h3', { id: 'acc-asks-h' }, waiting > 0 ? `Asks · ${waiting} waiting` : 'Asks'),
    rows.length === 0
      ? h('p', { class: 'muted' }, 'No one has asked for anything. A managed person asks for more time, or for an app their rules make them ask for, and it shows here.')
      : h('div', { class: 'tbl-box' },
        h('table', { class: 'tbl stack' },
          h('caption', { class: 'sr-only' }, 'Asks of managed people: waiting first'),
          h('thead', {}, h('tr', {}, ['Account', 'Asks for', 'Asked', 'Answer'].map((title) => h('th', { scope: 'col' }, title)))),
          h('tbody', {}, rows.map((row) => rowOf(row, answer))))));
}

/** Answers the ask of `row` with `yes`, and gives whether it was done. */
export async function answerAsk(view, row, yes, button) {
  const call = answerCall({ id: row.id, yes });
  const done = await view.api.run(call.action, call.args, {
    button, words: { unlock: 'answer an ask', done: yes ? `Said yes to ${row.account}.` : `Said no to ${row.account}.` },
  });
  return done.ok;
}
