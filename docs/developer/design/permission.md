<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Asking for permission

A person lets an app use their location, camera or files because they see why. Ask for little, say why in one sentence, and keep working when the answer is no.

![Right: A bakery finder without location that lets the person type a town](picture:userspace/programs/sdk/examples/src/design/permission.rs#permission_right "No location, and still useful.")
![Wrong: A bakery finder that says location access is required and offers only Allow location](picture:userspace/programs/sdk/examples/src/design/permission.rs#permission_wrong "The app holds itself back until the person gives in.")

## Declare it with a reason

Name each permission in `bundle.toml` under `[permissions]`, with the reason people read. The sample Hello HTTP asks for one:

```toml
{{#include ../../../userspace/programs/sdk/samples/hello-http/bundle.toml}}
```

Write what the person gets, not what the program does. Ask for nothing the app does not use yet.

## When Dukovo asks

Dukovo grants some permissions at install, such as network access. It asks about others, such as a folder of the person's, the first time an app that names them runs. The question shows at the system's own prompt, which a person at the desktop reaches with Ctrl+Alt+Delete, so no app can fake it. They allow it once, always or not at all, and take it back with `bundle revoke`.

## Ask at the moment of need

Ask when the person does the thing that needs it, never when the app starts. `cx.request_permission` takes a request with a reason. Dukovo asks this way for the screen and for control of the mouse and keys, and only just after the person pressed something in the app. They say yes or no, and for the screen also yes for this time alone. For every other kind no question shows, and the answer is `NotAsked`. Treat that like a refusal.

## Work without it

Say what is missing in plain words and offer another way: type a town, choose one file, paste a picture. Do not repeat the question, and do not block the rest of the app.

## What dukovo check looks for

- `permissions`: the code uses what `bundle.toml` does not ask for, so the app would be refused it.
- `refused`: with every permission and the network refused, the window shows nothing, or the app ends.

## More

- [Permissions](page:guides/permissions)
- [PermissionRequest](reference:PermissionRequest)
- [PermissionState](reference:PermissionState)
