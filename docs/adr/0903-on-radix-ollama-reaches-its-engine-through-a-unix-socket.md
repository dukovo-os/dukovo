<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0903. On Radix, Ollama reaches its engine through a Unix socket

- Status: Accepted
- Date: 2026-11-30

## Context

Ollama starts an engine, `llama-server`, for each model it loads, on a
TCP port of the loopback address that it asks the system to pick (it
binds port 0, notes the port and closes it), and talks HTTP to it there
(ADR 0902). A service may listen only on the ports its manifest names
(ADR 0415). Ollama's names 11434, its API; asking for 49152 to 65535
as well would show everyone who installs it a permission for 16,384
ports, and still race whatever else picks one.

llama-server takes a host whose name ends in `.sock` as the path of a
Unix socket, which it binds instead of a TCP port. Every request Ollama
makes of its engine goes through one HTTP client of the runner's.

## Decision

- **On Radix, Ollama starts each engine on a Unix socket of its own**
  (patch 0007): `engine-N.sock`, N counting up from 1, in a folder only
  Ollama's account may open (0700). When Ollama runs as a service, the
  folder is `engine` in the service's `RUNTIME_DIRECTORY`,
  `/system/live/services/ollama`, which Spark makes as it starts; when a
  person runs `ollama serve`, a new folder in the temporary one.
- **The runner's HTTP client dials the socket** whatever host and port a
  request names, so the requests and their URLs are as they are on other
  systems.
- **A socket file is removed before its engine binds**, as llama-server
  does not remove a file left at the path by an engine that crashed, and
  when its engine exits. A path longer than a socket's address holds
  (107 bytes) fails the start with a message that says so.

## Consequences

- The service listens on 11434 alone, as its manifest says, and no other
  account can reach its engines.
- Other systems are unchanged: the patch is Radix's alone.
- The engine's own `/health` and API are reached only through Ollama,
  as before.
