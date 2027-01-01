// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What stands between a person and containers, in words: the unlock that the
// machine's take, and a Podman that is not installed (CTR-101) or that the
// account may not run (CTR-102). The list and the page of a container show
// the same.

import { h, icon } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';

/** The page of the Podman bundle, where it is installed. */
export const PODMAN_PAGE = '/apps/io.podman.podman';

/** Whether `error` says that Podman is not there for this owner. */
export const isPodmanError = (error) => error?.id === 'CTR-101' || error?.id === 'CTR-102';

/** Whether the machine's containers may be read now by `session`. */
export const mayReadMachine = (session) => session.admin === true && isUnlocked();

/** The words and the way out for a CTR-101 or CTR-102 `error`, about the containers of `whose`: 'mine' or 'machine'. */
export function podmanWords(error, view, whose) {
  const { session } = view;
  if (error.id === 'CTR-101') {
    return h('div', { class: 'ct-podman' },
      h('p', {}, 'Podman is not installed for everyone on this machine, so there are no containers to show.'),
      h('p', {}, session.admin
        ? h('a', { class: 'btn small default', href: PODMAN_PAGE }, 'Install Podman')
        : 'An administrator can install it on the Apps page.'));
  }
  const machine = whose === 'machine';
  const sentence = `Podman needs your permission before it first runs with ${machine ? 'the machine\'s' : 'your'} access.`;
  // Root's access is an administrator's to give.
  if (machine && !session.admin) return h('div', { class: 'ct-podman' }, h('p', {}, 'An administrator has not yet let Podman run with the machine\'s access.'));
  const button = h('button', { class: 'btn small default', type: 'button', 'data-focus': `allow:${whose}` }, 'Allow Podman…');
  button.addEventListener('click', async () => {
    const { askPermission } = await import('../../permission.js');
    const asked = { whose, id: 'io.podman.podman', permission: 'runs-with-your-access', name: 'Podman' };
    if (await askPermission(view, asked)) {
      const here = globalThis.location;
      view.go(here ? `${here.pathname}${here.search}` : view.path, { replace: true });
    }
  });
  return h('div', { class: 'ct-podman' }, h('p', {}, sentence), button);
}

/** The line that stands for the machine's containers while the console is locked, with the button that unlocks it. */
export function lockedWords(view, what = 'the machine\'s containers') {
  const button = h('button', { class: 'btn small default', type: 'button', 'data-focus': 'unlock' }, 'Unlock');
  button.addEventListener('click', () => askToUnlock(view.session, `see ${what}`));
  return h('p', { class: 'ct-locked' }, icon('lock'), h('span', {}, `Unlock to see ${what}.`), button);
}
