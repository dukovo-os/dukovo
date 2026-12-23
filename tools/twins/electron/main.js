// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The twins' main process, started as `electron DIR APP [FILE]`: it opens a
// window on the app's page, writes where things are and when a window is
// ready, and holds what Notes' windows share. The notes nobody changed are
// not stored, since their number says what they hold.

'use strict';

const { app, BrowserWindow, Menu, ipcMain, session } = require('electron');
const fs = require('node:fs/promises');
const path = require('node:path');

const WIDTH = 800;
const HEIGHT = 600;
const COUNT = 1000000;

// Switches begin with "-"; what is left is the app's folder, APP and FILE.
const [which, file] = process.argv.slice(1).filter((arg) => !arg.startsWith('-')).slice(1);

const windows = new Map(); // webContents id -> window number
const edited = new Map(); // note id -> the fields that differ
const added = []; // the new notes' ids, oldest first
let opened = 0;

function createWindow() {
  const window = new BrowserWindow({
    width: WIDTH,
    height: HEIGHT,
    useContentSize: true,
    // Shown at once: on Wayland 'ready-to-show' does not come to a window
    // that is not shown.
    webPreferences: { preload: path.join(__dirname, 'preload.js'), spellcheck: false },
  });
  windows.set(window.webContents.id, ++opened);
  // The menu bar is part of the window's content, so the page gets the rest.
  window.setContentSize(WIDTH, HEIGHT - surfaceOffset(window).y);
  window.loadFile(`${which}.html`);
  if (which === 'editor') {
    window.webContents.once('did-finish-load', async () => {
      let text = '';
      try {
        text = await fs.readFile(file, 'utf8');
      } catch (error) {
        console.error(`twin-electron: ${error.message}`);
      }
      window.setTitle(path.basename(file));
      window.webContents.send('file', text);
    });
  }
}

// The window's menu bar is inside its surface, above the page.
function surfaceOffset(window) {
  const outer = window.getBounds();
  const inner = window.getContentBounds();
  return { x: inner.x - outer.x, y: inner.y - outer.y };
}

ipcMain.on('ready', (event, places) => {
  const number = windows.get(event.sender.id);
  const offset = surfaceOffset(BrowserWindow.fromWebContents(event.sender));
  for (const [name, x, y] of places) {
    process.stdout.write(
      `TWIN place ${number} ${name} ${Math.round(x + offset.x)} ${Math.round(y + offset.y)}\n`,
    );
  }
  process.stdout.write(`TWIN ready ${number}\n`);
});

ipcMain.handle('notes', () => ({ edited: [...edited], added }));

ipcMain.on('edit', (event, id, fields) => {
  edited.set(id, { ...edited.get(id), ...fields });
  for (const window of BrowserWindow.getAllWindows()) {
    if (window.webContents !== event.sender) {
      window.webContents.send('edited', id, fields);
    }
  }
});

function newNote(window) {
  const id = COUNT + added.length + 1;
  const fields = { title: '', pinned: false, changed: Date.now() };
  added.push(id);
  edited.set(id, fields);
  for (const each of BrowserWindow.getAllWindows()) {
    each.webContents.send('added', id, fields, each === window);
  }
}

ipcMain.on('counter-menu', (event) => {
  const step = (by) => () => event.sender.send('step', by);
  Menu.buildFromTemplate([
    { label: 'Increment', click: step(1) },
    { label: 'Decrement', click: step(-1) },
  ]).popup({ window: BrowserWindow.fromWebContents(event.sender) });
});

function notesMenu() {
  return Menu.buildFromTemplate([
    {
      label: 'File',
      submenu: [
        { label: 'New Note', accelerator: 'Ctrl+N', click: (_item, window) => newNote(window) },
        { label: 'New Window', accelerator: 'Ctrl+Shift+N', click: createWindow },
        { role: 'close' },
      ],
    },
    { role: 'editMenu' },
    {
      label: 'Note',
      submenu: [{ label: 'New Note', click: (_item, window) => newNote(window) }],
    },
    { label: 'Help', submenu: [{ role: 'about' }] },
  ]);
}

if (!['counter', 'notes', 'busy'].includes(which) && !(which === 'editor' && file)) {
  console.error('usage: twin-electron counter|notes|busy, or twin-electron editor FILE');
  app.exit(2);
} else {
  // Without a menu of its own an app gets Electron's default one.
  Menu.setApplicationMenu(which === 'notes' ? notesMenu() : null);
  app.whenReady().then(() => {
    // Nothing is spell-checked, and no dictionary is fetched for it.
    session.defaultSession.setSpellCheckerLanguages([]);
    createWindow();
  });
  app.on('window-all-closed', () => app.quit());
}
