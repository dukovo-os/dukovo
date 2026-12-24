// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Bonds panel of the Networking page: each bond with its ports, what
// LACP agreed with the switch, its traffic by port and its failovers, and the
// buttons that change it, add a VLAN to it or take it away. The words are
// links-model.js's; the dialogs are bond-form.js's and vlan-form.js's.

import { fill, h, icon } from '../../dom.js';
import {
  andList, bondsOf, bondsPill, bondState, carriesWords, failoversOf, failoverWords, hashName, labelOf, lacpOf,
  modeName, partnerOf, portNames, portsOf, problemWords, rateName, rateWords, shareOfPorts, stackedAreas, vlanNumbers,
} from './links-model.js';
import { svg } from './optics.js';

const CHART = { width: 300, height: 72 };

/** The traffic of the last 24 hours, stacked by port, with each port's share. */
function chartOfBond(bond, ports, usage) {
  if (ports.length < 2) return null;
  const share = shareOfPorts(usage, ports);
  const areas = stackedAreas(share, CHART.width, CHART.height);
  if (areas.length === 0) return null;
  const words = ports.map((port, at) => `${labelOf(port)} carries ${share.shares[at]} percent`);
  const picture = svg('svg', {
    class: 'net-shares', viewBox: `0 0 ${CHART.width} ${CHART.height}`, preserveAspectRatio: 'none', role: 'img',
    'aria-label': `${bond.name}'s traffic over 24 hours, by port: ${andList(words)}`,
  }, ...areas.map((points, at) => svg('polygon', { class: `port-${at % 4}`, points })));
  return h('div', { class: 'net-chart-box' },
    h('span', { class: 'small muted' }, 'Traffic by port, 24 h'),
    picture,
    h('ul', { class: 'net-legend' }, ports.map((port, at) => h('li', {},
      h('span', { class: `swatch port-${at % 4}`, 'aria-hidden': 'true' }), `${labelOf(port)}: ${share.shares[at]}%`))));
}

/**
 * The panel. `set(data)` draws `{bonds, ports, history, usage, trying}`.
 * `actions` gives the dialogs: `change(bond)`, `vlan(bond)`, `remove(bond)`
 * and `removeVlan(name)`.
 */
export function makeBonds(view, actions) {
  const pill = h('span', { class: 'pill warn', hidden: true });
  const content = h('div', { class: 'net-bonds' });
  const errors = h('div', { class: 'net-errors' });
  const element = h('section', { class: 'card', 'aria-labelledby': 'bonds-h', hidden: true },
    h('h2', { id: 'bonds-h' }, 'Bonds', pill), errors, content);
  let last = null;
  let data = null;

  const button = (label, run, name) => {
    const made = h('button', { class: 'btn small', type: 'button', 'data-act': `${name}:${label}` }, label);
    made.addEventListener('click', run);
    return made;
  };

  function rowsOf(bond, ports, tried) {
    const vlans = vlanNumbers(bond);
    const where = vlans.length > 0 ? ` on VLAN ${andList(vlans.map(String))}` : '';
    const times = failoversOf(data.history, bond.name);
    const lacp = bond.mode === '802.3ad';
    const total = bond.mbps > 0 ? ` · ${rateWords(bond.mbps)} in all` : '';
    const pair = (name, ...value) => [h('dt', {}, name), h('dd', {}, ...value)];
    return h('dl', { class: 'rows' },
      pair('Ports', `${portNames(ports)}${total}`),
      bond.mode !== 'active-backup' && bond.hash && pair('Spread by', hashName(bond.hash)),
      lacp && bond.rate && pair('LACP rate', rateName(bond.rate)),
      !lacp && bond.primary && pair('Primary port', labelOf(ports.find((port) => port.name === bond.primary)) || bond.primary),
      pair('MTU', `${bond.mtu}`, tried && [' · ', h('span', { class: 'st warn' }, 'being tried')]),
      pair('Addresses', bond.addresses.length === 0 ? h('span', { class: 'muted' }, 'none') : [h('span', { class: 'mono' }, bond.addresses.join(', ')), where]),
      bond.addresses.length === 0 && vlans.length > 0 && pair('VLANs', vlans.join(', ')),
      pair('Failovers', failoverWords(times, bond.failovers, view.time)));
  }

  function tableOf(bond, neighbor) {
    const lacp = bond.mode === '802.3ad';
    const columns = ['Port', 'Carries traffic', ...(lacp ? ['LACP with the switch'] : []), 'Partner, as the switch reports it'];
    const row = (port) => {
      const partner = partnerOf(bond, port, neighbor(port.name));
      const agreed = lacpOf(port.lacp);
      const cells = [
        h('b', {}, labelOf(port)),
        carriesWords(bond, port),
        ...(lacp ? [agreed ? h('span', { class: `st ${agreed.kind}` }, agreed.word) : '—'] : []),
        [partner.where ?? h('span', { class: 'muted' }, 'Nothing heard'),
          partner.system && h('small', {}, 'System ', h('span', { class: 'mono' }, partner.system), partner.key)],
      ];
      return h('tr', {}, cells.map((cell, at) => h('td', { 'data-label': columns[at] }, cell)));
    };
    return h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
      h('caption', { class: 'sr-only' }, `${bond.name}'s ports and their partners`),
      h('thead', {}, h('tr', {}, columns.map((name) => h('th', { scope: 'col' }, name)))),
      h('tbody', {}, bond.ports.map(row))));
  }

  function panelOf(bond) {
    const all = portsOf(data.ports);
    const ports = bond.ports.map((one) => all.find((port) => port.name === one.name) ?? one);
    const neighbor = (name) => all.find((port) => port.name === name)?.neighbor ?? null;
    const state = bondState(bond);
    const tried = data.trying === bond.name;
    const problem = problemWords(bond, neighbor);
    const admin = view.session.admin === true;
    const mismatch = bond.problem === 'partners';
    const banner = problem && h('div', { class: 'banner warn' }, icon('warn'), h('div', {},
      h('p', {}, h('b', {}, problem.lead), ' ', problem.rest),
      mismatch && admin && bond.made_by_settings && h('div', { class: 'btns' }, button('Change the mode…', () => actions.change(bond), bond.name))));
    return h('div', { class: 'panel', 'data-bond': bond.name },
      h('div', { class: 'net-panel-head' },
        h('h3', {}, bond.name), h('span', { class: 'muted' }, modeName(bond.mode)), h('span', { class: `st ${state.kind}` }, state.word)),
      banner,
      !mismatch && h('div', { class: 'net-detail' }, rowsOf(bond, ports, tried), chartOfBond(bond, ports, data.usage)),
      tableOf(bond, neighbor),
      mismatch && h('p', { class: 'small' }, `Failovers: ${failoverWords(failoversOf(data.history, bond.name), bond.failovers, view.time)}.`),
      !bond.made_by_settings && h('p', { class: 'hint' }, 'Made with ip(8), so the console leaves it as it is.'),
      admin && bond.made_by_settings && !mismatch && h('div', { class: 'btns' },
        button('Change…', () => actions.change(bond), bond.name),
        button(`Add a VLAN to ${bond.name}…`, () => actions.vlan(bond.name), bond.name),
        vlanNumbers(bond).map((number) => button(`Remove VLAN ${number}…`, () => actions.removeVlan(`${bond.name}.${number}`), bond.name)),
        button('Remove…', () => actions.remove(bond), bond.name)));
  }

  return {
    element,
    errors,
    set(next) {
      data = next;
      const bonds = bondsOf(next.bonds);
      element.hidden = bonds.length === 0;
      const words = bondsPill(bonds);
      pill.hidden = words === null;
      pill.textContent = words ?? '';
      // Drawn again only when what it says changes, so that a button in hand stays in hand.
      const key = JSON.stringify([view.session.admin, next]);
      if (key === last) return;
      last = key;
      const held = element.contains(document.activeElement) ? document.activeElement.dataset?.act : null;
      fill(content, bonds.map(panelOf));
      if (held) element.querySelector(`[data-act="${held}"]`)?.focus();
    },
  };
}
