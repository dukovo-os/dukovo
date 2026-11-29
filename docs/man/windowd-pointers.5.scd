windowd-pointers(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

windowd-pointers - a set of the desktop's pointers: a drawing for each shape, and the table that names them

# SYNOPSIS

_/system/resources/pointers/NAME/pointers.toml_

_~/.config/windowd/pointers/NAME/pointers.toml_

# DESCRIPTION

The pointer of the desktop (*windowd*(1), *KEYBOARD AND POINTER*) shows
one of fourteen shapes: the arrow, the beam between letters, the ring
of a program that is busy, the arrows over a window's edge. A set of
pointers is a folder with a drawing of each shape, and a table,
_pointers.toml_, that says which drawing is which shape (ADR 0877).

One set, *dukovo*, is built into the desktop. Its folder is installed
as _/system/resources/pointers/dukovo_, to look at and to copy from;
the desktop draws with what it has built in whatever is on the disk.

A person chooses a set by its name, *pointer.set* of *windowd.json*(5).
The desktop looks for a folder of that name among the person's sets,
then the system's, and lays the first it finds that has a table over
the built-in set shape by shape. A set therefore holds only the shapes
it changes:

```
~/.config/windowd/pointers/mine/pointers.toml
~/.config/windowd/pointers/mine/arrow.svg
```

```
# pointers.toml
[default]
file = "arrow.svg"
hot = [3, 3]
```

This set is the built-in one with another arrow. A folder named
_dukovo_ is laid over the built-in set too.

# SHAPES

A table of _pointers.toml_ is a shape, by the name programs ask for it
by, which is the name the CSS *cursor* property has for it:

[[ *Name*
:[ *What it shows*
|  *default*
:  The arrow.
|  *pointer*
:  A hand whose finger points: what is under it is followed, as a
   link is.
|  *text*
:  The beam between letters: text can be selected here.
|  *wait*
:  The program is busy and takes nothing.
|  *progress*
:  The program is busy and still takes the pointer.
|  *help*
:  Help is to be had here.
|  *move*
:  What is under the pointer moves with it. The desktop shows it
   while a window follows the pointer.
|  *ew-resize*, *ns-resize*
:  An edge is dragged to the left and the right, or up and down.
|  *nwse-resize*, *nesw-resize*
:  A corner is dragged up to the left and down to the right, or the
   other way.
|  *not-allowed*
:  What is asked for cannot be done here.
|  *crosshair*
:  A cross, for a point that must be exact.
|  *grab*
:  An open hand: what is under it can be taken hold of.

A program that asks for another of the property's names is shown the
nearest of these in meaning: *grabbing* the open hand, *col-resize* the
arrows left and right, *vertical-text* the beam, *no-drop* what is not
allowed, *se-resize* the corner's arrows. A name that has none near is
shown the arrow.

# A SHAPE'S TABLE

*file*
	The shape's drawing: the name of an SVG file in the set's folder.

*hot*
	The point of the drawing that points, across and down from its top
	left corner, in the drawing's own units: *[4, 2]* is the tip of the
	built-in arrow.

*mirrored*
	*true* shows the drawing with its left and its right exchanged, so
	that one drawing serves *nwse-resize* and *nesw-resize*. *hot* is
	the point as it is shown.

*turning*
	A second drawing that is drawn over the first and turns: *file*,
	its name, and *about*, the point it turns about.

```
[wait]
file = "wait.svg"
hot = [16, 16]
turning = { file = "wait-arc.svg", about = [16, 16] }
```

The turning drawing goes round once in 1.1 seconds, in 24 steps. Where
the person has asked for less motion (*look.motion*) it stands as it is
drawn.

# DRAWINGS

A drawing is an SVG file whose view box is 32 by 32
(*viewBox="0 0 32 32"*). It is drawn anew at each size the pointer
shows at, the size the person set times the scale of the screen the
pointer is on, so a line stays sharp and thin at 64 as at 24. Leave
a unit clear at each edge: a drawing is not cut to fit.

The pointer has a colour, *pointer.colour*. A drawing says which of its
parts take it with the *class* of a part:

[[ *class*
:[ *What the part takes*
|  *body*
:  The pointer's colour as its fill, and the colour of the pointer's
   edge as its line: the arrow, the hand.
|  *edge*
:  The colour of the pointer's edge as its line: the lines between a
   hand's fingers, the outer line of a cross.
|  *core*
:  The pointer's colour as its line: the inner line of a cross.
|  *dot*
:  The pointer's colour as its fill, with no line.

A part with none of these keeps the colours the file gives it, as the
ring of the built-in *wait* and the red of *not-allowed* do. Give the
marked parts a fill and a line in the file too, white and black, so
that the drawing looks right in any program that shows SVG.

A drawing is paths, shapes and gradients. Words in a drawing are not
drawn, since the desktop gives it no font: the question mark of *help*
is a path. A picture or a file that a drawing names is not fetched.

# MISTAKES

A mistake in a set never keeps the desktop from starting. A shape the
desktop does not know, a file that is not there or is not a drawing, a
drawing of another size and a point outside the drawing are said on
the desktop's standard error, by the table and the shape, and the shape
is the built-in set's:

```
desktop: /users/ada/.config/windowd/pointers/mine/pointers.toml: `default` is refused: arrow.svg: it is 64 by 64, and a pointer's drawing is 32 by 32
desktop: /users/ada/.config/windowd/pointers/mine/pointers.toml: `text` is refused: `hot` is (40, 1), outside the drawing
desktop: /users/ada/.config/windowd/pointers/mine/pointers.toml: `sparkle` is refused: a set has no shape of that name (windowd-pointers(5))
desktop: there is no set of pointers mine: no /users/ada/.config/windowd/pointers/mine/pointers.toml, no /system/resources/pointers/mine/pointers.toml; the pointers are dukovo's
```

A shape is tried on its own: one that is refused leaves the set's
other shapes as they are. A table that is not TOML is said so, and the
set is as if it were not there. A drawing or a table larger than 256
KiB is refused.

# CHANGING A SET

The desktop reads the set again with its settings when it is sent
SIGUSR1 (*windowd.json*(5)), and the pointer shows the new drawing at
once:

```
pkill -USR1 -x desktop
```

# FILES

_/system/resources/pointers/dukovo/_
	The built-in set's folder: its table, with a line on each key, and
	its drawings.

_/system/resources/pointers/_
	The system's sets, an administrator's to write.

_~/.config/windowd/pointers/_
	The person's own, looked in first.

# SEE ALSO

*windowd.json*(5), *windowd*(1), *windowd-theme*(5), *desktop*(1)
