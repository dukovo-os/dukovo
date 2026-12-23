// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Images (/containers/images): the images of the person's own or of the
// machine's, with pull, run, remove and the check for known flaws, the disk
// they take and the signature rules a pull follows. `image flaws` is asked
// for one image at a time, so what a check found is kept in this browser.

import {
  busy, fill, h, icon,
} from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { bytesWords, counted } from '../../lib/size-words.js';
import { runSteps } from '../../lib/steps.js';
import { keep, recall } from '../../lib/store.js';
import {
  countPills, countsOf, countWords, listAge, showFlaws,
} from './flaws.js';
import { actionId, imageWords, secondsOf } from './model.js';
import { ownedPage } from './owned.js';
import { imageHint } from './run-model.js';

const KEPT = 'containers.flaws';

const hexOf = (id) => String(id).replace(/^sha256:/, '');
const nameOf = (image) => image.names[0] ?? '(no name)';

/** The rules of `trust` as `[where, what]`. */
function ruleWords(rule) {
  // A rule for a whole kind of place that is no registry has no scope.
  const where = rule.scope === 'default' || rule.scope.startsWith('*') ? 'Any registry'
    : rule.scope || `Anything from ${rule.transport}`;
  // Podman writes N/A for a rule whose key it cannot name.
  const named = rule.keys.filter((key) => key !== 'N/A');
  const keys = named.length > 0 ? ` ${named.join(', ')}` : '';
  const signed = { sigstoreSigned: 'Signed by sigstore key', signed: 'Signed by GPG key' }[rule.type];
  const what = { accept: 'Accept any image', reject: 'Refuse every image' }[rule.type];
  return [where, what ?? `${signed ?? `Signed (${rule.type})`}${keys}`];
}

export async function show(view) {
  let again;

  /** Asks for a full name and pulls it. */
  function pull(owner) {
    const input = h('input', {
      id: 'ct-pull', class: 'input mono', type: 'text', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', autofocus: true, 'aria-describedby': 'ct-pull-hint',
    });
    const hint = h('span', { id: 'ct-pull-hint', class: 'hint', role: 'status' });
    const say = () => { hint.textContent = imageHint(input.value) || 'A full name, such as docker.io/library/nginx:1.29.3.'; };
    input.addEventListener('input', say);
    say();
    const args = () => ({ image: input.value.trim() });
    openFormDialog(view, {
      title: 'Pull an image',
      lead: [owner.admin ? 'Fetches an image into the machine\'s store.' : 'Fetches an image into your own store.'],
      fields: [h('div', { class: 'field' }, h('label', { for: 'ct-pull' }, 'Image'), input, hint)],
      label: 'Pull',
      command: () => (input.value.trim() === '' ? null : { action: actionId(owner, 'pull'), args: args() }),
      async submit(button, slot) {
        const result = await view.api.run(actionId(owner, 'pull'), args(), {
          button, where: { slot, fields: { image: input } }, words: { unlock: `pull ${args().image}`, running: `Pulling ${args().image}` },
        });
        return result.ok;
      },
    });
  }

  async function run(owner, image) {
    const { openRun } = await import('./run.js');
    openRun(view, { owner, image: image.names[0] ?? hexOf(image.id) });
  }

  function remove(owner, image) {
    const name = nameOf(image);
    const force = image.containers > 0 && h('input', { id: 'ct-image-force', type: 'checkbox' });
    const args = () => ({ id: hexOf(image.id), ...(force && force.checked ? { force: true } : {}) });
    openFormDialog(view, {
      title: `Remove ${imageWords(name)}?`,
      icon: 'warn',
      lead: [`${name} is removed from the store. It can be pulled again.`,
        image.containers > 0 && (image.containers === 1 ? '1 container uses it, so it is not removed unless that container is too.' : `${counted(image.containers, 'container')} use it, so it is not removed unless they are too.`)].filter(Boolean),
      fields: force ? [h('label', { class: 'check', for: force.id }, force, 'Also remove the containers that use it')] : [],
      label: 'Remove the image',
      danger: true,
      command: () => ({ action: actionId(owner, 'image-remove'), args: args() }),
      async submit(button, slot) {
        const result = await view.api.run(actionId(owner, 'image-remove'), args(), {
          button, where: { slot }, words: { unlock: `remove ${name}`, running: `Removing ${name}`, done: `${name} is removed.` },
        });
        return result.ok;
      },
    });
  }

  function prune(owner) {
    const all = h('input', { id: 'ct-prune-all', type: 'checkbox' });
    const args = () => (all.checked ? { all: true } : {});
    openFormDialog(view, {
      title: 'Remove unused images?',
      icon: 'warn',
      lead: ['Removes the images that have no name and that no container uses.'],
      fields: [h('label', { class: 'check', for: all.id }, all, 'Also remove every other image that no container uses')],
      label: 'Remove them',
      danger: true,
      command: () => ({ action: actionId(owner, 'image-prune'), args: args() }),
      async submit(button, slot) {
        const result = await view.api.run(actionId(owner, 'image-prune'), args(), {
          button, where: { slot }, words: { unlock: 'remove unused images', running: 'Removing unused images' },
        });
        return result.ok;
      },
    });
  }

  const report = (owner, image) => view.api.get(`${owner.base}/image/${hexOf(image.id)}/flaws`);
  const keyOf = (owner, image) => `${owner.key}:${hexOf(image.id)}`;

  /**
   * Fetches the advisories, checks the image and keeps what was found. What
   * a check found is kept and said also when the dialog was closed over it,
   * since its task runs on.
   */
  async function check(owner, image) {
    const name = nameOf(image);
    const args = { id: hexOf(image.id) };
    await openFormDialog(view, {
      title: `Check ${imageWords(name)} for known flaws`,
      icon: 'security',
      lead: ['Looks up the packages of this image in a list of advisories. The first time, fetching the list may take up to 1 GB.'],
      label: 'Check now',
      command: { action: actionId(owner, 'image-check'), args },
      submit: (button, slot) => busy([button], async () => {
        const steps = runSteps(view, [{
          title: 'Fetch the advisories and check the image',
          action: actionId(owner, 'image-check'),
          args,
          wait: 'task',
          words: { unlock: `check ${name}`, running: `Checking ${name}`, done: `${name} is checked.` },
        }]);
        fill(slot, steps.element);
        if (!(await steps.finished).done) return false;
        let found;
        try {
          found = await report(owner, image);
        } catch (error) {
          view.problem(error, { slot: slot.isConnected ? slot : view.slot });
          return false;
        }
        if (view.signal.aborted) return false;
        const counts = countsOf(found);
        const list = { made: found.osv?.made, not_fetched: found.osv?.not_fetched ?? null };
        keep(KEPT, { ...recall(KEPT, {}), [keyOf(owner, image)]: { counts, list, at: Math.floor(Date.now() / 1000) } });
        view.notice(`${name}: ${countWords(counts)}.`, { kind: 'ok' });
        again();
        return true;
      }),
    });
  }

  async function list(owner, image) {
    try {
      showFlaws(nameOf(image), await report(owner, image));
    } catch (error) {
      view.problem(error);
    }
  }

  /** The cell Known flaws of `image`. */
  function flawCell(owner, image, kept) {
    const found = kept[keyOf(owner, image)];
    const id = hexOf(image.id).slice(0, 12);
    const link = (words, action, suffix) => h('button', {
      id: `ct-${suffix}-${id}`, class: 'btn link small', type: 'button', 'aria-label': `${words}: ${nameOf(image)}`, onclick: () => action(owner, image),
    }, words);
    if (!found) return link('Check now', check, 'check');
    return h('div', { class: 'ct-flaws' },
      countPills(found.counts),
      Object.keys(found.counts).length === 0 && h('span', { class: 'small muted' }, ` ${listAge(view, found.list)}`),
      h('span', { class: 'small muted' }, ` checked ${view.time.when(found.at)} `),
      Object.keys(found.counts).length > 0 && link('List', list, 'list'),
      ' ',
      link('Check again', check, 'check'));
  }

  function imagesTable(owner, images) {
    if (images.length === 0) {
      return h('p', { class: 'muted' }, 'There is no image yet. Pull one, or run a container and its image is fetched.');
    }
    const kept = recall(KEPT, {});
    return h('div', { class: 'tbl-box' }, h('table', { class: 'tbl stack' },
      h('thead', {}, h('tr', {},
        ['Image', 'ID', 'Size', 'Made', 'Used by', 'Known flaws'].map((title) => h('th', { scope: 'col', class: title === 'Size' || title === 'Used by' ? 'num' : null }, title)),
        h('th', { scope: 'col' }, h('span', { class: 'sr-only' }, 'Actions')))),
      h('tbody', {}, images.map((image) => {
        const made = secondsOf(image.created);
        const name = nameOf(image);
        const id = hexOf(image.id).slice(0, 12);
        return h('tr', {},
          h('td', { 'data-label': 'Image', class: 'mono' }, name,
            image.names.slice(1).map((other) => h('small', { class: 'muted ct-more-name' }, other))),
          h('td', { 'data-label': 'ID', class: 'mono' }, hexOf(image.id).slice(0, 8)),
          h('td', { 'data-label': 'Size', class: 'num' }, bytesWords(image.size)),
          h('td', { 'data-label': 'Made', title: made ? view.time.full(made) : null }, made ? view.time.when(made) : 'Not known'),
          h('td', { 'data-label': 'Used by', class: 'num' }, String(image.containers)),
          h('td', { 'data-label': 'Known flaws' }, flawCell(owner, image, kept)),
          h('td', { class: 'end' }, h('div', { class: 'btns' },
            h('button', {
              id: `ct-run-${id}`, class: 'btn small', type: 'button', 'aria-label': `Run ${name}`, onclick: () => run(owner, image),
            }, 'Run'),
            h('button', {
              id: `ct-remove-${id}`, class: 'btn small danger', type: 'button', 'aria-label': `Remove ${name}`, onclick: () => remove(owner, image),
            }, 'Remove'))));
      }))));
  }

  function diskCard(owner, usage) {
    if (!usage) return null;
    const total = (type) => usage.totals.find((one) => one.type === type);
    const rows = [['Images', total('Images')], ['Containers', total('Containers')], ['Volumes', total('Local Volumes')]]
      .filter(([, one]) => one)
      .map(([label, one]) => [h('dt', {}, label), h('dd', {}, bytesWords(one.size),
        label === 'Images' && one.reclaimable > 0 && `, ${bytesWords(one.reclaimable)} of it unused`)]);
    return h('section', { class: 'card', 'aria-labelledby': 'ct-disk-h' },
      h('h2', { id: 'ct-disk-h' }, 'Disk use'),
      h('dl', { class: 'rows' }, rows),
      h('div', { class: 'btns' }, h('button', {
        id: 'ct-prune', class: 'btn small', type: 'button', onclick: () => prune(owner),
      }, 'Remove unused images')));
  }

  function trustCard(rules) {
    if (!rules) return null;
    return h('section', { class: 'card', 'aria-labelledby': 'ct-trust-h' },
      h('h2', { id: 'ct-trust-h' }, 'Signature rules'),
      h('dl', { class: 'rows' }, rules.map(ruleWords).map(([where, what]) => [h('dt', {}, where), h('dd', {}, what)])),
      h('p', { class: 'small muted' }, 'Changed with ', h('code', { class: 'mono' }, 'podman image trust set'), '; see Containers in the handbook.'));
  }

  again = await ownedPage(view, {
    title: 'Images',
    plural: 'images',
    buttons: (current) => [h('button', { class: 'btn default', type: 'button', onclick: () => pull(current()) }, icon('plus'), 'Pull an image')],
    reads: ['/images'],
    extras: ['/usage', '/trust'],
    kept: () => recall(KEPT, {}),
    draw: (owner, [images, usage, trust]) => [
      imagesTable(owner, images),
      h('div', { class: 'cards' }, diskCard(owner, usage), trustCard(trust)),
    ],
  });
}
