// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of `dukovo trace`.
//!
//! `trace-model` reads a trace and knows what is in it. `look` is which part
//! of it the person looks at, and `window` shows that.
#![forbid(unsafe_code)]

mod look;
pub mod window;
