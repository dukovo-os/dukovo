<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Previews of DukUI apps

`dukovo preview` shows your app on your own computer while you write it, on
Linux, macOS, Windows and Dukovo. It needs no test machine. Save a file, and
the window shows the change in a second or two, with the app where you left
it. dukui-preview(7) is its manual page.

```
$ dukovo preview
```

## Name the states worth seeing

A preview is a function that gives the app, or one component, in a state you
would otherwise click your way to. The [clock](dukui-components.md) has one:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:preview}}
```

The window lists it as "The calendar is open". Write one for each state that
is easy to forget: nothing yet, a thousand of them, a title that is too long,
an error. Sample data for them belongs beside the tests, which want the same.

The same functions serve twice more. `dukovo check` looks at each in every
theme, size and language, and says what a person could not read or reach.
With `#[dukui::preview(golden)]`, `dukovo test` compares its picture with
the one you accepted ([Testing](dukui-testing.md)).

An app that is packed has none of them.

## The window

The app in the middle is alive: press it, type in it, scroll it. Once you
press it, every key is the app's; F6 or Escape twice brings you back. Beside
it stands what it is shown with, such as the theme, the text size, the
language and the size of the window, and whether its permissions are granted.
A picture that is larger than its place moves with the wheel until you press
in it.

- **All at once** shows the preview in every look side by side. A press on
  one opens it.
- **Long words** is a language made of your English one, with every word
  longer. What does not fit in it will not fit in German.
- **Reader's view** lists what the screen reader says, in its order.
- **Differences** shows each golden picture that is no longer the same:
  before, now, and where. Take the new one or leave it.

The app's [inspector](dukui-inspector.md) opens with Ctrl+Shift+I. Go back
to a step there, and the app as it was shows in a window of its own beside
this one. **Make a Test of This** writes a test that begins at that step.

When the code does not build, the last picture stays, and the compiler's
message stands below it. A press on it opens your editor at the line.

`dukovo preview --png FOLDER` opens no window and writes the pictures.

## What happens when you save

Words, icons, pictures and `bundle.toml` are read again by the app that runs.
For code, `dukovo` builds the app, starts the new program beside the old one
and gives it a recording of all that entered the old one: your presses, what
its tasks brought, the time. The new program runs the same commands and takes
the old one's place. A changed struct, a new field or a new command needs
nothing more from you.

A line under the app says when the past does not fit the new code:

```
Kept up to step 214 of 230: `AddNote` takes one thing more
```

The app then stands at step 214. `dukovo run --watch` does the same on a
Dukovo, with the sandbox and the services around the app.

What makes an app keep its place:

- State lives in components and models, and `run` alone changes it. What is
  in a `static` is gone with each build.
- The time and random numbers come from `cx`, which gives them again as they
  were. An app that calls `SystemTime::now()` can end up elsewhere, and the
  line then says from which step.
- What a command carries can be written down: DukUI's types can, and a type
  of yours with `#[derive(CommandArg)]`, or with serde's `Serialize` and
  `Deserialize`. [Testing](dukui-testing.md) has a test that proves it.

## What is not real

A previewed app has a data folder of its own and a home with a few sample
files, which are removed with it. Its permissions are asked for with the real
card, and you pick the answer. A notification shows over the app with
"Preview" on it. What needs more of a Dukovo, such as the keyring, search or
another app, answers as on a Dukovo that has none: try that with
`dukovo run`.

Code that goes past DukUI is not held back: a path you write to by yourself
is written to.

## Troubleshooting

- **The window lists nothing.** The app has no preview yet, and the window
  shows the app itself and four lines to copy.
- **A preview ends as it starts.** The window shows its message. A preview
  runs as a test does, so `dukovo test` with its name fails in the same way.
- **The app starts from the beginning after each change.** The line under
  it says why. A command that carries a type of yours without serde is the
  usual reason.
