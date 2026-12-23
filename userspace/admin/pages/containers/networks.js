// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Networks (/containers/networks): the networks of the person's own or of
// the machine's containers, how many containers are on each, making one from
// a spec (containers(1), NETWORKS) and removing one. A macvlan, ipvlan or
// internal network is for the machine's alone, as Podman has it.

import { h, icon } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { actionId } from './model.js';
import { ownedPage } from './owned.js';
import { askRemove, removeButton, table } from './remove.js';

// Podman's own network, which it does not remove.
const DEFAULT_NETWORK = 'podman';

const KINDS = [['bridge', 'Bridge'], ['macvlan', 'macvlan'], ['ipvlan', 'ipvlan']];

/** "Bridge", or "macvlan on eth0": the interface a network of the machine's card is on. */
function kindWords(network) {
  if (network.driver === 'bridge') return 'Bridge';
  return network.interface ? `${network.driver} on ${network.interface}` : network.driver;
}

/** The addresses a network gives out. A macvlan with no subnet of its own is served by the LAN. */
function subnetWords(network) {
  const subnets = (network.subnets ?? []).map((one) => one.subnet).join(', ');
  if (subnets !== '') return subnets;
  return network.driver === 'bridge' ? 'None' : 'From the LAN\'s DHCP';
}

// Which field a refusal of the spec is about, the narrower first.
const ABOUT = [['gateway', /gateway/], ['subnet', /subnet/], ['parent', /parent|interface/], ['name', /name/]];

function field(id, label, input, hint) {
  return h('div', { class: 'field' }, h('label', { for: id }, label), input, hint && h('span', { class: 'hint' }, hint));
}

const textInput = (id, more = {}) => h('input', {
  id, class: 'input', type: 'text', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', ...more,
});

/** The dialog Make a network. Gives whether one was made. */
function make(view, owner) {
  const name = textInput('ct-net-name', { autofocus: true });
  const subnet = textInput('ct-net-subnet');
  const gateway = textInput('ct-net-gateway');
  const kind = h('select', { id: 'ct-net-kind', class: 'input' }, KINDS.map(([value, words]) => h('option', { value }, words)));
  kind.value = 'bridge';
  const parent = textInput('ct-net-parent');
  const internal = h('input', { id: 'ct-net-internal', type: 'checkbox' });
  const parentField = field('ct-net-parent', 'The machine\'s interface', parent, 'Such as eth0. The containers are on its network, with addresses of their own.');
  parentField.hidden = true;
  kind.addEventListener('change', () => { parentField.hidden = kind.value === 'bridge'; });

  const specText = () => {
    const spec = { name: name.value.trim() };
    if (owner.admin && kind.value !== 'bridge') spec.driver = kind.value;
    if (subnet.value.trim() !== '') spec.subnet = subnet.value.trim();
    if (gateway.value.trim() !== '') spec.gateway = gateway.value.trim();
    if (spec.driver && parent.value.trim() !== '') spec.parent = parent.value.trim();
    if (owner.admin && internal.checked) spec.internal = true;
    return JSON.stringify(spec);
  };
  const action = actionId(owner, 'network-create');
  return openFormDialog(view, {
    title: 'Make a network',
    lead: ['Containers on one network reach each other by name.'],
    fields: [
      field('ct-net-name', 'Name', name),
      owner.admin && field('ct-net-kind', 'Kind', kind),
      owner.admin && parentField,
      field('ct-net-subnet', 'Subnet', subnet, 'Such as 10.89.5.0/24. Left empty, one is chosen.'),
      field('ct-net-gateway', 'Gateway', gateway, 'Needs a subnet.'),
      owner.admin && h('label', { class: 'check', for: internal.id }, internal, 'Internal: no way out of this network'),
    ].filter(Boolean),
    label: 'Make the network',
    command: () => (name.value.trim() === '' ? null : { action, args: { spec: specText() } }),
    async submit(button, slot) {
      const label = name.value.trim();
      const result = await view.api.run(action, { spec: specText() }, {
        button, where: { slot: document.createElement('div') }, words: { unlock: `make the network ${label}`, running: `Making ${label}`, done: `The network ${label} is made.` },
      });
      if (result.error) {
        // The server says what is wrong of the one argument there is; its words say which field.
        const words = `${result.error.title} ${result.error.detail}`;
        const about = result.error.id === 'ADM-125' ? ABOUT.find(([, pattern]) => pattern.test(words))?.[0] : undefined;
        const input = { gateway, subnet, parent, name }[about];
        view.problem(result.error, { slot, fields: input ? { spec: input } : {} });
      }
      return result.ok;
    },
  });
}

export async function show(view) {
  let again;

  async function makeOne(owner) {
    if (await make(view, owner)) again();
  }

  async function remove(owner, network, used) {
    const done = await askRemove(view, {
      owner,
      verb: 'network-remove',
      args: { network: network.name },
      name: network.name,
      lead: [used > 0 ? 'Containers are on this network: disconnect or remove them first.' : 'No container is on this network.'],
    });
    if (done) again();
  }

  again = await ownedPage(view, {
    title: 'Networks',
    plural: 'networks',
    buttons: (current) => [h('button', { class: 'btn default', type: 'button', onclick: () => makeOne(current()) }, icon('plus'), 'Make a network')],
    reads: ['/networks'],
    extras: [''],
    draw(owner, [networks, containers]) {
      if (networks.length === 0) return h('p', { class: 'muted' }, 'There is no network yet.');
      const countOn = (name) => containers.filter((one) => one.networks.includes(name)).length;
      return table(['Name', 'Kind', 'Subnet', 'Internal', 'Containers'], networks.map((network) => {
        const used = containers ? countOn(network.name) : null;
        return h('tr', {},
          h('td', { 'data-label': 'Name' }, h('b', {}, network.name)),
          h('td', { 'data-label': 'Kind' }, kindWords(network)),
          h('td', { 'data-label': 'Subnet', class: 'mono' }, subnetWords(network)),
          h('td', { 'data-label': 'Internal' }, network.internal ? 'Yes' : 'No'),
          h('td', { 'data-label': 'Containers', class: 'num' }, used === null ? 'Not known' : String(used)),
          h('td', { class: 'end' }, network.name !== DEFAULT_NETWORK && removeButton(`ct-net-remove-${network.name}`, network.name, () => remove(owner, network, used))));
      }));
    },
  });
}
