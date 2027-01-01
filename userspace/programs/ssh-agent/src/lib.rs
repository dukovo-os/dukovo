// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person's SSH agent, ssh-agent-keyring(1) (ADR 0987): the protocol of
//! draft-ietf-sshm-ssh-agent ([`protocol`]) and what the agent does with
//! each request ([`agent`]). The program in `main.rs` adds the socket, the
//! connections and authd(8), which holds the keyring.
//!
//! When it misbehaves, `ssh-add -l` says what it offers, authd's log says
//! when it started and why its keyring gave it nothing, and the
//! `ssh-agent` boot test covers it.

#![forbid(unsafe_code)]

pub mod agent;
pub mod protocol;
