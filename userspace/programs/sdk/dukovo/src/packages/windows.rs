// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs that draw `dukovo`'s windows, such as `dukovo-preview`.
//!
//! `dukovo` is one file to download, and most of who has it, a job of CI for
//! one, never opens a window. So such a program is fetched when it is first
//! wanted. The two speak a language that changes with each release, so it is
//! the one of the same version; those of other versions are taken away then.
//! One that lies beside `dukovo`, as in a build of the tree or a package of
//! a system, is taken as it is.

use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};

use super::outside::Outside;
use super::{download, index, store};
use crate::Env;
use crate::say::Tone;

/// Their folder in the data folder.
pub(super) const WINDOWS: &str = "windows";

/// The file of the program `name` that draws a window for this `dukovo`.
///
/// # Errors
///
/// If it is not here and cannot be fetched.
pub fn of_window(env: &Env, name: &str) -> Result<PathBuf> {
    of_window_on(env, &Outside::here(), name)
}

/// [`of_window`], on the computer `outside`.
pub(super) fn of_window_on(env: &Env, outside: &Outside, name: &str) -> Result<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = outside.program.with_file_name(&file);
    if beside.is_file() {
        return Ok(beside);
    }
    let windows = env.home.data().join(WINDOWS);
    let folder = windows.join(outside.version);
    let kept = folder.join(&file);
    if kept.is_file() {
        return Ok(kept);
    }
    let _lock = store::lock(env.home.data(), || {
        env.say.news(Tone::Notice, "waiting", "another dukovo is at work", &[]);
    })?;
    // The one that was waited for may have fetched it.
    if kept.is_file() {
        return Ok(kept);
    }
    let index = index::open(env, outside)?;
    let system = sdk_index::system();
    let offer = index.programs.iter().find(|offer| {
        let about = &offer.about;
        about.name == name && about.version == outside.version && about.system == system
    });
    let offer = offer.ok_or_else(|| {
        Error::new(format!("there is no {name} {} for {system}", outside.version))
            .hint("It draws the window. `dukovo sdk update` brings the newest dukovo.")
    })?;
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let partial = folder.join(format!(".{}.partial", offer.sha256));
    let wanted = download::Wanted {
        url: &offer.url,
        length: offer.length,
        sha256: &offer.sha256,
        what: name,
    };
    download::fetch_saying(env, &wanted, &partial)?;
    let placing = || format!("writing {}", kept.display());
    store::let_run(&partial).context(placing)?;
    std::fs::rename(&partial, &kept).context(placing)?;
    remove_others(&windows, outside.version);
    Ok(kept)
}

/// Removes the programs of other versions below `windows`. One that still
/// runs stays on Windows, and goes with the next that is fetched.
fn remove_others(windows: &Path, version: &str) {
    for other in store::folders(windows).iter().filter(|name| *name != version) {
        let _ = store::remove(&windows.join(other));
    }
}
