<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1084. A permission is asked for with the app's reason, once, and its state can be read without asking

- Status: Accepted; built in part: the API, its rules and its tests (Phase 23a, 5a), and the question on a Dukovo for the screen and for control (Phase 27, ADR 1270); each other kind is asked for once it has something to grant
- Date: 2026-12-22

## Context

The camera, the microphone, the person's place or their contacts are
granted app by app. People grant without reading when they are asked out
of nowhere, asked again after a no, or asked by words an app chose. An
app needs to know where it stands without causing a question, and a
question must never come from someone who is not at the screen.

## Decision

- **The system asks, never the app.** `cx.request_permission(request,
  make)` hands over a `PermissionRequest`, and the answer comes back as
  the command `make` gives. An app draws nothing of the question.
- **A request without a reason does not compile.** `.reason(text)` turns a
  `PermissionRequest` into the only type `request_permission` takes. The
  system shows the reason under its own words.
- **Reading asks nothing.** `system::permission(kind)` gives the state,
  and a view that read it is built again when it changes.
- **The person is asked once.** After a refusal a request answers `Denied`
  at once, and the person changes their mind in Settings, which
  `cx.open_settings(SettingsPage::Permissions)` opens. A grant may last
  until the app quits (`GrantedOnce`).
- **`Restricted` is told only to an app that asked.** Until then it reads
  as `NotAsked`, so that no app learns from reading that someone else
  decides for this person.
- **Only the person's chain asks.** In the chain of a client or a web
  page, or in one of the app's own that met such a mark, a request answers
  with the present state.
- **A grant taken back is an event** (`SystemEvent::Permission`), and what
  used it ends.

## Built

- **Phase 23a, PR 5a.** All of the API, with a service in the test driver
  that asks (`app.answer_permission`, `app.set_permission`,
  `permission_question`). `SystemEvent::Permission` comes with the
  subscriptions to system events.
- **Phase 27.** On a Dukovo, `ScreenCapture` and `InputControl` are asked for
  by the service of ADR 1270. Only a chain that the person began
  asks: the app's own work, a client and a page get the present state, and a
  client is told why. `Restricted` answers a kind that the app's manifest does
  not name, which ends a debug build. A question that was put off leaves
  `NotAsked`. Notifications read `Granted` and every other kind `NotAsked`,
  which a request is answered with. A test says the answer beforehand with
  `app.when_asked`.

## Consequences

- An app written now needs no change when the system begins to ask.
- A reason is a text like any other, so it is translated with the app.

## Alternatives

- **Listing permissions in the manifest alone.** The bundle's manifest
  still says what an app may ask for, but a list agreed to at install says
  nothing of when and why.
- **An answer from `request_permission` itself.** `run` would wait on a
  person.
