// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Logs card of one container: the lines the follow gives, a search in
// them, a switch that holds the list still while the person reads it, and the
// lines shown saved as a file. A container's log is plain text, so this is
// not the journal's list (lib/log-list.js).

import { fill, h } from '../../dom.js';
import { saveText } from '../../lib/save-file.js';
import { wallOf } from '../../lib/when-model.js';
import { secondsOf } from './model.js';

/** The most lines kept: the oldest go. */
export const MOST_LINES = 5000;

/** The card for the container `name`: `{element, add(line), clear()}`. Each line is `{at, stream, text}`. */
export function makeLog(view, name) {
  let lines = [];
  let waiting = [];
  let scheduled = false;
  let following = true;
  let wanted = '';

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
  const matches = (line) => wanted === '' || line.text.toLowerCase().includes(wanted);
  const rowOf = (line) => h('div', { class: `ct-line${line.stream === 'err' ? ' ct-err' : ''}` },
    h('time', { datetime: line.at }, timeOf(line)),
    line.stream === 'err' && h('span', { class: 'sr-only' }, 'error output: '),
    h('span', {}, line.text));

  function sayEmpty() {
    const empty = box.children.length === 0;
    box.hidden = empty;
    none.hidden = !empty;
    none.textContent = lines.length === 0 ? 'No lines yet.' : 'No line has these words.';
    download.disabled = empty;
  }

  function draw() {
    fill(box, lines.filter(matches).map(rowOf));
    box.scrollTop = box.scrollHeight;
    sayEmpty();
  }

  /** Adds the lines that came since the last time, once for all of them, and stays at the bottom only for a person who is there. */
  function flush() {
    scheduled = false;
    if (!following || view.signal.aborted) return;
    const atBottom = !(box.scrollHeight - box.scrollTop - box.clientHeight >= 24);
    box.append(...waiting.filter(matches).map(rowOf));
    waiting = [];
    while (box.children.length > MOST_LINES) box.children[0].remove();
    if (atBottom) box.scrollTop = box.scrollHeight;
    sayEmpty();
  }

  follow.addEventListener('click', () => {
    following = !following;
    follow.setAttribute('aria-checked', String(following));
    follow.querySelector('.sw').classList.toggle('on', following);
    if (following) {
      waiting = [];
      draw();
    }
  });
  search.addEventListener('input', () => {
    wanted = search.value.trim().toLowerCase();
    waiting = [];
    draw();
    count.textContent = wanted === '' ? '' : `${box.children.length} lines have these words`;
  });
  download.addEventListener('click', () => {
    saveText(`${name}.log`, lines.filter(matches).map((line) => `${line.at} ${line.text}\n`).join(''));
  });
  sayEmpty();

  return {
    element,
    add(line) {
      lines.push(line);
      if (lines.length > MOST_LINES) lines = lines.slice(-MOST_LINES);
      waiting.push(line);
      if (!scheduled) {
        scheduled = true;
        queueMicrotask(flush);
      }
    },
    /** A follow that begins again gives the last lines again. */
    clear() {
      lines = [];
      waiting = [];
      draw();
    },
  };
}
