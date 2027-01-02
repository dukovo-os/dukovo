<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Tasks and subscriptions

Work that takes time runs as a task, away from the thread that draws.
Input that keeps arriving, such as a timer or a stream, is a subscription
that lasts as long as the state asks for it. DukUI starts and stops both, so
an app never cancels a timer by hand.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:search}}
```

## Tasks

`cx.spawn(future, make)` runs work off the UI thread and sends the result
back as a command. `cx.spawn_blocking` is for blocking calls and
`cx.spawn_compute` for work of the processor. Each has a form that reports
progress, such as `cx.spawn_with_progress`.

`.replacing(key)` cancels the earlier task with the same key, so that only
the latest search counts. A save uses `.latest(key)` instead: a write that
runs is never stopped halfway, only the newest one waits behind it, and the
app waits for it before it exits.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:save}}
```

## Timers and clocks

`subscriptions` lists what a component or a model wants now. DukUI reads it
after each view, starts what is new and stops what is gone.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:subscription}}
```

`every(interval, make)` fires at once, then each time the clock reaches a
whole interval, so a clock and a mail check wake the machine once.
`at(time, make)` fires once. So does `after(delay, make)`, so long after the
state first asked for it: for a sheet that shows only when something takes a
while. A pause in typing is `after(delay, make).key(typed)`, which begins anew
with each letter. `frames(make)` fires before each frame, for an animation the
app draws itself, so ask for it only while something moves. `changes` follows a
model and `watch(file, make)` a file or folder, also when another takes its place,
when a folder above it moves, and when the drive it is on goes and comes back.
`watch_tree(folder, leave_out, make)` follows a folder with all that is in it,
[as the files page shows](dukui-files.md#follow-a-folder-with-all-in-it). Two
subscriptions that would be the same need different `.key(..)`s.

## Streams and reconnection

`stream(key, factory)` turns a stream, or a future that connects and gives
one, into commands. The key holds what the stream depends on, so a new
address is a new stream. `.reconnect(Backoff::standard(), make)` connects
again after a failure or an end, waiting longer each time, and sends each
`Connection`: `Open`, `Retrying` with the wait and the reason, or `Offline`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:stream}}
```

For the stream of a service's client, use `service(client, make)`.

A press that opens something read from the disk would show one frame
without it. `.hold_frame(wait)` has the window's next frame wait for the
stream's first item, `wait` at most: 15 milliseconds are one refresh of the
display, are enough for a folder of a thousand files, and no person sees
them. What takes longer shows the app's own "Loading".

## Energy

While none of a component's windows can be seen, its timers pause and its
reconnecting streams are not connected. Each fires or connects once a window
shows again, and missed times are not made up. A model's subscriptions
always go on. `.in_background()` keeps one going, for work such as a mail
check that ends in a notification.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:background}}
```

`.tolerance(late)` lets a timer wait for a wake-up the machine makes anyway.
`system::power()` tells the source, the charge and whether the machine saves
power.

## Memory

A component or a model that holds what it can make again implements `trim`.
DukUI drops its own caches first, then calls it: when the app has not been
seen for a while, when memory is low, and before the system ends programs.
Give back caches and previews, never anything the person made or chose.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:trim}}
```

The app learns that memory is short, or that the machine runs hot, when it is awake anyway, at most
once in ten seconds, so an idle app is not woken for it. Heat is `system::power().thermal()`:
`Nominal`, `Fair`, `Serious` or `Critical`. From `Serious` on, slow down what you do for show, such
as a preview's frame rate. A test sets it with `set_power`.

## Network

Talk to a server of the web with the crate `web-client`
([Apps and servers](dukui-network.md)), and to others with `std::net` in a
blocking task. Name the permission `network.outbound` in `bundle.toml`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:server}}
```

`system::network()` gives `connectivity()`, `online()`, `metered()` and
`constrained()`, and needs no permission. A view that reads it is built
again when it changes, so a banner that says the computer is offline comes and
goes by itself. Before a large download on a metered network, ask the person.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/tasks.rs:network}}
```

## Troubleshooting

- A timer stops in a hidden window: that is the pause for energy. Add
  `.in_background()` if the work cannot wait.
- A stream restarts at every change: its key changes. Keep in the key only
  what the connection depends on.
- A result is missing in a test: the task has not run. Call `settle()`.
