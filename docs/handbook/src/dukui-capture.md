<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Capturing the screen

A call shares a window, a recorder films a lesson, a tool takes a picture of a part of the
screen. Your app asks with `cx.capture`, and the person picks what it sees on a picker of the
system's own. Your app gets the frames of what they picked, and never learns which other
windows there are.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/capture.rs:app}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-capture.ftl:teaching}}
```

## Asking

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/capture.rs:ask}}
```

A request carries a reason: your own sentence on what you do with the frames. The first
capture asks the person whether your app may capture at all, and quotes it. After that each
capture shows the picker at once.

Three things have to be there:

- `screen.capture` under `[permissions]` in `bundle.toml`, with a `why`, as
  [Permissions](dukui-permissions.md) shows.
- `#[command(uses("screen.capture"))]` on the command that asks. A test fails without it.
- A press of the person's. Ask from the command of a button, a menu or a shortcut, and load
  what you need afterwards. In a command of an AI client, a web page or a timer the answer is
  `CaptureError::NotThePerson` and nobody is asked.

## What the person picks

Without more the person picks from the screens and the windows.
`.sources(CaptureSources::WINDOWS)` leaves the windows alone. A window is captured whole, also
where another covers it, and the capture follows it as it moves and grows.

| Request | What comes of it |
| --- | --- |
| `CaptureRequest::stream(why)` | A `CaptureStream`, for as long as you keep it |
| `CaptureRequest::screenshot(why)` | One `Image`. The person may also mark a part of a screen |
| `CaptureRequest::restore(&token)` | A stream of what they picked before, without the picker |

`.cursor(..)` says where the pointer is: `Drawn` in the frames, `Hidden`, or `Metadata`, which
gives its place as `frame.pointer()`. `.max_rate(30)` takes no more than 30 frames a second, up
to 240.

A command takes a picture as `Carried<Result<Image, CaptureError>>`, since an `Image` cannot
be compared.

## Reading the frames

Read the frames in a task, never in `run`: a frame of a large screen has many megabytes.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/capture.rs:frames}}
```

`frame.read(&mut pixels)` copies the rows without a gap, four bytes a pixel: blue, green, red
and cover, in sRGB, the colors multiplied by the cover. `frame.image()` makes an `Image` of it.
`frame.size()` changes when the person makes the window larger, so look at it each time.
`frame.changed()` lists the parts that are new, and `frame.time()` says when it showed.

A frame comes only when something changed: a still window costs nothing. The system draws the
next one into the place of a frame that you dropped, and lends you two at the most. So a slow
reader gets fewer frames and never old ones. Drop a frame as soon as you have read it.

`capture_view(&stream, description)` shows a small picture of what goes out, so that the person
sees what others see. It is drawn at most fifteen times a second, and takes no frame away from
your task.

## When it ends

The capture ends when you drop the stream and its clones. A task that reads the frames does not
keep it. It can also end by itself, and `stream.ended()` waits for that:

| `CaptureEnded` | What happened |
| --- | --- |
| `StoppedByPerson` | They pressed Stop on the sign that the system shows, or in the taskbar |
| `Gone` | The window closed, or the screen was unplugged |
| `TakenBack` | They took the permission back in Settings |
| `Away` | They locked the session or left it, or the window server ended |
| `Failed` | The system could not go on |
| `Dropped` | Your app dropped the stream |

`frames.next()` gives `None` then. Do not ask again by yourself: offer the button. Do nothing
on `Dropped`: it may arrive when your next stream goes on already.

## Going on later

`stream.token()` has the same window or screen captured again without the picker. Keep it, for
instance in a stored model, and pass it to `CaptureRequest::restore`. A token counts once, so
take the next one from the new stream. It holds until the person signs out, presses Stop or
takes the permission back. After your app was started again it holds only where the person
allowed the capture for good, not for one time. The person still has to press something, and
the sign shows as always. Where the answer is `CaptureError::Gone`, ask with
`CaptureRequest::stream`.

## What is never in it

Some things are left out of every capture, whoever asks:

- the system's own questions, such as for a password or a permission
- windows that an app marks as private, and those that the person keeps out from the window's
  menu, which show as a plain plate
- windows of an app that runs as administrator
- notifications
- the picker and the sign themselves

An app cannot ask for these, and cannot see that something was left out.

## Testing

`answer_capture` picks for the person: a window by its title, `Screen`, `Area(width, height)`
or `Canceled`. The test's window shows a pattern that moves with each `advance`.
`stop_capture()` presses Stop, and `set_permission` with `Denied` takes the permission back.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/capture.rs:test}}
```

To try it with real windows, start the app from its bundle on a Dukovo.

## Troubleshooting

- **The answer is `NotNow` and no picker showed.** The command ran too long after the press, as
  when it waited for the network first, or another picker is open. Ask first and load after. The
  app's log says `the person was not asked what to capture`, and the desktop's own log says which
  of the two it was; dukovo-capture(7) shows how to read it.
- **The answer is `NotAllowed`.** The person said no, or `bundle.toml` does not name
  `screen.capture`: then a debug build ends with `which the app's manifest does not name`. A
  program that runs outside a bundle is never allowed to capture.
- **One or two frames come and then none.** Your task keeps the frames, for instance in a list.
  Copy what you need with `read` and drop the frame.
