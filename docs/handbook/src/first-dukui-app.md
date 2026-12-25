<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Your first DukUI app

DukUI is Dukovo's UI kit. This page writes a counter with two buttons
and two keyboard shortcuts, tests it without a display, and runs it on a
Dukovo. The full references are dukovo(1), dukui(1) and
dukui-commands(5).

You write apps on Linux, macOS or Windows with `dukovo`, Dukovo's SDK in
one command, and need no source tree of Dukovo's. [The SDK](sdk.md) says
how to get it, and how to use it on a Dukovo. `dukovo doctor` says what
your computer still needs. The first command that needs the SDK says what
it will fetch and how large it is, and asks once.

## Write the app

In the folder you keep your projects in, run:

```
$ dukovo new counter
```

It ends by saying where the app and its words are, and what to type next.
The name is the last part of the app's ID, so it uses lowercase letters,
digits and single hyphens, and starts with a letter. `dukovo new` writes a
folder of its own with these files, and makes a Git repository of it where
there is Git:

| File | What it holds |
| --- | --- |
| `Cargo.toml` | The crate, edition 2024, depending on `dukui`, and on `dukui` with the `testing` feature for its tests |
| `bundle.toml` | What you say about the app: its ID (`org.example.counter`), name, icon and SDK, and the permissions it asks for (bundle.toml(5)) |
| `rust-toolchain.toml` | The SDK's toolchain, so that Cargo and your editor use it |
| `src/main.rs` | The app and its test |
| `i18n/en-US/main.ftl` | The English messages |
| `commands/counter.toml` | The record of the app's commands |
| `README.md` | What to type |
| `.gitignore` | What a repository leaves out |

`dukovo` makes the bundle's `manifest.json` from `bundle.toml`,
`Cargo.toml` and the code, so you never write it. DukUI comes with the
SDK and is not on crates.io, so build and test with `dukovo`, which gives
Cargo the SDK's copy.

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

Run it in the app's folder. It runs on the headless engine, on your own
computer, with no display:

```
$ cd counter
$ dukovo test
```

A test marked `#[dukui::test(machine)]` needs a real Dukovo and runs on
the test machine.

`commands/counter.toml` records what the app's commands are, and a bundle
built without it offers no command to scripts or AI clients. Keep it in
the source tree: a test fails when the commands and their file differ,
and shows the difference. `DUKUI_BLESS=1 dukovo test` writes the file
again from the code, and with the `CI` variable set a missing file fails
like a difference.

## See it as you write it

```
$ dukovo preview
```

opens a window with the counter, alive, and shows each change a moment after
you save it, with the count where it was.
[Previews of DukUI apps](dukui-previews.md) has more.

## Run it

```
$ dukovo run
```

It builds the app for Dukovo, starts a test machine, a Dukovo in QEMU on
your computer, runs the app there, and prints the app's log until you
press Ctrl+C. The first run fetches the machine's image, after asking.
`dukovo run --on NAME` runs it on a Dukovo computer of your own that
`dukovo machine add` keeps by that name. The window follows the system's
color scheme, text size and language, and the screen reader reads its
buttons by name, with their shortcuts. At the end, `dukovo` says which
permissions the app was refused and at which line of its code.

## Check and pack it

`dukovo check` looks for what a compiler cannot see, such as a permission
the code uses and `bundle.toml` does not ask for. `dukovo permissions add`
asks for one, with the reason people will read. Then:

```
$ dukovo pack
```

writes the signed `.dkv` file to hand out, the same bytes on every system.
It is signed with your developer key, which `dukovo` makes the first time:
`dukovo key copy` saves a copy, without which the people who have your app
get no more updates from you.

Inside a checkout of the Dukovo source tree, `dukui new` and `dukui run`
(dukui(1)) work with the tree's own DukUI in place of an SDK's.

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
[Subscriptions](dukui-subscriptions.md), [Testing](dukui-testing.md),
[Previews](dukui-previews.md), the [inspector](dukui-inspector.md) and
[Accessibility](dukui-accessibility.md). dukui-gallery(1) shows DukUI's
widgets.

## When something goes wrong

- `dukovo doctor` lists what your computer needs, each line that is not
  good ending with what to type, and `dukovo doctor --fix` runs those
  commands, asking before each.
- A command says the folder has no app: run it in the folder `dukovo new`
  wrote, or one below it.
- The app is not run or packed because of what a command says of itself:
  it breaks a rule about what scripts and AI clients may be offered. The
  line that begins with `error:` names the command and what to do, and
  dukui-commands(5) lists the rules. Advice that the commands are not
  recorded, or that the tests have not run since they changed, goes away
  once `dukovo test` has run.
- `dukovo pack` refuses a permission the code uses: it prints the line to
  add it with.
- The window does not show: read what `dukovo run` printed. For what the
  system says besides, `dukovo machine shell` opens a shell on the test
  machine, and `elevate log` prints the machine's log there.
- `launch` refuses to start and names two IDs: the ID in `bundle.toml`
  and the one given to `App::new` differ; make them the same.
