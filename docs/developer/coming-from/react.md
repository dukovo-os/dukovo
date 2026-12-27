<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from React

A view that is a function of state, one-way data and keys on repeated elements will feel familiar. The new idea is that every change goes through a command.

Written for React 19.3, with TypeScript.

## What is called what

| React | DukUI | To know |
| --- | --- | --- |
| `createRoot`, the browser window | `App` and `Window` | A desktop app with windows of its own |
| A function component, JSX | `view` of a `Component` | A method, `view`, on a struct |
| `useState`, `useReducer` | Fields of the component | Fields; `run` is like a reducer |
| Context, an external store | A `Model` held in a `Shared` | A model has commands of its own |
| `div` with flexbox or grid | `col!`, `row!`, `grid`, `split!` | Columns and rows, no CSS |
| `gap`, `padding` | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| Text in elements | `text(..)` | Words come from `t!` or `Text::data` |
| `<button>` | `button(command)` | The label comes from the command |
| `<input>` | `text_field(value, make)` | Always controlled |
| `map` with `key` | `list(items, row)` | Calls `row` for the rows in view |
| `<table>` | `table(items, columns)` | Column titles sort, edges resize |
| A router library | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `<dialog>` | `.dialog(..)`, `task_dialog(..)` | Open while the value is `Some` |
| A component library, key handlers | `menu!`, `#[command(shortcut = "..")]` | Menus and keys come from commands |
| Your own history state | `cx.undo(inverse)` | DukUI keeps the stack |
| `useEffect`, Web Workers | `cx.spawn(..)` | A command starts a task |
| `setInterval` in `useEffect` | `every`, `at` in `subscriptions` | Declared from state, no cleanup |
| `localStorage` | `#[derive(Stored, Settings)]` | A typed struct, saved as TOML |
| `<input type="file">` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `showSaveFilePicker`, your own File menu | `App::documents`, `Document` | A window, a menu and saving for each file |
| `window.print()` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| A localization library | Fluent files, `t!` | Fluent is built in |
| `aria-label` | `.accessible_name(..)` | A button is named by its command |
| Dev server with Fast Refresh | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| React Testing Library | `TestApp`, `dukovo test` | Finds by role and name, as there |
| Your bundler's build | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

In React, one component:

```tsx title="Tasks.tsx"
import { useState } from "react";

type Task = { id: string; title: string; done: boolean };

export default function Tasks() {
  const [tasks, setTasks] = useState<Task[]>([]);
  const left = tasks.filter((task) => !task.done).length;

  function add(form: FormData) {
    const title = String(form.get("title"));
    if (title.trim() === "") return;
    setTasks([...tasks, { id: crypto.randomUUID(), title, done: false }]);
  }

  function setDone(id: string, done: boolean) {
    setTasks(tasks.map((task) => (task.id === id ? { ...task, done } : task)));
  }

  return (
    <>
      <form action={add}>
        <input name="title" aria-label="New task" placeholder="New task" />
        <button type="submit">Add</button>
      </form>
      <ul>
        {tasks.map((task) => (
          <li key={task.id}>
            <label>
              <input
                type="checkbox"
                checked={task.done}
                onChange={(event) => setDone(task.id, event.target.checked)}
              />
              {task.title}
            </label>
          </li>
        ))}
      </ul>
      <p>{left} left</p>
    </>
  );
}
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

**Every change is a command.** A button does not hold a closure that edits state. It names a variant of an enum, and `run` is the one place where state changes. The same command gives the label, the shortcut, the undo step and what a script or an AI client can call.

**No hooks.** State is the fields of a struct. There are no rules of call order and no dependency arrays. What an effect would subscribe to, `subscriptions` lists from the state.

**No HTML and no CSS.** DukUI draws its own widgets. There is no style sheet. Text takes a style by name, colors are named by purpose, and widgets follow the person's theme, contrast and text size.

**Keys matter in the same way.** Children made from an iterator take `.key(..)`, and `list` keys its rows by their items. A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**The app runs in a sandbox.** It lists the permissions it needs in `bundle.toml`, and the system asks the person, not the app. A file that the person picks in a chooser is a `FileRef` that the app may use; it needs no right to the whole disk.

**Not the web.** React also runs in browsers and, with React Native, on phones. A DukUI app is Rust and runs on Dukovo, and npm packages do not come along.

## Next

- [Components and models](../../handbook/src/dukui-components.md)
- [Testing DukUI apps](../../handbook/src/dukui-testing.md)
- [`Commands`](reference:Commands) in the reference
