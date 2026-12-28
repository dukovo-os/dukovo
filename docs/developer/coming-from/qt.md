<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from Qt

Declaring what the window holds, layouts, models behind lists, and actions with shortcuts will feel familiar. The new idea is that every change goes through a command.

Written for Qt 6.12, with QML and Qt Quick Controls.

## What is called what

| Qt | DukUI | To know |
| --- | --- | --- |
| `QGuiApplication`, `ApplicationWindow` | `App` and `Window` | A `Window` holds one component |
| A tree of QML items | `view` of a `Component` | A function of the state |
| `property` | Fields of the component | Only `run` changes it |
| A singleton, a C++ model | A `Model` held in a `Shared` | A model has commands of its own |
| `ColumnLayout`, `RowLayout`, `GridLayout` | `col!`, `row!`, `grid`, `split!` | `col!` stacks down, `row!` along |
| `spacing`, `anchors.margins` | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| `Label` | `text(..)` | Words come from `t!` or `Text::data` |
| `Button` | `button(command)` | The label comes from the command |
| `TextField` | `text_field(value, make)` | Sends a command for each change |
| `ListView` | `list(items, row)` | Methods, not a model object and delegate |
| `TableView` | `table(items, columns)` | One `table_column` for each column |
| `StackView`, `TabBar` | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `Dialog` | `.dialog(..)`, `task_dialog(..)` | Open while the value is `Some` |
| `MenuBar`, `Action`, `Shortcut` | `menu!`, `#[command(shortcut = "..")]` | A command plays the part of `Action` |
| `QUndoStack` | `cx.undo(inverse)` | The inverse is a command |
| `QThread`, Qt Concurrent | `cx.spawn(..)` | The result comes back as a command |
| `Timer` | `every`, `at` in `subscriptions` | Declared from state, not started |
| `Settings`, `QSettings` | `#[derive(Stored, Settings)]` | A typed struct, saved as TOML |
| `FileDialog`, `QFile` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `QSaveFile`, your own File menu | `App::documents`, `Document` | A window, a menu and saving for each file |
| `QPrinter`, `QPdfWriter` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| `qsTr`, Qt Linguist | Fluent files, `t!` | Messages have IDs, not source text |
| `Accessible.name` | `.accessible_name(..)` | A button is named by its command |
| QML hot reloading | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| Qt Test, Qt Quick Test | `TestApp`, `dukovo test` | Finds by role and name, needs no display |
| `windeployqt`, `macdeployqt` | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

In Qt, one QML file that the `qml` tool runs:

```qml title="Main.qml"
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ApplicationWindow {
    id: window
    width: 320
    height: 240
    visible: true
    title: qsTr("Tasks")

    property int left: 0

    function countLeft() {
        let count = 0
        for (let i = 0; i < tasks.count; ++i)
            if (!tasks.get(i).done)
                ++count
        left = count
    }

    function addTask() {
        if (draft.text.trim() === "")
            return
        tasks.append({ title: draft.text, done: false })
        draft.clear()
        countLeft()
    }

    ListModel { id: tasks }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 12

        RowLayout {
            TextField {
                id: draft
                placeholderText: qsTr("New task")
                Layout.fillWidth: true
                onAccepted: window.addTask()
            }
            Button {
                text: qsTr("Add")
                onClicked: window.addTask()
            }
        }

        ListView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            model: tasks
            delegate: CheckDelegate {
                required property var model

                width: ListView.view.width
                text: model.title
                checked: model.done
                onToggled: {
                    model.done = checked
                    window.countLeft()
                }
            }
        }

        Label { text: qsTr("%1 left").arg(window.left) }
    }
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

**No property bindings.** In QML a property follows what it is bound to. Here `view` reads the state and returns a new description of the window after each command, and DukUI draws what changed.

**Commands, not signals and slots.** A widget sends a variant of an enum to `run`, the one place where state changes. There is nothing to connect. The same command gives the label, the shortcut and the undo step.

**A list row reads as one thing.** A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**The look belongs to the system.** There is no style sheet. Text takes a style by name, colors are named by purpose, and widgets follow the person's theme, contrast and text size.

**Words live in Fluent files.** `t!` looks up a message and checks at compile time that it exists in the English file with its arguments. A command takes its label from the message with its name.

**The app runs in a sandbox.** It lists the permissions it needs in `bundle.toml`, and the system asks the person, not the app. A file that the person picks in a chooser is a `FileRef` that the app may use; it needs no right to the whole disk.

**One platform, one language.** Qt runs on many systems and mixes QML with C++. A DukUI app is Rust and runs on Dukovo.

## Next

- [Components and models](../../handbook/src/dukui-components.md)
- [Lists, tables and trees](../../handbook/src/dukui-lists.md)
- [`list`](reference:list) in the reference
