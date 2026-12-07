<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0934. ob installs a Python application's packages from a pinned lock, with the wheels it built

- Status: Accepted
- Date: 2026-12-07

## Context

Open WebUI is a Python application of 175 packages, and its bundle runs
without the network and without a compiler (ADR 0370). `ob wheels`
builds the compiled ones for Dukovo as wheels (ADR 0915); the pure ones
are on PyPI. A port's build uses nothing its recipe does not pin (ADR
0069), and its bundle lists every component with its license.

Upstream pins its packages in `backend/requirements-slim.lock`, made by
`uv pip compile --universal --generate-hashes`: every project with its
version and the SHA-256 of each of its files, for every system, with the
environment marker (PEP 508) of the lines that differ by system. Pip can
install such a lock offline from a folder of wheels, `--require-hashes`,
for another platform than the one it runs on (`--platform`,
`--python-version`, `--abi`, `--target`). Three things stand between that
and a bundle: which lines of the lock hold on Dukovo, where each wheel
comes from, and what pip leaves in the folder that differs from run to
run.

## Decision

- **A recipe's `[python]` names the lock** (`lock`, in the port's
  directory or in its source), the `line` of Python, and what differs
  from the lock: `replace`, a project Dukovo builds as another project
  of the same version (`psycopg-binary = "psycopg-c"`, as the first has
  no sdist), and `leave-out`, projects the bundle does without (`uvloop`
  carries libuv, which has no Radix backend), each with a comment saying
  why. `interpreter = true` puts the line's `python3` and standard
  library, from the python port's bundle, into the bundle, which then
  runs by itself as every bundle does; the port `depends` on that port.
  A name that the lock does not pin is an error. Unknown keys are
  refused, as in every table.
- **The markers are evaluated for Radix by pip's own `packaging`**, which
  the build Python's pip vendors: `sys_platform` is `radix`, `os_name`
  `posix`, `platform_machine` `x86_64`, `platform_system` `Dukovo` (the
  kernel's `uname`), `implementation_name` `cpython`,
  `platform_python_implementation` `CPython`, the version of Python the
  line's, and nothing from the build machine. ob has no marker parser of
  its own, so the markers mean what they mean to pip. Two lines of a
  project that both hold are an error.
- **Each wheel is Dukovo's or PyPI's.** A project with a recipe in
  `wheels/` takes the wheel in `out/wheels/<line>/`, whose version must
  equal the lock's; if it does not, the error names the project and both
  versions. A project without a recipe takes the wheel of Python alone
  (`py3-none-any`, or `py3N` up to the line) of the pinned version whose
  SHA-256 the lock holds: ob finds the file through PyPI's JSON API,
  fetches it once into `target/ports/sources/pypi/<sha256>/`, and checks
  the bytes against the hash before using them; a file from anywhere but
  files.pythonhosted.org is refused. A project that is compiled with no
  recipe, or has only a source distribution, stops the build. ob never
  builds an sdist on its own. Every project that cannot be had is named
  in one error with its reason, so that a lock is answered for in one run.
  A wheel of Dukovo's must be the file `wheels.json` records (its
  SHA-256 is compared), and the lock must pin it: by the wheel's own hash
  or by that of the source distribution it was built from, which
  upstream's lock holds; a project taken as another (`replace`) is not
  compared with the lock, which pins the other's files. A wheel for a later
  line than the one asked for is named so, and an index of wheels that
  cannot be read is reported, not taken for no wheel built. PyPI's file
  names are checked before curl writes one: no `/` or `\`, no leading `.`,
  and the project and version of the lock.
- **pip installs offline from the wheels alone**, with the SHA-256 of the
  wheel in hand in place of the lock's, isolated from the build machine's
  settings (`-I --isolated`, no `PIP_*` variable) (`--no-deps --no-index
  --find-links --require-hashes --only-binary=:all: --platform
  dukovo_1_0_x86_64 --implementation cp --python-version <line> --abi
  cp<NN> --target <bundle>/lib/python<line>/site-packages`), with the
  pip of `ob wheels`' build environment. build.sh then runs, with
  `$PORT_PYTHON` and `$PORT_SITE_PACKAGES`, and may add to the
  site-packages (the application's own wheel, which names torch's
  dependencies, goes in with `--no-deps`).
- **What varies is taken away.** The programs pip writes for entry points,
  the C headers and the other files a wheel's `data` scheme puts beside
  the library, and `direct_url.json` (the path of a checkout, when build.sh
  installs a wheel by its path), are removed with their lines of each
  `RECORD`: the first line of a program names the build machine's Python,
  and a bundle gives its commands itself. All Python files, the
  standard library's too, are compiled again with `--invalidation-mode
  unchecked-hash` for the path they have once installed, in one process:
  marshal writes a back reference for each object another holds, so
  with several workers a file's bytes depended on which files the worker
  had compiled before. Two runs give the same bundle, byte for byte.
- **The compiled files are checked again.** Every ELF file in the
  site-packages must be one a `RECORD` lists, is held to the policy of
  the platform (ADR 0913) as the file of its distribution, with the
  stable ABI alone for an `abi3` wheel, and is refused in a wheel of
  Python alone. The bundle's own library check at packing (ADR 0900)
  still applies.
- **Each distribution is a component of the bundle.** Its name and
  version are its `METADATA`'s; its license is its `License-Expression`,
  else its `License` where that is an SPDX expression or a name ob knows
  (`MIT License`, `Apache 2.0`), else the one license its classifiers
  name; a wheel of Dukovo's whose metadata says nothing has the license of
  its recipe. A license that is none of these is an error, unless the
  recipe's `[python-licenses]` states it, each with a comment saying where
  it is stated, as `[npm-licenses]` does (ADR 0904); an entry for a
  package the bundle does not hold is an error. The notices are the files
  of `licenses/` in its `.dist-info` folder, those `License-File` names,
  and those at the top of the folder named like a license; a name that is
  absolute, has anything but plain names in it, or leads out of the
  `.dist-info` folder by a link is no license file. The classifiers `Apache
  Software License` (no version) and `LGPLv2` do not say which license and
  are not read. A `[python-licenses]` entry for a distribution whose
  metadata already states a license is an error, so that an override never
  hides a change. The download location of a PyPI package is its project
  page, the source distribution's address for a wheel of Dukovo's, and the
  package URL (`pkg:pypi/<name>@<version>`, the name as PEP 503
  normalizes it) is set for each distribution, not guessed from the
  address. The ports a wheel of Dukovo's links statically (`links`, which
  `wheels.spdx` lists as STATIC_LINK) are components of the bundle with
  the compiler-rt builtins, as the `links` of a bundle are, so their
  licenses are held to the allow-list and their texts are in the bundle.
- **The patches of a copyleft wheel are offered with its sdist.** ADR 0916
  publishes the sdist of a package under a license of the GPL's family
  beside its wheel, but Dukovo builds some of those wheels with its own
  patches (`wheels/psycopg-c`, `wheels/psycopg2-binary`), so the sdist
  alone is not the Corresponding Source. For such a recipe `ob wheels`
  writes the patches as one file beside the sdist, `STEM.dukovo-patches.tar`
  (a ustar archive of the recipe's patches in the order they apply, with
  fixed modes, owners and times, so the bytes are the same every run), and
  `wheels.json` names it with its SHA-256. `ob catalog sign` signs it as
  `python/sources/STEM.dukovo-patches.tar` in the `python` role, as it
  signs the sdist: never again as other bytes, and taken out only with the
  sdist and the wheel. A wheel under another license, or with no patches,
  has none. The comment of the wheel in `wheels.spdx`, and that of the
  package in the license manifest of a bundle that installs it, say where
  it is, with its SHA-256, as the download location says where the sdist is.

- **A port is built again when a wheel it holds changes.** The port
  `depends` on the python port of the line. Its stamp counts the code of
  this ADR, the policy and the code that checks by it, the platform's
  release, the line's build requirements and the names of the recipes in
  `wheels/`; the wheels are built after
  the ports, so ob also compares the SHA-256 of each Dukovo wheel it
  installed with the one in `out/wheels/wheels.json`.

## Consequences

- Open WebUI's slim lock resolves completely with the wheels of step 4: 46
  projects from recipes, with `psycopg-binary` as `psycopg-c` and
  `uvloop` left out, and 129 pure projects from PyPI, one bundle of 414 MB
  with the standard library, 366 MB of it the packages.
- Updating the application means a new lock, whose compiled projects need
  recipes at the locked versions first: the error says which.
- A change to a wheel recipe changes the bundles that hold the wheel only
  once `ob wheels` has built it, and then `ob ports` builds them again.
- The licenses of the packages are now the bundle's to answer for: a
  license outside the allow-lists, or one without a text in the
  repository, fails the bundle when it is packed, with the package
  named.
