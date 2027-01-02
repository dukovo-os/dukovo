<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1091. Standard widgets for what apps keep drawing by hand

- Status: Accepted; built in part: notes at the window's foot (Phase 23a, 4b-1); meters, avatars, cards, status pages, key caps, the calendar, placeholders, the canvas and the custom widget API (Phase 23a, 4b-3); the About window and its Licenses page (Phase 23a, 5a); the eyedropper (Phase 27, ADR 1274); the font field and a flow of steps wait for Phase 27
- Date: 2026-12-21

## Context

Apps draw the same small things again and again, each a little
differently: a gauge of storage used, a person's picture or initials, a
raised card, the page that says a folder is empty, the keys of a
shortcut, a month to pick a day from, a sign that content is on its way,
a line that says "Link copied". Each could be built from the primitives
in an afternoon, and each copy then has its own colors, its own sizes
and its own mistakes with the screen reader. Apps also draw what no
widget does (a chart, a game board, a map), and that drawing needs the
input and the accessibility of a widget without the app writing a
widget.

This record covers the pieces that need a decision; the others are
widgets whose behavior follows from their section of the design.

## Decision

- **A meter is not a progress bar.** `meter(value, range)` shows a value
  in a known range, such as storage used, a battery or a password's
  strength. It never moves toward done, so it draws no shine and runs no
  loop. `.low(v)`, `.high(v)` and `.optimum(v)` cut the range into three
  regions as HTML's `<meter>` does, and the fill is the good color where
  the value lies in the region of the optimum, the caution color in a
  region next to it and the bad color two regions away. Color is never
  the only sign: a tick marks each threshold, the meter's tooltip says
  what its color means ("Needs attention"), and the screen reader reads
  the value with its range, names the region when it is not the middle
  one ("Storage, 81 percent, high") and gives the color's meaning as the
  meter's description.
- **An avatar's initials and color come from the name.** `avatar(&name,
  picture)` shows the person's picture, or the initials
  `format::person_name(&name, NameStyle::Initials)` gives, so a Japanese
  name gives its family name's first character and an English one two
  initials. The color is one of the theme's twelve named colors
  (`Token::Label(n)`) picked by 64-bit FNV-1a over the given name, a
  U+0000 and the family name in Unicode's composed form, a hash whose
  answer never changes and which reads nothing else of the name, so a
  person has one color in every app whether or not the app knows the
  name's language or a nickname, and the initials are black or white,
  whichever reads better on it. `.presence(..)` adds a dot, and the screen
  reader says the presence, so the dot's color is never alone.
  `avatar_stack(people)` overlaps several, each over the one before, and
  shows how many it leaves out.
- **A card is a button when it has a command.** `card(content)` draws the
  pane color with the theme's raised shadow, corner and border. With
  `.on_activate(command)` the whole card is one target with a button's
  hover, press and focus looks, Enter and Space, and in couch mode a focus
  target of its own; the screen reader reads it as one button named by its
  title, its first text, with the rest of its texts as its value (the
  command's label names a card with no text). The buttons inside it stay their
  own: an event a child handles never reaches the card. Without a command
  it is a group.
- **A status page is for a whole page or pane.** `status_page(icon,
  title)` takes `.description(..)` and `.command(..)` and centers an icon,
  a heading, a description and one button in the room it has: a folder
  with nothing in it, a search that found nothing, a lost connection. A
  list keeps its own `.empty(..)`.
- **A keys label draws a shortcut as key caps.** `keys_label(shortcut)`
  takes a shortcut as `#[command(shortcut = ..)]` writes it and splits it
  by the same reading the screen reader uses, so a modifier has the
  platform's name on its cap and the screen reader says it whole
  ("Control+Shift+S"). In high contrast a cap has a line all round and no
  shade.
- **A calendar sends commands, and today is DukUI's.** `calendar(date,
  make)` shows the month of `date` with weeks starting on the first day
  the person's settings name, and weekday names and digits in their
  language. A press on a day or an arrow key sends the command `make`
  gives for that day, as a slider sends its value; the header's chevrons,
  Page Up and Page Down move by a month, and Home and End go to the
  ends of the week. A calendar whose command cannot run is dimmed, takes
  no focus and says why. Today comes from DukUI's clock
  when the view is described, so the mark moves at midnight by itself and
  an app passes no "today". `.marked(days)` puts a dot under each day with
  something on it; only the days its grid can show are kept. The screen
  reader finds a grid whose value is the chosen day in full and may move
  it by a day, and in it a grid cell for each day, named by its date, the
  chosen one selected, whose default action chooses the day. Today's
  cell and a marked day's say so in their description.
- **Placeholders keep the window's shape while content loads.**
  `.placeholder_while(loading)` lays the element out, notes where each of
  its leaves lies and then draws a soft bar for each line of text and a
  soft block for each other leaf, so nothing jumps when the data arrive
  and the element's widgets keep their state. While it shows, its
  controls cannot be focused, hit or read, and the screen reader finds one
  busy node, "Loading". A collection's `.placeholder_rows(loading, n)`
  is the same for a list, grid list, table or tree with no items yet: `n`
  rows, never more than fill the view. The pulse runs through the widget's
  loops and holds still while the person reduces motion, since it only
  decorates the wait (section 17.5). In high
  contrast, where the placeholder color is the background's, each bar and
  block is outlined in the text color.
- **A canvas is the widget for drawing no widget makes.** `canvas(draw)`
  calls `draw` with the painter and a `CanvasCx` each time it paints, in
  logical pixels from its top-left corner and clipped to its place.
  `CanvasCx` gives the size, the scale, the theme's colors, high contrast
  and the text direction, lays out, measures and draws text
  (`layout_text`, `draw_text`, `text`, with a `TextLayout`'s size,
  baseline, hit test and caret), and draws the standard looks (`control`,
  `item`, `field`, `focus_ring`) so a custom control matches its
  neighbors. These are the context's rather than the painter's, as section
  22.1 writes them, because the painter is the renderer's and knows
  neither the fonts nor the theme.
  Input becomes commands, never changes of state: `.on_pointer(f)`,
  `.on_key(f)` and `.on_pad(f)` take a function of the event that answers a
  command or none, and `.on_gesture(..)` adds the pen's gestures and a double
  tap. A key reaches a focused canvas before any shortcut, and a key it
  answers no command for is left to the shortcuts and the window; a
  pointer event it answers none for goes on up, so hover and scrolling
  keep working around it. `.cursor(..)`, `.focusable()` and
  `.redraw_when(&key)` (which limits repainting to changes of `key`)
  finish it. An interactive canvas needs `.describe(text)` or
  `.accessible(nodes)`, and a debug build says so when it first shows.
  Each `CanvasNode` of `.accessible` is a node of its own under the
  canvas's, with its place, role, name, value, states and children, and
  the commands it gives for the reader's actions on it. A part that can
  move, come or go between views takes a `CanvasNode::key`, under which it
  keeps its node; the others are told apart by their order.
- **The custom widget API is behind `unstable-widget-api`.** The feature
  opens the `Widget` trait in `dukui::widget`, the contexts of a widget's
  build, update, layout, paint, event and accessibility calls (with
  `PaintCx`'s standard looks, `control`, `item`, `field` and `focus_ring`,
  and text laid out and drawn through the contexts), and `value_command`
  for a widget with a value. What a canvas names stays public without it:
  the events, `Look` and `LookState`, and the direction a region reads in.
  System apps enable the feature. The API's shape is not promised until
  apps other than the crate's own tests have used it; the crate's worked
  example is a rating widget built on it and tested there. A widget writes
  a node of its own for each part it draws (`Node::add_part`), keyed so
  the reader keeps its place, and the reader's action on a part reaches it
  with the key (`EventCx::part`). A custom widget does not yet tell the
  input method its text (`set_text_input` waits in docs/deferred.md with
  the rest of section 22.3's contexts), so it takes typed text as
  `Event::Text` alone; DukUI's own fields keep the path of ADR 1092.
- **Notes sit at the window's foot, and need a window.** `cx.show_note(text)`
  shows the bar the undo offer uses (`cx.offer_undo`) with a short text and
  no Undo, for something that happened and changed nothing the person
  would undo. `.command(command)` gives it one button, such as Show in
  Files. It follows the undo bar's time, which the person's
  accessibility timeout sets, its place and its rules for the screen
  reader, which reads it as a polite status. A newer note or offer replaces
  it. F6 moves the focus into the bar and back.
- **A note never asks a question and never holds an error.** A question
  is a dialog, an error an info bar.
- **Only a window shows a note.** A model's context has no `show_note` or
  `offer_undo`, since a model may run with no window to show it in.
  Tests read a note with `app.note()`.
- **The About window is the system's, and its Licenses page is the
  build's.** The standard `About` command opens one window in every app
  that does not handle it itself. It shows what the bundle's manifest
  says: the icon, the name, the version, the summary, the publisher, the
  license, the website and the support address. Its Licenses page lists
  every component of the bundle's `sbom.spdx`, and a component's page
  shows the notices that came with it and then the text of each license it
  names, from the bundle's `licenses/`. The bundle build gathers both and
  fails with the component's name when it cannot find a license
  ([0370](0370-ports-the-catalog-carries-are-packed-as-bundles.md)), so an
  app keeps no notice by hand. A program of the system shows the system's
  own list. The eyedropper of a color well is
  windowd's ([1274](1274-one-function-says-what-is-never-in-a-picture-of-the-screen.md)).
  The font field and a flow of steps are
  recorded here when they are built (Phase 27).

## Alternatives

- **A toast of the window server's.** The window server cannot know what
  the note's button runs, and a note's time must follow the app's
  accessibility setting.
- **A note from a model.** There may be no window, and a note nobody saw
  would have ended its time unread.

## Consequences

- An app gets these looks and what the screen reader says of them
  without writing either, and a change of the theme moves them all.
- A meter, a calendar and a card cost their app nothing in state: each is
  rebuilt with the view, and its widget keeps only what it must between
  views.
- The reader moves between a calendar's days and a canvas's parts as it
  moves between widgets: each part's node is numbered by the window, as a
  widget's is, and keeps its number under its key while it shows.
- A placeholder's pulse is one of the widget loops, which nothing moves
  until a widget can draw in a layer of its own (docs/deferred.md); until
  then, and always while the person reduces motion, its bars show still at
  full strength.
- The widget API may change until the feature is dropped; code that names
  `dukui::widget` is the system's own until then.
- An app says what happened in one call, and the person's timing and the
  screen reader's reading are the same in every app.
- The bar's time is five seconds (the undo bar's, in the API's first
  page) lengthened by `system::accessibility().timeout(..)`.
