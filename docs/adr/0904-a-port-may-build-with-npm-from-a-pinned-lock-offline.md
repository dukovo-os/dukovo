<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0904. A port may build with npm, from a pinned lock, offline

- Status: Accepted
- Date: 2026-11-30

## Context

Web front ends, such as a chat page for Ollama (ADR 0902), are built
with npm and a bundler such as Vite on the build machine. What they
ship is static files: HTML, JavaScript, CSS and fonts, which any
browser runs and Radix only serves. Building them on Radix is not
needed, and Node for Radix is a port of its own for later.

A port's build uses nothing its recipe does not pin (ADR 0069), and
its bundle lists every component it holds with its license (ADR 0370).
An npm project pins its packages in `package-lock.json`, each by its
address on npm's registry and the SHA-512 of its tarball. npm can
install from its own cache without the network, but by default it also
runs packages' install scripts, asks the registry about audits and
updates, and fetches what the lock does not hold. Most of the packages
an npm build installs are build tools; the files the output holds come
from a few dozen of them.

## Decision

- **A recipe's `[npm]` names the lock**, a file in the port's
  directory. ob reads it (lock versions 2 and 3), fetches each package
  from the address it gives, which must be on registry.npmjs.org, into
  `target/ports/sources/npm`, and checks it against the SHA-512 the lock
  pins. Packages for another machine than the build machine (by their
  `os`, `cpu` and `libc`, as the native tools of Rolldown, esbuild and
  others are published) are left out.
- **The build runs offline.** ob puts the lock at the top of the
  patched source as `package-lock.json`, adds every fetched tarball to
  an npm cache of the build's own, and gives build.sh npm's settings:
  that cache, offline, no install scripts, no audit, no funding notes,
  no update notice. build.sh runs `npm ci`, which installs exactly what
  the lock pins or fails.
- **The build lists what it ships.** build.sh writes
  `$PORT_INFO/npm-packages.json`: each package whose files reach the
  output, by its folder in the lock, its name and version. A port's
  build tool writes it, such as a Vite plugin that lists the packages
  of the modules in the bundle it made. The recipe's `generators` adds
  packages whose code a tool writes into the output without a module
  naming it, such as Tailwind's CSS. A build that writes no list fails.
- **Each listed package is a component of the bundle**: its license
  from its `package.json`, or from the recipe's `[npm-licenses]` when
  it names none (each with a comment saying where it is stated), and
  the license and notice files at the top of its tarball. A package not
  in the lock, or whose license is unknown, fails the bundle. An entry
  of `[npm-licenses]` the output does not hold is an error.
- **Node 22.17 or later on the build machine**, the oldest SvelteKit
  3 runs on. `ob doctor` names it, the container and CI pin the same
  release, and building a port with `[npm]` without it fails with
  that hint. Node's version is not part of a port's stamp, as no other
  host tool's is; the packages it runs are.

## Consequences

- A web front end is a port like any other: pinned, built offline,
  with its licenses complete. Updating it means a new lock, which the
  port's script makes on a machine with the network.
- The build tools the build runs (Vite, Rolldown, Svelte's compiler)
  are pinned by the lock but are not components of the bundle, as the
  compilers of other ports are not.
- npm's packages for other machines are never fetched, so a lock made
  on macOS or Windows builds on Linux as long as it lists the Linux
  packages too, as npm's locks do.
