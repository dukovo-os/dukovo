// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Run a container dialog, the Images, Networks, Volumes and Secrets
// pages and a service's Container card read, as containers(1) prints it, and
// a view that answers with it and records what was asked, so that a test can
// press a button and see which calls it made. Not a test itself, and never
// installed.

import { showProblem } from '../lib/problem.js';
import { setUnlockSeconds } from '../unlock.js';
import { dialogsOf, settle, type } from './databases-view.mjs';
import { usePage } from './fake-dom.mjs';
import { heldToSchema } from './schemas.mjs';
import { NOW, time } from './snapshots-fixtures.mjs';

export const NGINX = 'docker.io/library/nginx:1.29.3';
export const ALPINE = 'docker.io/library/alpine:3.22';
const ID = 'a'.repeat(64);

export const images = () => [
  {
    id: `4f1c9be2${'0'.repeat(56)}`, names: [NGINX], size: 71_000_000, created: '2026-11-02T10:00:00Z', containers: 1, flaws: null,
  },
  {
    id: `5d0e8a19${'0'.repeat(56)}`, names: [], size: 244_000_000, created: '2026-11-09T10:00:00Z', containers: 0, flaws: null,
  },
];

export const usage = () => ({
  totals: [
    {
      type: 'Images', total: 2, active: 1, size: 728_000_000, reclaimable: 158_000_000,
    },
    {
      type: 'Containers', total: 3, active: 1, size: 41_000_000, reclaimable: 0,
    },
    {
      type: 'Local Volumes', total: 2, active: 1, size: 1_200_000_000, reclaimable: 0,
    },
  ],
  images: images(),
  volumes: [{ name: 'blog_db', size: 1_100_000_000, containers: 1 }, { name: 'old-test', size: 12_000_000, containers: 0 }],
});

export const trust = () => [
  {
    transport: 'all', scope: 'default', type: 'accept', keys: [],
  },
  {
    transport: 'repository', scope: 'ghcr.io/example', type: 'sigstoreSigned', keys: ['example.pub'],
  },
  {
    transport: 'repository', scope: 'r.io/a', type: 'signed', keys: ['0123ABCD'],
  },
  {
    transport: 'repository', scope: 'r.io/b', type: 'sigstoreSigned', keys: ['N/A'],
  },
  {
    transport: 'docker-daemon', scope: '', type: 'accept', keys: [],
  },
];

export const flaws = () => ({
  image: NGINX,
  release: 'Debian:13',
  packages: 90,
  osv: {
    made: '2026-11-14T00:00:00Z', advisories: 100, unreadable: 0, not_fetched: null,
  },
  flaws: [
    {
      package: 'openssl', version: '3.5.0', installed: ['libssl3'], fixed: '3.5.1', severity: 'high', advisories: [{ id: 'DSA-1' }],
    },
    {
      package: 'zlib', version: '1.3', installed: ['zlib1g'], fixed: null, severity: 'medium', advisories: [{ id: 'DSA-2' }, { id: 'DSA-3' }],
    },
  ],
});

export const networks = () => [
  {
    name: 'podman', driver: 'bridge', interface: 'podman0', subnets: [{ subnet: '10.88.0.0/16', gateway: '10.88.0.1' }], internal: false,
  },
  {
    name: 'blog_default', driver: 'bridge', interface: 'podman1', subnets: [{ subnet: '10.89.1.0/24' }], internal: false,
  },
  {
    name: 'lan', driver: 'macvlan', interface: 'net0', subnets: [], internal: true,
  },
];

export const volumes = () => [
  { name: 'blog_db', driver: 'local', created: '2026-11-01T10:00:00Z' },
  { name: 'old-test', driver: 'local', created: '2026-10-30T10:00:00Z' },
];

export const secrets = () => [
  {
    name: 'db-DB_PASSWORD', id: ID, container: 'db', created: '2026-11-01T10:00:00Z',
  },
  {
    name: 'gone-KEY', id: ID, container: 'gone', created: '2026-11-01T10:00:00Z',
  },
];

export const containers = () => [
  { name: 'web', networks: ['blog_default'] },
  { name: 'db', networks: ['blog_default', 'podman'] },
];

/** `containers inspect web`. */
export const detail = () => ({
  name: 'web',
  image: NGINX,
  image_id: ID,
  state: 'running',
  health: 'healthy',
  command: ['nginx', '-g', 'daemon off;'],
  ports: [{
    host_ip: '', host: 8080, container: 80, protocol: 'tcp',
  }],
  networks: ['blog_default'],
  network_mode: 'bridge',
  restart: 'unless-stopped',
  limits: { cpus: 1.5, memory: 268_435_456, processes: null },
  mounts: [
    {
      type: 'bind', source: '/shared/www', destination: '/usr/share/nginx/html', read_only: true,
    },
    {
      type: 'volume', source: 'blog_db', destination: '/var/lib/db', read_only: false,
    },
    {
      type: 'volume', source: 'b'.repeat(64), destination: '/cache', read_only: false,
    },
  ],
  environment: [{ name: 'TZ', value: null, secret: false }],
});

/** `containers env web`. */
export const environment = () => [
  { name: 'PATH', value: '/usr/bin', secret: false },
  { name: 'TZ', value: 'Europe/Prague', secret: false },
  { name: 'DB_PASSWORD', value: null, secret: true },
];

/** The reads of one owner's base address. */
export const readsOf = (base) => ({
  [base]: containers(),
  [`${base}/images`]: images(),
  [`${base}/usage`]: usage(),
  [`${base}/trust`]: trust(),
  [`${base}/networks`]: networks(),
  [`${base}/volumes`]: volumes(),
  [`${base}/secrets`]: secrets(),
});

export const MINE = '/api/1/containers/mine';
export const MACHINE = '/api/1/containers/machine';

/** `input` typed into as a person does, with the event that reaches its form. */
export function typeIn(input, text) {
  type(input, text);
  input.closest('form')?.fire('input');
}

/**
 * A view on a fresh document for `path` and `query`. `world` gives what a
 * read answers (`reads`, by path: a value, a function or an error), what a
 * post answers (`posts`) and what an action answers (`runs`: a result of the
 * runner, a function of the arguments, or an error). Nothing is opened.
 */
export function makeWorld(context, {
  path = '/containers/images', query = '', session = {}, unlocked = true, world = {}, prefs = {},
} = {}) {
  const page = usePage(context);
  context.mock.method(Date, 'now', () => NOW);
  const saved = {
    MutationObserver: globalThis.MutationObserver, history: globalThis.history, localStorage: globalThis.localStorage, CSS: globalThis.CSS,
  };
  const stored = new Map();
  const replaced = [];
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  globalThis.history = { state: null, replaceState: (_, __, to) => replaced.push(to) };
  globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) };
  globalThis.CSS = { escape: (text) => text };
  setUnlockSeconds(unlocked ? 900 : null);
  const controller = new AbortController();
  context.after(() => {
    controller.abort();
    setUnlockSeconds(null);
    for (const [name, value] of Object.entries(saved)) {
      if (value === undefined) delete globalThis[name];
      else globalThis[name] = value;
    }
  });
  const reads = { ...readsOf(MINE), ...readsOf(MACHINE), ...world.reads };
  const calls = [];
  const posts = [];
  const ran = [];
  const problems = [];
  const notices = [];
  const went = [];
  const panels = [];
  const listeners = [];
  const headRegion = page.document.createElement('div');
  const cx = {
    path, time: { full: () => 'now' }, hasPage: () => false, session: null, slot: null, signal: controller.signal,
  };

  const answer = async (table, at, args) => {
    const value = table[at];
    if (value === undefined) throw new Error(`no answer for ${at}`);
    if (value instanceof Error) throw value;
    return typeof value === 'function' ? value(args) : value;
  };

  const view = {
    main: page.document.createElement('div'),
    slot: page.document.createElement('div'),
    signal: controller.signal,
    session: {
      name: 'alice', admin: true, terminal: true, ...session,
    },
    path,
    rest: '',
    query: new URLSearchParams(query),
    host: 'duke-nas',
    time,
    prefs: { commands: 'hidden', ...prefs },
    head: (options) => {
      view.headed = options;
      headRegion.replaceChildren(...(options.buttons ?? []));
    },
    onPrefs: () => {},
    on: (event, listener) => {
      const entry = [event, listener];
      listeners.push(entry);
      return () => listeners.splice(listeners.indexOf(entry), 1);
    },
    every: () => () => {},
    go: (to) => went.push(to),
    notice: (words, options) => notices.push([words, options]),
    openTask: () => {},
    problem: (error, where = {}) => {
      problems.push([error, where]);
      showProblem(error, where, { ...cx, slot: view.slot });
    },
    api: {
      get: async (at) => {
        calls.push(at);
        return answer(reads, at);
      },
      post: async (at, body) => {
        posts.push([at, body]);
        return answer({
          [`${MINE}/container/web/env`]: environment(), [`${MACHINE}/container/web/env`]: environment(), ...world.posts,
        }, at, body);
      },
      // As the runner does, a refusal is shown where the caller says and given back.
      run: async (action, args, options = {}) => {
        heldToSchema(action, args);
        ran.push([action, args, options]);
        const way = world.runs?.[action];
        const value = typeof way === 'function' ? await way(args, options) : way;
        if (value instanceof Error) {
          view.problem(value, options.where ?? {});
          return { ok: false, error: value };
        }
        return value ?? { ok: true, result: { done: true, changed: true } };
      },
      panel: (action, args) => {
        heldToSchema(action, args);
        panels.push([action, args]);
        return page.document.createElement('div');
      },
      inline: () => page.document.createElement('button'),
    },
  };
  page.document.body.append(headRegion, view.slot, view.main);
  return {
    ...page,
    view,
    calls,
    posts,
    ran,
    problems,
    notices,
    went,
    panels,
    replaced,
    stored,
    head: headRegion,
    ranOf: (action) => ran.filter((call) => call[0] === action).map(([, args]) => args),
    dialog: () => dialogsOf(page.document).at(-1),
    press: async (node) => {
      node.click();
      await settle();
    },
    submit: async () => {
      dialogsOf(page.document).at(-1).querySelector('form').fire('submit');
      await settle();
    },
    emit: async (event, data) => {
      listeners.filter(([name]) => name === event).forEach(([, listener]) => listener(data));
      await settle();
    },
    leave: () => controller.abort(),
  };
}

/** Opens the page module `file` of Containers, such as `images.js`. */
export async function openPage(context, file, more = {}) {
  const world = makeWorld(context, more);
  const { show } = await import(`../pages/containers/${file}`);
  show(world.view);
  await settle();
  return world;
}

export { NOW, settle };
