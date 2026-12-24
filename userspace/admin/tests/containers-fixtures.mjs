// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Containers pages read, as admind answers it (containers(1),
// OUTPUT), for their tests. The time is the Snapshots fixtures': Saturday
// Nov 14 2026, 10:12 UTC.

/** A container's ID: 64 hex digits that start with `n`. */
export const idOf = (n) => String(n).padStart(2, '0').padEnd(64, 'a');

/** An entry of `list`. */
export const listed = (name, more = {}) => ({
  id: idOf(name.length), name, image: `docker.io/library/${name}:1.0`, image_id: idOf(9), state: 'running', exit_code: 0, stopped_by_person: false, health: null,
  started: '2026-11-14T09:02:00Z', finished: null, created: '2026-11-13T08:00:00Z', ports: [], networks: ['default'], network_mode: 'bridge', project: null, pod: null,
  devbox: false, started_by: null, labels: {}, ...more,
});

/** The person's own: a devbox, a container that ended well and one a person stopped. */
export const mine = () => [
  listed('ubuntu', { id: idOf(1), devbox: true, network_mode: 'host', image: 'quay.io/toolbx/ubuntu-toolbox:24.04' }),
  listed('scratch', { id: idOf(2), state: 'exited', finished: '2026-11-13T18:00:00Z', image: 'docker.io/library/alpine:3.22' }),
  listed('db', { id: idOf(3), state: 'exited', exit_code: 143, stopped_by_person: true, finished: '2026-11-14T08:00:00Z' }),
];

/** The machine's: a Compose project, one that is unhealthy and one that failed. */
export const machine = () => [
  listed('blog-web-1', {
    id: idOf(4), image: 'docker.io/library/nginx:1.29.3', health: 'healthy', project: 'blog', started_by: 'alice',
    ports: [{ host_ip: '', host: 8080, container: 80, protocol: 'tcp' }],
  }),
  listed('blog-app-1', { id: idOf(5), image: 'ghcr.io/example/blog:4.2', health: 'unhealthy', project: 'blog' }),
  listed('cache', { id: idOf(6), state: 'paused', ports: [{ host_ip: '127.0.0.1', host: 6380, container: 6379, protocol: 'tcp' }] }),
  listed('importer', { id: idOf(7), state: 'exited', exit_code: 1, finished: '2026-11-14T07:00:00Z' }),
];

/** `GET /api/1/services`: one that runs a container and one that does not. */
export const services = () => ({
  now_ms: 17_520_000,
  services: [
    {
      name: 'photos', description: 'Photos', enabled: true, state: 'running', since_ms: 17_000_000, usage: { memory_bytes: 671_088_640 },
      container: { image: 'docker.io/immich/server:2.3.1', ports: ['2283:2283'] },
    },
    { name: 'nginx', description: 'Web server', enabled: true, state: 'running', since_ms: 1000, container: null },
  ],
});

/** `firewall list --json` with a rule that lets 8080 and 2283 in. */
export const firewall = () => ({
  rules: [
    { action: 'allow', protocol: 'tcp', ports: [8080, 8080], from: null, on: null, program: null },
    { action: 'allow', protocol: 'tcp', ports: [2283, 2283], from: '192.168.1.0/24', on: null, program: null },
  ],
});

/** `inspect` of the entry `entry`. */
export const inspected = (entry, more = {}) => ({
  ...entry,
  command: ['nginx', '-g', 'daemon off;'], entrypoint: [], working_dir: '/', user: '', restart: 'on-failure',
  limits: { cpus: 1, memory: 268_435_456, processes: 512 },
  mounts: [
    { type: 'bind', source: '/shared/www/blog', destination: '/usr/share/nginx/html', read_only: true },
    { type: 'volume', source: 'blog_cache', destination: '/var/cache/nginx', read_only: false },
  ],
  environment: [{ name: 'TZ', value: null, secret: false }, { name: 'API_TOKEN', value: null, secret: true }],
  network_details: entry.networks.map((name) => ({ name, addresses: ['10.89.1.4'], names: ['web', entry.name] })),
  health_check: entry.health ? { command: ['curl -fs http://localhost/'], every: 60 } : null,
  health_log: entry.health ? [{ start: '2026-11-14T10:11:00Z', end: '2026-11-14T10:11:00.012Z', exit_code: 0, output: '' }] : [],
  checkpointed: false,
  can_checkpoint: entry.network_mode !== 'host',
  ...(entry.network_mode === 'host' ? { why: 'it is on the machine\'s network' } : {}),
  ...more,
});

/** `env`'s answer for `inspected`. */
export const env = () => [{ name: 'TZ', value: 'Europe/Prague', secret: false }, { name: 'API_TOKEN', value: null, secret: true }];

/** `checkpoints`' answer. */
export const checkpoints = () => [
  { file: 'web-20261113-221003.tar.gz', path: '/shared/checkpoints/web-20261113-221003.tar.gz', size: 48_000_000, made: '2026-11-13T22:10:03Z' },
];

/** A row of `stats`. */
export const stat = (id, more = {}) => ({
  id: id.slice(0, 12), cpu_percent: 1.8, memory_bytes: 25_165_824, memory_limit: 268_435_456, net_in: 1000, net_out: 2000, block_read: 0, block_write: 0, processes: 3, processes_limit: 512, ...more,
});
