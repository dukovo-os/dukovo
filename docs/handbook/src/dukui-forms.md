<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Forms and value controls

A value control shows a value and sends a command when the person changes
it: it takes the value and a function that makes the command. The state
stays in the component or the model.

| Function | For |
| --- | --- |
| `toggle(bool, ..)` | On or off |
| `choice(value, ..)` | One of a few variants of a `Choices` type |
| `stepper(n, ..)`, `number_field(n, ..)` | A number |
| `slider(value, ..)` | A number on a range |
| `text_field(&str, ..)`, `text_area(&str, ..)` | Text |
| `password_field(&Secret, ..)` | A password |

## Forms

`form![..]` stacks controls with their labels in a column before them, and
puts labels above when the window is narrow. `section!(title, ..)` adds a
heading over some rows. A control's label comes from its command, so a
screen reader knows which label names it. The notes app's preferences:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/prefs.rs:form}}
```

The commands come from the settings model, one for each field:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/prefs.rs:stored-setting}}
```

See [Settings in DukUI apps](dukui-settings.md) for ranges, shortcuts and
storage.

## Checks and errors

The app checks what was typed, in its view or its state, and gives the
field `.error(Some(message))`. The message shows under the field, the
screen reader hears that the value is refused and says the message once,
and `None` clears it.

```rust
use dukui::prelude::*;

#[derive(Commands)]
enum NameCommand {
    /// Sets the name.
    #[command(view)]
    SetName(String),
}

fn name_field(name: &str) -> Element<NameCommand> {
    let error = name.contains('/').then(|| t!("name-no-slash"));
    text_field(name, NameCommand::SetName).error(error).max_length(80).into_element()
}
```

`command_state` dims the command that would use a bad value, with the same
reason, so the button and its key cannot send it. A number field refuses
text that is no number, or out of range, and says why by itself.

## Passwords

`password_field` holds a `Secret`. It is never copied from the field, a
screen reader does not read it letter by letter, and `Debug` prints it as
`Secret(..)`, so it stays out of logs. Code that needs the text calls
`expose_secret()`, and should pass it straight to what checks it.

## Undo in forms

A run of typing in one field is one undo step when the command records its
inverse, as in [Components and commands](dukui-components.md).

## Troubleshooting

- A field goes back to its old text: the command's arm in `run` must store
  the new value.
- A label is missing: give the command its message in the Fluent file.
