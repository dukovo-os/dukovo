// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What Show more opens on the Container card of a service
// (container-card.js, which loads this at the first press): what
// `service.container` says of the container while the service runs, and the
// check of its image for known flaws.

import { fill, h } from '../../dom.js';
import { askToUnlock } from '../../unlock.js';
import { stateOf } from '../containers/model.js';
import { rowsList } from './cards.js';

/** The error of a container that there is none of, which a stopped service has not. */
const NO_CONTAINER = 'CTR-103';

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
 * The part of the service `name` that is filled into `more`: `{read(),
 * close()}`. `read` reads the container again; `close` takes away what was
 * read, and what a read still under way would bring.
 */
export function makeMore(view, name, more) {
  const path = `/api/1/services/${encodeURIComponent(name)}/container`;
  const flawsBox = h('div', { class: 'svc-body', role: 'status' });
  let latest = 0;

  async function checkFlaws(detail, button) {
    if (!(await askToUnlock(view.session, `check the image of ${name} for known flaws`))) return;
    button.disabled = true;
    const id = String(detail.image_id).replace(/^sha256:/, '');
    try {
      const [{ runSteps }, {
        countPills, countsOf, flawTable, listAge,
      }] = await Promise.all([import('../../lib/steps.js'), import('../containers/flaws.js')]);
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
      const clean = report.flaws.length === 0;
      fill(flawsBox,
        h('p', {}, countPills(countsOf(report)), clean && h('span', { class: 'small muted' }, ` ${listAge(view, report.osv)}`)),
        !clean && flawTable(report));
    } catch (error) {
      fill(flawsBox);
      view.problem(error, { slot: flawsBox });
    } finally {
      button.disabled = false;
    }
  }

  /** Reads the container. Only the last read counts, and none once the part is closed. */
  async function read() {
    latest += 1;
    const mine = latest;
    try {
      const detail = await view.api.get(path);
      if (mine !== latest) return;
      const check = h('button', { class: 'btn small', type: 'button' }, 'Check for known flaws');
      check.addEventListener('click', () => checkFlaws(detail, check));
      fill(flawsBox);
      fill(more, rowsList(containerRows(detail)), h('div', { class: 'btns' }, check), flawsBox);
    } catch (error) {
      if (mine !== latest) return;
      if (error?.id === NO_CONTAINER) fill(more, h('p', { class: 'muted' }, 'The service is stopped, so it has no container now.'));
      else {
        fill(more);
        view.problem(error, { slot: more });
      }
    }
  }

  return {
    read,
    close() {
      latest += 1;
      fill(more);
      fill(flawsBox);
    },
  };
}
