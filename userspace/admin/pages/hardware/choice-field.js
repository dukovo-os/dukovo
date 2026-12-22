// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The field that the dialogs of the Sleep and Power use cards ask with: a
// label, a list to choose from and a hint.

import { h, uniqueId } from '../../dom.js';

/**
 * A field to choose from `choices`, `[value, words]`, that shows `now`
 * first. Gives `{element, value()}`, `value()` being the one chosen, as it
 * is in `choices`.
 */
export function choiceField(label, choices, now, hint = null) {
  const id = uniqueId('hw-choice');
  const select = h('select', { id, class: 'input', 'aria-describedby': hint ? `${id}-hint` : null },
    choices.map(([, words], at) => h('option', { value: String(at) }, words)));
  select.value = String(choices.findIndex(([value]) => value === now));
  return {
    element: h('div', { class: 'field' },
      h('label', { for: id }, label), select, hint && h('span', { id: `${id}-hint`, class: 'hint' }, hint)),
    value: () => choices[Number(select.value)][0],
  };
}
