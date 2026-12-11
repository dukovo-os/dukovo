// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The choices of the dialogs that make an account managed or change its rules
// (ADRs 1110 to 1113): cards of which one is chosen (a kind of account, a
// preset, what a person installs) and cards of which any are (the managers,
// the places a person signs in from). Read when a dialog that has one is
// opened.

import {
  clearError, errorSlot, h, showError, uniqueId,
} from '../../dom.js';

/**
 * Cards of which one is chosen. `choices` are `{value, label, words}`;
 * `value` is the one chosen to begin with; `onChange(value)` hears each
 * change. Gives `{element, value(), inputs}`: the fieldset, the value now,
 * and the radio inputs in the order of `choices`.
 */
export function radioChoices({
  legend, choices, value, onChange = null,
}) {
  const group = uniqueId('acc-choice');
  let chosen = value;
  const inputs = choices.map((choice) => h('input', {
    type: 'radio', name: group, value: choice.value, checked: choice.value === chosen,
  }));
  const cards = choices.map((choice, at) => {
    inputs[at].addEventListener('change', () => {
      chosen = choice.value;
      choices.forEach((other, place) => cards[place].classList.toggle('on', other.value === chosen));
      onChange?.(chosen);
    });
    return h('label', { class: `radio-card${choice.value === chosen ? ' on' : ''}` }, inputs[at],
      h('span', {}, h('b', {}, choice.label), h('span', { class: 'small muted' }, choice.words)));
  });
  return {
    element: h('fieldset', { class: 'choices' }, h('legend', {}, legend), cards),
    value: () => chosen,
    inputs,
  };
}

/**
 * Cards of which any are chosen. `choices` are `{value, label, words}`;
 * `chosen` are the values chosen to begin with; `empty` is what the
 * fieldset says when there is nothing to choose from. Gives `{element,
 * values(), fault(words), inputs}`: the values chosen now, in the order of
 * `choices`, and what puts `words` under the cards and moves the focus to them.
 */
export function checkChoices({
  legend, choices, chosen = [], empty = 'There is nothing to choose from.',
}) {
  const group = uniqueId('acc-check');
  const slot = errorSlot(`${group}-error`);
  const inputs = choices.map((choice) => h('input', {
    type: 'checkbox', name: group, value: choice.value, checked: chosen.includes(choice.value),
  }));
  const cards = choices.map((choice, at) => {
    inputs[at].addEventListener('change', () => {
      cards[at].classList.toggle('on', inputs[at].checked);
      clearError(slot, inputs[0]);
    });
    return h('label', { class: `radio-card${chosen.includes(choice.value) ? ' on' : ''}` }, inputs[at],
      h('span', {}, h('b', {}, choice.label), choice.words && h('span', { class: 'small muted' }, choice.words)));
  });
  return {
    element: h('fieldset', { class: 'choices' }, h('legend', {}, legend), cards, choices.length === 0 && h('p', { class: 'muted' }, empty), slot),
    values: () => choices.filter((choice, at) => inputs[at].checked).map((choice) => choice.value),
    fault: (words) => showError(slot, { title: words, detail: '' }, inputs[0]),
    inputs,
  };
}
