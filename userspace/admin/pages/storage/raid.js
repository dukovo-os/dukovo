// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The RAID cards of the Storage page: the controllers, the bays drawn as the
// front of the server, the setups from another controller, the RAID volumes
// with their task bars and the physical disks with the health the controller
// reports and their self-tests. An administrator also gets the buttons that
// change something; raid-actions.js runs them, and a reader sees the states
// alone. The page loads this file with the first answer that lists a
// controller, so a machine with none never reads it. The words are the
// models' (raid-model.js, raid-actions-model.js) and this file only draws
// them. A card is drawn again only when what it says changes, and focus stays
// on the button it was on.

import { fill, h, sheet, uniqueId } from '../../dom.js';
import { menu } from '../../shell/menus.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import {
  diskActions, disksOfVolume, entryOf, foreignModel, pageBanner, pagePill, patrolWords, pickedBar, testsOfDisk, testState, volumeActions, volumeOfDisk,
} from './raid-actions-model.js';
import { makeActions } from './raid-actions.js';
import { bayGroups, controllerRows, controllersOf, diskTables, volumeCards } from './raid-model.js';

/** The legend under the bays: each state, drawn as its bay is. */
const LEGEND = Object.freeze([['use', 'In use'], ['rebuild', 'Rebuilding'], ['fail', 'Failed'], ['spare', 'Hot spare'], ['ready', 'Ready'], ['empty', 'Empty']]);

/** How often the self-tests are read while one runs. */
const TESTING_MS = 5000;

/** How often they are read while none does: a test can be started at a terminal. */
const TESTS_MS = 30_000;

/** The heading of a controller's part of a card, when the machine has more than one. */
const partTitle = (many, title) => many && h('h3', { class: 'sto-raid-sub' }, title);

/** A card with a heading, as the page's other cards are. */
function card(id, title, intro = null) {
  const heading = h('h2', { id: `${id}-h` }, title);
  const body = h('div', { class: 'sto-raid-body' });
  const errors = h('div', { class: 'sto-errors' });
  const element = h('section', { class: 'card sto-raid-card', id, 'aria-labelledby': heading.id }, heading, intro && h('p', { class: 'small muted' }, intro), body, errors);
  return { element, heading, body, errors };
}

/** The task bar of a volume: its words, the bar and the time left. */
function taskOf(task) {
  const meter = h('i');
  meter.style.setProperty('--v', String(task.percent ?? 0));
  const id = uniqueId('sto-task');
  return h('div', { class: 'sto-task' },
    h('p', { class: 'small', id }, task.line),
    h('div', {
      class: `meter${task.percent === null ? ' wait' : ''}`, role: 'progressbar', 'aria-labelledby': id, 'aria-valuemin': '0', 'aria-valuemax': '100', ...(task.percent === null ? {} : { 'aria-valuenow': String(task.percent) }),
    }, meter));
}

/** The stack line: "volume data → sda → RAID 1 → Bays 0 and 1". */
function stackOf(stack) {
  return h('p', { class: 'stack sto-stack' },
    stack.flatMap((part, at) => [at > 0 && h('span', { class: 'to', 'aria-hidden': 'true' }, '→'), at > 0 && h('span', { class: 'sr-only' }, ', then '), h('span', {}, part)]));
}

/**
 * A button named `key`, which a redraw puts focus back on; its id is how a
 * dialog it opened finds the button that took its place (dom.js's focusBack).
 */
function keyed(key, words, run, attributes = {}) {
  const one = h('button', { class: 'btn small', type: 'button', id: `sto-${key}`, 'data-key': key, ...attributes }, words);
  one.addEventListener('click', () => run(one));
  return one;
}

/** A button that may be off, `why` naming the element that says why. */
function actionButton(key, action, run, why = null, attributes = {}) {
  return keyed(key, action.label, (one) => action.off === null && run(one), {
    ...(action.off === null ? {} : { 'aria-disabled': 'true', title: action.off, ...(why ? { 'aria-describedby': why } : {}) }),
    ...attributes,
  });
}

/**
 * The RAID cards of the page `view`; `reread()` reads the controllers again
 * after a change and `changed()` draws the page's banner again. `set(raid,
 * {storage, time, cards})` draws the answer of `storage.raid` (`storage` is
 * `storage show`'s, for the volumes that sit on a RAID volume's disk, `time`
 * lib/time.js's); with no controller, or without `cards` (a disk's own page,
 * whose banner still acts on the controllers), nothing is drawn and the element
 * is empty.
 */
export function makeRaid(view, { reread, changed }) {
  sheet('/pages/storage/raid.css');
  const { admin } = view.session;
  const parts = {
    controllers: card('controllers', 'Controllers'),
    bays: card('bays', 'Bays'),
    foreign: card('foreign', 'From another controller'),
    volumes: card('volumes', 'RAID volumes'),
    disks: card('physical', 'Physical disks', 'Health read through the controller'),
  };
  const element = h('div', { class: 'sto-raid' });
  const drawn = new Map();
  const tests = new Map();
  const picked = new Set();
  const open = new Set();
  const followers = new Set();
  let raid = null;
  let storage = null;
  let time = view.time;
  let shown = '';
  let cards = true;
  let testsRead = 0;

  const actions = makeActions(view, {
    reread,
    data: () => ({ raid, storage }),
    follow(listener) {
      followers.add(listener);
      return () => followers.delete(listener);
    },
  });

  /** Fills a card's body when what it says has changed, but not under an open menu, which the next read draws. */
  function paint(name, value, draw) {
    const key = JSON.stringify(value);
    if (drawn.get(name) === key) return;
    const { body } = parts[name];
    if (body.querySelector('[aria-expanded="true"][aria-haspopup="menu"]')) return;
    drawn.set(name, key);
    const active = document.activeElement;
    const at = body.contains(active) ? active.getAttribute('data-key') : null;
    fill(body, draw(value));
    if (at) body.querySelector(`[data-key="${at}"]`)?.focus();
  }

  // ---- the controllers -----------------------------------------------------------

  function controllerPanels(list) {
    return list.map((controller) => {
      const entry = entryOf(raid, controller.n);
      const where = { slot: parts.controllers.errors };
      const buttons = admin && [
        controller.patrol && keyed(`patrol-${controller.n}`, controller.patrol.action.label, (one) => actions.patrol(entry, controller.patrol.action.id, { ...where, button: one })),
        controller.patrol && keyed(`schedule-${controller.n}`, 'Change the schedule…', () => actions.schedule(entry)),
      ].filter(Boolean);
      return h('div', { class: 'sto-ctl', 'data-controller': String(controller.n) },
        h('div', { class: 'sto-ctl-head' }, h('h3', {}, controller.title), h('span', { class: `st ${controller.state.tone}` }, controller.state.word)),
        h('dl', { class: 'rows' }, controller.rows.flatMap((row) => [
          h('dt', {}, row.label),
          h('dd', {}, row.pill ? h('span', { class: `st ${row.tone}` }, row.value) : row.value, row.note && h('small', { class: 'sto-note' }, row.note)),
        ])),
        buttons && buttons.length > 0 && h('div', { class: 'btns' }, buttons));
    });
  }

  function controllerValues() {
    const now = Math.floor(Date.now() / 1000);
    return controllerRows(raid).map((controller) => {
      const entry = entryOf(raid, controller.n);
      const patrol = patrolWords(entry.patrol, time, now);
      const foreign = foreignModel(entry);
      const rows = [...controller.rows];
      if (patrol) rows.push({ label: 'Patrol read', value: patrol.value });
      if (foreign) rows.push({ label: 'Foreign setups', value: `${foreign.setups}${foreign.bays ? `, on ${foreign.bays}` : ''}`, tone: 'warn', pill: true });
      else if (entry.controller?.foreign === 0) rows.push({ label: 'Foreign setups', value: 'None' });
      return { ...controller, rows, patrol };
    });
  }

  // ---- the bays ------------------------------------------------------------------

  const pickedOf = (entry) => (entry.disks ?? []).filter((disk) => picked.has(`${entry.n}-${disk.id}`));

  /** Chooses or drops a bay; the choice is of one controller's bays at a time. */
  function pick(n, id) {
    const key = `${n}-${id}`;
    if (picked.has(key)) picked.delete(key);
    else {
      for (const other of picked) if (!other.startsWith(`${n}-`)) picked.delete(other);
      picked.add(key);
    }
    draw();
  }

  function bayOf(n, bay) {
    const leds = { use: ['ok', ''], rebuild: ['ok', 'warn'], fail: ['', 'bad'], spare: ['ok', ''], ready: ['ok', ''], direct: ['ok', ''], foreign: ['ok', ''], off: ['', ''], empty: ['', ''] }[bay.kind] ?? ['', ''];
    const on = !bay.empty && picked.has(`${n}-${bay.id}`);
    return h('li', { class: `bay ${bay.kind}${on ? ' picked' : ''}`, 'data-bay': bay.name },
      h('span', { class: 'ledrow', 'aria-hidden': 'true' }, h('span', { class: `led ${leds[0]}`.trim() }), h('span', { class: `led ${leds[1]}`.trim() })),
      h('b', {}, bay.name),
      h('span', { class: 'word' }, bay.word),
      bay.sub && h('span', { class: 'sub' }, bay.sub),
      bay.size && h('span', { class: 'sub' }, bay.size),
      h('span', { class: 'grip', 'aria-hidden': 'true' }),
      admin && !bay.empty && keyed(`bay-${n}-${bay.id}`, null, () => pick(n, bay.id), { class: 'sto-pick', 'aria-pressed': String(on), 'aria-label': `${bay.label}${on ? '. Chosen' : ''}` }));
  }

  /** The bar of what can be done with the chosen bays. */
  function barOf(bar) {
    const entry = entryOf(raid, bar.n);
    const disks = pickedOf(entry);
    const where = { slot: parts.bays.errors };
    const run = (action, one) => {
      if (action.id === 'blink') return actions.blink(entry, disks, { ...where, button: one });
      if (action.id === 'create') return actions.create(entry, disks.map((disk) => disk.id));
      return actions.disk(entry, disks[0], action, { ...where, button: one });
    };
    const why = uniqueId('sto-pick-why');
    const off = bar.actions.find((action) => action.off !== null);
    return h('div', { class: 'sto-picked', role: 'group', 'aria-label': 'The chosen bays' },
      h('p', {}, h('b', {}, bar.lead), ' ', bar.words),
      h('div', { class: 'btns' },
        bar.actions.map((action) => actionButton(`picked-${action.id}`, action, (one) => run(action, one), why)),
        keyed('picked-clear', 'Clear the choice', () => {
          picked.clear();
          draw();
        }, { class: 'btn link small' })),
      off && h('p', { class: 'small muted', id: why }, off.off));
  }

  function baysOf({ list, bar }) {
    const many = list.length > 1;
    const kinds = new Set(list.flatMap((controller) => controller.groups.flatMap((group) => group.bays.map((bay) => bay.kind))));
    const legend = [...LEGEND, ...(kinds.has('foreign') ? [['foreign', 'Foreign: from another controller']] : []), ...(bar ? [['picked', 'Chosen']] : [])];
    return [
      ...list.map((controller) => h('div', { class: 'sto-front', 'data-controller': String(controller.n) },
        partTitle(many, controller.title),
        controller.groups.map((group) => {
          const row = h('ul', { class: 'sto-bays', 'aria-label': `Drive bays${group.title ? `, ${group.title.toLowerCase()}` : ''}, front of the server` }, group.bays.map((bay) => bayOf(controller.n, bay)));
          row.style.setProperty('--bays', String(group.bays.length));
          return h('div', { class: 'sto-chassis' }, group.title && h('h4', { class: 'sto-raid-sub' }, group.title), row);
        }))),
      bar && barOf(bar),
      h('ul', { class: 'sto-legend', 'aria-label': 'What the bays show' }, legend.map(([kind, words]) => h('li', {}, h('span', { class: `swatch ${kind}`, 'aria-hidden': 'true' }), words))),
    ];
  }

  // ---- setups from another controller ----------------------------------------------

  function foreignOf(list) {
    return list.map((found) => {
      const entry = entryOf(raid, found.n);
      const where = { slot: parts.foreign.errors };
      return h('div', { class: 'sto-vols', 'data-controller': String(found.n) },
        partTitle(list.length > 1, found.name),
        h('div', { class: 'sto-foreign' }, found.volumes.map((volume) => h('div', { class: 'sto-volume', 'data-volume': volume.name },
          h('div', { class: 'sto-ctl-head' }, h('h3', {}, volume.name), h('span', { class: 'small muted' }, volume.head), h('span', { class: `st ${volume.state.tone}` }, volume.state.word)),
          h('dl', { class: 'rows' }, h('dt', {}, 'Bays'), h('dd', {}, volume.bays), h('dt', {}, 'If imported'), h('dd', {}, volume.after.words)),
          admin && h('div', { class: 'btns' },
            volume.disks.length > 0 && keyed(`${volume.key}-blink`, volume.disks.every((disk) => disk.blink === true) ? 'Stop blinking' : 'Blink its bays', (one) => actions.blink(entry, volume.disks, { ...where, button: one })),
            volume.importable ? keyed(`${volume.key}-import`, 'Import…', () => actions.importForeign(entry)) : keyed(`${volume.key}-look`, 'Look again', () => reread()))))),
        found.volumes.length === 0 && h('p', { class: 'muted' }, 'The controller does not list the volumes on these disks.'),
        admin && h('div', { class: 'btns' },
          keyed(`clear-${found.n}`, 'Clear all foreign setups…', () => actions.clearForeign(entry), { class: 'btn small danger' }),
          h('span', { class: 'small muted' }, 'The controller imports and clears every setup it can at once.')));
    });
  }

  // ---- the volumes ---------------------------------------------------------------

  function volumeOf(n, volume) {
    const entry = entryOf(raid, n);
    const raw = entry.volumes.find((one) => one.target === volume.target);
    const where = { slot: parts.volumes.errors };
    const why = uniqueId('sto-vol-why');
    const off = volume.actions.filter((action) => action.off !== null);
    return h('div', { class: 'sto-volume panel', 'data-volume': volume.name },
      h('div', { class: 'sto-ctl-head' }, h('h3', {}, volume.name), h('span', { class: 'small muted' }, volume.head), h('span', { class: `st ${volume.state.tone}` }, volume.state.word)),
      volume.task && taskOf(volume.task),
      volume.note && h('p', { class: 'small muted' }, volume.note),
      h('dl', { class: 'rows' },
        h('dt', {}, 'Bays'), h('dd', {}, volume.bays),
        h('dt', {}, 'Stripe and cache'), h('dd', {}, volume.cache),
        h('dt', {}, 'Sits under'), h('dd', {}, stackOf(volume.stack))),
      admin && h('div', { class: 'btns' }, volume.actions.map((action) => actionButton(
        `${volume.key}-${action.id}`, action, (one) => actions.volume(entry, raw, action, { ...where, button: one }), why,
        action.id === 'delete' ? { class: 'btn small danger' } : {},
      ))),
      admin && off.length > 0 && h('p', { class: 'small muted', id: why }, off.map((action) => action.off).join(' ')));
  }

  function volumesOf(list) {
    const many = list.length > 1;
    return list.map((controller) => h('div', { class: 'sto-vols', 'data-controller': String(controller.n) },
      partTitle(many, controller.title),
      controller.rows.length === 0 ? h('p', { class: 'muted' }, 'This controller has no volumes.') : controller.rows.map((row) => volumeOf(controller.n, row))));
  }

  // ---- the physical disks ------------------------------------------------------------

  /** Reads the self-tests of every controller's disks; only an unlocked administrator can. */
  async function readTests(asked = false) {
    if (!admin || !isUnlocked() || !raid) return false;
    testsRead = Date.now();
    const found = await Promise.all(controllersOf(raid).map((entry) => view.api.get(`/api/1/storage/raid/${entry.n}/tests`).then((answer) => [entry.n, answer?.disks], (error) => {
      // A read the person asked for says why it failed; the timer's keeps what was read.
      if (asked && error?.name !== 'AbortError') view.problem(error, { slot: parts.disks.errors });
      return null;
    })));
    if (view.signal.aborted) return false;
    for (const one of found) if (Array.isArray(one?.[1])) tests.set(...one);
    draw();
    changed();
    return tests.size > 0;
  }

  /** Unlocks if it must, and reads the tests. */
  async function seeTests() {
    return (await askToUnlock(view.session, 'read the disks\' own tests')) && readTests(true);
  }

  /** Runs a test action and reads the tests again. */
  async function runTest(entry, disk, kind, button) {
    if (await actions.test(entry, disk, kind, { button, slot: parts.disks.errors })) await readTests();
  }

  /** The buttons at the end of a disk's row. */
  function rowButtons(entry, disk, row) {
    const where = { slot: parts.disks.errors };
    const key = `disk-${entry.n}-${disk.id}`;
    const all = diskActions(entry, disk, storage);
    const blink = all.find((one) => one.id === 'blink');
    const failed = row.tests?.failed !== null && row.tests?.failed !== undefined && disk.state !== 'failed';
    const replace = all.find((one) => one.id === 'replace') ?? (failed ? { id: 'replace', label: 'Replace…', off: null, volume: null } : null);
    const more = all.filter((one) => one.id !== 'blink' && one.id !== 'replace');
    const made = menu({
      label: `More for ${disk.bay}`,
      content: ['More ▾'],
      items: () => more.map((action) => (action.off === null
        ? { label: action.label, onSelect: () => actions.disk(entry, disk, action, { ...where, button: made.button }) }
        : { label: action.label, off: action.off })),
    });
    made.button.setAttribute('class', 'btn link small');
    made.button.setAttribute('id', `sto-${key}-more`);
    made.button.setAttribute('data-key', `${key}-more`);
    made.button.setAttribute('aria-label', `More for ${disk.bay}`);
    const testing = row.tests?.running;
    return h('div', { class: 'sto-row-actions' },
      keyed(`${key}-blink`, blink.label, (one) => actions.blink(entry, [disk], { ...where, button: one }), { class: 'btn link small', 'aria-label': `${blink.label} ${disk.bay}` }),
      testing && keyed(`${key}-stop`, 'Stop the test', (one) => runTest(entry, disk, 'stop', one), { class: 'btn link small' }),
      !testing && row.tests?.runs !== false && keyed(`${key}-tests`, open.has(key) ? 'Tests ▴' : 'Tests ▾', async () => {
        if (open.has(key)) open.delete(key);
        else if (tests.has(entry.n) || await seeTests()) open.add(key);
        draw();
      }, { class: 'btn link small', 'aria-expanded': String(open.has(key)), 'aria-label': `Tests of ${disk.bay}` }),
      more.length > 0 && made.element,
      replace && keyed(`${key}-replace`, replace.label, () => actions.replace(entry, disk), { class: 'btn small' }));
  }

  /** The row under a disk that is opened: the test buttons, what the controller counts, and the last tests. */
  function testsRow(entry, disk, state) {
    const volume = volumeOfDisk(entry, disk);
    const facts = [
      ['Media errors', disk.media_errors], ['Other errors', disk.other_errors], ['Predicted failures', disk.predictive],
      ['Temperature', Number.isFinite(disk.temperature) ? `${disk.temperature} °C` : null],
    ].filter(([, value]) => value !== null && value !== undefined);
    const id = uniqueId('sto-tests');
    return h('tr', { class: 'sto-tests-row', 'data-tests': disk.bay },
      h('td', { colspan: '6' },
        h('div', { class: 'sto-tests' },
          h('div', {},
            h('h3', {}, `Tests of the disk in ${disk.bay.charAt(0).toLowerCase()}${disk.bay.slice(1)}`),
            h('p', { class: 'small muted' }, `The disk tests itself and the controller passes on the result.${volume ? ' Its volume stays in use meanwhile and may be slower.' : ''}`),
            h('div', { class: 'btns' },
              keyed(`disk-${entry.n}-${disk.id}-short`, state.short, (one) => runTest(entry, disk, 'short', one)),
              keyed(`disk-${entry.n}-${disk.id}-extended`, state.extended, (one) => runTest(entry, disk, 'extended', one))),
            h('dl', { class: 'rows' }, facts.flatMap(([label, value]) => [h('dt', {}, label), h('dd', {}, String(value))]))),
          h('div', {},
            h('h3', { id }, 'The last tests'),
            state.rows.length === 0 ? h('p', { class: 'small muted' }, 'This disk has logged none.') : h('table', { class: 'tbl sto-test-log', 'aria-labelledby': id },
              h('thead', {}, h('tr', {}, ['Test', 'Result', 'At hour'].map((words) => h('th', { scope: 'col' }, words)))),
              h('tbody', {}, state.rows.map((one) => h('tr', {}, h('td', {}, one.test), h('td', {}, h('span', { class: `st ${one.result.tone}` }, one.result.word)), h('td', {}, one.hour)))))))));
  }

  function healthCell(row) {
    const state = row.tests;
    const meter = state?.running && state.percent !== null && h('i');
    if (meter) meter.style.setProperty('--v', String(state.percent));
    return [
      h('span', { class: `st ${row.health.tone}` }, row.health.word),
      row.health.line && h('small', {}, row.health.line),
      meter && h('div', { class: 'meter', role: 'progressbar', 'aria-label': `Test of ${row.bay}`, 'aria-valuemin': '0', 'aria-valuemax': '100', 'aria-valuenow': String(state.percent) }, meter),
      state?.line && h('small', { class: state.failed ? 'bad' : null }, state.line),
    ];
  }

  function tablesOf(list) {
    const many = list.length > 1;
    return list.map((controller) => {
      const entry = entryOf(raid, controller.n);
      const id = uniqueId('sto-disks-cap');
      const columns = ['Bay', 'Disk', 'Kind', 'State', tests.has(entry.n) ? 'Health and tests' : 'Health', ...(admin ? ['Actions'] : [])];
      return h('div', { class: 'sto-pd', 'data-controller': String(controller.n) },
        partTitle(many, controller.title),
        admin && controller.rows.length > 0 && h('div', { class: 'btns' },
          keyed(`test-all-${entry.n}`, 'Test the disks…', async () => {
            if (await seeTests()) await actions.testDisks(entry, tests.get(entry.n));
            await readTests();
          }),
          h('span', { class: 'small muted' }, 'Runs a short or an extended test on every disk you choose, one disk of each volume at a time.')),
        controller.rows.length === 0 ? h('p', { class: 'muted' }, 'This controller has no disks.') : h('div', { class: 'tbl-box', role: 'region', tabindex: '0', 'aria-labelledby': id },
          h('table', { class: 'tbl stack sto-pd-table' },
            h('caption', { id, class: 'sr-only' }, `Physical disks of ${controller.title}, by bay, with the health the controller reports`),
            h('thead', {}, h('tr', {}, columns.map((name) => h('th', { scope: 'col' }, name === 'Actions' ? h('span', { class: 'sr-only' }, name) : name)))),
            h('tbody', {}, controller.rows.flatMap((row) => {
              const disk = entry.disks.find((one) => one.id === row.id);
              return [h('tr', { 'data-disk': row.bay },
                h('th', { scope: 'row', 'data-label': columns[0] }, row.bay),
                h('td', { 'data-label': columns[1] }, row.disk, row.details && h('small', {}, row.details)),
                h('td', { 'data-label': columns[2] }, row.kind),
                h('td', { 'data-label': columns[3] }, h('span', { class: `st ${row.state.tone}` }, row.state.word), row.state.note && h('small', {}, row.state.note)),
                h('td', { 'data-label': columns[4] }, healthCell(row)),
                admin && h('td', { 'data-label': columns[5] }, rowButtons(entry, disk, row))),
              open.has(`disk-${entry.n}-${disk.id}`) && row.tests?.runs && testsRow(entry, disk, row.tests)].filter(Boolean);
            })))),
        admin && h('p', { class: 'small muted' }, 'A test goes on when you leave the page: the disk runs it itself and keeps its last results.'));
    });
  }

  function tableValues() {
    return diskTables(raid, time).map((controller) => ({
      ...controller,
      rows: controller.rows.map((row) => {
        const entry = entryOf(raid, controller.n);
        const disk = entry.disks.find((one) => one.id === row.id);
        const found = testsOfDisk(tests.get(controller.n), row.id);
        const state = found ? testState(found, time.duration) : null;
        const failed = state?.failed && disk.state !== 'failed';
        return {
          ...row,
          state: failed ? { word: 'Failed its test', tone: 'bad', note: row.state.note } : row.state,
          tests: state,
          actions: admin ? diskActions(entry, disk, storage) : [],
          open: open.has(`disk-${controller.n}-${row.id}`),
        };
      }),
    }));
  }

  // ---- all of them ---------------------------------------------------------------

  function draw() {
    if (!cards || controllersOf(raid).length === 0) return;
    const foreign = controllersOf(raid).map(foreignModel).filter(Boolean);
    const layout = foreign.length > 0 ? 'foreign' : 'plain';
    if (shown !== layout) {
      shown = layout;
      fill(element, h('div', { class: 'sto-raid-top' }, parts.controllers.element), parts.bays.element, foreign.length > 0 && parts.foreign.element, parts.volumes.element, parts.disks.element);
    }
    // A disk that has gone is no longer chosen.
    for (const key of picked) {
      if (!controllersOf(raid).some((entry) => (entry.disks ?? []).some((disk) => `${entry.n}-${disk.id}` === key))) picked.delete(key);
    }
    const chosen = controllersOf(raid).find((entry) => pickedOf(entry).length > 0);
    paint('controllers', controllerValues(), controllerPanels);
    paint('bays', {
      list: controllersOf(raid).map(bayGroups),
      bar: chosen ? { n: chosen.n, ...pickedBar(chosen, pickedOf(chosen), storage) } : null,
      picked: [...picked],
    }, baysOf);
    if (foreign.length > 0) paint('foreign', foreign, foreignOf);
    paint('volumes', volumeCards(raid, { storage, duration: time.duration }).map((controller) => ({
      ...controller,
      rows: controller.rows.map((row) => {
        const entry = entryOf(raid, controller.n);
        const raw = entry.volumes.find((one) => one.target === row.target);
        return { ...row, actions: admin ? volumeActions(entry, raw, storage) : [], members: disksOfVolume(entry, raw).length };
      }),
    })), volumesOf);
    paint('disks', tableValues(), tablesOf);
  }

  const testing = () => [...tests.values()].some((disks) => disks.some((disk) => disk.running === true));
  view.every(TESTING_MS, () => (testing() || Date.now() - testsRead >= TESTS_MS) && readTests());

  return {
    element,
    set(next, context) {
      raid = next;
      storage = context.storage ?? null;
      time = context.time;
      cards = context.cards;
      if (!cards || controllersOf(raid).length === 0) {
        if (shown) fill(element);
        shown = '';
        drawn.clear();
      } else draw();
      for (const listener of followers) listener(raid);
    },
    // The page's banner and pill are asked of what the page read, which a
    // disk's own page shows without the cards.
    banner: (read, context) => pageBanner(read, { time: context.time, tests, admin }),
    pill: (read) => pagePill(read, tests),
    /** Opens the walk through replacing `disk` of controller `n`. */
    replace: (n, disk) => actions.replace(entryOf(raid, n), disk),
    blink: (n, disks, button) => actions.blink(entryOf(raid, n), disks, { button }),
    create: (n) => actions.create(entryOf(raid, n)),
  };
}
