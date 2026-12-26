<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Lists

A person scans a list to find one thing, then acts on it. Keep rows quiet, so that they can be read, and let the person choose first and act second.

![Right: Recipes with one selected, and a command bar that acts on the selection](picture:userspace/programs/sdk/examples/src/design/lists.rs#lists_right "Choose a row, then act on it.")
![Wrong: The same recipes with Open, Share and Delete buttons on every row](picture:userspace/programs/sdk/examples/src/design/lists.rs#lists_wrong "Twelve buttons compete with four names.")

## A row says what the thing is

Give a row its name and, below it in a caption, the one or two facts that tell similar things apart. Keep rows the same shape.

## Act on the selection

`.selection(..)` keeps what the person chose. A command bar, the context menu and the keyboard act on it. `.on_activate(..)` is Enter or a double-click, for what a person does most, usually Open. Put Delete on the list with `.offer(..)`, so that the Delete key removes what is selected.

## Keep the person's place

Give each row a key with `.key_by(..)`, from the thing itself and not from its position. Selection, focus and scroll then stay with it when rows are added or removed.

## Group and order

Order by what the person looks for: date for mail, name for recipes. `.sections(..)` puts headings over groups. A table suits things compared by several facts, and a tree things inside other things.

## Long lists

A list draws only the rows in view, so a large library needs no paging. Do not put it inside a `scroll`.

## What dukovo check looks for

- `names`: two controls share a name, such as a "Delete" on each card of a page. Rows of a list are told apart by their places.
- `drags`: rows can be dragged and no command does the same.
- `small-target`: a control in a row leaves a finger too little room.

## More

- [Lists, tables and trees](page:guides/lists)
- [list](reference:list)
- [table](reference:table)
