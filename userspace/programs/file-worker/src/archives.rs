// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Its reader follows.

#![allow(missing_docs, reason = "its reader follows")]

use file_inside::Look;
use file_work::inside::Nothing;

use crate::given::Given;

pub fn is_one(given: &mut Given) -> bool {
    let _ = given;
    false
}

pub fn preview(_given: Given) -> Result<Look, Nothing> {
    Err(Nothing::Unknown)
}
