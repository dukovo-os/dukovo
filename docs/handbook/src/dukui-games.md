<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Games

A game is a DukUI app like any other. Its pages, menus and settings are views
of components, and its field of play is one more element of a view:
`game_canvas::<R>(input)`, which a loop `R` of your own draws on the render
thread, a frame at a time.

This page builds a small whole game, in which apples fall and a basket catches
them. All of it, with its tests, is in `examples/orchard.rs` of the `dukui`
crate. The sections after it are about chance, fields with units of their own,
cards and pieces in the hand, the person's keys, powers that run out and
points that count up.

## The rules by themselves

Begin with the world and what one step does to it, with no window, clock or
picture in sight:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:rules}}
```

What comes next follows from the world and from what the person does, and from
nothing else. That is what lets a test play a thousand games in a second, a
kept game go on as it would have, and a fault happen a second time. Take no
time from a clock here, and no chance but from a [`Random`](#chance) that the
world holds.

What the person chooses before a game, such as its size or how hard it is, belongs
to the rules too, though a command carries it. Derive `CommandArg` for it there,
as [Components and commands](dukui-components.md#commands) says.

## The loop

The loop has the world and what it is drawn with. The component gives it an
input, and the loop sends the component commands:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:loop}}
```

- **`new`** makes the loop from the first input, when the view comes to be. It
  runs on the render thread, as everything of the loop does, so a loop may hold
  what can't leave its thread, and it can't reach the component.
- **`update`** has the input again whenever a later view gives another. A number
  in the input tells a new game from the same game with another setting.
  `Redraw::Yes` asks for a frame if the loop rests.
- **`render`** steps the world and draws it. It returns `Next::Frame` while
  something moves, and `Next::Idle` when nothing does: then no frame is made,
  and a game that is paused costs nothing. An event wakes it.
- **`frame.send`** sends a command to the component whose view the loop is in.
  Mark such a command `internal`. The component has it before the next frame of
  the window, so send what happened, a caught apple or a lost life, and not a
  command for each frame.

`FixedStep` cuts the time of a frame into steps of one length, 240 a second
here, so the world moves alike on every screen. A step has the input that
belongs to it. After a gap of more than a tenth of a second the world goes on
from where it was. Where a step is longer than a frame, `steps.part()` says how
far the picture is between the last two steps.

## Keys, the pointer and the mouse

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:input}}
```

- **What is held** is in `step.keys_down()`, by the keys' places. **What
  happened** is in `step.events()`, for a jump or a shot. Let the person change
  the keys: [the person's keys](#the-persons-keys).
- **While a game steers by the mouse**, `.pointer_lock(value, make)` on the
  canvas holds the pointer still and hides it, and `movement()` says how far the
  mouse went. The hold begins once the person has pressed a key or a button in
  the window.
- **The way out is always the person's.** When they press Super or go to another
  window, they have their pointer back, and the view sends `make(false)`, upon
  which the game pauses. On a tablet, in a virtual machine or with help from
  afar the pointer can't be held: `PointerLock::Refused`. So steer by
  `position()` whenever the pointer isn't `Held`, as here.
- **A right press** is heard by the loop as every press is, and also opens the
  `.context_menu` that is round the canvas. So turn or fire where
  `pointer.button()` is `PointerButton::Primary`, or none, as it is for a finger
  and a pen.
- **A menu of what was pressed.** Where a canvas draws several things, such as
  cards or the places of a map, let the menu's method take the press:
  `fn card_menu(&self, press: Option<Point>)` gets the place in the element, and
  `None` when a key asks, for what the keyboard is on. Give its commands what
  was pressed, `menu::item(SendOn(card))`. In the drawing, `cx.menu_press()` is
  the same place while the menu is open, to ring the card that the menu is
  about. A screen reader offers the menu on each part that `.accessible(..)`
  names, and the method gets the middle of that part. The part that is
  `State::Focused` is where the Menu key and Shift+F10 open it.
- **Pause at `FocusLost`.** The person does something else.

A gamepad is not read yet.

## Drawing

A loop draws with the `Painter`, as a `canvas` does, and three calls keep a full
screen fast:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:draw}}
```

- **`painter.backdrop(key, draw)`** is what lies behind everything else. It is
  drawn again only when the key, the view's size or the display's scale is
  another. The key holds what it looks like: the level's number, and `&theme`
  where it is in the theme's colors.
- **`Sprite::draw(size, scale, draw)`** draws a thing once, and
  `painter.sprite(&sprite, pose)` puts it in its place, moved, turned, sized,
  tinted or faded. Make sprites again when the size of a unit or the scale is
  another, as they are pictures in device pixels. Where a sprite moves, the
  rectangle around all that it draws is drawn again, light that is too faint to
  see included, so give a glow only the reach that shows. Clear room in its box
  costs nothing there, and sprites of one kind can have one size and one middle.
- **`painter.part(id, draw)`** is a thing among many. Only the parts of the
  screen in which a part or a sprite is another than in the last frame are drawn
  again, so a score that stays costs nothing.
- **`frame.theme()`** has the colors of the theme around the view, for what lies
  over the field, and says whether the person wants high contrast or less
  motion. `frame.text(..)` writes in the app's fonts, and `frame.layout_text(..)`
  measures first. Both take a string: `frame.words(&t!("points", points = points))`
  is a message in the person's language, with their digits.
- **`frame.late_for()`** says for how long the frames have come late, on a
  computer that is too slow for all the game draws. After about three seconds,
  leave out what the game can do without, and tell the person once.

## The window

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:app}}
```

- **`WindowKind::Game`** opens full screen, or in a window when it has a
  `.size`, and from then on as the person left it. F11 changes between the two.
  An app with a setting of its own for it says `.full_screen_when(value)`.
- **In full screen** no frame is round the window, so its bar of values can stand
  on the picture and the field have the whole height: `system::is_full_screen()`
  in the view says when. Give the bar a place above the field and one in an
  `.overlay(..)` over it, each an `Option`, so that the field keeps its own place
  and its loop goes on. Where the picture is dark in a light window too, the bar
  there is `.scheme(Scheme::Dark)`; over leaves or bricks it needs a ground, as
  `card(bar).over_scene()` gives it.
- **`.first_click(FirstClick::Ignored)`** on the `Window` has the click with
  which the person comes back from another program give the window the keyboard
  and nothing else. Say it where a press in a wrong place costs something: a
  tile that opens, a shot.
- **`.initial_focus()`** has the keys go to the game from the start, all of them
  unless `.keys(..)` says which.
- **`.no_input()`** has the loop only show, as a game that plays by itself behind
  the page it is begun from: it takes no key, no press and no focus.
- **`.rate(hz)`** draws fewer frames than the screen shows, for a game that has
  no need of all.
- **What lies over the field** and comes and goes, such as a plate while the game
  is paused, is `.overlay(cover, Anchor::Center)` with an `Option` for `cover`.
  The loop lives as long as its element keeps its place in the view. With
  `.overlay` in one branch of a `match` and none in the other, the element is in
  another place and the game begins anew, which a debug build says in its log.
- **Escape for a part of the window**, such as a way back that shows over the
  table: `.on_escape(command)` on it hears Escape while it shows, before the
  window's own, and no canvas needs to hear keys for it.
- **Escape in full screen** leaves it, before the window's shortcuts are looked
  at, so a command with `shortcut = "Escape"` that pauses a game in a window
  does not run there and the game goes on. Give the field
  `.on_escape(AppCommand::Pause)` while the game goes on: the first Escape
  pauses, and the second leaves full screen.
- **When the person goes to another program**, a game with a clock and no loop
  hears it by `system::events(make)` in its `subscriptions`:
  `SystemEvent::Left` is where its clock stops, and `SystemEvent::Returned` is
  the way back.
- **The one main button** is `.prominent()`: in a bar over the field as high as
  the controls beside it, and on a plate over a picture large, with
  `.control_size(ControlSize::Scene)`.
- **For a span of time** beside the loop, such as a second in which Enter does not
  count yet, give `subscriptions` an `after(duration, make)`. `cx.now()` is the
  clock on the wall, which the person can set back; how long something took is
  one `cx.steady()` taken from a later one.

### Plates over the field

`plate(title)` is what a game says over its field: a title, words, any element and
a row of buttons. `cover(plate)` shades the field under it, so that no press and no
key gets there, and gives the focus to the plate's button that is `.prominent()`,
for Enter to go on:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:cover}}
```

- **A press beside the plate** sends the command of `.on_press_outside(command)`,
  which goes on with the game as the plate's button does.
- **`.hiding(ground)`** covers the field whole, for a game that could be thought
  over while its clock stands.
- **A plate without a cover** leaves the field to be played, such as one that says
  how the game ended beside a **New Game** button.
- **Four buttons and more** of a cover stand one under the other, as a menu.
- **Over a field that is dark in every scheme**, such as a night sky, `.scheme(Scheme::Dark)`
  round the field with its plates gives them light words in the light scheme too.

### Colors of its own

A game's garden has colors that no theme has. They stand in a file with a set for
each scheme, which is built into the game and read once:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:colors}}
```

A test holds them to what a person can see. `assert_words_read` is for words, with a
contrast of 4.5 to 1, and `assert_shape_shows` for a shape, with 3 to 1 for one of
its colors:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:test-colors}}
```

## Asking the loop how it stands

The component knows what the loop last sent. For something it needs once in a
while, such as where the apple is for a person who can't see it, it asks: `asked`
in the loop's input is counted up, and the loop sends its answer from its next
frame.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:asked}}
```

`update` hears that the number is another and asks for a frame, so a game that is
paused answers too. The answer is a command, which comes a frame later. A query of
[an AI client](dukui-ai-clients.md) has its answer at once and can't wait for the
loop, so send what a query tells whenever it changes, as `Counted` does.

## Keeping a game

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:kept}}
```

A loop's last frame has the event `InputEvent::Leaving`: the view goes, the
window closes, the session ends or `dukovo run --watch` starts the app anew. A
command sent in that frame still arrives, and what it changes in a stored model
is written before the app ends. So the loop sends its world then, and the person
finds the game where they left it. The command goes to the component whose view
the game was in, which must still be there: keep the game from the window or from
a page that stays, and not from a page that goes with the view.

## A picture to share

`cx.picture_of(id, make)` takes a picture of an element as it is on the screen.
Of a game's view it is the last frame.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:picture}}
```

## Tests

**The rules** need no window. Play many games, each from its seed:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-rules}}
```

**The loop** runs in a `TestFrame`, a frame at a time, with the events you give
it. `game.content()` is the loop itself, `frame.sends()` has the commands it
sent, and `frame.snapshot(name)` compares what it drew with a picture in
`tests/golden/`. `game.set_scale(1.25)` has the frames drawn as on a display of
that scale, where a line between two pixels blurs, and
`InputEvent::pointer_down(at).by_finger(1)` is a touch of a finger instead of a
press of the mouse:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-frame}}
```

**What a frame costs** is in `frame.costs()` once you called `game.measure()`:
the time that one thread works for it, the time it takes on the threads that draw
a window, and the share of the view that is drawn again. `FrameCosts` has those of
many frames in a line for a table:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-cost}}
```

The share is the same on every computer, so a test can hold a game to it. The
times are those of this computer and of a `--release` build: print them with
`-- --nocapture` for the busiest moment your game has, in the largest window. A
display that shows 60 frames a second has 16 ms for each, and other programs need
some of that. A frame that takes long mostly draws too much again.

**The app** runs in a [`TestApp`](dukui-testing.md) with its loops in it.
`press_code`, `hold_code` and `move_pointer_by` play it, `advance_frames` lets
time go by, and `frame_sends` has what the loops sent:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-app}}
```

An answer of the loop is there after `settle()`:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-asked}}
```

### A fault that comes once in a hundred games

With `.recorded()` on the canvas, an app that `dukovo run` or `dukovo preview`
started writes down how it is played: the loop's input and each of its frames.
The file is `.dukui/play.jsonl` in the app's data, which the log names, and
`play-before.jsonl` is the game before it. When you see a fault, copy the file
into your project before the window of `dukovo preview` closes, which removes the
data of its app. A test then plays that game again, to the last bit:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-replay}}
```

Once the fault is mended, the test stays. A release build writes nothing.

## A game for everybody

A person who can't see the field has what `.describe(..)` says of it, and an [AI
client](dukui-ai-clients.md) has the game's commands and queries. Tell both what a
person at the screen can see, and no more. Make a type for that, and make it in
one place, so that a face-down card or the place of the next apple can't get out
by mistake:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:seen}}
```

A test with two worlds that differ only in what is hidden holds you to it:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/orchard.rs:test-seen}}
```

- Describe the game at the pace of a reader: "Level 8, 31 bricks left", and not
  where the ball is.
- In a game of thought, such as cards, make each card or tile a control with a
  name, or a move a command. Then a screen reader and a client can play it. A
  board that a canvas draws says its tiles with `.accessible(..)`, below.
- Offer no command that steers while a loop runs. A client plays at the pace of a
  conversation.
- Hold your own colors to what the eye can tell apart, in a test: with
  `assert_shape_shows` what is played with, and with `assert_words_read` words.
- Give what matters a shape as well as a color, and leave out shakes and flashes
  when `frame.theme().reduce_motion()` says so.

A board of many tiles is one canvas, and each tile is a node that a screen reader
finds, reads and presses:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:tiles}}
```

Give all the tiles each time, as a view does. The screen reader is sent the ones
that changed, so a press on a board of 960 costs it what a press on one of ten does.
Name a tile by what can be seen on it, and put what a click does in
`.on_pointer(..)`.

## Speed

The window's frame waits while the loop steps the world and draws it, so that
should take less than a quarter of the time between two frames: 4 ms on a screen
of 60 a second. A debug build says in its log, once, when a loop took longer. Look
first at what is drawn again:

- Something drawn anew in each frame that could be a sprite or the backdrop.
- Large areas with a blur, a shadow or a gradient that changes.
- Many calls of `painter.blend(mode, ..)`, `painter.layer(..)` or
  `painter.opacity(..)`. Each draws onto pixels of its own, which are as wide as
  the whole area that is drawn again, however small the thing in them is, and then
  lays them onto the rest. Draw all that blends in one way inside one call: a sky
  with a `BlendMode::Screen` for every cloud takes several times as long as one with
  a single call for all of them. A sprite that fades by its pose's opacity needs no
  such pixels.
- A `FixedStep` with more steps than the fastest thing needs.

Measure a release build. A debug build is many times slower. The rows `game` and
`game_full` of [DukUI's speed gate](dukui-speed.md#the-rows-of-games) hold DukUI's own
part of a busy frame.

## Chance

`dukui::Random` draws what a game leaves to chance: a shuffled deck, where
the next piece lands. Its draws follow from its seed alone, the same on
every computer and in every release, so a game is told by its seed and the
moves made in it, and a test plays the same game every time.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:random}}
```

- `Random::from_seed(seed)` starts a game. Take the seed of a new one from
  `cx.random()`.
- `Random::for_day(day, "name")` is the same for everybody on that day: a
  puzzle of the day.
- `below(count)`, `pick(items)` and `shuffle(items)` are each fair: every
  answer is as likely as any other.
- `split()` gives a generator of its own, for what must not change the game,
  such as how a picture is decorated.
- A `Random` is kept with serde, so a game that is saved half way goes on
  with the draws it would have had.

The method is written out in the reference of `Random`. It is not for
secrets.

## A field with units of its own

A board is 28 by 20 cells, whatever the size of the window. `dukui::FieldFit`
says where such a field lies in a canvas, and takes points both ways.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:fit}}
```

- `FieldFit::inside(field, view)` makes the field as large as it goes, its shape
  kept, in the middle.
- `FieldFit::whole_cells(columns, rows, view, scale)` makes each cell a whole
  number of device pixels, so that all cells look alike. A unit of the field
  is then a cell.
- `.lowered(by)` moves a fit down, for a field under values that stand on the
  picture: fit it into the view without their height, then lower it by that.
- `transform()` is for `painter.transform`, under which the game draws in the
  field's units. `to_field(point)` and `holds(point)` answer the pointer,
  and `place()` is the field's rectangle, for what is drawn round it.
- `clip(scale)` is that rectangle rounded out to whole device pixels, for
  `painter.clip`. A clip whose sides cut through pixels makes every sprite in
  it cost several times as much.

## Cards and pieces in the hand

A game of cards or tiles needs no loop: its pieces are elements of a view, and
DukUI moves them. Here the person plays a card from the hand to the table, and
takes it back:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:pan}}
```

- **`.gesture(pan())`** is for what the pointer takes and moves. It starts once a
  press has moved four pixels; a press that stays is a click like any other.
- **`.lifted(true)`** has an element go with the pointer, above everything
  else in the window and with a shadow. That sends no command and builds no
  view, so 13 cards of 104 follow the hand as easily as one. Every element that
  says it goes along: `run` decides which cards come with the one that was
  taken.
  A shadow of the theme lies under each of them. For a run of cards say
  `.shadow(Elevation::Flat)` on the cards, and have one more lifted element
  below them draw one shadow for all.
- **A pan of the whole table**: where one pane over the cards hears the pointer
  for them all, it has the `.gesture(pan())`, and the lifted card under the press
  is the one that lies over a landing.
- **A flick**: `panned.predicted()` is where the element would come to rest if
  it coasted on, for a page that turns or a puck that flies. `panned.size()` is
  the element's size to hold it against, and `panned.direction()` says which way
  its text runs. A canvas's `PointerEvent` has the last two as well.
- **`.landing(key)`** marks where something can be put down. `panned.over()` is
  the key of the landing the card covers most of, so the person need not aim
  with the pointer's tip. `.on_over(..)` says it on the way, for a ring round the
  pile that takes the card. Only what takes the card says `.landing`.
- **`.on_end(..)`** is sent once, however it ends. After Escape, a second button
  or a window that came between, `is_canceled()` is true and `over()` is none,
  so a game that acts on `over()` has nothing else to do.
- **The way home** is DukUI's. When `run` has put the card down, the view says
  where it is, and it flies there from the hand, at the speed the hand had: to
  its new pile, or back where it was.
- **`.transition_id(key)`** is who the card is. When a view has it in another
  row, pile or column, it glides there by its `.animate(..)`, and keeps the
  keyboard. One card has one key, all over the window.
- **A deal** is `.stagger(Duration::from_millis(20))` on the cards: those that
  move with one view set out one after another, in the view's order, the last
  within 300 ms.
- **`.on_settled(command)`** comes when the element has arrived, for what
  follows: the next card, or a sound.

- **`.gesture(long_press(command))`** is a finger that rests on the element,
  where a mouse has its second button: a flag on a tile, a look at a card. A
  ring round the finger fills until then, and a finger that lifts before is a
  tap. `long_press_at(..)` says where on the element it rests, for a board that
  is one canvas.
- **Another way to each.** Neither gesture is for the keyboard, nor for everyone
  who holds a mouse. Here a click plays the card, and what a long press does
  belongs in a menu, on a key or on a button as well.
  `app.check_accessibility()` in a test names what has none.

With reduced motion each card is where it belongs at once, and `.on_settled`
comes at once. A card in the hand still follows it.

A pan is a quick way for those who use a pointer. Never make it the only way:
above, the card is a button too, which a click, the keyboard and the screen
reader press.

In a test, `press_at`, `drag_to` and `release_at` are the pointer, and
`settle()` lets the cards arrive.

## The person's keys

A game reads its keys by their place (`KeyCode::KeyW`), so the same four keys
under the left hand move the player on a French keyboard. `GameKeys` holds
which keys do what, up to two for each action, and `key_field` is where the person
changes one.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:keys}}
```

- **The field's command** is `#[command(internal)]`: a script and a client have
  no way to write a key, and `dukovo check` refuses a command that they could
  see and never give.
- **In the game**, `keys.action(event.code())` is what a key does, and
  `keys.is_down(Action::Fire, event.keys_down())` whether an action is held.
- **A change** is `keys.set(action, place, key)`. A key belongs to one action:
  `set` takes it from the one that had it and returns that one, and
  `keys.missing()` lists the actions left with no key. With `.used_by`, the
  field names the other action first, and takes the key once it is pressed
  again.
- **The system's keys** (Super, Escape, F11, Print Screen, the sound and media
  keys) are never a game's. The field refuses them with the reason
  `GameKeys::refusal` gives.
- **The file** holds only what the person changed, so a later version's better
  first set reaches everyone who kept it. A `GameKeys` reads back only as a
  field of a stored type, over the value its `Default` gives, and in no list
  or option.
- **Where no canvas has the keyboard**, as while a plate lies over the paused
  field, `.on_key_of(&keys, Action::Pause, command)` on the page hears the keys
  of an action, so the key that paused the game goes on with it too. It comes
  before a shortcut of the same key and after a control that takes the key.
- **On the screen**, `code.label()` is what the key shows on the person's
  keyboard: `KeyCode::KeyW.label()` is "Z" on a French one. Use it wherever
  the game names a key.
- **In a menu**, `menu::item(command).game_key(keys.first_key(action, 0))` shows
  the key where a shortcut stands. It makes none: the game still hears the key.

## A power that runs out

A shield that lasts eight seconds is a meter that runs down by itself:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:runs-out}}
```

The bar goes from its value to the start of its range over the time given,
with no command and no new view while it does. It begins again only when a
view gives it another value or duration, or when it was not in the view, so
a game that redraws for its score leaves it running. While `held` it stands,
as for a pause. It sends nothing when it is over, since the game counts its
own time. The screen reader has its name and the seconds left, and announces
nothing. With reduced motion it steps once a second.

`.fill_color(color)` fills a meter in a color of its own, so that several powers
are told apart: a `NamedColor`, or the color of the picture beside the bar. It is
made lighter or darker where the track needs it, and high contrast keeps the
accent, so give each bar its picture and its name too.

## Points that count up

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/games.rs:rolling}}
```

- **`.rolling()`** on a text has its numbers count to their new values when a view
  changes them, from what shows at that moment. It takes six tenths of a
  second at the most, and less for a few points.
- **`.rolling_from(0)`** counts as the text appears too, for a page of results.
- **The words round the number** are the message's, so "1 point" and "2 points"
  are right on the way, in every language. A text whose words change shows
  the new ones at once.
- **Nothing beside it moves.** The digits are of one width, and the text takes
  the room of the last number from the start.
- **The screen reader** has the last number from the first moment, and none on
  the way. With reduced motion everybody has.

The number in the view is always the true one: a test expects "1,240 points"
as soon as the command has run. Before it takes a picture, `settle()` lets the
count arrive.
