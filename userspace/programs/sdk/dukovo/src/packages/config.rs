// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's choices: `config.toml` in the folder of their own files,
//! which holds the SDK `new` takes and the channel they follow.
//!
//! ```toml
//! sdk = "1.1"
//! channel = "beta"
//! ```

use std::path::PathBuf;

use app_build::{Context, Error, Result};
use sdk_index::{Channel, Number};
use toml_edit::{DocumentMut, value};

use crate::Env;

/// The file of the choices.
pub(crate) const FILE: &str = "config.toml";

/// What the person chose.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Choices {
    /// The SDK `new` takes, when it is not this `dukovo`'s own.
    pub sdk: Option<Number>,
    /// The releases they follow.
    pub channel: Channel,
}

fn path(env: &Env) -> PathBuf {
    env.home.config().join(FILE)
}

fn document(env: &Env) -> Result<DocumentMut> {
    let path = path(env);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(why) => return Err(Error::new(format!("reading {}: {why}", path.display()))),
    };
    text.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))
}

/// The choices in the file, or none.
///
/// # Errors
///
/// If the file cannot be read, or says what is no choice.
pub(crate) fn read(env: &Env) -> Result<Choices> {
    let document = document(env)?;
    let text = |key: &str| document.get(key).map(|item| item.as_str().unwrap_or_default());
    let wrong = |what: &str| Error::new(format!("{}: {what}", path(env).display()));
    let sdk = match text("sdk") {
        Some(text) => Some(text.parse().map_err(|_| wrong("`sdk` is no SDK's number"))?),
        None => None,
    };
    let channel = match text("channel") {
        None | Some("stable") => Channel::Stable,
        Some("beta") => Channel::Beta,
        Some(_) => return Err(wrong("`channel` is \"stable\" or \"beta\"")),
    };
    Ok(Choices { sdk, channel })
}

/// Writes `choices` into the file, which keeps what else it holds.
///
/// # Errors
///
/// If it cannot be read or written.
pub(crate) fn write(env: &Env, choices: &Choices) -> Result<()> {
    let mut document = document(env)?;
    match choices.sdk {
        Some(sdk) => document["sdk"] = value(sdk.to_string()),
        None => drop(document.remove("sdk")),
    }
    match choices.channel {
        Channel::Beta => document["channel"] = value("beta"),
        Channel::Stable => drop(document.remove("channel")),
    }
    let path = path(env);
    let folder = env.home.config();
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    std::fs::write(&path, document.to_string()).context(|| format!("writing {}", path.display()))
}
