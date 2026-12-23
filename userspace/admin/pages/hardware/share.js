// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Sharing a hardware profile on the Hardware page (ADR 0750), for an
// administrator: the card that asks, until the machine shares or the person
// puts it off, and the profiles sent and waiting, each to be read and
// deleted. The dialog is share-dialog.js, read when it is first opened.
// Nothing of a profile is kept here: the text of one is in the page only
// while it is shown.

import {
  busy, fill, h, uniqueId,
} from '../../dom.js';
import { ask } from '../../shell/dialogs.js';
import { button, makeCard } from './cards.js';
import {
  CARD_TITLE, deletedWords, deleteWords, DISABLED_WORDS, offerWords, rowsOf, TITLE,
} from './share-model.js';

const LIST = '/api/1/hardware/profiles';

/**
 * Makes the two cards. `ctx` is the page's. `open` opens the dialog, and
 * `read` reads the profiles again.
 */
export function makeShare(ctx) {
  const { view } = ctx;
  // null until an answer is there; nothing is offered before then.
  let profiles = null;
  let latest = 0;
  // The text each shown row holds, by its ID, so that a redraw keeps it.
  const shown = new Map();

  const offerCard = makeCard('share', CARD_TITLE);
  const sentCard = makeCard('profiles', 'Sent profiles');
  for (const card of [offerCard, sentCard]) {
    card.element.classList.add('hw-wide');
    card.element.hidden = true;
  }
  const head = button(TITLE, () => open());

  const enabled = () => profiles?.enabled !== false;
  // The words the card that asks shows now, whose buttons keep the focus while they stand.
  let offered = null;

  /** Shows the card that asks, or hides it, with the focus on the page's heading when it was in the card. */
  function drawOffer() {
    const words = offerWords(profiles, view.prefs['profile-offer']);
    if (words === offered) return;
    offered = words;
    const focused = offerCard.element.contains(document.activeElement);
    offerCard.element.hidden = words === null;
    if (words === null) {
      if (focused) view.main.querySelector('h1')?.focus();
      return;
    }
    const see = button('See what would be sent', () => open(), 'default');
    const later = button('Not now', (one) => putOff(one, profiles.version));
    const never = button('Don\'t ask again', (one) => putOff(one, 'never'));
    fill(offerCard.body, h('p', {}, words), h('div', { class: 'btns' }, see, later, never));
  }

  /** Keeps `value` as how the person put the offer off, which hides the card. */
  async function putOff(one, value) {
    fill(offerCard.errors);
    try {
      await busy([one], () => view.setPrefs({ 'profile-offer': value }));
    } catch (error) {
      view.problem(error, { slot: offerCard.errors });
      return;
    }
    draw();
  }

  /** A row of the sent profiles: what it is, its two buttons, and its text when asked for. */
  function rowNode(row) {
    const id = uniqueId('hw-profile');
    const pre = h('pre', { class: 'hw-share-text', id, tabindex: '0', 'aria-label': `The text of the profile, ${row.words}`, hidden: true });
    const showText = h('button', {
      class: 'btn small', type: 'button', 'aria-expanded': 'false', 'aria-controls': id, 'aria-label': `Show the text: ${row.words}`,
    }, 'Show the text');
    const place = (text) => {
      pre.textContent = text ?? '';
      pre.hidden = text === null;
      showText.textContent = text === null ? 'Show the text' : 'Hide the text';
      showText.setAttribute('aria-expanded', String(text !== null));
      showText.setAttribute('aria-label', `${showText.textContent}: ${row.words}`);
    };
    place(shown.get(row.id) ?? null);
    showText.addEventListener('click', async () => {
      if (shown.delete(row.id)) {
        place(null);
        return;
      }
      fill(sentCard.errors);
      try {
        const answer = await busy([showText], () => view.api.post(`${LIST}/${row.id}/text`, {}));
        shown.set(row.id, answer.text);
        place(answer.text);
      } catch (error) {
        view.problem(error, { slot: sentCard.errors });
      }
    });
    const remove = h('button', {
      class: 'btn small', type: 'button', 'aria-label': `Delete the profile: ${row.words}`,
    }, 'Delete');
    remove.addEventListener('click', () => removeRow(row, remove));
    return h('li', {},
      h('div', { class: 'hw-share-row' },
        h('div', { class: 'hw-share-what' }, h('b', {}, row.words), h('small', {}, `ID ${row.id.slice(0, 8)}`), row.note && h('small', {}, row.note)),
        h('div', { class: 'btns' }, showText, remove)),
      pre);
  }

  async function removeRow(row, one) {
    const choice = await ask({
      title: 'Delete this profile?',
      words: deleteWords(row, profiles.server),
      iconName: 'warn',
      choices: [{ label: 'Keep', value: 'keep', kind: 'default', safe: true }, { label: 'Delete', value: 'delete', kind: 'danger' }],
    });
    if (choice !== 'delete') return;
    fill(sentCard.errors);
    const result = await view.api.run('hardware.profile-delete', { profile: row.id }, {
      button: one,
      where: { slot: sentCard.errors },
      words: {
        unlock: 'delete the profile', running: 'Deleting the profile', busy: 'Deleting…', done: deletedWords(row), unchanged: deletedWords(row),
      },
    });
    if (result.cancelled || result.busy) return;
    if (result.ok) shown.delete(row.id);
    // One that waits was tried once more, whatever came of it.
    await read({ keepError: !result.ok });
    sentCard.heading.focus();
  }

  function drawSent() {
    const rows = profiles ? rowsOf(profiles, view.time) : [];
    sentCard.element.hidden = rows.length === 0;
    fill(sentCard.body,
      !enabled() && h('p', {}, DISABLED_WORDS),
      h('ul', { class: 'hw-share-list' }, rows.map(rowNode)));
  }

  /** Draws the two cards, and hides every control that offers a profile where report.toml says that none goes out. */
  function draw() {
    drawOffer();
    drawSent();
    head.hidden = !enabled();
    for (const one of view.main.querySelectorAll('.hw-tell')) one.hidden = !enabled();
  }

  /** Reads the profiles; only the last read to ask is drawn. `keepError` leaves what the card says went wrong. */
  async function read({ keepError = false } = {}) {
    latest += 1;
    const mine = latest;
    let answer;
    try {
      answer = await view.api.get(LIST);
    } catch (error) {
      if (mine !== latest || view.signal.aborted || error?.name === 'AbortError') return;
      sentCard.element.hidden = false;
      view.problem(error, { slot: sentCard.errors });
      return;
    }
    if (mine !== latest || view.signal.aborted) return;
    profiles = answer;
    if (!keepError) fill(sentCard.errors);
    draw();
  }

  /** Opens the dialog; reads the profiles again once it closes, whatever was done in it. */
  async function open() {
    if (!enabled()) return;
    const { openShareDialog } = await import('./share-dialog.js');
    await openShareDialog(ctx);
    if (!view.signal.aborted) await read();
  }

  view.onPrefs(() => drawOffer());

  return {
    offer: offerCard.element, sent: sentCard.element, head, open, read, enabled,
  };
}
