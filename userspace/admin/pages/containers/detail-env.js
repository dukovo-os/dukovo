// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The cards of one container that read only when asked: Environment, whose
// values may hold passwords and are read by a POST when "Show values" is
// pressed and forgotten when the page is left or the console locks, and
// Processes.

import { fill, h } from '../../dom.js';
import { isUnlocked, onUnlockChange } from '../../unlock.js';
import { quiet, rowsList } from '../services/cards.js';
import { envRows, processRows } from './detail-model.js';
import { actionId, apiPath, isUp } from './model.js';

const HIDDEN_WORDS = '••••';

/** The Environment card: `set(container)`. */
export function makeEnvironment(view, owner, name) {
  let names = [];
  // The values, while they are shown.
  let values = null;
  let drawn = null;
  const body = h('div', { class: 'svc-body' });
  const problem = h('div', { class: 'ct-notes' });
  const button = h('button', { class: 'btn link small', type: 'button' }, 'Show values');
  const inline = view.api.inline(actionId(owner, 'env'), { name });
  const element = h('section', { class: 'card', id: 'environment', 'aria-labelledby': 'environment-h' },
    h('h2', { id: 'environment-h' }, 'Environment', h('span', { class: 'more' }, button)), body, problem, inline);

  function draw() {
    const rows = envRows(names, values);
    const key = JSON.stringify(rows);
    button.hidden = !names.some((one) => !one.secret);
    button.textContent = values === null ? 'Show values' : 'Hide values';
    if (key === drawn) return;
    drawn = key;
    fill(body, rows.length === 0 ? quiet('No variable is set.') : rowsList(rows.map((row) => ({
      label: row.name,
      value: row.secret ? h('span', { class: 'muted' }, '(secret)') : h('code', {}, row.value ?? HIDDEN_WORDS),
    }))));
  }

  function hide() {
    if (values === null) return;
    values = null;
    draw();
  }

  button.addEventListener('click', async () => {
    if (values !== null) {
      hide();
      return;
    }
    fill(problem);
    const result = await view.api.run(actionId(owner, 'env'), { name }, {
      button, where: { slot: problem }, words: { unlock: `show the values of ${name}`, busy: 'Reading…' },
    });
    // The lock may have come while the values were on their way.
    if (!result.ok || view.signal.aborted || (owner.admin && !isUnlocked())) return;
    values = result.result;
    draw();
  });

  const stop = onUnlockChange(() => {
    if (!isUnlocked()) hide();
  });
  view.signal.addEventListener('abort', () => {
    stop();
    values = null;
    fill(body);
  }, { once: true });

  return {
    element,
    set(container) {
      names = container.environment ?? [];
      draw();
    },
  };
}

const PROCESS_COLUMNS = Object.freeze(['PID', 'User', 'CPU', 'Memory', 'Command']);

/** The Processes card, only for a container that is up: `set(container)`. */
export function makeProcesses(view, owner, name) {
  const body = h('div', { class: 'svc-body' });
  const problem = h('div', { class: 'ct-notes' });
  const button = h('button', { class: 'btn link small', type: 'button' });
  const element = h('section', { class: 'card', id: 'processes', 'aria-labelledby': 'processes-h' },
    h('h2', { id: 'processes-h' }, 'Processes', h('span', { class: 'more' }, button)), body, problem);

  function unread() {
    fill(body, quiet('They are read when you ask for them.'));
    button.textContent = 'Show processes';
  }

  button.addEventListener('click', async () => {
    button.disabled = true;
    fill(problem);
    try {
      const rows = processRows(await view.api.get(`${apiPath(owner, name)}/processes`));
      if (view.signal.aborted) return;
      fill(body, rows.length === 0 ? quiet('It has no processes.') : h('div', { class: 'tbl-box' }, h('table', { class: 'tbl ct-mini' },
        h('caption', { class: 'sr-only' }, `Processes of ${name}`),
        h('thead', {}, h('tr', {}, PROCESS_COLUMNS.map((words) => h('th', { scope: 'col' }, words)))),
        h('tbody', {}, rows.map((cells) => h('tr', {}, cells.map((cell, at) => h('td', {}, at === 4 ? h('code', {}, cell) : cell))))))));
      button.textContent = 'Read again';
    } catch (error) {
      view.problem(error, { slot: problem });
    } finally {
      button.disabled = false;
    }
  });

  unread();
  return {
    element,
    set(container) {
      element.hidden = !isUp(container);
      if (element.hidden) unread();
    },
  };
}
