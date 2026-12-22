// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The question before a network, a volume or a secret is removed, with the
// command it runs, and the button of a table's row that asks it.

import { h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { actionId } from './model.js';

/**
 * Asks, and removes: `verb` with `args`, for `owner`, of the thing called
 * `name`. `lead` says what is lost. Gives whether it was removed.
 */
export function askRemove(view, {
  owner, verb, args, name, lead,
}) {
  const action = actionId(owner, verb);
  return openFormDialog(view, {
    title: `Remove ${name}?`,
    icon: 'warn',
    lead,
    label: 'Remove',
    danger: true,
    command: { action, args },
    async submit(button, slot) {
      const result = await view.api.run(action, args, {
        button, where: { slot }, words: { unlock: `remove ${name}`, running: `Removing ${name}`, done: `${name} is removed.` },
      });
      return result.ok;
    },
  });
}

/** The Remove button of the row of `name`; `id` keeps the focus on it over a new read. */
export const removeButton = (id, name, press, attributes = {}) => h('button', {
  id, class: 'btn small danger', type: 'button', 'aria-label': `Remove ${name}`, onclick: press, ...attributes,
}, 'Remove');

// The columns of numbers, whose headings stand over the numbers.
const NUMBERS = new Set(['Size', 'Containers']);

/** A table of `rows` under the headings `titles`, the last column holding each row's buttons. */
export const table = (titles, rows) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('thead', {}, h('tr', {}, titles.map((title) => h('th', { scope: 'col', class: NUMBERS.has(title) ? 'num' : null }, title)), h('th', { scope: 'col' }, h('span', { class: 'sr-only' }, 'Actions')))),
  h('tbody', {}, rows)));
