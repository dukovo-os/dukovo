<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Games

A game is an app like any other. Its pages and buttons are views of a
component, and its field of play is one more element, `game_canvas`, which a
loop of your own draws on a thread of its own, a frame at a time.

## Make one

```sh
dukovo new comet --kind game
cd comet && dukovo run --watch
```

That writes [Comet](page:samples/comet), a whole small game: a ship at the
bottom of a night sky breaks comets before they land. Every example on this
page is a part of it. A game of yours does well to be cut the same way:

| File | What it holds | What it knows of |
| --- | --- | --- |
| `src/rules.rs` | What happens | Numbers and chance. No window, no clock |
| `src/look.rs` | The colors, and the shapes drawn in them | How large a comet is |
| `src/world.rs` | The loop: input to steps, and drawing | The rules and the look |
| `src/main.rs` | Pages, pause, what is kept, commands | The rules and the loop |

Its stages are in `stages.toml`. Change a number there and save: with
`--watch` the game starts again.

## The rules by themselves

A game is a value, and one step of it takes what the person does and says what
happened:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/rules.rs:fn step}}
```

Use whole numbers alone, and take chance from a `Random` that the game holds,
made from a seed. Then the same seed and the same input give the same game on
every computer. Name what happens in events, so that the drawing, the words
and later the sounds never have to look for what changed.

## The loop and its steps

The window gives the loop an input, and the loop sends the window commands.
`render` is called once a frame:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/world.rs:fn render}}
```

Screens run at 60, 120 or 144 frames a second, so never move the world by
the frame. `FixedStep` cuts the time into steps of one length, 240 a second
here, and hands each step the keys as they were then. A frame shows whole steps
alone, so take many: with few, a frame has one step and the next has two, and
what should glide shakes. Return `Next::Idle` when nothing moves: a paused game
then costs nothing.

Send the component what happened, not a command for each frame. Comet tells it
when a comet breaks or lands, at a pause and in the loop's last frame:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/world.rs:fn play}}
```

## What is drawn again

A frame should draw as little as it can:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/world.rs:fn draw}}
```

- `painter.backdrop(key, ..)` is what lies behind everything else: here the
  sky, the stars and the planet. It is drawn again only when the key, the
  view's size or the display's scale is another.
- `Sprite::draw` draws a thing once, and `painter.sprite` puts it in place.
  Only the parts of the screen in which a sprite moved are drawn again. Draw
  the sprites anew when the view's size, the display's scale or the colors
  change, or they are blurred.
- `painter.part(id, ..)` gives the same to a thing that is drawn anew each
  time, such as a number that counts.
- `FieldFit` puts the rules' own units in the view, whatever its size.

## Colors that all can see

Keep the colors in one place, and ask `frame.theme()` what the person wants.
In high contrast Comet takes the computer's own colors and tells things apart
by their shapes:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/look.rs:fn of}}
```

Text, and what a player must not miss, needs a contrast of 4.5 to 1 with what
lies behind it, and every other shape 3 to 1. A test keeps it so when you
choose colors of your own:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn what_is_played_with_stands_out_from_the_sky}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn brightness}}
```

Give what matters a shape as well as a color, let nothing flash, and with
`reduce_motion()` keep what flies about where it is.

## Keys by their place

A key is named by where it is, `KeyCode::KeyA`, so the keys under the left
hand move the ship on a French keyboard too:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/world.rs:fn input}}
```

What is held comes from the step. To let the person change the keys, keep
`GameKeys` with your preferences and show a `key_field` for each.

While the view has the focus it takes the keys before the app's shortcuts.
Name the ones it needs with `.keys(..)`, so that Escape and P still work:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/main.rs:fn view}}
```

Pause when the loop hears `InputEvent::FocusLost`: the person is doing
something else. On every other page one button stands out and has the focus, so
that Enter always goes on. A key pressed as the last ship is lost was meant for
the game, so Comet begins no new one in the first half second.

## Keeping a game

The game is plain data, so keeping it is storing it:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/main.rs:struct Kept}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/main.rs:enum KeptCommand}}
```

The loop's last frame has `InputEvent::Leaving`: the view goes, the window
closes, the session ends or `dukovo run --watch` starts the app again. A
command sent then still arrives, so the person finds the game where they left
it.

## Tests by seed

Rules with no window can be played a thousand times in a second. A simple
player is enough to find what breaks:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn play}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn a_thousand_games_keep_the_rules}}
```

The loop runs in a `TestFrame`, a frame at a time, with the events you give it,
and compares what it drew with a picture:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn playing}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn a_held_key_moves_the_ship_and_losing_the_keyboard_pauses}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/tests.rs:fn the_sky_looks_as_it_did}}
```

`dukovo test` runs them all. A picture that changed on purpose is taken with
`dukovo test --accept`.

## Fair to screen readers and AI clients

A person who can't see the field hears what `.describe(..)` says of it, at the
pace of a reader: the stage, the score and the ships, not where each comet is.
Plates, buttons and the strip are widgets, so they need nothing more.

An AI client is given the game's commands and queries:

```rust
{{#include ../../../userspace/programs/sdk/samples/comet/src/main.rs:struct Seen}}

{{#include ../../../userspace/programs/sdk/samples/comet/src/main.rs:fn status}}
```

- Tell a client what a person at the screen can see, and no more. Comet's
  answer has nothing of what comes next.
- Offer no command that steers while the loop runs. Going on after a pause is
  the person's to do, so it is `not_scriptable`.
- A command that throws a game away asks the person first: `always_ask`.
