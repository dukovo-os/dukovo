// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the Accounts pages decide (design 7), as plain values so that a test
// can hold each choice: which view an address and a caller give, the group
// chips, the order of the list, the sentence about the sign-in rules, who may
// end what, the guard of a key that is an account's only way in (7.6), and the
// calls that the pages make for a change to the person's own account or to
// another's. What is typed is checked in typed-model.js, which the dialogs
// read when one is opened.

import {
  canWords, isDisabled, lastWords,
} from '../../lib/account-model.js';
import { managersArg } from '../../lib/managed-model.js';
import { counted } from '../../lib/size-words.js';
import { makeTime } from '../../lib/time.js';

/** The sentence that goes with what the console never does to the account in use (ADM-136, design 7.6): the words, and the command in the code style. */
export const SELF = Object.freeze({
  words: 'Do this from another administrator\'s account, or at a terminal with',
  command: 'elevate user …',
});

// ---- who looks, and at what ---------------------------------------------------

/** The account the address names: `/accounts` is the list and gives null, `/accounts/chase` gives "chase". */
export function nameOf(rest) {
  const first = rest.split('/')[0];
  if (first === '') return null;
  try {
    return decodeURIComponent(first);
  } catch {
    return first;
  }
}

/** The address of the page of the account `name`. */
export const accountHref = (name) => `/accounts/${encodeURIComponent(name)}`;

/**
 * What the person looking may do: `reader` (not an administrator), `locked`
 * (an administrator whose console is locked) or `open`.
 */
export const standingOf = (session, unlocked) => {
  if (!session.admin) return 'reader';
  return unlocked ? 'open' : 'locked';
};

/**
 * Which view of one account the person gets: `own` for their own account,
 * whatever their standing (every call it makes is theirs to make);
 * `full` for another account from an unlocked administrator; `locked` and
 * `reader` for another account from an administrator who has not unlocked
 * and from a reader, who see the account's row and no more (design 7.8).
 */
export function viewOf({ own, standing }) {
  if (own) return 'own';
  return standing === 'open' ? 'full' : standing;
}

// ---- the list ------------------------------------------------------------------

/** The groups that rank first in the line of chips: the ones that say what an account can do. */
const FIRST_GROUPS = ['admins', 'console'];

/**
 * The line of groups: `[{name, count}]` with each group's number of
 * accounts. An account's own group, which holds it alone and is named as it
 * is, says nothing a person needs, and is left out.
 */
export function groupChips(accounts) {
  const members = new Map();
  for (const account of accounts) {
    for (const group of account.groups ?? []) members.set(group, [...(members.get(group) ?? []), account.name]);
  }
  const names = new Set(accounts.map((account) => account.name));
  const rank = (name) => (FIRST_GROUPS.includes(name) ? FIRST_GROUPS.indexOf(name) : FIRST_GROUPS.length);
  return [...members]
    .filter(([group, who]) => !(names.has(group) && who.length === 1 && who[0] === group))
    .map(([name, who]) => ({ name, count: who.length }))
    .sort((a, b) => rank(a.name) - rank(b.name) || (a.name < b.name ? -1 : 1));
}

/** The accounts in the order of the list: as the command gives them, the disabled ones last. */
export const ordered = (accounts) => [...accounts.filter((account) => !isDisabled(account)), ...accounts.filter(isDisabled)];

/**
 * The rows of the table, in order: `{account, own, disabled, can, last}`.
 * `last` is a `Map` of name to `lastlog`'s entry, or null where the person
 * may not see when each was last active; `keys` is a `Map` of name to how
 * many keys an account with no password has, which says whether it can sign
 * in at all; `self` is the name of the person looking.
 */
export function listRows({
  accounts, last = null, keys = new Map(), self, zone, now = Date.now(),
}) {
  return ordered(accounts).map((account) => {
    const own = account.name === self;
    return {
      account,
      own,
      disabled: isDisabled(account),
      can: canWords(account, keys.get(account.name) ?? null),
      last: last === null ? null : lastWords(last.get(account.name), zone, { now, own }),
    };
  });
}

const SECOND_STEP_RULES = Object.freeze({
  administrators: 'Administrators give a second step.',
  everyone: 'Everyone gives a second step.',
  'if-set': 'Anyone who has a second step gives it.',
});

/**
 * The console's sign-in rules in a sentence, from `admin settings --json`:
 * "Administrators give a second step. A session lasts 12 hours." Null when
 * the answer does not say.
 */
export function ruleWords(settings) {
  const rules = settings?.sign_in;
  if (!rules || !Number.isFinite(rules.session_hours)) return null;
  return [SECOND_STEP_RULES[rules.second_step], `A session lasts ${counted(rules.session_hours, 'hour')}.`].filter(Boolean).join(' ');
}

/** How many keys authd can use `shown`, an answer of `user show`, lists: those without options. Null when there is no answer. */
export const keyCount = (shown) => (Array.isArray(shown?.keys) ? shown.keys.filter((key) => key.options !== true).length : null);

// ---- sessions --------------------------------------------------------------------

/**
 * Whether End is offered on `row` (a row of `signedIn`) in `view`. The
 * session in use is Sign out's; the person ends their own other browsers and
 * terminals, and an unlocked administrator ends anything of another account.
 * A session at the machine is ended by `user end`, and one at a screen by
 * `session end`: an administrator's, and `user end`'s never of the account
 * in use (ADM-136).
 */
export function mayEnd(row, view) {
  if (row.this) return false;
  if (view === 'full') return true;
  return view === 'own' && row.scope !== 'machine' && row.scope !== 'screen';
}

/**
 * What End asks for on `row`: `{path}` for a console session or a terminal,
 * which are routes of admind's own, and `{action, args}` for a session at
 * the machine, which `accounts.end` ends, and one at a screen, which
 * `accounts.screen-end` ends.
 */
export function endCall(name, row) {
  if (row.scope === 'console') return { path: `/api/1/accounts/${encodeURIComponent(name)}/sessions/${encodeURIComponent(row.id)}/end` };
  if (row.scope === 'terminal') return { path: `/api/1/terminals/${encodeURIComponent(row.id)}/end` };
  if (row.scope === 'screen') return { action: 'accounts.screen-end', args: { session: row.id } };
  return { action: 'accounts.end', args: { name, session: row.id } };
}

// ---- keys ------------------------------------------------------------------------

/**
 * Whether removing `key` leaves `account` no way to sign in (design 7.6): it
 * is the last key authd can use, and the account has no password or SSH
 * passwords are off (`sshPasswords` false; null when not known), and no
 * right to the console.
 */
export function onlyWayIn({ account, keys, key, sshPasswords = null }) {
  if (key.options === true) return false;
  if (keys.filter((one) => one.options !== true).length !== 1) return false;
  if (account.admin || account.console) return false;
  return account.password === 'none' || sshPasswords === false;
}

/** What "Unlock asks" says for an account whose second steps are `steps`: the proof the unlock dialog wants. */
export function unlockAsks(steps) {
  const proofs = [
    Array.isArray(steps?.passkeys) && steps.passkeys.length > 0 ? 'a tap on a passkey' : null,
    steps?.app ? 'the code from the app' : null,
  ].filter(Boolean);
  return proofs.length > 0 ? `for ${proofs.join(', or ')}` : 'for your password';
}

// ---- the calls of a change, for the person's own account or another's ---------------------

/** The call that gives the account `name` the full name `fullName`: the person's own, or an administrator's of another's. */
export const nameCall = ({ own, name, fullName }) => (own
  ? { action: 'account.name', args: { full_name: fullName } }
  : { action: 'accounts.set', args: { name, full_name: fullName } });

/** The call that sets one or more of `admin` and `console` on the account `name`. */
export const rightsCall = ({ name, ...rights }) => ({ action: 'accounts.set', args: { name, ...rights } });

/**
 * The call that changes a password: the person's own with the one they
 * have (`current`) and the new one, or an administrator's of another's with
 * the new one alone. This and `addArgs` are the two places a typed password
 * is put in a call's arguments.
 */
export const passwordCall = ({
  own, name, current = '', password,
}) => (own
  ? { action: 'account.password', args: { current, new: password } }
  : { action: 'accounts.password', args: { name, password } });

/** The arguments of `POST /api/1/show` for `passwordCall`: a required secret is not sent, and the command says that it is typed when asked. */
export const showPasswordArgs = ({ own, name }) => ({
  action: own ? 'account.password' : 'accounts.password',
  args: own ? {} : { name },
});

/** The call that adds the SSH key `line` to the account `name`. */
export const keyAddCall = ({ own, name, line }) => (own
  ? { action: 'account.key-add', args: { line } }
  : { action: 'accounts.key-add', args: { name, line } });

/** The call that removes the key with `fingerprint` from the account `name`. */
export const keyRemoveCall = ({ own, name, fingerprint }) => (own
  ? { action: 'account.key-remove', args: { fingerprint } }
  : { action: 'accounts.key-remove', args: { name, fingerprint } });

/** The call that removes the security key or card `number` from the account `name`. */
export const securityKeyRemoveCall = ({ own, name, number }) => (own
  ? { action: 'account.security-key-remove', args: { number } }
  : { action: 'accounts.security-key-remove', args: { name, number } });

/** The call that revokes the token `token` of the account `name`, another's: the person's own tokens go by C2a's route. */
export const tokenRevokeCall = ({ name, token }) => ({ action: 'accounts.token-revoke', args: { name, token } });

/** The call that removes the second steps of the account `name`. */
export const stepsResetCall = ({ name }) => ({ action: 'accounts.steps-reset', args: { name } });

/** The calls that disable and enable the account `name`. */
export const disableCall = ({ name }) => ({ action: 'accounts.disable', args: { name } });
export const enableCall = ({ name }) => ({ action: 'accounts.enable', args: { name } });

/** The call that removes the account `name` and does `home` with its home folder. */
export const removeCall = ({ name, home }) => ({ action: 'accounts.remove', args: { name, home } });

// ---- managed accounts ------------------------------------------------------------------

/** The call that makes the account `name` managed by `managers` (names), with the rules of `preset` when it is not managed yet. */
export const manageCall = ({ name, managers, preset = null }) => ({
  action: 'accounts.manage',
  args: { name, managers: managersArg(managers), ...(preset === null ? {} : { preset }) },
});

/** The call that makes the managed account `name` a Standard account again. */
export const unmanageCall = ({ name }) => ({ action: 'accounts.unmanage', args: { name } });

/**
 * The call that changes the rules of the managed account `name`: each of
 * `installs`, `ai_actions`, `connecting`, `sharing`, `places` (names), `hours` (the windows' text, empty for any
 * time), `more` (minutes) and `preset` that is given.
 */
export const rulesCall = ({ name, places, ...change }) => ({
  action: 'accounts.rules-set',
  args: { name, ...(places === undefined ? {} : { places: places.join(',') }), ...change },
});

/** The call that answers the ask `id` yes or no. */
export const answerCall = ({ id, yes }) => ({ action: 'accounts.answer', args: { id, answer: yes ? 'yes' : 'no' } });

// ---- groups (ADR 1114) ---------------------------------------------------------------

/** The least and the greatest number of a person's account (`accounts::FIRST_USER` to `accounts::LAST_USER`): the accounts a group can have as members. */
const PERSON_NUMBERS = Object.freeze({ first: 1000, last: 59_999 });

/**
 * The names a group's members are chosen from, in order: every person's
 * account, and nothing is said of what kind it is (ADR 1110). `members` are
 * those the group has now, which are offered even when no account of the list
 * is called so, so that setting the members never drops one unseen.
 */
export function memberChoices(accounts, members = []) {
  const people = accounts
    .filter((account) => account.uid >= PERSON_NUMBERS.first && account.uid <= PERSON_NUMBERS.last)
    .map((account) => account.name);
  return [...new Set([...people, ...members])].sort();
}

/** The members `names` as the `members` argument takes them: with commas between, and empty for none. */
export const membersArg = (names) => names.join(',');

/** A group's members in a line: the names with commas between; null for none, which the table says in its own words. */
export const membersLine = (group) => (group.members.length > 0 ? group.members.join(', ') : null);

/** The call that makes the group `name` with `members` (names); the members are left out when there are none. */
export const groupAddCall = ({ name, members = [] }) => ({
  action: 'accounts.group-add',
  args: { name, ...(members.length === 0 ? {} : { members: membersArg(members) }) },
});

/** The call that removes the group `name`. */
export const groupRemoveCall = ({ name }) => ({ action: 'accounts.group-remove', args: { name } });

/** The call that renames the group `name` to `to`. */
export const groupRenameCall = ({ name, to }) => ({ action: 'accounts.group-rename', args: { name, new: to } });

/** The call that sets the members of the group `name` to `members` (names), none included. */
export const groupMembersCall = ({ name, members }) => ({
  action: 'accounts.group-members', args: { name, members: membersArg(members) },
});

// ---- end dates and the new password at the next sign-in (ADR 1115) -----------------------

/** The day `now` is in `zone`, as `YYYY-MM-DD`: an account ends at the midnight after its last day in the machine's zone. */
export function todayIn(zone, now = Date.now()) {
  const parts = new Intl.DateTimeFormat('en-US', {
    timeZone: makeTime(zone).zone, year: 'numeric', month: '2-digit', day: '2-digit',
  }).formatToParts(now);
  const of = (type) => parts.find((part) => part.type === type).value;
  return `${of('year')}-${of('month')}-${of('day')}`;
}

/**
 * What an account's "Ends" row says: `{words, ended}`. `words` is its last
 * day, or "Never"; `ended` is whether that day is past, so that nothing
 * signs in to the account. Null when authd does not say (`change_password`
 * is null with it), as for an account the person may not read.
 */
export function endsWords(account, zone, now = Date.now()) {
  if (typeof account.change_password !== 'boolean') return null;
  if (typeof account.expires !== 'string') return { words: 'Never', ended: false };
  return { words: account.expires, ended: account.expires < todayIn(zone, now) };
}

/** The call that sets the last day of the account `name` to `expires` (`YYYY-MM-DD`), or takes it away with an empty text. */
export const expiresCall = ({ name, expires }) => ({
  action: 'accounts.set', args: { name, expires: expires === '' ? 'never' : expires },
});

/** The call that sets whether the account `name` is asked for a new password at its next sign-in. */
export const markCall = ({ name, on }) => ({ action: 'accounts.set', args: { name, change_password: on } });

/** "Password last changed": when the password was last set, from `password_changed_ms`, or null when the machine does not say. */
export function changedWords(account, zone, now = Date.now()) {
  if (!Number.isFinite(account.password_changed_ms)) return null;
  return makeTime(zone, () => now).when(account.password_changed_ms / 1000);
}

// ---- the password policy (ADR 1116) ---------------------------------------------------------

/** The least length a policy may ask for, from 8 to 64 characters, and the one it has when none is given (`accounts::policy`). */
export const LEAST = Object.freeze({ min: 8, max: 64, usual: 15 });

/**
 * The policy in words, from `user policy --json`: "On: at least 15
 * characters, common passwords refused, passwords that hold the account's
 * name refused." or the off words, which say what a new password gets instead.
 */
export function policyWords(policy) {
  if (policy.on !== true) return 'Off: a new password gets a warning if it is empty, short or common, and its person decides.';
  const rules = [
    `at least ${counted(policy.least, 'character')}`,
    policy.common === false ? 'common passwords allowed' : 'common passwords refused',
    policy.name === false ? 'passwords that hold the account\'s name allowed' : 'passwords that hold the account\'s name refused',
  ];
  return `On: ${rules.join(', ')}.`;
}

/** Why the text `text` is no least length, in words, or an empty text when it is a whole number from 8 to 64. */
export function leastProblem(text) {
  const typed = text.trim();
  const least = /^\d+$/.test(typed) ? Number(typed) : NaN;
  return least >= LEAST.min && least <= LEAST.max ? '' : `Write a whole number from ${LEAST.min} to ${LEAST.max}.`;
}

/**
 * The call that turns the password policy on as `rules` say (`{least,
 * common, name}`: how long, and whether common passwords and passwords that
 * hold the account's name are refused), or off with none.
 */
export const policyCall = (rules) => ({
  action: 'accounts.password-policy-set',
  args: rules === null
    ? { on: false }
    : {
      on: true, least: rules.least, common: rules.common, name: rules.name,
    },
});
