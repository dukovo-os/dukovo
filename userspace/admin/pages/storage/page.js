// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Storage (design 4): /storage is the cards of use, the disks drawn to scale
// and the log's own space, /storage/DISK the same with that disk's details
// open beside the list (in a view of its own on a phone). The page reads
// `storage show` when it opens, every 30 seconds while the tab is shown,
// when a change or a task says that something moved and after each of its
// own actions; what is drawn changes only when what it says does, so that
// a button in hand stays in hand. The use over 30 days, for the projection,
// and the reads and writes of the last hour are read beside it. A machine
// with a RAID controller also has `storage.raid` read with the disks: its
// cards, banner and the words of a disk that is a RAID volume come from
// raid-model.js and raid.js, which are read only when an answer lists a
// controller; a machine with none, or an answer that cannot be read, shows
// the page as it was. An administrator's changes to a controller are
// raid-actions.js's, read with the cards.

import { fill, h, icon } from '../../dom.js';
import { PAGES } from '../../pages.js';
import { atMostEvery, usageDue } from '../overview/refresh.js';
import { makeDisks } from './disks.js';
import {
  bannersOf, cardsOf, diskHref, diskNamed, findDisk, rowsOf,
} from './model.js';
import { makeScrubber } from './scrub.js';
import { makeUse } from './use.js';

/** The answer of `storage.raid`. */
const RAID = '/api/1/storage/raid';

/** How often `storage show` is read again while the tab is shown. */
const READ_MS = 30_000;

/** How often the reads and writes are read again, and how often it is asked whether the 30 days are due. */
const USAGE_MS = 60_000;

/** The least time between two reads that an event asks for. */
const EVENT_GAP_MS = 2000;

/** Whether the page with the id `id` is in this console. */
const hasPage = (id) => PAGES.some((entry) => entry.id === id && entry.load !== null);

/** The disk that a banner's Check button was pressed for, which its page checks when it opens. */
let checkOnOpen = null;

/** The grey bars that stand where a card's words are read. */
const bars = () => [0, 1].map(() => h('span', { class: 'sto-bar wide' }));

/** The answer of `storage.usage`, or an empty one for a machine that has kept no history (ADM-123). */
const keptOrNone = (error) => {
  if (error?.id === 'ADM-123') return [];
  throw error;
};

export async function show(view) {
  if (view.rest === 'encryption') return (await import('./encryption.js')).show(view);
  const name = diskNamed(view.rest);
  const links = { hardware: hasPage('hardware'), backups: hasPage('snapshots') };
  let answer = null;
  let usage30 = null;
  let latest = 0;
  let reading = null;
  let failed = false;
  let lastThirty = 0;
  let lastBanner = null;
  let panel = null;
  let diskCode = null;
  let loadingDisk = null;
  let missing = false;
  let raid = null;
  let raidCode = null;
  let loadingRaid = null;
  let lastHead = null;

  /** The steps to use or replace a disk, read when first asked for; an administrator's can light a bay. */
  const steps = async (kind, detail) => (await import('./replace.js')).openSteps(kind, {
    ...detail,
    blink: view.session.admin && (async (...call) => {
      const done = await (await import('./bay.js')).blinkBay(view, ...call);
      if (done) read();
      return done;
    }),
  });
  const useNew = h('button', { class: 'btn', type: 'button' }, icon('plus'), 'Use a new disk…');
  useNew.addEventListener('click', () => steps('new', { answer, backups: links.backups }));
  const create = h('button', { class: 'btn', type: 'button' }, icon('plus'), 'Create a RAID volume');
  create.addEventListener('click', () => raidCode.view.create(raidCreateOn()));
  const look = h('button', { class: 'btn', type: 'button' }, 'Look for disks');
  look.addEventListener('click', async () => {
    view.slot.replaceChildren();
    try {
      const { lookForDisks } = await import('./bay.js');
      if (await lookForDisks(view, answer, { button: look, slot: view.slot })) await read();
    } catch (error) {
      view.problem(error);
    }
  });
  /** The page's head, with the pill of a RAID disk that failed or a volume that is not in order. */
  const drawHead = (pill = null, buttons = [useNew]) => view.head(name === null
    ? { title: 'Storage', commands: true, buttons, pill }
    : { title: name, crumbs: [{ title: 'Storage', path: '/storage' }], commands: true, buttons, pill });
  drawHead();
  lastHead = JSON.stringify([null, [useNew.textContent]]);

  const scrubber = makeScrubber(view, { changed: () => read(), repaint: () => answer && draw() });
  const use = makeUse(view);
  const disks = makeDisks({ backups: links.backups });
  const logCard = h('section', { class: 'card', id: 'log', 'aria-labelledby': 'sto-log-h' },
    h('h2', { id: 'sto-log-h' }, 'The log\'s own space'), h('div', { class: 'sto-log-body', 'aria-hidden': 'true' }, bars()));
  const banner = h('div', { class: 'sto-banner' });
  const raidSlot = h('div', { class: 'sto-raid-slot' });
  const side = h('div', { class: 'sto-side' }, name !== null && h('section', { class: 'card', 'aria-hidden': 'true' }, bars()));
  const list = h('div', { class: 'sto-list' }, disks.element);
  const content = h('div', { class: `sto${name === null ? '' : ' sto-opened'}` });
  view.main.append(content);
  if (name === null && view.session.admin) {
    view.main.append(h('p', {}, h('a', { href: '/storage/encryption' }, 'Encryption of the system\'s disk')));
  }
  use.frame();
  disks.frame();
  fill(content, banner, h('div', { class: 'sto-top' }, use.element), raidSlot, name === null ? list : h('div', { class: 'sto-split' }, list, side), logCard);

  /** The banner, the worst thing first, when what it says has changed. */
  function drawBanner() {
    const found = raidBannerOf() ?? bannersOf(answer, { scrubbing: scrubber.mounts(), time: view.time })[0] ?? null;
    const key = JSON.stringify(found);
    if (key === lastBanner) return;
    lastBanner = key;
    if (found === null) {
      banner.replaceChildren();
      return;
    }
    // A reader cannot check a disk or scrub a volume, and so is not offered them.
    const buttons = found.buttons.filter((one) => view.session.admin || ['replace', 'open', 'raid-replace', 'raid-see'].includes(one.id)).map((one) => {
      if (one.id === 'scrub') return scrubber.button(one.mount, one.label, { kind: 'small' });
      if (one.id === 'raid-see') return h('a', { class: 'btn small', href: '/storage#foreign' }, one.label);
      if (one.id === 'raid-replace' || one.id === 'raid-blink') {
        const how = h('button', { class: 'btn small', type: 'button', id: `sto-banner-${one.id}` }, one.label);
        how.addEventListener('click', () => {
          if (one.id === 'raid-blink') raidCode.view.blink(one.n, one.disks, how);
          // The walk changes the machine; a reader gets the steps in words.
          else if (view.session.admin) raidCode.view.replace(one.n, one.disks[0]);
          else steps('replace', { answer, raid: { bays: one.disks.map((disk) => disk.bay), volume: null } });
        });
        return how;
      }
      if (one.id === 'open') return h('a', { class: 'btn small', href: diskHref(one.disk) }, one.label);
      const button = h('button', { class: 'btn small', type: 'button' }, one.label);
      button.addEventListener('click', () => {
        if (one.id === 'replace') steps('replace', { answer, disk: name });
        else if (name === one.disk) panel?.check();
        else {
          checkOnOpen = one.disk;
          view.go(diskHref(one.disk));
        }
      });
      return button;
    });
    fill(banner, h('div', { class: `banner ${found.tone}`, role: 'status' },
      icon(found.tone === 'info' ? 'info' : 'warn'),
      h('div', {}, h('p', {}, h('b', {}, found.lead), ' ', found.detail), buttons.length > 0 && h('div', { class: 'btns' }, buttons))));
    scrubber.paint();
  }

  /** The worst thing the controllers say, as a banner of this page's shape, or null. */
  const raidBannerOf = () => raidCode?.view.banner(raid, { time: view.time }) ?? null;

  /** The controller a new volume goes on: the first with a disk that is ready. */
  const raidCreateOn = () => (raid.controllers.find((entry) => entry.disks.some((disk) => disk.state === 'unconfigured-good')) ?? raid.controllers[0]).n;

  /**
   * The head's buttons: a new volume where there is a controller, a look for
   * disks on the list where `storage show` knows of bays, and the steps for a
   * disk the system sees itself.
   */
  function headButtons() {
    if (!view.session.admin) return [useNew];
    const bays = name === null && (answer?.disks ?? []).some((disk) => disk.bay !== undefined);
    const own = [...(bays ? [look] : []), useNew];
    if (!(raidCode !== null && raid?.controllers?.length > 0)) return own;
    const volumes = raidCode.model.raidVolumes(raid);
    return (answer?.disks ?? []).some((disk) => !volumes.has(disk.name)) ? [create, ...own] : [create, ...(bays ? [look] : [])];
  }

  /** Draws the head again when its pill or buttons have changed. */
  function drawButtons() {
    const pill = raidCode?.view.pill(raid) ?? null;
    const buttons = headButtons();
    const key = JSON.stringify([pill, buttons.map((one) => one.textContent)]);
    if (key === lastHead) return;
    lastHead = key;
    drawHead(pill, buttons);
  }

  /** Draws the RAID cards. A disk's page has no room for them: the list is the way to them. */
  function drawRaid() {
    raidCode?.view.set(raid, { storage: answer, time: view.time, cards: name === null });
    drawButtons();
  }

  /** Reads the code of the RAID cards the first time an answer lists a controller, and draws them when it is here. */
  function loadRaid() {
    loadingRaid ??= Promise.all([import('./raid-model.js'), import('./raid.js')]).then(([model, code]) => {
      raidCode = {
        model,
        view: code.makeRaid(view, {
          reread: () => read(),
          changed: () => {
            drawBanner();
            drawRaid();
          },
        }),
      };
      raidSlot.append(raidCode.view.element);
      if (answer !== null && !view.signal.aborted) draw();
    }, (error) => {
      loadingRaid = null;
      view.problem(error);
    });
  }

  /** The RAID volumes by the disk name they appear as, for the disk cards; none when there is no RAID. */
  const raidsOf = () => (raidCode === null ? null : raidCode.model.raidVolumes(raid));

  /** The panel of the disk `name`, made when the page first has it, or the words that say there is none. */
  function drawPanel() {
    if (name === null) return;
    if (findDisk(answer, name) === null) {
      panel = null;
      missing = true;
      fill(side, h('section', { class: 'card' },
        h('h2', {}, `There is no disk called ${name}`),
        h('p', {}, 'The machine has no disk of that name now. A disk that was unplugged is gone from the list.'),
        h('div', { class: 'btns' }, h('a', { class: 'btn', href: '/storage' }, 'Back to the disks'))));
      return;
    }
    if (diskCode === null) {
      loadDisk();
      return;
    }
    if (panel === null || missing) {
      missing = false;
      panel = diskCode.makeDisk(view, { name, scrubber, steps, reread: () => read(), links });
      fill(side, h('a', { class: 'btn sto-back', href: '/storage' }, 'Back to the disks'), panel.element);
      if (checkOnOpen === name && view.session.admin) {
        checkOnOpen = null;
        panel.check();
      }
    }
    panel.set(answer, raidsOf());
  }

  /** Reads the code of a disk's panel the first time it is wanted, and draws the panel when it is here. */
  function loadDisk() {
    loadingDisk ??= import('./disk.js').then((code) => {
      diskCode = code;
      if (answer !== null && !view.signal.aborted) drawPanel();
    }, (error) => {
      loadingDisk = null;
      view.problem(error);
    });
  }

  /** Reads the log's code, and then the log, which takes its place in the card. */
  function loadLog() {
    import('./log.js').then(({ makeLog }) => {
      if (!view.signal.aborted) makeLog(view, logCard).load();
    }, (error) => view.problem(error));
  }

  /** Draws `answer`. */
  function draw() {
    drawBanner();
    use.set(cardsOf(answer, usage30, { scrubbing: scrubber.mounts() }));
    drawRaid();
    disks.set(rowsOf(answer, raidsOf()), name);
    drawPanel();
  }

  /** Reads the disks. Only the last read counts, whatever order they answer in. */
  function read() {
    latest += 1;
    const mine = latest;
    reading = readDisks(mine);
    return reading;
  }

  /** The RAID answer, or undefined when it cannot be read (an older admind has no such route): the page is then as it was. */
  function readRaid() {
    return view.api.get(RAID).catch((error) => {
      if (error?.name === 'AbortError') throw error;
      return undefined;
    });
  }

  async function readDisks(mine) {
    try {
      const [found, raidFound] = await Promise.all([view.api.get('/api/1/storage'), readRaid()]);
      if (mine !== latest) return reading;
      answer = found;
      // An answer that could not be read leaves what was read before, so that a controller that answers late does not take the cards away.
      if (raidFound !== undefined) raid = raidFound;
      if (Array.isArray(raid?.controllers) && raid.controllers.length > 0) loadRaid();
      if (failed) {
        failed = false;
        view.slot.replaceChildren();
        content.hidden = false;
      }
      draw();
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return reading;
      // What is drawn stays while the server does not answer; a first read that fails leaves nothing to show.
      if (answer === null) content.hidden = true;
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
    read();
  }

  /** Reads the last hour of reads and writes and, when it is due, the 30 days of use that the projections are made from. */
  async function readUsage() {
    try {
      use.setUsage(await view.api.get('/api/1/storage/usage/1h').catch(keptOrNone));
    } catch (error) {
      if (error?.name !== 'AbortError') use.fail(error);
    }
    if (!usageDue(lastThirty, Date.now(), '24h')) return;
    lastThirty = Date.now();
    try {
      usage30 = await view.api.get('/api/1/storage/usage/30d').catch(keptOrNone);
      if (answer !== null) draw();
    } catch {
      // Without the history the cards say nothing of the rate; the use itself is still right.
    }
  }

  const soon = atMostEvery(read, EVENT_GAP_MS);
  view.signal.addEventListener('abort', soon.stop, { once: true });
  view.on('change', soon);
  view.every(READ_MS, read);
  view.every(USAGE_MS, readUsage);
  scrubber.load();
  loadLog();
  readUsage();
  await read();
}
