<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Permissions

A person grants an app some things one by one, such as the camera or their
location. The system asks the question, never the app, so an app cannot fake
one. Your app reads where a permission stands, asks with a reason, and
offers Settings once the person has refused.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:app}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-permissions.ftl:scan}}
```

## Reading a permission

`system::permission(kind)` gives a `PermissionState` without asking:
`NotAsked`, `Granted`, `GrantedOnce` (until the app quits), `Denied` or
`Restricted` (the person cannot change it). A view that reads it is built
again when it changes, so the screen follows what the person does in
Settings. End a `match` on it with a catch-all arm, for states that a later
release adds, and let that arm ask.

## Asking

`cx.request_permission` takes only a request with a reason, so
`PermissionRequest::camera()` alone does not compile. The reason is your own
sentence, from `t!`, which the system shows under its own words.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:ask}}
```

The person is asked only while the state is `NotAsked`, so an app cannot
nag. Otherwise the command runs at once with the present state.

## What a command uses

Name the permission in the command's `uses`, as `Start` does. A command that
takes the answer is `internal`, since the system gives the answer and no
person or client sends it. It lists what it goes on to use too, because the
person's answer begins a new chain of commands.

A request made in a chain that a client or a web page began asks nothing:
the command runs at once with the present state.

## Pages of Settings and of the manual

`cx.open_settings(SettingsPage::Permissions)` opens Settings where the person
changes their mind. It takes the name of another page too, as Settings lists
it, and `cx.open_manual` opens a page of the manual:

```rust
cx.open_settings("apps/documents");
cx.open_manual("service.toml(5)");
```

The system opens the page, as it opens a link, so your app needs no right to
start a program. Where nothing opens it, the window says so. In a chain that a
client or a web page began, no page opens. In a test, `opened_settings()` and
`opened_links()` tell what was asked for.

## Outside a test

`dukovo preview` shows the question as a card, and you pick the answer.

On a Dukovo, a request made with `cx.request_permission` shows no question.
`Notifications` reads `Granted` and every other kind `NotAsked`, a request is
answered with that state, and the app's log says so. Write the refused and the
unanswered paths as above, so that your app is ready for every answer.

## Testing

In a test every permission starts at `NotAsked`, and the question waits for
the test to answer it with `answer_permission`. `set_permission(kind, state)`
puts a permission at a state, as Settings does. Test the refused path as well as
the granted one, since it is the one that a person meets when something is
wrong.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:test}}
```

## Troubleshooting

- A request returns `NotAsked` on a Dukovo: no question shows there. The app's log
  has a line that says so.
- No question appears in a test: the state is not `NotAsked`, or a client
  began the chain.
- A test fails over `uses`: add the permission it names to the command.
