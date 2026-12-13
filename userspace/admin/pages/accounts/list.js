// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The list of accounts (design 7.4): the groups, the console's sign-in rules,
// the table of each person's account with what it can do and when it was last
// active, and Add an account…, the groups that administrators make of
// people's accounts below the asks (ADR 1114) and, for an administrator, the
// password policy below them (ADR 1116). The page reads the accounts when it opens,
// every 30 seconds while the tab is shown, and when a change says that
// something moved or the console is unlocked or locked; what is drawn changes
// only when what it says does, so that a link in hand stays in hand. An
// administrator who has not unlocked sees the list without Last active, and a
// reader sees Account and Can only. An administrator who has unlocked also
// sees the asks of managed people, those that wait first, each with Yes and No.
// An administrator also sees the Guest, with its switch, and the sign-in
// screen's settings, which only an unlocked console reads (ADRs 1120 to 1127).

import { fill, h, icon } from '../../dom.js';
import { askRows, isManaged } from '../../lib/managed-model.js';
import { PAGES } from '../../pages.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { atMostEvery } from '../overview/refresh.js';
import { answerAsk, asksSection } from './asks.js';
import { avatar, bars } from './avatar.js';
import { groupsSection } from './groups.js';
import { guestCall, guestOf } from './screen-model.js';
import { guestSection, screenSection } from './screen.js';
import {
  accountHref, groupChips, keyCount, listRows, ruleWords, standingOf,
} from './model.js';
import { policySection } from './policy.js';
import { accountPath, soft } from './read.js';

/** How often the accounts are read again while the tab is shown. */
const READ_MS = 30_000;

/** The least time between two reads that an event asks for. */
const EVENT_GAP_MS = 2000;

/** Whether the page with the id `id` is in this console. */
const hasPage = (id) => PAGES.some((entry) => entry.id === id && entry.load !== null);

/**
 * What only an unlocked administrator reads: the list as root reads it,
 * which says which accounts are disabled and which have no password; when
 * each account was last active; and the keys of each account that has no
 * password (the list does not say whether it can sign in with a key).
 * And the asks of the managed people, the sessions at the screens and the
 * sign-in screen's settings. Gives `{all, last, keys, asks, screens,
 * settings}`; `all`, `last`, `asks`, `screens` and `settings` are null when
 * the server does not answer, and the page then shows the person's list and
 * no asks.
 */
async function readAsAdministrator(view) {
  const [all, last, asked, listed, settings] = await Promise.all([
    soft(view.api.get('/api/1/accounts/list/all')),
    soft(view.api.get('/api/1/sign-ins/last')),
    soft(view.api.get('/api/1/asks')),
    soft(view.api.get('/api/1/screen/sessions')),
    soft(view.api.get('/api/1/screen/settings')),
  ]);
  const whole = Array.isArray(all) ? all : null;
  const shown = await Promise.all((whole ?? []).filter((account) => account.password === 'none')
    .map(async (account) => [account.name, keyCount(await soft(view.api.get(accountPath(account.name))))]));
  return {
    all: whole,
    last: Array.isArray(last) ? new Map(last.map((one) => [one.name, one])) : null,
    keys: new Map(shown),
    asks: Array.isArray(asked?.asks) ? asked.asks : null,
    screens: Array.isArray(listed) ? listed : null,
    settings: typeof settings?.show_people === 'boolean' ? settings : null,
  };
}

/**
 * Shows the list. `add(accounts)` opens Add an account… for an administrator
 * who has unlocked; `accounts` are the accounts that there are.
 */
export async function showList(view, { add }) {
  const admin = view.session.admin;
  const addButton = h('button', { class: 'btn', type: 'button', 'data-action': 'add' }, icon('plus'), 'Add an account…');
  addButton.addEventListener('click', async () => {
    if (isUnlocked() || await askToUnlock(view.session, 'add an account')) add(accounts);
  });
  view.head({ title: 'Accounts', commands: true, buttons: admin ? [addButton] : [] });

  let accounts = [];
  let latest = 0;
  let failed = false;
  let drawn = null;
  /** The custom groups, as the last read gave them; null while the server does not answer. */
  let groups = null;
  /** The password policy, as `user policy --json` says it; null while the server does not answer, and for a person who is not an administrator, who is not shown it. */
  let policy = null;
  /** The sessions at the screens, as `session list --json` gives them, and the sign-in screen's settings; null while they are not read, which only an unlocked console does. */
  let screens = null;
  let screenSettings = null;
  const content = h('div', { class: 'acc-list' }, h('div', { class: 'card acc-loading', 'aria-hidden': 'true' }, bars()));
  view.main.append(content);

  /** The line of groups, each with how many accounts are in it. Groups are not links: no page manages them. */
  const groupsLine = () => h('div', { class: 'acc-groups', role: 'group', 'aria-label': 'Groups' },
    h('span', { class: 'small muted' }, 'Groups:'),
    ...groupChips(accounts).map((group) => h('span', { class: 'acc-chip' }, `${group.name} · ${group.count}`)));

  /** The console's sign-in rules in a line, and where they are changed. */
  const rulesLine = (rules) => h('p', { class: 'small muted acc-rules' },
    icon('lock'), ' ',
    [rules, 'These are the console\'s rules; SSH has its own, on Security.'].filter(Boolean).join(' '),
    hasPage('security') && [' ', h('a', { href: '/security#sign-in' }, 'Change')]);

  /** One account's row of the table. */
  const rowOf = ({ account, own, disabled, can, last }) => h('tr', { class: own ? 'sel' : null },
    h('td', { 'data-label': 'Account' },
      h('div', { class: 'acc-who' },
        avatar(account, false, admin || own),
        h('span', {}, h('a', { href: accountHref(account.name) }, h('b', {}, account.name)),
          own && [' ', h('span', { class: 'pill info' }, 'Your account')],
          account.full_name && h('small', {}, account.full_name)))),
    h('td', { 'data-label': 'Can' }, disabled ? h('span', { class: 'pill warn' }, can) : can),
    last !== null && h('td', { 'data-label': 'Last active' }, last));

  /** Draws what was read, unless it says what is drawn. */
  function draw({
    last, keys, rules, asks,
  }) {
    const standing = standingOf(view.session, isUnlocked());
    const rows = listRows({
      accounts, last: standing === 'open' ? last : null, keys, self: view.session.name, zone: view.time.zone,
    });
    // The asks are shown where an administrator reads them, and where there is a managed account or an ask.
    const asked = standing === 'open' && asks !== null && (asks.length > 0 || accounts.some(isManaged))
      ? askRows(asks, view.time)
      : null;
    const guest = guestOf(accounts, screens);
    const key = JSON.stringify([rows, rules, standing, asked, groups, policy, guest, screenSettings]);
    if (key === drawn) return;
    drawn = key;
    const withLast = rows.length > 0 && rows[0].last !== null;
    const unlock = h('button', { class: 'btn small', type: 'button' }, 'Unlock');
    unlock.addEventListener('click', () => askToUnlock(view.session, 'see when each account was last active'));
    fill(content,
      groupsLine(),
      rulesLine(rules),
      standing === 'locked' && h('div', { class: 'banner info', role: 'status' }, icon('lock'),
        h('div', {}, h('p', {}, 'Unlock to see when each was last active.'), h('div', { class: 'btns' }, unlock))),
      h('div', { class: 'tbl-box' },
        h('table', { class: 'tbl stack' },
          h('caption', { class: 'sr-only' }, 'Accounts: what each can do and when it was last active'),
          h('thead', {}, h('tr', {}, h('th', { scope: 'col' }, 'Account'), h('th', { scope: 'col' }, 'Can'), withLast && h('th', { scope: 'col' }, 'Last active'))),
          h('tbody', {}, rows.map(rowOf))),
        h('p', { class: 'small muted acc-note' }, 'Service accounts made by apps (postgres, nginx and others) are on each app\'s page.')),
      asked !== null && asksSection({ rows: asked, answer }),
      groups !== null && groupsSection({ groups, change: admin ? groupChanges() : null, session: view.session }),
      admin && policy !== null && policySection({ policy, change: policyChange, session: view.session }),
      admin && guestSection({ guest, toggle: toggleGuest }),
      admin && screenSection({ settings: screenSettings, locked: standing !== 'open', change: changeScreen }),
      rows.length === 1 && h('p', { class: 'muted' }, 'Add the people who use this server, so that each signs in as themselves.'));
  }

  /** What an administrator does to the groups: each opens its dialog, which reads the groups again when it changed something. */
  function groupChanges() {
    const opened = (name, options) => async (group) => {
      const { [name]: open } = await import('./groups-dialogs.js');
      if (await open(view, options(group))) read();
    };
    const namesInUse = (leaving = null) => [...groups.map((group) => group.name), ...accounts.map((account) => account.name)]
      .filter((name) => name !== leaving);
    return {
      add: opened('openAddGroup', () => ({ accounts, groups })),
      rename: opened('openRenameGroup', (group) => ({ group, taken: namesInUse(group.name) })),
      members: opened('openGroupMembers', (group) => ({ group, accounts })),
      remove: opened('openRemoveGroup', (group) => ({ group })),
    };
  }

  /** What an administrator does to the password policy: its dialog, which reads the page again when it changed something. */
  const policyChange = async () => {
    const { openPolicy } = await import('./policy-dialog.js');
    if (await openPolicy(view, { policy })) read();
  };

  /** Turns the guest on, or off: with a guest session that runs, it asks before that session is ended. */
  async function toggleGuest(button) {
    if (!guestOf(accounts, screens).on) {
      const call = guestCall(true);
      const done = await view.api.run(call.action, call.args, {
        button, words: { unlock: 'turn the guest on', done: 'The guest is on.' },
      });
      if (done.ok) read();
      return;
    }
    if (!isUnlocked() && !(await askToUnlock(view.session, 'turn the guest off'))) return;
    // A session may have begun or ended since the page read the list.
    const running = guestOf(accounts, await soft(view.api.get('/api/1/screen/sessions'))).running;
    if (running) {
      const { openGuestOff } = await import('./screen-dialog.js');
      if (await openGuestOff(view, { running })) read();
      return;
    }
    const call = guestCall(false);
    const done = await view.api.run(call.action, call.args, {
      button, words: { unlock: 'turn the guest off', done: 'The guest is off.' },
    });
    if (done.ok) read();
  }

  /** Opens the dialog of the sign-in screen's settings once the console is unlocked, and reads the page again when it changed them. */
  async function changeScreen() {
    if (!isUnlocked() && !(await askToUnlock(view.session, 'change the sign-in screen'))) return;
    // The settings are read when the console is unlocked; one that was unlocked a moment ago has them in a read soon.
    const settings = screenSettings ?? await soft(view.api.get('/api/1/screen/settings'));
    if (typeof settings?.show_people !== 'boolean') {
      view.notice('The sign-in screen\'s settings could not be read just now. Try again in a moment.', { kind: 'warn' });
      return;
    }
    const { openScreen } = await import('./screen-dialog.js');
    if (await openScreen(view, { settings, accounts })) read();
  }

  /** Says yes or no to an ask, and reads the accounts again when it was answered. */
  async function answer(row, yes, button) {
    if (await answerAsk(view, row, yes, button)) read();
  }

  /** Reads the accounts and what an administrator adds to them. Only the last read counts. */
  async function read() {
    latest += 1;
    const mine = latest;
    try {
      const [found, settings, grouped, policed] = await Promise.all([
        view.api.get('/api/1/accounts'),
        soft(view.api.get('/api/1/security/sign-in')),
        soft(view.api.get('/api/1/groups')),
        admin ? soft(view.api.get('/api/1/password-policy')) : null,
      ]);
      const more = admin && isUnlocked() && Array.isArray(found)
        ? await readAsAdministrator(view)
        : {
          all: null, last: null, keys: new Map(), asks: null, screens: null, settings: null,
        };
      if (mine !== latest) return;
      accounts = more.all ?? (Array.isArray(found) ? found : []);
      groups = Array.isArray(grouped?.groups) ? grouped.groups : null;
      policy = typeof policed?.on === 'boolean' ? policed : null;
      screens = more.screens;
      screenSettings = more.settings;
      if (failed) {
        failed = false;
        view.slot.replaceChildren();
      }
      content.hidden = false;
      draw({
        last: more.last, keys: more.keys, rules: ruleWords(settings), asks: more.asks,
      });
    } catch (error) {
      if (mine !== latest || error?.name === 'AbortError') return;
      // What is drawn stays while the server does not answer; a first read that fails leaves nothing to show.
      if (drawn === null) content.hidden = true;
      if (failed) return;
      failed = true;
      view.problem(error, { buttons: [again] });
    }
  }

  const again = h('button', { class: 'btn small', type: 'button' }, 'Try again');
  again.addEventListener('click', () => {
    view.slot.replaceChildren();
    failed = false;
    content.hidden = false;
    read();
  });

  const soon = atMostEvery(read, EVENT_GAP_MS);
  view.signal.addEventListener('abort', soon.stop, { once: true });
  view.on('change', soon);
  view.on('unlock', soon);
  view.every(READ_MS, read);
  await read();
}
