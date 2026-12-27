<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from Electron

A desktop app with menus, shortcuts and permissions that are kept narrow will feel familiar. The new idea is that every change goes through a command, in one process with no web page.

Written for Electron 45.

## What is called what

| Electron | DukUI | To know |
| --- | --- | --- |
| `app`, `BrowserWindow` | `App` and `Window` | No main and renderer to split |
| A web page in the renderer | `view` of a `Component` | DukUI widgets, no DOM |
| JavaScript variables, framework state | Fields of the component | Fields of a Rust struct |
| State in the main process, sent by IPC | A `Model` held in a `Shared` | Windows share a model directly |
| HTML elements, CSS flexbox and grid | `col!`, `row!`, `grid`, `split!` | Columns and rows, no CSS |
| CSS `gap`, `padding` | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| Text in elements | `text(..)` | Words come from `t!` or `Text::data` |
| `<button>` | `button(command)` | The label comes from the command |
| `<input>` | `text_field(value, make)` | Sends a command for each change |
| `<ul>`, a virtual list library | `list(items, row)` | Only the rows in view are built |
| `<table>`, a grid library | `table(items, columns)` | Column titles sort, edges resize |
| Your page or a library | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `dialog.showMessageBox`, `<dialog>` | `.dialog(..)`, `task_dialog(..)` | Open while the value is `Some` |
| `Menu`, `accelerator` | `menu!`, `#[command(shortcut = "..")]` | The key is written on the command |
| The `undo` menu role for text | `cx.undo(inverse)` | DukUI keeps the stack |
| `utilityProcess`, Web Workers | `cx.spawn(..)` | A command starts a task |
| `setInterval` | `every`, `at` in `subscriptions` | Declared from state, not cleared by hand |
| Files in `app.getPath('userData')` | `#[derive(Stored, Settings)]` | A typed struct, saved as TOML |
| `dialog.showOpenDialog` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `setDocumentEdited`, your own File menu | `App::documents`, `Document` | A window, a menu and saving for each file |
| `webContents.print`, `printToPDF` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| A localization library | Fluent files, `t!` | Fluent is built in |
| ARIA attributes | `.accessible_name(..)` | A button is named by its command |
| Reload in the window | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| Playwright, WebdriverIO | `TestApp`, `dukovo test` | Finds by role and name, needs no display |
| Electron Forge | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

In Electron, with its default security settings (context isolation and a sandboxed
renderer). This list lives in the page, so it needs no preload script.

```js title="main.js"
const { app, BrowserWindow } = require('electron/main')

const createWindow = () => {
  const win = new BrowserWindow({ width: 320, height: 240 })
  win.loadFile('index.html')
}

app.whenReady().then(() => {
  createWindow()
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow()
  })
})

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit()
})
```

```html title="index.html"
<!DOCTYPE html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta http-equiv="Content-Security-Policy" content="default-src 'self'; script-src 'self'" />
    <title>Tasks</title>
  </head>
  <body>
    <form>
      <input id="draft" aria-label="New task" placeholder="New task" />
      <button type="submit">Add</button>
    </form>
    <ul id="tasks"></ul>
    <p id="left">0 left</p>
    <script src="./renderer.js"></script>
  </body>
</html>
```

```js title="renderer.js"
const form = document.querySelector('form')
const draft = document.getElementById('draft')
const list = document.getElementById('tasks')
const left = document.getElementById('left')

const countLeft = () => {
  left.textContent = `${list.querySelectorAll('input:not(:checked)').length} left`
}

form.addEventListener('submit', (event) => {
  event.preventDefault()
  if (draft.value.trim() === '') return
  const check = document.createElement('input')
  check.type = 'checkbox'
  check.addEventListener('change', countLeft)
  const label = document.createElement('label')
  label.append(check, draft.value)
  const item = document.createElement('li')
  item.append(label)
  list.append(item)
  draft.value = ''
  countLeft()
})
```

In DukUI:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:use}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:app}}
```

Its words, in `i18n/en-US`:

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/coming-from.ftl:words}}
```

## What is different

**One process, no bridge.** There is no preload script, no `contextBridge` and no IPC. The view and the state are Rust in one program, and all its windows share its models.

**Every change is a command.** A button does not hold a closure that edits state. It names a variant of an enum, and `run` is the one place where state changes. The same command gives the label, the shortcut, the undo step and what a script or an AI client can call.

**No HTML and no CSS.** DukUI draws its own widgets. There is no style sheet. Text takes a style by name, colors are named by purpose, and widgets follow the person's theme, contrast and text size.

**A list row reads as one thing.** A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**The app runs in a sandbox.** It lists the permissions it needs in `bundle.toml`, and the system asks the person, not the app. A file that the person picks in a chooser is a `FileRef` that the app may use; it needs no right to the whole disk.

**Fewer systems, no web content.** Electron runs on Windows, macOS and Linux and shows any web page. A DukUI app runs on Dukovo, and npm packages do not come along.

## Next

- [Windows and dialogs](../../handbook/src/dukui-windows.md)
- [Permissions in DukUI apps](../../handbook/src/dukui-permissions.md)
- [Files in DukUI apps](../../handbook/src/dukui-files.md)
