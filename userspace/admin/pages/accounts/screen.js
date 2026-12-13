// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The two sections of the Accounts page that are about the machine's sign-in
// screen (ADRs 1120 to 1127), for an administrator: the Guest, with a switch,
// and the Sign-in screen's settings, with the words of each and Change…. The
// commands are `session guest` and `session settings`; what each does is the
// console's actions `accounts.guest-set` and `accounts.sign-in-screen-set`.

import { h } from '../../dom.js';
import { GUEST_WORDS, screenRows } from './screen-model.js';
import { rowSwitch } from './switch.js';

/**
 * The section "Guest". `guest` is `{on, running}` (`guestOf`); `toggle(button)`
 * turns it on or off, and the page draws it again when it is done.
 */
export function guestSection({ guest, toggle }) {
  return h('section', { class: 'acc-section', id: 'guest', 'aria-labelledby': 'acc-guest-h' },
    h('h3', { id: 'acc-guest-h' }, 'Guest'),
    h('p', {}, GUEST_WORDS),
    rowSwitch({
      label: 'Guest', on: guest.on, action: 'guest', toggle,
    }),
    guest.on && guest.running !== null && guest.running !== false
      && h('p', { class: 'small muted', 'data-part': 'guest-running' }, `The guest is signed in now, at the screen (session ${guest.running}).`));
}

/**
 * The section "Sign-in screen". `settings` is `session settings --json`'s
 * answer, or null while it is not read (a locked console reads nothing of
 * it); `locked` says whether the console is locked, which is why;
 * `change()` opens the dialog once the console is unlocked.
 */
export function screenSection({ settings, locked, change }) {
  const button = h('button', { class: 'btn', type: 'button', 'data-action': 'screen-change' }, 'Change…');
  button.addEventListener('click', change);
  return h('section', { class: 'acc-section', id: 'sign-in-screen', 'aria-labelledby': 'acc-screen-h' },
    h('h3', { id: 'acc-screen-h' }, 'Sign-in screen'),
    settings === null
      ? h('p', { class: 'muted' }, locked
        ? 'Unlock to see what the sign-in screen shows and who may shut down from it.'
        : 'The sign-in screen\'s settings could not be read just now.')
      : h('dl', { class: 'rows', 'data-part': 'screen' }, screenRows(settings).flatMap(([label, words]) => [h('dt', {}, label), h('dd', {}, words)])),
    button);
}
