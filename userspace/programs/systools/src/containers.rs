// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1): one command for every container store of the machine
//! (ADR 1156), which runs the Podman bundle's `podman` and turns its
//! answers into JSON, CTR error IDs and a `changed` field on every change.
//!
//! The command line is [`cli`]'s; each command is carried out by
//! [`read`], [`logs`], [`follow`], [`images`], [`resources`] or
//! [`change`], on the store [`podman`] opens. What a container may be
//! given is [`rules`]' and [`spec`]'s, and what a checkpoint file may hold
//! [`archive`]'s and [`dumps`]'. What the web console follows and opens is
//! written by [`console`]. When an answer is wrong, run the
//! matching `podman` command; the boot test `containers-cli` covers the
//! whole command on a real machine.

pub(crate) mod archive;
pub(crate) mod change;
pub(crate) mod checkpoint;
pub(crate) mod cli;
pub(crate) mod console;
pub(crate) mod dumps;
pub(crate) mod errors;
pub(crate) mod follow;
pub(crate) mod images;
pub(crate) mod logs;
pub(crate) mod output;
pub(crate) mod podman;
pub(crate) mod read;
pub(crate) mod record;
pub(crate) mod resources;
pub(crate) mod rules;
pub(crate) mod secrets;
pub(crate) mod spec;
pub(crate) mod stop;

use cli::{Command, Invocation};
use podman::{Podman, Store};
use rules::Caller;

use crate::args::Args;
use crate::util::Fail;

/// `containers COMMAND ...`.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let invocation = cli::parse(args)?;
    carry_out(&invocation)
}

fn carry_out(invocation: &Invocation) -> Result<i32, Fail> {
    let json = invocation.json;
    let caller = Caller::current();
    let store = match &invocation.service {
        Some(name) => Store::service(name)?,
        None => Store::Own,
    };
    let podman = Podman::ready(store)?;
    let podman = &podman;
    match &invocation.command {
        Command::List => read::list(podman, json)?,
        Command::Stats => read::stats(podman, json)?,
        Command::Inspect(container) => read::inspect(podman, container, json)?,
        Command::Env(container) => read::env(podman, container, json)?,
        Command::Processes(container) => read::processes(podman, container, json)?,
        Command::Follow(asked) => follow::follow(podman, asked)?,
        Command::Logs { container, lines } => logs::logs(podman, container, *lines, json)?,
        Command::Images => images::images(podman, json)?,
        Command::ImageFlaws { id, kept } => images::flaws(podman, id, *kept, json)?,
        Command::ImageRemove { id, force } => images::remove(podman, id, *force, json)?,
        Command::ImagePrune { all } => images::prune(podman, *all, json)?,
        Command::Pull(reference) => images::pull(podman, reference, json)?,
        Command::Search(term) => images::search(podman, term, json)?,
        Command::Checkpoints => checkpoint::list(&caller, json)?,
        Command::Trust => images::trust(podman, json)?,
        Command::Usage => images::usage(podman, json)?,
        Command::Networks => resources::networks(podman, json)?,
        Command::NetworkRemove(name) => resources::remove_network(podman, name, json)?,
        Command::Volumes => resources::volumes(podman, json)?,
        Command::VolumeCreate(name) => resources::create_volume(podman, name, json)?,
        Command::VolumeRemove(name) => resources::remove_volume(podman, name, json)?,
        Command::VolumePrune => resources::prune_volumes(podman, json)?,
        Command::Secrets => resources::secrets(podman, json)?,
        Command::SecretRemove(name) => resources::remove_secret(podman, name, json)?,
        Command::State { verb, container } => change::state(podman, *verb, container, json)?,
        Command::Remove { container, force, volumes } => {
            change::remove(podman, container, *force, *volumes, json)?;
        }
        Command::Health(container) => change::health(podman, container, json)?,
        Command::Rename { container, new } => change::rename(podman, container, new, json)?,
        Command::Project { verb, project } => change::project(podman, *verb, project, json)?,
        Command::Network { connect, network, container } => {
            change::network(podman, *connect, network, container, json)?;
        }
        Command::Checkpoint { container, options } => {
            change::checkpoint(podman, &caller, container, *options, json)?;
        }
        Command::Restore { container, tcp_established } => {
            change::restore(podman, container, *tcp_established, json)?;
        }
        Command::RestoreFile { file, name, tcp_established } => {
            let name = name.as_deref();
            change::restore_file(podman, &caller, file, name, *tcp_established, json)?;
        }
        Command::Shell(container) => return change::shell(podman, container),
        Command::Run(text) => {
            let checked = spec::check(spec::parse(text)?, &caller)?;
            change::run(podman, &caller, &checked, json)?;
        }
        Command::NetworkCreate(text) => {
            let spec = resources::network_spec(text, &caller)?;
            resources::create_network(podman, &spec, json)?;
        }
    }
    Ok(0)
}
