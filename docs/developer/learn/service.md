<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# A service

You write a small web service that says hello and answers a health check. Then
you have Dukovo start it, watch it and keep the network's port open while it is
updated.

It takes about 20 minutes. You need `dukovo`, which
[Your first app](../../handbook/src/first-dukui-app.md) sets up, and some Rust.

## 1. Make the project

```sh
dukovo new hello-http --kind service
cd hello-http
dukovo run
```

The service runs on the test machine until you press Ctrl+C, and its log comes
to your terminal with the time of each line. `bundle.toml` says that it is a
service, and asks for the port:

```toml
{{#include ../../../userspace/programs/sdk/samples/hello-http/bundle.toml}}
```

Without the permission it could not listen at all. The person who installs the
service reads your reason, and the firewall lets others reach these ports and no
more.

## 2. Answer a request

What to say is a function of the request's first line, with nothing of the
network in it, so a test calls it directly:

```rust
{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:struct Answer}}

{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn answer}}
```

This much HTTP is enough for a health check. For more, take a crate: `hyper`,
`axum` and the others on `tokio` work ([Crates and C code](../guides/crates.md)).

## 3. Expect rude clients

Whatever can be reached is sent odd things. Each connection has a limit for its
time and for its size:

```rust
{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:const MOST_HEAD}}

{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:const PATIENCE}}

{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn serve}}
```

A fixed number of threads take connections, so a flood costs no more memory than
a quiet day:

```rust
{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn run}}

{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn main}}
```

What the service prints is its log. One line for each thing that an
administrator can do something about is right. Never write a password, a token or
the content of a request there.

## 4. Test it as a client

```rust
{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn started}}

{{#include ../../../userspace/programs/sdk/samples/hello-http/src/main.rs:fn a_client_that_says_nothing_holds_up_nobody}}
```

Port 0 takes a free port, so tests can run beside each other. `dukovo test` runs
them on your own computer.

## 5. Tell Dukovo how it runs

`[service]` in `bundle.toml` has the rest. Every line is optional:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_service.toml:service}}
```

| Key | Without it | With it |
| --- | --- | --- |
| `start` | It waits until an administrator enables it | `at-boot` starts it with the computer, `on-connection` when somebody connects first |
| `restart` | It is started again whenever it ends | `on-failure` or `never` |
| `ready` | It counts as ready once it is started | What needs it waits until its port answers |
| `limits` | It shares the computer with all others | No more memory, processor time or open files than this |
| `health` | An update counts once it runs | An update that does not answer goes back to the version before, with its data |
| `timer` | It runs all the time | It is started at set times, as for a backup |

[bundle.toml(5)](page:reference/manual/bundle.toml.5) and
[manifest.json(5)](page:reference/manual/manifest.json.5) have every key.

With `sockets`, the system itself holds the port and hands it to your program.
Connections then wait through a restart or an update, and none is refused.

## 6. Keep its data

A service runs as an account of its own, which can do nothing else on the
computer. Its home, in the variable `HOME`, is a folder that only it opens.
Write there and nowhere else. The folder is in the system's snapshots and
backups; `backup` in `[service]` names a program that brings the files to a
point where a copy of them is whole, as a database needs.

Keep a password or a token out of `environment`, where every administrator's
listing shows it. Name it in `secrets`: an administrator gives the service its
value, and the program reads it as a file.

## 7. Install it

```sh
dukovo pack
```

An administrator installs the `.dkv` and controls the service by its name:

```console
$ bundle install hello-http-0.1.0.dkv --for-everyone
$ elevate service hello-http enable
$ service hello-http status
```

## What AI clients see

Dukovo offers AI clients nothing of a service yet, as it does of [an app with
windows](../../handbook/src/dukui-ai-clients.md). A service that people should
use through one can answer the Model Context Protocol on its own port.

## Troubleshooting

- **It cannot bind its port.** The port is not in the permission's `ports`, or
  another service has it.
- **Other computers do not reach it under `dukovo run`.** The firewall keeps
  what runs from a folder for that machine. Installed, it is reachable.
- **It starts again and again.** Read its log with `service hello-http logs`. An error in `main`
  that comes at each start, such as a missing file, is better said once:
  `restart = "never"` while you look for it.
