// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Checkpoint and restore (design 4.4): the two dialogs. Both changes are
// tasks, whose end is followed in the dialog (lib/steps.js), so that a
// refusal is read where it was asked for: it stays open on a failure and
// closes when the task has done its work.

import { fill, h, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { bytesWords } from '../../lib/size-words.js';
import { runSteps } from '../../lib/steps.js';
import { actionId, isUp, secondsOf } from './model.js';

/** Where a checkpoint saved to a file goes, for `owner`. */
export const folderOf = (owner) => (owner.key === 'machine' ? '/shared/checkpoints' : 'the checkpoints folder in your home');

/**
 * What a refusal of a restore means, beyond the command's own words: `id` is
 * the ID its last `line` ends with. Null for one that says enough.
 */
export function refusalWords(id, line) {
  if (id === 'CTR-111') return 'The checkpoints folder or the file cannot be used: the file must be one that this account saved or could have made, directly in that folder.';
  if (id !== 'CTR-106') return null;
  // containers/checkpoint.rs names a volume; Podman's own words are about the container's name.
  const volume = /the volume (\S+) exists already/.exec(line)?.[1];
  if (volume) {
    return `The volume ${volume} is still here, and restoring would have to write over it. Remove it on the Volumes page, then restore again. Its data is deleted with it, so keep a copy of what you need.`;
  }
  const name = /"([^"]+)"/.exec(line)?.[1] ?? 'A container of that name';
  return `${name} is still here: give a new name, or remove it first.`;
}

const checkRow = (input, words, hint = null) => h('div', { class: 'ct-option' },
  h('label', { class: 'check' }, input, words),
  hint && h('p', { class: 'hint' }, hint));

const box = (on = false) => h('input', { type: 'checkbox', checked: on });

/** Runs the one task `action` in `slot` and gives how it ended: `{done, id}`, `id` being the error ID of a failure. */
async function runTask(view, slot, { title, action, args, words }) {
  const steps = runSteps(view, [{
    title, action, args, wait: 'task', words,
  }]);
  slot.hidden = false;
  fill(slot, steps.element);
  const outcome = await steps.finished;
  const last = [...(outcome.answers[0]?.log ?? [])].reverse().find((line) => String(line).trim() !== '') ?? '';
  return { done: outcome.done, id: /\(([A-Z]{2,5}-\d{3})\)\s*$/.exec(last)?.[1] ?? null, line: last };
}

/** Asks how to checkpoint `container` and does it; `done()` is told after. */
export async function openCheckpoint(view, { owner, container, done }) {
  const { name } = container;
  const running = box(true);
  const toFile = box();
  const connections = box();
  const action = actionId(owner, 'checkpoint');
  const argsNow = () => ({
    name,
    ...(running.checked ? { leave_running: true } : {}),
    ...(connections.checked ? { tcp_established: true } : {}),
    ...(toFile.checked ? { to_file: true } : {}),
  });
  const progress = h('div', { hidden: true });
  let line = '';
  const made = await openFormDialog(view, {
    title: `Checkpoint ${name}`,
    icon: 'snapshots',
    lead: ['Writes the container\'s running state, so that it can start again from this moment.'],
    fields: [
      checkRow(running, 'Keep it running'),
      checkRow(toFile, 'Save to a file', `In ${folderOf(owner)}. The file holds the container's memory, including any passwords in it. Only you can read it.`),
      checkRow(connections, 'Include open connections', 'Connections then go on after a restore, on a machine that has the container\'s address.'),
      progress,
    ],
    label: 'Checkpoint',
    command: () => ({ action, args: argsNow() }),
    async submit() {
      const outcome = await runTask(view, progress, {
        title: `Checkpoint ${name}`,
        action,
        args: argsNow(),
        words: {
          unlock: `checkpoint ${name}`, busy: 'Checkpointing…', running: `Checkpointing ${name}`, failed: `${name} was not checkpointed`,
        },
      });
      line = toFile.checked ? outcome.line : '';
      return outcome.done;
    },
  });
  if (!made) return;
  view.notice([`${name} was checkpointed.`, line].filter(Boolean).join(' '), { kind: 'ok' });
  done();
}

/** Asks what to restore from, and does it; `done()` is told after. */
export async function openRestore(view, { owner, container, done }) {
  const { name } = container;
  let files = [];
  try {
    files = await view.api.get(`${owner.base}/checkpoints`);
  } catch (error) {
    view.problem(error);
    return;
  }
  if (view.signal.aborted) return;
  files = Array.isArray(files) ? files : [];
  // A container that is up is not restored over; it has to be stopped first.
  const mayUseLast = container.checkpointed === true && !isUp(container);
  const radioName = uniqueId('ct-from');
  const radio = (value, on) => h('input', {
    type: 'radio', name: radioName, value, checked: on,
  });
  const fromLast = mayUseLast ? radio('last', true) : null;
  const fromFile = radio('file', !mayUseLast);
  const fileId = uniqueId('ct-file');
  const nameId = uniqueId('ct-name');
  const choose = h('select', { id: fileId, class: 'input' }, files.map((one) => {
    const made = secondsOf(one.made);
    return h('option', { value: one.file }, [one.file, bytesWords(one.size), made === null ? null : view.time.when(made)].filter(Boolean).join(' · '));
  }));
  choose.value = files[0]?.file ?? '';
  const newName = h('input', { id: nameId, class: 'input', type: 'text', autocomplete: 'off', spellcheck: 'false' });
  const connections = box();
  const fileFields = h('div', { class: 'ct-file-fields' },
    files.length === 0
      ? h('p', { class: 'muted' }, `There is no checkpoint file in ${folderOf(owner)}.`)
      : [
        h('div', { class: 'field' }, h('label', { for: fileId }, 'File'), choose,
          h('p', { class: 'hint' }, `The files in ${folderOf(owner)}. Copy one there from another machine to move a container.`)),
        h('div', { class: 'field' }, h('label', { for: nameId }, 'New name'), newName,
          h('p', { class: 'hint' }, 'Left empty, the container has the name it had.')),
      ]);
  const usesFile = () => fromFile.checked;
  fileFields.hidden = !usesFile();
  const sync = () => { fileFields.hidden = !usesFile(); };
  fromFile.addEventListener('change', sync);
  fromLast?.addEventListener('change', sync);

  const callNow = () => {
    const connected = connections.checked ? { tcp_established: true } : {};
    if (!usesFile()) return { action: actionId(owner, 'restore'), args: { name, ...connected } };
    if (files.length === 0) return null;
    const as = newName.value.trim();
    return { action: actionId(owner, 'restore-file'), args: { file: choose.value, ...(as ? { name: as } : {}), ...connected } };
  };
  const last = container.checkpointed === true;
  const progress = h('div', { hidden: true });
  const meaning = h('p', { class: 'note', role: 'status', hidden: true });
  const restored = await openFormDialog(view, {
    title: 'Restore a container',
    icon: 'undo',
    lead: ['Starts a container again from the moment a checkpoint was made. A volume that the checkpoint holds and that still exists has to be removed first.'],
    fields: [
      h('fieldset', { class: 'choices' }, h('legend', {}, 'Restore from'),
        fromLast && h('label', { class: 'check' }, fromLast, `${name}'s last checkpoint`),
        h('label', { class: 'check' }, fromFile, 'A file'),
        last && !mayUseLast && h('p', { class: 'hint' }, `Stop ${name} to restore it from its last checkpoint.`)),
      fileFields,
      checkRow(connections, 'Include open connections'),
      h('div', { class: 'banner warn' }, h('p', {}, 'Restore only files you trust: the container runs with the rights it had.')),
      progress,
      meaning,
    ],
    label: 'Restore',
    command: callNow,
    async submit() {
      const call = callNow();
      if (call === null) return false;
      meaning.hidden = true;
      const what = call.args.name ?? (usesFile() ? 'the container' : name);
      const outcome = await runTask(view, progress, {
        title: `Restore ${what}`,
        ...call,
        words: {
          unlock: `restore ${what}`, busy: 'Restoring…', running: `Restoring ${what}`, failed: `${what} was not restored`,
        },
      });
      const words = refusalWords(outcome.id, outcome.line);
      if (words) {
        meaning.textContent = words;
        meaning.hidden = false;
      }
      return outcome.done;
    },
  });
  if (!restored) return;
  view.notice('The container was restored.', { kind: 'ok' });
  done();
}
