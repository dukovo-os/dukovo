// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Run a container (design 4.4): the dialog that the list, the Images page and
// a container's "Run another like this" open. It sends one spec to `containers
// run`, or for one of the machine's that starts at boot to `service add
// --container`, and shows the steps in place of the form until they end. It
// checks nothing the server decides: a refusal of the spec goes under the
// field its words are about. A step that fails after the dialog was closed is
// said in a notice. run-model.js makes the spec, run-form.js holds the fields
// and run-service.js the service's half.

import { ApiError } from '../../api.js';
import {
  asSentence, fill, h, icon, sheet,
} from '../../dom.js';
import { runSteps } from '../../lib/steps.js';
import { head, openModal } from '../../shell/dialogs.js';
import { askToUnlock, isUnlocked } from '../../unlock.js';
import { actionId, addressOf, OWNERS } from './model.js';
import { makeRunForm } from './run-form.js';
import {
  emptyForm, fieldOf, formLike, notCopied, secretsOf, secretToGive, specOf, suggestedName,
} from './run-model.js';
import { makeServiceBox, serviceSteps } from './run-service.js';

/** How long after the last key the command shown is made again. */
const TYPING_MS = 400;

/**
 * The form to open with: that of another container like `like` (what
 * `inspect` answered, or the container's name), else one for `image`. Gives
 * `{form, left}`, `left` naming what of `like` the form cannot give.
 */
async function initialForm(view, owner, like, image) {
  if (!like) return { form: { ...emptyForm(owner.key), image: image ?? '', name: suggestedName(image ?? '') }, left: [] };
  const name = typeof like === 'string' ? like : like.name;
  const path = `${owner.base}/container/${encodeURIComponent(name)}`;
  const detail = typeof like === 'string' ? await view.api.get(path) : like;
  // The values are not in `inspect`; they are asked of `env`, which keeps back a secret's.
  const env = await view.api.post(`${path}/env`, {});
  return { form: formLike(owner.key, detail, env), left: notCopied(detail) };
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
  await dialogFor(view, owner, initial);
}

function dialogFor(view, first, { form: initial, left }) {
  // The values of another container's secrets are not read, so each is typed again.
  const secrets = initial.environment.filter((row) => row.secret).map((row) => row.name);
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
  const notes = [
    left.length > 0 && [h('p', {}, 'These do not come over. Where the image sets its own, the new one has that.'),
      h('ul', {}, left.map((one) => h('li', {}, one)))],
    secrets.length > 0 && h('p', {}, `The values of the secrets do not come over: give ${secrets.join(', ')} again.`),
  ].filter(Boolean);
  const lead = notes.length > 0 ? h('div', { class: 'small muted' }, notes) : null;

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

  const body = h('div', { class: 'dialog-body' }, problems, lead, form.element, commands, progress);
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

  /** Back to the form from a refusal of the first step, with its words under the field they are about. Gives whether there is one. */
  function backToForm(error) {
    showSteps(false);
    fill(progress);
    const about = form.inputs()[fieldOf(error)];
    if (about) {
      const { title, detail, fix } = error;
      view.problem(new ApiError({
        id: 'ADM-125', title, detail, fix, status: 400, field: 'spec',
      }), { fields: { spec: about } });
    } else {
      // The button that had the focus was away while the steps stood.
      confirm.focus();
    }
    return Boolean(about);
  }

  /** What stands under the steps once they have ended. `refused` is why the first one failed. */
  function ended(outcome, state, refused) {
    const name = state.name.trim();
    const to = (href, words) => h('a', { class: 'btn default', href }, words);
    if (outcome.done) {
      const link = state.service ? to(`/services/${encodeURIComponent(name)}`, `Open ${name}`)
        : name === '' ? to('/containers', 'Open Containers') : to(addressOf(owner, name), `Open ${name}`);
      progress.append(h('p', { role: 'status' }, state.service ? `${name} is made, started and starts at boot.` : `${name || 'The container'} was started.`),
        h('div', { class: 'btns' }, link));
      link.focus();
      return;
    }
    const back = outcome.failed === 0 && h('button', { class: 'btn', type: 'button' }, 'Back to the form');
    if (back) {
      back.addEventListener('click', () => {
        // The words stay above the form: the steps that said them go.
        if (refused) {
          fill(problems, h('div', { class: 'banner warn', role: 'status' }, h('p', {}, `${asSentence(refused.title)} ${refused.detail ?? ''}`.trim())));
        }
        backToForm(refused);
      });
    }
    progress.append(h('div', { class: 'btns' }, back,
      state.service && outcome.failed > 0 && to(`/services/${encodeURIComponent(name)}`, `Open the service ${name}`)));
  }

  /** Says what became of steps that nobody is looking at any more. A task is told by Tasks. */
  function tell(outcome, state, steps, { refused, task }) {
    const name = state.name.trim();
    if (!state.service) {
      if (outcome.left || task !== undefined || outcome.unknown) return;
      view.notice(`${steps[0].words.failed}. ${refused ? asSentence(refused.title) : 'Nothing was run.'}`, { kind: 'warn' });
      return;
    }
    const open = { label: 'Open the service', run: () => view.go(`/services/${encodeURIComponent(name)}`) };
    if (outcome.left) {
      view.notice(`The page was left before ${name} was made, started and set to start at boot. Look at the service.`, { kind: 'warn', action: open });
      return;
    }
    const { title, words } = steps[outcome.failed];
    const stands = outcome.unknown ? 'Whether it ran is not known: look at the service.' : words.stands;
    view.notice(`${title} did not work. ${stands}`, { kind: 'warn', ...(outcome.failed > 0 || outcome.unknown ? { action: open } : {}) });
  }

  async function go() {
    if (working) return;
    fill(problems);
    const state = form.read();
    const missing = secretToGive(state, secrets);
    if (missing !== null) {
      fill(problems, h('div', { class: 'banner warn', role: 'alert' }, h('p', {}, `Give the value of the secret ${missing}. It was not copied.`)));
      form.secretInput(missing)?.focus();
      return;
    }
    working = true;
    let steps;
    if (state.service) {
      steps = serviceSteps(state, service.outbound());
    } else {
      const typed = secretsOf(state);
      const label = state.name.trim() || state.image.trim();
      steps = [{
        title: `Run ${label}`,
        action: actionId(owner, 'run'),
        args: { spec: JSON.stringify(specOf(state)), ...(typed === null ? {} : { secrets: typed }) },
        wait: 'task',
        words: {
          unlock: `run ${label}`, running: `Starting ${label}`, done: `${label} was started.`, failed: `${label} did not run`, stands: 'Nothing was kept: a run that fails leaves neither the container nor its secrets.',
        },
      }];
    }
    // The first step's refusal of the spec belongs under a field, which the list of steps cannot do.
    let answered = null;
    let failure = null;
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
      // The steps say a task's failure through this.
      problem: {
        value(error, where) {
          failure = error;
          view.problem(error, where);
        },
      },
    });
    showSteps(true);
    const run = runSteps(watched, steps);
    fill(progress, run.element);
    cancel.focus();
    const outcome = await run.finished;
    working = false;
    const refused = failure ?? answered?.error ?? null;
    if (!dialog.open) {
      if (!outcome.done) tell(outcome, state, steps, { refused, task: answered?.task });
      return;
    }
    if (outcome.left) return;
    if (outcome.done) form.clearSecrets();
    if (outcome.failed === 0 && answered?.error?.id === 'ADM-125') {
      if (!backToForm(answered.error)) view.problem(answered.error, { slot: problems });
    } else {
      ended(outcome, state, outcome.failed === 0 && !outcome.unknown ? refused : null);
    }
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
