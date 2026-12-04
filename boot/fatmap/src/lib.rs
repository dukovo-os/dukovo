// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#![forbid(unsafe_code)]
//! Finds a file's sectors in a FAT file system (ADR 0960).

#![cfg_attr(not(test), no_std)]

extern crate alloc;
