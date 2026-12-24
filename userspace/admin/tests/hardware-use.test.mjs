// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Power use card of the Hardware page (ADRs 1185 and 1186): what it says
// of the performance profile and of a low battery, what it says uses power
// once it is asked, the dialog that changes the profile, and that every call
// is held to the input schema of its action in admind's registry.

import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';

import { checkArgs, formFor } from '../lib/schema-model.js';
import {
  LISTED, nowWords, pillOf, profileCall, profileChoices, profileRows, programsOf, saverChoices, usageWords,
} from '../pages/hardware/use-model.js';
import { powerUsage, tuned } from './hardware-fixtures.mjs';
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
const PROFILE = '/api/1/power/profile';
const USAGE = '/api/1/power/usage';

/** Whether `call` is one the registry's schema of its action takes. */
const takes = ({ action, args }) => {
  const form = formFor(schemas.get(action));
  assert.ok(form.ok, `${action} has a schema the console reads: ${form.why}`);
  return checkArgs(form, args).length === 0;
};

/** Chooses the option of the dialog's field `label` whose words are `words`. */
const choose = (world, label, words) => {
  const named = world.dialog().querySelectorAll('label').find((one) => one.textContent === label);
  const select = world.dialog().querySelector(`#${named.getAttribute('for')}`);
  const option = select.children.find((one) => one.textContent === words);
  assert.ok(option, `${label} offers ${words}`);
  select.value = option.getAttribute('value') ?? option.value;
};

// ---- the model --------------------------------------------------------------------------

test('the profile is said with what it is for, and a low battery with it', () => {
  assert.deepEqual(profileRows(tuned()), [
    ['Profile', 'balanced: The default; saves power while on the battery'],
    ['Low battery', 'Saves power from 20% down.'],
  ]);
  assert.deepEqual(profileRows(tuned({ saver_below: 0 })).at(-1), ['Low battery', 'Changes nothing.']);
  assert.deepEqual(profileRows(tuned({ battery: false, chosen: 'own' })), [['Profile', 'own']]);
  assert.equal(nowWords(tuned()), null);
  assert.equal(nowWords(tuned({ on_battery: true })), 'This machine runs on its battery.');
  const low = tuned({
    on_battery: true, low: true, in_use: 'power-saver', saving: true,
  });
  assert.match(nowWords(low), /^The battery is low, so this machine saves power with the profile power-saver/);
  assert.deepEqual(pillOf(low), { word: 'Saving power', tone: 'ok' });
  assert.equal(pillOf(tuned()), null);
});

test('what was counted reads as sentences, with only what is known', () => {
  assert.deepEqual(usageWords(powerUsage()), [
    'The machine draws 6.4 W from its battery, which lasts about 7 h 20 min at that.',
    'Its processors use 1.9 W.',
    'They rest 97% of the time and wake 142 times a second.',
  ]);
  const plugged = powerUsage({
    on_battery: false, battery_watts: null, battery_seconds: null, processor_watts: null, rested_percent: null, wakes_per_second: null,
  });
  assert.deepEqual(usageWords(plugged), ['The machine is plugged in, so nothing says how much all of it draws.']);
  assert.equal(usageWords(powerUsage({ battery_watts: null }))[0], 'The battery does not say how much the machine draws.');
  assert.equal(usageWords(powerUsage({ battery_seconds: null }))[0], 'The machine draws 6.4 W from its battery.');
});

test('the programs come with their share, and in watts only where the processors count them', () => {
  assert.deepEqual(programsOf(powerUsage()), {
    columns: ['Program', 'Wakes a second', 'Processor time', 'Share', 'About'],
    rows: [['windowd', '61.2', '1.4%', '58.1%', '1.09 W'], ['photos (2 processes)', '20.0', '0.3%', '14.0%', '0.26 W']],
  });
  const one = powerUsage().programs[0];
  const many = powerUsage({ processor_watts: null, programs: Array.from({ length: 40 }, () => ({ ...one, watts: null })) });
  const table = programsOf(many);
  assert.equal(table.rows.length, LISTED);
  assert.deepEqual([table.columns.length, table.rows[0].length], [4, 4]);
});

test('each call is one the registry takes, and a save sends only what differs', () => {
  assert.equal(profileCall(tuned(), { profile: 'balanced', saver_below: 20 }), null);
  const call = profileCall(tuned(), { profile: 'power-saver', saver_below: 0 });
  assert.deepEqual(call, { action: 'power.profile-set', args: { profile: 'power-saver', saver_below: 0 } });
  assert.ok(takes(call));
  assert.deepEqual(profileCall(tuned(), { profile: 'performance' }).args, { profile: 'performance' });
  assert.ok(!takes({ action: 'power.profile-set', args: { profile: '../balanced' } }));
  assert.deepEqual(saverChoices(25).map(([value]) => value), [0, 10, 15, 20, 25, 30, 50]);
  assert.equal(profileChoices(tuned())[0][1], 'balanced: The default; saves power while on the battery (fits this machine)');
});

// ---- the card ---------------------------------------------------------------------------

test('the card says the profile, and counts what uses power when it is asked', async (context) => {
  const world = await openHardware(context, { world: { reads: { [USAGE]: powerUsage() } } });
  const card = world.card('use');
  assert.match(text(card), /^Power use ?Profile ?balanced: The default; saves power while on the battery ?Low battery ?Saves power from 20% down\./);
  assert.ok(!world.calls.includes(USAGE), 'nothing is counted before it is asked');
  await world.press(card, 'Show what uses power');
  assert.match(text(card), /The machine draws 6\.4 W from its battery/);
  assert.equal(card.querySelectorAll('tbody tr').length, 2);
  assert.equal(card.querySelector('caption').textContent, 'Programs that use the most power');
});

test('the card stays as it is while the machine says the same, and is drawn again when it says another thing', async (context) => {
  const world = await openHardware(context, { world: { reads: { [USAGE]: powerUsage() } } });
  const card = world.card('use');
  await world.press(card, 'Show what uses power');
  const change = buttonOf(card, 'Change…');
  await world.tick(60_000);
  assert.equal(world.calls.filter((path) => path === PROFILE).length, 2);
  assert.ok(buttonOf(card, 'Change…') === change, 'a button that has the focus keeps it');
  world.answers[PROFILE] = tuned({ on_battery: true });
  await world.tick(60_000);
  assert.match(text(card), /This machine runs on its battery\./);
  assert.match(text(card), /The machine draws 6\.4 W from its battery/);
});

test('a reader sees the profile and no button', async (context) => {
  const world = await openHardware(context, { session: { admin: false }, unlocked: false });
  assert.match(text(world.card('use')), /balanced: The default.*An administrator can choose the profile/);
  assert.equal(world.card('use').querySelectorAll('button').length, 0);
});

test('what cannot be read is said in the card', async (context) => {
  const down = refusal('ADM-500', 'down', 500);
  const world = await openHardware(context, { world: { reads: { [PROFILE]: down, [USAGE]: down } } });
  const card = world.card('use');
  const problems = () => world.problems.filter(([, where]) => where.slot === card.querySelector('.hw-errors')).length;
  assert.match(text(card), /The profile could not be read just now/);
  assert.equal(problems(), 1);
  assert.equal(buttonOf(card, 'Change…'), undefined);
  await world.press(card, 'Show what uses power');
  assert.equal(problems(), 1, 'the count says why in its own place');
  assert.equal(world.problems.filter(([, where]) => card.contains(where.slot) && !where.slot.matches('.hw-errors')).length, 1);
  assert.ok(!/Counting/.test(text(card)));
});

// ---- the dialog -------------------------------------------------------------------------

test('Change sends what was chosen and reads the card again', async (context) => {
  const world = await openHardware(context);
  await world.press(world.card('use'), 'Change…');
  choose(world, 'Profile', 'power-saver: Less power: the CPUs lean to saving it');
  choose(world, 'A low battery saves power', 'From 30% down');
  world.answers[PROFILE] = tuned({
    chosen: 'power-saver', in_use: 'power-saver', saving: true, saver_below: 30,
  });
  await world.press(world.dialog(), 'Save');
  assert.deepEqual(world.ran('power.profile-set'), [{ profile: 'power-saver', saver_below: 30 }]);
  assert.match(text(world.card('use')), /^Power use ?Saving power ?Profile ?power-saver/);
});

test('a machine without a battery is asked for its profile alone, and a save that changes nothing sends nothing', async (context) => {
  const world = await openHardware(context, { world: { reads: { [PROFILE]: tuned({ battery: false }) } } });
  await world.press(world.card('use'), 'Change…');
  assert.deepEqual(world.dialog().querySelectorAll('label').map((one) => one.textContent), ['Profile']);
  await world.press(world.dialog(), 'Save');
  assert.deepEqual(world.ran('power.profile-set'), []);
  assert.equal(world.notes.at(-1)[0], 'This machine is set so already.');
});

test('why a count failed is still said after the profile is read again', async (context) => {
  const world = await openHardware(context, { world: { reads: { [USAGE]: refusal('ADM-500', 'down', 500) } } });
  world.view.problem = (error, where) => where.slot.append(error.title);
  await world.press(world.card('use'), 'Show what uses power');
  await world.tick(60_000);
  assert.match(text(world.card('use')), /down/);
});
