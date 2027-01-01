// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What an app's page says, as plain values: the line under its name, the
// flaws and the update in its banner, its services, what it may use, provides,
// uses and what uses it, its data, its versions, and the words of the
// questions that going back and removing ask.

import { atWords, byWords } from '../../lib/hold-words.js';
import { NGINX_ID, POSTGRESQL_ID } from '../../lib/known-bundles.js';
import { bytesWords, counted } from '../../lib/size-words.js';
import { appHref, capital, isText, listOf, urgent, worstOf } from './apps-model.js';

/** How an app's signature is said: "signed", or by whose key when a person trusted it by hand. */
export const signedWords = (trust) => (trust?.kind === 'developer' ? 'signed by its developer\'s key, trusted by hand' : 'signed');

/** The line under an app's name: where it came from, that it is signed, and its licence. */
export function byline(info) {
  const trust = info.trust ?? {};
  const signed = signedWords(trust);
  let source = null;
  if (['catalog', 'takes', 'new_key'].includes(trust.kind) && isText(trust.catalog)) source = `${capital(trust.catalog)} catalog`;
  else if (isText(info.update_feed)) source = 'its own feed';
  else if (trust.kind === 'bound') source = 'a file you installed';
  else if (trust.kind === 'bound_for_everyone') source = 'a file installed for everyone';
  else if (trust.kind === 'new_key') source = 'a file signed by its publisher\'s new key';
  return [source, signed, isText(info.license) ? info.license : null].filter(Boolean).join(' · ');
}

/** The numbers of a version that is nothing but dotted numbers, or null; a trailing build ("_2") is not one, so 15.2.0_2 reaches what 15.2.0 does. */
const numbersOf = (version) => {
  const text = String(version ?? '').trim().replace(/_(?:[2-9]|[1-9]\d{1,3})$/, '');
  return /^v?\d+(?:\.\d+)*$/.test(text) ? text.replace(/^v/, '').split('.').map(Number) : null;
};

/** Whether `version` is `wanted` or later, when both are dotted numbers; false when either is not. */
function reaches(version, wanted) {
  const have = numbersOf(version);
  const need = numbersOf(wanted);
  if (!have || !need) return false;
  for (let at = 0; at < Math.max(have.length, need.length); at += 1) {
    const [one, other] = [have[at] ?? 0, need[at] ?? 0];
    if (one !== other) return one > other;
  }
  return true;
}

/**
 * The known flaws of the installed version, from `info.flaws.known`, each
 * `{id, severity, component, summary, fixed, byOffer}`: `fixed` is the
 * version of its component that fixes it, and `byOffer` says that the
 * offered version `to` is that one or later.
 */
export function flawsOf(info, to) {
  return listOf(info.flaws?.known).filter((flaw) => isText(flaw?.id)).map((flaw) => ({
    id: flaw.id,
    severity: flaw.severity,
    component: isText(flaw.component) ? flaw.component : null,
    summary: isText(flaw.summary) ? flaw.summary : null,
    fixed: isText(flaw.fixed) ? flaw.fixed : null,
    byOffer: isText(to) && reaches(to, flaw.fixed),
  }));
}

/** What an app's flaws say when it has none to list: the catalog's silence, or that none is known; null when `bundle info` says nothing of them. */
export function noFlawsWords(info) {
  if (!info.flaws) return null;
  if (info.flaws.state === 'unknown') return 'The catalog says nothing of this version\'s flaws.';
  return listOf(info.flaws.known).length === 0 ? 'None known.' : null;
}

/** Whether an update newer than the installed version is known, offered or held back. */
export const isNewer = (update) => update.state === 'update' || update.state === 'waiting' || (update.state === 'held' && isText(update.to));

/** How each state of an update starts the banner's first sentence. */
const LEADS = Object.freeze({
  update: (update) => `${update.to} is available (${update.kind})${update.rebuildReason ? `: ${update.rebuildReason.replace(/\.+$/, '')}` : ''}`,
  waiting: (update) => `${update.to} waits for its wave`,
  held: (update, info) => `${update.to} is available, and ${info.version} is held`,
});

/**
 * What sits above an app's facts: the offered version and the known flaws of
 * the installed one, as `{kind, heading, flaws}` with `kind` the banner's
 * colour, or null when there is neither. `update` is the row's update.
 */
export function bannerOf(info, update) {
  const newer = isNewer(update);
  const flaws = flawsOf(info, newer ? update.to : null);
  if (flaws.length === 0 && !newer) return null;
  const worst = worstOf(flaws.map((flaw) => flaw.severity));
  const sentences = [];
  if (newer) sentences.push(LEADS[update.state](update, info));
  if (flaws.length > 0) {
    const fixed = flaws.filter((flaw) => flaw.byOffer).length;
    const known = `${info.version} has ${counted(flaws.length, 'known flaw')}${worst ? `, worst ${worst}` : ''}`;
    const fixes = fixed > 0 ? `; ${update.to} fixes ${fixed === flaws.length ? 'all of them' : `${fixed} of them`}` : '';
    sentences.push(`${known}${fixes}${newer ? '' : ', and the catalog lists no newer version yet'}`);
  }
  let kind = 'info';
  if (flaws.length > 0) kind = urgent(worst) ? 'bad' : 'warn';
  return { kind, heading: `${sentences.join('. ')}.`, flaws };
}

/** One line for a flaw of the banner: "DKSA-2026-0007 · high · valkey 8.0.3: a crafted command stops the server". */
export function flawLine(flaw) {
  const place = flaw.component ? `${flaw.component}: ` : '';
  return `${[flaw.id, flaw.severity].filter(isText).join(' · ')} · ${place}${flaw.summary ?? 'no summary'}`;
}

/** Where a flaw is fixed: its version, and that the offered version brings it; or that no fix is known. */
export const fixedWords = (flaw) => (flaw.fixed ? `Fixed in ${flaw.fixed}${flaw.byOffer ? ', which the update brings' : ''}.` : 'No fix is known yet.');

/** What the banner adds when flaws are listed: the page does not judge the risk. */
export const RISK_WORDS = 'Whether a flaw matters here depends on what the app may use, which is listed below.';

/** The address of the page of the service `name`; a dot is written out, as for an app. */
export const serviceHref = (name) => `/services/${encodeURIComponent(name).replaceAll('.', '%2E')}`;

/** What each state Spark names is called, and the colour that repeats the word. */
const SERVICE_STATES = Object.freeze({
  running: ['Running', 'ok'], listening: ['Ready', 'ok'], starting: ['Starting', 'warn'], stopping: ['Stopping', 'warn'],
  failed: ['Failed', 'bad'], done: ['Done', 'ok'], waiting: ['Waiting', 'warn'], pending: ['Waiting', 'off'],
  stopped: ['Stopped', 'off'], disabled: ['Stopped', 'off'],
});

/** The state `id` as `{word, kind}`; a state this page does not know is its own word with no colour, and none is null. */
function stateWords(id) {
  if (Object.hasOwn(SERVICE_STATES, id)) return { word: SERVICE_STATES[id][0], kind: SERVICE_STATES[id][1] };
  return isText(id) ? { word: capital(id), kind: 'off' } : null;
}

/** How a service of Spark's list starts by itself, in words after its state: "off at boot". */
function bootWords(service) {
  if (service.enabled !== true) return 'off at boot';
  if (service.timer === true) return 'by its timer';
  return service.start === 'on-connection' ? 'on connection' : 'starts at boot';
}

/**
 * The services of the app, for each of `service_list`: `{name, account, href,
 * state, boot}`. `state` is `{word, kind}` from Spark's list `show` (what
 * `GET /api/1/services` answers, a list or a document with `services`, or
 * null when it could not be read), and null when Spark does not know the
 * service; `boot` is how it starts, from Spark's list, else from the
 * manifest's `start`, in words that follow the state ("off at boot"). Null
 * when `bundle info` gives no list (an older one gives each service in a
 * line, `services`).
 */
export function servicesOf(info, show = null) {
  if (!Array.isArray(info.service_list)) return null;
  const known = new Map(listOf(Array.isArray(show) ? show : show?.services).filter((service) => isText(service?.name)).map((service) => [service.name, service]));
  return info.service_list.filter((service) => isText(service?.name)).map((service) => {
    const found = known.get(service.name) ?? null;
    return {
      name: service.name,
      account: isText(service.account) ? service.account : service.name,
      href: serviceHref(service.name),
      state: found ? stateWords(found.state) : null,
      boot: found ? bootWords(found) : service.start === 'on' ? 'starts at boot' : 'off at boot',
    };
  });
}

/** The lines `bundle info` gives for its services when it gives no list. */
export const serviceLines = (info) => listOf(info.services).filter(isText);

/** "its own account, valkey": the accounts the services run as, each once. */
export function runsAs(services) {
  const accounts = [...new Set(services.map((service) => service.account))];
  if (accounts.length === 0) return null;
  return `${accounts.length === 1 ? 'its own account' : 'its own accounts'}, ${accounts.join(', ')}`;
}

/** What one permission lets the app do, with its folders, ports and apps: a line of the "May use" row. */
export function permissionLine(permission) {
  const folders = listOf(permission.folders).filter((one) => isText(one?.folder)).map((one) => `${one.folder}${isText(one.access) ? ` (${one.access})` : ''}`);
  const ports = listOf(permission.ports).map(String);
  const apps = listOf(permission.apps).filter(isText);
  return [
    isText(permission.lets) ? permission.lets : permission.name,
    folders.length > 0 && `folders ${folders.join(', ')}`,
    ports.length > 0 && `${ports.length === 1 ? 'port' : 'ports'} ${ports.join(', ')}`,
    apps.length > 0 && `with ${apps.join(', ')}`,
  ].filter(Boolean).join(' · ');
}

/** Whether `permission` has something to say: its words or its name. */
export const isPermission = (permission) => Boolean(permission) && (isText(permission.lets) || isText(permission.name));

/** What the permissions of the app let it do, each a line of the "May use" row. */
export const mayUseOf = (info) => {
  const named = listOf(info.permissions).filter(isPermission);
  const lines = named.map(permissionLine);
  // A command that runs with a person's access needs no permission in the list to reach all of it.
  return reachesAll(info) && !named.some((one) => one.name === YOUR_ACCESS)
    ? ['run with your access: everything you can reach, without a sandbox', ...lines]
    : lines;
};

const YOUR_ACCESS = 'runs-with-your-access';

/** Whether the app has commands that run with the access of whoever runs them. */
export const reachesAll = (info) => listOf(info.commands_with_your_access).length > 0;

/** The permissions a person is asked about, `{name, title}`; none for an app run from a folder, which asks as it runs. */
export function askedOf(info) {
  if (info.developed) return [];
  const names = listOf(info.permissions).filter((one) => isText(one?.name) && one.asked === true);
  const asked = names.map((one) => ({ name: one.name, title: capital(isText(one.lets) ? one.lets : one.name) }));
  if (reachesAll(info) && !asked.some((one) => one.name === YOUR_ACCESS)) asked.unshift({ name: YOUR_ACCESS, title: '' });
  return asked.map((one) => (one.name === YOUR_ACCESS ? { ...one, title: 'Run with your access' } : one));
}

/** Whether the machine's access is a question of its own for this app: root's runs of its commands, where everyone has it. */
export const asksMachine = (info) => reachesAll(info) && info.for_everyone !== false && !info.developed;

/** What was said of a permission and when: "allowed today, 4:42 PM", "not allowed since Nov 16, 4:42 PM" (refused, or taken away), or "not asked yet". `ms` may be missing. */
export function saidWords(said, ms, time) {
  if (said !== 'allow' && said !== 'never') return 'not asked yet';
  const word = said === 'allow' ? 'allowed' : 'not allowed';
  if (!Number.isFinite(ms)) return word;
  const when = atWords(ms, time).replace(/^on /, '').replace(' at ', ', ');
  return `${word}${said === 'never' ? ' since' : ''} ${when}`;
}

/** What an interface or a socket that the app provides or uses is called: "fastcgi at /run/php-fpm.sock". */
export const linkWords = (link) => [link?.interface, link?.socket && `at ${link.socket}`].filter(isText).join(' ');

/** The links of `info[name]` (`provides` or `uses`), or null when `bundle info` gives none of that name, which an older one does not. */
export function linksOf(info, name) {
  if (!Array.isArray(info[name])) return null;
  const links = info[name].map(linkWords).filter(isText);
  return links.length > 0 ? links : null;
}

/** The installed apps that use this one, `{id, name, what, href}`; null when `bundle info` does not say, which an older one does not. */
export function usedByOf(info) {
  if (!Array.isArray(info.used_by)) return null;
  return info.used_by.filter((one) => isText(one?.id)).map((one) => ({
    id: one.id, name: isText(one.name) ? one.name : one.id, what: isText(one.what) ? one.what : null, href: appHref(one.id),
  }));
}

/**
 * Where the work of the bundles that have pages to manage it, nginx's
 * websites and PostgreSQL's databases, is listed: the name of the row, the page
 * that manages it, the list that says how many there are, and whether only
 * an administrator may read it. `key` names the answer's list and the page
 * in the links.
 */
const MANAGED = new Map([
  [NGINX_ID, { key: 'websites', name: 'Websites', path: '/websites', read: '/api/1/websites', admin: false }],
  [POSTGRESQL_ID, { key: 'databases', name: 'Databases', path: '/databases', read: '/api/1/databases', admin: true }],
]);

/** The address to read to count what app `id` manages, or null when it manages nothing or the person may not read the list. */
export function manageRead(id, admin) {
  const one = MANAGED.get(id);
  return one && (admin || !one.admin) ? one.read : null;
}

/**
 * The line of an app that has pages to manage what it serves, `{name, count,
 * href}`: "Websites: 2 · Manage". `answer` is what `manageRead` gave (null
 * when it was not read, and then the line has no count), and `links` says
 * which pages this console has. Null for any other app.
 */
export function manageOf(id, answer, links) {
  const one = MANAGED.get(id);
  if (!one || links?.[one.key] !== true) return null;
  const list = answer?.[one.key];
  return { name: one.name, count: Array.isArray(list) ? list.length : null, href: one.path };
}

/** The data folder of each service of the app, which ADR 0385 puts at `/shared/services/ID/ACCOUNT`. */
export const dataFolders = (info, services) => [...new Set(services.map((service) => `/shared/services/${info.id}/${service.account}`))];

/** The day of `ms` in words: "today", "yesterday", "Nov 16". */
const dayWords = (ms, time) => atWords(ms, time).replace(/ at \d{1,2}:\d{2} [AP]M$/, '').replace(/^on /, '');

/** `count` and "files", with the thousands set apart as the page writes numbers: "3,412 files". */
const filesWords = (count) => `${count.toLocaleString('en-US')} ${count === 1 ? 'file' : 'files'}`;

/**
 * The Size row of the app, or null when it says nothing: what its own files
 * take, and what its data takes as `bundled`'s last daily walk found it
 * (`info.data_size`, `{bytes, files, complete, measured_ms}`, or null while
 * nothing was measured). A walk that its limits ended counts at least that
 * much. An app with no service has no data folder, and an app that is a
 * person's own is not measured, so each says only what it takes itself.
 * `time` is the console's (lib/time.js).
 */
export function sizeWords(info, time) {
  const own = Number.isFinite(info.bytes) ? `${bytesWords(info.bytes)} installed` : null;
  const size = info.data_size;
  let data = null;
  if (size && Number.isFinite(size.bytes) && Number.isFinite(size.measured_ms)) {
    data = size.complete === false
      ? `at least ${bytesWords(size.bytes)} of data: counting stopped at its limits (${dayWords(size.measured_ms, time)})`
      : `${bytesWords(size.bytes)} of data in ${filesWords(size.files ?? 0)}, measured ${atWords(size.measured_ms, time)}`;
  } else if (size === null && info.for_everyone !== false && listOf(info.service_list).length > 0) {
    data = 'its data is measured once a day; not yet';
  }
  return [own, data].filter(Boolean).join(' · ') || null;
}

/**
 * The hold row of an app that is held: "Held at 8.0.3 since Nov 2 by admin:
 * "app tests use this version"". `hold` is `{at, by, why}` from the list
 * (`held_since_ms`, `held_by`, `held_reason`) and `names` the accounts' (lib/hold-model.js).
 */
export function holdRow(info, hold, time, names) {
  const since = Number.isFinite(hold?.at) ? ` since ${atWords(hold.at, time).replace(/^on /, '')}` : '';
  return `Held at ${info.version}${since}${byWords(hold?.by, names)}${isText(hold?.why) ? `: "${hold.why}"` : ''}`;
}

/** Who withdrew a version, from `withdrawn.source` (`catalog:NAME` or `feed:PLACE`): "catalog dukovo" or "its publisher's feed". */
const withdrawerWords = (source) => {
  const [kind, name] = String(source).split(':');
  return kind === 'catalog' && name ? `catalog ${name}` : 'its publisher\'s feed';
};

/**
 * The withdrawal row of an app whose installed version a catalog or its feed
 * withdrew (`info.withdrawn` of `bundle info --json`): "Withdrawn by catalog
 * dukovo since Nov 2: it crashes at start", and for a malicious one, which is
 * stopped, what the person may do; null for an app that is not withdrawn.
 */
export function withdrawnRow(info, time) {
  const withdrawn = info?.withdrawn;
  if (!isText(withdrawn?.source)) return null;
  const since = Number.isFinite(withdrawn.since) ? ` since ${atWords(withdrawn.since * 1000, time).replace(/^on /, '')}` : '';
  const why = isText(withdrawn.reason) ? `: ${withdrawn.reason}` : '';
  if (withdrawn.stopped === true) {
    return `Stopped by ${withdrawerWords(withdrawn.source)}${since}${why}. Remove it, or update it to a version that is not withdrawn.`;
  }
  return `Withdrawn by ${withdrawerWords(withdrawn.source)}${since}${why}`;
}

/** How the apps update, from `updates.settings` (`update settings --json`): "Update by themselves", "Tell me", or null when it is not told. */
export function ruleWords(settings) {
  if (settings?.apps === 'auto') return 'Update by themselves';
  return settings?.apps === 'notify' ? 'Tell me' : null;
}

/** The seconds of a time given as seconds or as an RFC 3339 text, or null. */
const secondsOf = (stamp) => {
  if (Number.isFinite(stamp)) return Math.floor(stamp);
  const ms = Date.parse(stamp);
  return Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
};

/**
 * The table of versions: `{version, note, pill, back}` for the offered one,
 * the installed one and the one kept for going back. `time` is the console's
 * (lib/time.js).
 */
export function versionsOf(info, update, time) {
  const rows = [];
  if (isNewer(update)) {
    const pill = update.state === 'held' ? { words: 'held back', kind: 'warn' } : { words: 'available', kind: 'info' };
    rows.push({ version: update.to, note: capital(update.kind), pill, back: false });
  }
  const installed = secondsOf(info.installed);
  rows.push({
    version: info.version,
    note: installed === null ? null : `Installed ${time.relative(installed)}`,
    pill: info.held ? { words: 'held', kind: 'warn' } : { words: 'installed', kind: 'ok' },
    back: false,
  });
  if (isText(info.previous)) rows.push({ version: info.previous, note: 'Kept for going back', pill: null, back: true });
  return rows;
}

/** What is said when no earlier version is kept. */
export const NO_PREVIOUS = 'No earlier version is kept yet: an update keeps the one it replaces.';

/** What going back says before it goes. */
export const rollbackWords = (info) => `Goes back to ${info.previous} and holds it there. Its data comes back as ${info.previous} left it: its services' data at once, the rest at its next run (bundle(1)). Data written since the update is kept in its snapshot for 30 days.`;

/** What holding says under the buttons of a held app. */
export const heldWords = (info) => `Held at ${info.version}: no update is taken, security fixes included. Release the hold to take updates again.`;

/** What the question that asks why says before an app is held. */
export const holdLead = (info) => `Holding keeps ${info.name} at ${info.version}: no update is taken, security fixes included, until you release the hold.`;

/** What a reader is told in place of the buttons. */
export const READER_LINE = 'An administrator can update, hold, go back and remove apps.';

/** The apps that use this one, as sentences for the remove dialog: "php-fpm uses it: removing it stops php-fpm's sessions." */
export function usersWords(usedBy) {
  return usedBy.map((one) => (one.what
    ? `${one.name} uses it: removing it stops ${one.name}'s ${one.what}.`
    : `${one.name} uses it, and may stop working without it.`));
}

/** The two answers of the remove dialog's question, in the order shown, and the value of each that `apps.remove` takes. */
export const REMOVE_CHOICES = Object.freeze([
  { value: 'keep', label: 'Keep its data', words: 'Its settings and data stay where they are, and a later version of the app picks them up.' },
  { value: 'purge', label: 'Remove its data too', words: 'Its settings and data go, with the copies kept for going back. This cannot be undone.' },
]);

/** What the remove dialog says first. */
export const removeLead = (info) => `${info.name} ${info.version} is removed for everyone, and its services stop and go.`;

/** What the page says over the sheet of an update that stopped to ask. */
export const ASKED_WORDS = 'This update asks for more than the version installed does. Read what it asks for before you go on.';
