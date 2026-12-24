// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The list of containers as plain values: the rows of containers(1)'s `list`
// and of the services that run a container, the filter whose choices are in
// the address, and the groups with their Compose projects. Rows are in the
// order of their names, so that a container does not move when its state does.

import { search } from '../../lib/fuzzy.js';
import { atBootOf, sinceOf as serviceSince, stateOf as serviceState } from '../services/model.js';
import { serviceHref } from '../services/needs.js';
import {
  addressOf, healthOf, imageWords, inTrouble, isUp, OWNERS, sinceOf, stateOf,
} from './model.js';

const OWNER_CHOICES = Object.freeze([
  { id: 'any', words: 'Any owner' },
  { id: 'mine', words: 'Yours' },
  { id: 'machine', words: 'The machine\'s' },
  { id: 'services', words: 'Services' },
]);

/** Whose containers a person can choose: only an administrator can see the machine's. */
export const ownerChoices = (admin) => (admin ? OWNER_CHOICES : OWNER_CHOICES.filter((choice) => choice.id !== OWNERS.machine.key));

export const STATE_CHOICES = Object.freeze([
  { id: 'any', words: 'Any state' },
  { id: 'running', words: 'Running' },
  { id: 'stopped', words: 'Stopped' },
  { id: 'trouble', words: 'In trouble' },
]);

const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

const textOr = (value, other) => (typeof value === 'string' ? value : other);

/** The row of a container of `owner`, from `list`'s entry. */
function containerRow(owner, container) {
  return {
    key: `${owner.key}:${container.name}`,
    group: owner.key,
    owner,
    name: container.name,
    id: textOr(container.id, ''),
    href: addressOf(owner, container.name),
    state: stateOf(container),
    health: healthOf(container),
    image: textOr(container.image, ''),
    ports: Array.isArray(container.ports) ? container.ports : [],
    hostNetwork: container.network_mode === 'host',
    project: textOr(container.project, null),
    devbox: container.devbox === true,
    up: isUp(container),
    trouble: inTrouble(container),
    since: sinceOf(container),
    memory: null,
    container,
  };
}

/** The rows of `list` (`containers list --json`) for `owner`. */
export const containerRows = (owner, list) => (Array.isArray(list) ? list : [])
  .filter((container) => typeof container?.name === 'string' && container.name !== '')
  .map((container) => containerRow(owner, container))
  .sort(byName);

/** A published port of a service, `"8080:80"` or `"127.0.0.1:53:53/udp"`, as `list` gives one; null for text that is none. */
export function servicePort(text) {
  const found = /^(?:(\[[^\]]+\]|[^:]+):)?(\d+):(\d+)(?:\/(tcp|udp))?$/.exec(String(text));
  if (!found) return null;
  const [, address = '', host, container, protocol = 'tcp'] = found;
  return {
    host_ip: address.replace(/^\[|\]$/g, ''), host: Number(host), container: Number(container), protocol,
  };
}

/** The rows of the services that run a container, from `GET /api/1/services` at `now` (Unix seconds). */
export function serviceRows(show, now) {
  return (Array.isArray(show?.services) ? show.services : [])
    .filter((service) => typeof service?.name === 'string' && typeof service.container?.image === 'string')
    .map((service) => {
      const state = serviceState(service);
      const memory = service.usage?.memory_bytes;
      return {
        key: `services:${service.name}`,
        group: 'services',
        owner: null,
        name: service.name,
        id: '',
        href: serviceHref(service.name),
        state,
        health: null,
        image: service.container.image,
        ports: (Array.isArray(service.container.ports) ? service.container.ports : []).map(servicePort).filter(Boolean),
        hostNetwork: false,
        project: null,
        devbox: false,
        up: state.id === 'running' || state.id === 'listening' || state.id === 'starting',
        trouble: state.id === 'failed',
        off: atBootOf(service).id === 'off',
        since: serviceSince(show.now_ms, service.since_ms, now),
        memory: Number.isFinite(memory) ? memory : null,
        container: null,
      };
    })
    .sort(byName);
}

const passesState = (row, state) => {
  if (state === 'running') return row.up;
  if (state === 'stopped') return !row.up;
  if (state === 'trouble') return row.trouble;
  return true;
};

/** The rows that pass `{q, owner, state}`, in the order they came; the words of `q` match the name, the image and the project. */
export function filterRows(rows, { q, owner, state }) {
  const chosen = rows.filter((row) => (owner === 'any' || row.group === owner) && passesState(row, state));
  if (q.trim() === '') return chosen;
  const found = new Set(search(chosen.map((row) => ({ title: row.name, keywords: [row.image, imageWords(row.image), row.project ?? ''], row })), q, { limit: Infinity })
    .map((one) => one.row.row));
  return chosen.filter((row) => found.has(row));
}

/** The rows of one owner as `[{project, rows}]`: each Compose project by name, then the containers of none. */
export function projectsOf(rows) {
  const projects = new Map();
  for (const row of rows) {
    const key = row.project ?? '';
    projects.set(key, [...(projects.get(key) ?? []), row]);
  }
  return [...projects.keys()].sort((a, b) => Number(a === '') - Number(b === '') || (a < b ? -1 : 1))
    .map((key) => ({ project: key === '' ? null : key, rows: projects.get(key) }));
}

/** The filter in the address `params`, for an administrator or not: `{q, owner, state}`, a choice that is not one read as any. */
export function queryOf(params, admin) {
  const pick = (name, choices) => (choices.some((choice) => choice.id === params.get(name)) ? params.get(name) : 'any');
  return { q: params.get('q') ?? '', owner: pick('owner', ownerChoices(admin)), state: pick('state', STATE_CHOICES) };
}

/** The address of the list with the filter in it, leaving out what is no filter. */
export function listAddress({ q, owner, state }) {
  const params = new URLSearchParams();
  if (q.trim() !== '') params.set('q', q);
  if (owner !== 'any') params.set('owner', owner);
  if (state !== 'any') params.set('state', state);
  const text = params.toString();
  return text === '' ? '/containers' : `/containers?${text}`;
}
