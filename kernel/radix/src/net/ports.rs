// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's ports (ADR 0183): which TCP and UDP ports its sockets
//! hold. The tables and the rules for taking a port are `radix_net::ports`,
//! which the host tests run; the machine's own tables are [`MACHINE`], and a
//! network space's are its own (ADR 0638).

pub use radix_net::ports::{Protocol, Reuse, Tables, Versions};

/// The machine's tables, in which the sockets of programs that are in no
/// network space take their ports.
pub static MACHINE: Tables = Tables::empty();

/// A port a socket holds in the machine's tables, until it is dropped.
pub type Held = radix_net::ports::Held<&'static Tables>;
