// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Sleep card: what keeps the machine awake, its last sleep, when it
// goes to sleep by itself, Sleep now and Change, which each open a dialog
// (sleep-dialog.js, read then). The settings are an administrator's to
// read, whose console is unlocked. The page reads this file once its other
// cards are drawn.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { button } from './cards.js';
import {
  awakeLines, hasBattery, lastWords, LOCKED, NO_SCREENS, READER, settingsRows, UNREAD,
} from './sleep-model.js';

const STATUS = '/api/1/power/sleep';
const SETTINGS = '/api/1/power/sleep/settings';

/** The body of `card`, made by cards.js, drawn from `ctx` (see page.js). Gives `{read}`, which reads what it shows and draws it. */
export function makeSleep(ctx, card) {
  const { view } = ctx;
  const set = stable(card.body);
  let status = null;
  let settings = null;
  let latest = 0;

  const sleepNow = async () => {
    const { openSleep } = await import('./sleep-dialog.js');
    if (await openSleep(view, status)) await read();
  };

  const change = async () => {
    if (!isUnlocked() && !(await askToUnlock(view.session, 'change when this machine sleeps'))) return;
    if (settings === null) await read();
    if (settings === null) return;
    const { openSettings } = await import('./sleep-dialog.js');
    if (await openSettings(view, settings, hasBattery(ctx.data.power))) await read();
  };

  /** The settings in rows, or why there are none to see. */
  const settingsPart = () => {
    if (!ctx.admin) return h('p', { class: 'muted' }, READER);
    if (settings === null) return h('p', { class: 'muted' }, isUnlocked() ? UNREAD : LOCKED);
    if (settings.graphical_sign_in === false) return h('p', {}, NO_SCREENS);
    return h('dl', { class: 'rows' }, settingsRows(settings, hasBattery(ctx.data.power)).flatMap(([label, words]) => [h('dt', {}, label), h('dd', {}, words)]));
  };

  function draw() {
    const awake = awakeLines(status);
    const last = status === null ? null : lastWords(status, view.time);
    card.head(awake.length > 0 ? { word: 'Kept awake', tone: 'off' } : null);
    set([awake, last, settings, isUnlocked(), hasBattery(ctx.data.power)], () => {
      const now = button('Sleep now…', sleepNow);
      const other = settings?.graphical_sign_in !== false && button('Change…', change);
      now.setAttribute('data-focus', 'sleep-now');
      if (other) other.setAttribute('data-focus', 'change');
      return [
        awake.map((words) => h('p', {}, words)),
        last !== null && h('p', {}, last),
        settingsPart(),
        ctx.admin && h('div', { class: 'btns' }, now, other)];
    });
  }

  /** Reads the status, and the settings if they may be read; only the last read to ask is drawn. */
  async function read() {
    latest += 1;
    const mine = latest;
    const [first, second] = await Promise.allSettled([
      view.api.get(STATUS),
      ctx.admin && isUnlocked() ? view.api.get(SETTINGS) : null,
    ]);
    if (mine !== latest || view.signal.aborted) return;
    fill(card.errors);
    if (first.status === 'fulfilled') status = first.value;
    else view.problem(first.reason, { slot: card.errors });
    settings = second.status === 'fulfilled' ? second.value : null;
    draw();
  }

  return { read };
}
