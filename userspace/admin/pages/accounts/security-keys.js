// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// An account's security keys and smart cards (ADR 0990), which stand in for
// its password at the computer itself: each with what it is for and when it
// was last used, and Remove, which asks first. None is added here: the key is
// plugged into the computer and touched there, and the password is typed
// there. The page says with which command.

import { h } from '../../dom.js';
import { securityKeyWords } from '../../lib/account-model.js';
import { copyBox } from '../snapshots/copy-box.js';
import { securityKeyRemoveCall } from './model.js';
import { openForm } from './open.js';

/** The command that adds a key to the person's own account. */
const KEY_COMMAND = 'user key add --security-key';

/**
 * The section of security keys. `ctx` is `{view, own, name, securityKeys,
 * reload}`: `securityKeys` are `user show`'s, or null from a server that
 * gives none, which then has no section.
 */
export function securityKeysSection(ctx) {
  const {
    view, own, name, securityKeys, reload,
  } = ctx;
  if (!Array.isArray(securityKeys)) return null;

  async function remove(key, words) {
    const call = securityKeyRemoveCall({ own, name, number: key.number });
    const removed = await openForm(view, {
      title: `Remove \u201c${words.name}\u201d?`,
      icon: 'warn',
      lead: [
        own ? 'You can no longer sign in with it. Your password still works.' : `${name} can no longer sign in with it. Their password still works.`,
        h('p', { class: 'small muted' }, words.detail),
      ],
      label: 'Remove it',
      danger: true,
      command: call,
      submit: async (confirm, errors) => (await view.api.run(call.action, call.args, {
        button: confirm, words: { unlock: `remove \u201c${words.name}\u201d`, done: 'The security key is removed.' }, where: { slot: errors },
      })).ok,
    });
    if (removed) reload();
  }

  const rows = securityKeys.map((key) => {
    const words = securityKeyWords(key, view.time.zone);
    const button = h('button', { class: 'btn small', type: 'button', 'aria-label': `Remove the security key ${words.name}` }, 'Remove\u2026');
    button.addEventListener('click', () => remove(key, words));
    return h('tr', {}, h('td', {}, h('b', {}, words.name), h('small', {}, words.detail)), h('td', { class: 'end' }, button));
  });

  return h('section', { class: 'acc-section', id: 'security-keys', 'aria-labelledby': 'acc-security-keys-h' },
    h('h3', { id: 'acc-security-keys-h' }, 'Security keys and cards'),
    rows.length > 0
      ? h('div', { class: 'tbl-box' }, h('table', { class: 'tbl acc-mini' }, h('caption', { class: 'sr-only' }, 'Security keys and cards'), h('tbody', {}, rows)))
      : h('p', { class: 'muted' }, own ? 'You have no security key or smart card.' : `${name} has no security key or smart card.`),
    h('p', { class: 'small muted' }, 'With its PIN, each stands in for the password at the computer itself. They do not sign in to this console or over SSH.'),
    own && [
      h('p', { class: 'muted' }, 'To add one, plug it into the computer and run this in a terminal there:'),
      copyBox(KEY_COMMAND, 'The command that adds a security key'),
    ]);
}
