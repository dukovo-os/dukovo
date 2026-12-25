<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Subscriptions, tasks and energy

A subscription is input that lasts as long as the state asks for it.
`subscriptions` lists what a component or a model wants now. DukUI reads
it after each view, starts what is new and stops what is gone, so an app
never starts or cancels a timer by hand. It also reads it again when a
model or a part that it read changes, in a hidden window too, so no timer
sends an item that was removed.

## Timers and clocks

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:subscription}}
```

- `every(interval, make)` fires at once, then each time the clock reaches a
  whole interval, so a clock and a mail check wake the machine once.
- `at(time, make)` fires once.
- `after(delay, make)` fires once too, so long after the state first asked
  for it: for a sheet that shows only when something takes a while. A pause
  in typing is `after(delay, make).key(typed)`, which begins anew with each
  letter.
- `.tolerance(late)` lets a timer wait for a wake-up the machine makes
  anyway, and `.precise()` gives up sharing wake-ups.
- `frames(make)` fires before each frame, for an animation the app draws
  itself. Ask for it only while something moves.
- `changes` and `changed_keys` follow a model, and `watch(file, make)` a
  file or folder. `system::events(make)` tells of changes of the system.

`system::today()` is the date in the person's time zone. A view that reads
it is built again after midnight.

`at`, `after`, `every` and `frames` pass the time or the frame to `make`. Two
subscriptions that would be the same need different `.key(..)`s.

## Streams and reconnection

`stream(key, factory)` turns a stream, or a future that connects and gives
one, into commands. The key holds what the stream depends on, so a new
address is a new stream. `.reconnect(Backoff::standard(), make)` connects
again after a failure or an end, waiting longer each time, and sends each
`Connection`: `Open`, `Retrying` with the wait and the reason, or
`Offline`.

```rust
subscriptions![
    stream(("prices", url.clone()), move || prices(url.clone()))
        .reconnect(Backoff::standard(), PricesCommand::Connection)
        .map(PricesCommand::Quote),
]
```

`service(client, make)` does the same for the stream of a service's
client.

A press that opens something read from the disk would show one frame
without it. `.hold_frame(wait)` has the window's next frame wait for the
stream's first item, `wait` at most: 15 milliseconds are one refresh of the
display, are enough for a folder of a thousand files, and no person sees
them. What takes longer shows the app's own "Loading".

## Tasks

`cx.spawn(future, make)` runs work off the UI thread and sends the result
back as a command. `cx.spawn_blocking` is for blocking calls and
`cx.spawn_compute` for work of the processor; each has a form that reports
progress. `.latest(key)` cancels the task before it with the same key, so
only the newest search or save runs to its end.

## Energy

While none of a component's windows can be seen, its timers pause and its
reconnecting streams are not connected. Each fires or connects once a
window shows again, and missed times are not made up. `.in_background()`
keeps one going, for work such as a mail check that ends in a
notification. A model's subscriptions always go on.

`system::power()` tells the source, the battery's charge, whether the
machine saves power and how hot it runs. On battery DukUI caps the frame
rate of animations and holds back background tasks when the charge is low.

## Memory

A component or model that keeps what it can make again implements
`trim(level)`. DukUI drops its own caches first, then calls it: when the
app has not been seen for a while, when memory is low, and before the
system ends programs.

## Network

`system::network()` gives `connectivity()`, `online()`, `metered()` and
`constrained()`, and needs no permission. A view that reads it is built
again when it changes. Before a large download on a metered network, ask
the person.

## Troubleshooting

- A timer stops in a hidden window: that is the pause; add
  `.in_background()` if the work cannot wait.
- A stream restarts at every change: its key changes; keep in it only what
  the connection depends on.
