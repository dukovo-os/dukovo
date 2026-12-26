<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 8. Tests

After this step `dukovo test` uses the app as a person does and checks what it
shows and writes.

Add this to `src/main.rs`, below `mod store;`:

```rust
{{#include step-8/src/main.rs:mod-tests}}
```

## A start with files

Put the tests in `src/tests.rs`:

```rust
{{#include step-8/src/tests.rs:started}}
```

`TestApp::new` starts the whole app without a display, with a data folder of
its own. `settle` waits until the reading of the notes is done.

## Typing a note

```rust
{{#include step-8/src/tests.rs:type}}
```

The test finds the button by its role and its name, the two things a screen
reader says. `type_text` goes to what has the focus, which New gave to the
editor. The last line reads the file.

## Delete and undo

```rust
{{#include step-8/src/tests.rs:delete}}
```

The first assertion holds the rule of step 6. The rest follows one note out of
the list and off the disk, and back.

## A file that cannot be read

```rust
{{#include step-8/src/tests.rs:large}}
```

Failures deserve tests too. This one puts a file that is too large beside a
good one, and checks that the person is told and that the file is left alone.

![The app the tests start, with a note open](picture:docs/developer/learn/notes/step-8/src/main.rs#library)

## Try it

Run `dukovo test`. To run one test, give part of its name, as in
`dukovo test deleting`. Then break a rule, for example by taking `cx.undo` out
of `Delete`, and read how the failure says what the window shows.

[Testing](../../../handbook/src/dukui-testing.md) lists what else a test can
do, such as setting the time or the battery.

Next: [9. Finishing](9-finish.md).
