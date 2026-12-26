<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Empty places

A new app has nothing in it, and that is what the person sees first. Say what will be here and how to put the first thing in.

![Right: A centered page that says No photos yet, with an Import photos button](picture:userspace/programs/sdk/examples/src/design/empty.rs#empty_right "What is missing, and the way to begin.")
![Wrong: The words 0 items in a corner of an empty window](picture:userspace/programs/sdk/examples/src/design/empty.rs#empty_wrong "A count, and no way forward.")

## Say three things

- A heading that names what is not there yet: "No photos yet".
- One sentence that says where things come from.
- One button for the next step.

`status_page(icon, title)` lays these out in the middle of the window, with `.description(..)` and `.command(..)`. Its button is the page's main button.

## Tell the reasons apart

An empty place has more than one cause, and each needs its own words.

| Cause | Offer |
| --- | --- |
| Nothing added yet | Add or import |
| A search found nothing | Clear the search |
| A filter hides everything | Show all |
| Something failed | Try again |

## The first run

Do not open a new app with a dialog or a sign-up form. Show the empty place, with its button, and let the person look around first.

## In a list

`.empty(..)` gives a list what to show when it has no rows. The command bar and the menus stay, so the person learns where things are.

## Do not fill the room

Leave out large pictures and tours. One line and one button are enough, and they give way to the person's own things as soon as there are any.

## What dukovo check looks for

- `refused`: with every permission and the network refused, the window shows nothing.
- `nameless`: an icon that is read has no description.

Nothing checks that an empty state exists. Write a preview with nothing in it and look at it in `dukovo preview`.

## More

- [Lists, tables and trees](page:guides/lists)
- [status_page](reference:status_page)
- [list](reference:list)
