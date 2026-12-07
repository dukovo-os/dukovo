<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0915. ob builds Python packages for Dukovo as wheels, from their sources, and checks them

- Status: Accepted
- Date: 2026-12-06

## Context

Python on Dukovo loads compiled modules through the dynamic linker (ADR
0911), and a wheel tagged `dukovo_1_0_x86_64` is the one a package for it
comes in (ADR 0913). PyPI has none: its wheels are for Linux, whose C
library is not Dukovo's, and a package that has none builds from its
source with a compiler, which Dukovo does not have. So wheels must be
built elsewhere, from each package's source, and a wheel is a program
that people install and run: it must be known to need only what the
system has.

The Python build tools run on the build machine, and ask Python what
system they build for: its platform, its compilers, its flags, the suffix
of its modules. Asked on the build machine's Python, they would build for
Linux. Linux wheels built that way, or compiled files that look for a
library nobody ships, fail only when a person imports them.

## Decision

- **`ob wheels` builds them.** A recipe, `wheels/<project>/recipe.toml`
  (with `patches/` as a port has), names one project of PyPI, its sdist
  with the SHA-256 and the date it was published, the backend that builds
  it (`setuptools`, `meson-python`, `maturin`, `scikit-build-core`,
  `hatchling` or `flit-core`, checked against the sdist's own
  `pyproject.toml`), the lines
  of Python it is built for (or `abi3` for one build of the stable ABI),
  the ports whose static libraries it links, settings for the build (`env`
  and `config_settings`, which are options of the backend), the modules to
  import and a one-line check to make after them. A project
  that only needs Python (cffi needs pycparser) is `pure`: one wheel of
  Python alone, for every line, with no compiled file.
- **The build Python is the python port's own host build** of the same
  version, kept runnable in `out/ports/<port>/build-python`, which CI
  caches as it caches the ports, and relocatable. It has zlib, TLS,
  ctypes, bz2 and lzma, which the build container (and CI) install as
  `-dev` packages.
- **A virtual environment** of that Python, `out/wheels/env/<line>/`, has
  the build requirements of `wheels/build-requirements-<line>.txt`: each
  pinned and hashed, installed with `--require-hashes`, from wheels only.
  A `sitecustomize.py` there, active only in a build ob starts, makes the
  backend see Dukovo: the platform is Radix, `platform.system()` is Dukovo,
  and sysconfig is the data of Python as built for Dukovo, with the
  compilers and flags the toolchain gives and the wheel platform
  `dukovo-1.0-x86_64`. Pip and the build tool run as the build machine's
  Python does.
- **The build** is `python -m build --wheel --no-isolation
  --skip-dependency-check` on the sdist, which ob fetched, checked against
  the recipe's SHA-256 and unpacked, with the toolchain's compilers, no
  index, `SOURCE_DATE_EPOCH` the sdist's date and `PYTHONHASHSEED=0`. The
  build runs with an environment that ob makes whole (`env_clear`), and a
  recipe's `env` may not change what ob sets there: the search path, the
  clock, the language, the home and temporary folders, the compilers and
  tools, and the names that begin `DUKOVO_`, `_PYTHON_`, `PYO3_`, `CARGO`,
  `RUST`, `MATURIN_`, `PYTHON`, `PIP_`, `PKG_CONFIG`, `LC_` and `LD_` are
  refused when the recipe is read. `CFLAGS`, `CXXFLAGS` and `LDFLAGS` are
  the exceptions: the recipe's follow ob's. The compilers are told to
  write the names `/dukovo` (the checkout), `/dukovo-target` (a build
  directory outside it), `/build` (the build's work folder) and, for Rust,
  `/cargo` (the crates' folder) where they would write a path (`-ffile-prefix-map`
  for C and C++, `--remap-path-prefix` through `CARGO_ENCODED_RUSTFLAGS`
  for Rust, as ADR 0535 does for programs), so that `__FILE__`, assertions
  and panics name no folder of the build machine and a wheel is the same
  file in every checkout.
- **C++ links `libc++.so.1`.** The link of every module is given `-L` naming
  the llvm-runtimes port's `for-bundles/libraries` (`LDFLAGS`, and the cross
  file's link arguments for Meson), where the unversioned `libc++.so` is that
  the sysroot does not have (ADR 0919). The C++ compiler's own `-lc++` then
  takes the shared library before the static one: the module needs
  `libc++.so.1` and `libc.so`, and nothing else.
- **meson-python gets a cross file** that ob writes into the build's work
  folder: the toolchain's `c`, `cpp`, `ar`, `strip` and `nm`, `pkg-config`
  (with `PKG_CONFIG_LIBDIR` the sysroot's), the build Python as `python`,
  `[host_machine]` of system `radix`, CPU family and CPU `x86_64`, little
  endian, and `[properties]` that say `needs_exe_wrapper` (a program built
  cannot run on the build machine) and `longdouble_format` is
  `INTEL_EXTENDED_16_BYTES_LE`, which numpy asks of a build that cannot
  run a program to find out. It is passed as `-Csetup-args=--cross-file=`,
  and a recipe's `config_settings` follow (numpy's
  `setup-args=-Dallow-noblas=true`). Ninja and pkg-config are the build
  machine's.
- **maturin builds packages in Rust** with the toolchain's maturin
  (`out/toolchain/maturin/bin/maturin`, ADR 0914), first on the search
  path: the build requirements hold PyPI's maturin wheel for its Python
  front end, the backend that `pyproject.toml` names, and ob deletes the
  program that comes in it. `CARGO` is Cargo for Radix
  (`x86_64-radix-cargo`, which gives crates the ports patch for Radix,
  target-lexicon among them, in place of crates.io's, and the pinned
  nightly), `MATURIN_PEP517_ARGS` is `--offline --target
  x86_64-unknown-radix`, `PYO3_CROSS_LIB_DIR` is a folder of the
  environment that has the target's `_sysconfigdata` and, for the lines
  that write one, its `build-details.json`, and `PYO3_CROSS_PYTHON_VERSION`
  is the line. Cargo uses a crate that the ports patch for Radix only at
  the version of the patched crate, so ob moves the package's `Cargo.lock`
  to it, for each crate of ports/rust-crates (and the libc crate of
  rust-std) that the lock names at another version of the same compatible
  line: `cargo update -p target-lexicon@0.13.6 --precise 0.13.5`, to take
  the one that ADR 0914 needs, is logged as it is made. The crates are
  then fetched, `cargo fetch --locked`, into `target/wheels/cargo`, and the
  build, which asks for no `--locked` as the patches change the lock's
  entries for the crates they replace, goes offline: that folder is what
  CI keeps to build with no network. A sdist with no `Cargo.lock` is
  refused. maturin and Cargo also ask the compiler for the target by its
  name, which rustc takes only as a file, so the build's `RUSTC` is a
  script of ob's that gives it the file.
- **The check reads each ELF file of the wheel itself**, as the dynamic
  linker does: from its program headers and its dynamic segment, never
  from its section headers, which the loader does not read and a file may
  leave out. It finds each table by its address in the loadable segments,
  takes a symbol table's length from its hash tables, and refuses a file
  it cannot read whole: a table outside the file, a string past the end of
  the string table or with a control character in it, a table named
  twice, a symbol table no hash table counts, a relocation of a symbol
  past that count. Text that a tool prints of a file is not read, so that
  a file cannot hide what it needs by how the tool would print it.
- **The check is a function** of those facts and of a policy kept as data
  (`tools/xtask/src/wheels/policy/dukovo_1_0.toml`). Each compiled file is
  a shared library for x86-64, not a program, named `*.so` (or `*.so.N` in
  the wheel's own `<project>.libs/` folder), and not in the `.data`
  folder's `scripts`, `headers` or `data`; a file in its `purelib` or
  `platlib` is checked where pip installs it. It may need only `libc.so`,
  `libc++.so.1` and libraries of the wheel's own `<project>.libs/` folder,
  its run path may only reach that folder through `$ORIGIN`, every symbol
  it leaves undefined and not weak, whatever its binding, must be defined
  by a library it needs or be one of Python's own that `python3` exports
  (a name that starts with `Py` or `_Py`, of the stable ABI alone for an
  `abi3` wheel), and it has no executable stack, no segment both writable
  and executable and no text relocations. python3 exports the symbols of
  the libraries linked into it too (OpenSSL, zlib, SQLite), and a module
  that takes them from it breaks the policy. A wheel tagged for the
  platform holds a compiled file, one of Python alone holds none, and its
  `.dist-info` folder is named for the project's normalized name and its
  version (`markupsafe-3.0.4.dist-info`), as its file is. A
  breach stops the build and names the file, the rule and the symbol or
  library. `ob wheels check FILE.whl` makes the same check of a wheel that
  exists, with its `RECORD`.
- **The wheel is written again**: a text file of it that names a folder of
  the build has the name the compilers give the folder instead (numpy's
  `__config__.py` writes its compilers, flags and Python into itself),
  compiled files stripped, tag checked
  (`cp312-cp312-` or `cp312-abi3-` and the platform of the policy), `RECORD`
  made again, and the archive written the same on every run, by the one
  zip writer that the `python` boot test's probe wheels use too; the
  stripped wheel is checked again. The output is `out/wheels/<line>/*.whl`,
  `out/wheels/wheels.json` (each file's SHA-256, size, project, version,
  line, license, sdist and the ports it links) and an SPDX document,
  `out/wheels/wheels.spdx`, which says that each wheel was made from its
  sdist and links the ports statically. The index lists the wheels of the
  recipes as they are now, and a wheel of a recipe that has gone, or of
  an earlier version, is removed. A wheel whose inputs did not change is
  not built again; the code of the check and of the zip writer is one of
  them.
- **A recipe may build other versions of its project.** `[[also]]` tables
  of a recipe each name a `version`, its sdist (`source = { url, sha256,
  epoch }`) and, if they differ from the recipe's own, its `pythons` or
  `abi3`; everything else (backend, `links`, `env`, `config_settings`,
  `imports`, `smoke`, patches) is shared. `ob` reads the recipe as one
  recipe for each version, so each version and line is a wheel of its own,
  with its own stamp (which holds the version and the sdist's SHA-256) and
  its own entry in `wheels.json` and the SBOM, and `./ob wheels PROJECT`
  builds all of them. Open WebUI pins pydantic-core 2.46.4 and numpy 2.4.6
  where the recipes build the newest, and pydantic names the pydantic-core
  it needs exactly, so both versions are built (numpy 2.4.6 for 3.12, which
  Open WebUI runs on, and pydantic-core 2.46.4 for both lines).
- **A package in Rust that vendors its crates or keeps its lock deeper**
  has what a recipe's patches can change: they apply before the backend
  is checked, so a patch may give a package the backend `ob` builds with
  (bcrypt and tiktoken build with setuptools-rust, which the build does not
  have: a patch makes each a maturin project of the same module, and
  tiktoken's, which has no `Cargo.lock`, adds one made with Cargo), or
  take away the vendored source that stops the crates of ports/rust-crates
  from being used (orjson's `.cargo/config.toml`); a package whose
  `Cargo.lock` is not at the top of the sdist says where in `crates`
  (bcrypt: `src/_bcrypt`). `ob` stops, saying why, if a crate the ports patch
  stays at its old version after the lock was moved to the patched one.
- **`links` gives the build the ports' headers and static libraries**:
  `-I` and `-L` for the folder where the port keeps them: its
  `out/ports/<port>/for-bundles` when it has one (openssl does, since its
  static libraries are not in the sysroot), else the sysroot's `system`
  folder, where the ports install theirs; a port that has built neither
  stops the build, saying to run `./ob ports`. The link is given
  `-Wl,--exclude-libs,ALL`, so that a module that holds a port's static
  library does not export its symbols (lxml and Pillow would have exported
  libxml2's and zlib's). For `openssl` in a package in Rust
  `OPENSSL_STATIC=1` and `OPENSSL_DIR`, `OPENSSL_INCLUDE_DIR` and
  `OPENSSL_LIB_DIR` for the openssl crates, so that cryptography's wheel
  holds OpenSSL and needs only `libc.so`.
- **A wheel for the stable ABI says the line that built it.** maturin tags
  a package's `abi3` wheel with the oldest Python its crate supports
  (`cp310-abi3` for PyO3's `abi3-py310`); the wheel is named for the line of
  its recipe (`cp312-abi3`, the oldest that Dukovo has), and `ob` writes
  that tag into its `WHEEL` before the check, which then reads the name and
  the file the same. It rewrites only a tag of the form `cp3N-abi3-` and the
  platform of the name, with N no newer than the line, and refuses any other
  (a build that is not the stable ABI is not labeled as one), and a wheel
  that holds a module named for one version (`.cpython-312-`).
- **The wheel keeps the licenses of what it links.** For each port in
  `links`, `ob` copies the port's license and notice files into
  `<dist-info>/licenses/<port>/` before it writes `RECORD`, so that a wheel
  that holds a library carries that library's license; the recipe's
  `license` is the project's own, and the SBOM lists each linked port with
  its own license. A license that is no SPDX license (`LicenseRef-`) has its
  text in the recipe's `license_texts`, which the SBOM carries.
- **A version of a project with patches of its own** keeps them in
  `patches/<version>/`; the files of `patches/` apply to every version, and
  those of `patches/<version>/` after them to that one, so that a patch for
  one version is never applied to another with fuzz.
- **A backend that the sdist keeps in its own tree** (`backend-path`, and a
  `build-backend` that names a module of it, as Pillow's `backend` or
  frozenlist's `pep517_backend.hooks`) is built as setuptools only when the
  recipe names it as `in_tree_backend`; another project that happens to
  use the same module name is not built by a backend nobody looked at.
- **The stamp of a wheel holds the build's own logic**: `wheels.rs` and the
  recipe reader, the reproducibility and rustc wrappers, and the toolchain's
  versions, besides the check and the zip writer, so that a change to how
  wheels are built builds them again.
- **The `python-wheels` boot test** installs both lines of Python for one
  person and, with each line's pip, that line's wheels from a disk with no
  index, then imports each recipe's modules and runs its check with each
  line. A project that has two versions for a line is installed in two
  rounds, the newest of each project first and then the older version of
  the projects that have one, over it, with the script run after each, so
  that every version of every wheel is installed and imported; pip
  installs each round with `--no-deps` and the names `project==version`,
  as every dependency of a wheel that a check imports is a recipe too. The
  test builds no wheel: a wheel that is missing or stale (its stamp says
  so) fails it, saying to run `./ob wheels`. CI builds wheels in a job of their own, only when a change reaches
  wheels, the Python ports or the ports whose static libraries python3
  links, the C library, the Rust standard library and crates, maturin, the
  C++ runtime, the policy or the code that builds, checks and writes them; the
  boot tests wait for that job and take its wheels.

## Consequences

- A package for Dukovo is a recipe and a hash, built from source by ob,
  and a wheel that links what the system lacks is refused when it is
  built, not when it is imported.
- The first build of a line fetches its requirements from PyPI; builds
  after it need no network. Nothing but a cleared environment and pip's
  `PIP_NO_INDEX` keeps a build from the network, though: a build script
  that opens a connection is not stopped (deferred).
- The set of symbols a wheel may use is today the current C library's. When
  1.0.0 is tagged, the lists freeze, as ADR 0913 says, and release
  tooling fails a release whose `libc.so` loses a symbol of a frozen list
  (deferred).
- greenlet and numpy (C++), the Rust packages of Open WebUI's lock
  (pydantic-core, orjson, cryptography, bcrypt, jiter, rpds-py, tiktoken,
  pycrdt, watchfiles, uuid-utils), psutil (ADR 0918) and the pure packages
  they import (typing-extensions, anyio, idna) have recipes. numpy has no
  BLAS or LAPACK yet (`docs/deferred.md`). A package in Rust that needs a
  crate ports/rust-crates lacks for Radix stops at the first build that
  finds it, and its recipe joins with the patch (getrandom 0.3 and
  mac_address 1.1.8 are the two so far).
- The build requirements hold cffi (a wheel of the build machine's own
  platform, the one exception besides maturin: cryptography's and
  brotlicffi's builds generate C with it on the build machine), with
  poetry-core, hatch-vcs, hatch-fancy-pypi-readme and expandvars.
- The packages of C and C++ that Open WebUI's lock names have recipes, for
  both lines or as one abi3 wheel: aiohttp with multidict, frozenlist,
  propcache and yarl, argon2-cffi-bindings, brotli, brotlicffi,
  google-re2, hiredis, httptools, lxml, pillow, psycopg2-binary, psycopg-c,
  pycares, pyyaml, regex, sqlalchemy, websockets, wrapt, xxhash and
  zstandard, and pure ones (aiohappyeyeballs, aiosignal, attrs, psycopg)
  that the boot test's install from a disk with no index needs. A
  recipe's `links` now also gives the compiler `-I` and `-L` for the
  headers and static libraries of the port.
  Backends that sdists keep in their own tree (`backend-path`) count as
  their setuptools or poetry-core; scikit-build-core is given the
  toolchain's CMake file. The ports of the libraries are libxslt,
  libjpeg-turbo, freetype, libwebp, libyaml, abseil-cpp and re2,
  all static and position independent. Patches: abseil-cpp knows
  Radix has `gettid`, threads, TLS and `mmap`; pycares has a
  configuration for Radix; psycopg2 and psycopg-c find the libpq of the
  sysroot through a `pg_config` that the patch writes, and psycopg-c reads
  `endian.h`; google-re2 links re2 and abseil through pkg-config.
  psycopg2-binary is built from its own sdist, with libpq and OpenSSL
  linked statically (LGPL-3.0-or-later with its own OpenSSL exception,
  `LicenseRef-psycopg2-OpenSSL-exception`, whose text is in the recipe: the
  sdist it is built from is published beside the wheel). psycopg-binary,
  which the lock names, has no sdist, so psycopg-c stands for it
  (`docs/deferred.md`). grpcio builds gRPC's core from the sdist with its
  bundled abseil, BoringSSL (from its C code, not its assembly), c-ares, re2,
  upb and zlib; a patch gives Radix a block in `port_platform.h` and the lists of
  POSIX systems (the poll engine, no epoll), Linux's flags in `setup.py`
  and a c-ares configuration, and the abseil patches of the port. Its
  build is the longest of the wheels (half an hour for both lines).
- A pip upgraded from PyPI takes the wheels as before (ADR 0913); the
  catalog's own index of them is a later decision.
