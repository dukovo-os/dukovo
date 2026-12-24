<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Testing

`TestApp` runs an app with no display. A test finds what a person sees by
role and name and acts as they would, so it also tests what a screen reader
is told. It is in `dukui::testing`, behind the `testing` feature, which a new
project turns on for its tests.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:app}}
```

## A whole test

`TestApp::showing(component)` shows one component, and `TestApp::new(app)`
starts a whole `App` with its models and windows. `find` and `expect` take a
role and a name. A name that is not found fails with a list of what is there.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:test}}
```

`click`, `double_click`, `right_click`, `press` and `type_text` act as the
person does. `within` looks inside one element, and `run(command)` sends a
command without a control.

## Time and waiting

Acting does not wait for tasks or streams: `settle()` does. The clock is the
test's own, so `set_now(..)` sets it and `advance(duration)` moves it, firing
the timers on the way. A test of a model alone needs no window:
`testing::run` returns what the command asked for.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/tests.rs:test}}
```

## The machine and the person

Try what a computer does with `set_power`, `sleep`, `set_network` and `trim`,
and what a person sets with `set_text_size`, `set_scheme`, `set_languages`
and `resize`. `test_folder()` gives a folder that is removed when the test
ends, for [files](dukui-files.md).

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/testing.rs:machine}}
```

## What a command uses

A test fails by itself when a command uses a permission that its
`#[command(uses(..))]` leaves out. You need no assertion. `mcp_call` calls a
command as an AI client would; see
[For AI clients](dukui-ai-clients.md).

The tests also write `commands/.tests/`, which the bundle build reads. Keep
that folder out of version control.

## Golden images

`snapshot("name")` compares the window with a stored image, and
`snapshot_in("name", Variants::SCHEMES)` does so in each color scheme. A
preview marked `#[dukui::preview(golden)]` is compared with
`tests/pictures/`. The images are the same on every computer.

A new or different image fails the test and names the old image, the new one
and one with the differences framed. When the change is what you meant, look
at it and take it:

```sh
dukovo test --accept editor
```

That takes the images whose names begin with `editor`. Where `CI` is set
none is taken.

## Random use

`explore` uses the app at random, as a person and a client could, and checks
it after each step. It fails on a panic, on an accessibility rule, on an
offered command that is refused, and on an Undo and Redo that change the
window.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:random}}
```

A failure prints its seed and a test with `.replay([..])` to paste into your
tests. `Explore` also takes `.fresh(app)`, to shrink a failure, `.skip(id)`
and `.check(..)`. To try many seeds, give the tests time:

```sh
dukovo test --explore 10m
```

## Troubleshooting

- A result is not there yet: call `settle()` before the check.
- "leaves out of its `uses`": add the permission the failure names to that
  command.
- A name is not found: names are the English messages unless the test sets
  other languages.
- A golden image differs: open the three files the failure names.
