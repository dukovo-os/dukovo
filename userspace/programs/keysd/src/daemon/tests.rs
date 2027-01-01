// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The whole daemon but its process and its listener: programs speak to it
//! over socket pairs, and it speaks to keys and cards in software.

mod cards;
mod keys;
mod programs;
mod world;
