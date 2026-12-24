// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Power use card: the performance profile in use, with Change, which
// opens a dialog (use-dialog.js, read then), and what the machine draws and
// which programs use it, which is counted for ten seconds when it is asked
// for. The page reads this file once its other cards are drawn.

import { fill, h } from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { button, setOff } from './cards.js';
import {
  COUNTING, NO_PROGRAMS, nowWords, pillOf, profileRows, programsOf, READER, SHARE, UNREAD, usageWords,
} from './use-model.js';

const PROFILE = '/api/1/power/profile';
const USAGE = '/api/1/power/usage';

/** The programs in a table; its rows turn into cards on a phone. */
const tableOf = ({ columns, rows }) => h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
  h('caption', {}, 'Programs that use the most power'),
  h('thead', {}, h('tr', {}, columns.map((name) => h('th', { scope: 'col' }, name)))),
  h('tbody', {}, rows.map((row) => h('tr', {},
    row.map((words, at) => h('td', { 'data-label': columns[at] }, at === 0 ? h('b', {}, words) : words)))))));

/** The body of `card`, made by cards.js, drawn from `ctx` (see page.js). Gives `{read}`, which reads the profile and draws it. */
export function makeUse(ctx, card) {
  const { view } = ctx;
  const set = stable(card.body);
  let report = null;
  let latest = 0;
  // What was counted stays while the profile above it is read again.
  const found = h('div', { class: 'hw-body', 'aria-live': 'polite' });

  const change = async () => {
    const { openProfile } = await import('./use-dialog.js');
    if (await openProfile(view, report)) await read();
  };

  /** Has the machine counted, and draws what it found; one press at a time, and the button keeps its focus. */
  let counting = false;
  const count = async (one) => {
    if (counting) return;
    if (!isUnlocked() && !(await askToUnlock(view.session, "see what uses this machine's power"))) return;
    counting = true;
    setOff(one, true);
    fill(found, h('p', { class: 'muted' }, COUNTING));
    try {
      const usage = await view.api.get(USAGE);
      const programs = programsOf(usage);
      fill(found,
        usageWords(usage).map((words) => h('p', {}, words)),
        programs.rows.length === 0 ? h('p', {}, NO_PROGRAMS) : [tableOf(programs), h('p', { class: 'small muted' }, SHARE)]);
    } catch (error) {
      // Why the count failed goes where its result would, which no read of the profile clears.
      fill(found);
      view.problem(error, { slot: found });
    } finally {
      counting = false;
      setOff(one, false);
    }
  };
  const show = button('Show what uses power', count);
  show.setAttribute('data-focus', 'count');

  function draw() {
    card.head(pillOf(report));
    set([report, ctx.admin], () => {
      const now = report && nowWords(report);
      const other = report && button('Change…', change);
      if (other) other.setAttribute('data-focus', 'change');
      return [
        now && h('p', {}, now),
        report ? h('dl', { class: 'rows' }, profileRows(report).flatMap(([label, words]) => [h('dt', {}, label), h('dd', {}, words)]))
          : h('p', { class: 'muted' }, UNREAD),
        ctx.admin ? h('div', { class: 'btns' }, show, other) : h('p', { class: 'muted' }, READER),
        found];
    });
  }

  /** Reads the profile; only the last read to ask is drawn. */
  async function read() {
    latest += 1;
    const mine = latest;
    try {
      const answer = await view.api.get(PROFILE);
      if (mine !== latest || view.signal.aborted) return;
      report = answer;
      fill(card.errors);
    } catch (error) {
      if (mine !== latest || view.signal.aborted) return;
      view.problem(error, { slot: card.errors });
    }
    draw();
  }

  return { read };
}
