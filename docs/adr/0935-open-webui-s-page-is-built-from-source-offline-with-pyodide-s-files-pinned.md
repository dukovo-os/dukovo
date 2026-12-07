<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0935. Open WebUI's page is built from source, offline, with Pyodide's files pinned

- Status: Accepted
- Date: 2026-12-07

## Context

Open WebUI (ADR 0936) is a Python server and a page, a SvelteKit app
that runs in the browser. Its wheel on PyPI holds the page already
built: 256 MB of minified JavaScript, WebAssembly and Python wheels that
nobody at Dukovo built and whose parts no notice lists. The credits rule
(ADR 0370) asks for every component of a bundle with its license, and a
port builds nothing its recipe does not pin (ADR 0069). Hollama's page
is built that way from an npm lock (ADR 0904, 0905); Open WebUI's is
about eight times larger and has two more problems.

- Its build is not repeatable. `scripts/prepare-pyodide.js` installs
  Pyodide's packages from the jsDelivr CDN with micropip, and downloads
  the newest wheel of ten pure Python packages from PyPI, at build time.
  The page then holds whatever those were that day.
- Its lock has 1,311 packages, among them Cypress, ESLint, Prettier,
  Vitest and Sass, which the build does not run, and packages with
  install scripts that need the network (Cypress, onnxruntime-node,
  Sharp).

The release's source is on GitHub, whose archives of other
organizations' repositories are not reachable from every build machine.
PyPI's sdist, `open_webui-0.13.5.tar.gz`, is the whole repository tree at
the release (its wheel records the commit, 926f826e), including
`package.json`, `package-lock.json` and the scripts.

## Decision

- **The source is the sdist**, pinned by its SHA-256 as any release
  archive is. The recipe has an `[upstream]` for the tag `v0.13.5`.
- **The npm packages are upstream's lock, less what the build does not
  run.** Patch 0001 drops from package.json 16 development tools and
  two dependencies (the adapters for Node and for a host chosen at
  build time, and undici, which the proxy settings of
  prepare-pyodide.js used). `update-lock.sh` starts from upstream's own
  lock at the release, so that every package that stays keeps its
  version, and `prune-lock.js` takes out what is no package's
  requirement any longer: packages that tools name as optional peers
  (Sass for Vite), and the entries npm writes for packages carried inside
  another's tarball, which have no address to fetch. The lock has 785
  packages (1,311 before), each fetched by its SHA-512 (ADR 0904), and
  `npm ci` installs it as it is, without `--force` or
  `--legacy-peer-deps`. The packages that keep install scripts
  (core-js, esbuild, onnxruntime-node, protobufjs and Sharp, which
  transformers.js needs only on Node, and fsevents, which no Linux
  machine installs) are only fetched: ob runs npm without install
  scripts, and the page holds none of them. Node's version is the
  build machine's, 22.17 or later (ADR 0904), and upstream's
  `engine-strict` accepts every 22.
- **Pyodide's files are pinned, and the build takes every one from
  disk.** A recipe may list files to download, `[[download]]`: a name, a
  version, an https:// URL, the SHA-256, a path in the source and a
  license. ob fetches each by its SHA-256 into
  `target/ports/sources/downloads`, where a file that is there is used
  without the network, copies it to its path before the patches are
  applied, and makes each a package of the license manifest, with the
  license and notice files of a wheel's `.dist-info` as its notices. The
  recipe lists the 53 wheels of upstream's full page: 43 of Pyodide's
  314.0.3, from its CDN, at the SHA-256 of its npm package's
  `pyodide-lock.json`, and ten pure Python ones from PyPI, at the
  versions upstream's own wheel holds. They go to `static/pyodide`;
  Pyodide's other files (the interpreter, the standard library, the
  lock) come from the npm package. Patch 0002 keeps what
  `prepare-pyodide.js` did to the lock, which comes out byte for byte
  as the one upstream's wheel holds, and fails the build if a package
  the page names has no wheel. The browser's code interpreter, with
  numpy, pandas, matplotlib, scikit-learn, scipy and the rest, then runs
  with no network.
- **The page is the same at each build.** build.sh gives Vite
  `APP_BUILD_HASH`, the release's commit, and `APP_BUILD_CHANNEL`,
  `main`, as a release's build has them, so that nothing in the output
  comes from the clock or from a git repository that is not there (or,
  as the work folder is, that is the checkout's). Source maps are left
  out (patch 0003), as upstream's slim image leaves them out. The page is
  built into `build/` in the source tree, and `hatch_build.py` (patch
  0004) only checks that it is there, so that the wheel of the next step
  takes it as `pyproject.toml` says. A copy is in
  `$PORT_INFO/for-bundles/page`.
- **The credits are complete.** The packages the page's modules come from
  are listed by the plugin Hollama's port has, now shared
  (`shipped-packages.js`, which also tells Vite 5's builds apart), with
  the license each `package.json` states. Fonts, emoji graphics and the
  encryption module, which upstream keeps without notices, are
  `[[bundled]]` entries or `notices`: Inter and Vazirmatn (OFL-1.1), the
  Twemoji graphics (CC-BY-4.0), and the file in which upstream lists the
  Rust crates of its encryption module.
- **The license is `LicenseRef-Open-WebUI`**, the text of its LICENSE
  (BSD-3-Clause with a fourth clause) in `LICENSES/`, with LICENSE_NOTICE
  and LICENSE_HISTORY as notices, since parts of the code are under MIT
  and BSD-3-Clause. The clause forbids altering, removing or replacing
  the name, logo and other marks of Open WebUI outside its exceptions;
  none of the patches touches them, and the page is built as upstream
  has it.

## Consequences

- One build gives the same page at each run, from sources pinned by
  hash, with every npm package and every Pyodide file in the license
  manifest. Updating it means a new lock (`update-lock.sh`, with the
  network) and new `[[download]]` entries for Pyodide's and PyPI's files.
- `[[download]]` is general: any port that needs a file as it is can pin
  it, and a bundle with Python wheels served to a browser lists them the
  same way.
- The 43 files from the Pyodide CDN are the only part of the build that
  needs jsDelivr, and only until they are in the cache; they are
  byte for byte upstream's, as their SHA-256 says.
- One part of the page is not built from source: the WebAssembly module
  of upstream's encryption, which upstream builds from Rust with
  wasm-bindgen and commits (`src/lib/encryption/vendor`). upstream's own
  `crypto:verify`, which runs before every build, checks that those files
  are the ones its source's fingerprint names. Building it here means
  the 144 crates it uses and a Rust toolchain for WebAssembly, and waits
  for a reason.
- The page it builds is, file for file, the one in upstream's own
  wheel of the same release, apart from the source maps and their
  `sourceMappingURL` comments, which is how the pins were checked.
- Both the Open WebUI wheel and the bundle (ADR 0936) take the page from
  here.
