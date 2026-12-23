// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Volumes (/containers/volumes): the volumes of the person's own or of the
// machine's containers, with the size and use that `usage` measures, making
// one, removing one and removing every one that no container uses, which
// deletes data and so asks first.

import { h, icon } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { bytesWords, counted } from '../../lib/size-words.js';
import { actionId, secondsOf } from './model.js';
import { ownedPage } from './owned.js';
import { askRemove, removeButton, table } from './remove.js';

/** The dialog Make a volume. Gives whether one was made. */
function make(view, owner) {
  const name = h('input', {
    id: 'ct-volume-name', class: 'input', type: 'text', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', autofocus: true,
  });
  const action = actionId(owner, 'volume-create');
  return openFormDialog(view, {
    title: 'Make a volume',
    lead: ['A volume keeps a container\'s files apart from the container, so that they stay when it is removed.'],
    fields: [h('div', { class: 'field' }, h('label', { for: name.id }, 'Name'), name)],
    label: 'Make the volume',
    command: () => (name.value.trim() === '' ? null : { action, args: { volume: name.value.trim() } }),
    async submit(button, slot) {
      const volume = name.value.trim();
      const result = await view.api.run(action, { volume }, {
        button, where: { slot, fields: { volume: name } }, words: { unlock: `make the volume ${volume}`, running: `Making ${volume}`, done: `The volume ${volume} is made.` },
      });
      return result.ok;
    },
  });
}

export async function show(view) {
  let again;

  async function makeOne(owner) {
    if (await make(view, owner)) again();
  }

  async function remove(owner, name) {
    const done = await askRemove(view, {
      owner, verb: 'volume-remove', args: { volume: name }, name, lead: [`Everything in the volume ${name} is deleted, and it cannot be got back.`],
    });
    if (done) again();
  }

  async function prune(owner) {
    const action = actionId(owner, 'volume-prune');
    const done = await openFormDialog(view, {
      title: 'Remove unused volumes?',
      icon: 'warn',
      lead: ['Every volume that no container uses is removed, the ones you named too, with all the data in them. It cannot be got back.'],
      label: 'Delete them',
      danger: true,
      command: { action, args: {} },
      async submit(button, slot) {
        const result = await view.api.run(action, {}, {
          button, where: { slot }, words: { unlock: 'remove unused volumes', running: 'Removing unused volumes' },
        });
        return result.ok;
      },
    });
    if (done) again();
  }

  again = await ownedPage(view, {
    title: 'Volumes',
    plural: 'volumes',
    buttons: (current) => [h('button', { class: 'btn default', type: 'button', onclick: () => makeOne(current()) }, icon('plus'), 'Make a volume')],
    reads: ['/volumes'],
    extras: ['/usage'],
    draw(owner, [volumes, usage]) {
      if (volumes.length === 0) return h('p', { class: 'muted' }, 'There is no volume yet.');
      const uses = new Map((usage?.volumes ?? []).map((one) => [one.name, one]));
      return [
        table(['Name', 'Made', 'Size', 'Used by'], volumes.map((volume) => {
          const use = uses.get(volume.name);
          const made = secondsOf(volume.created);
          const used = use ? use.containers : null;
          return h('tr', {},
            h('td', { 'data-label': 'Name' }, h('b', {}, volume.name)),
            h('td', { 'data-label': 'Made', title: made ? view.time.full(made) : null }, made ? view.time.when(made) : 'Not known'),
            h('td', { 'data-label': 'Size', class: 'num' }, use ? bytesWords(use.size) : 'Not known'),
            h('td', { 'data-label': 'Used by' }, used === null ? 'Not known' : used === 0 ? 'Nothing' : counted(used, 'container')),
            h('td', { class: 'end' }, removeButton(`ct-volume-remove-${volume.name}`, volume.name, () => remove(owner, volume.name), used > 0 ? { disabled: true, title: 'A container uses it' } : {})));
        })),
        h('div', { class: 'btns' }, h('button', {
          id: 'ct-prune', class: 'btn small danger', type: 'button', onclick: () => prune(owner),
        }, 'Remove unused volumes')),
      ];
    },
  });
}
