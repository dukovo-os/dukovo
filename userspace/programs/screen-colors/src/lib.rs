// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors the window server (windowd(1)) shows the screens in, other
//! than the ones the windows drew: a color filter for a person who sees
//! colors otherwise (ADR 0887) and a tint that makes the light warmer
//! (ADR 1171).
//!
//! Both are one matrix in whole numbers, so that windowd, which applies
//! it to what it drew, and the host, which applies it to the screen it
//! expects in a boot test and to DukUI's golden images, get the same
//! bytes on every machine. The library knows nothing of the screens.
//!
//! - [`filter`] is the color filters and the matrix they are made of,
//!   which takes a tint into itself.
//! - [`tint`] is the matrix of a warmer white.

#![forbid(unsafe_code)]

pub mod filter;
pub mod tint;
