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
lists. Four are asked for as the app runs, when the person does the thing that needs them:

| Request | In `bundle.toml` | The person can answer |
| --- | --- | --- |
| `PermissionRequest::screen_capture()` | `screen.capture` | Allow, only this time, don't allow |
| `PermissionRequest::input_control()` | `input.control` | Allow until I stop it, don't allow |
| `PermissionRequest::git_settings()` | `git.settings` | Allow, don't allow |
| `PermissionRequest::terminal()` | `terminal` | Allow, don't allow |

An app that runs from its developer's folder is given the screen for this time alone.

Name each one you ask for in `bundle.toml`, under `[permissions]`, with a `why`.
`cx.capture` asks for the screen by itself, as [Capturing the screen](dukui-capture.md)
shows, and `cx.open_terminal` for [Terminal in your window](dukui-terminal-pane.md). For
control the question gives the permission alone: this release of DukUI has no call that presses
keys in another app.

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

## Git's settings

An app that the person allowed `git.settings` reads their name, email address and signing
key, as Git's settings have them, and what differs where a rule of `includeIf` holds.
Ask from a press, then read:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/git_settings.rs:read}}
```

`git_settings::read()` gives values, never a file: `settings.usual`, and in
`settings.rules` each rule with its condition as the file has it, such as
`gitdir:~/Work/`. A value that a rule does not set is as the usual one. Where
`settings.left_out` is not zero, say that your app was not told everything. Nothing writes
these settings. Write what you need into the repository's own settings. A reading after
the person took the permission back is `ReadError::Denied`.

An app you allow this can keep your name, your email address and the folders and servers
your rules name, also after you take it back. Of a signing key it gets the path, and not
what is in the file. Apps cannot change your Git settings. They can change the settings of
a repository in a folder you gave them.

In a test, `set_git_settings` says what is read:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/git_settings.rs:test}}
```

## An administrator's work

A program that comes with Dukovo can have the system change something for everyone
here. It says what, as a plan, and Dukovo asks the person on a screen of its own.
The question is made of the plan, so it cannot say one thing and do another, and the
program never learns the password.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/system/administrator.rs:AdministratorPlan}}
```

- `AdministratorPlan::setting(key, value)` sets one of the settings that authd(8) lists, and
  `and_setting` up to three more by the same yes. `AdministratorPlan::service(name, act)`
  starts or stops a service.
- `cx.as_administrator(plan, make)` asks, and sends the command that `make` builds once the
  work is done. Call it from the command of a button: the question opens once for each
  press, and within a second of it. A timer and a web page have nobody asked.
- Name `uses::SYSTEM_ELEVATE` in the command's `uses`. When an AI client calls the command,
  the person is asked about the call each time, and Dukovo's question names the client.
- A command that an AI client may call says its plan in `acts_on` too, with
  `on.administrator(plan)`. Then the person has one question, Dukovo's own, in place of a card
  and that. It comes before the command runs, which finds the plan done:
  `cx.as_administrator` answers `Ok(())` for the same plan and `NotAllowed` for another.
- A model does the same with its own `cx`, for what a client asks of the app while no window of
  it is open.
- `NotAdministered` says why nothing changed, and `why.reason()` is the sentence for the
  person.

| Answer | What it says |
| --- | --- |
| `Ok(())` | They said yes, and all of it is done |
| `Canceled` | They said no, or did not answer |
| `NotNow` | Nobody was asked: there was no press, or another question is open |
| `PersonOnly` | An AI client called for it, and only the person can have it done |
| `NotAdministrator` | The person is none, and was not asked |
| `NotAllowed` | The program may not ask. The log says why |
| `Gone` | The system went before it answered |
| `Failed(why)`, `Partly(why)` | They said yes, and nothing or only the first part changed |

The work goes on when the window closes. `cx.administrators_work` finds it again, for ten
minutes after its end:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/system/administrator.rs:AdministratorsWork}}
```

Which programs may ask is written in the sealed image, in their launcher
(launchers(5)). An app that you publish cannot: it hears `NotAllowed`.

In a test, `app.administrator_question()` is the plan with the client's name, if one asked, and
`app.answer_plan(..)` answers it. `app.set_administrators_work(..)` is what a window finds.

### One yes for a page

A page of Settings that changes several things for everyone opens locked, and one question
unlocks it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/system/administrator.rs:UnlockedPage}}
```

- `cx.unlock_page(page, make)` asks for the page that is so called in the sealed image, in
  _/system/resources/settings/leases/PAGE.toml_: its name, and the settings it may change. The
  question names them all.
- From then on `cx.as_administrator` does what the person changes in that window without a
  question. Call it as before. What an AI client calls, and what is not on the page's list, is
  asked about as ever.
- Mark the command that unlocks the page `not_scriptable`: no page is unlocked for an AI
  client.
- Keep the `UnlockedPage` with what you keep of the page. Dropping it locks the page, so drop
  it as the person leaves. The system locks the page five minutes after the last change, as the
  session locks and as the window closes. `page.locked()` waits for that.
- `NotAllowed` also stands for a program that a terminal or another app started. Show the page
  as if it were unlocked: each change has its question.

In a test, the question is `AdministratorQuestion::Page`, `app.answer_page(..)` answers it, and
`app.lock_page()` locks the page as the system does.

## What a command uses

Name the permission in the command's `uses`, as `Share` does. A command that
takes the answer is `internal`, since the system gives the answer and no
person or client sends it. It lists what it goes on to use too, because the
person's answer begins a new chain of commands. `input.control` and `git.settings`
have no name in `uses`.

## Pages of Settings, the manual and the system's tools

`cx.open_settings(SettingsPage::Permissions)` opens Settings where the person
changes their mind. It takes the name of another page too, as Settings lists
it. `cx.open_manual` opens a page of the manual, `cx.open_help` a topic of Help
by its name, and `cx.open_tool` one of the system's tools by its launcher's
name, as System monitor:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/permissions.rs:pages}}
```

A page of the manual opens in Help. The system opens each of them, as it opens
a link, so your app needs no right to start a program. A tool starts with
nothing said to it, and `monitor` is the one that apps open. Where nothing opens it, the window says so. In a chain that a
client or a web page began, none opens. In a test, `opened_settings()` and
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
