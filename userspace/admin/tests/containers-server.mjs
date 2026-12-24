// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Overview's fake server with the answers the Containers pages, the
// Container card of a service and the shells in containers read, for looking
// at them in a browser (design 17: dark and light, at 1440 and 390 wide).
// Never installed. The machine is containers-fixtures.mjs's, with more of
// everything, at the time the server starts, so a browser needs no clock of
// its own. The follows send numbers and a line of a log every second. The
// terminals are term-fake-server.mjs's, which this server passes on to.
//
//   node userspace/admin/tests/containers-server.mjs [port]
//
// `state.ct` holds what the routes give; a test changes it and reloads:
// `mine` and `machine` are the containers, `podman.mine` and `podman.machine`
// an error ID (CTR-101, CTR-102) for an owner whose reads are refused,
// `refuseSpec` refuses the next spec, and `posts` records the changes.

import { connect } from 'node:net';
import { join } from 'node:path';

import {
  checkpoints, env, firewall, idOf, inspected, listed, services, stat,
} from './containers-fixtures.mjs';
import { flaws, trust } from './containers-more-fixtures.mjs';
import { overviewState, startOverview } from './overview-server.mjs';
import { startFake } from './term-fake-server.mjs';
import { listedActions } from './registry.mjs';

const ADMIN = new URL('../', import.meta.url).pathname;
const OWNERS = { mine: 'containers', machine: 'containers-machine' };

const iso = (ms) => new Date(ms).toISOString().replace(/\.\d+Z$/, 'Z');

const NGINX = 'docker.io/library/nginx:1.29.3';
const imageId = (start) => start.padEnd(64, '0');
const IMAGES = {
  nginx: imageId('4f1c9be2'), postgres: imageId('a9e01d77'), blog: imageId('c31a07f0'), alpine: imageId('e7b3442c'), old: imageId('5d0e8a19'), toolbox: imageId('77ab10fe'), valkey: imageId('9b21c4d0'), importer: imageId('1c4e55aa'),
};

/** The machine's containers and the person's own at `now` (ms). */
function containers(now) {
  const today = (minutes) => iso(now - minutes * 60_000);
  const port = (host, container, ip = '') => ({ host_ip: ip, host, container, protocol: 'tcp' });
  const blog = { project: 'blog', networks: ['blog_default'], started: today(95) };
  return {
    mine: [
      listed('ubuntu', { id: idOf(1), devbox: true, network_mode: 'host', networks: [], image: 'quay.io/toolbx/ubuntu-toolbox:24.04', image_id: IMAGES.toolbox, started: today(210) }),
      listed('scratch', { id: idOf(2), state: 'exited', finished: today(26 * 60), image: 'docker.io/library/alpine:3.22', image_id: IMAGES.alpine }),
    ],
    machine: [
      listed('blog-web-1', { ...blog, id: idOf(4), image: NGINX, image_id: IMAGES.nginx, health: 'healthy', started_by: 'alice', ports: [port(8080, 80)], labels: { 'com.docker.compose.service': 'web' } }),
      listed('blog-app-1', { ...blog, id: idOf(5), image: 'ghcr.io/example/blog:4.2', image_id: IMAGES.blog, health: 'unhealthy' }),
      listed('blog-db-1', { ...blog, id: idOf(8), image: 'docker.io/library/postgres:18.1', image_id: IMAGES.postgres }),
      listed('valkey-test', { id: idOf(6), state: 'paused', image: 'docker.io/valkey/valkey:8.1', image_id: IMAGES.valkey, ports: [port(6380, 6379, '127.0.0.1')], started: today(470) }),
      listed('importer', { id: idOf(7), state: 'exited', exit_code: 1, finished: today(85), image: 'ghcr.io/example/importer:1.0', image_id: IMAGES.importer }),
    ],
  };
}

const serviceList = (now) => {
  const container = (name, image, port, since, memory) => ({
    name, description: name === 'photos' ? 'Photos' : 'Uptime checks', enabled: true, state: 'running', since_ms: since, usage: { memory_bytes: memory }, container: { image, ports: [port] },
  });
  return {
    show_version: 1,
    now_ms: now,
    services: [
      container('photos', 'docker.io/immich/server:2.3.1', '2283:2283', now - 95 * 60_000, 671_088_640),
      container('uptime', 'docker.io/louislam/uptime-kuma:2.0', '3001:3001', now - 95 * 60_000, 74_448_896),
      ...services().services.filter((one) => one.container === null).map((one) => ({ ...one, since_ms: now - 7_200_000 })),
    ],
  };
};

/** What `inspect` answers for `entry`, with the mounts and limits the mockups show. */
function detailOf(entry, now) {
  const web = entry.name === 'blog-web-1';
  const checks = entry.health ? [3, 2, 1].map((minutes) => {
    const start = now - minutes * 60_000;
    const failed = entry.health === 'unhealthy';
    return {
      start: new Date(start).toISOString(), end: new Date(start + (failed ? 5000 : 12)).toISOString(), exit_code: failed ? 7 : 0, output: failed ? 'curl: (7) Failed to connect to localhost port 8000: Connection refused' : '',
    };
  }) : [];
  return inspected(entry, {
    health_log: checks,
    restart: entry.project ? 'on-failure' : 'no',
    limits: web ? { cpus: 1, memory: 268_435_456, processes: 512 } : entry.name === 'blog-app-1' ? { cpus: 2, memory: 536_870_912, processes: null } : { cpus: null, memory: null, processes: null },
    environment: web ? [{ name: 'NGINX_PORT', value: null, secret: false }, { name: 'TZ', value: null, secret: false }, { name: 'UPSTREAM_TOKEN', value: null, secret: true }] : [{ name: 'TZ', value: null, secret: false }],
    command: web ? ['nginx', '-g', 'daemon off;'] : ['/usr/local/bin/start'],
    mounts: web ? [
      { type: 'bind', source: '/shared/www/blog', destination: '/usr/share/nginx/html', read_only: true },
      { type: 'volume', source: 'blog_cache', destination: '/var/cache/nginx', read_only: false },
    ] : [],
    network_details: entry.networks.map((name) => ({ name, addresses: ['10.89.1.4'], names: web ? ['web', 'blog-web-1'] : [entry.name] })),
    health_check: entry.health ? { command: ['curl -fs http://localhost/'], every: 60 } : null,
    checkpointed: entry.name === 'scratch' || entry.name === 'importer',
  });
}

const LOG = [
  ['out', '10.89.0.1 - - "GET / HTTP/1.1" 200 4127 "-" "curl/8.17"'],
  ['out', '192.168.1.20 - - "GET /posts/winter HTTP/1.1" 200 9312'],
  ['err', '2026/12/13 17:41:05 [warn] 29#29: *14 an upstream response is buffered to a temporary file /var/cache/nginx/proxy_temp/1/00/0000000001 while reading upstream, client: 192.168.1.20, server: blog.example.org'],
  ['out', '192.168.1.20 - - "GET /feed.xml HTTP/1.1" 304 0'],
  ['out', '192.168.1.31 - - "GET /about HTTP/1.1" 200 3301'],
];

const images = (now) => {
  const day = (days) => iso(now - days * 86_400_000);
  const image = (id, names, size, days, used) => ({ id, names, size, created: day(days), containers: used, flaws: null });
  return [
    image(IMAGES.nginx, [NGINX], 71_000_000, 20, 1),
    image(IMAGES.postgres, ['docker.io/library/postgres:18.1'], 161_000_000, 24, 1),
    image(IMAGES.blog, ['ghcr.io/example/blog:4.2'], 244_000_000, 11, 1),
    image(IMAGES.alpine, ['docker.io/library/alpine:3.22'], 8_600_000, 38, 1),
    image(IMAGES.old, [], 244_000_000, 13, 0),
  ];
};

const networks = () => [
  { name: 'podman', driver: 'bridge', interface: 'podman0', subnets: [{ subnet: '10.88.0.0/16', gateway: '10.88.0.1' }], internal: false },
  { name: 'blog_default', driver: 'bridge', interface: 'podman1', subnets: [{ subnet: '10.89.1.0/24' }], internal: false },
  { name: 'lan', driver: 'macvlan', interface: 'net0', subnets: [], internal: false },
];

const volumes = (now) => ['blog_db', 'blog_cache', 'old-test'].map((name, at) => ({ name, driver: 'local', created: iso(now - (24 + at * 15) * 86_400_000) }));

const usage = (now) => ({
  totals: [
    { type: 'Images', total: 5, active: 4, size: 728_000_000, reclaimable: 158_000_000 },
    { type: 'Containers', total: 5, active: 4, size: 41_000_000, reclaimable: 0 },
    { type: 'Local Volumes', total: 3, active: 2, size: 1_200_000_000, reclaimable: 12_000_000 },
  ],
  images: images(now),
  volumes: [{ name: 'blog_db', size: 1_100_000_000, containers: 1 }, { name: 'blog_cache', size: 88_000_000, containers: 1 }, { name: 'old-test', size: 12_000_000, containers: 0 }],
});

const secrets = (now) => [
  { name: 'blog-app-1-DB_PASSWORD', id: imageId('ab'), container: 'blog-app-1', created: iso(now - 24 * 86_400_000) },
  { name: 'old-job-API_KEY', id: imageId('cd'), container: 'old-job', created: iso(now - 50 * 86_400_000) },
];

const PERMISSIONS = ['listens on port 8080', 'reads and changes /shared/www/blog', 'connects out'];

/** The containers' actions as `GET /api/1/actions` lists them (contract.md); lab/actions.toml takes them with the server's registry. */
function containerActions() {
  const one = '/container/{name}';
  const verbs = [
    ['start', `${one}/start`], ['stop', `${one}/stop`], ['restart', `${one}/restart`], ['pause', `${one}/pause`], ['resume', `${one}/resume`], ['remove', `${one}/remove`], ['health', `${one}/health`], ['rename', `${one}/rename`], ['connect', `${one}/connect`], ['disconnect', `${one}/disconnect`], ['checkpoint', `${one}/checkpoint`], ['restore', `${one}/restore`], ['restore-file', '/checkpoints/restore'], ['project-start', '/project/{project}/start'], ['project-stop', '/project/{project}/stop'], ['project-restart', '/project/{project}/restart'], ['run', '/run'], ['pull', '/images/pull'], ['image-check', '/image/{id}/check'], ['image-remove', '/image/{id}/remove'], ['image-prune', '/images/prune'], ['network-create', '/networks/create'], ['network-remove', '/network/{network}/remove'], ['volume-create', '/volumes/create'], ['volume-remove', '/volume/{volume}/remove'], ['volume-prune', '/volumes/prune'], ['secret-remove', '/secret/{secret}/remove'], ['env', `${one}/env`],
  ];
  return Object.entries(OWNERS).flatMap(([key, prefix]) => verbs.map(([verb, path]) => ({
    id: `${prefix}.${verb}`, title: `${verb} (containers)`, area: prefix, changes: verb !== 'env', method: 'POST', path: `/api/1/containers/${key}${path}`, runs: key === 'mine' ? 'in-session' : 'as-administrator', long: false,
  })));
}

/** The services' actions of this change, until lab/actions.toml has them. */
const SERVICE_ACTIONS = [
  ['service.add-container', '/api/1/services/add-container', false], ['service.remove', '/api/1/services/{name}/remove', false], ['service.container-check', '/api/1/services/{name}/container/check', true],
];

/** The changes that are tasks (contract.md, T). */
const TASKS = new Set(['stop', 'restart', 'remove', 'health', 'checkpoint', 'restore', 'restore-file', 'project-start', 'project-stop', 'project-restart', 'run', 'pull', 'image-check', 'image-prune', 'volume-prune', 'service-check']);

export function containersState() {
  const state = overviewState();
  const now = Date.now();
  const have = new Set(state.actions.map((action) => action.id));
  state.actions.push(...containerActions(), ...listedActions().filter((action) => action.id.startsWith('service.') && !have.has(action.id)));
  state.actions.push(...SERVICE_ACTIONS.filter(([id]) => !have.has(id)).map(([id, path, long]) => ({
    id, title: id, area: 'services', changes: true, method: 'POST', path, runs: 'as-administrator', long,
  })));
  const reads = [['logs.read', '/api/1/logs'], ['logs.read-all', '/api/1/logs/all']].filter(([id]) => !have.has(id));
  state.actions.push(...reads.map(([id, path]) => ({
    id, title: 'Read the log', area: 'logs', changes: false, method: 'GET', path, runs: id === 'logs.read' ? 'as-the-person' : 'as-administrator', long: false,
  })));
  // The terminal's socket takes no token shorter than admind's.
  state.session.csrf = 'csrf-token-0123456789abcdef';
  state.session.unlock_seconds = 840;
  state.tasks = [];
  state.ct = {
    ...containers(now), services: serviceList(now), podman: { mine: null, machine: null }, refuseSpec: false, posts: [], taskMs: 900,
  };
  return state;
}

/** Starts the server; gives what `startOverview` gives, with `terminals`, the fake that holds them. */
export async function startContainers({ port = 0, state = containersState() } = {}) {
  const terminals = await startFake({ root: join(ADMIN), token: state.session.csrf });
  const started = await startOverview({ port, state });
  const { server, send } = started;
  const original = server.listeners('request');
  server.removeAllListeners('request');
  const follows = new Set();

  const json = (response, status, body) => {
    response.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    response.end(JSON.stringify(body));
    return true;
  };
  const error = (response, status, id, title, detail = '', more = {}) => json(response, status, { error: { id, title, detail, ...more } });

  const PODMAN = {
    'CTR-101': ['Podman is not installed for everyone', 'io.podman.podman is not installed for everyone.'],
    'CTR-102': ['This account may not run Podman', 'alice has not granted io.podman.podman runs-with-your-access.'],
  };

  /** Passes a request of the Terminal page on to the fake of the terminals. */
  async function passOn(request, response, body) {
    const headers = { ...request.headers };
    delete headers['content-length'];
    const answer = await fetch(`${terminals.origin}${request.url}`, { method: request.method, headers: { 'content-type': 'application/json', 'x-dukovo-csrf': String(headers['x-dukovo-csrf'] ?? '') }, body: body || undefined });
    response.writeHead(answer.status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    response.end(Buffer.from(await answer.arrayBuffer()));
    return true;
  }

  server.on('upgrade', (request, socket, head) => {
    const to = connect(terminals.port, '127.0.0.1', () => {
      const lines = [`${request.method} ${request.url} HTTP/1.1`];
      for (let at = 0; at < request.rawHeaders.length; at += 2) lines.push(`${request.rawHeaders[at]}: ${request.rawHeaders[at + 1]}`);
      to.write(`${lines.join('\r\n')}\r\n\r\n`);
      to.write(head);
      socket.pipe(to).pipe(socket);
    });
    to.on('error', () => socket.destroy());
    socket.on('error', () => to.destroy());
  });

  function task(action, args, run) {
    const id = Math.max(0, ...state.tasks.map((one) => one.id)) + 1;
    const found = {
      id, action, title: action, args, who: state.session.name, how: 'console', started: Math.floor(Date.now() / 1000), state: 'running', step: 0, steps: 0, words: '', percent: null, ended: null, status: null, note: null, changed: null,
    };
    state.tasks.unshift(found);
    send('task', { id, action, state: 'running' });
    setTimeout(() => {
      run();
      Object.assign(found, { state: 'done', status: 0, changed: true, ended: Math.floor(Date.now() / 1000) });
      send('task', { id, action, state: 'done' });
    }, state.ct.taskMs);
  }

  const find = (owner, name) => state.ct[owner].find((one) => one.name === name);

  /** Changes what is listed, as far as a page would notice. */
  function change(owner, verb, args) {
    const one = find(owner, args.name);
    if (verb === 'remove') state.ct[owner] = state.ct[owner].filter((other) => other !== one);
    if (one && (verb === 'stop')) Object.assign(one, { state: 'exited', exit_code: 143, stopped_by_person: true, finished: iso(Date.now()) });
    if (one && (verb === 'start' || verb === 'restart' || verb === 'resume')) Object.assign(one, { state: 'running', started: iso(Date.now()), exit_code: 0, stopped_by_person: false });
    if (one && verb === 'pause') one.state = 'paused';
  }

  function follow(request, response, url) {
    const owner = url.searchParams.get('owner');
    const name = url.searchParams.get('name');
    response.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' });
    const event = (type, data) => response.write(`event: ${type}\ndata: ${JSON.stringify(data)}\n\n`);
    event('command', { shown: `containers follow ${name ?? ''}`.trim() });
    let tick = 0;
    let net = 1_000_000;
    let disk = 0;
    const line = (at, back = 0) => {
      const [stream, text] = LOG[at % LOG.length];
      event('line', { kind: 'line', at: iso(Date.now() - back * 3000), stream, text });
    };
    const stats = () => {
      const up = state.ct[owner].filter((one) => ['running', 'paused'].includes(one.state) && (name === null || one.name === name));
      const figures = {
        'blog-web-1': [1.8, 25_165_824, 268_435_456], 'blog-app-1': [6.4, 222_298_112, 536_870_912], 'blog-db-1': [0.7, 100_663_296], 'valkey-test': [0, 9_437_184], ubuntu: [0.1, 39_845_888],
      };
      tick += 1;
      net += 38_000 + 20_000 * Math.sin(tick / 2);
      disk += 4096 * (tick % 3);
      event('stats', {
        kind: 'stats',
        at: new Date().toISOString(),
        rows: up.map((one) => {
          const [cpu, memory, limit = 16_000_000_000] = figures[one.name] ?? [0.3, 12_000_000];
          return stat(one.id, {
            cpu_percent: Math.max(0, cpu + (cpu / 4) * Math.sin(tick / 3)), memory_bytes: memory + (tick % 4) * 65_536, memory_limit: limit, net_in: net, net_out: net * 8, block_read: disk, block_write: disk * 3,
          });
        }),
      });
    };
    const logs = url.searchParams.get('logs') === 'true';
    if (logs) for (let at = 0; at < 200; at += 1) line(at, 200 - at);
    if (name !== null && !['running', 'paused'].includes(find(owner, name)?.state)) {
      event('ended', { why: 'container-stopped' });
      response.end();
      return true;
    }
    stats();
    const timer = setInterval(() => {
      stats();
      if (logs && find(owner, name)?.state === 'running') line(tick);
    }, 1000);
    follows.add(response);
    request.on('close', () => { clearInterval(timer); follows.delete(response); });
    return true;
  }

  /** The reads of an owner's, after its base address. */
  function read(response, owner, rest, url) {
    const now = Date.now();
    if (state.ct.podman[owner]) return error(response, 422, state.ct.podman[owner], ...PODMAN[state.ct.podman[owner]]);
    const empty = state.ct.empty === true;
    const lists = {
      '': () => state.ct[owner],
      '/images': () => (empty ? [] : images(now)),
      '/networks': () => networks(),
      '/volumes': () => (empty ? [] : volumes(now)),
      '/secrets': () => (empty ? [] : secrets(now)),
      '/checkpoints': () => checkpoints(),
      '/trust': () => trust(),
      '/usage': () => usage(now),
      '/search': () => [{ name: 'docker.io/library/nginx', description: 'Official build of Nginx.', official: true }, { name: 'docker.io/nginxinc/nginx-unprivileged', description: 'Unprivileged NGINX Dockerfiles', official: false }],
      '/stats': () => [],
    };
    if (Object.hasOwn(lists, rest)) return json(response, 200, lists[rest]());
    const one = /^\/container\/([^/]+)(\/processes)?$/.exec(rest);
    if (one) {
      const found = find(owner, decodeURIComponent(one[1]));
      if (!found) return error(response, 422, 'CTR-103', 'There is no such container', `no container is named ${url.pathname.split('/').at(-1)}`);
      if (one[2]) {
        const row = (pid, user, cpu, memory, command) => ({ pid, user, cpu, memory, command });
        return json(response, 200, [row(1, 'root', 0, 6_291_456, 'nginx: master process nginx -g daemon off;'), row(29, 'nginx', 1.7, 9_437_184, 'nginx: worker process'), row(30, 'nginx', 0.1, 9_437_184, 'nginx: worker process')]);
      }
      return json(response, 200, detailOf(found, now));
    }
    if (/^\/image\/[0-9a-f]+\/flaws$/.test(rest)) return json(response, 200, flaws());
    return error(response, 404, 'ADM-116', 'No such route');
  }

  function answer(response, action, args, extra = {}) {
    return json(response, 200, { done: true, changed: true, output: [], answer: { changed: true, ...extra } });
  }

  function post(response, url, args) {
    const { pathname } = url;
    state.ct.posts.push([pathname, args]);
    const locked = () => error(response, 403, 'ADM-106', 'The console is locked', 'Unlock it to make changes.');
    const badSpec = () => error(response, 400, 'ADM-125', 'That value is not allowed', 'the spec\'s ports publish 8080/tcp twice', { field: 'spec' });
    if (pathname === '/api/1/services/plan-container' || pathname === '/api/1/services/add-container') {
      if (!state.session.unlock_seconds) return locked();
      if (state.ct.refuseSpec) return badSpec();
      const file = 'name = "x"\n';
      if (pathname.endsWith('plan-container')) return json(response, 200, { changed: false, file, permissions: PERMISSIONS });
      return answer(response, 'service.add-container', args, { name: args.name, file, permissions: PERMISSIONS });
    }
    if (/^\/api\/1\/services\/[^/]+\/(start|enable|remove)$/.test(pathname)) return answer(response, 'service', args);
    const owned = /^\/api\/1\/containers\/(mine|machine)(\/.*)$/.exec(pathname);
    if (!owned) return false;
    const [, owner, rest] = owned;
    if (owner === 'machine' && !state.session.unlock_seconds) return locked();
    const env$ = /^\/container\/[^/]+\/env$/.test(rest);
    if (env$) return json(response, 200, [{ name: 'NGINX_PORT', value: '80', secret: false }, ...env()]);
    const action = containerActions().find((one) => one.id.startsWith(`${OWNERS[owner]}.`) && new RegExp(`^${one.path.replace(/\{\w+\}/g, '[^/]+')}$`).test(pathname));
    if (!action) return error(response, 404, 'ADM-116', 'No such route');
    const verb = action.id.split('.')[1];
    const segment = decodeURIComponent(rest.split('/')[2] ?? '');
    const all = { ...args, ...(rest.startsWith('/container/') ? { name: segment } : {}) };
    if ((verb === 'run' || verb === 'network-create') && state.ct.refuseSpec) return badSpec();
    if (TASKS.has(verb)) {
      task(action.id, all, () => {
        change(owner, verb, all);
        if (verb === 'run') {
          const spec = JSON.parse(args.spec);
          state.ct[owner].push(listed(spec.name ?? 'quiet-lake', { image: spec.image, started: iso(Date.now()) }));
        }
      });
      return json(response, 202, { task: state.tasks[0].id, events: '/api/1/events' });
    }
    change(owner, verb, all);
    send('change', {});
    return answer(response, action.id, all);
  }

  async function mine(request, response) {
    const url = new URL(request.url, 'http://localhost');
    const { pathname } = url;
    if (!pathname.startsWith('/api/1/') || !state.signedIn || state.offline) return false;
    const get = request.method === 'GET';
    let body = '';
    if (!get) for await (const chunk of request) body += chunk;
    const replay = () => { request[Symbol.asyncIterator] = async function* again() { yield body; }; return false; };
    if (pathname.startsWith('/api/1/terminals')) return passOn(request, response, body);
    const args = body ? JSON.parse(body) : {};
    if (pathname === '/api/1/show') {
      const found = /^(containers(?:-machine)?)\.(.+)$/.exec(args.action ?? '');
      const service = /^service\.(.+)$/.exec(args.action ?? '');
      if (!found && !service) return replay();
      const word = found ? found[2].replace('-', ' ') : service[1];
      const shown = found
        ? `${found[1] === 'containers-machine' ? 'elevate ' : ''}containers ${word} ${args.args?.name ?? args.args?.network ?? args.args?.volume ?? args.args?.image ?? ''}${args.args?.spec ? `--spec '${args.args.spec}'` : ''}`.trim()
        : `elevate service ${word === 'add-container' ? `add ${args.args?.name} --container --spec '${args.args?.spec}'` : `${args.args?.name} ${word}`}`;
      return json(response, 200, { command: shown, api: 'curl -X POST https://duke-nas:9090/api/1/containers/…', ansible: `- name: ${args.action}\n  ansible.builtin.command: ${shown}`, files: [] });
    }
    if (get && pathname === '/api/1/services') return json(response, 200, state.ct.empty ? { ...state.ct.services, services: [] } : state.ct.services);
    if (get && pathname === '/api/1/firewall') return json(response, 200, firewall());
    if (get && (pathname === '/api/1/logs' || pathname === '/api/1/logs/all')) return json(response, 200, []);
    if (get && pathname === '/api/1/containers/follow') return follow(request, response, url);
    const one = /^\/api\/1\/services\/([^/]+)(\/.*)?$/.exec(pathname);
    if (get && one) {
      const service = state.ct.services.services.find((other) => other.name === one[1]);
      if (!service) return error(response, 404, 'ADM-116', 'No such service');
      const rest = one[2] ?? '';
      if (rest === '') return json(response, 200, { show_version: 1, now_ms: state.ct.services.now_ms, service: { ...service, restarts: 0 }, processes: [], listening: [] });
      if (rest === '/container') {
        return json(response, 200, inspected(listed(`service-${service.name}`, { image: service.container.image, image_id: IMAGES.blog }), {
          mounts: [{ type: 'bind', source: `/shared/${service.name}`, destination: '/usr/src/app/upload', read_only: false }, { type: 'volume', source: `${service.name}_config`, destination: '/config', read_only: false }],
        }));
      }
      if (rest.startsWith('/container/flaws/')) return json(response, 200, flaws());
      return error(response, 422, 'ADM-123', 'The command did not work', 'no points yet');
    }
    const check = /^\/api\/1\/services\/([^/]+)\/container\/check$/.exec(pathname);
    if (!get && check) {
      task('service.container-check', { name: check[1] }, () => {});
      return json(response, 202, { task: state.tasks[0].id });
    }
    const owned = /^\/api\/1\/containers\/(mine|machine)(\/.*)?$/.exec(pathname);
    if (owned && get) {
      if (owned[1] === 'machine' && !state.session.admin) return error(response, 403, 'ADM-122', 'Only administrators can do that');
      if (owned[1] === 'machine' && !state.session.unlock_seconds) return error(response, 403, 'ADM-106', 'The console is locked', 'Unlock it to see them.');
      return read(response, owned[1], owned[2] ?? '', url);
    }
    if (!get && post(response, url, args)) return true;
    return replay();
  }

  server.on('request', (request, response) => {
    mine(request, response).then((answered) => {
      if (!answered) for (const listener of original) listener.call(server, request, response);
    }, (failure) => {
      console.error(failure);
      response.writeHead(500);
      response.end();
    });
  });
  const close = () => {
    for (const response of follows) response.end();
    terminals.close();
    started.close();
    server.closeAllConnections();
  };
  return { ...started, terminals, close };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const { port } = await startContainers({ port: Number(process.argv[2] ?? 8099) });
  console.log(`The console's pages are at http://127.0.0.1:${port}/containers`);
}
