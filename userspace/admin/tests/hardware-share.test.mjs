// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Sharing a hardware profile on the Hardware page (ADR 0750), on a fake
// document: the card and each kind of offer, the dialog with its two tabs
// and ticks, what is sent, each refusal, the profiles sent, and who sees
// none of it.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { afterEach, beforeEach } from 'node:test';

import * as overview from '../pages/hardware/overview.js';
import {
  choiceArgs, countedWords, fileNameOf, offerWords, sharedOf,
} from '../pages/hardware/share-model.js';
import { ApiError } from '../api.js';
import { drafted, PARTS, profiles } from './hardware-fixtures.mjs';
import { usePage } from './fake-dom.mjs';
import { ROOT } from './graph.mjs';
import {
  buttonOf, openHardware, refusal, settle, useStore,
} from './hardware-view.mjs';

const realObserver = globalThis.MutationObserver;
beforeEach(() => {
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
});
afterEach(() => {
  if (realObserver === undefined) delete globalThis.MutationObserver;
  else globalThis.MutationObserver = realObserver;
});

// Read when first opened, so that no test waits for them to load.
await import('../pages/hardware/share-dialog.js');
await import('../pages/hardware/share.js');

const LIST = '/api/1/hardware/profiles';
const DRAFTS = `${LIST}/drafts`;
const CHOICE = `${DRAFTS}/${'a'.repeat(32)}/choice`;
const ID = '4f3a9c0e5b1d4c2a9e8f7a6b5c4d3e2f';

const text = (root) => root.textContent.replace(/\s+/g, ' ');
const first = () => profiles({ offer: { why: 'first' } });
const changed = (...changes) => profiles({ offer: { why: 'changed', changes } });
const nic = (to = 'working') => ({ name: 'Intel Ethernet I219-LM', from: 'no-driver', to });
const sentOne = (more = {}) => ({
  id: ID, sent: Date.UTC(2026, 10, 25, 12) / 1000, counted_from: '2026-12-02', devices: 41, ...more,
});
const waitingOne = {
  id: 'b'.repeat(32), since: Date.UTC(2026, 10, 8) / 1000, tries: 2, error: 'the server did not answer.', next: Date.UTC(2026, 10, 10) / 1000,
};

/** The page with the list answering `list`, and the drafts answered by the parts of the fixtures. */
const open = (context, list = first(), more = {}) => openHardware(context, {
  ...more,
  world: {
    ...more.world,
    reads: { [LIST]: list, ...more.world?.reads },
    posts: { [DRAFTS]: () => drafted(), [CHOICE]: (body) => drafted(body), ...more.world?.posts },
  },
});

const card = (world) => world.card('share');
const box = (world, number) => world.dialog().querySelector(`[data-part="${number}"]`);
const mark = (world, number) => world.dialog().querySelector(`[data-problem="${number}"]`);
const tick = async (input, on) => {
  input.checked = on;
  input.fire('change');
  await settle();
};
const changes = (world) => world.posts.filter(([path]) => path === CHOICE).map(([, body]) => body);
const openDialog = async (world) => {
  await world.press(card(world), 'See what would be sent');
  return world.dialog();
};
const sendButton = (world) => buttonOf(world.dialog(), 'Send');
const sentAnswer = (more = {}) => ({
  ok: true, result: { done: true, changed: true, output: [JSON.stringify({ id: ID, counted_from: '2026-12-02', waiting: null, ...more })] },
});

/** A read that answers when `answer` is called. */
function held() {
  let answer;
  const promise = new Promise((resolve) => { answer = resolve; });
  return { promise, answer };
}

test('a machine that never shared is asked with the card at the top, with its words and three buttons', async (context) => {
  const world = await open(context);
  const cards = world.view.main.querySelector('.hw').children.filter((one) => one.tag === 'section' && !one.hidden);
  assert.equal(cards[0].id, 'share');
  assert.match(text(card(world)), /^Help Dukovo work on more hardware/);
  assert.match(text(card(world)), /Send the Dukovo developers a list of this machine's parts and whether each one works\. You'll see every line before anything is sent, and nothing in it names you or this machine\./);
  assert.deepEqual(card(world).querySelectorAll('button').map((one) => one.textContent), ['See what would be sent', 'Not now', 'Don\'t ask again']);
  assert.ok(buttonOf(card(world), 'See what would be sent').classes.has('default'));
  assert.ok(!world.posts.length, 'nothing is drafted before a button is pressed');
});

test('a machine with no reason to ask has no card', async (context) => {
  const world = await open(context, profiles());
  assert.equal(card(world).hidden, true);
});

test('each kind of offer is said in the design\'s words, and only a device that works is said to work', () => {
  const words = (answer, kept) => offerWords(answer, kept);
  assert.equal(words(changed(nic())), 'Your Intel Ethernet I219-LM works now. Share a new profile so the totals show it?');
  assert.equal(words(changed(nic('failed'))), 'Your Intel Ethernet I219-LM works differently now. Share a new profile so the totals show it?');
  assert.equal(words(changed(nic(), { name: 'Radeon', from: 'working', to: 'failed' })), '2 of this machine\'s devices work differently now: Intel Ethernet I219-LM, Radeon. Share a new profile so the totals show it?');
  assert.doesNotMatch(words(changed(nic('basic'))), /works now/);
  assert.equal(words(changed()), null);
  assert.equal(words(profiles({ offer: { why: 'unknown' } })), null);
  assert.equal(words({ ...first(), enabled: false }), null);
  assert.equal(words(first(), 'never'), null);
  assert.equal(words(first(), '1.0.0-alpha.3'), null, 'put off for the release that runs');
  assert.notEqual(words(first(), '1.0.0-alpha.2'), null, 'asked again once another release is installed');
});

test('Not now keeps the release that runs, Don\'t ask again keeps never, and both hide the card', async (context) => {
  const later = await open(context);
  await later.press(card(later), 'Not now');
  assert.equal(later.prefs['profile-offer'], '1.0.0-alpha.3');
  assert.equal(card(later).hidden, true);
  const never = await open(context);
  await never.press(card(never), 'Don\'t ask again');
  assert.equal(never.prefs['profile-offer'], 'never');
  assert.equal(card(never).hidden, true);
  const kept = await open(context, first(), { world: { prefs: { 'profile-offer': '1.0.0-alpha.3' } } });
  assert.equal(card(kept).hidden, true);
  const older = await open(context, first(), { world: { prefs: { 'profile-offer': '1.0.0-alpha.2' } } });
  assert.equal(card(older).hidden, false);
});

test('the card keeps the focus while its words stand, and gives it to the page\'s heading when it goes', async (context) => {
  const world = await open(context);
  const heading = world.document.createElement('h1');
  heading.setAttribute('tabindex', '-1');
  world.view.main.append(heading);
  const see = buttonOf(card(world), 'See what would be sent');
  see.focus();
  await world.view.setPrefs({ theme: 'light' });
  await world.emit('online');
  assert.equal(buttonOf(card(world), 'See what would be sent'), see, 'the same words are not drawn again');
  assert.equal(world.document.activeElement, see);
  world.answers[LIST] = profiles({ sent: [sentOne()] });
  await world.emit('online');
  assert.equal(card(world).hidden, true);
  assert.equal(world.document.activeElement, heading);
});

test('a preference the server refuses leaves the card, with the refusal in it', async (context) => {
  const world = await open(context, first(), { world: { setPrefsFails: refusal('ADM-121', 'cannot write') } });
  await world.press(card(world), 'Not now');
  assert.equal(card(world).hidden, false);
  assert.equal(world.problems.length, 1);
});

test('a reader sees nothing of it, and no read of the profiles is made', async (context) => {
  const world = await open(context, first(), { session: { admin: false } });
  assert.equal(world.card('share'), null);
  assert.equal(world.card('profiles'), null);
  assert.ok(!world.calls.includes(LIST));
  assert.deepEqual(world.view.headed.buttons, []);
  await world.press(world.card('devices'), 'Show the devices');
  assert.equal(world.card('devices').querySelectorAll('.hw-tell').length, 0);
});

test('a locked console asks and sends without unlocking', async (context) => {
  const world = await open(context, first(), { unlocked: false, world: { answers: { 'hardware.profile-send': sentAnswer() } } });
  assert.equal(card(world).hidden, false);
  await openDialog(world);
  sendButton(world).click();
  await settle();
  assert.equal(world.ran('hardware.profile-send').length, 1);
  assert.match(text(world.dialog()), /Thank you/);
});

test('where report.toml keeps profiles here nothing offers one, and the sent ones say why', async (context) => {
  const off = profiles({ enabled: false, offer: { why: 'first' }, sent: [sentOne()] });
  const world = await open(context, off);
  assert.equal(card(world).hidden, true);
  assert.equal(world.view.headed.buttons[1].hidden, true);
  assert.match(text(world.card('profiles')), /report\.toml keeps this machine's hardware profile here \(RPT-107\)/);
  assert.match(text(world.card('profiles')), /Sent Nov 25, 2026 · 41 devices/);
  await world.press(world.card('devices'), 'Show the devices');
  assert.ok(world.card('devices').querySelectorAll('.hw-tell').every((one) => one.hidden));
  const linked = await open(context, off, { hash: '#share' });
  assert.equal(linked.dialog(), null);
  const none = await open(context, profiles({ enabled: false }));
  assert.equal(none.card('profiles').hidden, true);
});

test('the dialog shows each part with its ticks, what is never sent and what was left out', async (context) => {
  const world = await open(context, first(), {
    world: { posts: { [DRAFTS]: () => drafted({}, { matched: ['board name', 'disk model'], health: 1, past_limits: 2 }) } },
  });
  const dialog = await openDialog(world);
  const words = text(dialog);
  assert.match(words, /Share hardware profile/);
  assert.match(words, /This is everything that will be sent to reports\.dukovo\.org\. Untick any device you'd rather keep to yourself\./);
  assert.deepEqual(dialog.querySelectorAll('[role="tab"]').map((one) => one.textContent), ['Summary', 'Exact text']);
  assert.deepEqual(dialog.querySelectorAll('h3').map((one) => one.textContent), ['Devices', 'Plugged-in devices', 'Disks', 'Monitors']);
  assert.match(words, /Plugged-in devices can say something about you, such as a medical or assistive device\. Untick any you'd rather not share\./);
  assert.match(words, /Intel Corporation Wireless 8260Network controller · 8086:24f3 · No driver yet · 2 of them, sent once/);
  assert.match(words, /Logitech Unifying ReceiverInput device · 046d:c52b · driver usbhid · FailedCould not be set up: timed out \(not sent\)/);
  assert.match(words, /Never sent: your name or this machine's, network or MAC addresses, Wi-Fi networks, serial numbers, files, logs, or anything you type\./);
  assert.match(words, /Left out because it matched a serial number or a name on this machine: board name, disk model\./);
  assert.match(words, /One device for personal health is left out\./);
  assert.match(words, /2 parts are left out, as a profile holds no more\./);
  assert.match(words, /Nothing ties this profile to you or to this machine\. .* It counts toward dukovo\.org\/hardware with the next count\./);
  assert.deepEqual(dialog.querySelector('.dialog-foot').querySelectorAll('button').map((one) => one.textContent), ['Send', 'Save to a file', 'Cancel']);
  assert.equal(dialog.querySelectorAll('[data-part]').length, PARTS.length);
  assert.equal(dialog.querySelectorAll('[data-problem]').length, 3, 'only devices take a mark');
  assert.equal(world.document.activeElement.textContent, 'Cancel', 'the dialog opens on the choice that sends nothing');
});

test('the exact text is one tab away, byte for byte, and the arrows move between the tabs', async (context) => {
  const world = await open(context);
  const dialog = await openDialog(world);
  const [summary, exact] = dialog.querySelectorAll('[role="tabpanel"]');
  assert.deepEqual([summary.hidden, exact.hidden], [false, true]);
  const [one, two] = dialog.querySelectorAll('[role="tab"]');
  dialog.querySelector('[role="tablist"]').fire('keydown', { key: 'ArrowRight' });
  assert.deepEqual([summary.hidden, exact.hidden], [true, false]);
  assert.equal(world.document.activeElement, two);
  assert.deepEqual([one.getAttribute('tabindex'), two.getAttribute('tabindex')], ['-1', '0']);
  assert.equal(exact.querySelector('pre').textContent, drafted().text);
  assert.equal(exact.querySelector('pre').getAttribute('tabindex'), '0', 'a keyboard can scroll the text');
  dialog.querySelector('[role="tablist"]').fire('keydown', { key: 'Home' });
  assert.equal(summary.hidden, false);
});

test('a tick asks for the whole choice, and the text is the answer\'s', async (context) => {
  const world = await open(context);
  await openDialog(world);
  await tick(box(world, 2), false);
  await tick(mark(world, 1), true);
  assert.deepEqual(changes(world), [
    { sha256: drafted().sha256, leave_out: '2', problems: '' },
    { sha256: drafted({ leave_out: '2' }).sha256, leave_out: '2', problems: '1' },
  ]);
  assert.equal(world.dialog().querySelector('pre').textContent, drafted({ leave_out: '2', problems: '1' }).text);
  assert.equal(sendButton(world).disabled, false);
});

test('a part that is left out loses its mark from the choice and keeps it when ticked again', async (context) => {
  const world = await open(context);
  await openDialog(world);
  await tick(mark(world, 1), true);
  await tick(box(world, 1), false);
  assert.equal(mark(world, 1).disabled, true);
  assert.equal(changes(world).at(-1).problems, '');
  await tick(box(world, 1), true);
  assert.equal(mark(world, 1).disabled, false);
  assert.equal(changes(world).at(-1).problems, '1');
  assert.deepEqual(choiceArgs({ leaveOut: new Set([10, 2]), problems: new Set([2, 3]) }), { leave_out: '2,10', problems: '3' });
});

test('ticks made while a choice is on its way are sent after it, and Send is off until the text names them', async (context) => {
  const pending = [];
  const world = await open(context, first(), {
    world: {
      posts: { [CHOICE]: (body) => { const one = held(); pending.push({ body, ...one }); return one.promise; } },
      answers: { 'hardware.profile-send': sentAnswer() },
    },
  });
  await openDialog(world);
  await tick(box(world, 2), false);
  assert.equal(sendButton(world).disabled, true);
  sendButton(world).click();
  await tick(box(world, 3), false);
  assert.equal(pending.length, 1, 'one question at a time');
  pending[0].answer(drafted(pending[0].body));
  await settle();
  assert.equal(sendButton(world).disabled, true, 'the text on the screen is of the older choice');
  assert.deepEqual(pending[1].body, { sha256: drafted({ leave_out: '2' }).sha256, leave_out: '2,3', problems: '' });
  pending[1].answer(drafted(pending[1].body));
  await settle();
  assert.equal(sendButton(world).disabled, false);
  assert.equal(world.ran('hardware.profile-send').length, 0, 'the press while it was off sent nothing');
  sendButton(world).click();
  await settle();
  assert.deepEqual(world.ran('hardware.profile-send'), [{ draft: 'a'.repeat(32), sha256: drafted({ leave_out: '2,3' }).sha256 }]);
});

test('after Send the dialog thanks, names the day and the devices with no driver, and reads the list again', async (context) => {
  const world = await open(context, first(), { world: { answers: { 'hardware.profile-send': sentAnswer() } } });
  await openDialog(world);
  const reads = world.calls.filter((one) => one === LIST).length;
  sendButton(world).click();
  await settle();
  assert.match(text(world.dialog()), /Thank you\. Your profile was sent and counts toward dukovo\.org\/hardware from December 2\./);
  assert.match(text(world.dialog()), /1 of this machine's devices has no driver yet\. dukovo\.org\/hardware shows which are planned\./);
  assert.equal(world.document.activeElement.textContent, 'Close');
  world.answers[LIST] = profiles({ sent: [sentOne()] });
  await world.press(world.dialog(), 'Close');
  assert.equal(world.dialog(), null);
  assert.equal(world.calls.filter((one) => one === LIST).length, reads + 1);
  assert.equal(card(world).hidden, true);
  assert.equal(world.card('profiles').hidden, false);
});

test('a profile that waits says why, and a lost answer says to look before sending again', async (context) => {
  const waits = await open(context, first(), { world: { answers: { 'hardware.profile-send': sentAnswer({ counted_from: null, waiting: 'the server did not answer.' }) } } });
  await openDialog(waits);
  sendButton(waits).click();
  await settle();
  assert.match(text(waits.dialog()), /The profile waits to be sent: the server did not answer\. reportd sends it later by itself, within a few hours of when the server can be reached; it is listed under Sent profiles\./);
  assert.doesNotMatch(text(waits.dialog()), /no driver yet\. dukovo/);
  const lost = await open(context, first(), { world: { answers: { 'hardware.profile-send': { ok: false, lost: true } } } });
  await openDialog(lost);
  sendButton(lost).click();
  await settle();
  assert.match(text(lost.dialog()), /The answer did not come back\. Look under Sent profiles before you send it again\./);
  assert.equal(buttonOf(lost.dialog(), 'Send'), undefined);
  assert.equal(sharedOf({ output: ['not json'] }), null);
});

test('a console that gave up on the send says to look first, as the profile may have gone out', async (context) => {
  for (const error of [refusal('ADM-121', 'It took too long', 500), refusal('ADM-112', 'The worker is silent', 502)]) {
    const world = await open(context, first(), { world: { answers: { 'hardware.profile-send': error } } });
    await openDialog(world);
    sendButton(world).click();
    await settle();
    assert.match(text(world.dialog()), /The answer did not come back\. Look under Sent profiles before you send it again\./);
    assert.equal(buttonOf(world.dialog(), 'Send'), undefined);
  }
});

test('what a screen reader is told follows the draft and the send', async (context) => {
  const world = await open(context, first(), { world: { answers: { 'hardware.profile-send': sentAnswer() } } });
  const status = (await openDialog(world)).querySelector('[role="status"]');
  assert.equal(status.textContent, 'The profile is drafted. Nothing is sent until you press Send.');
  await tick(box(world, 2), false);
  assert.equal(status.textContent, 'The text is made of your choice.');
  sendButton(world).click();
  await settle();
  assert.ok(status.isConnected);
  assert.match(status.textContent, /^Thank you\. Your profile was sent .* December 2\. 1 of this machine's devices has no driver yet\./);
});

test('the ticks are off while the profile is on its way, and once its draft has ended', async (context) => {
  const answer = held();
  const world = await open(context, first(), { world: { answers: { 'hardware.profile-send': () => answer.promise } } });
  await openDialog(world);
  await tick(box(world, 2), false);
  const all = () => world.dialog().querySelectorAll('input').map((one) => one.disabled);
  assert.deepEqual(all(), [false, false, false, true, false, false, false, false]);
  sendButton(world).click();
  await settle();
  assert.ok(all().every(Boolean));
  answer.answer({ ok: false, error: refusal('RPT-101', 'The command did not work') });
  await settle();
  assert.ok(all().every(Boolean));
  assert.ok(buttonOf(world.dialog(), 'Draft again'));
});

test('a draft or a choice that got no text can be asked for again', async (context) => {
  let fails = new ApiError({ title: 'The server is not answering' });
  const answer = (then) => (body) => {
    if (fails) throw fails;
    return then(body);
  };
  const world = await open(context, first(), {
    world: { posts: { [DRAFTS]: answer(() => drafted()), [CHOICE]: answer((body) => drafted(body)) } },
  });
  await openDialog(world);
  assert.match(text(world.dialog()), /The profile could not be drafted\.The server is not answering\.Try again/);
  assert.deepEqual(world.problems, [], 'the shell\'s own words are behind the dialog');
  buttonOf(world.dialog(), 'Try again').focus();
  fails = null;
  await world.press(world.dialog(), 'Try again');
  assert.equal(buttonOf(world.dialog(), 'Try again'), undefined);
  assert.equal(world.document.activeElement.textContent, 'Cancel', 'the button that went had the focus');

  fails = refusal('ADM-123', 'reportd is not running');
  await tick(box(world, 2), false);
  assert.equal(sendButton(world).disabled, true, 'the text is not of the choice');
  const [error, { buttons, retry, slot }] = world.problems.at(-1);
  assert.equal(error, fails);
  assert.ok(slot.isConnected);
  assert.deepEqual(buttons.map((one) => one.textContent), ['Try again']);
  fails = null;
  await retry();
  assert.equal(slot.isConnected, false);
  assert.equal(sendButton(world).disabled, false);
  assert.equal(world.dialog().querySelector('pre').textContent, drafted({ leave_out: '2' }).text);
});
test('a draft that ended or changed is told, and Draft again reads a new one with every part', async (context) => {
  let drafts = 0;
  const world = await open(context, first(), {
    world: {
      posts: {
        [DRAFTS]: () => { drafts += 1; return drafted(); },
        [CHOICE]: refusal('RPT-101', 'The command did not work'),
      },
    },
  });
  await openDialog(world);
  await tick(box(world, 2), false);
  assert.match(text(world.dialog()), /This draft has ended\. Draft it again to go on\. Every part is ticked again in the new draft\. RPT-101/);
  assert.equal(sendButton(world).disabled, true);
  await world.press(world.dialog(), 'Draft again');
  assert.equal(drafts, 2);
  assert.equal(box(world, 2).checked, true);
  assert.equal(sendButton(world).disabled, false);

  const changedText = await open(context, first(), { world: { answers: { 'hardware.profile-send': refusal('RPT-102', 'The command did not work') } } });
  await openDialog(changedText);
  sendButton(changedText).click();
  await settle();
  assert.match(text(changedText.dialog()), /This draft was changed in another window, .* RPT-102/);
  assert.ok(buttonOf(changedText.dialog(), 'Draft again'));
  // The console's own view of the refusal, which is drawn later, does not take its place.
  assert.equal(changedText.problems.at(-1)[1].slot.isConnected, false);
});

test('a server that takes no profiles keeps the draft to be sent later, and a refused draft is told', async (context) => {
  const world = await open(context, first(), { world: { answers: { 'hardware.profile-send': refusal('RPT-106', 'The reports server does not take hardware profiles') } } });
  await openDialog(world);
  sendButton(world).click();
  await settle();
  assert.equal(world.problems.at(-1)[0].id, 'RPT-106');
  assert.ok(world.problems.at(-1)[1].slot.isConnected);
  assert.equal(sendButton(world).disabled, false);
  await tick(box(world, 2), false);
  assert.equal(world.dialog().querySelector('pre').textContent, drafted({ leave_out: '2' }).text);
  const off = await open(context, first(), { world: { posts: { [DRAFTS]: refusal('RPT-107', 'report.toml keeps it here') } } });
  await openDialog(off);
  assert.equal(off.problems.at(-1)[0].id, 'RPT-107');
  assert.match(text(off.dialog()), /The profile could not be drafted\./);
  assert.equal(sendButton(off).disabled, true);
});

test('Save to a file saves the exact text on the screen and sends nothing; nothing of it is kept in the browser', async (context) => {
  const store = useStore(context);
  const blobs = [];
  context.mock.method(URL, 'createObjectURL', (blob) => { blobs.push(blob); return 'blob:1'; });
  context.mock.method(URL, 'revokeObjectURL', () => {});
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const world = await open(context);
  await openDialog(world);
  await tick(box(world, 4), false);
  await world.press(world.dialog(), 'Save to a file');
  assert.equal(await blobs[0].text(), drafted({ leave_out: '4' }).text);
  assert.match(text(world.dialog()), /Saved as hardware-profile-\d{4}-\d\d-\d\d\.json\. Nothing was sent\./);
  assert.equal(world.ran('hardware.profile-send').length, 0);
  assert.equal(store.size, 0);
  assert.equal(fileNameOf('UTC', Date.UTC(2026, 11, 2, 3)), 'hardware-profile-2026-12-02.json');
});

test('Cancel and leaving the page close the dialog', async (context) => {
  const world = await open(context);
  await openDialog(world);
  await world.press(world.dialog(), 'Cancel');
  assert.equal(world.dialog(), null);
  await openDialog(world);
  world.controller.abort();
  await settle();
  assert.equal(world.dialog(), null);
});

test('the sent profiles show their text on request, and Delete asks first', async (context) => {
  const list = profiles({ sent: [sentOne()], waiting: [waitingOne] });
  const world = await open(context, list, { world: { posts: { [`${LIST}/${ID}/text`]: { text: '{"a": "<b>"}\n' } } } });
  const sent = world.card('profiles');
  const rows = sent.querySelectorAll('li');
  assert.match(text(rows[0]), /Waiting since Nov 8, 2026ID bbbbbbbbLast try: the server did not answer\. Tried 2 times, next at /);
  assert.match(text(rows[1]), /Sent Nov 25, 2026 · 41 devicesID 4f3a9c0eCounts from December 2\./);
  assert.ok(!world.posts.length, 'no text is read before it is asked for');
  await world.press(rows[1], 'Show the text');
  assert.equal(rows[1].querySelector('pre').textContent, '{"a": "<b>"}\n');
  assert.equal(rows[1].querySelector('pre').hidden, false);
  await world.press(rows[1], 'Hide the text');
  assert.equal(rows[1].querySelector('pre').textContent, '');

  await world.press(world.card('profiles').querySelectorAll('li')[1], 'Delete');
  assert.match(text(world.dialog()), /Delete this profile from reports\.dukovo\.org\? If it was counted, it leaves the totals with the next count\./);
  assert.equal(world.document.activeElement.textContent, 'Keep');
  await world.press(world.dialog(), 'Keep');
  assert.deepEqual(world.ran('hardware.profile-delete'), []);
  await world.press(world.card('profiles').querySelectorAll('li')[1], 'Delete');
  world.answers[LIST] = profiles();
  await world.press(world.dialog(), 'Delete');
  assert.deepEqual(world.ran('hardware.profile-delete'), [{ profile: ID }]);
  assert.equal(world.card('profiles').hidden, true);
});

test('a delete that failed reads the list again, and what went wrong stays', async (context) => {
  const list = (more) => profiles({ waiting: [{ ...waitingOne, ...more }] });
  const world = await open(context, list(), { world: { answers: { 'hardware.profile-delete': refusal('ADM-123', 'The server may have it') } } });
  const sent = world.card('profiles');
  world.answers[LIST] = list({ tries: 3, next: 0 });
  await world.press(sent.querySelectorAll('li')[0], 'Delete');
  await world.press(world.dialog(), 'Delete');
  assert.match(text(sent), /It is not tried again\. The server may have it all the same, and deleting it here deletes it there too\./);
  const [error, { slot }] = world.problems.at(-1);
  assert.equal(error.id, 'ADM-123');
  slot.append('kept');
  await world.press(sent.querySelectorAll('li')[0], 'Delete');
  await world.press(world.dialog(), 'Delete');
  assert.ok(slot.isConnected);
});

test('a text or a list that cannot be read is said in the sent card', async (context) => {
  const world = await open(context, profiles({ sent: [sentOne()] }), { world: { posts: { [`${LIST}/${ID}/text`]: refusal('ADM-123', 'no such profile') } } });
  await world.press(world.card('profiles').querySelectorAll('li')[0], 'Show the text');
  assert.equal(world.problems.at(-1)[0].id, 'ADM-123');
  const broken = await open(context, refusal('ADM-123', 'reportd is not running'));
  assert.equal(card(broken).hidden, true);
  assert.equal(broken.problems.at(-1)[0].id, 'ADM-123');
});

test('an answer that comes late does not replace a newer one', async (context) => {
  const reads = [];
  const world = await open(context, () => { const one = held(); reads.push(one); return one.promise; });
  const { view } = world;
  // Each read of the page asks the list again, and the older one answers last.
  await world.emit('online');
  assert.equal(reads.length, 2);
  reads[1].answer(profiles({ sent: [sentOne()] }));
  await settle();
  reads[0].answer(first());
  await settle();
  assert.equal(card(world).hidden, true);
  assert.equal(view.main.querySelector('#profiles').hidden, false);
});

test('a device with no driver offers to tell the developers, which opens the dialog', async (context) => {
  const world = await open(context, profiles());
  await world.press(world.card('devices'), 'Show the devices');
  const tell = world.card('devices').querySelectorAll('.hw-tell');
  assert.equal(tell.length, 1);
  assert.equal(tell[0].textContent, 'Tell the developers');
  assert.match(tell[0].getAttribute('aria-label'), /^Tell the developers about /);
  assert.match(text(world.card('devices')), /No driver yetTell the developers/);
  tell[0].click();
  await settle();
  assert.match(text(world.dialog()), /Share hardware profile/);
});

test('the head has the action at all times, and the address #share opens the dialog', async (context) => {
  const world = await open(context, profiles());
  world.view.headed.buttons[1].click();
  await settle();
  assert.match(text(world.dialog()), /Share hardware profile/);
  const linked = await open(context, profiles(), { hash: '#share' });
  assert.match(text(linked.dialog()), /Share hardware profile/);
  const reader = await open(context, profiles(), { session: { admin: false }, hash: '#share' });
  assert.equal(reader.dialog(), null);
});

test('Setup offers the step to an administrator where profiles are sent, done once one is sent or waits', async () => {
  const cx = (list, admin = true) => ({ session: { admin }, api: { get: async () => { if (list instanceof Error) throw list; return list; } } });
  const [step] = overview.steps;
  assert.equal(step.title, 'Share this machine\'s hardware');
  assert.equal(await step.summary(), 'Optional. Tell the Dukovo developers which parts this machine has and whether each one works. Nothing in it names you or this machine.');
  assert.equal(await step.available(cx(profiles())), true);
  assert.equal(await step.available(cx(profiles(), false)), false);
  assert.equal(await step.available(cx(profiles({ enabled: false }))), false);
  assert.equal(await step.available(cx(refusal('ADM-123', 'down'))), false);
  assert.equal(await step.done(cx(profiles())), false);
  assert.equal(await step.done(cx(profiles({ sent: [sentOne()] }))), true);
  assert.equal(await step.done(cx(profiles({ waiting: [waitingOne] }))), true);
});

test('the Setup step has no form of its own and leads to the page', (context) => {
  usePage(context);
  const form = overview.steps[0].form();
  assert.equal(form.args, null);
  assert.equal(form.href, '/hardware#share');
  assert.match(text(form.element), /Share this machine's hardware/);
});

test('the names of parts are shown as text, never as markup', async (context) => {
  const hostile = '<img src=x onerror=alert(1)>';
  const answer = drafted();
  answer.parts[0] = { ...answer.parts[0], name: hostile };
  const world = await open(context, first(), { world: { posts: { [DRAFTS]: () => answer } } });
  await openDialog(world);
  assert.equal(world.dialog().querySelectorAll('img').length, 0);
  assert.ok(text(world.dialog()).includes(hostile));
});

test('the dialog fits a screen 360 px wide: its parts wrap, its text scrolls, and nothing has a fixed width', () => {
  const sheet = readFileSync(`${ROOT}pages/hardware/hardware.css`, 'utf8');
  const rules = sheet.slice(sheet.indexOf('/* Sharing a hardware profile'));
  assert.match(rules, /\.hw-share-parts li \{[^}]*flex-wrap: wrap/);
  assert.match(rules, /\.hw-share-text \{[^}]*overflow: auto/);
  assert.match(rules, /\.hw-share-row \{[^}]*flex-wrap: wrap/);
  assert.doesNotMatch(rules.replace(/max-width: 44\.286rem/, ''), /(?<!max-|min-)width: \d/);
  assert.equal(countedWords('2026-12-02'), 'December 2');
  assert.equal(countedWords('soon'), 'soon');
});
