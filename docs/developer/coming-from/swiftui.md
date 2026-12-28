<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from SwiftUI

Views that describe the window from state, stacks, and controls that the system draws will feel familiar. The new idea is that every change goes through a command.

Written for SwiftUI in Xcode 27.

## What is called what

| SwiftUI | DukUI | To know |
| --- | --- | --- |
| `App`, `WindowGroup` | `App` and `Window` | A `Window` holds one component |
| `View` and `body` | `view` of a `Component` | `view` returns an `Element` |
| `@State` | Fields of the component | Only `run` changes it |
| `@Observable`, `.environment(..)` | A `Model` held in a `Shared` | A model has commands of its own |
| `VStack`, `HStack`, `Grid` | `col!`, `row!`, `grid`, `split!` | `col!` stacks down, `row!` along |
| `spacing:`, `.padding()` | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| `Text` | `text(..)` | Words come from `t!` or `Text::data` |
| `Button` | `button(command)` | The label comes from the command |
| `TextField` | `text_field(value, make)` | Takes a value, not a `Binding` |
| `List` | `list(items, row)` | Calls `row` for the rows in view |
| `Table` | `table(items, columns)` | One `table_column` for each column |
| `NavigationSplitView`, `TabView` | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `.alert`, `.sheet` | `.dialog(..)`, `task_dialog(..)` | Open while the value is `Some` |
| `.commands`, `.keyboardShortcut` | `menu!`, `#[command(shortcut = "..")]` | The key is written on the command |
| `UndoManager` | `cx.undo(inverse)` | Record the inverse command in `run` |
| `Task`, `.task` | `cx.spawn(..)` | The result comes back as a command |
| `Timer`, `TimelineView` | `every`, `at` in `subscriptions` | Declared from state, not started |
| `@AppStorage` | `#[derive(Stored, Settings)]` | A typed struct, saved as TOML |
| `.fileImporter` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `DocumentGroup`, `FileDocument` | `App::documents`, `Document` | Drafts and earlier versions are built in |
| `NSPrintOperation` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| String Catalog | Fluent files, `t!` | One `.ftl` file for each language |
| `.accessibilityLabel` | `.accessible_name(..)` | A button is named by its command |
| `#Preview` | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| Swift Testing, XCUIAutomation | `TestApp`, `dukovo test` | Finds by role and name, needs no display |
| Xcode archive | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

In SwiftUI:

```swift title="TasksApp.swift"
import SwiftUI

struct TodoTask: Identifiable {
    let id = UUID()
    var title: String
    var isDone = false
}

@Observable
final class TaskStore {
    var tasks: [TodoTask] = []
    var draft = ""

    var left: Int { tasks.filter { !$0.isDone }.count }

    func add() {
        guard !draft.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        tasks.append(TodoTask(title: draft))
        draft = ""
    }
}

@main
struct TasksApp: App {
    var body: some Scene {
        WindowGroup("Tasks") { ContentView() }
    }
}

struct ContentView: View {
    @State private var store = TaskStore()

    var body: some View {
        VStack(alignment: .leading) {
            HStack {
                TextField("New task", text: $store.draft)
                    .onSubmit { store.add() }
                Button("Add") { store.add() }
            }
            List($store.tasks) { $task in
                Toggle(task.title, isOn: $task.isDone)
            }
            Text("\(store.left) left")
        }
        .padding()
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

**No two-way bindings.** A `TextField` writes through `$store.draft`. `text_field` shows a value and sends a command with the new one, and `run` stores it. A field that snaps back to its old text has an arm in `run` that does not store the value.

**Every change is a command.** A button does not hold a closure that edits state. It names a variant of an enum, and `run` is the one place where state changes. The same command gives the label, the shortcut, the undo step and what a script or an AI client can call.

**A button can say why it is off.** Instead of `.disabled(..)` on each view, `command_state` answers once for the button, the menu item and the key, with a reason that the person sees.

**A list row reads as one thing.** A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**Words live in Fluent files.** `t!` looks up a message and checks at compile time that it exists in the English file with its arguments. A command takes its label from the message with its name.

**One platform.** A SwiftUI app can share its views across Apple's platforms. A DukUI app runs on Dukovo. You can write and test it on Linux, macOS or Windows with `dukovo`.

## Next

- [Components and models](../../handbook/src/dukui-components.md)
- [Layout](../../handbook/src/dukui-layout.md)
- [`Commands`](reference:Commands) in the reference
