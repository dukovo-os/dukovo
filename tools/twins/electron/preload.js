// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a page may ask of the main process: one function for each message.

'use strict';

const { contextBridge, ipcRenderer } = require('electron');

function listen(channel) {
  return (callback) => ipcRenderer.on(channel, (_event, ...args) => callback(...args));
}

contextBridge.exposeInMainWorld('twin', {
  ready: (places) => ipcRenderer.send('ready', places),
  notes: () => ipcRenderer.invoke('notes'),
  edit: (id, fields) => ipcRenderer.send('edit', id, fields),
  onEdited: listen('edited'),
  onAdded: listen('added'),
  onFile: listen('file'),
  counterMenu: () => ipcRenderer.send('counter-menu'),
  onStep: listen('step'),
});
