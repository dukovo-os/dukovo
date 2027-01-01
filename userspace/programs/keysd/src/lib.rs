// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! keysd(8): the one program that speaks to security keys and smart cards,
//! and what asks it.

#![forbid(unsafe_code)]

pub mod client;
pub mod protocol;
