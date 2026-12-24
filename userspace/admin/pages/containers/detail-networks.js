// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Networks card of one container, with the dialogs that connect it to a
// network and take it off one.

import { h, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { makeCard, quiet, rowsList } from '../services/cards.js';
import { networkRows } from './detail-model.js';
import { actionId } from './model.js';

/** Whether the container is on networks of Podman's at all: not the machine's, none, or another container's. */
const hasNetworks = (container) => !/^(host|none|container:|ns:)/.test(container.network_mode ?? '');

/** Runs the change `verb` from the dialog's button, with `words`; gives whether it ran. */
const submitter = (view, owner, verb, argsNow, words) => async (button, slot) => {
  const result = await view.api.run(actionId(owner, verb), argsNow(), { button, where: { slot }, words });
  return result.ok;
};

async function openConnect(view, owner, container, done) {
  const { name } = container;
  let found;
  try {
    found = await view.api.get(`${owner.base}/networks`);
  } catch (error) {
    view.problem(error);
    return;
  }
  const free = (Array.isArray(found) ? found : []).map((one) => one.name).filter((network) => !container.networks.includes(network));
  if (free.length === 0) {
    view.notice(`${name} is on every network there is.`);
    return;
  }
  const id = uniqueId('ct-network');
  const select = h('select', { id, class: 'input' }, free.map((network) => h('option', { value: network }, network)));
  select.value = free[0];
  const argsNow = () => ({ name, network: select.value });
  const connected = await openFormDialog(view, {
    title: `Connect ${name}`,
    icon: 'network',
    lead: ['The container can then reach the others on the network, and they it, by name.'],
    fields: [h('div', { class: 'field' }, h('label', { for: id }, 'Network'), select)],
    label: 'Connect',
    command: () => ({ action: actionId(owner, 'connect'), args: argsNow() }),
    submit: submitter(view, owner, 'connect', argsNow, { unlock: `connect ${name}`, busy: 'Connecting…' }),
  });
  if (connected) done();
}

async function openDisconnect(view, owner, name, network, done) {
  const args = { name, network };
  const disconnected = await openFormDialog(view, {
    title: `Disconnect ${name} from ${network}?`,
    icon: 'network',
    lead: ['Connections over this network end, and the others on it no longer reach the container by name.'],
    label: 'Disconnect',
    command: { action: actionId(owner, 'disconnect'), args },
    submit: submitter(view, owner, 'disconnect', () => args, { unlock: `disconnect ${name}`, busy: 'Disconnecting…' }),
  });
  if (disconnected) done();
}

/** The card: `set(container)`. `done()` is called after a change. */
export function makeNetworks(view, owner, done) {
  let latest = null;
  const connect = h('button', { class: 'btn link small', type: 'button' }, 'Connect…');
  connect.addEventListener('click', () => openConnect(view, owner, latest, done));
  const card = makeCard('networks', 'Networks', ({ networks, joins, mode }) => {
    if (!joins) return quiet(mode === 'host' ? 'It is on the machine\'s network.' : 'It has no network of its own.');
    if (networks.length === 0) return quiet('It is on no network.');
    return rowsList(networks.map(({ name, words }) => {
      const button = h('button', {
        class: 'btn link small', type: 'button', 'aria-label': `Disconnect from ${name}`, 'data-focus': `disconnect:${name}`,
      }, 'Disconnect');
      button.addEventListener('click', () => openDisconnect(view, owner, latest.name, name, done));
      return { label: name, value: [words !== '' && `${words} · `, button] };
    }));
  }, connect);
  return {
    element: card.element,
    set(container) {
      latest = { ...container, networks: container.networks ?? [] };
      connect.hidden = !hasNetworks(container);
      card.set({ networks: networkRows(container), joins: hasNetworks(container), mode: container.network_mode });
    },
  };
}
