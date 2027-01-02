<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Long work and progress

A window answers at once. Work that takes longer than a moment runs in a task, which reports how
far it is and can be stopped, and the window shows it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/progress.rs:backup}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-progress.ftl:words}}
```

## Running the work

`run` must never wait. `cx.spawn` takes a future, `cx.spawn_blocking` work that waits for a disk
or a service, and `cx.spawn_compute` work that computes. Each has a form `.._with_progress` whose
work gets a `Progress` to report through. `.on_progress(..)` receives the reports, at most one a
frame, and `.on_end(..)` hears why a task ended with no result. `cx.cancel(key)` stops the task
of a `.latest(key)` or `.replacing(key)`. A future stops at its next `.await`. Other work must
ask `is_canceled()` between its pieces, since nothing else can stop it. `.latest(..)` also has
the app finish the work before it quits, so a file that is being written has it
([Subscriptions, tasks and energy](dukui-subscriptions.md)).

## What to show

| What you know | Show |
| --- | --- |
| How far it is | `progress(fraction)` |
| Only that it goes on | `progress::busy()`, or the small `progress::ring()` in a row |
| That one button's work goes on | `button(..).progress(..)` on that button |
| Work with a name, an amount and something the person can do about it | `job_view` |
| Several of those | `job_list` |
| How full something is, which is not work | `meter(value, range)` |

A ring turns to show that something goes on, and says nothing of how much. For a value in a range,
such as storage used, take a meter. Where each row of a list has one, `.slim()` makes it a low bar
without a frame, so that the rows are easy to compare.

## A job the person can see

A copy, a download or a backup shows with `job_view`, and several with
`job_list`: an icon, a sentence whose names are bold, a bar, the amount, the
speed and the time left, and the buttons of its state. What a `Job` is not
given does not show. A `Pace` is fed with what is done and when, smooths the
speed and keeps the time left from jumping; let it `rest` while the work is
paused. The screen reader hears the start, each quarter, the end, and at once
a failure.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/work.rs:job_view}}
```

A window with much work, such as the one of Atlas, says more: `Job::plain`
leaves the icon out, `.status(..)` puts words of your own over the bar ("The
drive is full. Make room and go on"), `.button(..)` adds what no other button
says, and `.below(..)` holds what folds out, such as a small chart of
`pace.speeds()`. A job that did all but a part of its work is
`JobState::Partly`. In a `job_list`, the arrows go from job to job, Space
pauses one or has it go on, and Delete sends what `.on_delete(..)` was given,
which asks before it throws work away. What `.on_arrows(..)` was given tells
that the person goes through the list, for a window that closes by itself
once the work is done.

## What the kit does by itself

- A bar of a job that is not done stops short of the end, so that 100 percent means done. A job
  that is over is one line with what was done.
- Keys. In a `job_list`, Tab goes to a job and on to its buttons, the arrows go from job to job,
  and Space pauses it or has it go on.
- The screen reader hears the start, each quarter at the most, the end, and at once a failure. Say
  nothing yourself on top of it.
- Right to left, the bar fills from the right and the row mirrors.
- For a person who has less motion, a ring stands still. The shine of a busy bar goes on, since it
  shows that work goes on.

## Three faults people make

- **The window freezes.** The work is in `run`, or in a `view`. Move it into a task.
- **Stop does nothing.** The work never asks `progress.is_canceled()`.
- **The time left jumps about.** A new `Pace` is made with each report, or the view works the
  time out itself. Keep one `Pace` in the state, `feed` it, and `rest` it while the work is paused.
