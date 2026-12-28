<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Ways through an app

Pick by how many places there are, and by whether one is inside another:

| The app has | Use |
| --- | --- |
| Two to about six pages of equal rank | `tabs` |
| Many places, or places in groups | `nav_pane`, a pane at the side |
| Something inside of something, one at a time | `pages`, with a way back |
| A path of folders that people jump up in | `breadcrumb` |
| A list and the thing that is picked in it | [`split`](../../handbook/src/dukui-layout.md) |
| Details that few need | `disclosure` |

Where the person is, is state of yours like any other: an enum with a variant
for each place, and a command that sets it. A script or an AI client can go there
too, and a test says where it is.

## Tabs

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:tabs}}
```

The tabs are in the order of the enum's variants, one for each. Only the page
that shows is built. Ctrl+Tab and Ctrl+Shift+Tab go through them, and `.badge(2)`
shows a count that the reader says too.

## A side pane

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:nav_pane}}
```

`nav_section` sets places apart under a heading, and `nav_group` holds places
that can be folded away. In a window that may be low, `nav_pane_within` closes
its groups when not all of them fit:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:nav_pane_within}}
```

For a window that may be narrow, put the pane in an `adaptive` view:
[Layout](../../handbook/src/dukui-layout.md) shows one that turns a pane into a
page of its own.

## Pages with a way back

The path is a `Vec` in your state. The last one shows, and the Back button, the
mouse's back button and Alt+Left take one away:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:Page}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:pages}}
```

Push onto the path to go deeper. The page's title is its heading, the name of the
button that comes back to it, and what the screen reader says on arriving.

## A path of places

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:Crumb}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:breadcrumb}}
```

## Details that open

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:disclosure}}
```

The closure runs only while it is open, so details that cost time cost nothing
until somebody looks.

## Bring people back to where they were

Mark the state with `#[restore]` and a window opens where it was left:
[Windows and dialogs](../../handbook/src/dukui-windows.md) has how. It is worth
it for the place, the selection and the text in a search field, and for nothing
that surprises, such as an open question.

## Troubleshooting

- **A panic says the tabs are not as many as the variants**: every variant of the
  enum needs its tab. Leave one out by leaving it out of the enum.
- **A panic names a command that does more than hold its value**: `make` is the
  variant itself, as `PostboxCommand::Open`. Do the work in `run`.
- **Back goes too far**: a page that replaces another should change the last of
  the path, not add to it.
