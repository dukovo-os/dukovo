<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0874. A button's name shows after a rest, and its fill fades in

- Status: Accepted
- Date: 2026-11-29

## Context

A frame has three buttons marked with drawings: a line, a square, a
cross. Most people know them. A person new to a desktop, or one who
reads the screen through a magnifier, does not, and nothing on the
screen said what a button does before it was pressed.

A button under the pointer changed its fill from one frame to the
next. On a pale frame, with fills of the light scheme's own, the
change is larger than it was on the dark one, and a pointer crossing
the three buttons made them flash.

## Decision

- **A pointer that rests on Minimize or Close for half a second is
  shown the button's name** in a tip: a small box six pixels under the
  button, in the middle of its width, or as near to that as keeps it
  whole on the screen. The words are Minimize, Maximize, Restore and
  Close.
- **Maximize has its name at the head of the picker of layouts**,
  which shows under it after the same rest (ADR 0727): Maximize, or
  Restore for a window that fills its screen.
- **A tip is not a hold.** The keys go to the program that had them,
  and the pointer does what it did; the tip is a picture over the
  windows.
- **A tip goes** when the pointer leaves its button, when a mouse
  button or a key goes down, when the look changes, and when its
  button is no longer where it was: the window moved, changed or went.
- **A key spends the rest.** After a key went down no tip comes while
  the pointer stays on the button, whether the tip had shown yet or
  not: a person who types is not asked whether they want a name. The
  picker of layouts comes all the same.
- **A rest begins with the pointer's own motion.** A button that
  comes under a pointer that does not move, as when a window is
  brought back, lights and is not named.
- **A button's fill fades** to and from what it is under the pointer
  over 96 milliseconds, in steps of the frames that are drawn. A
  press shows at once. While a fade goes on each screen is due its
  next frame; once it is over nothing is due, and a desktop at rest
  draws nothing, a tip showing or not.
- **`look.motion` set to `reduced` makes the change at once**
  (windowd.json(5)).

## Alternatives

- **Tips at once.** A pointer crossing the bar would trail boxes.
- **A tip for Maximize beside the picker.** Two boxes under one
  button; the picker's head has the room.
- **Words in the buttons.** Three words in every bar, in every
  language's length.
- **A fade by a timer.** Frames between the screen's own are never
  seen, and a timer would wake a desktop that has nothing to draw.

## Consequences

- The names are English until the system has translations, where
  they are among the first words windowd looks up.
- Touch has no rest: when windowd takes touch input the names need
  another way to show, which docs/deferred.md records.
- The fade is the first thing in windowd that moves by itself. Its
  length is a constant of the library, not a key of the theme.
