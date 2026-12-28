// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundled(8) is asked of an app: what it adds, what its settings are,
//! and to write one. All of it waits, so none is for the thread that draws.

use std::io::{self, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use dukui::prelude::{Date, DateTime, Image};
use launchers::adds::{self, Adds};
use manifest::bundle::settings::value::SettingValue;
use serde_json::Value;
use sysapi::deadline::Deadline;

use crate::computer;
use crate::start::Starter;
use crate::store::Store;

/// How long bundled has to answer. A write waits for the app to end one of
/// its own, for two seconds at the most.
const SAYS_IN: Duration = Duration::from_secs(10);

/// The pixels across that a picture is drawn at: the head's on a screen of
/// three pixels to the point.
const PIXELS: u16 = 120;

/// Who is asked, and what starts an app.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    socket: PathBuf,
    bundle: PathBuf,
    starter: Starter,
}

/// The most characters of a maker's name.
const MAKER_MOST: usize = 200;

/// What bundle(1) says of how an app came to the computer, as far as it does.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Facts {
    /// Who made it.
    pub maker: Option<String>,
    /// The day it was installed.
    pub since: Option<Date>,
}

/// What the document of `bundle info --json` says of that.
fn facts_of(said: &Value) -> Facts {
    let maker = said["publisher"].as_str().unwrap_or_default();
    let maker: String =
        maker.chars().filter(|letter| !letter.is_control()).take(MAKER_MOST).collect();
    let since = said["installed"].as_str().and_then(|time| time.parse::<DateTime>().ok());
    Facts { maker: Some(maker).filter(|maker| !maker.is_empty()), since: since.map(DateTime::date) }
}

/// The connection to bundled at `socket`, on which `request` was said.
fn said(socket: &Path, request: &str) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    Deadline::new(&stream, SAYS_IN)?.write_all(request.as_bytes())?;
    Ok(stream)
}

/// What each app adds to the system, as bundled at `socket` lists them.
///
/// # Errors
///
/// When it does not answer, or says why it does not.
pub(crate) fn all(socket: &Path) -> io::Result<Vec<Adds>> {
    let stream = said(socket, &adds::request(None))?;
    adds::read(&mut BufReader::new(Deadline::new(&stream, SAYS_IN)?))
}

impl Asked {
    pub(super) fn of(store: &Store) -> Asked {
        let computer = store.computer();
        Asked {
            socket: store.bundled().to_owned(),
            bundle: computer.bundle.clone(),
            starter: computer.starter.clone(),
        }
    }

    /// The app `id`, with what its settings are.
    pub(super) fn app(&self, id: &str) -> Result<Adds, String> {
        let ask = || -> io::Result<Vec<Adds>> {
            let stream = said(&self.socket, &adds::request(Some(id)))?;
            adds::read(&mut BufReader::new(Deadline::new(&stream, SAYS_IN)?))
        };
        let mut apps = ask().map_err(|why| why.to_string())?;
        apps.pop().ok_or_else(|| "bundled said nothing of it".to_owned())
    }

    /// Has the setting `key` of `model` of the app `id` be `value`.
    pub(super) fn set(
        &self,
        id: &str,
        (model, key): &(String, String),
        value: &SettingValue,
    ) -> Result<(), String> {
        let ask = || -> io::Result<()> {
            let stream = said(&self.socket, &adds::set_request(id, model, key, value))?;
            adds::read_set(&mut BufReader::new(Deadline::new(&stream, SAYS_IN)?))
        };
        ask().map_err(|why| why.to_string())
    }

    /// The pictures of `apps`, each the app's ID with the launcher that has
    /// it and its file. One that cannot be read or drawn is none.
    pub(super) fn pictures(
        &self,
        apps: Vec<(String, String, String)>,
    ) -> Vec<(String, Option<Image>)> {
        let picture = |launcher: &str, file: &str| {
            let bytes = app_icon::fetch(&self.socket, launcher, file).ok()?;
            Image::decode_within(&bytes, PIXELS, PIXELS).ok()
        };
        apps.into_iter().map(|(id, launcher, file)| (id, picture(&launcher, &file))).collect()
    }

    /// How the app `id` came to the computer. What is not known is left out:
    /// the page is of use without it.
    pub(super) fn facts(&self, id: &str) -> Facts {
        let said = computer::ask(&self.bundle, &["info", id, "--json"]).ok();
        let said = said.and_then(|said| serde_json::from_str(&said).ok());
        said.as_ref().map_or_else(Facts::default, facts_of)
    }

    /// Opens the app `id`.
    pub(super) fn start(&self, id: &str) -> Result<(), String> {
        let mut command = Command::new(&self.bundle);
        command.args(["run", id]);
        self.starter.begin(command)
    }
}
