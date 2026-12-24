// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob` as the wrapper Cargo runs rustc through (`RUSTC_WRAPPER`), which
//! gives each crate an identity that does not depend on where the checkout
//! is ([`app_build::identity`], ADR 0535).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use app_build::identity::{self, Maps};

use crate::Ctx;

pub use app_build::identity::FORMAT;

/// The variable that tells the wrapper the directories to write as
/// names. It is set, and the first argument is a compiler, when `ob` runs
/// as the wrapper.
pub const MAPS: &str = "OB_REPRO_MAPS";

/// The wrapper Cargo would have run had `ob` not set its own, such as
/// sccache, which `ob`'s runs in turn.
const NEXT: &str = "OB_REPRO_NEXT_WRAPPER";

/// Has `cmd`, a Cargo command, run rustc through `ob`.
pub fn configure(ctx: &Ctx, cmd: &mut Command) {
    configure_with(ctx, cmd, &[]);
}

/// [`configure`], with folders of the build's own that are written as
/// names too, besides those of [`crate::repro::maps`]: the work folder of a
/// wheel's build, which the package's own folder is in.
pub fn configure_with(ctx: &Ctx, cmd: &mut Command, more: &[(PathBuf, &'static str)]) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(next) =
        std::env::var_os("RUSTC_WRAPPER").filter(|next| !next.is_empty() && Path::new(next) != exe)
    {
        cmd.env(NEXT, next);
    }
    let mut maps = crate::repro::maps(ctx);
    maps.extend_from_slice(more);
    let maps = maps.into_iter().map(|(from, to)| (from.display().to_string(), to.to_string()));
    cmd.env("RUSTC_WRAPPER", exe).env(MAPS, Maps::new(maps).encode());
}

/// Undoes [`configure`] for `cmd`, a Cargo command whose compiler is not
/// rustc, such as Kani's `kani-compiler`, which the wrapper does not
/// run: what it checks is no part of a release. The wrapper Cargo would
/// have run before, if any, runs again.
pub fn unconfigure(cmd: &mut Command) {
    cmd.env_remove(MAPS).env_remove(NEXT);
    let exe = std::env::current_exe().ok();
    match std::env::var_os("RUSTC_WRAPPER")
        .filter(|next| !next.is_empty() && exe.as_deref() != Some(Path::new(next)))
    {
        Some(next) => cmd.env("RUSTC_WRAPPER", next),
        None => cmd.env_remove("RUSTC_WRAPPER"),
    };
}

/// `ob` as Cargo's rustc wrapper: `argv` being the compiler and its
/// arguments, runs the compiler with a `-C metadata` of its own. None
/// when `ob` is not run as the wrapper.
pub fn internal(argv: &[String]) -> Option<ExitCode> {
    let maps = std::env::var(MAPS).ok()?;
    identity::run("ob", argv, &Maps::decode(&maps), None, std::env::var_os(NEXT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfigured_command_runs_the_wrapper_from_before_and_not_ob() {
        let mut cmd = Command::new("cargo");
        cmd.env("RUSTC_WRAPPER", "/checkout/target/debug/xtask")
            .env(MAPS, "/checkout\t/dukovo\n")
            .env(NEXT, "sccache");
        unconfigure(&mut cmd);
        let envs: Vec<_> = cmd.get_envs().collect();
        for name in [MAPS, NEXT] {
            assert!(envs.contains(&(std::ffi::OsStr::new(name), None)), "{name}");
        }
        let wrapper =
            envs.iter().find(|(name, _)| *name == "RUSTC_WRAPPER").map(|(_, value)| *value);
        let before = std::env::var_os("RUSTC_WRAPPER").filter(|next| !next.is_empty());
        assert_eq!(wrapper, Some(before.as_deref()));
    }
}
