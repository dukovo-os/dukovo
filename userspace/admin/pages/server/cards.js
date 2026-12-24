// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The frame every card of the Server page has, and what they share: a
// heading that names the card, wears the state in a pill that a screen reader
// skips (the words say it) and may carry a quiet note at its right, a place
// for a refusal, and the body. Buttons, the range control and the way a
// card hands a person to another page are here too.

import {
  clearError, errorSlot, fill, h, showError, uniqueId,
} from '../../dom.js';

/**
 * A card: `{element, heading, errors, body, head(pill, note)}`. `head` draws
 * the heading again with the pill `{word, kind}` and the note, or none.
 */
export function makeCard(id, name) {
  const heading = h('h2', { id: `${id}-h`, tabindex: '-1' }, name);
  const errors = h('div', { class: 'sv-errors' });
  const body = h('div', { class: 'sv-body' });
  const element = h('section', { class: 'card', id, 'aria-labelledby': heading.id }, heading, errors, body);
  return {
    element,
    heading,
    errors,
    body,
    head(pill = null, note = null) {
      fill(heading, name,
        pill && h('span', { class: `pill ${pill.kind}`.trim(), 'aria-hidden': 'true' }, pill.word),
        note && h('span', { class: 'sv-more muted' }, note));
    },
  };
}

/**
 * A button: `onclick` runs with it when it is pressed; `kind` is `default`,
 * `danger`, `small` or `link small`. `focus` is the key a card drawn again
 * finds it by, for one that is in a card's body.
 */
export function button(label, onclick, kind = '', focus = null) {
  const one = h('button', { class: `btn${kind ? ` ${kind}` : ''}`, type: 'button', 'data-focus': focus }, label);
  one.addEventListener('click', () => onclick(one));
  return one;
}

/** A group of buttons of which one is on, as the Usage card's range control: `pick(id)` is told of the choice. `choices` are `{id, label}`. */
export function rangeControl(name, choices, current, pick) {
  const buttons = choices.map((choice) => h('button', {
    type: 'button', class: choice.id === current ? 'on' : null, 'aria-pressed': String(choice.id === current), 'data-range': choice.id,
  }, choice.label));
  const group = h('span', { class: 'seg', role: 'group', 'aria-label': name }, ...buttons);
  for (const one of buttons) {
    one.addEventListener('click', () => {
      for (const other of buttons) {
        other.classList.toggle('on', other === one);
        other.setAttribute('aria-pressed', String(other === one));
      }
      pick(one.getAttribute('data-range'));
    });
  }
  return group;
}

/** Sends a person to `href`: a place in this page is scrolled to, another page is opened. */
export function open(ctx, href) {
  if (href.startsWith('#')) ctx.show(href.slice(1));
  else ctx.view.go(href);
}

/** A line with a state in its color: `tone` is `ok`, `warn` or `bad`. */
export const stateLine = (tone, lead, rest) => h('p', {}, h('span', { class: `st ${tone}` }, lead), rest && [' ', h('span', { class: 'small muted' }, `· ${rest}`)]);

/** A warning banner with a bold lead, as the console draws one. */
export function banner(tone, lead, rest, ...more) {
  return h('div', { class: `banner ${tone}` }, h('i', { class: 'ic ic-warn', 'aria-hidden': 'true' }), h('div', {}, h('p', {}, h('b', {}, lead), ' ', rest), ...more));
}

/**
 * A field of a dialog: a label, an input with a hint under it and the place a
 * refusal of the page's own checks goes. Gives `{element, input, fail}`;
 * `fail(words)` says what is wrong under the field with the focus on it.
 */
export function textField(label, {
  hint = null, value = '', inputmode = null, type = 'text',
} = {}) {
  const id = uniqueId('sv-field');
  const input = h('input', {
    id, class: 'input', type, value, inputmode, autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off', 'aria-describedby': hint ? `${id}-hint` : null,
  });
  const problem = errorSlot(`${id}-error`);
  input.addEventListener('input', () => clearError(problem, input));
  const element = h('div', { class: 'field' }, h('label', { for: id }, label), input, hint && h('span', { id: `${id}-hint`, class: 'hint' }, hint), problem);
  return {
    element,
    input,
    fail: (words) => showError(problem, {
      id: null, title: words, detail: '', fix: '', retryAfter: null,
    }, input),
  };
}

/** A button inside a dialog that makes a second change and, when it was made, closes the dialog as done. `run(button)` gives whether it was made. */
export function closingButton(label, run) {
  return button(label, async (one) => {
    if (await run(one)) one.closest('dialog')?.close('done');
  });
}
