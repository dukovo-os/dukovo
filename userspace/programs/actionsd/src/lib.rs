// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! actionsd(8).
#![forbid(unsafe_code)]
mod places;
#[cfg(test)]
mod samples;

pub mod broker;
pub mod call;
pub mod carried;
pub mod catalog;
pub mod desktop;
pub mod grants;
pub mod links;
pub mod log;
pub mod manage;
pub mod marks;
pub mod naming;
pub mod now;
pub mod outside;
pub mod report;
pub mod serve;
pub mod state;
pub mod store;
pub mod told;
pub mod typed;
pub mod who;
