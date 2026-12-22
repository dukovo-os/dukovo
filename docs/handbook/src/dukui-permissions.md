<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Permissions in DukUI apps

A person grants an app some things one by one, such as the camera or their
location. The system asks the question, never the app, so an app cannot fake
one. An app reads where a permission stands, asks with a reason, and offers
Settings once the person has refused.

```rust
use dukui::prelude::*;
use dukui::system;

#[derive(Commands)]
enum ScanCommand {
    /// Starts to read codes.
    #[command(uses("device.camera"))]
    Start,
    /// Goes on once the person answered.
    #[command(internal, uses("device.camera"))]
    Answered(PermissionState),
    /// Opens Scanner's permissions in Settings.
    OpenSettings,
}

struct Scanner {
    scanning: bool,
}

impl Component for Scanner {
    type Command = ScanCommand;

    fn view(&self) -> Element<ScanCommand> {
        if system::permission(PermissionKind::Camera) == PermissionState::Denied {
            return col![
                text(Text::verbatim("The camera is turned off for Scanner.")),
                button(ScanCommand::OpenSettings),
            ]
            .into_element();
        }
        button(ScanCommand::Start).into_element()
    }

    fn run(&mut self, command: ScanCommand, cx: &mut Cx<Scanner>) {
        match command {
            ScanCommand::Start => match system::permission(PermissionKind::Camera) {
                PermissionState::Granted | PermissionState::GrantedOnce => self.scanning = true,
                PermissionState::Denied => {} // the view shows why and offers Settings
                _ => {
                    let why = Text::verbatim("Scanner reads the code in front of the camera.");
                    let request = PermissionRequest::camera().reason(why);
                    cx.request_permission(request, ScanCommand::Answered);
                }
            },
            ScanCommand::Answered(PermissionState::Granted | PermissionState::GrantedOnce) => {
                self.scanning = true;
            }
            ScanCommand::Answered(_) => {}
            ScanCommand::OpenSettings => cx.open_settings(SettingsPage::Permissions),
        }
    }
}
```

A button takes its label from the app's `i18n` folder, under the command's name,
such as `scan-start = Start`. An app gives its reason with `t!` too, so that it is in the
person's language.

A command that carries a `PermissionState` is `internal`: it is an answer
the system gives, and no person, script or client sends it.

## Reading a permission

`system::permission(kind)` gives a `PermissionState` without asking:
`NotAsked`, `Granted`, `GrantedOnce` (until the app quits), `Denied` or
`Restricted` (the person cannot change it). It is a system value: a view that
reads it is rebuilt when it changes. A `match` on it ends with an arm for the
states added later, and that arm asks.

## Asking

`cx.request_permission` takes only a request that has a reason, so
`PermissionRequest::camera()` alone does not compile. The reason is the app's
own sentence, which the system shows under its own words.

The person is asked only while the state is `NotAsked`, so an app cannot nag;
otherwise the command runs at once with the present state. Questions are
asked one at a time.

A request made in a chain that a client or a web page began, or in one of the
app's own that read what they changed, asks nothing: the command runs at once
with the present state.

When the person's own command asked, their answer begins a new chain of
theirs. The command that hears it names what it goes on to use in its `uses`,
as `Answered` does above. When the app asked by itself, as from `start` or a
timer, the answer goes on in the chain that asked, so what that chain may
send is held to what it read, as before the question.

No service of the system asks yet. Outside a test, `Notifications` reads
`Granted` and every other kind `NotAsked`, a request is answered with that
state, and the app's log says so.

## Testing

```rust,ignore
app.click(Role::Button, "Start");
assert_eq!(app.permission_question().map(|(kind, _)| kind), Some(PermissionKind::Camera));
app.answer_permission(PermissionState::Denied);
app.click(Role::Button, "Open Settings");
assert_eq!(app.opened_settings(), [SettingsPage::Permissions]);
```

`app.set_permission(kind, state)` puts a permission at a state, as Settings
does. In a test every permission starts at `NotAsked`.
