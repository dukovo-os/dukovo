// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo sdk update`: replacing this program with a newer build from the
//! index, when it came as a file that was downloaded. One that Cargo, a
//! package manager or Dukovo's catalog installed is theirs to replace, and
//! the command says what to type.
//!
//! The new file is fetched beside the old one and renamed over it. Windows
//! lets a running program be renamed but not written over, so there the old
//! one is moved aside first and taken away at the next update.

use std::path::{Component, Path, PathBuf};

use app_build::{Context, Error, Result};
use sdk_index::{Channel, Program};

use super::index::{self, Index, Offer, older};
use super::outside::Outside;
use super::{config, download, store};
use crate::Env;
use crate::say::{Tone, size_in_words};

/// The newest program the index offers for this system that is newer than
/// this one: a pre-release only to a person who follows the betas, or has
/// one already.
pub(crate) fn newer<'a>(
    index: &'a Index,
    outside: &Outside,
    channel: Channel,
) -> Option<&'a Offer<Program>> {
    let pre = |version: &str| version.contains('-');
    let takes = channel == Channel::Beta || pre(outside.version);
    index
        .programs
        .iter()
        .filter(|offer| offer.about.system == sdk_index::system())
        .filter(|offer| takes || !pre(&offer.about.version))
        .filter(|offer| older(outside.version, &offer.about.version))
        .max_by_key(|offer| semver::Version::parse(&offer.about.version).ok())
}

/// What installed this program, as the line that replaces it, or none for
/// a file that was downloaded.
pub(crate) fn installed_by(system: &str, outside: &Outside) -> Option<&'static str> {
    let program = &outside.program;
    let names: Vec<&str> = program
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let has = |name: &str| names.contains(&name);
    let cargo_bin = outside.cargo_home.as_ref().map(|cargo| cargo.join("bin"));
    if system == "radix" {
        Some("bundle update org.dukovo.sdk")
    } else if program.parent().is_some_and(|folder| Some(folder) == cargo_bin.as_deref()) {
        Some("cargo install dukovo")
    } else if has("Cellar") || has("homebrew") {
        Some("brew upgrade dukovo")
    } else if has("WinGet") {
        Some("winget upgrade Dukovo.SDK")
    } else if names.windows(2).any(|two| two[0] == "target" && two[1] != "bin")
        && (has("debug") || has("release"))
    {
        Some("cargo build -p dukovo")
    } else if system != "windows"
        && (program.starts_with("/usr") && !program.starts_with("/usr/local"))
    {
        Some("your system's package manager, which installed it")
    } else {
        None
    }
}

/// Replaces this program with the newest one.
///
/// # Errors
///
/// If it was not downloaded, or the newer one cannot be fetched or put in
/// its place.
pub(crate) fn update(env: &Env, outside: &Outside) -> Result<()> {
    let choices = config::read(env)?;
    let index = index::open(env, outside)?;
    let Some(offer) = newer(&index, outside, choices.channel) else {
        env.say.done("done", &format!("dukovo {} is the newest", outside.version));
        return Ok(());
    };
    let version = &offer.about.version;
    if let Some(line) = installed_by(std::env::consts::OS, outside) {
        return Err(Error::new(format!(
            "dukovo {version} is there, and this one was not downloaded as a file, so it is not \
             replaced here"
        ))
        .hint(format!("Type: {line}")));
    }
    if outside.program.as_os_str().is_empty() {
        return Err(Error::new("this system does not say where this program's file is"));
    }
    let _lock = store::lock(env.home.data(), || {
        env.say.news(Tone::Notice, "waiting", "another dukovo is at work", &[]);
    })?;
    let beside = outside.program.with_file_name(format!(".dukovo-{}.partial", offer.sha256));
    let wanted = download::Wanted {
        url: &offer.url,
        length: offer.length,
        sha256: &offer.sha256,
        what: "the new dukovo",
    };
    let fetched = download::fetch(&wanted, &beside, &mut |have| {
        env.say.progress(&format!(
            "fetching dukovo {version}  {} of {}",
            size_in_words(have),
            size_in_words(offer.length)
        ));
    });
    env.say.progress("");
    fetched.map_err(|why| {
        if outside.program.parent().is_some_and(writable) {
            why
        } else {
            why.hint("This program's folder cannot be written. Install the new one by hand.")
        }
    })?;
    replace(&outside.program, &beside)?;
    env.say.news(
        Tone::Good,
        "done",
        &format!("dukovo {version} replaces {}", outside.version),
        &[("version", version.as_str().into())],
    );
    Ok(())
}

fn writable(folder: &Path) -> bool {
    std::fs::metadata(folder).is_ok_and(|meta| !meta.permissions().readonly())
}

/// Puts the file `new` in the place of `program`.
fn replace(program: &Path, new: &Path) -> Result<()> {
    let placing = || format!("replacing {}", program.display());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755)).context(placing)?;
    }
    if !cfg!(windows) {
        return std::fs::rename(new, program).context(placing);
    }
    let aside: PathBuf = program.with_extension("old");
    // Left by the update before this one, which could not remove the
    // program it was running. It may not be there.
    let _ = std::fs::remove_file(&aside);
    std::fs::rename(program, &aside).context(placing)?;
    std::fs::rename(new, program)
        .inspect_err(|_| {
            // The old one goes back, so that there is a program.
            let _ = std::fs::rename(&aside, program);
        })
        .context(placing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_something_installed_is_left_to_it() {
        let outside = |program: &str| Outside {
            program: program.into(),
            cargo_home: Some("/home/alex/.cargo".into()),
            ..Outside::here()
        };
        for (system, program, line) in [
            ("linux", "/home/alex/.cargo/bin/dukovo", Some("cargo install")),
            ("macos", "/opt/homebrew/Cellar/dukovo/1.0/bin/dukovo", Some("brew")),
            ("windows", "/u/AppData/Local/Microsoft/WinGet/x/dukovo.exe", Some("winget")),
            ("radix", "/system/bundles/org.dukovo.sdk/bin/dukovo", Some("bundle update")),
            ("linux", "/usr/bin/dukovo", Some("package manager")),
            ("linux", "/src/target/debug/dukovo", Some("cargo build")),
            ("linux", "/home/alex/Downloads/dukovo", None),
            ("linux", "/usr/local/bin/dukovo", None),
            ("linux", "/home/alex/target/bin/dukovo", None),
        ] {
            let found = installed_by(system, &outside(program));
            match line {
                Some(line) => assert!(found.is_some_and(|f| f.contains(line)), "{program}"),
                None => assert_eq!(found, None, "{program}"),
            }
        }
    }
}
