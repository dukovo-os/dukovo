// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialogs of a managed account's page (ADRs 1110 to 1113): each rule of
// the Rules board, more time, a preset, and who manages the account. Each
// asks what the change does in its lead, checks what is typed as the
// command checks it before it is asked, and reads the account again when it
// is made. Read when the first of them is opened.

import {
  clearError, errorSlot, fill, h, showError, uniqueId,
} from '../../dom.js';
import {
  AI_ACTIONS, CONNECTING, emptyWindow, hoursArg, hoursProblem, INSTALLS, managerChoices, managersProblem, MORE_MAX, moreProblem,
  PLACES, PRESET_DEFAULT, PRESETS, SHARING, WINDOWS_MAX, windowsOf,
} from '../../lib/managed-model.js';
import { checkChoices, radioChoices } from './choices.js';
import { openForm } from './dialog.js';
import { textField } from './fields.js';
import { manageCall, rulesCall } from './model.js';
import { soft } from './read.js';

/** The words that go with a change of rules that is made. */
const saved = (name) => `The rules of ${name} are changed.`;

/** Makes the change `call` of rules and says how it went: whether it was made. */
async function change(view, call, { confirm, errors, name }) {
  const done = await view.api.run(call.action, call.args, {
    button: confirm, words: { unlock: `change the rules of ${name}`, done: saved(name) }, where: { slot: errors },
  });
  return done.ok;
}

/** The dialog that changes what the person installs. */
function installsOptions({ view, name }, rules) {
  const choice = radioChoices({ legend: 'What they install for themselves', choices: INSTALLS, value: rules.installs });
  return {
    title: `What ${name} installs`,
    lead: [`A manager's yes lets ${name} install one app; the rule says when they have to ask.`],
    fields: [choice.element],
    label: 'Save',
    command: () => rulesCall({ name, installs: choice.value() }),
    submit: (confirm, errors) => change(view, rulesCall({ name, installs: choice.value() }), { confirm, errors, name }),
  };
}

/** The dialog that changes whether an AI client may act for the person. */
function aiActionsOptions({ view, name }, rules) {
  const choice = radioChoices({ legend: 'AI clients', choices: AI_ACTIONS, value: rules.ai_actions });
  const call = () => rulesCall({ name, ai_actions: choice.value() });
  return {
    title: `AI clients for ${name}`,
    lead: [`An AI client is a program that acts in ${name}'s apps for them. The rule says whether one may.`],
    fields: [choice.element],
    label: 'Save',
    command: call,
    submit: (confirm, errors) => change(view, call(), { confirm, errors, name }),
  };
}

/** The dialog that changes a rule that is allowed or never: `key` of the rules, chosen from `choices`. */
function allowsOptions({ view, name }, rules, { key, choices, legend, title, lead }) {
  const choice = radioChoices({ legend, choices, value: rules[key] });
  const call = () => rulesCall({ name, [key]: choice.value() });
  return {
    title,
    lead: [lead],
    fields: [choice.element],
    label: 'Save',
    command: call,
    submit: (confirm, errors) => change(view, call(), { confirm, errors, name }),
  };
}

/** The dialog that changes whether the person connects to other computers. */
function connectingOptions(ctx, rules) {
  const { name } = ctx;
  return allowsOptions(ctx, rules, {
    key: 'connecting', choices: CONNECTING, legend: 'Other computers', title: `Other computers for ${name}`,
    lead: `Whether ${name} may connect to other computers. A change counts from ${name}'s next sign-in.`,
  });
}

/** The dialog that changes whether the person shares folders. */
function sharingOptions(ctx, rules) {
  const { name } = ctx;
  return allowsOptions(ctx, rules, {
    key: 'sharing', choices: SHARING, legend: 'Shared folders', title: `Shared folders of ${name}`,
    lead: `Whether ${name} may share folders with other people of this computer.`,
  });
}

/** The dialog that changes where the person signs in. */
function placesOptions({ view, name }, rules) {
  const choice = checkChoices({ legend: 'Where they sign in', choices: PLACES, chosen: rules.places });
  return {
    title: `Where ${name} signs in`,
    lead: [`${name} signs in from the places chosen, and from no other. A sign-in that is refused says when and where they may.`],
    fields: [choice.element],
    label: 'Save',
    command: () => (choice.values().length > 0 ? rulesCall({ name, places: choice.values() }) : null),
    async submit(confirm, errors) {
      if (choice.values().length === 0) {
        choice.fault('Choose a place at least: a person who signs in nowhere is made with the command.');
        return false;
      }
      return change(view, rulesCall({ name, places: choice.values() }), { confirm, errors, name });
    },
  };
}

/** One window of the hours: its days, start and end, each a field, with a button that takes it away. */
function windowRow(row, at, { onInput, remove }) {
  const field = (key, words, mono) => {
    const input = h('input', {
      class: mono ? 'input mono' : 'input', type: 'text', value: row[key], autocomplete: 'off', spellcheck: 'false', 'aria-label': `${words} of window ${at + 1}`,
    });
    input.addEventListener('input', () => {
      row[key] = input.value;
      onInput();
    });
    return input;
  };
  const take = h('button', { class: 'btn small', type: 'button', 'aria-label': `Remove window ${at + 1}` }, 'Remove');
  take.addEventListener('click', remove);
  return h('div', { class: 'acc-window' }, field('days', 'Days', true), field('from', 'Start', true), field('to', 'End', true), take);
}

/**
 * The editor of the sign-in hours: a choice of any time or these windows of
 * the week, and the windows. Gives `{element, arg(), fault(words), problem()}`;
 * `arg()` is the `hours` argument, empty for any time.
 */
function hoursEditor(rules) {
  const rows = windowsOf(rules.hours);
  const id = uniqueId('acc-hours');
  const slot = errorSlot(`${id}-error`);
  const list = h('div', { class: 'acc-windows' });
  const add = h('button', { class: 'btn small', type: 'button', 'data-action': 'add-window' }, 'Add a window');
  const box = h('div', { class: 'acc-hours' }, list, add, slot);
  const mode = radioChoices({
    legend: 'Sign-in hours',
    choices: [
      { value: 'any', label: 'Any time', words: 'No hours: the person signs in whenever the other rules let them.' },
      { value: 'only', label: 'Only these hours', words: 'Windows of the week, in the machine\'s time zone, such as mon-fri 07:00-20:00. A window ends by midnight: 24:00 is its end.' },
    ],
    value: rules.hours.length === 0 ? 'any' : 'only',
    onChange: () => draw(),
  });
  function draw() {
    box.hidden = mode.value() === 'any';
    add.disabled = rows.length >= WINDOWS_MAX;
    fill(list, rows.map((row, at) => windowRow(row, at, {
      onInput: () => clearError(slot),
      remove: () => {
        rows.splice(at, 1);
        draw();
      },
    })));
  }
  add.addEventListener('click', () => {
    rows.push(emptyWindow());
    draw();
  });
  draw();
  const problem = () => {
    if (mode.value() === 'any') return '';
    return rows.length === 0 ? 'Add a window, or choose any time.' : hoursProblem(rows);
  };
  return {
    element: h('div', { class: 'acc-hours-field' }, mode.element, box),
    arg: () => (mode.value() === 'any' ? '' : hoursArg(rows)),
    problem,
    fault: (words) => showError(slot, { title: words, detail: '' }, null),
  };
}

/** The dialog that changes the sign-in hours. */
function hoursOptions({ view, name }, rules) {
  const editor = hoursEditor(rules);
  return {
    title: `The hours ${name} signs in`,
    lead: [`${name} signs in within these hours only. When they end, ${name}'s programs are paused, not closed: nothing is lost, and they go on when a manager gives more time or the next window starts. Ten and two minutes before, a notification says so.`],
    fields: [editor.element],
    label: 'Save',
    // The command under the fields waits until the windows are windows.
    command: () => (editor.problem() === '' ? rulesCall({ name, hours: editor.arg() }) : null),
    async submit(confirm, errors) {
      const problem = editor.problem();
      if (problem !== '') {
        editor.fault(problem);
        return false;
      }
      return change(view, rulesCall({ name, hours: editor.arg() }), { confirm, errors, name });
    },
  };
}

/** The dialog that gives more time. */
function moreOptions({ view, name }) {
  const minutes = textField({
    label: 'Minutes', value: '30', mono: true, hint: `From the end of the hours ${name} is in, or from now. Up to ${MORE_MAX}.`,
  });
  return {
    title: `More time for ${name}`,
    lead: [`${name} may stay signed in, or sign in, for the minutes you give, past their hours. ${name} is told.`],
    fields: [minutes.element],
    label: 'Give more time',
    command: () => (moreProblem(minutes.input.value) === '' ? rulesCall({ name, more: Number(minutes.input.value) }) : null),
    async submit(confirm, errors) {
      const problem = moreProblem(minutes.input.value);
      if (problem !== '') {
        minutes.fault(problem);
        return false;
      }
      const call = rulesCall({ name, more: Number(minutes.input.value.trim()) });
      const done = await view.api.run(call.action, call.args, {
        button: confirm, words: { unlock: `give ${name} more time`, done: `${name} has more time.` }, where: { slot: errors, fields: { more: minutes.input } },
      });
      return done.ok;
    },
  };
}

/** The dialog that gives the rules of a preset. */
function presetOptions({ view, name }, rules) {
  const known = PRESETS.some((preset) => preset.value === rules.preset);
  const choice = radioChoices({ legend: 'Rules to start from', choices: PRESETS, value: known ? rules.preset : PRESET_DEFAULT });
  return {
    title: `A preset for ${name}`,
    lead: [`The rules of the preset take the place of what ${name} installs, whether AI clients act for them, whether they connect to other computers and share folders, where they sign in and their hours. More time that was given stays.`],
    fields: [choice.element],
    label: 'Use the preset',
    command: () => rulesCall({ name, preset: choice.value() }),
    submit: (confirm, errors) => change(view, rulesCall({ name, preset: choice.value() }), { confirm, errors, name }),
  };
}

/**
 * Opens the dialog of the rule `which` (`installs`, `ai-actions`, `connecting`, `sharing`, `places`,
 * `hours`, `more` or `preset`) for the account of `ctx`, whose rules are `rules`; the
 * account is read again when a change was made. `no-more` takes the more
 * time away, with no question.
 */
export async function rulesDialog(ctx, which, rules) {
  const { view, name, reload } = ctx;
  if (which === 'no-more') {
    const call = rulesCall({ name, more: 0 });
    const done = await view.api.run(call.action, call.args, { words: { unlock: `take away the more time of ${name}`, done: 'The more time is taken away.' } });
    if (done.ok) reload();
    return;
  }
  const options = {
    installs: installsOptions, 'ai-actions': aiActionsOptions, connecting: connectingOptions, sharing: sharingOptions, places: placesOptions, hours: hoursOptions, more: moreOptions, preset: presetOptions,
  }[which](ctx, rules);
  const done = await openForm(view, { icon: 'accounts', ...options });
  if (done) reload();
}

/**
 * Opens the dialog that makes the account of `ctx` managed, or changes who
 * manages it: the people whose accounts are not managed are the choices.
 * The account is read again when it was made. Resolves with whether it was.
 */
export async function managersDialog(ctx) {
  const { view, name, account, rules, reload } = ctx;
  const managed = account.managed === true;
  const found = await soft(view.api.get('/api/1/accounts/list/all')) ?? await soft(view.api.get('/api/1/accounts')) ?? [];
  const people = Array.isArray(found) ? found : [];
  const choice = checkChoices({
    legend: 'Managers',
    choices: managerChoices(people, name).map((one) => ({
      value: one, label: one, words: people.find((person) => person.name === one)?.full_name ?? '',
    })),
    chosen: managed ? (account.managers ?? rules?.managers ?? []) : [],
    empty: 'Every other account is managed or disabled: make one a Standard account first.',
  });
  const preset = managed ? null : radioChoices({ legend: 'Rules to start from', choices: PRESETS, value: PRESET_DEFAULT });
  const call = () => manageCall({ name, managers: choice.values(), preset: preset?.value() ?? null });
  const done = await openForm(view, {
    title: managed ? `Who manages ${name}` : `Make ${name} managed`,
    icon: 'accounts',
    lead: managed
      ? ['The managers set the rules and answer the asks. They are people whose accounts are not managed.']
      : [`${name} becomes a Standard account that its managers hold to rules: what is installed, where they sign in and when. It leaves the console group and never signs in to this console. Nothing asks for or keeps a person's age.`],
    fields: [choice.element, preset?.element],
    label: managed ? 'Save' : 'Make managed',
    command: () => (managersProblem(choice.values()) === '' ? call() : null),
    async submit(confirm, errors) {
      const problem = managersProblem(choice.values());
      if (problem !== '') {
        choice.fault(problem);
        return false;
      }
      const made = call();
      const ran = await view.api.run(made.action, made.args, {
        button: confirm, words: { unlock: `make ${name} managed`, done: managed ? `The managers of ${name} are changed.` : `${name} is managed.` }, where: { slot: errors },
      });
      return ran.ok;
    },
  });
  if (done) reload();
  return done;
}
