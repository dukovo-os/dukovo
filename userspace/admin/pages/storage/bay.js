// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What an administrator does with a disk's bay: blinking its light, taking the
// disk out while the machine runs, and looking for disks that were put in.
// Taking out and looking can take a minute, so admind may answer with a task,
// whose end is waited for before anything is said of the disks.

import { h } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { openModal } from '../../shell/dialogs.js';
import { cardMates, foundWords, inPlace, usesOf } from './bay-model.js';
import { dialog } from './replace.js';

const running = (task) => task.state === 'waiting' || task.state === 'running';

/** Resolves with whether the task `id` did its work, when it ends. */
function ended(view, id) {
  return new Promise((resolve) => {
    const see = (task) => {
      if (task?.id === id && !running(task)) resolve(task.state === 'done');
    };
    view.on('task', see);
    // It may have ended before the events were listened for; if it cannot be read, its event still comes.
    view.api.get(`/api/1/tasks/${id}`).then(see, () => {});
  });
}

/** Blinks the light at the bay of `disk`, or stops it; gives whether it was done. */
export async function blinkBay(view, disk, { button, slot }) {
  const to = disk.bay.locate ? 'off' : 'on';
  const words = to === 'on'
    ? { unlock: `blink the bay light of ${disk.name}`, done: 'The bay light blinks.' }
    : { unlock: `turn off the bay light of ${disk.name}`, done: 'The bay light is off.' };
  const result = await view.api.run('storage.disk-blink', { disk: disk.name, to }, { button, where: { slot }, words });
  return result.ok;
}

/** The dialog for a disk that cannot be taken out, which says what uses it. */
function inUse(disk, uses) {
  return dialog(`${disk.name} is in use`, [
    h('p', {}, 'It cannot be taken out while these use it:'),
    h('ul', { class: 'sto-items' }, uses.map((words) => h('li', {}, words))),
  ]);
}

/**
 * Asks, and takes `disk` of `answer` (`storage show`) out, or says why it
 * cannot be. Then the Storage page is shown.
 */
export async function takeOut(view, disk, answer) {
  const mates = cardMates(disk, answer);
  const uses = [disk, ...mates].flatMap((one) => usesOf(one, answer));
  if (uses.length > 0) {
    await openModal(inUse(disk, uses));
    return;
  }
  const { name, bay } = disk;
  const gone = `${name} can be taken out now`;
  let task = null;
  const agreed = await openFormDialog(view, {
    title: `Take out ${name}?`,
    lead: [
      `The disk stops and leaves the list. ${bay.light ? 'Its bay light blinks until it is out.' : `It is ${inPlace(bay)}.`}`,
      ...(mates.length > 0 ? [`It shares a card with ${mates.map((one) => one.name).join(', ')}, which ${mates.length === 1 ? 'goes' : 'go'} with it.`] : []),
    ],
    label: 'Take out',
    command: { action: 'storage.disk-remove', args: { disk: name } },
    async submit(button, slot) {
      const result = await view.api.run('storage.disk-remove', { disk: name }, {
        button, where: { slot }, words: { unlock: `take ${name} out`, running: `Taking out ${name}`, done: gone, unchanged: gone, busy: 'Taking out…' },
      });
      task = result.task ?? null;
      return result.ok;
    },
  });
  if (!agreed) return;
  if (task !== null) {
    if (!(await ended(view, task))) {
      view.notice(`${name} was not taken out.`, { kind: 'warn', action: { label: 'Open Tasks', run: () => view.openTask(task) } });
      return;
    }
    view.notice(gone, { kind: 'ok' });
  }
  view.go('/storage');
}

/** Looks for disks that were put in and says which are new; `before` is what `storage show` gave last. */
export async function lookForDisks(view, before, { button, slot }) {
  // What is found is said by name below, so the runner says nothing of its own when it is done.
  const result = await view.api.run('storage.rescan', {}, {
    button, where: { slot }, words: { unlock: 'look for disks', running: 'Looking for disks', done: '', unchanged: '', busy: 'Looking…' },
  });
  if (!result.ok) return false;
  if (result.task !== undefined && !(await ended(view, result.task))) return false;
  view.notice(foundWords(before, await view.api.get('/api/1/storage')), { kind: 'ok' });
  return true;
}
