// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The walk through the replacement of a failed disk (the Replace board): find
// its bay, which blinks, pull it, put a new one in, watch the rebuild. It
// follows `storage.raid` while it is open, read more often than the page
// reads it, so that a disk that is pulled or put in shows at once. Closing it
// stops nothing. Read when a walk is first opened.

import { fill, h, icon, uniqueId } from '../../dom.js';
import { head, openModal } from '../../shell/dialogs.js';
import { entryOf } from './raid-actions-model.js';
import { bayOf } from './raid-actions.js';
import { bayGroups } from './raid-model.js';
import { replaceState, startOf } from './replace-model.js';

/** How often the controllers are read while the walk is open. */
export const FOLLOW_MS = 5000;

/** The steps of the walk for the disk in `place`. */
const titles = (place) => [`Find ${place}: it blinks, and is red on the drawing`, 'Pull out the failed disk', 'Put in a disk of the same size or larger', 'Watch the rebuild'];

/**
 * Opens the walk for `disk` of controller `entry`; `reread()` of `actions`
 * brings what it follows. Resolves when it is closed.
 */
export function openReplace(actions, entry, disk) {
  const start = startOf(entry, disk);
  const place = bayOf(disk);
  const { view } = actions;
  const id = uniqueId('sto-replace');
  const count = h('p', { class: 'small muted', role: 'status' });
  const list = h('ol', { class: 'sto-walk' });
  const errors = h('div', { class: 'sto-errors' });
  const next = h('button', { class: 'btn default', type: 'button', hidden: true }, 'Next');
  const close = h('button', { class: 'btn', type: 'submit', value: 'close' }, 'Close');
  let chosen = null;
  let picked = null;
  let last = null;
  let now = entry;

  /** Runs `work` and keeps focus on the button of `key`, which the next drawing may replace. */
  async function act(key, work) {
    await work();
    list.querySelector(`[data-key="${key}"]`)?.focus();
  }

  const button = (key, words, run, kind = 'btn small') => {
    const one = h('button', { class: kind, type: 'button', 'data-key': key }, words);
    one.addEventListener('click', () => act(key, () => run(one)));
    return one;
  };

  /** The bays in a row, with the one worked on marked. */
  function drawing(state) {
    const group = bayGroups(now).groups.find((one) => one.key === String(start.enclosure ?? 'direct'));
    if (!group) return null;
    // The drawing ends at the last disk, so an emptied last bay is added back.
    const bays = group.bays.some((bay) => bay.name === start.bay) ? group.bays : [...group.bays, { name: start.bay, kind: 'empty', word: 'Empty' }];
    const row = h('ul', { class: 'sto-bays sto-mini', 'aria-label': 'Drive bays' }, bays.map((bay) => {
      const mine = bay.name === start.bay;
      // A narrow bay has no room for "Rebuilding": its percent says it.
      const other = bay.kind === 'rebuild' && bay.percent !== null ? `${bay.percent}%` : bay.word;
      const word = mine ? (state.fresh ? 'New disk' : state.old ? bay.word : 'Empty') : other;
      return h('li', { class: `bay ${mine && state.fresh ? 'use' : bay.kind}${mine ? ' picked' : ''}`, 'data-bay': bay.name },
        h('b', {}, bay.name.replace(/^(Bay|Slot) /, '')), h('span', { class: 'word' }, word));
    }));
    row.style.setProperty('--bays', String(bays.length));
    return h('div', { class: 'sto-chassis' }, row);
  }

  function findBody(state) {
    const target = state.old ?? state.fresh;
    const blinkOne = target && button('blink', state.blinking ? 'Stop blinking' : `Blink ${place}`, () => actions.blink(now, [target], { slot: errors }));
    return [h('p', { class: 'small' }, state.blinking ? `${disk.bay} is blinking.` : 'Blinking makes the bay easy to find in the rack.'), blinkOne];
  }

  function pullBody(state) {
    if (state.gone) return [h('p', { class: 'small' }, 'The controller saw it go.')];
    if (state.pull === 'offline') {
      return [
        h('p', { class: 'small' }, `The disk in ${place} still works, so take it offline first. A hot spare takes its place if there is one.`),
        button('offline', 'Take it offline…', () => actions.disk(now, state.old, { id: 'offline' }, { slot: errors })),
      ];
    }
    return [
      h('p', { class: 'small' }, `Pull the disk from ${place}. Do not pull a disk from a bay that shows In use.`),
      state.old.spun_down !== true && button('spin', 'Spin it down first', () => actions.disk(now, state.old, { id: 'remove' }, { slot: errors })),
    ];
  }

  function newBody(state) {
    const group = uniqueId('sto-choice');
    return [
      drawing(state),
      !state.fresh && h('p', { class: 'small', role: 'status' }, `Waiting for a disk in ${place}.`),
      state.fresh && h('p', { class: `st ${state.passed ? 'ok' : 'bad'}` }, state.passed ? `A disk went into ${place}, and it passed every check.` : `The disk in ${place} cannot be used as it is.`),
      state.fresh && h('ul', { class: 'sto-checks' }, state.checks.map((one) => h('li', { class: one.ok ? 'passed' : 'refused' },
        icon(one.ok ? 'check' : 'warn'), h('span', { class: 'sr-only' }, one.ok ? 'Passed: ' : 'Not passed: '), h('span', {}, one.words)))),
      state.choices.length > 0 && h('fieldset', { class: 'choices' }, h('legend', {}, 'What the new disk is for'), state.choices.map((choice) => {
        const input = h('input', { type: 'radio', name: group, value: choice.id, checked: choice.id === picked, 'data-key': `choice-${choice.id}` });
        input.addEventListener('change', () => {
          picked = choice.id;
          draw();
          list.querySelector(`[data-key="choice-${choice.id}"]`)?.focus();
        });
        return h('label', { class: `radio-card${choice.id === picked ? ' on' : ''}` }, input, h('span', {}, h('b', {}, choice.label), h('br'), h('small', { class: 'hint' }, choice.words)));
      })),
    ];
  }

  function watchBody(state) {
    if (state.done) return [h('p', { class: 'st ok' }, state.volume ? 'The volume is whole again.' : 'The disk is in place.')];
    if (!state.task) return [h('p', { class: 'small' }, 'Waiting for the rebuild to start.')];
    const meter = h('i');
    meter.style.setProperty('--v', String(state.task.percent ?? 0));
    const line = uniqueId('sto-replace-task');
    return [
      h('p', { class: 'small', id: line }, state.task.line),
      h('div', { class: `meter${state.task.percent === null ? ' wait' : ''}`, role: 'progressbar', 'aria-labelledby': line, 'aria-valuemin': '0', 'aria-valuemax': '100', ...(state.task.percent === null ? {} : { 'aria-valuenow': String(state.task.percent) }) }, meter),
    ];
  }

  function draw() {
    const state = replaceState(now, start, { chosen, duration: view.time.duration });
    if (state.choices.length === 0) picked = null;
    else if (!state.choices.some((one) => one.id === picked)) picked = state.choices[0].id;
    next.hidden = state.step !== 3 || state.choices.length === 0;
    const key = JSON.stringify([state, picked, now.disks]);
    if (key === last) return;
    last = key;
    count.textContent = state.done ? 'Done' : `Step ${state.step} of 4`;
    const bodies = [findBody, pullBody, newBody, watchBody];
    const active = document.activeElement?.getAttribute?.('data-key');
    fill(list, titles(place).map((title, at) => {
      const number = at + 1;
      const done = number < state.step || state.done;
      const current = number === state.step && !state.done;
      // The bay is blinked, and stopped, from the first step whatever the walk is at.
      const open = current || (number === 4 && state.done) || (number === 1 && state.blinking);
      return h('li', { class: `sto-walk-step${current ? ' on' : ''}`, 'aria-current': current ? 'step' : null },
        h('h3', {}, h('span', { class: `sto-num${done ? ' done' : ''}`, 'aria-hidden': 'true' }, done ? '✓' : String(number)),
          done && h('span', { class: 'sr-only' }, 'Done: '), title),
        open ? bodies[at](state) : number === 4 && h('p', { class: 'small muted' }, 'Its progress and time left. The journal records the swap.'));
    }));
    if (active) list.querySelector(`[data-key="${active}"]`)?.focus();
  }

  next.addEventListener('click', async () => {
    const choice = picked;
    const fresh = now.disks.find((one) => one.enclosure === start.enclosure && one.slot === start.slot);
    if (!fresh) return;
    if (choice === 'spare') {
      if (!(await actions.disk(now, fresh, { id: 'spare', volume: null }, { button: next, slot: errors }))) return;
    } else if (choice === 'rebuild' && !(await actions.disk(now, fresh, { id: 'spare', volume: start.volume }, { button: next, slot: errors }))) return;
    chosen = choice;
    last = null;
    draw();
  });

  const stop = actions.follow((raid) => {
    now = entryOf(raid, start.n) ?? now;
    draw();
  });
  const timer = setInterval(() => actions.reread(), FOLLOW_MS);
  view.signal.addEventListener('abort', () => dialog.close(), { once: true });

  const dialog = h('dialog', { class: 'dialog', 'aria-labelledby': id },
    h('form', { method: 'dialog' },
      head(id, 'storage', `Replace the disk in ${place}`),
      h('div', { class: 'dialog-body' }, count, list, errors),
      h('div', { class: 'dialog-foot' },
        h('span', { class: 'small muted sto-foot-note' }, 'You can close this: the steps go on, and the Storage page shows where they stand.'),
        close, next)));
  draw();
  // A failed disk blinks as the walk opens; where the console stays locked, the button is there.
  if (disk.blink !== true) actions.blink(entry, [disk], { slot: errors });
  return openModal(dialog).finally(() => {
    clearInterval(timer);
    stop();
  });
}
