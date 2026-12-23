// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Notes: a million of them in a list that keeps only the rows in view, a
// search field above it, and the selected note's title and text beside it.
// Each window makes the notes itself and hears of the others' changes through
// the main process. The order is that of DukUI's Notes: the pinned notes
// (every thousandth), then the rest, newest first.

'use strict';

(async () => {
  const COUNT = 1000000;
  const PIN_EVERY = 1000;
  const PINNED = COUNT / PIN_EVERY;
  // 2026-01-01T00:00:00Z, when the note before the first changed; each next
  // one changed 10 s after it.
  const FIRST = Date.UTC(2026, 0, 1);
  const ROW = 65;
  // Chromium lays out no box taller than about 33 million pixels, and a
  // million rows are taller.
  const TALLEST = 30000000;

  const list = document.getElementById('list');
  const extent = document.getElementById('extent');
  const heading = document.getElementById('heading');
  const note = document.getElementById('note');
  const none = document.getElementById('none');
  const title = document.getElementById('title');
  const pinned = document.getElementById('pinned');
  const text = document.getElementById('text');

  const shared = await window.twin.notes();
  const edited = new Map(shared.edited);
  const added = shared.added;
  const rows = []; // the elements of the rows in view, used over and over
  let selected = null;
  // How far down the list's whole height the view is, and the scroll position
  // that stood for it.
  let offset = 0;
  let scrolled = 0;
  let wheeled = -Infinity; // when a wheel or a finger last scrolled

  const count = () => COUNT + added.length;

  function idAt(index) {
    if (index < PINNED) return (PINNED - index) * PIN_EVERY;
    let rank = index - PINNED;
    if (rank < added.length) return added[added.length - 1 - rank];
    rank -= added.length;
    const block = Math.floor(rank / (PIN_EVERY - 1));
    return COUNT - 1 - block * PIN_EVERY - (rank % (PIN_EVERY - 1));
  }

  function fieldsOf(id) {
    return {
      title: `Note ${id}`,
      text: '',
      pinned: id % PIN_EVERY === 0,
      changed: FIRST + id * 10000,
      ...edited.get(id),
    };
  }

  const titleOf = (fields) => (fields.title.trim() ? fields.title : 'Untitled');

  const short = new Intl.DateTimeFormat('en-US', { dateStyle: 'short', timeZone: 'UTC' });
  const medium = new Intl.DateTimeFormat('en-US', { dateStyle: 'medium', timeZone: 'UTC' });

  function fill(row, id) {
    const fields = fieldsOf(id);
    const [name, date, preview] = row.children;
    row.classList.toggle('pinned', fields.pinned);
    row.classList.toggle('selected', id === selected);
    name.textContent = titleOf(fields);
    date.textContent = short.format(fields.changed);
    preview.textContent = fields.text.slice(0, 300);
  }

  function addRow() {
    const row = extent.appendChild(document.createElement('div'));
    row.className = 'note-row';
    row.setAttribute('role', 'option');
    for (const style of ['note-title', 'caption', 'caption']) {
      row.appendChild(document.createElement('div')).className = style;
    }
    row.addEventListener('click', () => open(Number(row.dataset.id)));
    rows.push(row);
  }

  // The list's height, and how many of its pixels one pixel of the scroll bar
  // stands for where the bar is dragged.
  function scale() {
    const height = count() * ROW;
    const tall = Math.min(height, TALLEST);
    return { height, tall, factor: (height - list.clientHeight) / (tall - list.clientHeight) };
  }

  function render() {
    const { tall } = scale();
    const view = list.clientHeight;
    extent.style.height = `${tall}px`;
    const first = Math.floor(offset / ROW);
    const last = Math.min(count(), Math.ceil((offset + view) / ROW));
    while (rows.length < last - first) addRow();
    rows.forEach((row, slot) => {
      // Each row keeps its element while it is in view.
      const index = first + ((slot - (first % rows.length) + rows.length) % rows.length);
      row.hidden = index >= last;
      if (row.hidden) return;
      const id = idAt(index);
      if (row.dataset.id !== String(id)) {
        row.dataset.id = String(id);
        fill(row, id);
      }
      row.style.transform = `translateY(${scrolled + index * ROW - offset}px)`;
    });
    const top = first < PINNED ? 'Pinned' : medium.format(fieldsOf(idAt(first)).changed);
    if (heading.textContent !== top) heading.textContent = top;
  }

  function refresh() {
    for (const row of rows) {
      if (row.dataset.id) fill(row, Number(row.dataset.id));
    }
  }

  function scrollTo(to) {
    const { height, factor } = scale();
    offset = Math.max(0, Math.min(to, height - list.clientHeight));
    list.scrollTop = offset / factor;
    scrolled = list.scrollTop;
    render();
  }

  list.addEventListener('wheel', (event) => (wheeled = event.timeStamp), { passive: true });
  list.addEventListener('scroll', (event) => {
    const delta = list.scrollTop - scrolled;
    if (delta === 0) return;
    const { height, tall, factor } = scale();
    // A wheel or a finger moves the rows by as much as it says; a dragged bar
    // goes to the same share of the list.
    const jumped = event.timeStamp - wheeled > 500 && Math.abs(delta) > list.clientHeight;
    offset = jumped ? list.scrollTop * factor : offset + delta;
    scrolled = list.scrollTop;
    // At an end of the bar, the list is at its end too.
    if (scrolled <= 0) offset = 0;
    if (scrolled >= tall - list.clientHeight) offset = height - list.clientHeight;
    offset = Math.max(0, Math.min(offset, height - list.clientHeight));
    render();
  });
  new ResizeObserver(render).observe(list);

  function show() {
    const fields = fieldsOf(selected);
    note.style.visibility = 'visible';
    none.hidden = true;
    document.title = `${titleOf(fields)} - Notes`;
    if (title.value !== fields.title) title.value = fields.title;
    pinned.checked = fields.pinned;
    if (text.value !== fields.text) text.value = fields.text;
  }

  function open(id) {
    selected = id;
    show();
    refresh();
  }

  function change(fields) {
    edited.set(selected, { ...edited.get(selected), ...fields });
    window.twin.edit(selected, fields);
    show();
    refresh();
  }

  title.addEventListener('input', () => change({ title: title.value }));
  text.addEventListener('input', () => change({ text: text.value }));
  pinned.addEventListener('change', () => change({ pinned: pinned.checked }));

  window.twin.onEdited((id, fields) => {
    edited.set(id, { ...edited.get(id), ...fields });
    if (id === selected) show();
    refresh();
  });

  window.twin.onAdded((id, fields, mine) => {
    added.push(id);
    edited.set(id, fields);
    render();
    if (!mine) return;
    // The new note is below the pinned ones; scroll until it is in view.
    const top = PINNED * ROW;
    scrollTo(Math.min(Math.max(offset, top + ROW - list.clientHeight), top));
    open(id);
    title.focus();
  });

  render();
  list.focus();
  report({ list, title });
})();
