<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0913. A Python package built for Dukovo is a wheel tagged `dukovo_1_0_x86_64`

- Status: Accepted
- Date: 2026-12-06

## Context

pip installs a package with compiled modules from a wheel, whose name
says the platform it was built for: `manylinux_2_28_x86_64` for Linux
with glibc 2.28 or later, `macosx_11_0_arm64` for macOS 11 or later. A
build backend (setuptools, meson-python, scikit-build-core, maturin)
writes the tag `sysconfig.get_platform()` gives, and pip takes the tags
that `packaging`, which it vendors, lists for the running system. Neither
knows Dukovo: `get_platform()` would give `radix-<release>-x86_64`,
changing with every release, and pip would accept only that one name.

A wheel for Linux does not load on Dukovo, whose C library is not
glibc's, and must never be chosen.

## Decision

- **The tag is `dukovo_<major>_<minor>_<arch>`**, `dukovo_1_0_x86_64`
  for wheels built for Dukovo 1: built to run on that release and every
  later release of the same major, as a bundle's `requires_os` says for
  bundles. The name is the system's, as `platform.system()` gives it,
  while `sys.platform` names the kernel, as macOS's `macosx` and
  `darwin`. It names the ABI that a compiled module needs (the C
  library's and the kernel interface's, which the system keeps through
  its releases, ADR 0071), not the release that built it.
- **CPython gives the tag** (patch 0009): configure takes the ABI from
  `--with-dukovo-abi=1.0` and keeps it as the sysconfig variable
  `DUKOVO_ABI`, and `get_platform()` on Radix gives `dukovo-1.0-x86_64`.
  A cross build for Dukovo sets `_PYTHON_HOST_PLATFORM` to a name that
  starts with `dukovo-`, which `get_platform()` gives as it is.
- **pip takes it** (`patches-pip/0001`, applied to the pip wheel each line
  carries in `ensurepip`, which `python3 -m venv` installs too):
  `packaging`'s `platform_tags()` lists, on Dukovo, `dukovo_M_m_ARCH`
  for the running release down to `dukovo_M_0_ARCH`, then the tag
  `get_platform()` gives if it is not among them. A wheel for an older
  release of the same major installs, one for a later release or another
  major does not, and none for Linux does. The patched wheel is packed
  again byte for byte the same on every build (entries sorted and
  stored, times from the source's date, `RECORD` hashed again), and the
  build runs the patch's checks before it packs.
- **pip writes a shared object read-only** on Radix, 0555 or 0444, so
  that the kernel keeps its pages once however many programs map it (ADR
  0563).

## Consequences

- Wheels built for Dukovo install with `pip install`, from an index or
  a folder; a wheel for Linux is never taken. PyPI has none yet, and
  Dukovo has no compiler to build one from a package's source, so the
  ports build them, and the catalog will serve them from an index of its
  own (deferred).
- A pip a person upgrades from PyPI lacks the patch and takes only the
  tag `get_platform()` gives, which every wheel for Dukovo 1 has unless
  it needs a later release. Adding Dukovo to `packaging` upstream ends the
  patch (deferred).
- What a wheel for Dukovo may link, and the check of it, come with the
  ports' wheels.
