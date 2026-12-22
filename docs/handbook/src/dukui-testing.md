<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Testing DukUI apps

`TestApp`, in `dukui::testing` with the `testing` feature, runs an app with
no display. A test finds what a person sees by role and name and acts as
they would, so it also tests what a screen reader is told.

## A whole test

The clock's tests set the zone, the hour cycle and the time, then use the
button:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:test}}
```

`TestApp::showing(component)` shows one component. `TestApp::new(app)`
starts a whole `App`, with its models and windows.

## Finding and acting

- `find(role, name)` gives an element, with `value()`, `description()`,
  `items()`, `is_enabled()`, `reason()` and `is_checked()`.
- `expect(role, name)` and `expect_none(role, name)` assert.
- `within(role, name)` looks inside one element.
- `click`, `double_click`, `right_click`, `press("Ctrl+S")` and
  `type_text("..")` act as the person does.
- `run(command)` sends a command without a control.

## Time and waiting

Acting does not wait for tasks or streams: `settle()` does. The clock is
the test's own: `set_now(..)` sets it and `advance(duration)` moves it,
firing the timers on the way.

A test of a model alone needs no window. `testing::run(&mut model,
command)` returns the effects the command asked for:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/tests.rs:test}}
```

## Files, power, network and memory

`test_folder()` gives a folder removed at the end of the test (see
[Files in DukUI apps](dukui-files.md)). `set_power(TestPower::battery(0.1)
.saving(true))`, `sleep(duration)`, `set_network(TestNetwork::offline())`
and `trim(level)` try what a machine does. `set_text_size`, `set_scheme`,
`set_languages` and `resize` try what a person sets.

## What a command uses

A test fails by itself when a command's work uses an app permission that
the command leaves out of `#[command(uses(..))]`, or when the chain of a
command that scripts and AI clients can send does. No assertion is needed.

`chains()` gives a record of each chain: its commands, the `permissions`
it used, the `marks` it met and the `stricter` commands it reached, which a
client's chain is refused because the person is asked about them apart from
the first. `testing::run_as(origin, ..)` runs one command as a client or a
web page sends it, and its effects have `chain()` and `permissions()`.

The tests leave what they saw in `commands/.tests/`, where the bundle build
reads it (dukui-commands(5)). Keep that folder out of version control.
With `CI` set, `DUKUI_RECORD=1` writes it too.

## Golden images and accessibility

`snapshot("name")` compares the window with a stored image, and
`snapshot_in("name", Variants::SCHEMES)` does so in each color scheme. Run
the test with `DUKUI_BLESS=1` to write the images, and look at each one
before committing it.

`check_accessibility()` fails on what
[Accessibility](dukui-accessibility.md) lists. Call it in each state of
a window that a test reaches.

## Troubleshooting

- A result is not there yet: call `settle()` before the check.
- "leaves out of its `uses`": add the permission the failure names to that
  command's `#[command(uses(..))]`.
- A name is not found: the failure names what was there; names are the
  English messages unless the test sets other languages.
