// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Password policy card of the Accounts page (ADR 1116): whether the
// policy is on and what it asks, with the reason for it, for an
// administrator. A locked administrator reads it; the change is made after
// unlocking, in a dialog of its own. The policy is read from
// `accounts.password-policy`, which anyone may read, since the file is public.

import { h } from '../../dom.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { policyWords } from './model.js';

/** Why a policy is what it is, from NIST SP 800-63B-4: what the card says under its state. */
export const WHY = 'NIST SP 800-63B-4 says that length matters most, and that a list of common passwords stops the ones that are tried first; it asks for no changes on a schedule, and the policy forces none.';

/**
 * The card "Password policy". `policy` is `user policy --json`'s answer;
 * `change` is null when the person may not change it, and otherwise
 * `change()` opens the dialog once the console is unlocked.
 */
export function policySection({ policy, change, session }) {
  const button = change !== null && h('button', {
    class: 'btn', type: 'button', 'data-action': 'policy-change',
  }, 'Change…');
  if (button) {
    button.addEventListener('click', async () => {
      if (isUnlocked() || await askToUnlock(session, 'change the password policy')) change();
    });
  }
  return h('section', { class: 'acc-section acc-policy-section', id: 'password-policy', 'aria-labelledby': 'acc-policy-h' },
    h('h3', { id: 'acc-policy-h' }, 'Password policy'),
    h('p', { 'data-part': 'policy' }, policyWords(policy)),
    h('p', { class: 'small muted' }, WHY),
    button);
}
