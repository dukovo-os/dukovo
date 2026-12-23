// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The questions the RAID cards ask before a change: taking a disk offline,
// using a disk with RAID again, renaming, caching and deleting a volume, the
// patrol read's schedule, importing and clearing the setups of another
// controller, and testing several disks. Each is lib/form-dialog.js's; a
// change that loses data asks for a name to be typed. Read when the first of
// them is opened.

import { h, icon, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { counted } from '../../lib/size-words.js';
import {
  controllerName, diskArgs, disksOfVolume, foreignModel, testable, typedFor, volumeOfDisk,
} from './raid-actions-model.js';
import { bayOf } from './raid-actions.js';
import { baysWords, levelWords, listWords, volumeNameOf } from './raid-model.js';

const lower = (words) => words.charAt(0).toLowerCase() + words.slice(1);

/** Opens a dialog whose button runs `call()`, `{id, args, unlock, done}`, or says why nothing can run (`{problem}`). */
function ask(actions, {
  call, ...options
}) {
  return openFormDialog(actions.view, {
    ...options,
    command: () => {
      const made = call();
      return made.problem ? null : { action: `storage.raid-${made.id}`, args: made.args };
    },
    async submit(button, slot) {
      const made = call();
      if (made.problem) {
        slot.append(h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, made.problem)));
        return false;
      }
      return actions.run(made.id, made.args, {
        button, slot, unlock: made.unlock, done: made.done,
      });
    },
  });
}

export function askOffline(actions, entry, disk, volume) {
  const place = bayOf(disk);
  return ask(actions, {
    title: `Take the disk in ${place} offline?`,
    icon: 'warn',
    lead: volume
      ? `The controller stops using it, and the volume ${volumeNameOf(volume)} goes on with less to spare: one more failure can lose its data. A hot spare may take its place.`
      : 'The controller stops using it.',
    label: 'Take it offline',
    danger: true,
    call: () => ({ id: 'disk', args: { ...diskArgs(entry, disk), to: 'offline' }, unlock: `take ${place} offline`, done: `The disk in ${place} is offline.` }),
  });
}

export function askWithRaid(actions, entry, disk) {
  const place = bayOf(disk);
  return ask(actions, {
    title: `Use the disk in ${place} with RAID again?`,
    icon: 'warn',
    lead: 'The disk becomes Ready, for a new volume or as a hot spare. The system no longer sees it as a disk of its own, and what is on it is lost once it is in a volume.',
    label: 'Use with RAID',
    danger: true,
    call: () => ({ id: 'disk', args: { ...diskArgs(entry, disk), to: 'with-raid' }, unlock: `use ${place} with RAID`, done: `The disk in ${place} is ready.` }),
  });
}

/** A text field with a label and a line under it. */
function textField(label, value, hint, attributes = {}) {
  const id = uniqueId('sto-field');
  const input = h('input', { id, class: 'input', type: 'text', value, autocomplete: 'off', spellcheck: 'false', 'aria-describedby': `${id}-hint`, ...attributes });
  return { input, element: h('div', { class: 'field' }, h('label', { for: id }, label), input, h('span', { id: `${id}-hint`, class: 'hint' }, hint)) };
}

/** A list of choices with `value` chosen. */
function selectField(label, value, choices) {
  const id = uniqueId('sto-select');
  const select = h('select', { id, class: 'input' }, choices.map(([key, words]) => h('option', { value: key, selected: key === value }, words)));
  select.value = value;
  return { input: select, element: h('div', { class: 'field' }, h('label', { for: id }, label), select) };
}

export function askRename(actions, entry, volume) {
  const name = textField('Name', volume.name ?? '', 'At most 15 characters, shown on this page and in the controller\'s own setup.', { maxlength: '15' });
  return ask(actions, {
    title: `Rename ${volumeNameOf(volume)}`,
    lead: 'The name is the controller\'s label for the volume. The disk the system sees keeps its name.',
    fields: [name.element],
    label: 'Rename',
    call: () => {
      const wanted = name.input.value;
      // The command's own rule, so that the dialog says it before anything runs.
      if (!/^$|^[!-~](?:[ -~]{0,13}[!-~])?$/.test(wanted)) return { problem: 'A name is at most 15 printable characters, with no space at its ends.' };
      return { id: 'set', args: { controller: entry.n, volume: volume.target, name: wanted }, unlock: `rename ${volumeNameOf(volume)}`, done: 'The volume was renamed.' };
    },
  });
}

export function askCache(actions, entry, volume) {
  const write = selectField('Writes', volume.default_write ?? volume.write ?? 'through', [['back', 'Held in the cache first (write back)'], ['through', 'Straight to disk (write through)']]);
  const read = selectField('Reads', volume.read ?? 'none', [['ahead', 'Read ahead'], ['none', 'No reading ahead']]);
  const disk = selectField('The disks\' own caches', volume.disk_cache ?? 'default', [['default', 'As the disks are set'], ['on', 'On'], ['off', 'Off']]);
  const was = { write: write.input.value, read: read.input.value, disk_cache: disk.input.value };
  return ask(actions, {
    title: `Cache policy of ${volumeNameOf(volume)}`,
    lead: 'Writes held in the cache are faster. The controller writes straight to disk anyway while its battery cannot keep them.',
    fields: [write.element, read.element, disk.element],
    label: 'Change the policy',
    call: () => {
      const now = { write: write.input.value, read: read.input.value, disk_cache: disk.input.value };
      const changed = Object.fromEntries(Object.entries(now).filter(([key, value]) => value !== was[key]));
      if (Object.keys(changed).length === 0) return { problem: 'Nothing is changed yet.' };
      return { id: 'set', args: { controller: entry.n, volume: volume.target, ...changed }, unlock: `change the cache of ${volumeNameOf(volume)}`, done: 'The cache policy was changed.' };
    },
  });
}

export function askDelete(actions, entry, volume) {
  const name = volumeNameOf(volume);
  const typed = typedFor(volume);
  return ask(actions, {
    title: `Delete the volume ${name}?`,
    icon: 'warn',
    lead: [`Everything on ${name} (${levelWords(volume.level)}, ${lower(baysWords(disksOfVolume(entry, volume)))}) is lost and cannot be brought back. Its disks become Ready.`,
      ...(volume.os ? [`The system's disk ${volume.os} goes with it.`] : [])],
    label: 'Delete the volume',
    danger: true,
    typed: { name: typed, label: `Type ${typed} to go on`, why: 'The name is typed so that the volume is not deleted by a slip.' },
    // Its size too, so that another volume that has its number by now is not deleted.
    call: () => ({ id: 'delete', args: { controller: entry.n, volume: volume.target, ...(volume.size ? { size: volume.size } : {}), confirm: typed }, unlock: `delete ${name}`, done: `The volume ${name} was deleted.` }),
  });
}

const DAY = 86400;

export function askSchedule(actions, entry) {
  const patrol = entry.patrol ?? {};
  const mode = selectField('Patrol reads', patrol.mode ?? 'auto', [['auto', 'By themselves'], ['manual', 'Only when started by hand'], ['off', 'Off']]);
  const every = textField('Days between runs', patrol.every ? String(Math.max(1, Math.round(patrol.every / DAY))) : '7', 'Used when they run by themselves.', { inputmode: 'numeric' });
  const next = textField('Next run in how many hours (optional)', '', 'Left empty, the controller keeps the time it has.', { inputmode: 'numeric' });
  return ask(actions, {
    title: 'Patrol read schedule',
    lead: `A patrol read is the ${controllerName(entry)} reading every disk for bad blocks, a little at a time, while the volumes are in use.`,
    fields: [mode.element, every.element, next.element],
    label: 'Save the schedule',
    call: () => {
      const args = { controller: entry.n, mode: mode.input.value };
      if (args.mode === 'auto') {
        const days = Number(every.input.value.trim());
        if (!Number.isInteger(days) || days < 1 || days > 365) return { problem: 'Give a whole number of days, from 1 to 365.' };
        args.every = days * DAY;
        const hours = next.input.value.trim();
        if (hours !== '') {
          if (!/^\d{1,4}$/.test(hours)) return { problem: 'Give a whole number of hours.' };
          args.next = Number(hours) * 3600;
        }
      }
      return { id: 'patrol', args, unlock: 'change the patrol read schedule', done: 'The schedule was saved.' };
    },
  });
}

export function askImport(actions, entry) {
  const found = foreignModel(entry);
  const { importable } = found;
  const id = uniqueId('sto-import');
  const rows = found.volumes.map((volume) => h('tr', {},
    h('th', { scope: 'row' }, volume.name, h('br'), h('small', { class: 'muted' }, `${volume.level}, ${volume.disks.length > 0 ? lower(baysWords(volume.disks)) : 'none of its disks here'}`)),
    h('td', {},
      h('span', { class: `st ${volume.importable ? volume.after.tone : 'bad'}` }, volume.importable ? volume.after.word : 'Left as it is'), h('br'),
      h('small', { class: 'muted' }, volume.importable ? 'A new disk on this machine, not mounted' : 'Too few of its disks are here'))));
  const table = h('div', { class: 'tbl-box' }, h('table', { class: 'tbl', 'aria-labelledby': id },
    h('caption', { id, class: 'sr-only' }, 'What an import does with each volume'),
    h('thead', {}, h('tr', {}, h('th', { scope: 'col' }, 'Volume'), h('th', { scope: 'col' }, 'After the import'))),
    h('tbody', {}, rows)));
  return ask(actions, {
    title: 'Import foreign setups',
    lead: `The ${found.name} takes over what it can of the volumes on ${found.bays}. Nothing on the disks is erased.`,
    fields: [table, h('p', { class: 'small muted' }, 'If a volume of the same name is here already, the imported one gets a number after its name.')],
    label: importable.length === 1 ? `Import ${importable[0].name}` : `Import ${counted(importable.length, 'volume')}`,
    call: () => ({ id: 'import', args: { controller: entry.n }, unlock: 'import the foreign setups', done: 'The setups were imported.' }),
  });
}

export function askClear(actions, entry) {
  const found = foreignModel(entry);
  const names = found.volumes.map((volume) => volume.name);
  const what = names.length > 0 ? listWords(names) : 'what is on them';
  const where = found.disks.length > 0 ? `The disks in ${found.bays} become ready` : 'Their disks become ready';
  return ask(actions, {
    title: 'Clear foreign setups',
    icon: 'warn',
    lead: [h('div', { class: 'banner bad', role: 'note' }, icon('warn'), h('div', {}, h('p', {},
      h('b', {}, `This loses the data of ${what}.`), ` ${where} for new volumes, and what was on them cannot be read again, here or on the other controller.`)))],
    label: `Clear ${counted(found.setups, 'setup')}`,
    danger: true,
    typed: { name: found.name, label: `Type the controller's name, ${found.name}, to clear them`, why: 'The name is typed so that the setups are not cleared by a slip.' },
    call: () => ({ id: 'clear', args: { controller: entry.n, confirm: 'clear' }, unlock: 'clear the foreign setups', done: 'The foreign setups were cleared.' }),
  });
}

/** A short or an extended test on every disk chosen. `tests` is the controller's `disks` of `storage.raid-tests`. */
export function askTests(actions, entry, tests) {
  const group = uniqueId('sto-test-kind');
  const kinds = [['short', 'Short test', 'A minute or two: the disk\'s electronics and a sample of its surface.'], ['extended', 'Extended test', 'Reads every block, which takes hours on a large disk.']]
    .map(([value, label, words], at) => {
      const input = h('input', { type: 'radio', name: group, value, checked: at === 0 });
      return { input, value, element: h('label', { class: 'radio-card' }, input, h('span', {}, h('b', {}, label), h('br'), h('small', { class: 'hint' }, words))) };
    });
  const boxes = testable(entry, tests).map((one) => {
    const input = h('input', { type: 'checkbox', checked: one.first, disabled: one.off !== null });
    const volume = one.volume === null ? null : volumeOfDisk(entry, one.disk);
    const words = [one.disk.bay, volume && `in ${volumeNameOf(volume)}`, one.off].filter(Boolean).join(', ');
    return { ...one, input, element: h('label', { class: 'check' }, input, h('span', {}, words)) };
  });
  for (const box of boxes) {
    // Choosing a second disk of a volume takes the choice off the first.
    box.input.addEventListener('change', () => {
      if (!box.input.checked || box.volume === null) return;
      for (const other of boxes) if (other !== box && other.volume === box.volume) other.input.checked = false;
    });
  }
  const chosen = () => boxes.filter((box) => box.input.checked);
  const kind = () => kinds.find((one) => one.input.checked)?.value ?? 'short';
  return openFormDialog(actions.view, {
    title: 'Test the disks',
    lead: 'Each disk tests itself and goes on serving its volume, a little slower. A test goes on when you leave the page.',
    fields: [
      h('fieldset', { class: 'choices' }, h('legend', {}, 'Which test'), kinds.map((one) => one.element)),
      h('fieldset', { class: 'choices' }, h('legend', {}, 'Which disks, one of each volume at a time'), boxes.map((one) => one.element)),
    ],
    label: 'Start the tests',
    async submit(button, slot) {
      if (chosen().length === 0) {
        slot.append(h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, 'Choose a disk to test.')));
        return false;
      }
      for (const { disk, input } of chosen()) {
        if (!(await actions.test(entry, disk, kind(), { button, slot }))) return false;
        // Its test runs: pressing the button again after a problem starts only the others.
        input.checked = false;
      }
      return true;
    },
  });
}
