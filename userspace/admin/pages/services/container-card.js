// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Container card of a service that runs one, and its menu. The image and
// the ports come with the service; an administrator can ask for the rest
// (container-more.js) and remove a service that `service add` made. The
// console cannot tell those from the others, so it offers the removal for
// each and shows the command's refusal.

import { fill, h } from '../../dom.js';
import { menu } from '../../shell/menus.js';
import { askToUnlock, isUnlocked, onUnlockChange } from '../../unlock.js';
import { portWords } from '../containers/model.js';
import { makeCard, rowsList } from './cards.js';

/** A port of `service list` ("127.0.0.1:53:53/udp") as the containers' tables write one. */
export function servicePort(text) {
  const found = /^(?:(.*):)?(\d+):(\d+)(?:\/(\w+))?$/.exec(text);
  if (!found) return text;
  const [, address = '', host, container, protocol] = found;
  return portWords({
    host_ip: address.replace(/^\[|\]$/g, ''), host, container, protocol,
  });
}

/**
 * The card and the menu of the service `name`. `element` and `menu` are what
 * to place; `set(service)` draws them for the service as it is now, hiding
 * both for one that runs no container.
 */
export function makeContainerCard(view, name) {
  const more = h('div', { class: 'svc-body', hidden: true });
  let part = null;
  let shown = false;
  let toggleButton = null;
  let state = null;

  function setShown(on) {
    shown = on;
    more.hidden = !on;
    if (!toggleButton) return;
    toggleButton.textContent = on ? 'Show less' : 'Show more';
    toggleButton.setAttribute('aria-expanded', String(on));
  }

  async function toggle() {
    if (!shown && !(await askToUnlock(view.session, `see the container of ${name}`))) return;
    setShown(!shown);
    if (!shown) return;
    fill(more, h('p', { class: 'muted', role: 'status' }, 'Reading…'));
    part ??= (await import('./container-more.js')).makeMore(view, name, more);
    if (shown) part.read();
  }

  const card = makeCard('container', 'Container', (model) => {
    const button = model.admin && h('button', {
      class: 'btn small', type: 'button', 'aria-expanded': String(shown),
    }, shown ? 'Show less' : 'Show more');
    toggleButton = button || null;
    if (button) button.addEventListener('click', toggle);
    return [
      rowsList([
        { label: 'Image', value: h('span', { class: 'mono' }, model.image) },
        { label: 'Ports', ...(model.ports.length > 0 ? { items: model.ports } : { value: 'None' }) },
      ]),
      button && h('div', { class: 'btns' }, button),
      model.admin && more,
    ];
  });

  async function remove() {
    const { openFormDialog } = await import('../../lib/form-dialog.js');
    const forget = h('input', { id: 'svc-forget', type: 'checkbox' });
    const args = () => ({ name, ...(forget.checked ? { forget: true } : {}) });
    const done = await openFormDialog(view, {
      title: `Remove ${name}?`,
      icon: 'warn',
      lead: [`${name} is stopped, and its service file is removed. Only a service that "service add" made can be removed this way.`,
        'Its images and volumes stay unless you remove them too.'],
      fields: [h('label', { class: 'check', for: forget.id }, forget, 'Also remove its images and volumes')],
      label: 'Remove the service',
      danger: true,
      command: () => ({ action: 'service.remove', args: args() }),
      async submit(button, slot) {
        const result = await view.api.run('service.remove', args(), {
          button, where: { slot }, words: { unlock: `remove the service ${name}`, running: `Removing ${name}`, done: `The service ${name} is removed.` },
        });
        return result.ok;
      },
    });
    if (done) view.go('/services');
  }

  const actions = menu({ label: `More for ${name}`, content: ['More \u25be'], items: () => [{ label: 'Remove this service', onSelect: remove }] });
  actions.button.setAttribute('class', 'btn');
  actions.element.hidden = true;

  // What the part shows took an unlock to read, so it goes at a lock.
  view.signal.addEventListener('abort', onUnlockChange(() => {
    if (!shown || isUnlocked()) return;
    setShown(false);
    part?.close();
  }), { once: true });

  return {
    element: card.element,
    menu: h('div', { class: 'svc-menu' }, actions.element),
    set(service) {
      const container = service.container ?? null;
      const admin = view.session.admin === true;
      actions.element.hidden = !(container && admin);
      card.set(container === null ? null : { image: container.image, ports: (container.ports ?? []).map(servicePort), admin });
      // A service that stopped or started has another container, or none.
      const now = JSON.stringify([service.state, service.since_ms]);
      if (shown && now !== state && isUnlocked()) part?.read();
      state = now;
    },
  };
}
