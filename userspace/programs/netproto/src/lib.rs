// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The messages of the network services, read and written: DHCP's, for
//! netd(8) (ADR 0191) and unlock-root(8), DNS's, for resolved(8) and
//! resolvectl(1) (ADR 0193), NTP's with Network Time Security's, for
//! timed(8) (ADR 0194), and WS-Discovery's, for discoverd(8). The servers of the network-services boot test build
//! their answers with the same code, so it is a library of its own.
//! Nothing here touches the network: each function takes and gives bytes.

#![forbid(unsafe_code)]

pub mod cidr;
pub mod dhcp;
pub mod dns;
pub mod ntp;
pub mod present;
pub mod wsd;
