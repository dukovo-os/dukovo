// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// When the Containers pages read again (ADR 1150): after a change, and when a
// task that may have touched containers ends. A tab that is hidden reads
// nothing until it is seen again, since each read of the machine's is an
// elevated command and an audit line.

import { isRunning } from '../../lib/tasks-model.js';
import { atMostEvery } from '../overview/refresh.js';

const PODMAN = 'io.podman.podman';

// The actions whose tasks change what these pages list, by the start of their IDs.
const CONTAINER_ACTIONS = ['containers.', 'containers-machine.', 'service.'];

/** Whether the task of the `event: task` is about containers. An app's task names its app only when the task is read. */
async function aboutContainers(view, { id, action = '' }) {
  if (CONTAINER_ACTIONS.some((start) => action.startsWith(start))) return true;
  if (!action.startsWith('apps.')) return false;
  const task = await view.api.get(`/api/1/tasks/${id}`).catch(() => null);
  return task?.args?.id === PODMAN;
}

/**
 * Has `read` called for the page `view` when something may have moved, at
 * most once every `gap` milliseconds. Gives `{now}`, which calls `read` at
 * once, or when the tab is next seen, for a reason of the page's own.
 */
export function makeRereader(view, read, gap) {
  let owed = false;
  const tab = document;
  const hidden = () => tab.visibilityState === 'hidden';
  const now = () => {
    if (hidden()) owed = true;
    else read();
  };
  const paced = atMostEvery(now, gap);
  // What comes while the tab is hidden uses none of the pace, so that a tab that is seen again reads at once.
  const soon = () => {
    if (hidden()) owed = true;
    else paced();
  };
  const seen = () => {
    if (!owed || hidden()) return;
    owed = false;
    paced();
  };
  tab.addEventListener('visibilitychange', seen);
  view.signal.addEventListener('abort', () => {
    tab.removeEventListener('visibilitychange', seen);
    paced.stop();
  }, { once: true });
  view.on('change', soon);
  view.on('task', async (event) => {
    if (isRunning(event)) return;
    if (await aboutContainers(view, event) && !view.signal.aborted) soon();
  });
  return { now, soon };
}
