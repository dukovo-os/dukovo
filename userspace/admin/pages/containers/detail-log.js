// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Logs card of one container: the lines the follow gives, a search in
// them, a switch that holds the list still while the person reads it, and the
// lines shown saved as a file. A container's log is plain text, so this is
// not the journal's list (lib/log-list.js). The lines are kept whether the
// switch is on or off, and each keeps the row it was drawn in, so that a
// search only hides rows and draws none again.

import { fill, h } from '../../dom.js';
import { saveText } from '../../lib/save-file.js';
import { wallOf } from '../../lib/when-model.js';
import { LOG_LINES, secondsOf } from './model.js';

/** The most lines kept: the oldest go. */
export const MOST_LINES = 5000;

/** How long after the last key the lines are searched, and the result said aloud. */
const FIND_MS = 200;
const SAY_MS = 600;

const skippedWords = (count) => `${count} ${count === 1 ? 'line was' : 'lines were'} left out because more than 100 came in a second.`;

/**
 * The card for the container `name`: `{element, add(line), skipped(count),
 * again()}`. Each line is `{at, stream, text}`. `again` says that a follow
 * has begun, which gives the last lines once more.
 */
export function makeLog(view, name) {
  // What is kept, and what has a row in the box: the same unless Follow is off.
  const lines = [];
  let shown = [];
  let made = 0;
  // While a follow gives its old lines: up to which time they are held already.
  let replay = null;
  let scheduled = false;
  let following = true;
  let wanted = '';
  let findTimer = null;
  let sayTimer = null;
  view.signal.addEventListener('abort', () => {
    clearTimeout(findTimer);
    clearTimeout(sayTimer);
  }, { once: true });

  const box = h('div', { class: 'log ct-log', role: 'log', 'aria-label': `Log of ${name}`, 'aria-live': 'off', tabindex: '0' });
  const none = h('p', { class: 'muted', hidden: true });
  const count = h('p', { class: 'sr-only', role: 'status' });
  const search = h('input', {
    class: 'input', type: 'search', id: 'ct-find', autocomplete: 'off', spellcheck: 'false',
  });
  const follow = h('button', { class: 'ct-follow', type: 'button', role: 'switch', 'aria-checked': 'true' },
    h('span', { class: 'sw on', 'aria-hidden': 'true' }), 'Follow');
  const download = h('button', { class: 'btn link small', type: 'button' }, 'Download the lines shown');
  const element = h('section', { class: 'card ct-wide', id: 'logs', 'aria-labelledby': 'logs-h' },
    h('h2', { id: 'logs-h' }, 'Logs', h('span', { class: 'more' }, follow, download)),
    h('div', { class: 'field' }, h('label', { for: 'ct-find', class: 'sr-only' }, 'Find in the lines'), search),
    none, box, count);
  search.setAttribute('placeholder', 'Find in the lines');

  const timeOf = (line) => {
    const at = secondsOf(line.at);
    // To the second, as the Logs page writes a line's time.
    return at === null ? '' : wallOf(at * 1000, view.time.zone).time;
  };
  // A line that stands for lines left out is no line of the log, so no search finds it.
  const matches = (line) => wanted === '' || (line.note === undefined && line.text.toLowerCase().includes(wanted));
  const rowOf = (line) => {
    line.row ??= line.note === undefined
      ? h('div', { class: `ct-line${line.stream === 'err' ? ' ct-err' : ''}` },
        h('time', { datetime: line.at }, timeOf(line)),
        line.stream === 'err' && h('span', { class: 'sr-only' }, 'error output: '),
        h('span', {}, line.text))
      : h('div', { class: 'ct-line ct-note' }, h('span', {}, line.note));
    line.row.hidden = !matches(line);
    return line.row;
  };
  const visible = () => shown.filter(matches);

  function sayEmpty() {
    const empty = visible().length === 0;
    box.hidden = empty;
    none.hidden = !empty;
    none.textContent = shown.length === 0 ? 'No lines yet.' : 'No line has these words.';
    download.disabled = empty;
  }

  /** Draws all that is kept, at the newest line. */
  function draw() {
    shown = [...lines];
    fill(box, shown.map(rowOf));
    sayEmpty();
    box.scrollTop = box.scrollHeight;
  }

  /** Adds the lines that came since the last time, once for all of them, and stays at the bottom only for a person who is there. */
  function flush() {
    scheduled = false;
    if (!following || view.signal.aborted) return;
    const atBottom = !(box.scrollHeight - box.scrollTop - box.clientHeight >= 24);
    const top = box.scrollTop;
    const last = shown.at(-1)?.number ?? -1;
    const fresh = lines.filter((line) => line.number > last);
    box.append(...fresh.map(rowOf));
    shown.push(...fresh);
    const before = box.scrollHeight;
    while (shown.length > 0 && shown[0].number < lines[0].number) shown.shift().row.remove();
    sayEmpty();
    // What went from above the eye is taken off the place, or the text moves under it.
    if (atBottom) box.scrollTop = box.scrollHeight;
    else if (box.scrollHeight < before) box.scrollTop = top - (before - box.scrollHeight);
  }

  function keep(line) {
    lines.push({ ...line, number: made });
    made += 1;
    if (lines.length > MOST_LINES) lines.shift();
    if (!scheduled) {
      scheduled = true;
      queueMicrotask(flush);
    }
  }

  /** Whether `line`, of a follow that began again, is one that is kept already. */
  function held(line) {
    if (replay === null) return false;
    const at = Date.parse(line.at);
    // The first of the old lines is newer than all that is kept: what came between is gone.
    if (replay.first && at > replay.until) keep({ note: 'Some lines may be missing here.' });
    replay.first = false;
    replay.left -= 1;
    const { until, last } = replay;
    if (replay.left === 0) replay = null;
    if (at !== until) return at < until;
    const key = `${line.stream} ${line.text}`;
    const times = last.get(key) ?? 0;
    last.set(key, times - 1);
    return times > 0;
  }

  follow.addEventListener('click', () => {
    following = !following;
    follow.setAttribute('aria-checked', String(following));
    follow.querySelector('.sw').classList.toggle('on', following);
    if (following) draw();
  });

  function find() {
    wanted = search.value.trim().toLowerCase();
    for (const line of shown) rowOf(line);
    sayEmpty();
    box.scrollTop = box.scrollHeight;
  }

  search.addEventListener('input', () => {
    clearTimeout(findTimer);
    clearTimeout(sayTimer);
    findTimer = setTimeout(find, FIND_MS);
    sayTimer = setTimeout(() => {
      const found = visible().length;
      count.textContent = wanted === '' ? '' : `${found} ${found === 1 ? 'line has' : 'lines have'} these words`;
    }, SAY_MS);
  });
  download.addEventListener('click', () => {
    saveText(`${name}.log`, visible().map((line) => `${line.note ?? `${line.at} ${line.text}`}\n`).join(''));
  });
  sayEmpty();

  return {
    element,
    add(line) {
      if (!held(line)) keep(line);
    },
    skipped(number) {
      keep({ note: skippedWords(number) });
    },
    again() {
      const newest = lines.findLast((line) => line.note === undefined);
      if (!newest) return;
      const until = Date.parse(newest.at);
      // Two lines may have one time, so those of the newest time are told apart by their text.
      const last = new Map();
      for (const line of lines) {
        if (line.note !== undefined || Date.parse(line.at) !== until) continue;
        const key = `${line.stream} ${line.text}`;
        last.set(key, (last.get(key) ?? 0) + 1);
      }
      replay = {
        until, last, first: true, left: LOG_LINES,
      };
    },
  };
}
