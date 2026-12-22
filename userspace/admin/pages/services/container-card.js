// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Container card of a service that runs one, and its menu. The image and
// the ports come with the service; an administrator can ask for the rest from
// `service.container`, which is there only while the service runs, check the
// image for known flaws, and remove a service that `service add` made. The
// console cannot tell those from the others, so it offers the removal for
// each and shows the command's refusal.

import { fill, h } from '../../dom.js';
import { menu } from '../../shell/menus.js';
import { askToUnlock } from '../../unlock.js';
import { portWords, stateOf } from '../containers/model.js';
import { makeCard, rowsList } from './cards.js';

/** The error of a container that there is none of, which a stopped service has not. */
const NO_CONTAINER = 'CTR-103';

/** A port of `service list` ("127.0.0.1:53:53/udp") as the containers' tables write one. */
export function servicePort(text) {
  const found = /^(?:(.*):)?(\d+):(\d+)(?:\/(\w+))?$/.exec(text);
  if (!found) return text;
  const [, address = '', host, container, protocol] = found;
  return portWords({
    host_ip: address.replace(/^\[|\]$/g, ''), host, container, protocol,
  });
}

/** The rows of what `inspect` answered that the service's own page does not have. */
export function containerRows(detail) {
  const folders = (detail.mounts ?? []).map((mount) => `${mount.source} → ${mount.destination}${mount.read_only ? ', read-only' : ''}`);
  const networks = (detail.networks ?? []).join(', ') || detail.network_mode || 'None';
  return [
    { label: 'State', value: stateOf(detail).word },
    { label: 'Folders', ...(folders.length > 0 ? { items: folders } : { value: 'None' }) },
    { label: 'Network', value: networks },
  ];
}

/**
 * The card and the menu of the service `name`. `element` and `menu` are what
 * to place; `set(service)` draws them for the service as it is now, hiding
 * both for one that runs no container.
 */
export function makeContainerCard(view, name) {
  const path = `/api/1/services/${encodeURIComponent(name)}/container`;
  const more = h('div', { class: 'svc-body', hidden: true });
  const flawsBox = h('div', { class: 'svc-body', role: 'status' });
  let shown = false;

  async function checkFlaws(detail, button) {
    if (!(await askToUnlock(view.session, `check the image of ${name} for known flaws`))) return;
    button.disabled = true;
    const id = String(detail.image_id).replace(/^sha256:/, '');
    try {
      const [{ runSteps }, { countPills, countsOf, flawTable }] = await Promise.all([
        import('../../lib/steps.js'), import('../containers/flaws.js'),
      ]);
      // The check fetches the advisories, which may take long: then they are here to read.
      const steps = runSteps(view, [{
        title: 'Fetch the advisories and check the image',
        action: 'service.container-check',
        args: { name, id },
        wait: 'task',
        words: { unlock: `check the image of ${name}`, running: `Checking the image of ${name}`, done: 'The image is checked.' },
      }]);
      fill(flawsBox, steps.element);
      if (!(await steps.finished).done) return;
      const report = await view.api.get(`${path}/flaws/${id}`);
      fill(flawsBox, h('p', {}, countPills(countsOf(report))), report.flaws.length > 0 && flawTable(report));
    } catch (error) {
      fill(flawsBox);
      view.problem(error, { slot: flawsBox });
    } finally {
      button.disabled = false;
    }
  }

  async function read() {
    try {
      const detail = await view.api.get(path);
      const check = h('button', { class: 'btn small', type: 'button' }, 'Check for known flaws');
      check.addEventListener('click', () => checkFlaws(detail, check));
      fill(flawsBox);
      fill(more, rowsList(containerRows(detail)), h('div', { class: 'btns' }, check), flawsBox);
    } catch (error) {
      if (error?.id === NO_CONTAINER) fill(more, h('p', { class: 'muted' }, 'The service is stopped, so it has no container now.'));
      else {
        fill(more);
        view.problem(error, { slot: more });
      }
    }
  }

  async function toggle(button) {
    if (!shown && !(await askToUnlock(view.session, `see the container of ${name}`))) return;
    shown = !shown;
    more.hidden = !shown;
    button.textContent = shown ? 'Show less' : 'Show more';
    button.setAttribute('aria-expanded', String(shown));
    if (!shown) return;
    fill(more, h('p', { class: 'muted', role: 'status' }, 'Reading…'));
    await read();
  }

  const card = makeCard('container', 'Container', (model) => {
    const button = model.admin && h('button', {
      class: 'btn small', type: 'button', 'aria-expanded': String(shown),
    }, shown ? 'Show less' : 'Show more');
    if (button) button.addEventListener('click', () => toggle(button));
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

  return {
    element: card.element,
    menu: h('div', { class: 'svc-menu' }, actions.element),
    set(service) {
      const container = service.container ?? null;
      const admin = view.session.admin === true;
      actions.element.hidden = !(container && admin);
      card.set(container === null ? null : { image: container.image, ports: (container.ports ?? []).map(servicePort), admin });
    },
  };
}
