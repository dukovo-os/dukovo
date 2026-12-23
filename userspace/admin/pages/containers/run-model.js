// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Run a container dialog makes of its form, as plain values: the
// spec and the secrets of `containers run` and `service add --container`
// (containers(1), RUNNING A CONTAINER), the form that runs another container
// like one `inspect` shows, and which field a refusal is about. Nothing here
// checks a value: what cannot work is sent as typed, and the server says why.

const MEBIBYTE = 1 << 20;

/** A form with nothing filled in, for the containers of `owner`, `mine` or `machine`. */
export const emptyForm = (owner = 'mine') => ({
  owner, image: '', name: '', command: '', ports: [], folders: [], environment: [], network: 'default', restart: 'no',
  cpus: '', memory: '', processes: '', health: '', every: '30', service: false, outbound: true,
});

/** The words of the command line `text`, as a shell parts them: at spaces, with quotes and backslashes. */
export function splitWords(text) {
  const words = [];
  let word = null;
  let quote = '';
  for (let at = 0; at < text.length; at++) {
    const mark = text[at];
    if (quote !== '') {
      if (mark === quote) quote = '';
      else if (mark === '\\' && quote === '"' && '"\\'.includes(text[at + 1])) word += text[++at];
      else word += mark;
    } else if (/\s/.test(mark)) {
      if (word !== null) words.push(word);
      word = null;
    } else if (mark === '"' || mark === '\'') {
      quote = mark;
      word ??= '';
    } else if (mark === '\\' && at + 1 < text.length) {
      word = (word ?? '') + text[++at];
    } else {
      word = (word ?? '') + mark;
    }
  }
  if (word !== null) words.push(word);
  return words;
}

/** `words` as one command line that `splitWords` parts into them again. */
export const joinWords = (words) => words
  .map((word) => (/^[^\s"'\\]+$/.test(word) ? word : `"${word.replace(/["\\]/g, '\\$&')}"`))
  .join(' ');

// What is no number goes as it was typed, and the server refuses it by name.
const numberOr = (text) => (/^\s*\d+(\.\d+)?\s*$/.test(text) ? Number(text) : text.trim());

const filled = (text) => text.trim() !== '';

const portsOf = (rows) => rows
  .filter((row) => filled(row.host) || filled(row.container))
  .map((row) => ({ host: numberOr(row.host), container: numberOr(row.container), protocol: row.protocol }));

// A source that is a full path is a folder of the machine's; anything else names a volume.
const foldersOf = (rows) => rows
  .filter((row) => filled(row.source) || filled(row.target))
  .map((row) => ({
    [row.source.trim().startsWith('/') ? 'source' : 'volume']: row.source.trim(),
    target: row.target.trim(),
    read_only: row.readOnly,
  }));

const namedRows = (form) => form.environment.filter((row) => filled(row.name) || row.value !== '' || row.secret);

/**
 * The spec `form` asks for. A service takes no name, restart policy, health
 * check, secrets, processor limit or the machine's network, so none of them
 * is in its spec.
 */
export function specOf(form) {
  const spec = { image: form.image.trim() };
  const command = splitWords(form.command);
  const ports = portsOf(form.ports);
  const folders = foldersOf(form.folders);
  const rows = namedRows(form);
  const environment = rows.filter((row) => !row.secret).map((row) => ({ name: row.name.trim(), value: row.value }));
  const secrets = rows.filter((row) => row.secret).map((row) => row.name.trim());
  if (!form.service && filled(form.name)) spec.name = form.name.trim();
  if (command.length > 0) spec.command = command;
  if (ports.length > 0) spec.ports = ports;
  if (folders.length > 0) spec.folders = folders;
  if (environment.length > 0) spec.environment = environment;
  if (!form.service && secrets.length > 0) spec.secret_names = secrets;
  if (form.network !== 'default' && !(form.service && form.network === 'host')) spec.network = form.network;
  if (!form.service && form.restart !== 'no') spec.restart = form.restart;
  if (!form.service && filled(form.cpus)) spec.cpus = numberOr(form.cpus);
  if (filled(form.memory)) {
    const mebibytes = numberOr(form.memory);
    spec.memory = typeof mebibytes === 'number' ? Math.round(mebibytes * MEBIBYTE) : mebibytes;
  }
  if (filled(form.processes)) spec.processes = numberOr(form.processes);
  if (!form.service && filled(form.health)) spec.health = { command: splitWords(form.health), every: numberOr(form.every) };
  return spec;
}

/** The text of `secrets`, `{"NAME": "VALUE"}` for the spec's secret names, or null when it has none. */
export function secretsOf(form) {
  if (form.service) return null;
  const rows = namedRows(form).filter((row) => row.secret);
  return rows.length === 0 ? null : JSON.stringify(Object.fromEntries(rows.map((row) => [row.name.trim(), row.value])));
}

/**
 * The first name of `asked`, the secrets a form copied from another container,
 * whose row of `form` is still a secret with no value, or null.
 */
export function secretToGive(form, asked) {
  if (form.service) return null;
  return namedRows(form).find((row) => row.secret && row.value === '' && asked.includes(row.name.trim()))?.name.trim() ?? null;
}

/** The name a container of `image` is offered: the last part of the image's path, without its tag. */
export function suggestedName(image) {
  const last = image.trim().split('@')[0].split('/').at(-1).split(':')[0];
  return last.replace(/[^A-Za-z0-9_.-]/g, '-').replace(/^[^A-Za-z0-9_]+/, '').slice(0, 23);
}

/**
 * What the full image reference `text` is missing, in words, or '' when it
 * lacks nothing or is an image here (`local`, their names and IDs).
 */
export function imageHint(text, local = []) {
  const image = text.trim();
  if (image === '' || local.includes(image) || /^[0-9a-f]{12,64}$/.test(image)) return '';
  const [first, ...rest] = image.split('/');
  const registry = rest.length > 0 && (/[.:]/.test(first) || first === 'localhost');
  const tagged = image.includes('@') || image.split('/').at(-1).includes(':');
  const missing = [
    !registry && 'its registry at the front, such as docker.io/library/',
    !tagged && 'a tag at the end, such as :latest',
  ].filter(Boolean);
  return missing.length === 0 ? '' : `A full name has ${missing.join(' and ')}.`;
}

// The addresses that publish a port on every address, which the form always does.
const EVERY_ADDRESS = ['', '0.0.0.0', '::'];

/** What `detail`, an `inspect` answer, has that the form cannot give, in words, one for each. */
export function notCopied(detail) {
  const networks = (detail.networks ?? []).filter((name) => name !== 'podman').slice(1);
  return [
    ...(detail.ports ?? []).filter((port) => !EVERY_ADDRESS.includes(port.host_ip ?? ''))
      .map((port) => `the address ${port.host_ip} of port ${port.host}, which the new one publishes on every address`),
    detail.health && 'the health check: give it again',
    detail.user && !['root', '0'].includes(detail.user) && `the user ${detail.user}`,
    detail.entrypoint?.length > 0 && `the entrypoint ${joinWords(detail.entrypoint)}`,
    detail.working_dir && detail.working_dir !== '/' && `the working folder ${detail.working_dir}`,
    ...(detail.mounts ?? []).filter((mount) => mount.type === 'tmpfs').map((mount) => `the folder in memory ${mount.destination}`),
    ...networks.map((name) => `the network ${name}: connect it after`),
  ].filter(Boolean);
}

// Podman names a volume it made for an image's own folder with 64 hex digits.
const ANONYMOUS = /^[0-9a-f]{64}$/;

// What the runtime sets in every container: a new one gets its own.
const SET_BY_PODMAN = ['PATH', 'HOSTNAME', 'HOME', 'TERM', 'container'];

function networkOf({ network_mode: mode, networks = [] }) {
  if (mode === 'host' || mode === 'none') return mode;
  return networks.find((name) => name !== 'podman') ?? 'default';
}

const textOf = (number) => (number === null || number === undefined ? '' : String(Math.round(number * 100) / 100));

/**
 * The form that runs another container like `detail`, what `inspect` answered,
 * with the values `env` answered. A secret comes over by its name, with an
 * empty value to give again. `notCopied` names what does not come over.
 */
export function formLike(owner, detail, env = []) {
  const variables = env.length > 0 ? env : detail.environment ?? [];
  return {
    ...emptyForm(owner),
    image: detail.image ?? '',
    name: suggestedName(`${detail.name}-2`),
    command: joinWords(detail.command ?? []),
    ports: (detail.ports ?? []).map((port) => ({ host: String(port.host), container: String(port.container), protocol: port.protocol })),
    folders: (detail.mounts ?? [])
      .filter((mount) => ['bind', 'volume'].includes(mount.type) && !ANONYMOUS.test(mount.source))
      .map((mount) => ({ source: mount.source, target: mount.destination, readOnly: mount.read_only === true })),
    environment: variables
      .filter((variable) => variable.secret || !SET_BY_PODMAN.includes(variable.name))
      .map((variable) => ({ name: variable.name, value: variable.secret ? '' : variable.value ?? '', secret: variable.secret === true })),
    network: networkOf(detail),
    restart: detail.restart === 'unless-stopped' ? 'always' : detail.restart || 'no',
    cpus: textOf(detail.limits?.cpus),
    memory: textOf(detail.limits?.memory == null ? null : detail.limits.memory / MEBIBYTE),
    processes: textOf(detail.limits?.processes),
  };
}

// The words of a refusal that say which field it is about, the narrower
// first, as containers/spec.rs, containers/rules.rs and service/container.rs
// write them. A value that is not of its field's type is told by the type.
const ABOUT = [
  ['folders', /spec's folders?\b|may not be given to a container|\bvolume name\b/],
  ['ports', /spec's ports\b|\bport \d+ on the machine|expected u16\b/],
  ['environment', /spec's (environment|secret)/],
  ['cpus', /spec's cpus\b|expected f64\b/],
  ['memory', /spec's memory\b|expected u64\b/],
  ['processes', /spec's processes\b/],
  ['health', /spec's health\b/],
  ['network', /spec's network\b|\bnetwork name\b/],
  ['command', /spec's command\b/],
  ['restart', /spec's restart\b/],
  ['image', /spec's image\b|\bshort name\b|\bimage name\b|\(CTR-104\)|has a (tag|digest) that is not/],
  ['name', /spec's name\b|\bcontainer name\b|\bservice name\b/],
];

// The IDs that are about one field whatever their words: the image's name, a port and a folder.
const FIELD_OF_ID = Object.freeze({ 'CTR-104': 'image', 'CTR-107': 'ports', 'CTR-110': 'folders' });

/**
 * The field of the form that the refusal `error` is about, or null when
 * neither its argument, its words nor its ID tell. A refusal at once is
 * ADM-125; a task's is the command's last line, with its CTR ID if it has one.
 */
export function fieldOf(error) {
  if (!error) return null;
  const id = error.id ?? null;
  if (id !== null && id !== 'ADM-125' && !Object.hasOwn(FIELD_OF_ID, id)) return null;
  if (error.field === 'name') return 'name';
  const words = `${error.title ?? ''} ${error.detail ?? ''}`;
  return ABOUT.find(([, pattern]) => pattern.test(words))?.[0] ?? FIELD_OF_ID[id] ?? null;
}
