// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a tried `network` change is about, for the trial's banner and the
// values it marks, from the words of its command.

/**
 * What the words of a `network` change (`['network', 'bond', 'add', ...]`)
 * are about: `{name, what}`, the interface and a sentence for the banner of
 * the trial, or `{name: null, what: null}`.
 */
export function triedWords(argv) {
  const [, first, second, third, fourth] = (Array.isArray(argv) ? argv : []);
  if (first === 'set') return { name: second ?? null, what: null };
  if (first === 'mtu') return { name: second, what: third === 'default' ? `${second}'s MTU, back to the default.` : `${second}'s MTU, to ${third}, and its ports' with it.` };
  if (first === 'bond') {
    const what = { add: `A new bond, ${third}.`, set: `The settings of ${third}.`, remove: `${third} is taken away.` }[second];
    return what ? { name: third, what } : { name: null, what: null };
  }
  if (first === 'vlan' && second === 'add') return { name: `${third}.${fourth}`, what: `VLAN ${fourth} on ${third}.` };
  if (first === 'vlan' && second === 'remove') return { name: third, what: `${third} is taken away.` };
  return { name: null, what: null };
}

