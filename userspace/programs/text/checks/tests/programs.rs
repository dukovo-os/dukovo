// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The schemas of the files that `manifest` reads, held to it. Other readers
//! have such a test beside them; `manifest` is a part of Spark too, whose
//! workspace has no room for a crate that needs `std`.

#![forbid(unsafe_code)]

#[path = "programs/service.rs"]
mod service;
#[path = "programs/shares.rs"]
mod shares;
