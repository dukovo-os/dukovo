// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Containers pages make of containers(1)'s JSON (ADR 1150), as plain
// values: the two owners and their addresses, the words for a container's
// state, image, ports and use, which containers are in trouble, and whether a
// published port can be opened from the network. The pages, the badge, the
// Overview and the palette share it, so that each says the same of a
// container.

import { decides, rulesOf } from '../firewall/rules-model.js';

/**
 * Whose containers: the person's own, or the machine's. `key` is the word the
 * follow and a terminal take, `slug` the word in the page's address, `prefix`
 * the start of the action IDs, `base` the address of the API, and `admin`
 * whether it takes an administrator who is unlocked.
 */
export const OWNERS = Object.freeze({
  mine: Object.freeze({
    key: 'mine', slug: 'yours', words: 'Yours', prefix: 'containers', base: '/api/1/containers/mine', admin: false,
  }),
  machine: Object.freeze({
    key: 'machine', slug: 'machine', words: 'The machine\'s', prefix: 'containers-machine', base: '/api/1/containers/machine', admin: true,
  }),
});

/** How many of the log's last lines a follow gives first. */
export const LOG_LINES = 200;

/** The owner whose pages have `slug` in their address, or null. */
export const ownerOfSlug = (slug) => Object.values(OWNERS).find((owner) => owner.slug === slug) ?? null;

/** The action `verb` of `owner`: `containers-machine.stop`. */
export const actionId = (owner, verb) => `${owner.prefix}.${verb}`;

// What Podman takes as a name, which `containers` checks too.
const NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,252}$/;

/** Whether `name` can be a container's name: one that cannot is not asked for. */
export const isContainerName = (name) => typeof name === 'string' && NAME_PATTERN.test(name);

// A dot is escaped too, so that a container named `db.json` is not taken by the shell for a file to load.
const inPath = (name) => encodeURIComponent(name).replaceAll('.', '%2E');

/** The address of the page of the container `name` of `owner`. */
export const addressOf = (owner, name) => `/containers/${owner.slug}/${inPath(name)}`;

/** The address of the API's container `name` of `owner`, to which a verb's part is added. */
export const apiPath = (owner, name) => `${owner.base}/container/${encodeURIComponent(name)}`;

/**
 * The address that opens a shell in the container in the Terminal: a devbox
 * of the person's own is entered as `devbox enter` does.
 */
export const terminalAddress = (owner, container) => (owner.key === 'mine' && container.devbox
  ? `/terminal?devbox=${encodeURIComponent(container.name)}`
  : `/terminal?container=${owner.key}:${encodeURIComponent(container.name)}`);

/** Whether the container has processes: it runs, or is paused. */
export const isUp = (container) => container?.state === 'running' || container?.state === 'paused';

// The exit statuses of SIGKILL and SIGTERM, which a stop ends a container with.
const STOP_STATUSES = Object.freeze([137, 143]);

const isExited = (container) => container?.state === 'exited' || container?.state === 'stopped';

/** Whether a person stopped the container and it ended as a stop ends one, which is no failure. */
const stoppedAsAsked = (container) => container.stopped_by_person === true && STOP_STATUSES.includes(container.exit_code);

/**
 * Whether the container needs looking at: it runs and its health check
 * fails, or it ended with a failure that no person's stop explains.
 */
export function inTrouble(container) {
  if (isUp(container)) return container.health === 'unhealthy';
  return isExited(container) && container.exit_code !== 0 && container.stopped_by_person !== true;
}

const PLAIN_STATES = Object.freeze({
  created: { word: 'Created', kind: 'off' },
  paused: { word: 'Paused', kind: 'off' },
  stopping: { word: 'Stopping', kind: 'warn' },
  removing: { word: 'Removing', kind: 'warn' },
});

/** `{word, kind}` for the state of `container`, the kind being `ok`, `warn`, `bad` or `off` (a hollow dot). */
export function stateOf(container) {
  const state = container?.state;
  if (state === 'running') return { word: 'Running', kind: container.health === 'unhealthy' ? 'warn' : 'ok' };
  if (isExited(container)) {
    if (stoppedAsAsked(container)) return { word: 'Stopped', kind: 'off' };
    return { word: `Exited (status ${container.exit_code})`, kind: inTrouble(container) ? 'bad' : 'off' };
  }
  return Object.hasOwn(PLAIN_STATES, state) ? PLAIN_STATES[state] : { word: 'Unknown', kind: 'off' };
}

const HEALTH = Object.freeze({
  healthy: { word: 'Healthy', kind: 'ok' },
  unhealthy: { word: 'Unhealthy', kind: 'bad' },
  starting: { word: 'Health not known yet', kind: 'warn' },
});

/** `{word, kind}` for the health of a container that is up and has a check, else null. */
export const healthOf = (container) => (isUp(container) && Object.hasOwn(HEALTH, container.health ?? '') ? HEALTH[container.health] : null);

/**
 * The time, in Unix seconds, of the RFC 3339 `text`, or null: for none, for
 * one that does not read and for Go's zero time, which stands for never.
 */
export function secondsOf(text) {
  const ms = Date.parse(text ?? '');
  return Number.isFinite(ms) && ms > 0 ? Math.floor(ms / 1000) : null;
}

/** Since when the container has been as it is: its start while it is up, its end once it has ended, else when it was made. */
export function sinceOf(container) {
  if (isUp(container)) return secondsOf(container.started);
  return secondsOf(isExited(container) ? container.finished : container.created);
}

/** The first 12 digits of an image's or a container's ID, without `sha256:`. */
export const shortId = (id) => String(id ?? '').replace(/^sha256:/, '').slice(0, 12);

/** An image's reference as a table shows it: the last part of the path with its tag or short digest. */
export function imageWords(reference) {
  const text = String(reference ?? '');
  if (text === '') return '(no name)';
  if (/^(sha256:)?[0-9a-f]{64}$/.test(text)) return shortId(text);
  return text.slice(text.lastIndexOf('/') + 1).replace(/@sha256:([0-9a-f]+)$/, (_, digest) => `@${shortId(digest)}`);
}

const ANY_ADDRESS = Object.freeze(['', '0.0.0.0', '::']);
const isLoopback = (address) => address === '::1' || address.startsWith('127.');

const bracketed = (address) => (address.includes(':') ? `[${address}]` : address);

/** The address of the machine's a port is published on, in words. */
export const boundWords = ({ host_ip: address }) => (ANY_ADDRESS.includes(address ?? '') ? 'All addresses' : address);

/** A published port: "8080→80", with the address it is bound to if it is one, and "/udp". */
export function portWords({
  host_ip: address = '', host, container, protocol,
}) {
  const bound = ANY_ADDRESS.includes(address ?? '') ? '' : `${bracketed(address)}:`;
  return `${bound}${host}→${container}${protocol && protocol !== 'tcp' ? `/${protocol}` : ''}`;
}

/**
 * The address of the published TCP port `port` (`{host_ip, host}`) on the
 * machine reached as `host`, or null when others cannot reach it: it is bound
 * to this machine alone, or the firewall does not let it in. `firewall` is
 * `firewall list --json`'s answer; a rule that names a source counts as
 * letting the port in, since that source is on the network.
 */
export function openAddress(port, firewall, host) {
  const bound = port.host_ip ?? '';
  if ((port.protocol ?? 'tcp') !== 'tcp' || isLoopback(bound)) return null;
  const rules = rulesOf(firewall);
  // A deny of some sources or one card leaves the port open to the others, so the rules after it still decide.
  const deciding = rules.filter((rule) => rule.action === 'allow' || (rule.from === null && rule.on === null));
  const decision = decides(deciding.map((rule) => ({ ...rule, from: null, on: null })), { protocol: 'tcp', port: port.host, program: '' });
  if (decision.action !== 'allow') return null;
  const name = ANY_ADDRESS.includes(bound) ? host : bound;
  const where = name.startsWith('[') ? name : bracketed(name);
  return `${port.host === 443 ? 'https' : 'http'}://${where}:${port.host}/`;
}

const BINARY_UNITS = Object.freeze(['B', 'KiB', 'MiB', 'GiB', 'TiB']);

/** `bytes` as memory is counted: "24 MiB", "1.5 GiB". */
export function binaryWords(bytes) {
  let number = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  let at = 0;
  while (Math.round(number) >= 1024 && at < BINARY_UNITS.length - 1) {
    number /= 1024;
    at += 1;
  }
  const rounded = at > 0 && number < 10 ? Math.round(number * 10) / 10 : Math.round(number);
  return `${rounded} ${BINARY_UNITS[at]}`;
}

/** A share of one processor, as "1.8 %". */
export const percentWords = (percent) => `${(Number.isFinite(percent) ? percent : 0).toFixed(1)} %`;

/** The row of `rows` (a follow's `stats`) for the container `id`; `stats` gives an ID that may be the start of the whole one. */
export const statsFor = (rows, id) => (Array.isArray(rows) && id
  ? rows.find((row) => typeof row?.id === 'string' && row.id !== '' && (id.startsWith(row.id) || row.id.startsWith(id))) ?? null
  : null);

/** How many of `containers` run (paused ones too), how many do not, and how many are in trouble. */
export function countsOf(containers) {
  const list = Array.isArray(containers) ? containers : [];
  const running = list.filter(isUp).length;
  return { running, stopped: list.length - running, trouble: list.filter(inTrouble).length };
}
