// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The buttons of one container: what starts, stops and pauses it, its
// checkpoint and restore, its shell, and under More the rest. They are drawn
// again only when what they offer changes, and never while one of them runs,
// so that a button that was pressed stays under the person's hand.

import { h, icon, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { menu } from '../../shell/menus.js';
import { hasHealthCheck } from './detail-model.js';
import {
  actionId, addressOf, isContainerName, isUp, terminalAddress,
} from './model.js';

// The verbs that run at once from a button: the label, the words the runner says and the past participle.
const VERBS = Object.freeze({
  start: ['Start', 'Starting', 'started'],
  stop: ['Stop', 'Stopping', 'stopped'],
  restart: ['Restart', 'Restarting', 'restarted'],
  pause: ['Pause', 'Pausing', 'paused'],
  resume: ['Resume', 'Resuming', 'resumed'],
  health: ['Check health now', 'Checking', 'checked'],
});

/** The words of the runner for `verb` on the container `name`. */
export function wordsFor(verb, name) {
  const [, doing, done] = VERBS[verb];
  return {
    unlock: `${verb === 'health' ? 'check the health of' : verb} ${name}`,
    busy: `${doing}…`,
    running: `${doing} ${name}`,
    done: `${name} was ${done}.`,
    unchanged: `${name}: nothing changed.`,
  };
}

/** What the buttons offer for `container`, as plain values. */
export function offeredBy(container, session) {
  const up = isUp(container);
  const running = container.state === 'running';
  return {
    verbs: [
      up ? 'stop' : 'start',
      up && 'restart',
      running && 'pause',
      container.state === 'paused' && 'resume',
    ].filter(Boolean),
    checkpoint: running && container.can_checkpoint !== false,
    shell: running && session.terminal === true,
    health: up && hasHealthCheck(container),
  };
}

/** The question before the container is removed; `done()` is told once it is on its way. */
async function openRemove(view, owner, container, done) {
  const { name } = container;
  const up = isUp(container);
  const volumes = h('input', { type: 'checkbox' });
  const argsNow = () => ({ name, ...(up ? { force: true } : {}), ...(volumes.checked ? { volumes: true } : {}) });
  const removed = await openFormDialog(view, {
    title: `Remove ${name}?`,
    icon: 'warn',
    lead: [
      up ? `${name} is running. It is stopped first, then removed.` : `${name} is removed.`,
      'What it wrote outside its folders and volumes goes with it, and so do the secrets made for it.',
    ],
    fields: [h('label', { class: 'check' }, volumes, 'Also remove its unnamed volumes')],
    label: up ? 'Stop and remove' : 'Remove',
    danger: true,
    command: () => ({ action: actionId(owner, 'remove'), args: argsNow() }),
    async submit(button, slot) {
      const result = await view.api.run(actionId(owner, 'remove'), argsNow(), {
        button, where: { slot }, words: { unlock: `remove ${name}`, busy: 'Removing…', running: `Removing ${name}`, done: `${name} was removed.` },
      });
      return result.ok;
    },
  });
  if (removed) done();
}

async function openRename(view, owner, name) {
  const id = uniqueId('ct-new');
  const input = h('input', { id, class: 'input', type: 'text', value: name, autocomplete: 'off', spellcheck: 'false' });
  const argsNow = () => ({ name, new: input.value.trim() });
  const usable = () => isContainerName(argsNow().new) && argsNow().new !== name;
  const why = h('p', { class: 'msg', role: 'alert', hidden: true });
  input.addEventListener('input', () => { why.hidden = true; });
  const renamed = await openFormDialog(view, {
    title: `Rename ${name}`,
    icon: 'info',
    lead: ['A Compose file or a script that names the container has to be told the new name.'],
    fields: [h('div', { class: 'field' }, h('label', { for: id }, 'New name'), input), why],
    label: 'Rename',
    command: () => (usable() ? { action: actionId(owner, 'rename'), args: argsNow() } : null),
    async submit(button, slot) {
      if (!usable()) {
        why.textContent = 'Give another name: letters, digits, dots, hyphens and underscores, starting with a letter or a digit.';
        why.hidden = false;
        input.focus();
        return false;
      }
      const result = await view.api.run(actionId(owner, 'rename'), argsNow(), {
        button, where: { slot, fields: { new: input } }, words: { unlock: `rename ${name}`, busy: 'Renaming…', done: `${name} was renamed.` },
      });
      return result.ok;
    },
  });
  if (renamed) view.go(addressOf(owner, argsNow().new));
}

/**
 * The buttons: `{element, set(container)}`. `after()` is called when a change
 * ran, so that the page reads again; `removing()` when the container is on its
 * way out; `cleared()` when a press takes away what the page last said.
 */
export function makeActions(view, owner, name, { after, removing, cleared }) {
  const element = h('div', { class: 'ct-controls' });
  let container = null;
  let last = null;
  let busy = false;

  /** Runs `verb` from `button`; a menu item has none. */
  async function press(verb, button) {
    busy = true;
    view.slot.replaceChildren();
    cleared();
    try {
      const result = await view.api.run(actionId(owner, verb), { name }, { words: wordsFor(verb, name), button });
      if (result.ok) after();
    } finally {
      busy = false;
      draw();
    }
  }

  const plain = (words, key, onclick, iconName = null) => {
    const button = h('button', { class: 'btn', type: 'button', 'data-focus': key }, iconName && icon(iconName), words);
    button.addEventListener('click', () => onclick(button));
    return button;
  };

  const withCommand = (button, verb) => h('div', { class: 'svc-action' }, button, view.api.inline(actionId(owner, verb), { name }));

  const open = async (which) => (await import('./checkpoint.js'))[which](view, { owner, container, done: after });

  function items(offered) {
    return [
      { label: 'Rename…', onSelect: () => openRename(view, owner, name) },
      { label: 'Run another like this…', onSelect: async () => (await import('./run.js')).openRun(view, { owner, like: container }) },
      offered.health && { label: 'Check health now', onSelect: () => press('health') },
      { separator: true },
      { label: 'Remove…', onSelect: () => openRemove(view, owner, container, removing) },
    ].filter(Boolean);
  }

  function draw() {
    if (busy || container === null) return;
    const offered = offeredBy(container, view.session);
    const key = JSON.stringify([offered, container.devbox]);
    if (key === last) return;
    last = key;
    const held = element.contains(document.activeElement) ? document.activeElement.getAttribute('data-focus') : null;
    const more = menu({ label: `More actions for ${name}`, content: ['More', h('span', { 'aria-hidden': 'true' }, ' ▾')], items: () => items(offeredBy(container, view.session)) });
    more.button.setAttribute('class', 'btn');
    more.button.setAttribute('data-focus', 'more');
    element.replaceChildren(h('div', { class: 'btns svc-actions' },
      offered.verbs.map((verb) => withCommand(plain(VERBS[verb][0], verb, (button) => press(verb, button)), verb)),
      offered.checkpoint && plain('Checkpoint…', 'checkpoint', () => open('openCheckpoint')),
      plain('Restore…', 'restore', () => open('openRestore')),
      offered.shell && h('a', { class: 'btn', href: terminalAddress(owner, container), 'data-focus': 'shell' }, icon('terminal'), 'Open a shell'),
      more.element));
    // Stop gives way to Start and Pause to Resume: the focus goes to the row's first button, not to the page.
    if (held) ([...element.querySelectorAll('[data-focus]')].find((node) => node.getAttribute('data-focus') === held) ?? element.querySelector('button'))?.focus();
  }

  return {
    element,
    set(next) {
      container = next;
      draw();
    },
    /** Runs a health check from the Health card's button. */
    check: (button) => press('health', button),
  };
}
