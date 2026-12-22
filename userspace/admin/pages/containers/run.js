// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Run a container (design 4.4): the dialog that the list, the Images page and
// a container's "Run another like this" open. It sends one spec to `containers
// run`, or for one of the machine's that starts at boot to `service add
// --container`, and shows the steps in place of the form until they end. It
// checks nothing the server decides: a refusal of the spec goes under the
// field its words are about. run-model.js makes the spec, run-form.js holds
// the fields and run-service.js the service's half.

import {
  fill, h, icon, sheet,
} from '../../dom.js';
import { runSteps } from '../../lib/steps.js';
import { head, openModal } from '../../shell/dialogs.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { actionId, addressOf, OWNERS } from './model.js';
import { makeRunForm } from './run-form.js';
import {
  emptyForm, fieldOf, formLike, secretsOf, specOf, suggestedName,
} from './run-model.js';
import { makeServiceBox, serviceSteps } from './run-service.js';

/** How long after the last key the command shown is made again. */
const TYPING_MS = 400;

/**
 * The form to open with: that of another container like `like` (what
 * `inspect` answered, or the container's name), else one for `image`.
 */
async function initialForm(view, owner, like, image) {
  if (!like) return { ...emptyForm(owner.key), image: image ?? '', name: suggestedName(image ?? '') };
  const name = typeof like === 'string' ? like : like.name;
  const path = `${owner.base}/container/${encodeURIComponent(name)}`;
  const detail = typeof like === 'string' ? await view.api.get(path) : like;
  // The values are not in `inspect`; they are asked of `env`, which keeps back a secret's.
  const env = await view.api.post(`${path}/env`, {});
  return formLike(owner.key, detail, env);
}

/**
 * Opens the dialog for a container of `owner` (`OWNERS.mine` or
 * `OWNERS.machine`). `like` fills it from another container, `image` with an
 * image. Resolves when it closes.
 */
export async function openRun(view, { owner: asked = OWNERS.mine, like = null, image = null } = {}) {
  let owner = asked;
  if (owner.admin && !(await askToUnlock(view.session, 'run a container of the machine\'s'))) {
    // Its values can be read only unlocked; with nothing to copy, the person's own is offered.
    if (like) return;
    owner = OWNERS.mine;
  }
  let initial;
  try {
    initial = await initialForm(view, owner, like, image);
  } catch (error) {
    view.problem(error);
    return;
  }
  await sheet('/pages/containers/ct-forms.css');
  if (view.signal.aborted) return;
  await dialogFor(view, owner, initial, like);
}

function dialogFor(view, first, initial, like) {
  let owner = first;
  let timer = null;
  let loaded = 0;
  let working = false;

  const confirm = h('button', { class: 'btn default', type: 'submit' }, 'Run it');
  const cancel = h('button', { class: 'btn', type: 'button' }, 'Cancel');
  const close = h('button', { class: 'btn small', type: 'button', 'aria-label': 'Close' }, icon('x'));
  const showButton = h('button', {
    class: 'btn link ct-show', type: 'button', 'aria-expanded': String(view.prefs.commands === 'shown'),
  }, 'Show command');
  const commands = h('div', { class: 'ct-commands', hidden: view.prefs.commands !== 'shown' });
  const problems = h('div', {});
  const progress = h('div', { class: 'ct-progress', hidden: true });

  const service = makeServiceBox(view, { read: () => form.read(), changed: () => changed() });
  const form = makeRunForm(view, initial, {
    admin: view.session.admin === true,
    owner: () => owner,
    service: service.element,
    async chooseOwner(key) {
      const next = OWNERS[key];
      if (next.admin && !(await askToUnlock(view.session, 'run a container of the machine\'s'))) return owner.key;
      owner = next;
      offer();
      return key;
    },
    onInput: () => changed(),
  });
  const lead = like && like.health
    ? h('p', { class: 'small muted' }, 'The health check does not come over: give it again.')
    : null;

  // The images and networks of the owner, to choose from. Without them the fields take any name.
  async function offer() {
    loaded += 1;
    const mine = loaded;
    if (owner.admin && !isUnlocked()) return;
    const soft = (path) => view.api.get(`${owner.base}${path}`).catch(() => []);
    const [images, networks] = await Promise.all([soft('/images'), soft('/networks')]);
    if (mine === loaded && !view.signal.aborted) form.offer(images.flatMap((one) => one.names), networks.map((one) => one.name));
  }

  function drawCommands() {
    if (commands.hidden) return;
    const state = form.read();
    if (state.image.trim() === '' || (state.service && state.name.trim() === '')) {
      fill(commands, h('p', { class: 'muted small' }, 'The command shows once there is an image.'));
    } else if (state.service) {
      fill(commands, h('h3', {}, 'This runs'), serviceSteps(state, service.outbound()).map((step) => view.api.panel(step.action, step.args)));
    } else {
      // No secret goes to the call that makes the panel: the command reads them from its input.
      fill(commands, h('h3', {}, 'This runs'), view.api.panel(actionId(owner, 'run'), { spec: JSON.stringify(specOf(state)) }),
        secretsOf(state) !== null && h('p', { class: 'small muted' }, 'The secret values are not shown: the command reads them from its standard input.'));
    }
  }

  function changed() {
    const state = form.read();
    confirm.textContent = state.service ? 'Make the service and start it' : 'Run it';
    if (state.service) service.ask();
    clearTimeout(timer);
    timer = setTimeout(drawCommands, TYPING_MS);
  }

  const body = h('div', { class: 'dialog-body' }, lead, form.element, problems, commands, progress);
  const dialog = h('dialog', { class: 'dialog ct-run', 'aria-labelledby': 'ct-run-h' });
  const title = head('ct-run-h', 'plus', 'Run a container');
  title.append(close);
  const foot = h('div', { class: 'dialog-foot' }, showButton, cancel, confirm);
  const element = h('form', { method: 'dialog', novalidate: true }, title, body, foot);
  dialog.append(element);

  /** Shows the form again, or the steps in its place. */
  function showSteps(on) {
    form.element.hidden = on;
    if (lead) lead.hidden = on;
    progress.hidden = !on;
    showButton.hidden = on;
    confirm.hidden = on;
    confirm.disabled = on;
    cancel.textContent = on ? 'Close' : 'Cancel';
  }

  /** A refusal of the first step: back to the form, under its field where the words tell which. */
  function refuse(error) {
    showSteps(false);
    fill(progress);
    const inputs = form.inputs();
    const about = inputs[fieldOf(error)];
    view.problem(error, { slot: problems, fields: about ? { [error.field]: about } : {} });
    // The button that had the focus was away while the steps stood.
    if (!about) confirm.focus();
  }

  /** What stands under the steps once they have ended. */
  function ended(outcome, state) {
    const name = state.name.trim();
    const to = (href, words) => h('a', { class: 'btn default', href }, words);
    if (outcome.done) {
      const link = state.service ? to(`/services/${encodeURIComponent(name)}`, `Open ${name}`)
        : name === '' ? to('/containers', 'Open Containers') : to(addressOf(owner, name), `Open ${name}`);
      progress.append(h('p', { role: 'status' }, state.service ? `${name} is made, started and starts at boot.` : `${name || 'The container'} is running.`),
        h('div', { class: 'btns' }, link));
      link.focus();
      return;
    }
    const back = outcome.failed === 0 && h('button', { class: 'btn', type: 'button' }, 'Back to the form');
    if (back) {
      back.addEventListener('click', () => {
        showSteps(false);
        fill(progress);
        confirm.focus();
      });
    }
    progress.append(h('div', { class: 'btns' }, back,
      state.service && outcome.failed > 0 && to(`/services/${encodeURIComponent(name)}`, `Open the service ${name}`)));
  }

  async function go() {
    if (working) return;
    working = true;
    fill(problems);
    const state = form.read();
    let steps;
    if (state.service) {
      steps = serviceSteps(state, service.outbound());
    } else {
      const secrets = secretsOf(state);
      const label = state.name.trim() || state.image.trim();
      steps = [{
        title: `Run ${label}`,
        action: actionId(owner, 'run'),
        args: { spec: JSON.stringify(specOf(state)), ...(secrets === null ? {} : { secrets }) },
        wait: 'task',
        words: {
          unlock: `run ${label}`, running: `Starting ${label}`, done: `${label} is running.`, failed: `${label} did not run`, stands: 'Nothing was kept: a run that fails leaves neither the container nor its secrets.',
        },
      }];
    }
    // The first step's refusal of the spec belongs under a field, which the list of steps cannot do.
    let answered = null;
    let sent = 0;
    const watched = Object.create(view, {
      api: {
        value: {
          ...view.api,
          async run(...call) {
            const result = await view.api.run(...call);
            if (sent === 0) answered = result;
            sent += 1;
            return result;
          },
        },
      },
    });
    showSteps(true);
    const run = runSteps(watched, steps);
    fill(progress, run.element);
    cancel.focus();
    const outcome = await run.finished;
    working = false;
    if (outcome.left || !dialog.open) return;
    if (outcome.done) form.clearSecrets();
    if (outcome.failed === 0 && answered?.error?.id === 'ADM-125') refuse(answered.error);
    else ended(outcome, state);
  }

  element.addEventListener('submit', (event) => {
    event.preventDefault();
    go();
  });
  element.addEventListener('input', () => changed());
  showButton.addEventListener('click', () => {
    commands.hidden = !commands.hidden;
    showButton.setAttribute('aria-expanded', String(!commands.hidden));
    drawCommands();
  });
  for (const button of [cancel, close]) button.addEventListener('click', () => dialog.close('close'));
  view.signal.addEventListener('abort', () => dialog.close('close'), { once: true });

  offer();
  changed();
  return openModal(dialog).then(() => clearTimeout(timer));
}
