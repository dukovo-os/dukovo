// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The fields of the Run a container dialog, with their rows of ports, folders
// and environment values and the search of a registry. The fields are the
// only place that holds what is typed, a secret's value included: `read()`
// takes it from them as the form of run-model.js, when a command or the run
// needs it.

import {
  clearError, errorSlot, fill, h, icon, showError,
} from '../../dom.js';
import { imageHint, suggestedName } from './run-model.js';

const select = (id, choices, more = {}) => h('select', { id, class: 'input', ...more },
  choices.map(([value, words]) => h('option', { value }, words)));

const input = (more) => h('input', {
  class: 'input', type: 'text', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', autocorrect: 'off', ...more,
});

const field = (label, control, ...after) => h('div', { class: 'field' },
  h('label', { for: control.getAttribute('id') }, label), control, ...after);

const hint = (words, id) => h('span', { class: 'hint', id }, words);

/** The second field of a row behind its sign, so that the sign never stands at the end of a line. */
const joined = (sign, control) => h('span', { class: 'ct-joined' }, h('span', { 'aria-hidden': 'true' }, sign), control);

/** A check box with its words. */
function tick(id, words, checked) {
  const box = h('input', { id, type: 'checkbox', checked });
  box.checked = checked;
  return { box, element: h('label', { class: 'check', for: id }, box, words) };
}

/**
 * A list of rows under `legend`, each made by `make(data, id)`, which gives
 * `{nodes, first, read}`: what the row holds, the input the focus goes to and
 * the row's values. `add` is the words of the button that adds one.
 */
function rowList({
  legend, add, make, blank, note, onInput, initial,
}) {
  const list = h('div', { class: 'ct-list' });
  const rows = [];
  let made = 0;
  const more = h('button', { class: 'btn link', type: 'button' }, add);

  function push(data) {
    made += 1;
    const row = make(data, `ct-${legend.toLowerCase()}-${made}`);
    const remove = h('button', { class: 'btn small', type: 'button', 'aria-label': `Remove this row of ${legend}` }, 'Remove');
    row.element = h('div', { class: 'ct-row' }, row.nodes, remove);
    remove.addEventListener('click', () => {
      rows.splice(rows.indexOf(row), 1);
      row.element.remove();
      more.focus();
      onInput();
    });
    rows.push(row);
    list.append(row.element);
    return row;
  }

  more.addEventListener('click', () => {
    push(blank).first.focus();
    onInput();
  });
  initial.forEach(push);
  return {
    element: h('fieldset', { class: 'field ct-rows' }, h('legend', {}, legend), list, h('div', {}, more), note && hint(note)),
    rows,
    /** The input a refusal of this list goes under: the first row's, else the button that adds one. */
    target: () => rows[0]?.first ?? more,
    read: () => rows.map((row) => row.read()),
  };
}

function portRow(onInput) {
  return (data, id) => {
    const host = input({ id: `${id}-host`, value: data.host, inputmode: 'numeric', 'aria-label': 'Port on the machine' });
    const inside = input({ id: `${id}-container`, value: data.container, inputmode: 'numeric', 'aria-label': 'Port in the container' });
    const protocol = select(`${id}-protocol`, [['tcp', 'TCP'], ['udp', 'UDP']], { 'aria-label': 'Protocol' });
    protocol.value = data.protocol;
    protocol.addEventListener('change', onInput);
    return {
      nodes: [host, h('span', { 'aria-hidden': 'true' }, '→'), inside, protocol],
      first: host,
      read: () => ({ host: host.value, container: inside.value, protocol: protocol.value }),
    };
  };
}

function folderRow(onInput) {
  return (data, id) => {
    const source = input({ id: `${id}-source`, value: data.source, class: 'input mono', 'aria-label': 'Folder or volume' });
    const target = input({ id: `${id}-target`, value: data.target, class: 'input mono', 'aria-label': 'Path in the container' });
    const readOnly = tick(`${id}-ro`, 'Read-only', data.readOnly);
    readOnly.box.addEventListener('change', onInput);
    return {
      nodes: [source, joined('→', target), readOnly.element],
      first: source,
      read: () => ({ source: source.value, target: target.value, readOnly: readOnly.box.checked }),
    };
  };
}

function environmentRow(onInput) {
  return (data, id) => {
    const name = input({ id: `${id}-name`, value: data.name, class: 'input mono', 'aria-label': 'Name of the value' });
    const value = input({
      id: `${id}-value`, value: data.secret ? '' : data.value, class: 'input mono', type: data.secret ? 'password' : 'text', 'aria-label': 'Value',
    });
    const secret = tick(`${id}-secret`, 'Secret', data.secret);
    secret.box.addEventListener('change', () => {
      value.setAttribute('type', secret.box.checked ? 'password' : 'text');
      onInput();
    });
    return {
      nodes: [name, joined('=', value), secret.element],
      first: name,
      value,
      secret: secret.box,
      read: () => ({ name: name.value, value: value.value, secret: secret.box.checked }),
    };
  };
}

/** The search of a registry, under the image: `use(name)` takes the full name chosen. */
function searchPanel(view, owner, use) {
  const term = input({ id: 'ct-search-term', type: 'search' });
  const go = h('button', { class: 'btn small', type: 'button' }, 'Search');
  const status = h('p', { class: 'small muted', role: 'status' });
  const problem = errorSlot('ct-search-error');
  const found = h('ul', { class: 'ct-found' });
  const element = h('div', { class: 'ct-search', id: 'ct-search', hidden: true },
    h('div', { class: 'field' }, h('label', { for: term.id }, 'Search for'), h('div', { class: 'ct-row' }, term, go)),
    status, problem, found);
  let latest = 0;

  async function search() {
    const words = term.value.trim();
    if (words === '') return;
    latest += 1;
    const mine = latest;
    clearError(problem, term);
    fill(found);
    status.textContent = 'Searching…';
    try {
      const hits = await view.api.get(`${owner().base}/search?${new URLSearchParams({ term: words })}`);
      if (mine !== latest) return;
      status.textContent = hits.length === 0 ? 'No image was found.' : `${hits.length} found.`;
      fill(found, hits.map((hit) => h('li', {},
        h('div', {}, h('b', { class: 'mono' }, hit.name), hit.official && h('span', { class: 'pill info' }, 'Official'),
          hit.description && h('p', { class: 'small muted' }, hit.description)),
        h('button', {
          class: 'btn small', type: 'button', 'aria-label': `Use ${hit.name}`, onclick: () => use(hit.name),
        }, 'Use'))));
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      status.textContent = '';
      showError(problem, error, term);
    }
  }

  go.addEventListener('click', search);
  term.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter') return;
    // Enter here searches; it does not press the dialog's button.
    event.preventDefault();
    search();
  });
  return { element, term };
}

/**
 * The form, filled with `initial`. `admin` offers the machine as the owner;
 * `owner()` is the owner now, `chooseOwner(key)` asks for another and gives
 * the key that holds; `onInput()` is called when anything changes; `service`
 * is the element that stands under the switch while it is on.
 */
export function makeRunForm(view, initial, {
  admin, owner, chooseOwner, onInput, service,
}) {
  let local = [];
  const image = input({
    id: 'ct-image', class: 'input mono', value: initial.image, list: 'ct-images', autofocus: true, 'aria-describedby': 'ct-image-hint',
  });
  const images = h('datalist', { id: 'ct-images' });
  const imageNote = hint('', 'ct-image-hint');
  imageNote.setAttribute('role', 'status');
  const name = input({ id: 'ct-name', value: initial.name });
  let named = initial.name !== '' && initial.name !== suggestedName(initial.image);
  const say = () => {
    imageNote.textContent = imageHint(image.value, local) || 'A local image, or a full name to fetch.';
  };
  const imageTyped = () => {
    say();
    if (!named) name.value = suggestedName(image.value);
  };
  image.addEventListener('input', imageTyped);
  name.addEventListener('input', () => { named = name.value !== ''; });

  const search = searchPanel(view, owner, (found) => {
    image.value = found.split('/').at(-1).includes(':') ? found : `${found}:latest`;
    imageTyped();
    openSearch(false);
    image.focus();
    onInput();
  });
  const searchButton = h('button', {
    class: 'btn link small', type: 'button', 'aria-expanded': 'false', 'aria-controls': 'ct-search',
  }, 'Search a registry');
  function openSearch(open) {
    search.element.hidden = !open;
    searchButton.setAttribute('aria-expanded', String(open));
    if (open) search.term.focus();
  }
  searchButton.addEventListener('click', () => openSearch(search.element.hidden));

  const whose = select('ct-owner-choice', [['mine', 'Yours'], ...(admin ? [['machine', 'The machine\'s']] : [])]);
  whose.value = initial.owner;
  // A row added later has to be as the others are while it is a service.
  const rowChanged = () => {
    apply();
    onInput();
  };
  const command = input({ id: 'ct-command', class: 'input mono', value: initial.command });
  const ports = rowList({
    legend: 'Ports', add: 'Add a port', make: portRow(onInput), blank: { host: '', container: '', protocol: 'tcp' }, onInput, initial: initial.ports, note: 'Published ports follow the firewall\'s rule for programs that listen.',
  });
  const folders = rowList({
    legend: 'Folders', add: 'Add a folder', make: folderRow(onInput), blank: { source: '', target: '', readOnly: false }, onInput, initial: initial.folders, note: 'A full path on this machine, or the name of a volume.',
  });
  const environment = rowList({
    legend: 'Environment', add: 'Add a value', make: environmentRow(onInput), blank: { name: '', value: '', secret: false }, onInput: () => rowChanged(), initial: initial.environment,
  });

  const network = select('ct-network', []);
  function setNetworks(names, chosen) {
    const own = names.filter((one) => one !== 'podman');
    if (!['default', 'none', 'host', ...own].includes(chosen)) own.push(chosen);
    fill(network, [['default', 'Default'], ['none', 'None'], ['host', 'The machine\'s network'], ...own.map((one) => [one, one])]
      .map(([value, words]) => h('option', { value }, words)));
    network.value = chosen;
  }
  setNetworks([], initial.network);
  const restart = select('ct-restart', [['no', 'Never'], ['on-failure', 'On failure'], ['always', 'Always']]);
  restart.value = initial.restart;
  const limit = (id, label, unit, value) => {
    const control = input({
      id, value, inputmode: 'decimal', 'aria-label': label,
    });
    return { control, element: h('div', { class: 'field ct-limit' }, control, h('span', { 'aria-hidden': 'true' }, unit)) };
  };
  const cpus = limit('ct-cpus', 'Processors at most', 'CPU', initial.cpus);
  const memory = limit('ct-memory', 'Memory at most, in MiB', 'MiB', initial.memory);
  const processes = limit('ct-processes', 'Processes at most', 'processes', initial.processes);
  const health = input({ id: 'ct-health', class: 'input mono', value: initial.health });
  const every = input({ id: 'ct-every', value: initial.every, inputmode: 'numeric' });

  const atBoot = h('input', { id: 'ct-service', type: 'checkbox', role: 'switch' });
  atBoot.checked = initial.service;
  const atBootRow = h('label', { class: 'check ct-switch', for: atBoot.id }, atBoot, h('b', {}, 'Start it at boot as a service'));
  const cleared = h('p', { class: 'small muted', role: 'status' });

  // What a service does not take is off while it is one, and a value marked
  // secret is emptied: a service file is read by every service.
  function apply() {
    const forMachine = owner().admin;
    if (!forMachine) atBoot.checked = false;
    atBootRow.hidden = !forMachine;
    const on = atBoot.checked;
    for (const control of [restart, health, every, cpus.control]) control.disabled = on;
    for (const option of network.querySelectorAll('option')) option.disabled = on && option.getAttribute('value') === 'host';
    if (on && network.value === 'host') network.value = 'default';
    let emptied = false;
    for (const row of environment.rows) {
      if (on && row.secret.checked) {
        row.secret.checked = false;
        row.value.value = '';
        row.value.setAttribute('type', 'text');
        emptied = true;
      }
      row.secret.disabled = on;
    }
    if (emptied) cleared.textContent = 'The secret values were emptied: a service file holds no secrets.';
    else if (!on) cleared.textContent = '';
    service.hidden = !on;
  }

  atBoot.addEventListener('change', () => {
    apply();
    onInput();
  });
  whose.addEventListener('change', async () => {
    whose.value = await chooseOwner(whose.value);
    apply();
    onInput();
  });

  say();

  const element = h('div', { class: 'ct-form' },
    field('Image', image, images, h('div', { class: 'ct-hintline' }, imageNote, searchButton), search.element),
    h('div', { class: 'ct-two' }, field('Name', name), field('Owner', whose)),
    field('Command', command, hint('Left empty, the image\'s own.')),
    ports.element,
    folders.element,
    environment.element,
    cleared,
    h('div', { class: 'ct-two' },
      h('div', {}, field('Network', network), field('Restart', restart, hint('While the machine runs.'))),
      h('fieldset', { class: 'field' }, h('legend', {}, 'Limits'), cpus.element, memory.element, processes.element)),
    h('div', { class: 'ct-two' }, field('Health check', health), field('Every, in seconds', every)),
    atBootRow,
    service);
  apply();

  return {
    element,
    /** The inputs a refusal can go under, by field. */
    inputs: () => ({
      image, name, command, network, restart, health, ports: ports.target(), folders: folders.target(), environment: environment.target(), cpus: cpus.control, memory: memory.control, processes: processes.control,
    }),
    /** Offers the images and networks of the owner chosen. */
    offer(imageNames, networkNames) {
      local = imageNames;
      fill(images, imageNames.map((one) => h('option', { value: one })));
      setNetworks(networkNames, network.value);
      say();
      apply();
    },
    /** The value field of the secret called `name`, or null. */
    secretInput: (name) => environment.rows.find((row) => row.secret.checked && row.read().name.trim() === name)?.value ?? null,
    /** Empties the secret values, once they have been sent. */
    clearSecrets() {
      for (const row of environment.rows) if (row.secret.checked) row.value.value = '';
    },
    read: () => ({
      owner: owner().key,
      image: image.value,
      name: name.value,
      command: command.value,
      ports: ports.read(),
      folders: folders.read(),
      environment: environment.read(),
      network: network.value,
      restart: restart.value,
      cpus: cpus.control.value,
      memory: memory.control.value,
      processes: processes.control.value,
      health: health.value,
      every: every.value,
      service: atBoot.checked,
    }),
  };
}

/** A lock and the words that stand where something needs the console unlocked, with the button `press`. */
export const unlockLine = (words, press) => h('p', { class: 'ct-locked' }, icon('lock'), h('span', {}, words),
  h('button', { class: 'btn small', type: 'button', onclick: press }, 'Unlock'));
