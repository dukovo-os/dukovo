// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What stands between a person and containers, in words: the unlock that the
// machine's take, and a Podman that is not installed (CTR-101) or that the
// account may not run (CTR-102). The list and the page of a container show
// the same.

import { h, icon } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { copyBox } from '../services/cards.js';

/** The command that lets an account run Podman; it is asked at the machine's own console alone. */
export const GRANT_COMMAND = 'bundle grant io.podman.podman runs-with-your-access';

/** The page of the Podman bundle, where it is installed. */
export const PODMAN_PAGE = '/apps/io.podman.podman';

/** Whether `error` says that Podman is not there for this owner. */
export const isPodmanError = (error) => error?.id === 'CTR-101' || error?.id === 'CTR-102';

/** Whether the machine's containers may be read now by `session`. */
export const mayReadMachine = (session) => session.admin === true && isUnlocked();

/** The words and the way out for a CTR-101 or CTR-102 `error`, for `session`. */
export function podmanWords(error, session) {
  if (error.id === 'CTR-101') {
    return h('div', { class: 'ct-podman' },
      h('p', {}, 'Podman is not installed for everyone on this machine, so there are no containers to show.'),
      h('p', {}, session.admin
        ? h('a', { class: 'btn small default', href: PODMAN_PAGE }, 'Install Podman')
        : 'An administrator can install it on the Apps page.'));
  }
  return h('div', { class: 'ct-podman' },
    h('p', {}, 'This account is not allowed to run Podman with its access yet. The question is asked only at the machine\'s own console: sign in there and run this once.'),
    copyBox(GRANT_COMMAND, 'At the machine\'s own console'));
}

/** The line that stands for the machine's containers while the console is locked, with the button that unlocks it. */
export function lockedWords(view, what = 'the machine\'s containers') {
  const button = h('button', { class: 'btn small default', type: 'button', 'data-focus': 'unlock' }, 'Unlock');
  button.addEventListener('click', () => askToUnlock(view.session, `see ${what}`));
  return h('p', { class: 'ct-locked' }, icon('lock'), h('span', {}, `Unlock to see ${what}.`), button);
}
