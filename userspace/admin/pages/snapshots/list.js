// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The snapshots by day (design 5.5): every place's snapshots as one list,
// newest first, grouped as Today, Yesterday and Earlier, each with the time
// it was made, the places it covers, what keeps it and a way to browse it.
// Earlier is a line until it is opened, and so are a day's snapshots of its
// hours after the newest few. A snapshot of an update and one that a backup
// brought back say so in their own words.

import { fill, h, uniqueId } from '../../dom.js';
import {
  byDay, earlierWords, foldedHours, keptWords, oldestWords, placeShort, placesWords, restoredWords, whyKept,
} from '../../lib/snapshot-model.js';
import { browseHref, dayWords } from '../../lib/snapshot-words.js';
import { bars, failed } from './body.js';

/**
 * Makes the card. `links` says which pages are in this console, `{updates}`;
 * `change(settings)` is called when someone wants to change how long
 * snapshots are kept, and is null for a person who may not.
 * Gives `{element, set}`; `set({rows, settings, from, time, now})` draws the
 * list and leaves the card as it is when what it says has not changed;
 * `rows` are `mergeSnapshots`', `from` the name of the only backup place, or
 * null, for a snapshot that a backup brought back.
 */
export function makeList({ links, change = null }) {
  const element = h('section', { class: 'card snap-list', id: 'snapshots', 'aria-labelledby': 'snap-list-h', 'aria-busy': 'true' },
    h('h2', { id: 'snap-list-h' }, 'Snapshots'),
    h('div', { class: 'snap-body' }, bars()));
  let last = null;
  /** The groups, by their ids, whose waiting rows are shown. */
  const opened = new Set();

  /** The time a row is shown by: the clock inside Today and Yesterday, the day and the clock in Earlier. */
  const timeOf = (row, group, { time, now }) => (group === 'earlier'
    ? `${dayWords(row.ms, time.zone, now)} ${time.clock(row.ms / 1000)}`
    : time.clock(row.ms / 1000));

  /** The line under a row: what it holds, or where it came from. */
  function noteOf(row, { time, now, from }) {
    if (row.update) {
      return h('span', { class: 'small muted' }, 'Before the last update: the settings as they were. ',
        links.updates ? h('a', { href: '/updates' }, 'Go back on the Updates page') : ['To go back, run ', h('code', {}, 'elevate sysupdate rollback'), '.']);
    }
    if (row.restored) return h('span', { class: 'small muted' }, restoredWords(row, time.zone, from, now));
    return h('span', { class: 'small muted' }, placesWords(row.places));
  }

  /** One row of a group. */
  function rowOf(row, group, context) {
    const when = timeOf(row, group, context);
    const why = whyKept(row);
    const several = row.places.length > 1;
    const browse = row.places.map((place) => h('a', {
      class: 'btn small',
      href: browseHref(place, row.name, place),
      'aria-label': `Browse ${several ? `${placeShort(place)} in ` : ''}the snapshot of ${group === 'today' ? 'today ' : group === 'yesterday' ? 'yesterday ' : ''}${when}`,
    }, several ? `Browse ${placeShort(place)}` : 'Browse'));
    return h('li', { class: 'snap-row' },
      h('span', { class: 'snap-when' }, h('b', {}, when), why && ` · ${why}`),
      h('span', { class: 'btns' }, browse),
      noteOf(row, context));
  }

  /**
   * A line that stands for rows of the group `group` until they are shown:
   * `words`, and a button that `reveal(shown)` answers. `names` is how the
   * button's name calls the rows, and `id` the list they are in.
   */
  function fold(group, { words, names, id, reveal }) {
    const toggle = h('button', { class: 'btn small', type: 'button', 'aria-controls': id });
    const draw = () => {
      const shown = opened.has(group);
      reveal(shown);
      toggle.setAttribute('aria-expanded', String(shown));
      // The words are short for the row; the name says which snapshots they open.
      toggle.setAttribute('aria-label', `${shown ? 'Hide' : 'Show'} ${names}`);
      toggle.textContent = shown ? 'Hide' : 'Show all';
    };
    toggle.addEventListener('click', () => {
      if (!opened.delete(group)) opened.add(group);
      draw();
    });
    draw();
    return h('p', { class: 'snap-earlier' }, h('span', {}, h('b', {}, words)), toggle);
  }

  /** The rows of Earlier, which all wait behind one line. */
  function earlier(group, model) {
    const id = uniqueId('snap-earlier');
    const rows = h('ul', { id, class: 'snap-rows' }, group.rows.map((row) => rowOf(row, group.id, model)));
    const line = fold(group.id, {
      words: earlierWords(group.rows), names: `the ${group.rows.length} earlier snapshots`, id, reveal: (shown) => { rows.hidden = !shown; },
    });
    return [line, rows];
  }

  /** The rows of Today or Yesterday, and the line for the hours that wait. */
  function ofDay(group, model) {
    const id = uniqueId('snap-day');
    const waiting = foldedHours(group.rows);
    const items = group.rows.map((row) => rowOf(row, group.id, model));
    const rows = h('ul', { id, class: waiting.length > 0 ? 'snap-rows more' : 'snap-rows' }, items);
    if (waiting.length === 0) return [rows];
    const folded = items.filter((_, at) => waiting.includes(group.rows[at]));
    return [rows, fold(group.id, {
      words: `${waiting.length} more, one an hour`,
      names: `the other ${waiting.length} snapshots of ${group.title.toLowerCase()}`,
      id,
      reveal: (shown) => { for (const item of folded) item.hidden = !shown; },
    })];
  }

  /** The last line: how far back the list goes, and the button that changes that. */
  function foot(model) {
    const button = change !== null && Number.isFinite(model.settings?.hourly)
      && h('button', { class: 'btn small', type: 'button', 'aria-label': 'Change how long snapshots are kept', onclick: () => change(model.settings) }, 'Change…');
    return h('p', { class: 'snap-earlier' }, h('span', { class: 'small muted' }, oldestWords(model.rows, model.time.zone, model.now)), button);
  }

  return {
    element,
    /** Says that the snapshots could not be read, `words`, with a button that tries again. */
    fail(words, retry) {
      last = null;
      element.removeAttribute('aria-busy');
      fill(element.querySelector('.snap-body'), failed(words, retry));
    },
    set(model) {
      const groups = byDay(model.rows, model.time.zone, model.now);
      const key = JSON.stringify([groups, model.settings, model.from, model.time.zone]);
      if (key === last) return;
      last = key;
      element.removeAttribute('aria-busy');
      const rule = keptWords(model.settings);
      fill(element.querySelector('h2'), 'Snapshots', rule && h('span', { class: 'more muted' }, rule));
      const body = element.querySelector('.snap-body');
      if (groups.length === 0) {
        fill(body, h('p', { class: 'muted' }, 'No snapshot yet: the first is made within the hour.'));
        return;
      }
      fill(body,
        ...groups.map((group) => h('div', { class: 'snap-group' }, h('h3', { class: 'snap-day' }, group.title), group.id === 'earlier' ? earlier(group, model) : ofDay(group, model))),
        foot(model));
    },
  };
}
