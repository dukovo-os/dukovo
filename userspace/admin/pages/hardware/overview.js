// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Hardware page gives the Overview: the checks of the last result
// that failed or warned, each with its ID, a restart or shut down that waits,
// and the row that says what the machine is and when it was last checked.
// Every read is the person's own. The part imports only dom.js, which the
// shell has, since the Overview reads it on every visit. It also gives
// /setup the step "Share this machine's hardware", which is done on the
// Hardware page.

import { h } from '../../dom.js';

const read = (cx, path) => cx.cache(path, 5000, () => cx.api.get(path).catch(() => null));
const checksOf = (last) => (Array.isArray(last?.checks) ? last.checks : []);

/** "Restarts in 52 seconds" for a minute or less, "Shuts down at 3:00 AM" for longer; `shutdown` is `power.status`'s, null for none. */
function waitingWords(shutdown, time) {
  if (!shutdown) return null;
  const what = shutdown.end === 'reboot' ? 'Restarts' : 'Shuts down';
  const left = shutdown.in_seconds;
  if (typeof left === 'number' && left <= 0) return `${what} now`;
  if (typeof left === 'number' && left <= 60) return `${what} in ${Math.ceil(left)} ${Math.ceil(left) === 1 ? 'second' : 'seconds'}`;
  return Number.isFinite(shutdown.at_ms) ? `${what} at ${time.clock(shutdown.at_ms / 1000)}` : what;
}

/** The IDs of the checks of `last` that ended with `result`, each once. */
const idsOf = (last, result) => [...new Set(checksOf(last).filter((one) => one.result === result && one.id).map((one) => one.id))];

/** The things to look at from the last check `last` and the restart `shutdown` that waits, with `time` as lib/time.js's. */
export function needsOf(last, shutdown, time) {
  const found = [];
  for (const [result, severity] of [['failed', 'bad'], ['warning', 'warn']]) {
    const ids = idsOf(last, result);
    if (ids.length > 0) {
      const advice = checksOf(last).find((one) => one.result === result && one.advice)?.advice;
      found.push({
        id: `hardware-${result}`, severity, title: `Hardware check found ${ids.join(', ')}`, detail: advice ?? 'See the Last check card.', href: '/hardware#check', icon: 'hardware', at: last.time,
      });
    }
  }
  const waiting = waitingWords(shutdown, time);
  if (waiting) {
    found.push({
      id: 'hardware-power', severity: 'info', title: waiting, detail: 'Cancel it from Hardware.', href: '/hardware#power', icon: 'power', at: null,
    });
  }
  return found;
}

/** The things to look at, for the Overview. */
export async function needs(cx) {
  const [last, power] = await Promise.all([read(cx, '/api/1/hardware/check'), read(cx, '/api/1/power')]);
  return needsOf(last, power?.shutdown ?? null, cx.time);
}

/** The row of the server card: the machine and when its hardware was last checked. */
export async function rows(cx) {
  const [machine, last] = await Promise.all([read(cx, '/api/1/hardware'), read(cx, '/api/1/hardware/check')]);
  const name = [machine?.maker, machine?.model].filter((word) => typeof word === 'string' && word.trim() !== '').join(' ');
  if (name === '') return [];
  const checked = Number.isFinite(last?.time) ? `checked ${cx.time.relative(last.time)}` : 'not checked yet';
  return [{ label: 'Machine', value: `${name} · ${checked}`, order: 35 }];
}

const SHARE_TITLE = 'Share this machine\'s hardware';
const SHARE_SUMMARY = 'Optional. Tell the Dukovo developers which parts this machine has and whether each one works. Nothing in it names you or this machine.';

// Read afresh each time: what the machine shared is not kept in the console.
const profilesOf = (cx) => cx.api.get('/api/1/hardware/profiles');

export const steps = [{
  id: 'share-hardware',
  title: SHARE_TITLE,
  order: 100,
  points: 0,
  action: null,
  // An administrator's, on a machine whose report.toml lets a profile be sent.
  async available(cx) {
    if (cx.session?.admin !== true) return false;
    try {
      return (await profilesOf(cx)).enabled === true;
    } catch {
      return false;
    }
  },
  async done(cx) {
    const profiles = await profilesOf(cx);
    return profiles.sent.length + profiles.waiting.length > 0;
  },
  summary: async () => SHARE_SUMMARY,
  /** There is nothing to fill in here: the profile is read and sent on the Hardware page, and `args: null` says so to /setup. */
  form: () => ({
    element: h('section', { class: 'card', 'aria-labelledby': 'share-step-h' },
      h('h2', { id: 'share-step-h', tabindex: '-1' }, SHARE_TITLE),
      h('p', { class: 'muted' }, 'You read every line before anything is sent. It is done on its own page.')),
    args: null,
    href: '/hardware#share',
  }),
}];
