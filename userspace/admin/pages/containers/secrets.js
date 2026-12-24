// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Secrets (/containers/secrets): the names of the secrets that `run` made,
// each with the container it was made for, and removing one. No value is
// ever read back. A container reads its secrets at every start, so removing
// one while its container is there says what that breaks.

import { h } from '../../dom.js';
import { addressOf, secondsOf } from './model.js';
import { ownedPage } from './owned.js';
import { askRemove, removeButton, table } from './remove.js';

export async function show(view) {
  let again;

  async function remove(owner, secret, there) {
    const done = await askRemove(view, {
      owner,
      verb: 'secret-remove',
      args: { secret: secret.name },
      name: secret.name,
      lead: [there
        ? `The container ${secret.container} is still there. It reads this secret at every start, so it does not start again without it.`
        : 'Its value is deleted. A container that names it does not start.'],
    });
    if (done) again();
  }

  again = await ownedPage(view, {
    title: 'Secrets',
    plural: 'secrets',
    reads: ['/secrets'],
    extras: [''],
    draw(owner, [secrets, containers]) {
      if (secrets.length === 0) {
        return h('p', { class: 'muted' }, 'There is no secret. Run a container with a value marked Secret, and it is kept here by name.');
      }
      const names = new Set((containers ?? []).map((one) => one.name));
      return [
        table(['Name', 'Made for', 'Made'], secrets.map((secret) => {
          const made = secondsOf(secret.created);
          // With the list not read, the container is taken to be there, which warns the more.
          const there = secret.container !== null && (containers === null || names.has(secret.container));
          return h('tr', {},
            h('td', { 'data-label': 'Name', class: 'mono' }, secret.name),
            h('td', { 'data-label': 'Made for' }, secret.container === null ? 'No container'
              : there ? h('a', { href: addressOf(owner, secret.container) }, secret.container)
                : `${secret.container}, which is gone`),
            h('td', { 'data-label': 'Made', title: made ? view.time.full(made) : null }, made ? view.time.when(made) : 'Not known'),
            h('td', { class: 'end' }, removeButton(`ct-secret-remove-${secret.name}`, secret.name, () => remove(owner, secret, there))));
        })),
        h('p', { class: 'small muted' }, 'A secret\'s value is never shown again after it is made.'),
      ];
    },
  });
}
