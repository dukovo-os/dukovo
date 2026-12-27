<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Pictures and icons

A picture needs two things: where it comes from, and what it shows, for people
who do not see it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pictures.rs:image}}
```

## Where it comes from

| Source | For |
| --- | --- |
| `ImageSource::asset("welcome")` | A file in your project's `images` folder |
| `ImageSource::file(&file)` | A file the person picked or your app keeps |
| `ImageSource::held(image)` | Pixels that you have, such as a thumbnail |

PNG, JPEG, WebP, GIF and SVG work. The bundle takes the `images` folder with it
when `bundle.toml` names it:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_app.toml:files}}
```

A file is read and decoded away from the window's thread, at the size that shows,
so a list of large photos stays smooth. A picture from the web is a download to
your [cache folder](data.md) first, and then a file: it is still there when the
network is not.

## The room it takes

`Fit::Contain` shows all of the picture, and is what you get. `Fit::Cover` fills
its box and cuts off the rest, as for a cover. `.size_hint(160.0, 90.0)` keeps the
room free until the picture is ready, so nothing jumps.

## While it loads, and when it cannot

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pictures.rs:ImageFailure}}
```

`.placeholder(..)` shows something until the picture is there. `.failed(..)` is
asked for each reason that there can be, and `retry_button` loads it again.

## What it shows

Write what the picture tells, not that it is one: "Ada at the finish line", not
"Photo". A picture beside words that say the same is decoration, and the screen
reader passes over it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pictures.rs:decorative}}
```

## Icons

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pictures.rs:icon}}
```

Icons come from the system's set, by name, and follow the scheme and the screen.
A name that does not exist stops a debug build. In a name that comes from
elsewhere, give another to fall back on:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pictures.rs:decorative_or}}
```

A command names its icon with `#[command(icon = "edit-delete")]`, and buttons and
menus show it. [Icons](../design/icons.md) says when to use one.

## Your app's own icon

`icon` in `bundle.toml` is a name from the system's set or a file, best an SVG:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_app.toml:icon}}
```

It is drawn from 16 pixels in a list to 256 in the Super menu, so look at it
small. `dukovo check` says when a file cannot be used.

## Pixels of your own

`Image` holds decoded pixels: make one from a camera's frame, scale it down, or
write it as a file. Do that in [`compute`](../../handbook/src/dukui-subscriptions.md),
not in `view`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/pixels.rs:image-Image}}
```

To draw with lines and shapes, read [Drawing by hand](drawing.md).

## Troubleshooting

- **The picture is not found**: the `images` folder is not in `[files]`, or the
  name has the folder in it. It is `asset("welcome")`.
- **A new picture shows the old one**: the file changed behind the app's back.
  Make its `ImageSource` again after a [watch](../../handbook/src/dukui-files.md)
  says so.
- **It is blurred**: a held picture is smaller than its place on a sharp screen.
  Hold it at twice the size, or use a file or an SVG.
