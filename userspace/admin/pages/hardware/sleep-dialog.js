// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs of the Sleep card: putting the machine to sleep, for a time
// or until somebody wakes it, and when it goes to sleep by itself. Each
// resolves with whether a change was made. Read when one is opened.

import { h, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import {
  asleepQuietMs, asleepWords, awakeLines, CHOICES, idleChoices, percentChoices, settingsCall, sleepCall, sleepChoices, SLEEP_FIRST,
  sleepLead,
} from './sleep-model.js';

/**
 * A field to choose from `choices`, `[value, words]`, that shows `now`
 * first. Gives `{element, value()}`, `value()` being the one chosen, as it
 * is in `choices`.
 */
function choiceField(label, choices, now, hint = null) {
  const id = uniqueId('hw-sleep');
  const select = h('select', { id, class: 'input', 'aria-describedby': hint ? `${id}-hint` : null },
    choices.map(([, words], at) => h('option', { value: String(at) }, words)));
  select.value = String(choices.findIndex(([value]) => value === now));
  return {
    element: h('div', { class: 'field' },
      h('label', { for: id }, label), select, hint && h('span', { id: `${id}-hint`, class: 'hint' }, hint)),
    value: () => choices[Number(select.value)][0],
  };
}

/** Asks for how long, and puts the machine to sleep. `status` is `power status`'s answer, or null. */
export function openSleep(view, status) {
  const length = choiceField('Sleep', sleepChoices(), SLEEP_FIRST);
  return openFormDialog(view, {
    title: `Put ${view.host} to sleep?`,
    icon: 'power',
    lead: [...sleepLead(view.host), ...awakeLines(status)],
    fields: [length.element],
    label: 'Sleep now',
    command: () => sleepCall(length.value()),
    async submit(confirm, slot) {
      const minutes = length.value();
      const call = sleepCall(minutes);
      const asked = Math.floor(Date.now() / 1000);
      // A machine that sleeps answers once it is awake, which the shell waits for.
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        cutsOff: true,
        where: { slot },
        words: { unlock: 'put this machine to sleep', busy: 'Going to sleep…', done: `${view.host} slept and is awake again.` },
      });
      if (done.lost) {
        view.expectRestart(asleepWords(view.host, minutes === null ? null : asked + minutes * 60, view.time), { quietMs: asleepQuietMs(minutes) });
      }
      return done.ok || done.lost === true;
    },
  });
}

/** Changes when the machine sleeps by itself. `settings` is what `session settings --json` says now, and `battery` whether the machine has one. */
export function openSettings(view, settings, battery) {
  const field = (name, label, choices, hint) => [name, choiceField(label, choices, settings[name], hint)];
  const idleHint = 'Playing a video, or a program that asks for it, keeps the machine awake.';
  const fields = battery ? [
    field('sleep_on_battery', 'Without input, on the battery', idleChoices(settings.sleep_on_battery), idleHint),
    field('sleep', 'Without input, while plugged in', idleChoices(settings.sleep)),
    field('lid_close_on_battery', 'Closing the lid, on the battery', CHOICES.lid),
    field('lid_close', 'Closing the lid, while plugged in', CHOICES.lid),
    field('power_button', 'Pressing the power button', CHOICES.button),
    field('battery_critical', 'The battery is almost empty', percentChoices(settings.battery_critical)),
    field('battery_critical_does', 'What it does then', CHOICES.critical, 'It says so a minute before. A machine that sleeps goes on using a little of the battery, and what is open is lost when that is empty.'),
  ] : [
    field('sleep', 'Without input', idleChoices(settings.sleep), idleHint),
    field('power_button', 'Pressing the power button', CHOICES.button),
  ];
  const wanted = () => Object.fromEntries(fields.map(([name, one]) => [name, one.value()]));
  return openFormDialog(view, {
    title: 'When this machine sleeps',
    icon: 'power',
    lead: ['These count at once, for everyone who uses this machine at its screen.'],
    fields: fields.map(([, one]) => one.element),
    label: 'Save',
    command: () => settingsCall(settings, wanted()),
    async submit(confirm, slot) {
      const call = settingsCall(settings, wanted());
      if (call === null) {
        view.notice('This machine sleeps so already.', { kind: 'ok' });
        return true;
      }
      const done = await view.api.run(call.action, call.args, {
        button: confirm,
        where: { slot },
        words: { unlock: 'change when this machine sleeps', busy: 'Saving…', done: 'Saved.' },
      });
      return done.ok;
    },
  });
}
