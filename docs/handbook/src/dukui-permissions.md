<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Permissions

A person grants an app some things one by one, such as a look at their
screen. The system asks the question, never the app, so an app cannot fake
one. Your app reads where a permission stands, asks with a reason, and
offers Settings once the person has refused.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:app}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-permissions.ftl:lesson}}
```

## What an app may ask for

Most permissions are given as an app is installed or first started, as manifest.json(5)
lists. Two are asked for as the app runs, when the person does the thing that needs them:

| Request | In `bundle.toml` | The person can answer |
| --- | --- | --- |
| `PermissionRequest::screen_capture()` | `screen.capture` | Allow, only this time, don't allow |
| `PermissionRequest::input_control()` | `input.control` | Allow until I stop it, don't allow |

An app that runs from its developer's folder is given the screen for this time alone.

Name each one you ask for in `bundle.toml`, under `[permissions]`, with a `why`.
`cx.capture` asks for the screen by itself, as [Capturing the screen](dukui-capture.md)
shows. For control the question gives the permission alone: this release of DukUI has no call
that presses keys in another app.

On a Dukovo no question shows for the other requests, such as `camera()`, `location()`
and `fonts()`. They are answered with `NotAsked`, and `Notifications` reads `Granted`.

## Asking

`cx.request_permission` takes only a request with a reason, so
`PermissionRequest::screen_capture()` alone does not compile. The reason is your own
sentence, from `t!`. The system shows it under its own words, as a quote of your app, on
one line of at most 400 bytes.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:ask}}
```

Ask from the command of a button, a menu or a shortcut. The question shows only within a
second of what the person pressed in your app. A timer, the start of the app, an AI client
and a web page ask nothing: the command gets the present state at once. A client is told that
the person has to press something first.

## What each answer means

`system::permission(kind)` gives the same `PermissionState` without asking. A view that
reads it is built again when it changes, so the screen follows what the person does in
Settings.

| State | What it says | What your code does |
| --- | --- | --- |
| `NotAsked` | Nobody asked, or the person put the question off | Leave the button there. The next press asks again |
| `Granted` | They allowed it, until they take it back | Go on |
| `GrantedOnce` | They allowed it until the app closes or the session locks | Go on, and expect the question another time |
| `Denied` | They said no | Offer another way, and `cx.open_settings(SettingsPage::Permissions)` |
| `Restricted` | The person cannot give it | Leave the feature out |

The person is asked only while the state is `NotAsked`, so an app cannot
nag. Otherwise the command runs at once with the present state. End a `match` on
the state with a catch-all arm, for states that a later release adds.

A person can take a permission back while your app uses it. The state is `Denied` then,
so stop what you were doing when `SystemEvent::Permission` tells of it.

## What a command uses

Name the permission in the command's `uses`, as `Share` does. A command that
takes the answer is `internal`, since the system gives the answer and no
person or client sends it. It lists what it goes on to use too, because the
person's answer begins a new chain of commands. `input.control` has no name in
`uses`.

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

## Trying it

`dukovo preview` shows the question as a card, and you pick the answer. To see the system's
own card, start the app from its bundle on a Dukovo: a program that runs outside a bundle has no
name that the system could show, so it can ask for nothing. Neither can any app in a desktop
that was started at a console with `desktop`.

## Testing

In a test every permission starts at `NotAsked`. `when_asked(kind, state)` says in a line
what the person answers, and `permissions_asked()` gives each question with its
reason. Without `when_asked` the question waits, as it does for a person:
`permission_question()` reads it and `answer_permission(state)` answers.
`set_permission(kind, state)` puts a permission at a state, as Settings does. Test
the no as well as the yes, since it is the one that a person meets when something is
wrong.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:test}}
```

## Confirming it is the person

Before you show a saved password or send money, ask the system to confirm that the person at
the machine is the one signed in. The system asks on its own screen, so your app never sees
what they type:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:verify}}
```

The prompt shows only for the person's own command, just after they pressed a key or a button
in your window. A command of a client, a web page or a timer gets `Verified::Canceled` and no
prompt. `.within(..)` takes a yes they gave your app in the last minutes, at most five. A test
reads what was asked with `verifications()` and answers with `answer_verify`.

## Troubleshooting

- **The answer is `NotAsked` and no card showed.** The request did not follow a press: it
  came from a timer, from the start of the app, or more than a second after the press, as when a
  command waits for the network first. Ask first and load after. The app's log says `is asked for
  only in answer to what the person does` with the line that asked, or `the person was not asked
  for screen.capture`.
- **A debug build ends with `which the app's manifest does not name`.** Add the permission
  to `[permissions]` in `bundle.toml`. A release build goes on, and the answer is `Restricted`.
- **The log says `only the first process of an app that runs from its bundle may ask`.** The
  app was started as a bare program, or a helper process of it asks. Install the bundle, and
  ask from the process that has the window.
- No question appears in a test: the state is not `NotAsked`, or a client
  began the chain.
- A test fails over `uses`: add the permission it names to the command.
