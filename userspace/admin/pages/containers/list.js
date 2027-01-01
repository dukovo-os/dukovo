// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The list of containers (design 4.4): the person's own, the machine's and the
// services that run one, with a filter whose choices are in the address and
// each Compose project under its own line. It is read when a task or a change
// says that something moved, or when the follow sees a container it does not
// know, and never on a timer: each read of the machine's is an elevated
// command. What each running container uses comes from one follow for each
// owner and is written into the rows, so that a link in hand stays in hand.

import {
  afterPress, asSentence, fill, h, icon,
} from '../../dom.js';
import { stable } from '../../lib/redraw.js';
import {
  isPodmanError, lockedWords, mayReadMachine, podmanWords,
} from './gate.js';
import {
  containerRows, filterRows, listAddress, ownerChoices, projectsOf, queryOf, serviceRows, STATE_CHOICES,
} from './list-model.js';
import { OWNERS, statsFor } from './model.js';
import { makeRereader } from './reread.js';
import {
  COLUMNS, containerLine, containersNote, groupHead, paintUsage, projectHead, servicesNote, wideLine,
} from './rows.js';

/** The least time between two reads that an event asks for. */
const EVENT_GAP_MS = 5000;

/** How soon one container may be the reason to read again, which one that restarts in a loop would be every few seconds. */
const SAME_AGAIN_MS = 60_000;

/** How long after the last key the filter's result is said aloud. */
const SAY_MS = 600;

const select = (id, choices, chosen) => h('select', { id, class: 'input' },
  ...choices.map((choice) => h('option', { value: choice.id, selected: choice.id === chosen }, choice.words)));

const field = (label, control) => h('div', { class: 'field' }, h('label', { for: control.getAttribute('id') }, label), control);

export async function show(view) {
  let query = queryOf(view.query, view.session.admin);
  // What was read last: `mine` and `machine` are `{rows}`, `{error}`, `{locked}`, or
  // `{failed, rows}`, with the rows of the last read that answered.
  let read = null;
  let drawn = null;
  let failed = false;
  let latest = 0;
  const usage = { mine: [], machine: [] };
  const strangers = { mine: '', machine: '' };
  // When each container's ID was last a reason to read.
  const reasons = new Map();
  const followers = {};
  const stoppedWords = { mine: null, machine: null };

  const run = h('button', { class: 'btn default', type: 'button' }, icon('plus'), 'Run a container');
  const openRun = async () => (await import('./run.js')).openRun(view, { owner: OWNERS.mine });
  run.addEventListener('click', openRun);
  view.head({ title: 'Containers', commands: true, buttons: [run] });

  const input = h('input', { id: 'ct-q', class: 'input', type: 'search', value: query.q, autocomplete: 'off', spellcheck: 'false' });
  const owner = select('ct-owner', ownerChoices(view.session.admin), query.owner);
  const state = select('ct-state', STATE_CHOICES, query.state);
  const caption = h('caption', { class: 'sr-only' });
  const table = h('table', { class: 'tbl stack svc-tbl ct-tbl', 'aria-busy': 'true' },
    caption,
    h('thead', {}, h('tr', {}, ...COLUMNS.map((name) => h('th', { scope: 'col', class: name === 'CPU' || name === 'Memory' ? 'num' : null }, name)))));
  const box = h('div', { class: 'tbl-box ct-box' }, table);
  const words = h('div', { class: 'svc-none', hidden: true });
  const notes = h('div', { class: 'ct-notes' });
  const setNotes = stable(notes);
  const said = h('p', { class: 'sr-only', role: 'status' });
  const content = h('div', { class: 'ct svc-list' },
    h('form', { class: 'svc-filter', role: 'search', onsubmit: (event) => event.preventDefault() },
      field('Filter', input), field('Owner', owner), field('State', state)),
    notes, box, words, said);
  view.main.append(content);

  const skeleton = () => fill(table, table.querySelector('caption'), table.querySelector('thead'), h('tbody', {},
    Array.from({ length: 4 }, () => h('tr', { 'aria-hidden': 'true' }, COLUMNS.map((name) => h('td', { 'data-label': name }, h('span', { class: 'svc-bar' })))))));
  skeleton();

  const rowsNow = () => [...(read.mine.rows ?? []), ...(read.machine?.rows ?? []), ...read.services];

  let sayTimer = null;
  const say = () => {
    clearTimeout(sayTimer);
    sayTimer = setTimeout(() => { said.textContent = caption.textContent; }, SAY_MS);
  };
  view.signal.addEventListener('abort', () => clearTimeout(sayTimer), { once: true });

  /** Why the numbers of an owner's containers stopped, with the button that follows again. */
  function drawNotes() {
    // A status line is announced each time it is made, so it is made when what it says changes.
    setNotes([stoppedWords.mine, stoppedWords.machine], () => Object.values(OWNERS).map((one) => stoppedWords[one.key] && h('p', { class: 'muted small', role: 'status' },
      `${one.words}: CPU and memory are no longer read. ${stoppedWords[one.key]} `,
      h('button', {
        class: 'btn link small', type: 'button', 'data-focus': `follow:${one.key}`, onclick: () => followers[one.key].start(),
      }, 'Read them again'))));
  }

  /** The follow of `one`'s containers goes while one of them is up. */
  function follow(one, { followPath, keepFollow }) {
    const found = read[one.key];
    const wanted = (found?.rows ?? []).some((row) => row.up);
    let follower = followers[one.key];
    if (!wanted) {
      follower?.stop();
      usage[one.key] = [];
      stoppedWords[one.key] = null;
      return;
    }
    follower ??= followers[one.key] = keepFollow(view, {
      path: followPath(one),
      onEvent(event) {
        if (event.kind !== 'stats' || !read?.[one.key]?.rows) return;
        usage[one.key] = event.rows;
        paintUsage(table, rowsNow(), usage);
        // A container that began or ended elsewhere shows in the numbers before any event: the list is read again, once for each such difference.
        const up = read[one.key].rows.filter((row) => row.up);
        const unknown = event.rows.filter((stat) => !up.some((row) => statsFor([stat], row.id))).map((stat) => stat.id);
        const gone = up.filter((row) => row.container.state === 'running' && !statsFor(event.rows, row.id)).map((row) => row.id);
        const ids = [...unknown, ...gone];
        const difference = ids.join(' ');
        if (difference === strangers[one.key]) return;
        const now = Date.now();
        // One that was a reason not long ago waits: the next numbers ask again.
        if (ids.length > 0 && !ids.some((id) => now - (reasons.get(id) ?? -Infinity) >= SAME_AGAIN_MS)) return;
        strangers[one.key] = difference;
        for (const id of ids) reasons.set(id, now);
        if (ids.length > 0) reread.soon();
      },
      onState(next, detail) {
        if (next === 'stopped' && detail.why === 'time') {
          followers[one.key].start();
          return;
        }
        // The lock ends the machine's follow, and the read that follows says so.
        const locked = detail.why === 'locked' || detail.why === 'unlock-ended';
        stoppedWords[one.key] = next === 'stopped' && !locked ? detail.error?.title ?? detail.words : null;
        if (next === 'stopped') {
          usage[one.key] = [];
          paintUsage(table, rowsNow(), usage);
        }
        drawNotes();
      },
    });
    if (follower.state() === 'off') follower.start();
  }

  /** The body of the table for one owner's group, or null when the filter or the account leaves it out. */
  function ownerGroup(one, shown, facts) {
    const found = read[one.key];
    if (found === null || (query.owner !== 'any' && query.owner !== one.key)) return null;
    if (found.locked) return h('tbody', {}, groupHead(one.words, 'hidden'), wideLine(lockedWords(view), 'ct-locked-line'));
    if (found.error) {
      // A missing Podman is one and the same for both owners, and said once.
      if (one.key === 'machine' && found.error.id === 'CTR-101' && read.mine.error?.id === 'CTR-101' && query.owner === 'any') return null;
      return h('tbody', {}, groupHead(one.words, 'not available'), wideLine(podmanWords(found.error, view, one.key)));
    }
    const rows = shown.filter((row) => row.group === one.key);
    if (rows.length === 0 && !found.failed) return null;
    const unreadLine = found.failed && wideLine([
      `${asSentence(found.failed.title)} ${found.failed.detail ?? ''} `,
      h('button', { class: 'btn small', type: 'button', 'data-focus': `retry:${one.key}`, onclick: load }, 'Try again'),
    ]);
    return h('tbody', {}, groupHead(one.words, found.failed ? 'could not be read' : containersNote(rows.length)), unreadLine, projectsOf(rows).map(({ project, rows: members }) => [
      project !== null && projectHead(view, one, project, press),
      members.map((row) => containerLine(row, facts)),
    ]));
  }

  /** Draws the groups that pass the filter, if what they say is not what is drawn. */
  function draw() {
    const all = rowsNow();
    const shown = filterRows(all, query);
    const facts = { view, firewall: read.firewall, host: globalThis.location?.hostname ?? view.host };
    const key = JSON.stringify([
      shown.map((row) => [row.key, row.state, row.health, row.image, row.ports, row.project, row.devbox, row.up, row.since === null ? null : view.time.when(row.since), row.memory]),
      [read.mine, read.machine].map((found) => [found?.locked, found?.error?.id, found?.failed?.title, found?.failed?.detail]),
      read.firewall, query.owner, all.length,
    ]);
    caption.textContent = `Containers, ${shown.length} shown of ${all.length}`;
    table.removeAttribute('aria-busy');

    const services = shown.filter((row) => row.group === 'services');
    const groups = [
      ownerGroup(OWNERS.mine, shown, facts),
      ownerGroup(OWNERS.machine, shown, facts),
      services.length > 0 && h('tbody', {}, groupHead('Services', servicesNote(services.length)), services.map((row) => containerLine(row, facts))),
    ].filter(Boolean);
    box.hidden = groups.length === 0;

    // Nothing at all to show is an invitation; a filter that leaves nothing says how to undo itself.
    // Where no owner here has a Podman to run, neither has anyone a container to make.
    run.hidden = [read.mine, read.machine].every((found) => !found || found.error);
    const filtering = query.q.trim() !== '' || query.owner !== 'any' || query.state !== 'any';
    const nothing = all.length === 0 && !filtering && !read.mine.error && !read.machine?.error && !read.mine.failed && !read.machine?.failed;
    // The locked line says why the machine's are not listed, which no filter would undo.
    const lockedOnly = query.owner === 'machine' && read.machine?.locked;
    words.hidden = !(nothing || (filtering && !lockedOnly && shown.length === 0 && all.length > 0));
    if (nothing) {
      const button = h('button', { class: 'btn default', type: 'button' }, 'Run a container');
      button.addEventListener('click', openRun);
      fill(words, h('p', {}, read.machine?.locked ? 'You have no containers.' : 'No containers yet.'), h('p', {}, button));
    } else if (!words.hidden) {
      fill(words, h('p', { class: 'muted' }, 'No container matches the filter. ', h('button', { class: 'btn link', type: 'button', onclick: clear }, 'Show every container')));
    }

    if (key !== drawn) {
      drawn = key;
      const held = table.contains(document.activeElement) ? document.activeElement.getAttribute('data-focus') : null;
      fill(table, table.querySelector('caption'), table.querySelector('thead'), groups);
      if (held) [...table.querySelectorAll('[data-focus]')].find((node) => node.getAttribute('data-focus') === held)?.focus();
    }
    paintUsage(table, all, usage);
  }

  function filtered() {
    query = { q: input.value, owner: owner.value, state: state.value };
    history.replaceState(history.state, '', listAddress(query));
    if (read !== null) {
      draw();
      say();
    }
  }

  function clear() {
    input.value = '';
    owner.value = 'any';
    state.value = 'any';
    filtered();
    input.focus();
  }

  input.addEventListener('input', filtered);
  owner.addEventListener('change', filtered);
  state.addEventListener('change', filtered);

  /** The containers of `one`. A failure is its group's to say, so that it hides no other owner's containers. */
  async function readOwner(one) {
    if (one.admin && !view.session.admin) return null;
    if (one.admin && !mayReadMachine(view.session)) return { locked: true };
    try {
      return { rows: containerRows(one, await view.api.get(one.base)) };
    } catch (error) {
      // The unlock ran out between the look and the read.
      if (error?.id === 'ADM-106') return { locked: true };
      if (isPodmanError(error)) return { error };
      if (error?.name === 'AbortError') throw error;
      return { failed: error, rows: read?.[one.key]?.rows ?? [] };
    }
  }

  /** Reads everything the list shows. Only the last read counts, whatever order they answer in. */
  async function load() {
    latest += 1;
    const mine = latest;
    try {
      const [own, machine, services, firewall] = await Promise.all([
        readOwner(OWNERS.mine),
        readOwner(OWNERS.machine),
        // A list that cannot say which services run containers still lists the containers.
        view.api.get('/api/1/services').catch(() => null),
        view.api.get('/api/1/firewall').catch(() => null),
      ]);
      if (mine !== latest || view.signal.aborted) return;
      // With nothing answered, the server is what failed, and the page says so.
      const asked = [own, machine].filter((found) => found !== null && !found.locked);
      if (services === null && asked.length > 0 && asked.every((found) => found.failed)) throw asked[0].failed;
      read = {
        mine: own, machine, services: serviceRows(services, Math.floor(Date.now() / 1000)), firewall,
      };
      content.hidden = false;
      if (failed) {
        failed = false;
        view.slot.replaceChildren();
      }
      // A press that is under way keeps its button until its click has come.
      afterPress(() => {
        if (mine !== latest || view.signal.aborted) return;
        draw();
        drawNotes();
        // The follow is read when the first list is, which is when there may be something to follow.
        import('./follow.js').then((following) => {
          if (mine !== latest || view.signal.aborted) return;
          follow(OWNERS.mine, following);
          follow(OWNERS.machine, following);
          drawNotes();
        });
      });
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      // What is drawn stays while the server does not answer; a first read that fails leaves nothing to show.
      if (read === null) content.hidden = true;
      if (!failed) {
        failed = true;
        view.problem(error, { buttons: [h('button', { class: 'btn small', type: 'button', onclick: again }, 'Try again')] });
      }
    }
  }

  function again() {
    view.slot.replaceChildren();
    failed = false;
    content.hidden = false;
    if (read === null) skeleton();
    load();
  }

  /** Runs a change from a button of the table, and reads the list again when it ran. */
  async function press(action, args, runWords, button) {
    view.slot.replaceChildren();
    failed = false;
    const result = await view.api.run(action, args, { words: runWords, button });
    if (result.ok) load();
  }

  const reread = makeRereader(view, load, EVENT_GAP_MS);
  view.on('unlock', load);
  view.on('online', load);
  await load();
  // The palette's "Run a container" comes here.
  if (view.query.has('run') && !view.signal.aborted) {
    history.replaceState(history.state, '', listAddress(query));
    await openRun();
  }
}
