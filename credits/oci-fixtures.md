<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

Section: Build, test and documentation tools
| [runtime-tools](https://github.com/opencontainers/runtime-tools) v0.9.0 by the Open Container Initiative | The validation tests of a container runtime, built by `ob` with Go as static Linux programs and run against Hull by the `containers-validation` boot test; test fixture only, never put in an image or a bundle (ADR 0635) | Apache-2.0 |
| [busybox](https://busybox.net) 1.38.0 (Docker's official image, on Debian 13) by Erik Andersen, Denys Vlasenko and its contributors | An OCI image layout of the image, fetched by its pinned digest, that Hull's tests and `ob bench`'s container rows run; test fixture only, on a test disk, never put in an image or a bundle (ADR 0637) | GPL-2.0-only |
| [Alpine Linux](https://alpinelinux.org) 3.24.4 (Docker's official image) by the Alpine Linux developers | An OCI image layout of its minimal root file system, fetched by its pinned digest, that Hull's tests run; test fixture only, on a test disk, never put in an image or a bundle; its packages are under their own licenses, mostly MIT, GPL-2.0-only and BSD | Various, per package |
