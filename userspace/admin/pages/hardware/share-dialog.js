// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The dialog "Share hardware profile" (ADR 0750): reportd's draft of the
// profile, its parts with a tick each and the exact text a tab away, and
// Send, Save to a file and Cancel. The draft's ID, hash and text come from
// one answer and only those are sent. A tick asks reportd for the text of
// the whole choice, one question at a time, and Send is off until the answer
// is there. Read when the dialog is first opened.

import {
  fill, h, icon, uniqueId,
} from '../../dom.js';
import { PLACE, placeOf } from '../../lib/problem-model.js';
import { saveText } from '../../lib/save-file.js';
import { head, openModal } from '../../shell/dialogs.js';
import {
  AGAIN_WORDS, choiceArgs, choiceOf, DRAFTED_WORDS, ENDED, fileNameOf, FOOTER_WORDS, groupsOf, leadWords, leftOutWords,
  LOST_WORDS, maySent, NEVER_WORDS, OFFLINE_WORDS, PLUGGED_WORDS, PROBLEMS_WORDS, sameChoice, sentLines, sharedOf, TITLE,
} from './share-model.js';

const DRAFTS = '/api/1/hardware/profiles/drafts';
const TABS = [['summary', 'Summary'], ['text', 'Exact text']];
const SEND_WORDS = {
  unlock: 'send the profile', running: 'Sending the profile', busy: 'Sending…', done: 'The profile was given to reportd to send.', unchanged: 'The profile was given to reportd to send.',
};

/** Opens the dialog, and resolves when it has closed. */
export async function openShareDialog(ctx) {
  const { view } = ctx;
  const id = uniqueId('hw-share');
  // The answer that is drawn, whose draft, hash and text are sent.
  let shown = null;
  // What the person has ticked, which may be ahead of `shown`.
  let wanted = null;
  let asking = false;
  // Set once the profile is sent or the draft has ended: nothing more is asked of it.
  let over = false;
  let sending = false;
  let latest = 0;
  // Turns the ticks of each part on or off.
  let ticks = [];

  const lead = h('p', { id: `${id}-lead` }, 'Reading the parts of this machine…');
  const errors = h('div', { class: 'hw-share-errors' });
  const status = h('p', { class: 'sr-only', role: 'status' });
  const summary = h('div', {});
  const text = h('pre', { class: 'hw-share-text', tabindex: '0', 'aria-label': 'The exact text that will be sent' });
  const panels = [summary, text].map((node, at) => h('div', {
    role: 'tabpanel', id: `${id}-panel-${TABS[at][0]}`, 'aria-labelledby': `${id}-tab-${TABS[at][0]}`, hidden: at !== 0,
  }, node));
  const tabs = TABS.map(([name, title], at) => h('button', {
    class: 'tab', type: 'button', role: 'tab', id: `${id}-tab-${name}`, 'aria-controls': `${id}-panel-${name}`, 'aria-selected': String(at === 0), tabindex: at === 0 ? '0' : '-1',
  }, title));
  const tabList = h('div', { class: 'tabs', role: 'tablist', 'aria-label': 'Show the profile as' }, ...tabs);
  const notes = h('div', { class: 'hw-share-notes' });
  const content = h('div', { class: 'hw-share-content', hidden: true },
    tabList, ...panels,
    h('div', { class: 'banner info' }, icon('info'), h('div', {}, h('p', {}, NEVER_WORDS))),
    notes,
    h('p', { class: 'small muted' }, FOOTER_WORDS));

  const send = h('button', { class: 'btn default', type: 'button' }, 'Send');
  const save = h('button', { class: 'btn', type: 'button' }, 'Save to a file');
  // The dialog opens on the choice that sends nothing.
  const cancel = h('button', { class: 'btn', type: 'button', autofocus: true }, 'Cancel');
  const body = h('div', { class: 'dialog-body' }, lead, errors, content);
  const foot = h('div', { class: 'dialog-foot' }, send, save, cancel);
  const dialog = h('dialog', { class: 'dialog hw-share', 'aria-labelledby': `${id}-h`, 'aria-describedby': lead.id },
    head(`${id}-h`, 'chip', TITLE), body, foot, status);

  let selected = 0;
  function select(at, focus = false) {
    selected = (at + TABS.length) % TABS.length;
    tabs.forEach((tab, index) => {
      tab.setAttribute('aria-selected', String(index === selected));
      tab.setAttribute('tabindex', index === selected ? '0' : '-1');
      panels[index].hidden = index !== selected;
    });
    if (focus) tabs[selected].focus();
  }
  tabs.forEach((tab, at) => tab.addEventListener('click', () => select(at)));
  tabList.addEventListener('keydown', (event) => {
    const to = {
      ArrowRight: selected + 1, ArrowLeft: selected - 1, Home: 0, End: TABS.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    select(to, true);
  });

  /** Whether the ticks on the screen are what the text on it was made of. */
  const settled = () => shown !== null && !asking && sameChoice(wanted, choiceOf(shown));

  /** Says which controls work now. The ticks do until the profile is sent or its draft has ended. */
  function drawControls() {
    ticks.forEach((draw) => draw());
    send.disabled = over || !settled();
    save.disabled = !settled();
    cancel.disabled = sending;
  }

  /** A row of a part: its tick, and for a device the one that marks it. */
  function rowNode(part) {
    const box = h('input', { type: 'checkbox', 'data-part': String(part.number) });
    const mark = part.device ? h('input', { type: 'checkbox', 'data-problem': String(part.number) }) : null;
    box.checked = !wanted.leaveOut.has(part.number);
    if (mark) mark.checked = wanted.problems.has(part.number);
    ticks.push(() => {
      box.disabled = over;
      if (mark) mark.disabled = over || !box.checked;
    });
    box.addEventListener('change', () => {
      if (box.checked) wanted.leaveOut.delete(part.number);
      else wanted.leaveOut.add(part.number);
      change();
    });
    mark?.addEventListener('change', () => {
      if (mark.checked) wanted.problems.add(part.number);
      else wanted.problems.delete(part.number);
      change();
    });
    return h('li', {},
      h('label', { class: 'check' }, box, h('span', {}, h('b', {}, part.name), h('small', {}, part.detail), part.note && h('small', {}, part.note))),
      mark && h('label', { class: 'check hw-share-mark' }, mark, h('span', {}, PROBLEMS_WORDS, h('span', { class: 'sr-only' }, `: ${part.name}`))));
  }

  /** Draws the parts from `shown`: once for each draft, so that focus stays on the tick that was pressed. */
  function drawSummary() {
    ticks = [];
    fill(summary, groupsOf(shown).map((group) => h('section', {},
      h('h3', {}, group.title),
      group.group === 'plugged-in' && h('p', { class: 'small muted' }, PLUGGED_WORDS),
      h('ul', { class: 'hw-share-parts' }, group.rows.map(rowNode)))));
  }

  /** Draws what each answer changes: the text and what was left out by itself. */
  function drawText() {
    lead.textContent = leadWords(shown.server);
    text.textContent = shown.text;
    fill(notes, leftOutWords(shown).map((line) => h('p', { class: 'small' }, line)));
  }

  /** Takes what went wrong off the dialog, and keeps the focus in it. */
  function clearErrors() {
    if (errors.contains(document.activeElement)) cancel.focus();
    fill(errors);
  }

  /** A place for one problem: once another has taken it, what comes late for the first is not shown. */
  function newSlot() {
    const slot = h('div', {});
    fill(errors, slot);
    return slot;
  }

  /** A banner that says `words`, with `again`. */
  const warn = (words, again) => fill(errors, h('div', { class: 'banner warn', role: 'alert' }, icon('warn'),
    h('div', {}, h('p', {}, words), h('div', { class: 'btns' }, again))));

  /** Says that the draft ended, with Draft again. */
  function ended({ id: why }) {
    over = true;
    const again = h('button', { class: 'btn', type: 'button', onclick: () => draft() }, 'Draft again');
    warn(`${ENDED[why]}. ${AGAIN_WORDS} ${why}`, again);
    again.focus();
    drawControls();
  }

  /** Says why a question to reportd failed; `retry` asks it again. */
  function refused(error, retry) {
    if (error?.name === 'AbortError') return;
    if (error?.id in ENDED) {
      ended(error);
      return;
    }
    const again = h('button', { class: 'btn', type: 'button', onclick: () => retry() }, 'Try again');
    if (placeOf(error) === PLACE.offline) warn(OFFLINE_WORDS, again);
    else view.problem(error, { slot: newSlot(), retry, buttons: [again] });
  }

  /** Asks reportd for a new draft of the machine, with every part in it. */
  async function draft() {
    latest += 1;
    const mine = latest;
    over = false;
    shown = null;
    asking = true;
    clearErrors();
    content.hidden = true;
    lead.textContent = 'Reading the parts of this machine…';
    drawControls();
    let answer;
    try {
      answer = await view.api.post(DRAFTS, {});
    } catch (error) {
      if (mine !== latest) return;
      asking = false;
      lead.textContent = 'The profile could not be drafted.';
      refused(error, draft);
      return;
    }
    if (mine !== latest) return;
    asking = false;
    shown = answer;
    wanted = choiceOf(answer);
    content.hidden = false;
    drawSummary();
    drawText();
    drawControls();
    status.textContent = DRAFTED_WORDS;
  }

  /**
   * Asks for the text of `wanted`, unless a question is on its way: its
   * answer asks again when the ticks have moved since.
   */
  async function change() {
    drawControls();
    if (asking || over) return;
    latest += 1;
    const mine = latest;
    asking = true;
    drawControls();
    const asked = { leaveOut: new Set(wanted.leaveOut), problems: new Set(wanted.problems) };
    let answer;
    try {
      answer = await view.api.post(`${DRAFTS}/${shown.draft}/choice`, { sha256: shown.sha256, ...choiceArgs(asked) });
    } catch (error) {
      if (mine !== latest) return;
      asking = false;
      refused(error, change);
      drawControls();
      return;
    }
    if (mine !== latest) return;
    asking = false;
    shown = answer;
    clearErrors();
    drawText();
    if (sameChoice(wanted, asked)) {
      status.textContent = 'The text is made of your choice.';
      drawControls();
      return;
    }
    await change();
  }

  /** Says what became of the send, in place of the draft. */
  function done(lines) {
    fill(body, ...lines.map((line) => h('p', {}, line)));
    const close = h('button', { class: 'btn default', type: 'button' }, 'Close');
    close.addEventListener('click', () => dialog.close('sent'));
    fill(foot, close);
    status.textContent = lines.join(' ');
    close.focus();
  }

  send.addEventListener('click', async () => {
    if (!settled() || over) return;
    const drafted = shown;
    over = true;
    sending = true;
    drawControls();
    const result = await view.api.run('hardware.profile-send', { draft: drafted.draft, sha256: drafted.sha256 }, {
      button: send, words: SEND_WORDS, where: { slot: newSlot() },
    });
    sending = false;
    if (result.ok) {
      const shared = sharedOf(result.result);
      done(shared ? sentLines(shared, drafted) : [LOST_WORDS]);
      return;
    }
    if (result.lost || maySent(result.error)) {
      done([LOST_WORDS]);
      return;
    }
    // Nothing went out: a draft that the server refused is kept, and may be sent again.
    over = false;
    if (result.error?.id in ENDED) ended(result.error);
    drawControls();
  });
  save.addEventListener('click', () => {
    if (!settled()) return;
    const name = fileNameOf(view.time.zone);
    saveText(name, shown.text);
    status.textContent = `Saved as ${name}. Nothing was sent.`;
    fill(errors, h('p', { class: 'note' }, status.textContent));
  });
  cancel.addEventListener('click', () => dialog.close('cancel'));
  // Esc waits for a send, whose answer says what became of the profile.
  dialog.addEventListener('cancel', (event) => {
    if (sending) event.preventDefault();
  });
  view.signal.addEventListener('abort', () => dialog.close('cancel'), { once: true });

  draft();
  await openModal(dialog);
  latest += 1;
}
