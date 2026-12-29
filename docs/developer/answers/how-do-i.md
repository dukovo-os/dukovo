<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# How do I...?

The questions that come up most, each with the shortest answer that is right. The
links go to the whole of it. Is yours not here? Search with `/`, or type it:
`dukovo docs save a file`.

## Windows

### Open a second window?

`cx.open_window(..)` in `run`. With `.unique(key)`, a window that is open already comes
forward instead of opening twice:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/windows/trips.rs:Window}}
```

More in [Windows and dialogs](../../handbook/src/dukui-windows.md).

### Ask before something is deleted?

Prefer not to: let it happen and let Undo bring it back. When it cannot come back, mark
the command `#[command(confirm)]`, and give its message a `.confirm` that is the
question. DukUI asks before `run` is called. [Commands and
menus](../../handbook/src/dukui-commands.md) shows it.

### Show a dialog with fields?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/windows/dialogs.rs:dialog}}
```

### Bring windows back after a restart?

`.restores::<Memo>()` on the `App`, and this for the window's component:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:restore}}
```

### Set the size of a window?

`Window::new(..).size(480.0, 320.0)`, and `.min_size(..)` for the least. The person's own
size is kept from then on.

### Have one window only?

`.single_window()` on the `App`.

## What it shows

### Show that there is nothing yet?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/cards.rs:status_page}}
```

### Show one thing or another?

`view` is Rust, so with `if`, `match` or `.then(..)`. An `Option` that is `None` takes no
room:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:fn view}}
```

### Put something on the right?

A `spacer()` between the two in a `row!`. It takes the room that is left.

### Make a layout for a narrow window?

`adaptive(..)` picks a view by the room there is. See
[Layout](../../handbook/src/dukui-layout.md).

### Use my own color or font?

A color through a token, so that it can be read in each scheme: [Colors and
themes](../guides/colors.md). The font is the person's.

### Draw a chart?

On a [canvas](../guides/drawing.md), with `DataColor` for its lines.

## What people do

### Give a command a shortcut?

```rust
{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs:enum CounterCommand}}
```

### Gray out a button?

Not the button: say in `command_state` when its command cannot run, and why. The button,
the menu item, the key and an AI client all follow, and the reason shows under the
pointer:

```rust
{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs:fn command_state}}
```

### Make Undo work?

Give the command that takes the change back, in `run`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:undo}}
```

Ctrl+Z, the Edit menu and Redo are there from then on.

### Add a menu, or a menu for a right press?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:menus}}
```

### Put the cursor in a field?

Name the field with `.id("answer")`, and call `cx.focus("answer")`. See
[Keys](../../handbook/src/dukui-keys.md).

### Search as the person types?

A task that a newer one replaces:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:search}}
```

To search what is in memory, no task is needed:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/words/messages.rs:contains}}
```

`contains` finds "resume" in "Résumé", as people expect.

## Files and data

### Open or save a file?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:chooser}}
```

No permission is needed, since the person picks. See
[Files](../../handbook/src/dukui-files.md).

### Open my files with a double-click on them?

Say in `bundle.toml` which kinds the app opens, and in the app what to do:

```toml
{{#include ../../../userspace/programs/sdk/samples/markdown/bundle.toml}}
```

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:open}}
```

### Remember a setting?

`#[derive(Settings, Stored)]` and `.stored::<..>()`:
[Settings](../../handbook/src/dukui-settings.md).

### Keep a list of recent files?

Store the [`FileToken`](reference:FileToken) that `file.keep()` gives, not the path. It opens
the file again also after it was moved, and without asking. Apps of
[documents](../../handbook/src/dukui-documents.md) have the list already.

### Keep a password?

In the person's keyring: [Keeping data](../guides/data.md#secrets).

## Time and work

### Do something every second?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/tasks/clock.rs:every}}
```

Give it from `subscriptions`, and it runs as long as you give it.

### Do something long without holding up the window?

`cx.spawn` for what waits, `cx.spawn_blocking` for a library that blocks, and
`cx.spawn_compute` for what computes: [Tasks and
subscriptions](../../handbook/src/dukui-subscriptions.md).

### Show how far it is, and let it be stopped?

`cx.spawn_with_progress`, a `progress(..)` in the view and `cx.cancel(..)`:
[The network](../guides/network.md#a-large-file) has all three.

### Send a command from a thread of my own?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/tasks/import.rs:Sender}}
```

### Fetch something from the web?

[The network](../guides/network.md), with the permission and a client.

## The system

### Open a web page?

`cx.open_url(url)`, with `uses("link.open")` on the command. It opens in the person's
browser, and needs no permission in `bundle.toml`.

### Show a notification?

`cx.notify(..)`: [Notifications](../../handbook/src/dukui-notifications.md).

### Start with the computer?

A [service](../learn/service.md) starts with it. For an app, ask for the permission that
starts it when the person signs in: [What an app can use](page:reference/services).

### Know whether it is dark?

You need not: tokens and the system's icons follow the scheme. A part that is dark in
every scheme, as around a video, says so with `.scheme(Scheme::Dark)`.

### Run another program?

`std::process::Command`, in `cx.spawn_blocking`. It runs in the app's own sandbox, and so
with no more rights than the app.

## Words

### Show text in the person's language?

`t!("message-id")`, with the message in `i18n/en-US/main.ftl`:
[Words and languages](../../handbook/src/dukui-words.md).

### Show text that the person typed?

`Text::data(&self.name)`. It is shown as it is, whichever way its letters run.

### Write a number or a date?

`format::number(..)`, `format::date(..)`: [Numbers, dates and
names](../guides/formats.md).

## Making it

### See a change at once?

`dukovo preview` for a view of yours, and `dukovo run --watch` for the app on a Dukovo.
Both build as you save and go on where they were.

### Test a button?

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:test}}
```

### Have an AI client help me?

`dukovo mcp` gives it these pages, the checks and pictures of your app:
[The SDK](../../handbook/src/sdk.md#ai-clients).

### Give the app to a friend?

`dukovo pack` writes one file, `target/dukovo/NAME-VERSION.dkv`. For more than one
friend, [publish it](../../handbook/src/publishing-an-app.md), and they get updates too.

### Let others check that a package is made of my source?

Pack it with `dukovo pack --reproducible`, and they get the same file from the same
source on Linux, macOS and Windows:
[A package that others can make again](../../handbook/src/publishing-an-app.md#a-package-that-others-can-make-again).
