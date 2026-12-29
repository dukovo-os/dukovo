<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# All of it on one page

## A project

| File | What is in it |
| --- | --- |
| `bundle.toml` | Who the app is and what it asks for. [Every key](page:reference/manual/bundle.toml.5) |
| `Cargo.toml` | Its version, license and crates |
| `rust-toolchain.toml` | Which SDK's Rust, for Cargo and your editor |
| `src/main.rs` | The app |
| `i18n/en-US/main.ftl` | Its words, and a folder like it for each language |
| `commands/` | What it offers scripts and AI clients. Written for you; commit it |
| `target/dukovo/` | What builds and tests leave. Not to be committed |

## The command

| Type | To |
| --- | --- |
| `dukovo new NAME` | make an app; `--list` shows what else |
| `dukovo preview` | see your previews change as you save |
| `dukovo run --watch` | use the app on a Dukovo, built again as you save |
| `dukovo test` | run all tests, and write `commands/` |
| `dukovo check --fix` | find what a compiler cannot, and mend what is simple |
| `dukovo trace` | see what held up a frame |
| `dukovo docs WORDS` | read these pages in the terminal |
| `dukovo words add de` | begin a translation |
| `dukovo permissions` | see and change what the app asks for |
| `dukovo pack` | make the file to hand out |
| `dukovo publish` | put a version on your page |
| `dukovo doctor` | hear what your computer lacks |

[All of them](page:reference/manual/dukovo.1), with their options.

## An app

```rust
{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs}}
```

## A component

| Write | For |
| --- | --- |
| `view(&self)` | what the window shows |
| `run(&mut self, command, cx)` | what each command does |
| `command_state(&self, command)` | when one cannot run, and why |
| `subscriptions(&self)` | clocks, streams, events of the system |
| `start(&self, cx)` | work as the window opens |
| `trim(&mut self, level)` | giving memory back |
| `declare(d)` | menus, queries, prompts, shortcuts |

## On a command

| Mark | Means |
| --- | --- |
| `shortcut = "Ctrl+N"` | the key |
| `icon = "list-add"` | the icon in a bar or a menu |
| `view` | changes only what the window shows |
| `internal` | only the app sends it |
| `confirm` | asks first |
| `destructive` | cannot be taken back, and is shown so |
| `uses("network.outbound")` | what it reaches |
| `range = 1..=10` | the numbers it takes |
| `not_scriptable` | not for scripts and AI clients |

[Every mark](page:reference/manual/dukui-commands.5)

## Elements

| For | Take |
| --- | --- |
| Arranging | `col!` `row!` `grid` `stack!` `wrap!` `spacer` `scroll` `split` `adaptive` `form!` `section!` `card` |
| Words and pictures | `text` `image` `icon` `avatar` `swatch` `canvas` |
| Pressing | `button` `menu_button` `split_button` `popover_button` `toggle` `choice` |
| Typing | `text_field` `text_area` `text_editor` `password_field` `search_field` `number_field` `token_field` `combo_field` |
| Values | `slider` `stepper` `calendar` `progress` `ring` `meter` `busy` |
| Many things | `list` `grid_list` `table` `tree` |
| Going places | `tabs` `nav_pane` `pages` `breadcrumb` `disclosure` |
| Telling | `status_page` `info_bar` `status_bar` `dialog` `sheet` |

Each has its page and picture in the [reference](page:reference/index). [What every element
takes](../guides/elements.md) has `.padding`, `.width`, `.tooltip` and the rest.

## In run

| Call | Does |
| --- | --- |
| `cx.undo(command)` | says how to take the change back |
| `cx.spawn(future, Command)` | waits elsewhere, and comes back as a command |
| `cx.spawn_blocking(closure, Command)` | the same for a library that blocks |
| `cx.spawn_compute(closure, Command)` | the same on the processors |
| `cx.cancel("name")` | ends a task |
| `cx.send(command)` | sends one on |
| `cx.open_window(window)` | opens a window |
| `cx.choose_file(request, Command)` | lets the person pick |
| `cx.copy(data)`, `cx.paste(Command)` | the clipboard |
| `cx.notify(notification)` | news outside of the window |
| `cx.focus("name")` | puts the keyboard there |
| `cx.announce(text)` | says it to a screen reader |
| `cx.now()`, `cx.random()`, `cx.new_id()` | what a recording can bring back |

[All of them](reference:Cx)

## In a test

| Call | Does |
| --- | --- |
| `TestApp::showing(component)`, `TestApp::new(app)` | starts it, without a screen |
| `app.click(Role::Button, "Save")` | presses |
| `app.type_text("Milk")`, `app.press("Ctrl+Z")` | types |
| `app.settle()` | waits for tasks |
| `app.advance(duration)` | lets time go by |
| `app.expect(Role::Label, "Saved")` | fails when it is not there |
| `app.expect_none(Role::Label, "Error")` | fails when it is |
| `app.check_accessibility()` | reads it as a screen reader does |
| `app.snapshot("editor")` | compares with a picture |
| `app.snapshot_in("editor", Variants::SCHEMES.as_checksums())` | compares other looks, with a line of text kept for each |

[All of them](reference:TestApp)
