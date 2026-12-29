<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Colors and themes

The desktop is dark, light or in high contrast, as the person likes it, and may
change while your window is open. An app that uses the widgets follows without a
line of code. This guide is for the colors you add.

## Name a purpose, not a color

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/style/colors.rs:Token}}
```

A `Token` is a color by what it is for. Each scheme has its own value, and each
pair that belongs together reads well in all of them:

| For | Token |
| --- | --- |
| Text, and text that matters less | `Text`, `Muted` |
| What is picked, or the one bar that counts, with text on it | `Accent`, `OnAccent` |
| It went well, take care, it failed | `Ok`, `Warn`, `Bad`, and `OkSoft` and so on as a ground |
| A page, a panel on it, a sunken track | `Page`, `Pane`, `Sunken` |
| A line around a ground, and around a control | `Border`, `Control` |

Text on a page needs no color: `text(..)` has the right one, and `.caption()` the
quiet one.

## Colors that people choose

A calendar, a tag or a player has a color of its own. Offer the theme's twelve,
which keep apart from each other and from the ground in every scheme:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/style/colors.rs:NamedColor}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/style/colors.rs:DataColor}}
```

Keep the `NamedColor` in the person's data, not its red, green and blue. `swatch`
shows one, and `.marker(color)` marks a row with it. `DataColor::Any` holds a color
from elsewhere, as a calendar's from a server, and is made lighter or darker where
it could not be told from its ground.

## Never color alone

About one man in twelve, and some women, tell certain colors apart badly, and high contrast has
hardly any. Say it a second time with a word, an icon or a shape: a red amount
also has a minus sign.

## A part with a scheme of its own

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/style/surfaces.rs:Scheme}}
```

Everything inside takes the colors of that scheme. This is for what is dark by
its nature, as the controls over a video. Whoever wants high contrast has it
there too.

## A color from a text

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/style/colors.rs:ColorError}}
```

`Color::parse` reads `#2060b0`, `rgb()`, `oklch()` and `color()` as CSS writes
them. In code, `Color::hex("#2060b0")` in a constant is checked by the compiler.
`Color::mix` blends two colors as the eye expects it, without the gray in the
middle.

## See it in every scheme

```sh
dukovo preview
dukovo preview --png pictures
```

The first shows your app beside itself in the other schemes, at large text and
from right to left. The second writes a picture of each into the folder
`pictures`. `dukovo check` measures the contrast of all the text in your
previews and names the text that is hard to read, with the line of code.

## Troubleshooting

- **`contrast` in `dukovo check`**: a fixed color is on a ground that changes.
  Take a token for both, or for neither.
- **A drawing keeps its old colors after the scheme changed**: the colors were
  read in `run` and kept. Read them with `cx.color` while drawing.
- **There is no accent color to set**: it is the person's choice, for all their
  apps. Show your app's own color in its icon and pictures.
