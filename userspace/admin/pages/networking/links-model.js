// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Ports and Bonds panels say, as plain values: `network ports
// --json`, `network bonds --json` and what metricsd keeps of the links
// (`metrics network --json`) turned into the words of each row. The modules
// are optics-model.js's.

/** A speed as the panels write it: "1 Gb/s", "100 Mb/s". */
export function rateWords(mbps) {
  if (!Number.isFinite(mbps) || mbps <= 0) return '';
  return mbps >= 1000 ? `${mbps / 1000} Gb/s` : `${mbps} Mb/s`;
}

/** The name a port is shown by: its place on the chassis, else its interface name. */
export const labelOf = (port) => port?.label || port?.name || '';

const list = (value) => (Array.isArray(value) ? value : []);

/** The ports of `network ports --json`. */
export const portsOf = (answer) => list(answer?.ports);

/** The bonds of `network bonds --json`. */
export const bondsOf = (answer) => list(answer?.bonds);

const WHY = Object.freeze({ 'no-module': 'No link: no module', 'no-cable': 'No link: no cable' });

/** Whether a port runs slower than its card can, which the panel asks a person to look at. */
export const isSlow = (port) => port.up === true && port.fastest > 0 && port.mbps > 0 && port.mbps < port.fastest;

/** "1 Gb module (1000BASE-SX)" from what a module says it is. */
function moduleWords(what) {
  const kind = what.split(',')[0];
  const speed = /^(\d+(?:\.\d+)?)(G?)BASE/.exec(kind);
  if (!speed) return `module (${kind})`;
  const mbps = Number(speed[1]) * (speed[2] ? 1000 : 1);
  return `${rateWords(mbps).replace('/s', '')} module (${kind})`;
}

/**
 * The link of a port: `{kind, word, notes}`. `module` is the port's entry of
 * `network optics --json`, when it may be read.
 */
export function linkOf(port, module) {
  const notes = [];
  if (!port.up) return { kind: 'off', word: WHY[port.why] ?? 'No link', notes };
  const slow = isSlow(port);
  let word = `${rateWords(port.mbps)} of ${port.fastest > 0 ? rateWords(port.fastest).replace(/ .*/, '') : '?'}`;
  if (!(port.fastest > 0)) word = rateWords(port.mbps) || 'Up';
  if (slow) word = `${rateWords(port.mbps)} of ${rateWords(port.fastest).replace(/ .*/, '')}: check the cable or the switch port`;
  if (slow && module) notes.push(`It holds a ${moduleWords(module.what)}`);
  if (port.bond) notes.push(port.carries === false ? `In ${port.bond}, waiting` : `In ${port.bond}`);
  else if (port.bridge) notes.push(`In ${port.bridge}`);
  return { kind: slow ? 'warn' : 'ok', word, notes };
}

/** "Broadcom 5720 · bge": the card's model and its driver. */
export const cardWords = (port) => [port.model, port.driver].filter(Boolean).join(' · ');

/** "4 queues, offloads on" for a port that is up, or nothing. */
export function queueWords(port) {
  if (!port.up || !(port.queues > 0)) return '';
  const queues = `${port.queues} ${port.queues === 1 ? 'queue' : 'queues'}`;
  return `${queues}, offloads ${port.offloads ? 'on' : 'off'}`;
}

/** What a neighbor is called: its system name, else its chassis. */
const neighborName = (neighbor) => neighbor.name || neighbor.chassis;

/** "switch core-b4, port Te1/0/12, VLAN 20", or null when nothing was heard. What does not say that it is a switch is only named. */
export function pluggedWords(neighbor) {
  if (!neighbor) return null;
  const vlan = neighbor.vlan == null ? '' : `, VLAN ${neighbor.vlan}`;
  return `${neighbor.switch ? 'switch ' : ''}${neighborName(neighbor)}, port ${neighbor.port}${vlan}`;
}

/** The errors of 24 hours, from metricsd's count: `{kind, word}`; null while there is none kept. */
export function errorWords(errors) {
  if (!errors) return null;
  const found = [
    [errors.receive, 'receive error'],
    [errors.send, 'send error'],
    [errors.dropped, 'dropped frame'],
  ].filter(([count]) => count > 0).map(([count, noun]) => `${count} ${noun}${count === 1 ? '' : 's'}`);
  return found.length === 0 ? { kind: 'off', word: 'None' } : { kind: 'warn', word: found.join(', ') };
}

/** metricsd's record of the port `name`, or null. */
export const keptPort = (history, name) => list(history?.ports).find((one) => one.port === name) ?? null;

// ---- bonds -------------------------------------------------------------------------

/** The modes a bond is made in from the console, with what a person is told of each. */
export const MODES = Object.freeze([
  {
    id: 'active-backup', name: 'One active, the others wait',
    note: 'Works with any switch, with nothing to set up there. One port carries the traffic, and another takes over when it fails.',
  },
  {
    id: '802.3ad', name: 'All active, the switch must agree (LACP)',
    note: 'Traffic spreads over every port, and a failed one drops out at once. The switch\'s ports must be set up as one LACP group, on one switch or one stack.',
  },
  {
    id: 'balance-alb', name: 'All active, with no set-up on the switch',
    note: 'Each port sends its share, and replies are spread by address. For switches that cannot do LACP.',
  },
]);

const OTHER_MODES = Object.freeze({
  'balance-rr': 'Each port in turn',
  'balance-xor': 'By a fixed rule',
  broadcast: 'Every port at once',
  'balance-tlb': 'Spread by what each port sends',
});

/** The plain name of a mode. */
export const modeName = (mode) => MODES.find((one) => one.id === mode)?.name ?? OTHER_MODES[mode] ?? mode;

export const HASHES = Object.freeze([
  { id: 'layer3+4', name: 'Address and port (layer 3+4)' },
  { id: 'layer2+3', name: 'Address (layer 2+3)' },
  { id: 'layer2', name: 'Hardware address (layer 2)' },
]);

export const hashName = (hash) => HASHES.find((one) => one.id === hash)?.name ?? hash;

export const rateName = (rate) => (rate === 'fast' ? 'Fast: every second' : 'Slow: every 30 seconds');

/** "Slot 3, ports 1 and 2" for ports of one place, else each name. */
export function portNames(ports) {
  const labels = ports.map(labelOf);
  const places = labels.map((label) => /^(.*), port (\d+)$/.exec(label));
  if (labels.length > 1 && places.every((found) => found && found[1] === places[0][1])) {
    const numbers = places.map((found) => found[2]);
    return `${places[0][1]}, ports ${andList(numbers)}`;
  }
  return andList(labels);
}

/** "a", "a and b", "a, b and c". */
export function andList(words) {
  if (words.length < 2) return words.join('');
  return `${words.slice(0, -1).join(', ')} and ${words.at(-1)}`;
}

/** The word at the head of a bond's panel: `{kind, word}`. */
export function bondState(bond) {
  if (bond.problem === 'partners') return { kind: 'warn', word: 'Partner mismatch' };
  if (bond.problem === 'down' || !bond.up) return { kind: 'bad', word: 'Down' };
  if (bond.problem === 'no-spare') return { kind: 'warn', word: 'No spare' };
  const count = list(bond.ports).filter((port) => port.carries).length;
  if (bond.mode === 'active-backup') return { kind: 'ok', word: list(bond.ports).length > 1 ? 'One port carries, the others wait' : 'Its port carries traffic' };
  const word = count === 2 && bond.ports.length === 2 ? 'Both ports carry traffic' : `${count} of ${list(bond.ports).length} ports carry traffic`;
  return { kind: 'ok', word };
}

/** The pill at the head of the Bonds card, or null. */
export function bondsPill(bonds) {
  const partners = bonds.filter((bond) => bond.problem === 'partners').length;
  if (partners > 0) return `${partners} partner ${partners === 1 ? 'mismatch' : 'mismatches'}`;
  const other = bonds.filter((bond) => bond.problem).length;
  return other > 0 ? `${other} to look at` : null;
}

const LACP = Object.freeze({
  agreed: { kind: 'ok', word: 'Agreed' },
  waiting: { kind: 'warn', word: 'Waiting' },
  'other-partner': { kind: 'warn', word: 'Another partner' },
  silent: { kind: 'warn', word: 'No answer' },
});

export const lacpOf = (word) => LACP[word] ?? null;

/** What a bond's port does: "Yes", "Yes, all of it", "No, it waits". */
export function carriesWords(bond, port) {
  if (!port.carries) return port.up ? 'No, it waits' : 'No, it has no link';
  const alone = bond.ports.filter((one) => one.carries).length === 1 && bond.ports.length > 1;
  return alone ? 'Yes, all of it' : 'Yes';
}

/** What the switch says of itself to the port, by LLDP and LACP: `{where, system}`. */
export function partnerOf(bond, port, neighbor) {
  const where = neighbor ? `${neighborName(neighbor)}, port ${neighbor.port}` : null;
  if (!port.partner) return { where, system: null };
  const first = bond.ports.find((one) => one.partner)?.partner;
  let same = '';
  if (bond.ports.find((one) => one.partner) !== port) {
    same = port.partner.system === first.system ? ': the same stack' : ': a different switch';
  }
  return { where, system: port.partner.system, key: `, key ${port.partner.key}${same}` };
}

/** What is said of a bond that has something wrong, or null. `neighbor(name)` gives what a port heard. */
export function problemWords(bond, neighbor) {
  const ports = list(bond.ports);
  if (bond.problem === 'partners') {
    const main = ports.find((port) => port.carries) ?? ports[0];
    const other = ports.find((port) => port.partner && port.partner.system !== main?.partner?.system);
    const heard = (port) => neighbor(port.name)?.name || port.partner?.system || 'another switch';
    const lead = 'Its ports answer to two switches that are not stacked.';
    if (!main || !other) return { lead, rest: `Plug both into one switch, stack the two switches, or make ${bond.name} one active, the others wait.` };
    const spare = ports.filter((port) => port.carries).length < 2 ? ` and ${bond.name} has no spare` : '';
    return {
      lead,
      rest: `${labelOf(main)} is answered by ${heard(main)} and ${labelOf(other)} by ${heard(other)}, so only ${labelOf(main)} carries traffic${spare}. Plug both into one switch, stack the two switches, or make ${bond.name} one active, the others wait.`,
    };
  }
  if (bond.problem === 'no-spare') {
    const said = (some, one, many, advice) => (some.length === 0 ? null : `${andList(some.map(labelOf))} ${some.length === 1 ? one : many}. ${advice}`);
    return {
      lead: `${bond.name} has no spare.`,
      rest: [
        said(ports.filter((port) => !port.up), 'has no link', 'have no link', 'Check the cable and the switch port.'),
        said(ports.filter((port) => port.up && port.lacp && !port.carries), 'is not agreed with the switch', 'are not agreed with the switch', 'Set the switch port up for LACP, in one group with the others.'),
      ].filter(Boolean).join(' '),
    };
  }
  if (bond.problem === 'down') return { lead: `${bond.name} is down.`, rest: 'None of its ports has a link. Check the cables and the switch ports.' };
  return null;
}

/** The days of a failover list that are within `days` of `now` (Unix seconds), oldest first; null when metricsd has kept none. */
export function failoversOf(history, name) {
  const kept = list(history?.bonds).find((one) => one.name === name);
  return kept ? list(kept.failovers) : null;
}

/** "None in 30 days", "2 in 30 days, Nov 18 3:12 AM and Nov 20 4:40 PM"; `count` is the kernel's, since the start, when nothing is kept. */
export function failoverWords(times, count, time) {
  if (times === null) return count > 0 ? `${count} since this start` : 'None since this start';
  if (times.length === 0) return 'None in 30 days';
  const shown = times.slice(-3).map((at) => time.when(at));
  return `${times.length} in 30 days, ${andList(shown)}`;
}

/** The VLAN numbers of a bond's VLAN interfaces (`bond0.20`). */
export const vlanNumbers = (bond) => list(bond.vlans).map((name) => Number(name.slice(name.lastIndexOf('.') + 1))).filter(Number.isInteger);

/**
 * The traffic of a bond's ports, by port: the points of each port's
 * received and sent bits together, on the times they share, with each
 * port's share of the whole in percent. `usage` is `metrics show --json`,
 * whose series are `{name, points: [[at, bytes a second]]}`.
 */
export function shareOfPorts(usage, ports) {
  const series = list(usage);
  const perPort = ports.map((port) => {
    const sums = new Map();
    for (const name of [`net.rx{${port.name}}`, `net.tx{${port.name}}`]) {
      for (const [at, value] of list(series.find((one) => one.name === name)?.points)) {
        if (Number.isFinite(value)) sums.set(at, (sums.get(at) ?? 0) + value);
      }
    }
    return sums;
  });
  const times = [...new Set(perPort.flatMap((sums) => [...sums.keys()]))].sort((a, b) => a - b);
  const totals = perPort.map((sums) => times.reduce((sum, at) => sum + (sums.get(at) ?? 0), 0));
  const whole = totals.reduce((sum, one) => sum + one, 0);
  return {
    times,
    values: perPort.map((sums) => times.map((at) => sums.get(at) ?? 0)),
    shares: totals.map((total) => (whole > 0 ? Math.round((total * 100) / whole) : 0)),
  };
}

/**
 * The stacked areas of `shareOfPorts`' values in a box of `width` by
 * `height`: for each port, the points of a polygon, the first port lowest.
 */
export function stackedAreas({ times, values }, width, height) {
  if (times.length < 2) return [];
  const top = times.map((_, at) => values.reduce((sum, one) => sum + one[at], 0));
  const most = Math.max(...top) || 1;
  const from = times[0];
  const span = times.at(-1) - from;
  const round = (number) => Math.round(number * 10) / 10;
  const place = (at, value) => `${round(((times[at] - from) / span) * width)},${round(height - (value / most) * height)}`;
  const below = times.map(() => 0);
  return values.map((one) => {
    const bottom = times.map((_, at) => place(at, below[at])).reverse();
    const upper = times.map((_, at) => {
      below[at] += one[at];
      return place(at, below[at]);
    });
    return [...upper, ...bottom].join(' ');
  });
}

// ---- the forms ---------------------------------------------------------------------

/** The name a new bond is offered: the first `bondN` no bond or port has. */
export function newBondName(bonds, ports) {
  const taken = new Set([...bonds, ...ports].map((one) => one.name));
  let n = 0;
  while (taken.has(`bond${n}`)) n += 1;
  return `bond${n}`;
}

/** The ports a bond may take: those in no bond (but `own`'s) and in no bridge. */
export const freePorts = (ports, own = null) => ports.filter((port) => (!port.bond || port.bond === own) && !port.bridge);

/** What a form says of one port: "eno3 · Broadcom 5720, 1 Gb · no link: no cable". */
export function portChoiceWords(port) {
  const card = [port.model, port.fastest > 0 ? rateWords(port.fastest).replace('/s', '') : ''].filter(Boolean).join(', ');
  let link;
  if (port.up) {
    const to = port.neighbor ? `, to ${neighborName(port.neighbor)} ${port.neighbor.port}` : '';
    link = `linked at ${rateWords(port.mbps)}${to}`;
  } else {
    link = (WHY[port.why] ?? 'No link').replace('No link', 'no link');
  }
  return [card, link].filter(Boolean).join(' · ');
}

/** The sentence of the ports a form does not offer, or null. */
export function notOfferedWords(ports, offered) {
  const rest = ports.filter((port) => !offered.includes(port));
  if (rest.length === 0) return null;
  const groups = new Map();
  for (const port of rest) {
    const holder = port.bond ?? port.bridge;
    groups.set(holder, [...(groups.get(holder) ?? []), port]);
  }
  const words = [...groups].map(([holder, held]) => `${portNames(held)} ${held.length === 1 ? 'is' : 'are'} in ${holder}`);
  return `Not offered: ${words.join(', and ')}. Ports of different speeds can be bonded, but the bond runs each at its own speed.`;
}

/** What is said of the chosen ports that have no link yet, one sentence each. */
export const waitingWords = (chosen) => chosen.filter((port) => !port.up).map((port) => ({
  lead: `${labelOf(port)} has no link yet:`,
  rest: `it joins the bond once ${port.why === 'no-module' ? 'a module and a cable are' : 'a cable is'} in.`,
}));
