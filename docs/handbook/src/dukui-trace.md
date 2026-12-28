<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Finding what is slow

When a scroll stutters or a button answers late, `dukovo trace` shows what the
app did in that moment. It runs the app on a Dukovo as `dukovo run` does.
Do what was slow, then close the app, and a window shows the whole run.

```
$ dukovo trace
```

## Read a trace

Time runs from left to right, with a lane each for what you did, the frames,
the app's threads, its files, the services it asked and the network. The
wheel goes closer, and a drag chooses a stretch.

A frame that came late is drawn in another color. **Only late frames** hides
the rest. Choose one, and below it stands what ran in it: the command, the
calls it made, and what they waited for. The side says which line of your
code a call came from, and a press on it opens your editor there.

Where DukUI knows a better way, it says so. The most common case is work that
holds up the window: a file read in `run` or `view`. Give it to a task
([Tasks and subscriptions](dukui-subscriptions.md)).

## Name your own work

The app's commands, views, layouts and frames have their names already. Name
a stretch of your own with `dukui::span!`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/testing/chores.rs:span}}
```

It lasts to the end of the block it is in. Hold it in a variable: `let _ = ..`
would end it at once. An app that is packed has nothing of it.

## Trace what people get

An app that is built to run at your desk is slower than the one you publish.
To see how long things take in that one:

```
$ dukovo trace --profile trace
```

Being watched costs time too. The window says how much.

## Keep one, or send it

```
$ dukovo trace --save slow.dktrace
$ dukovo trace slow.dktrace
```

The second line opens it, on your computer or a colleague's. A trace has the
names of files, services and addresses. It has nothing of what was read or
written, unless you ask for the first bytes of each call with `--data`. The
file of such a trace is yours alone to read: look through it before you send
it.

`--summary` prints the ten calls that took longest and each late frame, for a
terminal or a CI job. `--export chrome` writes the JSON that
<https://ui.perfetto.dev> opens.

## Troubleshooting

- **A call has no line of code.** None of the app's own code led to it: DukUI
  or a thread of its own made it.
- **The trace says that calls were lost.** The app made more than could be
  written down. Do only what was slow, and close it.
- **It is slow on people's computers and not on yours.** Give the test
  machine less: `dukovo trace --cpus 1 --memory 2048`.
