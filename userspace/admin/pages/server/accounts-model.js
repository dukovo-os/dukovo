// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the BMC accounts card says, as plain values: each account with what it
// may do and its state, the warning for an account that still has the maker's
// password, and the checks of the dialog that adds one. The answer is `bmc
// users --json`; the card is drawn only while the console is unlocked, since
// the BMC's accounts are the administrator's to read.

const list = (value) => (Array.isArray(value) ? value : []);

/** What an account may do, in words: the BMC's privilege levels. */
export function mayWords(privilege) {
  const other = /^other (\d+)$/.exec(String(privilege));
  if (other) return `Other (${other[1]})`;
  return {
    administer: 'Administer', operate: 'Operate', look: 'Look only', none: 'No access',
  }[privilege] ?? String(privilege);
}

/** What the add dialog offers to give: the three levels an account is made with. */
export const MAY_CHOICES = Object.freeze([
  { value: 'look', label: 'Look only', hint: 'Reads the sensors and the log.' },
  { value: 'operate', label: 'Operate', hint: 'Also turns the server on and off.' },
  { value: 'administer', label: 'Administer', hint: 'Also changes the BMC and its accounts.' },
]);

/** The accounts as rows: `{name, may, state, tone, on, factory}`; `state` is words, `tone` `ok`, `warn` or `off`. */
export function accountRows(answer) {
  return list(answer?.users).map((user) => {
    let state = 'On';
    let tone = 'ok';
    if (user.enabled === false) {
      state = 'Off';
      tone = 'off';
    } else if (user.enabled !== true) {
      // An IPMI 1.5 BMC does not say whether an account may sign in.
      state = 'Not told';
      tone = 'off';
    } else if (user.factory_password === true) {
      state = 'Factory password';
      tone = 'warn';
    }
    return {
      name: user.name, may: mayWords(user.privilege), state, tone, on: user.enabled === true, factory: user.factory_password === true && user.enabled === true,
    };
  });
}

/** The accounts that are on with the maker's password: their names. */
export const factoryNames = (answer) => accountRows(answer).filter((row) => row.factory).map((row) => row.name);

/** The warning's words: `{lead, rest}`, "root still has the factory password." and what anyone who reaches the BMC could do; null for none. */
export function factoryWarning(answer) {
  const names = factoryNames(answer);
  if (names.length === 0) return null;
  const who = names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
  return {
    lead: `${who} still ${names.length === 1 ? 'has' : 'have'} the factory password.`,
    rest: 'Anyone who reaches the BMC\'s address can sign in with it and turn this server off or on.',
    first: names[0],
  };
}

/** What a new account's name is made of, in words. */
export const NAME_RULE = 'A name is 1 to 16 letters, digits, dots, dashes or underscores, starting with a letter or digit.';

export const NOTE = 'A password goes to the BMC and is never kept by the console.';
export const SHOWN_UNLOCKED = 'Shown while unlocked';
export const LOCKED_NOTE = 'Unlock the console to read and change the BMC\'s accounts.';

/** The longest password the BMC takes, in characters: IPMI's 20-byte form. */
export const PASSWORD_MAX = 20;

/** Whether `password` is one the BMC takes: 1 to 20 printable ASCII characters. Gives the words of what is wrong, or null. */
export function passwordProblem(password) {
  if (password.length === 0) return 'Type a password.';
  if (password.length > PASSWORD_MAX) return `The BMC takes at most ${PASSWORD_MAX} characters.`;
  if (!/^[\x20-\x7e]+$/.test(password)) return 'The BMC takes letters, digits, spaces and the usual signs only.';
  return null;
}

/** Checks the name and the level typed for a new account: `{name, may}` or `{error, field}`. A name is 1 to 16 letters, digits, dots, dashes or underscores that starts with a letter or digit, as `hardware.bmc-user-add` takes it, and not one that is there. */
export function checkNew(answer, name, may) {
  const typed = String(name).trim();
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]{0,15}$/.test(typed)) return { error: NAME_RULE, field: 'name' };
  if (list(answer?.users).some((user) => user.name === typed)) return { error: `The BMC has an account called ${typed}.`, field: 'name' };
  if (!MAY_CHOICES.some((one) => one.value === may)) return { error: 'Choose what the account may do.', field: 'may' };
  return { name: typed, may };
}
