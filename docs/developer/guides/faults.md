<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Finding a fault

Begin where the fault shows, and end with a test that fails. Then you mend it once.

## What you see as it runs

`dukovo run` writes the app's log to your terminal, each line with its time. Whatever
the app writes with `eprintln!` is there, and so is what DukUI has to say:

```sh
dukovo run
```

When the app ends badly, `dukovo run` says at which line and writes a report with the
message, the lines of code around it and the end of the log to `target/dukovo/`. The
last five are kept.

For what the app is doing at this moment, press Ctrl+Shift+I:
[the inspector](../../handbook/src/dukui-inspector.md) shows each command that ran,
with what and from whom, what it changed, the tasks that are running and what was
refused.

## Go back to the moment before

A debug build records what goes into it: each command, and what tasks and timers
brought. So a fault that you saw once can be seen again.

1. In the inspector, open **Commands** and drag along the line of time to the step where
   it is still right.
2. **What this step changed** says which field went wrong.
3. **Make a Test of This** writes a test into your project that plays everything up to
   there. Fill in its last line with what should be so.

**Save** writes the recording into a file, for a colleague or for later:

```sh
dukovo replay notes.recording
dukovo replay notes.recording --to 12
```

Values of a type `Secret` are left out of it, and everything else that was typed is in
it. So look before you send one.

## Look for faults that nobody saw yet

```sh
dukovo test --explore 5m
```

This plays with your app at random for five minutes: it presses, types, goes back and
undoes, and looks after each step for a panic, a rule of accessibility that is broken
and a view that does not come back after undo. What it finds comes with a recording
and a test to paste. [Testing](../../handbook/src/dukui-testing.md) shows how to mark a
test for it.

## A panic

A panic ends the app, and what the person did in the last half second may be gone. DukUI
opens the windows again that [`Restore`](reference:Restore) kept, but the person has seen
your app go away. So:

- Answer what can go wrong with a `Result` and an error that the person reads.
- Leave `unwrap` for what only a mistake in your code can bring, and use `expect` with
  a sentence that says why it cannot be.
- Use `.get(i)` for what a person or a file decides, and `[i]` for what you just counted.

A mistake in the use of DukUI, such as two rows with one key, is a panic in a debug
build, which names the line. A released app writes it to its log and goes on.

## On somebody else's computer

You were not there, so ask for what tells the most:

1. What they did, and what they saw.
2. The version, which is in About.
3. The log. In a terminal, the app started by its name writes it there:

```console
$ bundle run org.example.notes
```

With the same steps in `dukovo run --fresh`, which begins with no data, you see
whether it lies in the app or in what they have in it. Nothing of a person's app
reaches you by itself, and no such thing is sent anywhere.

## It is slow, or it uses much

[A trace](../../handbook/src/dukui-trace.md) says what held up which frame and at which
line. The inspector's **Memory** says what the app holds.

## Which part is at fault

| It fails | Look at |
| --- | --- |
| in `cargo test` too | your code: `run` and `view` |
| in `dukovo run` alone | what the sandbox refused. `dukovo run` says each refusal once, and all of them at the end. |
| in the installed app alone | the data that it has there, or what a release build leaves out |
| on one computer alone | the text size, the language, the scheme or the screen. The inspector's **Switches** set the app as if it were there. |

If it is DukUI, the SDK or the system, tell us with the smallest app that shows it:
[issues of the SDK](https://github.com/dukovo-os/sdk/issues).
