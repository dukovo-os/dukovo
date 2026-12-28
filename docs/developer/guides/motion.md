<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Motion and sound

The system moves what it can by itself: menus, dialogs, tabs and a list whose rows
change places. Add motion where it answers a question: where did this come from,
where did it go, what changed?

## Move to a new place

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/moving.rs:Motion}}
```

`.animate` carries an element from what the last view showed to what this one
does: its place, its size, its opacity and its turn. There is nothing to start or
to stop. Change your state in `run` as always, and a change in the middle of a
motion goes on from where the element is.

`Motion::Short`, `Medium` and `Long` are the system's own times, 100 to 240
milliseconds. A spring has no fixed time and keeps its speed, which is right for
what a finger or the pointer lets go of.

## Come and go

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/moving.rs:Transition}}
```

A row that is added fades and grows into the list, and does the opposite when it
is gone. In a list of your own making, `.key(id)` tells which row is which.

## Frame by frame

A drawing of your own asks for each [frame](drawing.md) while it moves. Two
helpers give it the system's feel, `ease` for a fixed way and `Spring` for a goal
that changes:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/moving.rs:ease}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/moving.rs:Spring}}
```

## Less motion

Some people get dizzy from motion, and turn it off for all apps. `.animate` and
`.transition` follow that. In a drawing, ask:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:motion}}
```

Let the change happen at once then. A picture that plays by itself stands still
until the person starts it.

## Work that takes a while

Motion must not hide a wait. Show `busy` when you cannot tell how long it takes,
and `progress` when you can, with the taskbar's
[`.taskbar_progress`](elements.md):

![A bar that shows how far the work is](picture:userspace/programs/sdk/examples/src/reference/widgets/values.rs#progress_picture)

## Sound

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/sounds.rs:Sound}}
```

`Sound::Done`, `Error`, `Warning` and `Message` are from the person's sound theme,
and silent when they turned sounds off. Play one for what the person waits for
while they look elsewhere, and none for a press: the picture says that.

For a sound of your own, put `chime.oga` in a folder `sounds`, name the folder in
`bundle.toml` as [pictures](pictures.md) do, and play `Sound::asset("chime")`.
What reaches people while no window shows is a
[notification](../../handbook/src/dukui-notifications.md), which has its own sound.

## Touch

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/motion/sounds.rs:Haptic}}
```

A touchpad or a pen that can gives a short tap, as when a dragged picture lines
up with another. Others do nothing, so never let a tap say something alone.

## Test it

A `TestApp` has a clock of its own that stands still until you move it, so no
test waits: `app.advance(Duration::from_secs(1))`.

## Troubleshooting

- **A row jumps and does not glide**: it has no `.key(..)`, or its `.animate` is
  on an element inside of it.
- **It only fades in, and never out**: the whole list went with it. A transition
  runs when the element goes and its parent stays.
- **Everything moves at the start**: `.transition` does not run for the window's
  first view, but it does for what a task brings a moment later. Show
  [placeholders](elements.md) until then.
