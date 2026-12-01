<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0905. Hollama is a service bundle that serves a chat page for Ollama

- Status: Accepted
- Date: 2026-11-30

## Context

Ollama (ADR 0902) answers its API and its command line on the machine.
People on the network want to chat with its models from a browser,
with the server's models and memory, without installing anything.

Open WebUI is the best known page for it, but it is a Python server with
about 180 packages, 46 of them compiled, on a Python older than
Dukovo's, which cannot yet load compiled packages. Hollama is a small
one: MIT, a SvelteKit app with server rendering off that runs in the
browser, talks to Ollama's API itself, and keeps its chats in the
browser's storage, with export and import. It has chat with text and
vision models, reasoning models, Markdown, KaTeX, system prompts,
Ollama's parameters and model downloads. It has no accounts.

A page in a browser elsewhere cannot reach Ollama on the server's
127.0.0.1, and Ollama refuses a request whose `Host` is not its own name
and a browser's `Origin` it does not list. Hollama's default server is
`http://localhost:11434`, the person's own device. Its update check asks
GitHub, and its translations' plugin is loaded from a CDN as it builds.

## Decision

- **The bundle `io.github.fmaclen.hollama`** (port `hollama`) carries
  Hollama 0.39.0 built once on the build machine with npm (ADR 0904), as
  a static site with SvelteKit's static adapter, and its service,
  `hollama`, Dukovo's own `hollama-server` (ADR 0906), which serves it on
  port 4173, Hollama's own, and passes `/ollama/` on to Ollama.
- **Built for Dukovo** (`PUBLIC_ADAPTER=dukovo`, the port's patches):
  - a new browser's list of servers starts with Ollama at the page's
    own address and `/ollama`, which the person verifies with a click;
  - the update check asks the page's server only, as the catalog updates
    the bundle, and never GitHub;
  - the translations' plugin is a package of the lock, not a download;
  - package.json keeps only what the build uses: no Electron, release,
    test or lint tools.
- **Its fonts**, Inter and JetBrains Mono, are under the SIL Open Font
  License 1.1, which the bundle allow-list takes for bundles: they may go
  with software as long as their notices and license go with them. The
  port carries their notices, which Hollama's source does not.

## Consequences

- One bundle gives the network a chat page for the server's models, and
  Ollama stays on 127.0.0.1.
- Chats stay in each browser: another browser or device starts empty
  and takes an export. History on the server, accounts, documents and
  web search wait for Open WebUI, after Python can load compiled
  packages.
- Ollama's library and parameters reach the page as Ollama gives them,
  so a new Ollama works without a new Hollama.
