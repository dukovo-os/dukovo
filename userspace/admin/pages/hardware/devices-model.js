// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Devices card says, as plain values: the devices of `hardware
// devices` in groups, each with what it is to the system, its driver, its
// state and where it is, and those that work and need nothing apart. A device
// whose driver could not set it up says why under its name. An answer that
// does not tell a device's driver (`driver_told` false, as an older system's)
// has it "Not told", and "No driver yet" is said only where none took the
// device; such a row has `bare`, so that the card can offer to tell the
// developers.

/** The groups, in the order the page lists them: the word the answer uses and the title. */
const GROUPS = Object.freeze([
  ['network', 'Network'], ['storage', 'Storage'], ['usb', 'USB'], ['display', 'Display'], ['other', 'Other'],
]);

/** How a state of the answer is said, and its tone. */
const STATES = Object.freeze({
  working: { word: 'Working', tone: 'ok' },
  'no-link': { word: 'No cable', tone: 'warn' },
  'no-driver': { word: 'No driver yet', tone: 'off' },
  failed: { word: 'Failed', tone: 'bad' },
  basic: { word: 'Basic', tone: 'warn' },
});

/** What a device is to the system: `net1`, or `sda, sdb`. */
const systemOf = (device) => (Array.isArray(device.system) ? device.system.filter(Boolean).join(', ') : '');

/** What a state has to say under the device's name. */
const NOTES = Object.freeze({
  failed: ({ error }) => (error ? [`Could not be set up: ${error}`] : []),
  basic: () => ['The screen shows as the firmware set it up: no driver of its own yet'],
});

/** The driver and the state of a device, as `{driver: {text, muted}, state: {word, tone}}`. */
function conditionOf(device) {
  const told = device.driver_told !== false;
  const driver = typeof device.driver === 'string' && device.driver !== '' ? device.driver : null;
  const known = STATES[device.state] ?? (typeof device.state === 'string' ? { word: device.state, tone: 'off' } : null);
  if (driver === null) {
    // A state of null is of a device that needs no driver.
    const needsNone = device.state === null;
    return {
      driver: { text: told ? 'none' : 'Not told', muted: true },
      state: known ?? (told && !needsNone ? STATES['no-driver'] : null),
    };
  }
  return { driver: { text: driver }, state: known ?? STATES.working };
}

const count = (value) => (Number.isFinite(value) && value > 0 ? Math.floor(value) : 0);

/** Who handles a function's PCIe errors, as the answer names them. */
const OWNERS = Object.freeze({ kernel: 'the kernel', firmware: 'the firmware' });

/**
 * What the answer's `pcie_errors` says of a device: `{failed, notes}`, where
 * `notes` are lines for under its name (the counts, and who handles the
 * errors). A device without the field has neither.
 */
function pcieOf(device) {
  const errors = device.pcie_errors;
  if (errors === null || typeof errors !== 'object') return { failed: false, notes: [] };
  const counts = [[count(errors.corrected), 'corrected'], [count(errors.nonfatal), 'non-fatal'], [count(errors.fatal), 'fatal']]
    .filter(([n]) => n > 0).map(([n, word]) => `${n} ${word}`);
  const notes = [];
  if (counts.length > 0) notes.push(`PCIe errors: ${counts.join(', ')}`);
  if (OWNERS[errors.owner]) notes.push(`Errors handled by: ${OWNERS[errors.owner]}`);
  return { failed: errors.failed === true, notes };
}

/**
 * A device as a row: `{name, small, driver, state, where}`, and `notes` when
 * it has PCIe errors or a failure to tell of. A device the kernel stopped after a fatal
 * error is "Failed" whatever else is known of it.
 */
function rowOf(device) {
  const { failed, notes: errors } = pcieOf(device);
  const notes = [...(NOTES[device.state]?.(device) ?? []), ...errors];
  const condition = conditionOf(device);
  return {
    name: device.name || device.ids || 'Unnamed device',
    small: [systemOf(device), device.ids].filter(Boolean).join(' · '),
    ...condition,
    ...(failed ? { state: { word: 'Failed', tone: 'bad' } } : {}),
    ...(!failed && condition.state === STATES['no-driver'] ? { bare: true } : {}),
    where: device.where ?? '',
    ...(notes.length > 0 ? { notes } : {}),
  };
}

/**
 * The devices of `answer` (`hardware devices`): `{groups: [{title, rows}],
 * hidden: [row]}`. A group with no device is left out; the devices that
 * the answer marks hidden (bridges, hubs) are in `hidden` and not in a group.
 */
export function devicesOf(answer) {
  const devices = Array.isArray(answer?.devices) ? answer.devices : [];
  const found = devices.map((device) => ({
    row: rowOf(device), hidden: device.hidden === true, group: GROUPS.some(([id]) => id === device.group) ? device.group : 'other',
  }));
  return {
    groups: GROUPS.map(([id, title]) => ({ title, rows: found.filter((one) => !one.hidden && one.group === id).map((one) => one.row) })).filter((group) => group.rows.length > 0),
    hidden: found.filter((one) => one.hidden).map((one) => one.row),
  };
}

const lanes = (width, generation) => `x${width}${generation > 0 ? ` Gen ${generation}` : ''}`;

/** The cell of a device's PCIe link, `{text, note, tone, muted}`. */
function linkOf(device) {
  const link = device.link;
  if (!link) return { text: String(device.where ?? '').startsWith('PCI') ? 'Not told' : 'Not on PCIe', muted: true };
  if (!(link.width > 0)) return { text: 'The link is down', tone: 'warn' };
  return {
    text: `${lanes(link.width, link.generation)} of ${lanes(link.most_width, link.most_generation)}`,
    note: link.narrow ?? null,
    tone: link.narrow ? 'warn' : null,
  };
}

/** The cell of a device's PCIe errors, counted since this start and, for a fatal one, before it. */
function errorsOf(device) {
  const errors = device.pcie_errors;
  if (errors === null || typeof errors !== 'object') return { text: 'Not told', muted: true };
  const parts = [[count(errors.fatal), 'fatal'], [count(errors.nonfatal), 'non-fatal'], [count(errors.corrected), 'corrected']]
    .filter(([n]) => n > 0).map(([n, word]) => `${n} ${word}`);
  return parts.length === 0 ? { text: 'None' } : { text: parts.join(', '), tone: count(errors.fatal) + count(errors.nonfatal) > 0 ? 'bad' : null };
}

/**
 * The columns of the board's table of devices, for an answer that says where
 * any device is, its link or its firmware: `{columns, rows}`, else null, and
 * the card keeps its plain tables. The slot column is left out when no device
 * has a place, and the NUMA node column on a machine with fewer than two
 * `nodes`. A state other than working is said under the device's name.
 */
export function boardOf(answer, nodes = 0) {
  const devices = Array.isArray(answer?.devices) ? answer.devices : [];
  if (!devices.some((one) => one.place || one.link || one.firmware)) return null;
  const places = devices.some((one) => one.place);
  const columns = ['Device', places && 'Slot', nodes > 1 && 'NUMA node', 'PCIe link', 'Driver', 'Firmware', 'PCIe errors'].filter(Boolean);
  const titles = new Map(GROUPS);
  const row = (device) => {
    const { state, driver, name, bare, notes = [] } = rowOf(device);
    const cells = {
      'Slot': { text: device.place ?? 'Not told', muted: !device.place },
      'NUMA node': Number.isInteger(device.node) ? { text: String(device.node) } : { text: 'None', muted: true },
      'PCIe link': linkOf(device),
      'Driver': { ...driver, mono: !driver.muted },
      'Firmware': device.firmware ? { text: device.firmware, mono: true } : { text: 'Not told', muted: true },
      'PCIe errors': errorsOf(device),
    };
    return {
      name,
      ...(bare ? { bare } : {}),
      group: titles.get(GROUPS.some(([id]) => id === device.group) ? device.group : 'other'),
      small: systemOf(device),
      state: state && state.word !== 'Working' ? state : null,
      // The counts of errors have a column of their own.
      notes: notes.filter((note) => !note.startsWith('PCIe errors')),
      cells: columns.slice(1).map((column) => cells[column]),
    };
  };
  const order = (device) => GROUPS.findIndex(([id]) => id === device.group);
  const sorted = [...devices].sort((a, b) => order(a) - order(b));
  return { columns, rows: sorted.filter((one) => one.hidden !== true).map(row), hidden: sorted.filter((one) => one.hidden === true).map(row) };
}

/** The summary of the devices that are folded away. */
export const hiddenWords = (count) => (count === 1
  ? 'Hidden: 1 device that works and needs nothing, such as a USB hub or a bridge'
  : `Hidden: ${count} devices that work and need nothing, such as USB hubs and bridges`);
export const NO_DEVICES = 'The system lists no device.';
