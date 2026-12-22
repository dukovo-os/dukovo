<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Your first DukUI app

DukUI is Dukovo's UI kit. This page writes a counter with two buttons
and two keyboard shortcuts, tests it without a display, and opens it in
a window. The full references are dukui(1) and dukui-commands(5).

Dukovo cannot build Rust programs on itself yet, so you build on another
machine, inside a checkout of the Dukovo source tree, which provides the
build that `dukui run` uses. Build the tree once first
([Building Dukovo with ob](building.md)), then the `dukui` command from
the tree's root:

```
$ ./ob crates
$ export CARGO_RESOLVER_LOCKFILE_PATH=$PWD/userspace/programs/host/Cargo.lock
$ cargo build -p dukui-tool --manifest-path userspace/programs/Cargo.toml --target-dir target/programs-host
$ unset CARGO_RESOLVER_LOCKFILE_PATH
$ export PATH=$PWD/target/programs-host/debug:$PATH
```

The variable gives Cargo the lock of the tree's host builds, and is unset
since an app has a lock of its own.

## Write the app

From a folder below the tree's root, run:

```
$ dukui new counter
Wrote /home/you/dukovo/apps/counter. Next: cd counter; cargo test; dukui run
```

The name is the last part of the app's ID, so it uses lowercase letters,
digits and single hyphens, and starts with a letter. The command writes a
folder of its own with these files:

| File | What it holds |
| --- | --- |
| `Cargo.toml` | The crate, edition 2024, depending on `dukui`, and on `dukui` with the `testing` feature for its tests. Inside the tree it names the tree's own `dukui` |
| `bundle.toml` | The bundle's manifest: the app's ID (`org.example.counter`), its name and its icon |
| `src/main.rs` | The app and its test |
| `i18n/en-US/main.ftl` | The English messages |
| `.gitignore` | What a repository leaves out: the build's `target/`, `.radix-rust`, the link to the toolchain that a build for Dukovo makes, and `commands/.tests/`, what the tests saw the commands do |
| `Cargo.lock` | Inside the tree, a copy of the lock of the tree's host builds, so that the app is built with the tree's versions of its crates |
| `commands/` | Empty until the first `cargo test` writes `counter.toml`, the record of the app's commands |

Inside the tree `Cargo.toml` also has a `[patch.crates-io]` table: the
tree builds some crates with changes of its own, and the app takes those
that `dukui` needs from `userspace/programs/patched/`. `dukui new` makes
them with `./ob crates` if they are not there yet. After `./ob clean` or
a fresh checkout, run `./ob crates` yourself before `cargo test`.

`src/main.rs` is the whole app:

```rust
use dukui::prelude::*;

#[derive(Default)]
struct Counter {
    count: i64,
}

#[derive(Commands)]
enum CounterCommand {
    /// Adds one to the count.
    #[command(shortcut = "Ctrl+Up")]
    Increment,
    /// Takes one from the count.
    #[command(shortcut = "Ctrl+Down")]
    Decrement,
}

impl Component for Counter {
    type Command = CounterCommand;

    fn view(&self) -> Element<CounterCommand> {
        col![
            text(t!("counter-count", count = self.count)).heading(),
            row![button(CounterCommand::Decrement), button(CounterCommand::Increment)],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CounterCommand, _cx: &mut Cx<Self>) {
        match command {
            CounterCommand::Increment => self.count += 1,
            CounterCommand::Decrement => self.count -= 1,
        }
    }
}

fn main() -> dukui::Result {
    App::new("org.example.counter").window(Counter::default).launch()
}
```

The parts of it:

- `Counter` is the app's state, a plain struct.
- `CounterCommand` lists what a person can do. `#[derive(Commands)]`
  gives each command an ID (`counter.increment`), a label from the
  Fluent file (`counter-increment`), its shortcut, and its doc comment as
  its description, and checks at compile time that the label exists and
  the shortcut parses.
- `view` describes the window from the state. `col!` stacks its children
  down and `row!` along the reading direction. `button(..)` takes
  its label, tooltip, shortcut hint and accessible name from the command.
- `run` is the only place the state changes. After it returns, DukUI
  calls `view` again and draws what changed.
- `t!` looks up a message, checked at compile time against the English
  file, arguments included.
- `App::new` names the app with the ID in `bundle.toml`, and `launch`
  refuses to start, naming both, if the two differ.

The messages are in `i18n/en-US/main.ftl`:

```
app-name = Counter
counter-count = Count: { $count }
counter-increment = Increment
    .tooltip = Add one to the count
counter-decrement = Decrement
    .tooltip = Take one from the count
```

Other languages are more files of the same kind, in `i18n/<language>/`
in the bundle. A message that a language lacks shows in English.

## Test it

The test at the end of `src/main.rs` finds what a person sees, by role and
name, and drives it as a person would:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    #[test]
    fn the_buttons_and_the_shortcuts_count() {
        let mut app = TestApp::showing(Counter::default());
        app.click(Role::Button, "Increment");
        app.press("Ctrl+Up");
        app.press("Ctrl+Down");
        app.expect(Role::Heading, "Count: 1");
    }
}
```

Run it in the app's folder. It runs on the headless engine, with no
display:

```
$ cd counter
$ cargo test
```

The first `cargo test` writes `commands/counter.toml`; building alone
does not, and a bundle built without the file offers no command to
scripts or AI clients. Keep the file in the source tree: after that a
test fails only when the commands and their file differ, and shows the
difference. `DUKUI_BLESS=1 cargo test`
writes the file again from the code, and with the `CI` variable set a
missing file fails like a difference.

## Open it

In the app's folder, run:

```
$ dukui run
```

It builds the app for Dukovo, packs and signs its bundle, prints the
bundle's path, and boots an installed Dukovo system in QEMU with the
bundle on a second disk. It needs a display, since the desktop shows in
QEMU's window; the serial line in your terminal has none.

When the system has started, in that window:

1. Sign in. The system has no account yet, so it first asks you to make
   one: a name, a full name (which may be empty), and a password, twice.
2. Type the command that `dukui run` printed:

   ```
   $ desktop sh /volumes/*/dukui-run.sh
   ```

The script installs the bundle and opens the app. What the system writes
is gone when you end QEMU, so each `dukui run` starts from a new system.
The window follows the system's color
scheme, text size and language, and the screen reader reads its buttons
by name, with their shortcuts.

To stop after the bundle is packed, use `dukui run --no-open`. To see
the command without running it, use `dukui run --dry-run`.

## More windows

Every window has New Window (Ctrl+Shift+N), which opens another window
of the kind `.window` names, Close (Ctrl+W), Full Screen (F11, and
Escape to leave it) and Quit (Ctrl+Q), which closes them all. An app
with one window at most says `.single_window()`, and New Window is not
offered. `.preferences(Settings::default)` gives the app a Preferences
window, which Preferences in the Edit menu (Ctrl+Comma) opens, and
brings forward when it is open. About in the Help menu opens a window
that says what the bundle's manifest does of the app, with a page of the
licenses of everything the app was built from.

A component opens a window of another kind with `cx.open_window`, which
returns the window's ID. `Window::new` gives it options: its size and
limits, `.keep_above()`, `.owned()` for a window that closes with the
one that opened it, and `.unique(key)`, with which a second ask for the
same key brings the open window forward rather than opening another:

```rust
cx.open_window(Window::new(Inspector::default()).min_size(320.0, 240.0).unique("inspector"));
```

The view says what the window shows beside its content:
`.window_title(text)`, `.edited(true)` while changes are not saved, and
`.full_screen(value, make)` for an app that keeps full screen in its own
state. When the person closes the window, its component's command
marked `#[command(standard = Close)]` runs, if it has one, and decides: a
window with changes to save asks first, then calls `cx.close_window()`.

In a test, `app.windows()` counts the open windows and `app.window(n)`
drives window `n` from then on.

## Next

[Components and commands](dukui-components.md) goes on from here, followed
by [Layout and text](dukui-layout.md),
[Lists](dukui-lists.md), [Forms](dukui-forms.md),
[Windows](dukui-windows.md),
[Subscriptions](dukui-subscriptions.md), [Testing](dukui-testing.md), the
[inspector](dukui-inspector.md) and
[Accessibility](dukui-accessibility.md). dukui-gallery(1) shows DukUI's
widgets.

## When something goes wrong

- `dukui run` says the folder has no `bundle.toml` or no `Cargo.toml`:
  run it in the folder `dukui new` wrote.
- It says the folder is in no Dukovo tree: the app's folder must be
  below the folder that holds the tree's `ob`.
- The build stops at a line that begins with `error[..]`: what a command
  says of itself breaks a rule about what scripts and AI clients may be
  offered. The line names the command and what to do, and
  dukui-commands(5) lists the rules. `warning[commands-not-recorded]`
  and `warning[tests-not-run]` go away once `cargo test` has run.
- `cargo test` cannot read a `patched/` folder: run `./ob crates` in the
  tree.
- The window does not show: when the build succeeded, read the
  bundle's lines in `/devices/kmsg` in the booted system.
- `launch` refuses to start and names two IDs: the ID in `bundle.toml`
  and the one given to `App::new` differ; make them the same.
