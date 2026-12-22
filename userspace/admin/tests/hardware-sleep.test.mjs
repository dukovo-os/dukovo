// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Sleep card of the Hardware page (ADRs 1182 and 1183): what it says
// keeps the machine awake, its last sleep and when it sleeps by itself, the
// dialogs that put it to sleep and change that, what the shell is told while
// the machine sleeps, and that every call is held to the input schema of its
// action in admind's registry.

import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';

import { checkArgs, formFor } from '../lib/schema-model.js';
import {
  asleepWords, idleChoices, lastWords, percentChoices, settingsCall, settingsRows, sleepCall, sleepChoices,
} from '../pages/hardware/sleep-model.js';
import { setUnlockSeconds } from '../unlock.js';
import {
  battery, NOW, power, sleepSettings, sleepStatus, time,
} from './hardware-fixtures.mjs';
import { buttonOf, openHardware, refusal } from './hardware-view.mjs';
import { inputSchemas } from './registry.mjs';

const schemas = await inputSchemas();

// The form dialog watches its problems, which Node has nothing for.
const realObserver = globalThis.MutationObserver;
before(() => {
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
});
after(() => {
  if (realObserver === undefined) delete globalThis.MutationObserver;
  else globalThis.MutationObserver = realObserver;
});

const text = (element) => element.textContent.replace(/\s+/g, ' ').trim();

/** Whether `call` is one the registry's schema of its action takes. */
const takes = ({ action, args }) => {
  const form = formFor(schemas.get(action));
  assert.ok(form.ok, `${action} has a schema the console reads: ${form.why}`);
  return checkArgs(form, args).length === 0;
};

/** The field of the dialog of `world` whose label is `label`. */
const fieldOf = (world, label) => {
  const named = world.dialog().querySelectorAll('label').find((one) => one.textContent === label);
  assert.ok(named, `the dialog has the field ${label}`);
  return world.dialog().querySelector(`#${named.getAttribute('for')}`);
};

/** Chooses the option of the field `label` whose words are `words`. */
const choose = (world, label, words) => {
  const select = fieldOf(world, label);
  const option = select.children.find((one) => one.textContent === words);
  assert.ok(option, `${label} offers ${words}`);
  select.value = option.getAttribute('value') ?? option.value;
};

const laptop = (reads = {}) => ({ reads: { '/api/1/hardware/power': power([battery()]), ...reads } });

// ---- the model --------------------------------------------------------------------------

test('the last sleep is said with its length, its end and what woke the machine', () => {
  assert.equal(lastWords(sleepStatus(), time), 'It last slept for 8 h, until 7:40 AM. Opening the lid woke it.');
  assert.equal(lastWords(sleepStatus({ last: null }), time), 'It has not slept since it started.');
  const later = sleepStatus();
  later.last.woken_by = 'network';
  assert.equal(lastWords(later, time), 'It last slept for 8 h, until 7:40 AM.', 'a reason of a later release is left out');
});

test('the rows say the battery and the mains once when they are alike, and leave them out without a battery', () => {
  assert.deepEqual(settingsRows(sleepSettings(), true), [
    ['Without input', 'After 15 min on the battery. Never while plugged in.'],
    ['Closing the lid', 'Sleep.'],
    ['Power button', 'Shut down.'],
    ['Almost empty battery', 'Shut down at 3%.'],
  ]);
  const other = sleepSettings({ sleep: 900, lid_close: 'lock', battery_critical: 0 });
  const rows = Object.fromEntries(settingsRows(other, true));
  assert.equal(rows['Without input'], 'After 15 min.');
  assert.equal(rows['Closing the lid'], 'Sleep on the battery. Lock the screen while plugged in.');
  assert.equal(rows['Almost empty battery'], 'Nothing is done.');
  assert.deepEqual(settingsRows(sleepSettings(), false), [['Without input', 'Never.'], ['Power button', 'Shut down.']]);
});

test('a value the file has and no choice offers is offered too, in its place', () => {
  assert.deepEqual(idleChoices(420).slice(0, 4), [[0, 'Never'], [300, 'After 5 min'], [420, 'After 7 min'], [600, 'After 10 min']]);
  assert.deepEqual(percentChoices(4).map(([value]) => value), [0, 2, 3, 4, 5, 10, 15, 20]);
  assert.equal(idleChoices(900).filter(([value]) => value === 900).length, 1);
});

test('each call is one the registry takes, and a save sends only what differs', () => {
  for (const [minutes] of sleepChoices()) assert.ok(takes(sleepCall(minutes)), String(minutes));
  const now = sleepSettings();
  assert.equal(settingsCall(now, { sleep: 0, lid_close: 'sleep' }), null);
  const call = settingsCall(now, { sleep: 3600, lid_close: 'lock', power_button: 'shut-down' });
  assert.deepEqual(call, { action: 'power.sleep-settings-set', args: { sleep: 3600, lid_close: 'lock' } });
  assert.ok(takes(call));
  assert.ok(!takes({ action: 'power.sleep-settings-set', args: { lid_close: 'shut-down' } }));
});

test('the shell says until when the machine sleeps', () => {
  assert.equal(asleepWords('duke-nas', NOW / 1000 + 3600, time), 'duke-nas is asleep. It wakes 4:12 PM, or when someone at it wakes it.');
  assert.equal(asleepWords('duke-nas', null, time), 'duke-nas is asleep until someone at it wakes it.');
});

// ---- the card ---------------------------------------------------------------------------

test('an administrator reads the last sleep and when the laptop sleeps by itself', async (context) => {
  const world = await openHardware(context, { world: laptop() });
  const card = text(world.card('sleep'));
  assert.match(card, /It last slept for 8 h, until 7:40 AM\. Opening the lid woke it\./);
  assert.match(card, /Without input ?After 15 min on the battery\. Never while plugged in\./);
  assert.ok(buttonOf(world.card('sleep'), 'Sleep now…'));
  assert.ok(buttonOf(world.card('sleep'), 'Change…'));
});

test('what keeps the machine awake is said first, with a pill', async (context) => {
  const held = sleepStatus({ awake: [{ who: 'rsync', why: 'copying the photos', pid: 812, user: 1000 }] });
  const world = await openHardware(context, { world: { reads: { '/api/1/power/sleep': held } } });
  assert.match(text(world.card('sleep')), /^Sleep ?Kept awake ?rsync keeps this machine from going to sleep by itself: copying the photos/);
});

test('a reader sees the last sleep and no button, and reads no settings', async (context) => {
  const world = await openHardware(context, { session: { admin: false }, unlocked: false });
  assert.match(text(world.card('sleep')), /An administrator can put this machine to sleep/);
  assert.equal(world.card('sleep').querySelectorAll('button').length, 0);
  assert.ok(!world.calls.includes('/api/1/power/sleep/settings'));
});

test('the settings are read when the console unlocks', async (context) => {
  const world = await openHardware(context, { unlocked: false });
  assert.match(text(world.card('sleep')), /Unlock to see when this machine goes to sleep by itself\./);
  assert.ok(!world.calls.includes('/api/1/power/sleep/settings'));
  setUnlockSeconds(900);
  await world.emit('unlock');
  assert.match(text(world.card('sleep')), /Without input ?Never\./);
});

test('a machine with no graphical sign-in says it sleeps only when asked, and has nothing to change', async (context) => {
  const world = await openHardware(context, { world: { reads: { '/api/1/power/sleep/settings': sleepSettings({ graphical_sign_in: false }) } } });
  assert.match(text(world.card('sleep')), /It sleeps only when it is asked to/);
  assert.ok(buttonOf(world.card('sleep'), 'Sleep now…'));
  assert.equal(buttonOf(world.card('sleep'), 'Change…'), undefined);
});

test('what cannot be read is said in the card', async (context) => {
  const world = await openHardware(context, {
    world: { reads: { '/api/1/power/sleep': refusal('ADM-500', 'down', 500), '/api/1/power/sleep/settings': refusal('ADM-500', 'down', 500) } },
  });
  assert.equal(world.problems.filter(([, where]) => where.slot === world.card('sleep').querySelector('.hw-errors')).length, 1);
  assert.match(text(world.card('sleep')), /could not be read just now/);
});

// ---- the dialogs ------------------------------------------------------------------------

test('Sleep now says that nothing wakes the machine from afar, and opens with an hour', async (context) => {
  const world = await openHardware(context, { world: { answers: { 'power.sleep': { ok: false, lost: true } } } });
  await world.press(world.card('sleep'), 'Sleep now…');
  assert.match(text(world.dialog()), /Put duke-nas to sleep\?/);
  assert.match(text(world.dialog()), /Nothing wakes it over the network\./);
  await world.press(world.dialog(), 'Sleep now');
  assert.deepEqual(world.ran('power.sleep'), [{ minutes: 60 }]);
  assert.equal(world.ranWith('power.sleep')[0][2].cutsOff, true, 'the answer comes once it is awake');
  assert.deepEqual(world.expected, [['duke-nas is asleep. It wakes 4:12 PM, or when someone at it wakes it.', { quietMs: 70 * 60_000 }]]);
  assert.equal(world.dialog(), null);
});

test('a sleep until someone wakes the machine is asked for by name', async (context) => {
  const world = await openHardware(context, { world: { answers: { 'power.sleep': { ok: false, lost: true } } } });
  await world.press(world.card('sleep'), 'Sleep now…');
  choose(world, 'Sleep', 'Until someone at it wakes it');
  await world.press(world.dialog(), 'Sleep now');
  assert.deepEqual(world.ran('power.sleep'), [{}]);
  assert.equal(world.expected[0][0], 'duke-nas is asleep until someone at it wakes it.');
});

test('a sleep that is over before the page gives up on it, and one that is refused, leave the shell alone', async (context) => {
  const world = await openHardware(context);
  await world.press(world.card('sleep'), 'Sleep now…');
  await world.press(world.dialog(), 'Sleep now');
  assert.equal(world.dialog(), null);
  world.view.api.run = async () => ({ ok: false });
  await world.press(world.card('sleep'), 'Sleep now…');
  await world.press(world.dialog(), 'Sleep now');
  assert.ok(world.dialog(), 'a refusal is read in the dialog');
  assert.deepEqual(world.expected, []);
});

test('Change sends what was chosen and reads the card again', async (context) => {
  const world = await openHardware(context, { world: laptop() });
  await world.press(world.card('sleep'), 'Change…');
  choose(world, 'Closing the lid, while plugged in', 'Lock the screen');
  choose(world, 'Without input, while plugged in', 'After 1 h');
  world.answers['/api/1/power/sleep/settings'] = sleepSettings({ sleep: 3600, lid_close: 'lock' });
  await world.press(world.dialog(), 'Save');
  assert.deepEqual(world.ran('power.sleep-settings-set'), [{ sleep: 3600, lid_close: 'lock' }]);
  assert.match(text(world.card('sleep')), /Closing the lid ?Sleep on the battery\. Lock the screen while plugged in\./);
});

test('a machine without a battery is asked only what it has, and a save that changes nothing sends nothing', async (context) => {
  const world = await openHardware(context);
  await world.press(world.card('sleep'), 'Change…');
  assert.deepEqual(world.dialog().querySelectorAll('label').map((one) => one.textContent), ['Without input', 'Pressing the power button']);
  await world.press(world.dialog(), 'Save');
  assert.deepEqual(world.ran('power.sleep-settings-set'), []);
  assert.equal(world.notes.at(-1)[0], 'This machine sleeps so already.');
});
