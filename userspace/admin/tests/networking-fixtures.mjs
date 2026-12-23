// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the reads of the Networking page's panels answer, in the shapes of
// `network ports|bonds|optics --json` and `metrics network --json`: a server
// with a slow link, a module whose light falls and a bond on two switches.
// Not a test itself, and never installed.

export const NOW = 1_766_400_000;
const DAY = 86_400;

const neighbor = (name, port, vlan = 20) => ({
  name, switch: true, port, description: null, chassis: '00:1e:c9:00:00:01', vlan, address: null, age: 12,
});

const port = (name, label, more = {}) => ({
  name, label, mac: `d0:94:66:2a:7f:0${name.slice(3)}`, driver: 'radix-bge-net', model: 'Broadcom 5720', bus: '0000:01:00.0', queues: 4, offloads: true,
  up: true, mbps: 1000, fastest: 1000, why: null, mtu: 1500, mtu_most: 9000, bond: null, carries: false, bridge: null, lldp: false, blinks: true, cage: false,
  neighbor: null, errors: { receive: 0, crc: 0, dropped: 0, send: 0 }, ...more,
});

export const ports = () => ({
  ports: [
    port('net0', 'Integrated NIC 1, port 1', { bond: 'bond1', carries: true, neighbor: neighbor('mgmt-b4', 'Gi1/0/5', 10) }),
    port('net1', 'Integrated NIC 1, port 2', { bond: 'bond1', neighbor: neighbor('mgmt-b5', 'Gi1/0/5', 10) }),
    port('net2', 'Integrated NIC 1, port 3', { up: false, mbps: 0, why: 'no-cable' }),
    port('net4', 'Slot 2, port 1', {
      driver: 'radix-mlx5-net', model: 'Mellanox ConnectX-4 Lx', fastest: 25_000, cage: true, neighbor: neighbor('core-b4', 'Gi1/0/20'),
    }),
    port('net5', 'Slot 2, port 2', {
      driver: 'radix-mlx5-net', model: 'Mellanox ConnectX-4 Lx', fastest: 25_000, mbps: 0, up: false, why: 'no-module', cage: true,
    }),
    port('net6', 'Slot 3, port 1', {
      driver: 'radix-i40e-net', model: 'Intel X710', fastest: 10_000, mbps: 10_000, mtu: 9000, bond: 'bond0', carries: true, cage: true,
      neighbor: neighbor('core-b4', 'Te1/0/12'),
    }),
    port('net7', 'Slot 3, port 2', {
      driver: 'radix-i40e-net', model: 'Intel X710', fastest: 10_000, mbps: 10_000, mtu: 9000, bond: 'bond0', carries: true, cage: true,
      neighbor: neighbor('core-b4', 'Te2/0/12'),
    }),
  ],
});

const partner = (system, key = 20) => ({ system, key });
const member = (name, label, more = {}) => ({ name, label, up: true, carries: true, lacp: 'agreed', partner: null, failures: 0, ...more });

export const bonds = () => ({
  bonds: [
    {
      name: 'bond0', up: true, mode: '802.3ad', hash: 'layer3+4', rate: 'fast', primary: null, active: 'net6', mbps: 20_000, mtu: 9000,
      addresses: ['10.0.20.15/24'], vlans: ['bond0.20'], failovers: 0, made_by_settings: true, partner: partner('00:1e:c9:b4:00:01'), problem: null,
      ports: [
        member('net6', 'Slot 3, port 1', { partner: partner('00:1e:c9:b4:00:01') }),
        member('net7', 'Slot 3, port 2', { partner: partner('00:1e:c9:b4:00:01') }),
      ],
    },
    {
      name: 'bond1', up: true, mode: '802.3ad', hash: 'layer2', rate: 'fast', primary: null, active: 'net0', mbps: 1000, mtu: 1500,
      addresses: [], vlans: [], failovers: 2, made_by_settings: true, partner: partner('00:1e:c9:b4:10:01', 10), problem: 'partners',
      ports: [
        member('net0', 'Integrated NIC 1, port 1', { partner: partner('00:1e:c9:b4:10:01', 10) }),
        member('net1', 'Integrated NIC 1, port 2', { carries: false, lacp: 'other-partner', partner: partner('00:1e:c9:b5:10:01', 10) }),
      ],
    },
  ],
});

const limits = (low_alarm, low_warning, high_warning, high_alarm) => ({ low_alarm, low_warning, high_warning, high_alarm });
const reading = (now, of = null) => ({ now, limits: of });

export const module = (name, label, receive, more = {}) => ({
  port: name, label, what: '10GBASE-SR, 850 nm, 300 m', maker: 'Intel', part: 'FTLX8574D3BCV', serial: `S${name}`, revision: 'A', made: '2018-04-02',
  optical: true, temperature: reading(39, limits(-13, -8, 70, 75)), voltage: null,
  lanes: [{
    transmit: reading(-2.5, limits(-9.3, -7.3, -1, 0)), receive: reading(receive, limits(-11.9, -9.9, -1, 0.5)), bias: reading(6),
  }],
  ...more,
});

export const optics = () => ({
  modules: [
    module('net4', 'Slot 2, port 1', -6, { what: '1000BASE-SX, 850 nm, 550 m', maker: 'Finisar', part: 'FTLF8519P3BNL' }),
    module('net6', 'Slot 3, port 1', -3.1),
    module('net7', 'Slot 3, port 2', -8.7),
  ],
});

/** Light every day of 30, falling on port net7 from -6.6 to -8.7 dBm. */
export const history = () => ({
  ports: [
    { port: 'net7', light: Array.from({ length: 31 }, (_, day) => [NOW - (30 - day) * DAY, -6.6 - (2.1 * day) / 30, -2.5, 39]), errors: { receive: 3, crc: 3, dropped: 0, send: 0 } },
    { port: 'net6', light: [[NOW - 30 * DAY, -3.1, -2.4, 38], [NOW, -3.1, -2.4, 38]], errors: { receive: 0, crc: 0, dropped: 0, send: 0 } },
  ],
  bonds: [{ name: 'bond0', failovers: [] }, { name: 'bond1', failovers: [NOW - 5 * DAY, NOW - 3 * DAY] }],
});

/** A day of traffic by port, bytes a second. */
export const usage = () => ['net0', 'net6', 'net7'].flatMap((name, at) => ['rx', 'tx'].map((way) => ({
  name: `net.${way}{${name}}`, points: [0, 1, 2, 3].map((hour) => [NOW - (3 - hour) * 3600, 1000 * (at + 1)]),
})));
