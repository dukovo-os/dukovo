// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the reads of the Hardware page answer on a server of two processors and
// two NUMA nodes, with 24 memory slots of which A1 and B1 hold a module and a
// network card that got half its lanes. The serial numbers are made up. Not a
// test itself, and never installed.

import { bmcSensors, NOW, show } from './hardware-fixtures.mjs';

const plain = (value) => JSON.parse(JSON.stringify(value));
const GIB = 2 ** 30;

export const serverShow = () => plain({
  ...show(),
  model: 'PowerEdge R740',
  chassis: 'Rack Mount Chassis',
  processor: {
    model: 'Intel Xeon Gold 6152', sockets: 2, cores: 44, threads: 88, base_mhz: 2100, max_mhz: 3700,
  },
  nodes: [{ node: 0, bytes: 16 * GIB, processors: [1] }, { node: 1, bytes: 16 * GIB, processors: [2] }],
  memory: {
    bytes: 32 * GIB, ecc: true, slots: 24, modules: null,
  },
});

export const serverInventory = () => ({
  ...serverShow(),
  memory: {
    bytes: 32 * GIB, ecc: true, slots: 24, modules: ['A1', 'B1'].map((slot) => ({
      slot: `DIMM ${slot}`, bytes: 16 * GIB, kind: 'DDR4', speed: 2666, maker: 'Samsung', part: 'M393A2K40CB2-CTD',
    })),
  },
  bmc: { maker: 'Dell', firmware: '3.40', ipmi_version: '2.0', lan_address: '10.0.30.41' },
});

const processor = (n, more) => ({
  processor: n, package: n - 1, model: 'Intel Xeon Gold 6152', cores: 22, threads: 44, base_mhz: 2100, max_mhz: 3700, mhz: 2900, microcode: '0x2007006', nodes: [n - 1], memory_bytes: 16 * GIB, celsius: 58, limit_celsius: 93, rated_watts: 140,
  errors: { since: '2026-10-24', days: 30, corrected: 0, uncorrected: 0 },
  series: { use: `cpu{socket${n - 1}}`, power: `cpu.power{socket${n - 1}}`, temperature: `temp{coretemp-isa-000${n - 1}/Package id ${n - 1}}` },
  ...more,
});

export const processors = () => plain({
  format: 1,
  processors: [
    processor(1, { errors: { since: '2026-10-24', days: 30, corrected: 1, uncorrected: 0 } }),
    processor(2, { mhz: 2200, celsius: 44 }),
  ],
});

const quiet = () => Array(30).fill(0);
const busy = () => [...Array(22).fill(0), 1, 0, 2, 4, 6, 8, 13, 31];

function slotOf(letter, n) {
  const filled = n === 1;
  return {
    slot: `${letter}${n}`,
    channel: ((n - 1) % 6) + 1,
    row: n > 6 ? 2 : 1,
    module: filled ? {
      bytes: 16 * GIB, kind: 'DDR4', speed: 2666, registered: true, maker: 'Samsung', part: 'M393A2K40CB2-CTD', serial: letter === 'A' ? '4A1C29F0' : '4A1C2B17',
    } : null,
    errors: filled ? {
      today: letter === 'A' ? 31 : 0, month: letter === 'A' ? 65 : 0, uncorrected: 0, days: letter === 'A' ? busy() : quiet(),
    } : null,
  };
}

export const memoryMap = () => plain({
  format: 1,
  total_bytes: 32 * GIB,
  modules: 2,
  slots: 24,
  kind: 'DDR4',
  speed: 2666,
  registered: true,
  layout: 'board',
  about: 'Slots as the R740\'s board labels them: processor 1 has A1 to A12 and processor 2 has B1 to B12. Each processor has six channels of two slots.',
  limit: 24,
  since: '2026-10-24',
  groups: ['A', 'B'].map((letter, at) => ({
    processor: at + 1, nodes: [at], rows: ['White tabs', 'Black tabs'], channels: 6, slots: Array.from({ length: 12 }, (_, n) => slotOf(letter, n + 1)),
  })),
  advice: [
    { tone: 'warning', problem: 'HW-192', words: 'Processor 1 uses 1 of its 6 memory channels, so its memory can be read at most 1/6 as fast as it could be. Add modules in A2 to A6.' },
    { tone: 'warning', problem: 'HW-192', words: 'Processor 2 uses 1 of its 6 memory channels, so its memory can be read at most 1/6 as fast as it could be. Add modules in B2 to B6.' },
  ],
});

const link = (width, more = {}) => ({
  width, generation: 3, most_width: 8, most_generation: 3, narrow: null, ...more,
});
const device = (name, group, more) => ({
  name, group, names: [], ids: '8086:1572', driver: 'radix-intel-net', driver_told: true, state: 'working', where: 'PCI 0000:3b:00.0', place: 'On the board', node: 0, link: link(8), firmware: null,
  pcie_errors: {
    corrected: 0, nonfatal: 0, fatal: 0, failed: false, owner: 'kernel',
  },
  ...more,
});

export const serverDevices = () => plain({
  format: 1,
  devices: [
    device('PERC H740P Mini', 'storage', { driver: 'radix-megaraid', place: 'Integrated RAID', firmware: '51.16.0-5150' }),
    device('Mellanox ConnectX-4 Lx', 'network', {
      place: 'Slot 2', driver: null, state: 'no-link', link: link(4, { narrow: 'The slot has 4 lanes; the card can use 8.' }),
      pcie_errors: {
        corrected: 0, nonfatal: 0, fatal: 1, failed: false, owner: 'firmware',
      },
    }),
    device('Intel X710', 'network', {
      names: ['net2', 'net3'], place: 'Slot 3', node: 1, firmware: '9.20',
      pcie_errors: {
        corrected: 2, nonfatal: 0, fatal: 0, failed: false, owner: 'kernel',
      },
    }),
    device('Intel C620 USB 3.0', 'usb', { driver: 'radix-xhci', link: null }),
    device('Intel PCI bridge', 'other', { driver: 'radix-pcie', hidden: true, link: null }),
  ],
});

export const serverSensors = () => bmcSensors({
  sensors: [0, 1].flatMap((n) => [
    {
      chip: `coretemp-isa-000${n}`, label: `Package id ${n}`, kind: 'temp', series: `temp{coretemp-isa-000${n}/Package id ${n}}`, value: n === 0 ? 58 : 44, crit: 93, high: 83,
    },
    ...[0, 3, 7].map((core) => ({
      chip: `coretemp-isa-000${n}`, label: `Core ${core}`, kind: 'temp', series: `temp{coretemp-isa-000${n}/Core ${core}}`, value: 40 + core, crit: 93,
    })),
  ]),
  disks: ['sda', 'sdb'].map((disk, at) => ({
    disk, model: 'Example SSD', kind: 'ssd', temperature_c: 38 + at * 3, checked_ms: NOW - 60_000, asleep_ms: null, warning_c: 60, critical_c: 70, limits_from: 'kind', series: `temp{disk/${disk}}`,
  })),
});

export const serverErrors = () => plain({
  format: 1,
  errors: [
    {
      seq: 1, seconds: 12, source: 'bert', severity: 'fatal', kind: 'pcie', count: 1, dimm: null, part: '0000:3b:00.0', what: 'An uncorrected PCIe error stopped the machine, and it started again.', place: { kind: 'slot', name: 'Slot 2: Mellanox ConnectX-4 Lx' },
    },
    {
      seq: 2, seconds: 9000, source: 'ghes0', severity: 'corrected', kind: 'memory', count: 31, dimm: 4352, part: 'DIMM A1', what: 'A corrected memory error.', place: { kind: 'dimm', name: 'DIMM A1' },
    },
    {
      seq: 3, seconds: 9500, source: 'mce', severity: 'corrected', kind: 'processor', count: 1, dimm: null, part: 'CPU 3 bank 1', what: 'A corrected cache error.', place: { kind: 'processor', name: 'Processor 1' },
    },
  ],
  counts: {
    corrected: 32, uncorrected: 1, recorded: 3, dropped: 0, dimms: [], other_dimms: { corrected: 0, uncorrected: 0 },
  },
  skipped: 0,
});

export const serverCheck = () => plain({
  format: 1,
  time: Math.floor(NOW / 1000) - 3600,
  full: false,
  checks: [
    {
      area: 'power', check: 'supplies', result: 'warning', detail: 'PSU 2 has no power.', id: 'HW-211', advice: 'Check its cord and the PDU.',
    },
    {
      area: 'bmc', check: 'accounts', result: 'warning', detail: 'root still has the factory password.', id: 'HW-203',
    },
    {
      area: 'population', check: 'channels', result: 'warning', detail: '5 of 6 channels are empty on each processor.', id: 'HW-192',
    },
    { area: 'memory', check: 'memory test', result: 'passed', detail: '1.0G tested by 4 CPUs' },
  ],
});

export const serverFirmware = () => [
  { part: 'BIOS', version: '2.19.1', date: '2023-06-12', from: 'firmware-tables' },
  { part: 'iDRAC9', version: '3.40.40.40', date: null, from: 'bmc' },
];

/** Points for each series of `names`, every `every` seconds over `span` before now. */
export function seriesAnswer(names, span = 86400, every = 900, now = NOW) {
  const end = Math.floor(now / 1000);
  return names.map((series, index) => ({
    series,
    points: Array.from({ length: Math.floor(span / every) }, (_, at) => {
      const wave = Math.sin(at / 9 + index) * 6;
      const base = series.startsWith('cpu.power') ? 96 - index * 8 : series.startsWith('temp') ? 55 - (index % 2) * 10 : series.includes('socket1') ? 8 : 34;
      return [end - span + at * every, Math.max(0, Math.round((base + wave) * 10) / 10)];
    }),
  }));
}

/** The reads that differ on the server, by path, for hardware-view.mjs's `world.reads`. */
export const serverReads = () => ({
  '/api/1/hardware': serverShow(),
  '/api/1/hardware/inventory': serverInventory(),
  '/api/1/hardware/processors': processors(),
  '/api/1/hardware/memory': memoryMap(),
  '/api/1/hardware/devices': serverDevices(),
  '/api/1/hardware/sensors': serverSensors(),
  '/api/1/hardware/bmc/sensors': serverSensors(),
  '/api/1/hardware/bmc/events': { events: [], cleared: false },
  '/api/1/hardware/errors': serverErrors(),
  '/api/1/hardware/check': serverCheck(),
  '/api/1/hardware/firmware': serverFirmware(),
});
