// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Its reader follows.

#![allow(missing_docs, reason = "its reader follows")]

use file_inside::{Look, Pixels, Text};
use file_work::inside::Nothing;

use crate::given::Given;

pub fn is_one(given: &mut Given) -> bool {
    let _ = given;
    false
}

pub fn picture(_given: Given, _side: u32) -> Result<Pixels, Nothing> {
    Err(Nothing::Unknown)
}

pub fn preview(_given: Given, _side: u32) -> Result<Look, Nothing> {
    Err(Nothing::Unknown)
}

pub fn words(_given: Given, _most: usize) -> Result<Text, Nothing> {
    Err(Nothing::Unknown)
}
