// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `speed-docd SOCKET`: docd(8) at `SOCKET`, for the home that `HOME` names,
//! without authd(8).

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::io;
use std::path::Path;

fn main() -> io::Result<()> {
    let socket =
        std::env::args().nth(1).ok_or_else(|| io::Error::other("usage: speed-docd SOCKET"))?;
    dukui_speed::file_service::serve(Path::new(&socket), &atlas::home())
}
