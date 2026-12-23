// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the offer to share a hardware profile, its dialog and the sent
// profiles say, and what they make of `hardware share`'s answers (ADR 0750):
// the choice of the parts, the offer to make, and the rows. No DOM.

export const TITLE = 'Share hardware profile';
export const CARD_TITLE = 'Help Dukovo work on more hardware';
export const CARD_BODY = 'Send the Dukovo developers a list of this machine\'s parts and whether each one works. You\'ll see every line before anything is sent, and nothing in it names you or this machine.';
export const PLUGGED_WORDS = 'Plugged-in devices can say something about you, such as a medical or assistive device. Untick any you\'d rather not share.';
export const NEVER_WORDS = 'Never sent: your name or this machine\'s, network or MAC addresses, Wi-Fi networks, serial numbers, files, logs, or anything you type.';
export const FOOTER_WORDS = 'Nothing ties this profile to you or to this machine. It gets a new random ID, the server doesn\'t keep your address, and you can delete it here at any time. It counts toward dukovo.org/hardware with the next count.';
export const PROBLEMS_WORDS = 'This device has problems';
export const DRAFTED_WORDS = 'The profile is drafted. Nothing is sent until you press Send.';
export const AGAIN_WORDS = 'Draft it again to go on. Every part is ticked again in the new draft.';
export const LOST_WORDS = 'The answer did not come back. Look under Sent profiles before you send it again.';
export const OFFLINE_WORDS = 'The server is not answering.';

/** What the end of a draft is called, by the ID of the refusal that tells of it. */
export const ENDED = Object.freeze({
  'RPT-101': 'This draft has ended',
  'RPT-102': 'This draft was changed in another window, so the text here is not the one that would be sent',
});

/** Whether a send that failed with `error` may have gone out: the console gave up on `hardware share`, or never heard from it. */
export const maySent = (error) => [500, 502, 504].includes(error?.status);
export const DISABLED_WORDS = 'report.toml keeps this machine\'s hardware profile here (RPT-107). The profiles sent before can still be read and deleted.';

export const leadWords = (server) => `This is everything that will be sent to ${server}. Untick any device you'd rather keep to yourself.`;

/** The groups of the parts, in the order the dialog lists them. */
const GROUPS = Object.freeze([
  ['device', 'Devices'], ['plugged-in', 'Plugged-in devices'], ['disk', 'Disks'], ['monitor', 'Monitors'],
]);

/** What a device's state is called; the answer's word where there is none. */
const STATES = Object.freeze({
  working: 'Works', failed: 'Failed', 'no-driver': 'No driver yet', basic: 'Basic driver', 'not-told': 'State not told',
});

const listOf = (value) => (Array.isArray(value) ? value : []);
const text = (value) => (typeof value === 'string' && value !== '' ? value : null);
const count = (value) => (Number.isFinite(value) && value > 0 ? Math.floor(value) : 0);
const isDevice = (part) => part.group === 'device' || part.group === 'plugged-in';

/** The line under a part's name: what kind of thing it is, its numbers, driver and state, and how many the machine has. */
function detailOf(part) {
  return [
    text(part.class), text(part.id), text(part.driver) && `driver ${part.driver}`,
    part.state && (STATES[part.state] ?? part.state),
    count(part.count) > 1 && `${part.count} of them, sent once`,
  ].filter(Boolean).join(' · ');
}

/** The parts of a draft as `[{title, group, rows}]`, each row `{number, name, detail, note, device}`; a group with no part is left out. */
export function groupsOf(drafted) {
  return GROUPS.map(([group, title]) => ({
    group,
    title,
    rows: listOf(drafted.parts).filter((part) => part.group === group).map((part) => ({
      number: part.number,
      name: text(part.name) ?? 'Unnamed part',
      detail: detailOf(part),
      note: text(part.error) && `Could not be set up: ${part.error} (not sent)`,
      device: isDevice(part),
    })),
  })).filter((one) => one.rows.length > 0);
}

/**
 * What the person ticked in a draft that was just answered: the numbers left
 * out and those of the devices marked, as sets.
 */
export function choiceOf(drafted) {
  const parts = listOf(drafted.parts);
  return {
    leaveOut: new Set(parts.filter((part) => !part.included).map((part) => part.number)),
    problems: new Set(parts.filter((part) => part.problems).map((part) => part.number)),
  };
}

const inOrder = (numbers) => [...numbers].sort((a, b) => a - b).join(',');

/** The arguments of a choice: the whole of it, and a mark only on a part that is sent. */
export function choiceArgs({ leaveOut, problems }) {
  return {
    leave_out: inOrder(leaveOut),
    problems: inOrder([...problems].filter((number) => !leaveOut.has(number))),
  };
}

/** Whether two choices ask for the same text. */
export function sameChoice(a, b) {
  const one = choiceArgs(a);
  const other = choiceArgs(b);
  return one.leave_out === other.leave_out && one.problems === other.problems;
}

/** The lines about what reportd left out by itself. */
export function leftOutWords(drafted) {
  const lines = [];
  const matched = listOf(drafted.matched);
  if (matched.length > 0) lines.push(`Left out because it matched a serial number or a name on this machine: ${matched.join(', ')}.`);
  const health = count(drafted.health);
  if (health === 1) lines.push('One device for personal health is left out.');
  if (health > 1) lines.push(`${health} devices for personal health are left out.`);
  const past = count(drafted.past_limits);
  if (past === 1) lines.push('One part is left out, as a profile holds no more.');
  if (past > 1) lines.push(`${past} parts are left out, as a profile holds no more.`);
  return lines;
}

/** The answer of `hardware.profile-send` as `{id, countedFrom, waiting}`, from the line of JSON it printed; null when it cannot be read. */
export function sharedOf(result) {
  for (const line of listOf(result?.output)) {
    try {
      const answer = JSON.parse(line);
      if (answer && typeof answer.id === 'string') {
        return { id: answer.id, countedFrom: text(answer.counted_from), waiting: text(answer.waiting) };
      }
    } catch {
      // Not the line of JSON.
    }
  }
  return null;
}

const day = (options, ms) => new Intl.DateTimeFormat('en-US', options).format(ms);

/** The day `2026-12-02` as "December 2", which is a day in UTC; the words as they are when they are no day. */
export function countedWords(date) {
  const ms = /^\d{4}-\d{2}-\d{2}$/.test(date ?? '') ? Date.parse(`${date}T00:00:00Z`) : NaN;
  return Number.isNaN(ms) ? String(date) : day({ month: 'long', day: 'numeric', timeZone: 'UTC' }, ms);
}

/** The day of the Unix time `seconds` in the person's zone, "Nov 25, 2026". */
export const dateWords = (seconds, zone) => day({
  month: 'short', day: 'numeric', year: 'numeric', timeZone: zone,
}, seconds * 1000);

/** What the dialog says after a send of `drafted`, whose answer is `shared`: one line for each. */
export function sentLines(shared, drafted) {
  if (shared.waiting !== null) {
    return [`The profile waits to be sent: ${shared.waiting.replace(/\.$/, '')}. reportd sends it later by itself, within a few hours of when the server can be reached; it is listed under Sent profiles.`];
  }
  const from = shared.countedFrom === null ? '' : ` from ${countedWords(shared.countedFrom)}`;
  const lines = [`Thank you. Your profile was sent and counts toward dukovo.org/hardware${from}.`];
  const bare = listOf(drafted.parts).filter((part) => isDevice(part) && part.state === 'no-driver').length;
  if (bare > 0) {
    lines.push(`${bare} of this machine's devices ${bare === 1 ? 'has' : 'have'} no driver yet. dukovo.org/hardware shows which are planned.`);
  }
  return lines;
}

/** Whether the person who has put the offer off with `kept` is to see it on the release `version`. */
const putOff = (kept, version) => kept === 'never' || (kept !== '' && kept === version);

/**
 * The words of the card to offer a profile with, for the answer `profiles`
 * of `hardware.profiles` and the person's `profile-offer` preference; null
 * when there is none to make.
 */
export function offerWords(profiles, kept = '') {
  const offer = profiles?.enabled === true ? profiles.offer : null;
  if (!offer || putOff(kept, profiles.version)) return null;
  if (offer.why === 'first') return CARD_BODY;
  const changes = listOf(offer.changes);
  if (offer.why !== 'changed' || changes.length === 0) return null;
  const ask = 'Share a new profile so the totals show it?';
  if (changes.length === 1) {
    const [{ name, to }] = changes;
    return `Your ${name} works ${to === 'working' ? 'now' : 'differently now'}. ${ask}`;
  }
  const names = changes.map((change) => change.name).join(', ');
  return `${changes.length} of this machine's devices work differently now: ${names}. ${ask}`;
}

/** How often a profile that waits was tried, and when it is next; `next` is 0 once it is tried no more. */
function triesWords({ tries, next }, time) {
  if (next === 0) return 'It is not tried again. The server may have it all the same, and deleting it here deletes it there too.';
  if (count(tries) === 0 || !Number.isFinite(next)) return null;
  return `Tried ${tries === 1 ? 'once' : `${tries} times`}, next at ${time.when(next)}.`;
}

/**
 * The rows of the sent profiles: those that wait first, the oldest first, as
 * reportd lists them, then those sent, the newest first. Each row is `{id,
 * waits, words, note}`.
 */
export function rowsOf(profiles, time) {
  const waiting = listOf(profiles?.waiting).map((one) => ({
    id: one.id,
    waits: true,
    words: `Waiting since ${dateWords(one.since, time.zone)}`,
    note: [text(one.error) && `Last try: ${one.error.replace(/\.$/, '')}.`, triesWords(one, time)].filter(Boolean).join(' '),
  }));
  const sent = listOf(profiles?.sent).map((one) => ({
    id: one.id,
    waits: false,
    words: `Sent ${dateWords(one.sent, time.zone)} · ${one.devices === 1 ? '1 device' : `${count(one.devices)} devices`}`,
    note: text(one.counted_from) ? `Counts from ${countedWords(one.counted_from)}.` : '',
  }));
  return [...waiting, ...sent];
}

/** What the question before a profile is deleted asks. */
export const deleteWords = (row, server) => (row.waits
  ? 'Take this profile out of the queue? If it got to the server after all, it is deleted there too.'
  : `Delete this profile from ${server}? If it was counted, it leaves the totals with the next count.`);

/** What is said once it is deleted. */
export const deletedWords = (row) => (row.waits ? 'Deleted.' : 'Deleted. If it was counted, it leaves the totals with the next count.');

/** The name a saved profile has: its day, in the zone `zone`. */
export const fileNameOf = (zone, now = Date.now()) => `hardware-profile-${new Intl.DateTimeFormat('en-CA', {
  timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit',
}).format(now)}.json`;
