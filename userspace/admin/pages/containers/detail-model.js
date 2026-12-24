// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the page of one container makes of `inspect`, `env`, `processes` and
// the follow's numbers, as plain values: the rows of its cards and the last
// five minutes of what it uses.

import { pointsOf } from '../../lib/spark-model.js';
import {
  binaryWords, secondsOf, shortId, stateOf,
} from './model.js';

/** How long what a container used is kept and drawn, in seconds. */
export const USAGE_SPAN = 300;

/** The words of a command: an argument with a space or a quote is put in quotes, so that where one ends is seen. */
export const commandWords = (words) => (Array.isArray(words) ? words : [])
  .map((word) => (/^[^\s"'\\]+$/.test(word) ? word : `"${String(word).replace(/[\\"]/g, '\\$&')}"`))
  .join(' ');

const RESTARTS = Object.freeze({
  no: 'No',
  'on-failure': 'On failure, while the machine runs',
  always: 'Always, while the machine runs',
  'unless-stopped': 'Unless it was stopped, while the machine runs',
});

export const restartWords = (policy) => RESTARTS[policy] ?? policy ?? RESTARTS.no;

/** "1 CPU · 256 MiB · 512 processes", or "None". */
export function limitsWords(limits) {
  const words = [
    limits?.cpus > 0 && `${Math.round(limits.cpus * 100) / 100} ${limits.cpus === 1 ? 'CPU' : 'CPUs'}`,
    limits?.memory > 0 && binaryWords(limits.memory),
    limits?.processes > 0 && `${limits.processes} processes`,
  ].filter(Boolean);
  return words.length > 0 ? words.join(' · ') : 'None';
}

/**
 * The rows of the Overview card, `{label, ...}`, for `container` (`inspect`);
 * `time` is the console's. A row has `value` (text), `code` (text set as a
 * program writes it, with a muted `note`) or `state` (the Now row).
 */
export function overviewRows(container, time) {
  const rows = [{ label: 'Now', state: stateOf(container), health: container.health ?? null }];
  rows.push({ label: 'Image', code: container.image || '(no name)', note: container.image_id ? `sha256:${shortId(container.image_id)}` : '' });
  const command = commandWords([...(container.entrypoint ?? []), ...(container.command ?? [])]);
  if (command !== '') rows.push({ label: 'Command', code: command });
  const started = secondsOf(container.started);
  const by = container.started_by ? `by ${container.started_by}` : '';
  if (started !== null) rows.push({ label: 'Started', value: [time.when(started), by].filter(Boolean).join(' · ') });
  else if (by) rows.push({ label: 'Made', value: by });
  const finished = secondsOf(container.finished);
  if (finished !== null && container.state !== 'running' && container.state !== 'paused') rows.push({ label: 'Ended', value: time.when(finished) });
  rows.push({ label: 'Restart', value: restartWords(container.restart) });
  if (container.project) {
    const service = container.labels?.['com.docker.compose.service'];
    rows.push({ label: 'Compose project', value: service ? `${container.project} (service ${service})` : container.project });
  }
  if (container.pod) rows.push({ label: 'Pod', value: container.pod });
  if (container.devbox) rows.push({ label: 'Devbox', value: 'Yes' });
  rows.push({ label: 'Limits', value: limitsWords(container.limits) });
  if (container.can_checkpoint === false) {
    rows.push({ label: 'Checkpoint', value: `It cannot be checkpointed: ${container.why ?? 'it shares part of the machine'}.` });
  }
  return rows;
}

/** Folders and volumes as `[{destination, kind, source, readOnly}]`. */
export const mountRows = (mounts) => (Array.isArray(mounts) ? mounts : []).map((mount) => ({
  destination: mount.destination, kind: mount.type, source: mount.source, readOnly: mount.read_only === true,
}));

/**
 * The networks it is on as `[{name, words}]`, where the words are its
 * addresses there and the names the others find it by; none while it is down.
 */
export function networkRows(container) {
  const details = new Map((container.network_details ?? []).map((one) => [one.name, one]));
  return (container.networks ?? []).map((name) => {
    const { addresses = [], names = [] } = details.get(name) ?? {};
    const called = names.length > 0 && `name${names.length === 1 ? '' : 's'} ${names.join(', ')}`;
    return { name, words: addresses.length === 0 ? '' : [...addresses, called].filter(Boolean).join(' · ') };
  });
}

/** What the health check runs and how often, `{command, every}` as words, or null when it is not known. */
export function checkWords(check) {
  if (!check?.command?.length) return null;
  const { command, every } = check;
  const often = every >= 120 && every % 60 === 0 ? `${every / 60} min` : `${every} s`;
  return { command: command.length === 1 ? command[0] : commandWords(command), every: every ? `every ${often}` : 'only when asked' };
}

/** The results of the health check, the newest first: `{at, passed, words, output}`. */
export function healthRows(log) {
  return (Array.isArray(log) ? log : []).map((run) => {
    const start = secondsOf(run.start);
    const took = Date.parse(run.end) - Date.parse(run.start);
    const passed = run.exit_code === 0;
    const outcome = passed ? 'Passed' : `Failed (status ${run.exit_code})`;
    return {
      at: start,
      passed,
      words: Number.isFinite(took) && took >= 0 ? `${outcome} in ${took < 1000 ? `${took} ms` : `${(took / 1000).toFixed(1)} s`}` : outcome,
      output: String(run.output ?? '').trim(),
    };
  }).reverse();
}

/** Whether the container has a health check: it has a result, or Podman says how its health is. */
export const hasHealthCheck = (container) => Boolean(container?.health) || (container?.health_log?.length ?? 0) > 0;

/**
 * The rows of the Environment card from `inspect`'s names and, once they are
 * asked for, `env`'s values: `{name, value}`, where the value is null while
 * hidden. A secret's value is never given.
 */
export function envRows(names, values = null) {
  const found = new Map((Array.isArray(values) ? values : []).map((one) => [one.name, one.value]));
  return (Array.isArray(names) ? names : []).map((one) => ({
    name: one.name,
    secret: one.secret === true,
    value: one.secret || values === null ? null : found.get(one.name) ?? '',
  }));
}

/** The rows of the Processes table from `processes`: the cells as text. */
export const processRows = (processes) => (Array.isArray(processes) ? processes : []).map((one) => [
  String(one.pid), String(one.user ?? ''), `${(Number(one.cpu) || 0).toFixed(1)} %`, binaryWords(one.memory), String(one.command ?? ''),
]);

/**
 * `samples` with the row of a `stats` event taken `at` (RFC 3339) added, and
 * without those older than the span the charts draw.
 */
export function addSample(samples, at, row) {
  const seconds = Date.parse(at) / 1000;
  if (!row || !Number.isFinite(seconds)) return samples;
  return [...samples.filter((one) => one.at > seconds - USAGE_SPAN && one.at < seconds), { at: seconds, row }];
}

/** The rate per second of the counter `name` between each sample and the one before; a counter that fell began again and gives no point. */
function rates(samples, name) {
  return samples.slice(1).flatMap((sample, at) => {
    const before = samples[at];
    const change = sample.row[name] - before.row[name];
    const span = sample.at - before.at;
    return change >= 0 && span > 0 ? [[sample.at, change / span]] : [];
  });
}

/** The series of the Usage card from `samples`, each as lib/spark-model.js's points. */
export function usageSeries(samples) {
  const figure = (name) => pointsOf(samples.map((one) => [one.at, one.row[name]]));
  return {
    cpu: figure('cpu_percent'),
    memory: figure('memory_bytes'),
    netIn: pointsOf(rates(samples, 'net_in')),
    netOut: pointsOf(rates(samples, 'net_out')),
    read: pointsOf(rates(samples, 'block_read')),
    write: pointsOf(rates(samples, 'block_write')),
  };
}
