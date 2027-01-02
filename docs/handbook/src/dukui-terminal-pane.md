<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Terminal in your window

An app that works with a folder often needs a prompt there. `terminal_pane` keeps a place in
your window for the system's own Terminal, with the person's shell, their keys, their colors and
their history. It is a program of its own: your app says which folder it starts in and where it
stands, and never learns what shows there.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/terminal_pane.rs:app}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-terminal-pane.ftl:builder}}
```

Three things have to be there:

- `terminal` under `[permissions]` in `bundle.toml`, with a `why`, as
  [Permissions](dukui-permissions.md) shows.
- A `TerminalPane` in your component, for as long as the app has the place: one for each folder
  that has a Terminal of its own. Dropping it ends nothing of the person's. What runs there goes
  on in a window of its own, and so does what runs there when your app ends.
- A press of the person's. Call `cx.open_terminal` from the command of a button, a menu or a
  shortcut. The first time the system asks them, and the Terminal opens by itself once they allow
  it.

In a command of an AI client, a web page or a timer nothing opens and nobody is asked. The state
is `Cannot(CannotOpen::NotNow)` then, and a client is told that only the person can do it.

## Where it stands

The element takes all the room that it is given. The system draws a bar with *Terminal*, *Own
window* and *Close* over it and a line around it, so leave both out of your own design. A
Terminal needs 320 by 120 points.

Nothing of your app shows over a Terminal. Give it a place of its own, such as the lower half of
a `split!`, and never the background of something else. It follows the element as the page
scrolls, no further than the page shows it. It is put away, and goes on out of sight, while

- its element is scrolled away, is on a tab that is not in front, or is not in the view
- a dialog of your app's is over the window

It shows in no dialog and no popover. A pane is in one place: of two elements for it the first in
the view has the Terminal, and it stays in the window that it was opened in. The others stay
empty.

## What stands there instead

`.otherwise` gives what stands in the place in every state but `Open`. Without it that is
`state.reason()`, a sentence on why no Terminal shows:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/terminal_pane.rs:otherwise}}
```

| `TerminalState` | What it says | What your code does |
| --- | --- | --- |
| `Closed` | There is none, or the person closed it. What ran in it goes on | Leave the button there. `cx.open_terminal` shows it again |
| `Opening` | The person is asked, or it starts | Wait |
| `Open` | It is in your window | |
| `OwnWindow` | The person gave it a window of its own | Offer `cx.bring_back` |
| `TooSmall` | The place has less than 320 by 120 points | Give it more room |
| `NotAllowed` | They said no, or `bundle.toml` does not name `terminal` | Offer Settings |
| `Cannot(why)` | The folder does not open, the app has 16 already, or the system has none to show | Show `state.reason()` |

`cx.open_terminal` sends each state to your component as well, for what the view does not do.
`cx.bring_back` works from a press alone. Without one the Terminal stays where it is, and the
app's log says so.

## A line at the prompt

`cx.put_line` puts one line at the prompt. It has not run: the person reads it, changes it if they
like and presses Enter. You are told what became of it, once:

| `LaidLine` | What happened |
| --- | --- |
| `There` | It is at the prompt |
| `Busy` | A command runs there, or the person types |
| `NotThisShell` | What runs there is no shell that takes a line |
| `NotThisLine` | It is empty, longer than 1,024 bytes, or more than a line of text |
| `NotNow` | No Terminal shows, a part of it is off the screen, or the person pressed nothing |

Do not try again by yourself. Show the line with a button that copies it.

Put names of files and branches into a line only in the quotes of a shell: the person's shell
reads what you wrote, and runs it with all their rights once they press Enter.

## Look again

`.on_command_ended` sends your command when something that the person ran has ended, at most once a
second. It is a hint to read your folder again. You are not told what ran, nor how it ended. It
comes only while the element is in the view, so read the folder as well when you show it.

## The keyboard and the screen reader

No command of yours moves the keyboard into the Terminal. The person presses there, or Ctrl+\`,
which takes them in and puts the Terminal away from inside. Ctrl+F6 goes from one to the other.
Their keys in it are not your app's, and neither are your shortcuts there.

A screen reader finds one part named *Terminal* in your window, which says how to get there, and
reads what is in it as a program of its own.

## Left open on purpose

- The bar that says *Terminal* is drawn by the system, and is bright while what the person types
  goes there. An app can draw something that looks like a terminal. It cannot make that bar light
  up. Never type a password because an app's picture asks for it: the system asks on its own
  screen.
- A line that an app puts at the prompt has not run. Read it before you press Enter.
- A terminal in an app's window can do everything that the person can, in every folder. The app
  around it cannot. Programs that they start there are not in the app's sandbox.
- The app is told when a command has ended, so that it can look again. It is not told which.

## Testing

In a test a Terminal opens as soon as the app asks and may. It runs nothing: the test says what the
person does in it. As on a Dukovo, each of your commands opens one Terminal and puts one line.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/terminal_pane.rs:test}}
```

`terminal_leaves()` gives it a window of its own, `close_terminal()` closes it, and
`terminal_ends()` ends its shell. `set_shows_terminals(false)` is a system that has none.

A test's picture and the preview on any computer show the system's bar, and under it a line that
says what stands there on a Dukovo. To work in a real one, start the app from its bundle on a
Dukovo.

## Troubleshooting

- **The state is `Cannot(CannotOpen::NotNow)`.** The command ran too long after the press, as when
  it read the disk first, or another Terminal of the app's still starts. Open it first and read
  after.
- **The state is `Cannot(CannotOpen::NotHere)`.** The desktop's window server is older than this
  part of it, or the app runs elsewhere than on a Dukovo. Offer to copy the folder's path.
- **The state is `Open` and nothing shows.** The element is out of sight, behind a dialog, or not
  the first one for its pane. The app's log names the last.
