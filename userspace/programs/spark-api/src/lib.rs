// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Spark (spark(8)) and the programs that ask it about services
//! share (ADR 0470): the rules of the service graph ([`graph`]), when a
//! service listening on a port is ready ([`ready`]), the JSON of Spark's
//! `show` answer ([`show`]), which service(8), sysupdate's health check,
//! bundled(8) and the web console read; settings tried with an undo
//! ([`trial`], ADR 0472); and the record of the root Spark started
//! ([`root`], ADR 0473); the services a try of changes bisect leaves
//! out ([`bisect`], ADR 0475); the encrypted swap that it and swapon(8) make
//! ([`swap`], ADR 0978); and the request that runs a program once as
//! a process of a service's own ([`run`], ADR 0569); and what is said about
//! the machine's sleep ([`power`], ADR 1182). Three modules turn
//! the document into words: [`explain`] says why a service is in its
//! state, for `service NAME explain` and the console alike, [`dry_run`]
//! says what putting a service file to use would do, for `service check`
//! and the console, and [`words`] holds the phrases they and service(8)
//! share.
//!
//! Nothing here reads a file, a clock or the control socket: the callers
//! pass in what they found, so every rule is tested on the host with
//! `./ob test unit`. A service that starts in the wrong order is found
//! there first; Spark's own side is the `service-graph` boot test.

#![forbid(unsafe_code)]
#![no_std]

extern crate alloc;

pub mod bisect;
pub mod dry_run;
pub mod explain;
pub mod graph;
pub mod power;
pub mod ready;
pub mod root;
pub mod run;
pub mod show;
pub mod swap;
pub mod trial;
pub mod words;
