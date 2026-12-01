<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0906. hollama-server serves the page and passes it to Ollama, behind a password

- Status: Accepted
- Date: 2026-11-30

## Context

Hollama's page (ADR 0905) is static files, and it talks to Ollama's API
from the browser. Something on the server must serve the files, reach
Ollama for the page on the same origin, and keep the page and Ollama
from anyone on the network who should not use them: Ollama's API has no
password, and pulls and removes models.

Dukovo's web servers, Caddy and nginx, serve sites from /shared/www by
hand-written settings, and a bundle cannot add a site to another
bundle's server. Caddy's program copied into Hollama's bundle would
bring its 60 Go modules and their licenses, and update only with a
rebuild of Hollama.

## Decision

- **`hollama-server`**, a program of Dukovo's in Go on the standard
  library alone, in the port (`ports/hollama/server`), is the bundle's
  service and a command.
- **It serves the page's files**, read once at the start: a path that is
  no file is a route of the page, which `index.html` takes, but under
  `_app/`, whose hashed files are kept a year; a gzipped copy goes to a
  browser that takes gzip; each answer has a tag of its contents, as
  every file of a bundle has the same time.
- **It passes `/ollama/` on to Ollama** at the address its settings give,
  127.0.0.1:11434 unless changed, with the prefix taken off, `Host` set to
  Ollama's address, and `Origin`, `Referer`, `Cookie` and the password
  dropped, so that to Ollama the request is the server's own. Each chunk
  of an answer reaches the page as Ollama sends it.
- **Nothing is served without the password.** It is HTTP Basic, any user
  name, checked against a PBKDF2-SHA-256 hash at 600,000 rounds in the
  service's `conf/password`. `elevate hollama-server password` asks for it
  twice and writes the hash as the service's account's; the server reads
  the file again when it changes. A password that matched is remembered
  by its SHA-256 for the file's life, so that each request of the page
  does not cost a hash. An address with 10 wrong passwords within a
  minute waits a minute. Until a password is set, every request is
  answered with a 503 that says how to set one, and the log says it once.
- **HTTPS once the service is given a certificate** (ADR 0512): with the
  certificate its settings name, `this-machine` unless changed, in
  `CERTIFICATES_DIRECTORY`, it serves TLS 1.2 and 1.3 alone, and reads the
  certificate again on SIGHUP. Without one it serves HTTP, and the log
  says the password then crosses the network unencrypted.
- **Spark holds port 4173** for the service (ADR 0477), which takes it as
  descriptor 3, so that a restart or an update refuses no browser.
- Its settings are `conf/hollama.conf`, brought up to date at each start
  as the services' are (ADR 0386).

## Consequences

- The service is under a thousand lines, with tests of the routes, gzip, the
  password, the waits and the proxy's headers and streaming, run on the
  build machine at each build.
- Ollama's API is reachable from the network through the page's server,
  with the password: a tool that can send one uses
  `https://NAME:4173/ollama` as its Ollama server.
- The password is one for everyone. Accounts, and a sign-in shared with
  the web console, are for later.
