// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The cards of one container that `inspect` fills: Overview, Ports, Storage
// and Health. Each is drawn again only when what it says changes.

import { h } from '../../dom.js';
import { makeCard, quiet, rowsList } from '../services/cards.js';
import {
  checkWords, hasHealthCheck, healthRows, mountRows, overviewRows,
} from './detail-model.js';
import {
  actionId, boundWords, healthOf, isUp,
} from './model.js';
import { portOpens } from './rows.js';

const valueOf = (row, container) => {
  if (row.state) {
    const health = healthOf(container);
    return [h('span', { class: `st ${row.state.kind}` }, row.state.word), health && [' ', h('span', { class: `ct-health ${health.kind}` }, health.word)]];
  }
  if (row.code !== undefined) return [h('code', {}, row.code), row.note && [' ', h('span', { class: 'muted small' }, row.note)]];
  return row.value;
};

/** The Overview card: `set(container)`. */
export function makeOverview(view) {
  const card = makeCard('overview', 'Overview', ({ rows, container }) => rowsList(rows.map((row) => ({ label: row.label, value: valueOf(row, container) }))));
  return {
    element: card.element,
    set(container) {
      card.set({ rows: overviewRows(container, view.time), container: { state: container.state, health: container.health } });
    },
  };
}

/** The Ports card: `set(container, firewall, host)`. */
export function makePorts() {
  const card = makeCard('ports', 'Ports', ({
    ports, hostNetwork, up, firewall, host,
  }) => {
    if (ports.length === 0) return quiet(hostNetwork ? 'It is on the machine\'s network: what it listens on is reached as the firewall allows.' : 'No port is published.');
    return rowsList(ports.map((port) => {
      const opens = portOpens(port, { up, firewall, host });
      return {
        label: `${port.host} → ${port.container} ${(port.protocol ?? 'tcp').toUpperCase()}`,
        value: [boundWords(port), opens && [' · ', opens]],
      };
    }));
  });
  return {
    element: card.element,
    set(container, firewall, host) {
      card.set({
        ports: container.ports ?? [], hostNetwork: container.network_mode === 'host', up: isUp(container), firewall, host,
      });
    },
  };
}

/** The Storage card: `set(container)`. */
export function makeStorage() {
  const card = makeCard('storage', 'Storage', (rows) => (rows.length === 0
    ? quiet('No folder or volume is given to it: what it writes goes with it.')
    : rowsList(rows.map((mount) => ({
      label: mount.destination,
      value: [mount.kind === 'volume' ? 'volume ' : '', h('code', {}, mount.source), mount.readOnly ? ' · read-only' : ''],
    })))));
  return {
    element: card.element,
    set(container) {
      card.set(mountRows(container.mounts));
    },
  };
}

/** The Health card, only for a container with a check: `set(container)`. `check(button)` runs one now. */
export function makeHealth(view, owner, name, check) {
  const button = h('button', { class: 'btn link small', type: 'button' }, 'Check now');
  button.addEventListener('click', () => check(button));
  const card = makeCard('health', 'Health', ({ rows, runs }) => [
    rows.length === 0 ? quiet('No result yet.') : rowsList(rows.map((run) => ({
      label: run.at === null ? 'When unknown' : view.time.when(run.at),
      value: [
        h('span', { class: run.passed ? null : 'bad' }, run.words),
        !run.passed && run.output !== '' && h('pre', { class: 'cmdtext', tabindex: '0', 'aria-label': 'What the check printed' }, run.output),
      ],
    }))),
    runs && h('p', { class: 'small muted' }, 'Runs ', h('code', {}, runs.command), ` ${runs.every}.`),
    view.api.inline(actionId(owner, 'health'), { name }),
  ], button);
  return {
    element: card.element,
    set(container) {
      card.set(hasHealthCheck(container) && isUp(container) ? { rows: healthRows(container.health_log), runs: checkWords(container.health_check) } : null);
    },
  };
}
