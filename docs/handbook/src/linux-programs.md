<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

<!-- guide: org.dukovo.linux-base -->

# Linux programs

Dukovo runs programs built for Linux on x86-64. A static program runs by
its name, as any program does. A dynamically linked one needs the
libraries it was linked with, which come from the catalog as the Linux
base, the bundle `org.dukovo.linux-base`: glibc and its dynamic loader,
libstdc++, libgcc_s, libatomic, zlib, zstd, xz, bzip2, libffi, Expat,
libuuid and libcrypt, from the Freedesktop SDK 25.08 platform. Install it
once:

```
$ bundle install org.dukovo.linux-base
```

Then run the program with `linux run`, or type its name in the shell,
which runs a Linux program through `linux run` itself:

```
$ linux run ./hello
```

`linux run` gives the program a sandbox of its own: a root that holds
what a Linux distribution's root holds, the base's `/usr` read-only,
`/proc`, `/sys`, `/dev`, `/etc` and `/tmp`, and of your files only the
folder it was started in and a data folder of its own. `--allow` gives it
another file or folder read-only, `--allow-write` one it may change, and
`--home` all of your home. Node.js runs this way too (see
[Node.js](nodejs.md)).

The manual page linux(1) has the rest, and radix-linux(7) lists the
Linux system calls that Dukovo serves.
