<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

Section: Build, test and documentation tools
| [maturin](https://github.com/PyO3/maturin) 1.16.0 by the PyO3 project, and [target-lexicon](https://github.com/bytecodealliance/target-lexicon) 0.13.5 by the Bytecode Alliance and its authors (patched for Radix in `ports/maturin` and `ports/rust-crates`) | maturin builds Python packages in Rust into wheels for Dukovo, and reads the target's triple with target-lexicon ([ADR 0914](docs/adr/0914-a-rust-program-may-build-a-shared-library-for-radix-and-maturin-builds-python-packages-in-rust.md)) | MIT OR Apache-2.0 (maturin); Apache-2.0 WITH LLVM-exception (target-lexicon) |
