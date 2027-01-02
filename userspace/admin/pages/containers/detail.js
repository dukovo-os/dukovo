// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The page of one container (design 4.4): its buttons and its cards. It is
// read when it opens, after each change, and when a task or a change says that
// something moved, never on a timer. One follow gives what it uses and the
// lines of its log; when the follow says that the container stopped or was
// removed, the page reads it again and says so.

import { fill, h } from '../../dom.js';
import { ApiError } from '../../api.js';
import { atMostEvery } from '../overview/refresh.js';
import { makeActions } from './detail-actions.js';
import { makeHealth, makeOverview, makePorts, makeStorage } from './detail-cards.js';
import { makeEnvironment, makeProcesses } from './detail-env.js';
import { makeLog } from './detail-log.js';
import { makeNetworks } from './detail-networks.js';
import { makeUsage } from './detail-usage.js';
import {
  isPodmanError, lockedWords, mayReadMachine, podmanWords,
} from './gate.js';
import { apiPath, isUp, statsFor } from './model.js';
import { makeRereader } from './reread.js';

/** The least time between two reads that an event asks for. */
const EVENT_GAP_MS = 2000;

/** The least time between two reads for a container that stops, which one that restarts in a loop does all day. */
const RESTART_GAP_MS = 60_000;

/** What an account that is no administrator is told on the page of one of the machine's containers. */
const notForReaders = (session, name) => new ApiError({
  id: 'ADM-122',
  title: 'Only an administrator sees the machine\'s containers',
  detail: `${name} is one of them, and ${session.name}'s account is not an administrator's.`,
  fix: 'Ask an administrator, or open your own containers.',
  status: 403,
});

export async function show(view, { owner, name }) {
  view.head({
    title: name, crumbs: [{ title: 'Containers', path: '/containers' }], commands: true, pill: { words: owner.words, kind: 'ct-owner' },
  });
  if (owner.admin && !view.session.admin) {
    view.problem(notForReaders(view.session, name));
    return;
  }

  let container = null;
  let latest = 0;
  let failed = false;
  let gone = false;
  let removing = false;
  let followed = null;
  let follower = null;
  let firewall = null;

  const status = h('p', { class: 'ct-status', role: 'status', hidden: true });
  const locked = h('div', {}, owner.admin && lockedWords(view, name));
  const podman = h('div', { class: 'ct-notes' });
  const usage = makeUsage();
  const log = makeLog(view, name);
  const actions = makeActions(view, owner, name, {
    after: () => read(),
    cleared() {
      failed = false;
    },
    removing() {
      removing = true;
      read();
    },
  });
  const overview = makeOverview(view);
  const ports = makePorts();
  const networks = makeNetworks(view, owner, () => read());
  const storage = makeStorage();
  const environment = makeEnvironment(view, owner, name);
  const health = makeHealth(view, owner, name, (button) => actions.check(button));
  const processes = makeProcesses(view, owner, name);
  const content = h('div', { class: 'ct', hidden: true },
    status, actions.element,
    h('div', { class: 'cards svc-cards' },
      overview.element, usage.element, ports.element, networks.element, storage.element, environment.element, health.element, processes.element, log.element));
  locked.hidden = true;
  view.main.append(locked, podman, content);

  /** Says `words` above the buttons, with `button` if there is one. */
  function say(words, button = null) {
    status.hidden = words === '';
    fill(status, words, button && [' ', button]);
  }

  function onState(next, detail) {
    if (next === 'on') {
      say('');
      return;
    }
    if (next !== 'stopped' || view.signal.aborted) return;
    const { why } = detail;
    if (why === 'time') {
      follower.start();
    } else if (why === 'container-stopped') {
      // The follow of a container that was stopped already ends at once, after its last lines.
      if (!isUp(container)) return;
      say(`${name} stopped. The log lines up to then are kept.`);
      stoppedRead();
    } else if (why === 'container-removed') {
      removing = true;
      read();
    } else if (why !== 'locked' && why !== 'unlock-ended') {
      say(`CPU, memory and the log are no longer read. ${detail.error?.title ?? detail.words}`,
        h('button', { class: 'btn small', type: 'button', onclick: () => follower.start() }, 'Read them again'));
    }
  }

  /** The follow begins with the page, and again when the container has started since. */
  async function follow() {
    const key = isUp(container) ? `up ${container.started}` : 'down';
    if (key === followed) return;
    const first = followed === null;
    followed = key;
    if (!first && !isUp(container)) return;
    const { followPath, keepFollow } = await import('./follow.js');
    // The page may have been left, or the console locked, while that loaded.
    if (view.signal.aborted || followed !== key) return;
    follower ??= keepFollow(view, {
      path: followPath(owner, { name, logs: true }),
      onState,
      onEvent(event) {
        if (event.kind === 'command') {
          log.again();
        } else if (event.kind === 'line') {
          log.add(event);
        } else if (event.kind === 'skipped') {
          log.skipped(event.count);
        } else if (event.kind === 'stats') {
          const row = statsFor(event.rows, container.id);
          if (row && isUp(container)) usage.add(event.at, row);
        }
      },
    });
    follower.stop();
    follower.start();
  }

  function draw() {
    content.hidden = false;
    actions.set(container);
    overview.set(container);
    usage.setLimit(container.limits?.memory ?? null);
    if (!isUp(container)) usage.stop('It is not running, so it uses nothing.');
    ports.set(container, firewall, globalThis.location?.hostname ?? view.host);
    networks.set(container);
    storage.set(container);
    environment.set(container);
    health.set(container);
    processes.set(container);
    follow();
  }

  /** The container is not there: the page says so in place of itself, and after a removal goes to the list. */
  function showGone(error) {
    gone = true;
    follower?.stop();
    content.hidden = true;
    if (removing) {
      view.notice(`${name} was removed.`, { kind: 'ok' });
      view.go('/containers');
      return;
    }
    view.problem(error, { buttons: [h('a', { class: 'btn small', href: '/containers' }, 'Open the list')] });
  }

  function showLocked() {
    follower?.stop();
    followed = null;
    content.hidden = true;
    locked.hidden = false;
  }

  /** Reads the container and draws it. Only the last read counts, whatever order they answer in. */
  async function read() {
    if (gone) return;
    latest += 1;
    const mine = latest;
    if (owner.admin && !mayReadMachine(view.session)) {
      showLocked();
      return;
    }
    try {
      const [answer, rules] = await Promise.all([view.api.get(apiPath(owner, name)), view.api.get('/api/1/firewall').catch(() => null)]);
      if (mine !== latest || view.signal.aborted) return;
      container = answer;
      firewall = rules;
      locked.hidden = true;
      fill(podman);
      if (failed) {
        failed = false;
        view.slot.replaceChildren();
      }
      draw();
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      if (error?.id === 'CTR-103') {
        showGone(error);
      } else if (error?.id === 'ADM-106') {
        showLocked();
      } else if (isPodmanError(error)) {
        content.hidden = true;
        follower?.stop();
        followed = null;
        fill(podman, podmanWords(error, view, owner.key));
      } else if (!failed) {
        // What is drawn stays while the server does not answer.
        failed = true;
        view.problem(error, { buttons: [h('button', { class: 'btn small', type: 'button', onclick: again }, 'Try again')] });
      }
    }
  }

  function again() {
    view.slot.replaceChildren();
    failed = false;
    read();
  }

  const reread = makeRereader(view, read, EVENT_GAP_MS);
  const stoppedRead = atMostEvery(reread.now, RESTART_GAP_MS);
  view.signal.addEventListener('abort', stoppedRead.stop, { once: true });
  view.on('unlock', read);
  view.on('online', read);
  await read();
}
