<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from GTK

A desktop app of standard widgets, actions with accelerators, and Rust will feel familiar. The new idea is that you do not change widgets: you change state through a command, and the view follows.

Written for GTK 4 with libadwaita, in Rust with gtk4-rs 0.11 and libadwaita-rs 0.9.

## What is called what

| GTK | DukUI | To know |
| --- | --- | --- |
| `adw::Application`, `adw::ApplicationWindow` | `App` and `Window` | A `Window` holds one component |
| A widget tree, templates | `view` of a `Component` | Described again after each command |
| Widget fields, GObject properties | Fields of the component | Plain Rust fields, no `Cell` |
| GObjects with signals | A `Model` held in a `Shared` | A model has commands of its own |
| `gtk::Box`, `gtk::Grid`, `gtk::Paned` | `col!`, `row!`, `grid`, `split!` | `col!` stacks down, `row!` along |
| `spacing`, margins | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| `gtk::Label` | `text(..)` | Words come from `t!` or `Text::data` |
| `gtk::Button` | `button(command)` | No signal to connect |
| `gtk::Entry`, `adw::EntryRow` | `text_field(value, make)` | Sends a command for each change |
| `gtk::ListBox`, `gtk::ListView` | `list(items, row)` | No factory: `row` describes a row |
| `gtk::ColumnView` | `table(items, columns)` | One `table_column` for each column |
| `adw::NavigationSplitView`, `adw::ViewStack` | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `adw::AlertDialog` | `.dialog(..)`, `task_dialog(..)` | Open while the value is `Some` |
| `gio::Menu`, accelerators | `menu!`, `#[command(shortcut = "..")]` | The key is written on the command |
| Your own undo stack | `cx.undo(inverse)` | DukUI keeps the stack |
| `gio::spawn_blocking`, `glib::spawn_future_local` | `cx.spawn(..)` | The result comes back as a command |
| `glib::timeout_add_local` | `every`, `at` in `subscriptions` | Declared from state, not removed by hand |
| `gio::Settings` | `#[derive(Stored, Settings)]` | A typed struct, no schema file |
| `gtk::FileDialog` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `gio::File`, your own File menu | `App::documents`, `Document` | A window, a menu and saving for each file |
| `gtk::PrintOperation` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| gettext | Fluent files, `t!` | Messages have IDs, not source text |
| `gtk::Accessible` properties | `.accessible_name(..)` | A button is named by its command |
| Running the app | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| `cargo test`, `#[gtk::test]` | `TestApp`, `dukovo test` | Finds by role and name, needs no display |
| Flatpak | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

With gtk4-rs, where `gtk` is the `gtk4` crate and `adw` is the `libadwaita` crate
with its `v1_4` feature:

```rust title="main.rs"
use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib::{self, clone};

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id("org.example.Tasks").build();
    app.connect_activate(build_window);
    app.run()
}

fn build_window(app: &adw::Application) {
    let entry = gtk::Entry::builder().placeholder_text("New task").hexpand(true).build();
    let add = gtk::Button::with_label("Add");
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .vexpand(true)
        .build();
    let label = gtk::Label::new(Some("0 left"));
    let left = Rc::new(Cell::new(0));

    entry.connect_activate(clone!(
        #[weak] list,
        #[weak] label,
        #[strong] left,
        move |entry| add_task(entry, &list, &label, &left)
    ));
    add.connect_clicked(clone!(
        #[weak] entry,
        #[weak] list,
        #[weak] label,
        #[strong] left,
        move |_| add_task(&entry, &list, &label, &left)
    ));

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&entry);
    row.append(&add);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&row);
    content.append(&list);
    content.append(&label);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    adw::ApplicationWindow::builder()
        .application(app)
        .title("Tasks")
        .default_width(320)
        .default_height(240)
        .content(&view)
        .build()
        .present();
}

fn add_task(entry: &gtk::Entry, list: &gtk::ListBox, label: &gtk::Label, left: &Rc<Cell<u32>>) {
    let title = entry.text();
    if title.trim().is_empty() {
        return;
    }
    let check = gtk::CheckButton::with_label(&title);
    check.connect_toggled(clone!(
        #[weak] label,
        #[strong] left,
        move |check| {
            left.set(if check.is_active() { left.get() - 1 } else { left.get() + 1 });
            label.set_label(&format!("{} left", left.get()));
        }
    ));
    list.append(&check);
    entry.set_text("");
    left.set(left.get() + 1);
    label.set_label(&format!("{} left", left.get()));
}
```

In DukUI:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:use}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:app}}
```

Its words, in `i18n/en-US`:

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/coming-from.ftl:words}}
```

## What is different

**You never touch a widget.** There is no `set_label` and no `clone!`. `run` changes a field, DukUI calls `view` again, and the count, the field and the list follow.

**Every change is a command.** A button does not hold a closure that edits state. It names a variant of an enum, and `run` is the one place where state changes. The same command gives the label, the shortcut, the undo step and what a script or an AI client can call.

**A list row reads as one thing.** A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**The look belongs to the system.** There is no style sheet. Text takes a style by name, colors are named by purpose, and widgets follow the person's theme, contrast and text size.

**Words live in Fluent files.** `t!` looks up a message and checks at compile time that it exists in the English file with its arguments. A command takes its label from the message with its name.

**The app runs in a sandbox.** It lists the permissions it needs in `bundle.toml`, and the system asks the person, not the app. A file that the person picks in a chooser is a `FileRef` that the app may use; it needs no right to the whole disk.

**No GObject.** A component is a plain struct and a model is a plain struct with a `run` of its own. There is no subclassing; reuse is by functions and parts. GTK also runs on Windows and macOS, and a DukUI app runs on Dukovo.

## Next

- [Components and models](../../handbook/src/dukui-components.md)
- [Subscriptions, tasks and energy](../../handbook/src/dukui-subscriptions.md)
- [`Component`](reference:Component) in the reference
