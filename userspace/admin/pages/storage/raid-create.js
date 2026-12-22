// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialog that creates a RAID volume: the bays on the drawing, then the
// levels those disks make, as the controller's own rules give them
// (`storage.raid-levels`), the size and the name, the fast or full start and,
// folded away, the stripe and the cache. Read when Create is first pressed.

import { fill, h, icon, uniqueId } from '../../dom.js';
import { openFormDialog } from '../../lib/form-dialog.js';
import { bytesWords } from '../../lib/size-words.js';
import {
  chosenWords, createArgs, levelNote, lossWords, offersOf, preselect, sizeParts, stripeChoices, survivesWords,
} from './create-model.js';
import { bayWords, entryOf } from './raid-actions-model.js';
import { bayGroups, controllersOf, levelWords } from './raid-model.js';

const step = (number, title) => h('h3', { class: 'sto-step' }, h('span', { class: 'sto-num', 'aria-hidden': 'true' }, String(number)), title);

/** Two radio cards, the first chosen. */
function startChoice() {
  const group = uniqueId('sto-start');
  const cards = [['fast', 'Fast', 'Usable at once. The controller fills the parity in the background, and the volume is a little slower until then.'],
    ['full', 'Full', 'Writes every block first, which takes hours on large disks, and checks each disk as it goes. The volume is usable after.']]
    .map(([value, label, words], at) => {
      const input = h('input', { type: 'radio', name: group, value, checked: at === 0 });
      return { input, value, element: h('label', { class: 'radio-card' }, input, h('span', {}, h('b', {}, label), h('br'), h('small', { class: 'hint' }, words))) };
    });
  return {
    element: h('fieldset', { class: 'choices' }, h('legend', {}, 'Start'), cards.map((card) => card.element)),
    value: () => cards.find((card) => card.input.checked)?.value ?? 'fast',
  };
}

function select(label, choices) {
  const id = uniqueId('sto-create');
  const input = h('select', { id, class: 'input' });
  const offer = (now) => {
    fill(input, now.map(([value, words]) => h('option', { value }, words)));
    input.value = now[0][0];
  };
  offer(choices);
  return { input, offer, element: h('div', { class: 'field' }, h('label', { for: id }, label), input) };
}

/**
 * Opens the dialog on controller `entry` with the disks `ids` chosen, and
 * resolves with whether a volume was made.
 */
export function openCreate(actions, entry, ids = []) {
  const { view } = actions;
  const all = controllersOf(actions.data().raid);
  let current = entry;
  const picked = new Set(ids);
  let level = null;
  // The level the person picked, chosen again when the bays or the stripe change.
  let wanted = null;
  let offers = { offered: [], refused: [] };
  let spans = null;
  let asked = 0;
  let confirm = null;

  const controllerPick = all.length > 1 ? select('Controller', all.map((one) => [String(one.n), one.controller?.model || `Controller ${one.n}`])) : null;
  if (controllerPick) controllerPick.input.value = String(entry.n);
  const drawing = h('div', { class: 'sto-chassis' });
  const said = h('p', { class: 'small', role: 'status' });
  const levels = h('div', { class: 'sto-levels' });
  const why = h('div', {});
  const spansBox = h('div', {});
  const nameId = uniqueId('sto-name');
  const name = h('input', { id: nameId, class: 'input', type: 'text', maxlength: '15', autocomplete: 'off', spellcheck: 'false', 'aria-describedby': `${nameId}-hint` });
  const sizeId = uniqueId('sto-size');
  const size = h('input', { id: sizeId, class: 'input', type: 'text', inputmode: 'decimal', autocomplete: 'off', 'aria-describedby': `${sizeId}-hint` });
  const unit = h('span', {});
  const sizeHint = h('span', { id: `${sizeId}-hint`, class: 'hint' });
  const start = startChoice();
  const stripe = select('Stripe size', stripeChoices(entry.controller));
  const write = select('Writes', [['', 'Held in the cache first (write back)'], ['through', 'Straight to disk (write through)']]);
  const read = select('Reads', [['', 'Read ahead'], ['none', 'No reading ahead']]);
  const loss = h('p', { class: 'small muted' });

  const chosen = () => (current.disks ?? []).filter((disk) => picked.has(disk.id)).sort((a, b) => (a.index ?? -1) - (b.index ?? -1) || a.slot - b.slot);
  const shapeNow = () => {
    const offer = offers.offered.find((one) => one.level === level);
    return offer ? offer.shapes.find((one) => one.spans === spans) ?? offer.shapes[0] : null;
  };
  const choice = () => ({
    level, spans: offers.offered.find((one) => one.level === level)?.shapes.length > 1 ? spans : null, usable: shapeNow()?.usable,
    name: name.value, size: size.value, start: start.value(),
    stripe: stripe.input.value || null, write: write.input.value || null, read: read.input.value || null,
  });

  function drawBays() {
    const { groups } = bayGroups(current);
    fill(drawing, groups.map((group) => {
      const row = h('ul', { class: 'sto-bays', 'aria-label': group.title ?? 'Drive bays' }, group.bays.map((bay) => {
        const on = picked.has(bay.id);
        const button = bay.ready ? h('button', { class: 'sto-pick', type: 'button', 'data-key': `pick-${bay.id}`, 'aria-pressed': String(on), 'aria-label': `${bay.label}${on ? '. Chosen' : ''}` }) : null;
        button?.addEventListener('click', () => {
          if (picked.has(bay.id)) picked.delete(bay.id);
          else picked.add(bay.id);
          drawBays();
          drawing.querySelector(`[data-key="pick-${bay.id}"]`)?.focus();
          readLevels();
        });
        return h('li', { class: `bay ${bay.kind}${on ? ' picked' : ''}${bay.ready || bay.empty ? '' : ' unfit'}`, 'data-bay': bay.name },
          h('b', {}, bay.name), h('span', { class: 'word' }, on ? 'Chosen' : bay.volume ? `In ${bay.volume}` : bay.word), bay.size && h('span', { class: 'sub' }, bay.size), button);
      }));
      row.style.setProperty('--bays', String(group.bays.length));
      return row;
    }));
    const words = chosenWords(chosen());
    fill(said, h('b', {}, words.lead), ' ', words.words);
    loss.textContent = lossWords(chosen());
  }

  function drawSize() {
    const shape = shapeNow();
    size.disabled = !shape;
    if (!shape) {
      size.value = '';
      unit.textContent = '';
      sizeHint.textContent = 'Choose a level first.';
      return;
    }
    const parts = sizeParts(shape.usable);
    size.value = parts.number;
    unit.textContent = parts.unit;
    sizeHint.textContent = `Up to ${parts.number} ${parts.unit}. What is left stays unused.`;
  }

  function drawConfirm() {
    if (confirm) {
      confirm.disabled = !shapeNow();
      confirm.textContent = name.value.trim() ? `Create ${name.value.trim()}` : 'Create the volume';
    }
  }

  function drawSpans() {
    const offer = offers.offered.find((one) => one.level === level);
    spans = offer?.shapes[0]?.spans ?? null;
    if (!offer || offer.shapes.length < 2) {
      fill(spansBox);
      return;
    }
    const pick = select('Sets the disks are split into', offer.shapes.map((one) => [String(one.spans), `${one.spans} sets, ${bytesWords(one.usable)} usable`]));
    pick.input.addEventListener('change', () => {
      spans = Number(pick.input.value);
      drawSize();
    });
    fill(spansBox, pick.element);
  }

  function drawLevels() {
    const group = uniqueId('sto-level');
    fill(levels, offers.offered.length > 0 && h('fieldset', { class: 'choices' },
      h('legend', { class: 'sr-only' }, 'RAID level, with what it holds and how many disks it survives'),
      h('div', { class: 'sto-level-head', 'aria-hidden': 'true' }, h('span', {}, 'Level'), h('span', {}, 'Usable'), h('span', {}, 'Survives')),
      offers.offered.map((offer) => {
        const shape = offer.shapes[0];
        const survives = survivesWords(offer.level, shape.survives);
        const input = h('input', { type: 'radio', name: group, value: offer.level, checked: offer.level === level });
        const card = h('label', { class: `radio-card sto-level${offer.level === level ? ' on' : ''}` }, input,
          h('span', {}, h('b', {}, levelWords(offer.level)), h('br'), h('small', { class: 'hint' }, levelNote(offer.level))),
          h('span', {}, bytesWords(shape.usable)),
          h('span', { class: survives.tone }, survives.words));
        input.addEventListener('change', () => {
          level = offer.level;
          wanted = level;
          for (const one of levels.querySelectorAll('label.sto-level')) one.classList.toggle('on', one === card);
          drawSpans();
          drawSize();
          drawConfirm();
        });
        return card;
      })));
    fill(why, offers.refused.map((words) => h('p', { class: 'small muted' }, words)));
    drawSpans();
    drawSize();
    drawConfirm();
  }

  async function readLevels() {
    const mine = (asked += 1);
    const disks = chosen();
    offers = { offered: [], refused: [] };
    level = null;
    // Nothing of the last disks' answer stays while the next is on its way.
    drawLevels();
    if (disks.length === 0) return;
    fill(levels, h('p', { class: 'small muted', role: 'status' }, 'Working out the levels…'));
    const query = new URLSearchParams({ bays: bayWords(current, disks), ...(stripe.input.value ? { stripe: stripe.input.value } : {}) });
    try {
      const answer = await view.api.get(`/api/1/storage/raid/${current.n}/levels?${query}`);
      if (mine !== asked) return;
      offers = offersOf(answer);
      level = preselect(offers.offered, wanted);
      drawLevels();
    } catch (error) {
      if (mine !== asked || error?.name === 'AbortError') return;
      fill(levels, h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, [error.title, error.detail].filter(Boolean).join(': '))));
    }
  }

  name.addEventListener('input', drawConfirm);
  stripe.input.addEventListener('change', readLevels);
  controllerPick?.input.addEventListener('change', () => {
    current = entryOf(actions.data().raid, Number(controllerPick.input.value)) ?? current;
    picked.clear();
    stripe.offer(stripeChoices(current.controller));
    drawBays();
    readLevels();
  });

  const opened = openFormDialog(view, {
    title: 'Create a RAID volume',
    icon: 'storage',
    wide: true,
    lead: `${controllerPick ? '' : `On the ${entry.controller?.model || 'RAID controller'}. `}The controller builds the volume; the OS then sees it as one disk.`,
    fields: [
      controllerPick?.element,
      h('div', { class: 'sto-create' }, step(1, 'Bays'), drawing, said),
      h('div', { class: 'sto-create' }, step(2, 'RAID level'),
        h('p', { class: 'small muted' }, 'The levels the chosen disks allow, with the space you get and how many disks can fail without losing data.'),
        levels, why, spansBox),
      h('div', { class: 'sto-create' }, step(3, 'Size and name'),
        h('div', { class: 'sto-fields' },
          h('div', { class: 'field' }, h('label', { for: nameId }, 'Name'), name, h('span', { id: `${nameId}-hint`, class: 'hint' }, 'Shown on this page and in the controller\'s own setup.')),
          h('div', { class: 'field' }, h('label', { for: sizeId }, 'Size'), h('span', { class: 'sto-unit' }, size, unit), sizeHint)),
        start.element,
        h('details', {}, h('summary', {}, 'Stripe size and cache'), h('div', { class: 'sto-fields' }, stripe.element, write.element, read.element))),
      loss,
    ].filter(Boolean),
    label: 'Create the volume',
    ready: (button) => {
      confirm = button;
      drawConfirm();
    },
    command: () => {
      const made = createArgs(current, chosen(), choice());
      return made.args ? { action: 'storage.raid-create', args: made.args } : null;
    },
    async submit(button, slot) {
      const made = createArgs(current, chosen(), choice());
      if (made.problem) {
        fill(slot, h('p', { class: 'msg', role: 'alert' }, icon('warn'), h('span', {}, made.problem)));
        return false;
      }
      const what = made.args.name ?? 'the volume';
      return actions.run('create', made.args, {
        button, slot, unlock: `create ${what}`, done: `${what === 'the volume' ? 'The volume' : what} was created.`,
      });
    },
  });
  drawBays();
  readLevels();
  return opened;
}
