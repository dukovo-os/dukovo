// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the routes behind the Server page answer, as the tests and the dev
// server need it: `hardware server --json` for an R740-like machine and for
// a plain QEMU one with a BMC, the administrator's reads of the BMC, the
// firmware rows and the metrics series. Not a test itself, and never
// installed.

import { makeTime } from '../lib/time.js';

/** 2:05 PM on Monday 30 November 2026, UTC. */
export const NOW = Date.UTC(2026, 10, 30, 14, 5, 0);
export const NOW_SECONDS = NOW / 1000;
export const time = makeTime('UTC', () => NOW);

const plain = (value) => JSON.parse(JSON.stringify(value));
const at = (hours, minutes = 0, day = 30) => new Date(Date.UTC(2026, 10, day, hours, minutes)).toISOString().replace('.000Z', 'Z');

const bay = (slot, state, volume, level, extra = {}) => ({
  bay: `Bay ${slot}`, slot, state, volume, level, size: 1_200_243_695_616, media: 'hdd', interface: 'sas', model: 'ST1200MM0099', rebuild: null, ...extra,
});

const event = (id, when, sensor, text, severity, direction = 'asserted', more = {}) => ({
  id, record_type: 2, time: when, since_start: null, sensor_type: 'Drive Slot', sensor_number: 80 + id % 10, sensor, direction, event: text, severity, reading: null, threshold: null, said: null, ...more,
});

/** `hardware server --json` of a Dell PowerEdge R740 with a failed bay 4, bay 6 rebuilding and PSU 2 without input power. */
export const r740 = (more = {}) => plain({
  format: 1,
  bmc: {
    maker: 'Dell', firmware: '3.40', ipmi_version: '2.0', lan_address: '10.0.30.41', read: at(14, 5),
  },
  machine: {
    maker: 'Dell Inc.', model: 'PowerEdge R740', up_seconds: 12 * 86400, rack: 'Rack B4, U12', rate: { per_kwh: 0.25, currency: 'EUR' },
  },
  identify: 'off',
  bays: [
    bay(0, 'online', 'boot', 'RAID 1', { size: 480_103_981_056, media: 'ssd', interface: 'sata', model: 'INTEL SSDSC2KB48' }),
    bay(1, 'online', 'boot', 'RAID 1', { size: 480_103_981_056, media: 'ssd', interface: 'sata', model: 'INTEL SSDSC2KB48' }),
    bay(2, 'online', 'data', 'RAID 5'),
    bay(3, 'online', 'data', 'RAID 5'),
    bay(4, 'failed', 'data', 'RAID 5'),
    bay(5, 'online', 'data', 'RAID 5'),
    bay(6, 'rebuilding', 'data', 'RAID 5', { rebuild: 42 }),
    bay(7, 'unconfigured-good', null, null),
  ],
  slots: [
    {
      name: 'Slot 1', usage: 'available', width: 'x8', device: null, address: null, ports: [],
    },
    {
      name: 'Slot 2', usage: 'in-use', width: 'x8', device: 'Mellanox ConnectX-4 Lx', address: '0000:3b:00.0', ports: ['net4', 'net5'],
    },
    {
      name: 'Slot 3', usage: 'in-use', width: 'x8', device: 'Intel X710', address: '0000:5e:00.0', ports: ['net6', 'net7'],
    },
  ],
  onboard: [{
    name: 'Integrated NIC 1', device: 'Broadcom BCM5720', ports: ['net0', 'net1', 'net2', 'net3'],
  }],
  ports: [
    { name: 'net0', label: 'Integrated NIC 1, port 1', link: true, speed_mbps: 1000, most_mbps: null },
    { name: 'net1', label: 'Integrated NIC 1, port 2', link: true, speed_mbps: 1000, most_mbps: null },
    { name: 'net2', label: 'Integrated NIC 1, port 3', link: false, speed_mbps: null, most_mbps: null },
    { name: 'net3', label: 'Integrated NIC 1, port 4', link: false, speed_mbps: null, most_mbps: null },
    { name: 'net4', label: 'Slot 2, port 1', link: true, speed_mbps: 1000, most_mbps: 25_000 },
    { name: 'net5', label: 'Slot 2, port 2', link: false, speed_mbps: null, most_mbps: null },
    { name: 'net6', label: 'Slot 3, port 1', link: true, speed_mbps: 10_000, most_mbps: 10_000 },
    { name: 'net7', label: 'Slot 3, port 2', link: true, speed_mbps: 10_000, most_mbps: 10_000 },
  ],
  supplies: [
    {
      name: 'PSU 1', series: 'Pwr Consumption 1', state: 'on', words: 'Presence detected', watts_in: null, watts_out: 312, volts_in: 229,
    },
    {
      name: 'PSU 2', series: 'Pwr Consumption 2', state: 'no-power', words: 'Presence detected, input lost', watts_in: null, watts_out: 0, volts_in: 0,
    },
  ],
  supplies_redundant: 'not-redundant',
  power: { watts: 312, from: 'dcmi', cap: { watts: null, active: false } },
  cooling: {
    inlet: 23,
    exhaust: 38,
    inlet_limit: 42,
    fans: ['Fan 1', 'Fan 2', 'Fan 3', 'Fan 4', 'Fan 5', 'Fan 6'].map((name, index) => ({ name, rpm: [5520, 5480, 5640, 5560, 5400, 5520][index], state: 'ok' })),
    fans_redundant: 'redundant',
  },
  log: { entries: 348, capacity: 1024, overflow: false },
  events: [
    event(9, '2026-11-11T08:02:00Z', 'System Event', 'system powered on', 'info', 'asserted', { sensor_type: 'System Event', sensor_number: 1 }),
    event(10, at(22, 47, 29), 'PS Redundancy', 'redundancy lost', 'warning', 'asserted', { sensor_type: 'Power Unit', sensor_number: 11 }),
    event(11, at(22, 47, 29), 'PS2 Status', 'power supply input lost', 'critical', 'asserted', { sensor_type: 'Power Supply', sensor_number: 22, said: 'PS2 Status: the power supply lost its input power.' }),
    event(12, at(6, 2), 'DIMM A1', 'correctable ECC', 'warning', 'asserted', { sensor_type: 'Memory', sensor_number: 33 }),
    event(13, at(9, 14), 'Drive Slot 6', 'hot spare', 'warning', 'asserted', { sensor_type: 'Drive Slot', sensor_number: 86 }),
    event(14, at(9, 14), 'Drive Slot 4', 'drive fault', 'critical', 'asserted', { sensor_type: 'Drive Slot', sensor_number: 84, said: 'Drive 4: the drive failed.' }),
  ],
  voltages: [
    { name: 'PS1 Voltage 1', volts: 229, state: 'ok' },
    { name: 'PS2 Voltage 2', volts: 0, state: 'critical' },
    { name: 'System Board 3.3V', volts: 3.31, state: 'ok' },
  ],
  ...more,
});

/** The same for QEMU's `ipmi-bmc-sim`: one BMC, no bays, no slots, no power reading. */
export const qemu = (more = {}) => plain({
  format: 1,
  bmc: {
    maker: 'Unknown', firmware: '0.1', ipmi_version: '2.0', lan_address: null, read: at(14, 5),
  },
  machine: {
    maker: 'QEMU', model: 'Standard PC (Q35 + ICH9, 2009)', up_seconds: 7200, rack: null, rate: null,
  },
  identify: null,
  bays: [],
  slots: [],
  onboard: [],
  ports: [],
  supplies: [],
  supplies_redundant: null,
  power: null,
  cooling: {
    inlet: null, exhaust: null, fans: [], fans_redundant: null,
  },
  log: { entries: 3, capacity: 1024, overflow: false },
  events: [event(1, at(8, 0), 'System Event', 'system powered on', 'info', 'asserted', { sensor_type: 'System Event', sensor_number: 1 })],
  voltages: [],
  ...more,
});

/** The answer of a machine with no BMC. */
export const noBmc = () => qemu({ bmc: null, events: [], log: null });

/** `hardware firmware --json`. */
export const firmware = () => plain([
  { part: 'BIOS', version: '2.19.1', date: '2023-06-12', from: 'firmware-tables' },
  { part: 'BMC, iDRAC9', version: '3.40.40.40', date: null, from: 'bmc' },
  { part: 'RAID controller, PERC H740P Mini', version: '51.16.0-5150', date: null, from: 'controller' },
  { part: 'Integrated NIC 1, Broadcom 5720', version: '22.00.6', date: null, from: 'card' },
  { part: 'Slot 2, Mellanox ConnectX-4 Lx', version: '14.32.1010', date: null, from: 'card' },
  { part: 'Slot 3, Intel X710', version: '9.20', date: null, from: 'card' },
  { part: 'Bays 0 and 1, Intel SSD 480 GB', version: 'XCV10132', date: null, from: 'disk' },
  { part: 'Bays 2 to 7, Seagate 1.2 TB', version: 'ST31', date: null, from: 'disk' },
  { part: 'Processor microcode', version: '0x2007006', date: null, from: 'kernel' },
]);

/** `bmc --json` as an administrator gets it, with the clock and the watchdog. */
export const bmc = (more = {}) => plain({
  format: 1,
  manufacturer_id: 674,
  manufacturer: 'Dell',
  product_id: 0x0100,
  device_id: 32,
  firmware: '3.40',
  ipmi_version: '2.0',
  functions: ['sensor', 'sdr repository', 'sel', 'fru inventory'],
  guid: 'a2b0c0d0-0000-4000-8000-d094662a7f10',
  lan: {
    channel: 1, source: 'static', address: '10.0.30.41', mask: '255.255.255.0', prefix: 24, gateway: '10.0.30.1', mac: 'd0:94:66:2a:7f:10', vlan: 30,
  },
  clock: { bmc: '2026-11-30T14:04:58Z', machine: at(14, 5), behind_seconds: 2 },
  watchdog: {
    running: true, timeout: 60, action: 'hard reset', last_expiry: null,
  },
  ...more,
});

/** `bmc users --json`: root with the maker's password. */
export const users = () => plain({
  format: 1,
  users: [
    { id: 2, name: 'root', privilege: 'administer', enabled: true, factory_password: true },
    { id: 3, name: 'ops', privilege: 'operate', enabled: true, factory_password: false },
    { id: 4, name: 'monitor', privilege: 'look', enabled: true, factory_password: false },
    { id: 5, name: 'old', privilege: 'look', enabled: false, factory_password: null },
  ],
});

/** `bmc fru --json`. */
export const fru = () => plain({
  chassis: { type: 'Rack Mount Chassis', part_number: '0KCKR5', serial_number: 'CN7016389H00F2', custom: [] },
  board: {
    manufactured: '2023-04-02T00:00:00Z', manufacturer: 'Dell Inc.', product_name: 'PowerEdge R740', serial_number: 'CNFCP0093B0123', part_number: '0WRPXF', file_id: '', custom: [],
  },
  product: {
    manufacturer: 'Dell Inc.', name: 'PowerEdge R740', part_number: '', version: '', serial_number: '7XK2J93', asset_tag: '', file_id: '', custom: [],
  },
  notes: [],
});

/** `bmc power --json` with DCMI and no cap. */
export const powerRead = (more = {}) => plain({
  format: 1,
  dcmi: true,
  reading: {
    watts: 312, minimum: 272, maximum: 388, average: 319, period_seconds: 86400,
  },
  cap: {
    watts: null, active: false, correction_ms: null, action: null,
  },
  ...more,
});

/** The sensors a series name asks for, as a shape: base value, wobble, a step. */
const SHAPES = {
  'bmc.watts': { base: 312, wobble: 30 },
  'bmc.temp{Inlet Temp}': { base: 23, wobble: 1 },
  'bmc.temp{Exhaust Temp}': { base: 38, wobble: 1 },
};

/** One series' points from `since` seconds ago, every `every` seconds, ending now. */
function points(name, since, every, now) {
  const shape = SHAPES[name] ?? { base: name.startsWith('bmc.fan') ? 5500 : 300, wobble: name.startsWith('bmc.fan') ? 60 : 20 };
  const found = [];
  for (let moment = now - since; moment <= now; moment += every) {
    found.push([moment, Math.round((shape.base + Math.sin(moment / 9000) * shape.wobble) * 10) / 10]);
  }
  return found;
}

const SECONDS = { s: 1, m: 60, h: 3600, d: 86400 };
const seconds = (word) => Number(word.slice(0, -1)) * SECONDS[word.slice(-1)];

/** The answer of `GET /api/1/metrics/series?series=A&series=B&since=24h&every=5m`, for `names`; a day's average in `bmc.watts` for every 1d. */
export function series(names, since, every, now = NOW_SECONDS) {
  return names.map((name) => ({
    series: name,
    points: name === 'bmc.watts' && every === '1d'
      ? [7.6, 7.7, 7.5, 7.8, 7.4, 7.3, 4.5].map((kwh, index) => [now - (6 - index) * 86400, Math.round((kwh * 1000) / (index === 6 ? 14.08 : 24))])
      : points(name, seconds(since), seconds(every), now),
  }));
}
