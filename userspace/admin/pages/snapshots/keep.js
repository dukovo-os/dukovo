// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// How long snapshots are kept, for an administrator: how many of the latest
// hours, days and weeks keep their newest snapshot. The page reads this file
// when the button is first pressed.

import {
  clearError, errorSlot, h, showError, uniqueId,
} from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { COUNTS, countArgs } from './form-model.js';

/** Opens the dialog for `settings`, what `snap list` says of snap.toml. Gives whether something changed. */
export function openKeep(view, { settings }) {
  const id = uniqueId('snap-keep');
  const inputs = Object.fromEntries(COUNTS.map(({ name, most }) => [name, h('input', {
    id: `${id}-${name}`, class: 'input', type: 'number', inputmode: 'numeric', min: '0', max: String(most), step: '1', value: String(settings[name]), 'aria-describedby': `${id}-${name}-hint`,
  })]));
  const slots = Object.fromEntries(COUNTS.map(({ name }) => [name, errorSlot(`${id}-${name}-error`)]));
  for (const { name } of COUNTS) inputs[name].addEventListener('input', () => clearError(slots[name], inputs[name]));
  const wanted = () => countArgs(Object.fromEntries(COUNTS.map(({ name }) => [name, inputs[name].value])), settings);
  return openFormDialog(view, {
    title: 'How long snapshots are kept',
    icon: 'snapshots',
    lead: 'A snapshot is made each hour in which something changed. Older ones are thinned out: these say how many of the latest hours, days and weeks keep their newest. One with a name is kept until someone deletes it.',
    fields: COUNTS.map(({ name, label, hint }) => h('div', { class: 'field' },
      h('label', { for: inputs[name].id }, label), inputs[name], h('span', { id: `${id}-${name}-hint`, class: 'hint' }, hint), slots[name])),
    label: 'Save',
    command: () => {
      const { args } = wanted();
      return args ? { action: 'snapshots.set', args } : null;
    },
    submit: async (button, slot) => {
      const { args, problems } = wanted();
      if (problems) {
        // The first is shown last, so that the focus lands on it.
        for (const [name, title] of Object.entries(problems).reverse()) showError(slots[name], { title }, inputs[name]);
        return false;
      }
      if (!args) return true;
      const done = await view.api.run('snapshots.set', args, {
        button, where: { slot, fields: inputs }, words: { unlock: 'change how long snapshots are kept', busy: 'Saving…', done: 'Saved. It holds from the next hour on.' },
      });
      return done.ok;
    },
  });
}
