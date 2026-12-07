<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0936. Open WebUI is a service bundle on its own CPython 3.12 that answers 503 until it has an administrator

- Status: Accepted
- Date: 2026-12-07

## Context

Hollama (ADR 0905) keeps each person's chats in their browser. Open WebUI
is the chat interface people ask for next to Ollama: accounts with roles
and groups, chats kept on the server, model presets, prompts, folders and
search, and a code interpreter that runs in the browser. It is a Python
server of 175 packages and a page of 785 npm packages. ADR 0934 installs
the packages from a pinned lock into a bundle, ADR 0935 builds the page
from source, and the wheels of ADR 0915 provide the compiled packages.
What is left is the bundle: what runs, how it starts, who may use it
first, and what it may reach.

Three things in Open WebUI's own behavior decide the design. A fresh
install lets whoever opens the page first become its administrator, which
on a machine that listens on the network is whoever is quickest. It
writes into its own package folder (`data/` and `static/` inside
site-packages, which it deletes when `DATA_DIR` is not set), and it
refuses to start without `WEBUI_SECRET_KEY`. And at import it probes
Ollama's ports, reaches api.openai.com for a list of models, and looks
for a newer version, none of which a machine that reaches nothing but
Ollama should do.

## Decision

- **One port, `ports/open-webui`, makes the bundle** `com.openwebui.open-webui`
  0.13.5 under `LicenseRef-Open-WebUI` (with the older MIT and
  BSD-3-Clause code its LICENSE_NOTICE names, and Dukovo's launcher, MIT).
  build.sh builds the page (ADR 0935), then the wheel of Open WebUI from
  the same tree with hatchling, offline, from four wheels the recipe pins
  beside the two Pyodide pins it shares (hatchling, pluggy, tomlkit and
  trove-classifiers), and installs it into the site-packages `ob`
  filled, without dependencies. The programs pip writes for entry points
  are not in the bundle, as ADR 0934 says.
- **The bundle runs on its own CPython 3.12.** Open WebUI requires Python
  below 3.13, and the catalog's Python 3.15 is not a line it can use, so
  the recipe's `[python]` has `line = "3.12"` and `interpreter = true`:
  `bin/python3`, the standard library and the packages, about 410 MiB
  installed besides the page, as in the trial of ADR 0934. Two projects of
  the lock change: `psycopg-binary` is `psycopg-c`, and `uvloop` is left
  out. uvloop carries libuv, which has no Radix backend; uvicorn runs on
  asyncio's own loop. The LGPL-3.0 packages (psycopg, psycopg-c,
  psycopg2-binary, ldap3) are libraries the application imports, and
  their sources are the sdists the bundle's SBOM names with their SHA-256,
  which the catalog also publishes beside the wheels (ADR 0916). The
  bundle's license check allows those licenses, MIT-0, the Bitstream Vera
  and Qhull licenses of two files in Pyodide's wheels, and holds a text of
  each.
- **The notices are complete.** Four packages state a BSD license in a
  form no SPDX expression reads, and the recipe says which, with a comment
  where it is stated. Five distributions ship no license file
  (langchain-core, langchain-text-splitters, loguru,
  opentelemetry-util-http and starlette-compress): each project's own file
  at the locked version is kept in the port and put in the distribution's
  `.dist-info/licenses` folder before `ob` lists the package. The files
  Pyodide's `pyodide.asm.wasm` holds (CPython, zlib, bzip2, liblzma,
  Expat, libffi, SQLite and Emscripten's runtime) and the Rust crates of
  the encryption module are components of the recipe, and the license
  expressions of Pyodide's compiled wheels name what the files inside them
  hold.
- **`open-webui-server` is the service program**, a shell wrapper and a
  Python module of Dukovo's, with a manual page. `serve` sets the
  environment and runs Open WebUI under uvicorn on the socket Spark holds
  (descriptor 3), after the launcher's own tests have run at build time.
  Until an administrator exists it serves only a 503 page that says to run
  `elevate open-webui-server admin`, and nothing else is reachable: no
  sign-in, no first-visit sign-up. `admin` makes the administrator
  through Open WebUI's own code from a name, an email and a password, the
  password from standard input when that is not a terminal, and refuses
  when one exists unless `--reset`, which sets the existing one's new
  password.
- **The service** `open-webui` runs as the account of that name,
  `start = "when-enabled"`, `restart = "on-failure"`, ready once it
  listens on 8080, with 120 seconds for it, since Open WebUI imports about 150
  modules at start, and TERM with 15 seconds. Spark holds port 8080 (ADR
  0477). It needs `network.listen` 8080 and `network.outbound`, which is
  required as Hollama's is, since reaching Ollama on 127.0.0.1 takes the
  right to send (ADRs 0183 and 0184); nothing else is reached until the
  administrator turns on web search or an outside API. A recipe cannot
  name the certificate (a field of the manifest is deferred): the
  administrator adds `certificates = ["this-machine"]` with `service edit`,
  as for Hollama, and a renewed certificate reaches the service as
  Spark's SIGHUP (ADR 0512), which the launcher answers by reading it
  again, so that uvicorn's reading it only at start costs no restart.

- **The settings the launcher gives Open WebUI**, because a fresh install
  would otherwise write in its package folder or reach outside:

  | Setting | Value | Why |
  |---|---|---|
  | `DATA_DIR`, `STATIC_DIR` | the data folder, and `static/` in it | upstream writes both beside its code |
  | `WEBUI_SECRET_KEY` | 32 random bytes made at the first start, kept in the data folder, mode 0600 | it will not start without one, and sessions depend on it |
  | `OLLAMA_BASE_URL` | `http://127.0.0.1:11434` | no probe of Ollama's ports at import |
  | `OFFLINE_MODE` | `true` | no Hugging Face downloads, no version check |
  | `ENABLE_OPENAI_API` | `false` | otherwise it lists models from api.openai.com |
  | `ENABLE_COMMUNITY_SHARING`, `ENABLE_PIP_INSTALL_FRONTMATTER_REQUIREMENTS` | `false` | no links to openwebui.com; no pip at start, there is no compiler |
  | `USE_SLIM_DOCKER` | `true` | the slim set's behavior: no chromadb, torch or pydub |
  | `RAG_EMBEDDING_ENGINE` | `ollama` | no sentence-transformers |
  | `ENABLE_SIGNUP` | `false` | the administrator opens sign-ups |
  | `SCARF_NO_ANALYTICS`, `DO_NOT_TRACK`, `ANONYMIZED_TELEMETRY` | `true`, `true`, `false` | for the libraries that read them |

  What the administrator changes in Open WebUI's pages is kept in its
  database, as upstream keeps it; the environment only seeds a new one.
- **The data folder holds** the database (SQLite), uploads, cache, the
  secret key and the writable copy of the static files, and the
  bundle's `[bundle.data]` has backups keep settings and data.
- **It is built after the wheels.** A port with `[python]` is built on
  the wheels, which are built on the other ports, so it comes after both.
  `ob ports --no-python-apps` and `ob ports stamps --no-python-apps`
  leave out such ports and those that need them; CI's Ports job builds
  and names its cache that way, as the wheels would take it past its 120
  minutes, and every command that builds the ports on its way leaves them
  out. `ob ports` builds them, and without the wheels fails saying to run
  `ob wheels` first. CI's wheels job builds them after the wheels and
  keeps each one's stamp, install list, folder and bundle in its cache,
  whose key also names the port and the code that installs and packs it;
  the boot job restores that cache, and the `open-webui` test runs only
  for the paths that run the wheels job. `ob catalog sign` builds the
  other ports, then the wheels, then these.
- **The boot test `open-webui`** installs both bundles on a root grown to
  3 GiB, enables the services, and checks the 503 (the sign-in's too),
  the administrator made from standard input, a sign-in through
  `/api/v1/auths/signin`, the tiny model listed through `/api/models`, a
  streamed completion through `/api/chat/completions`, the same token
  after a restart of the service, and that no TCP connection leaves the
  machine's own addresses.

## Consequences

- Open WebUI is installable beside Ollama in two commands and one
  password, and a fresh install reaches nothing but Ollama on 127.0.0.1.
- The bundle is large: about 600 MiB installed, from a .dkv file of
  226 MB, most of it the page with Pyodide's packages and the Python
  packages.
- The first start's time on Radix is a number only a run shows; the
  service's 120 seconds are a guess, and the test allows 300.
- Updating Open WebUI means a new lock (ADR 0934, `update-lock.sh` for the
  npm lock), new pins for Pyodide's wheels, and compiled projects with
  recipes at the locked versions first.
- Deferred, each in docs/deferred.md with what it waits on:
  - Documents, knowledge bases and memory (RAG): the slim set allows only
    pgvector as a vector store. It waits on a pgvector port and on where
    its database runs.
  - Speech to text on the machine (faster-whisper): CTranslate2 and
    onnxruntime are large C++ builds. The browser's own speech input works.
  - uvloop: it waits on libuv for Radix.
  - Python 3.15: Open WebUI requires 3.12 or older.
