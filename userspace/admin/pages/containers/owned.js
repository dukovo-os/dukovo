// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Images, Networks, Volumes and Secrets pages share: the choice
// between the person's own and the machine's, the machine's words while the
// console is locked, and reading again when a task ends or a change is made.
// The address holds the choice (`?owner=machine`).

import { h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { isUnlocked, onUnlockChange } from '../../unlock.js';
import { isPodmanError, lockedWords, podmanWords } from './gate.js';
import { OWNERS } from './model.js';
import { makeRereader } from './reread.js';

/** The least time between two reads that a task or a change asks for. */
const EVENT_GAP_MS = 2000;

/**
 * Draws a page of one of the things a person or the machine has. `plural` is
 * what it lists ("images"), `buttons(current)` the head's buttons, `current()`
 * giving the owner shown, and `draw(owner, answers, again)` the nodes for
 * what was read, `again` reading once more. `reads` are the addresses after
 * the owner's base that the page needs, and `extras` the ones it can do
 * without, whose answer is null when the read fails. `kept()` gives what else
 * the drawing uses.
 */
export async function ownedPage(view, {
  title, plural, buttons = () => [], reads, extras = [], kept = () => null, draw,
}) {
  const admin = view.session.admin === true;
  let owner = admin && view.query.get('owner') === 'machine' ? OWNERS.machine : OWNERS.mine;
  let latest = 0;
  let locked = null;

  // A read that fails says so here, apart from what an action says.
  const unread = h('div', {});
  const box = h('div', { class: 'ct-owned' });
  const set = stable(box);
  const choice = admin && h('div', { class: 'seg ct-seg', role: 'group', 'aria-label': 'Whose' },
    [OWNERS.mine, OWNERS.machine].map((one) => h('button', {
      type: 'button', 'data-owner': one.key, onclick: () => choose(one),
    }, one.words)));

  function markChoice() {
    for (const button of choice ? choice.querySelectorAll('button') : []) {
      const on = button.getAttribute('data-owner') === owner.key;
      button.classList.toggle('on', on);
      button.setAttribute('aria-pressed', String(on));
    }
  }

  // A button that needs a Podman the account may not run could only fail, so it goes until there is one.
  const headButtons = buttons(() => owner);
  const offer = (there) => headButtons.forEach((button) => { button.hidden = !there; });

  /** Reads what the page shows. Only the last read counts. */
  async function again() {
    latest += 1;
    const mine = latest;
    const asked = owner;
    locked = asked.admin && !isUnlocked();
    if (locked) {
      offer(true);
      set(['locked'], () => lockedWords(view, `the machine's ${plural}`));
      return;
    }
    try {
      const answers = await Promise.all([
        ...reads.map((path) => view.api.get(`${asked.base}${path}`)),
        ...extras.map((path) => view.api.get(`${asked.base}${path}`).catch(() => null)),
      ]);
      if (mine !== latest || view.signal.aborted) return;
      unread.replaceChildren();
      offer(true);
      // The key holds what is drawn from, so that a button in hand is replaced only when something changed.
      set([asked.key, answers, kept()], () => h('div', {}, draw(asked, answers, again)));
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      if (isPodmanError(error)) {
        offer(false);
        set([asked.key, error.id], () => podmanWords(error, view, asked.key));
        return;
      }
      set(null);
      view.problem(error, { slot: unread, retry: again, buttons: [h('button', { class: 'btn small', type: 'button', onclick: again }, 'Try again')] });
    }
  }

  function choose(next) {
    if (next === owner) return;
    owner = next;
    unread.replaceChildren();
    history.replaceState(null, '', next.admin ? `${view.path}?owner=machine` : view.path);
    markChoice();
    set(['reading', next.key], () => h('p', { class: 'muted', role: 'status' }, 'Reading…'));
    again();
  }

  view.head({
    title, crumbs: [{ title: 'Containers', path: '/containers' }], commands: true, buttons: headButtons,
  });
  markChoice();
  view.main.append(h('div', {}, choice, unread, box));
  set(['reading', owner.key], () => h('p', { class: 'muted', role: 'status' }, 'Reading…'));

  makeRereader(view, again, EVENT_GAP_MS);
  view.signal.addEventListener('abort', onUnlockChange(() => {
    if (owner.admin && locked === isUnlocked()) again();
  }), { once: true });
  await again();
  return again;
}
