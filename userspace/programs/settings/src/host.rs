// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page asks of the machine that no settings file has: its screens
//! (`hardware screens`, hardware(8)), and the screen reader, which sessiond
//! turns on and off (session(1)) and whose voice and speed are the
//! computer's (reader.toml(5), written by reader(1) through elevate(8)).
//! Every call waits, so none is for the thread that draws.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// The most bytes read of a command's answer or of a file, far more than
/// either has.
const ANSWER_MOST: u64 = 256 * 1024;

/// The most screens taken: more than any machine has sockets for.
const SCREENS_MOST: usize = 16;

/// The most characters of a screen's name, a voice or why something was not
/// done.
const WORDS_MOST: usize = 80;

/// The rate the reader speaks at where its file does not say.
const RATE: u32 = 175;

/// Where the commands and files are.
#[derive(Clone, Debug)]
pub struct Paths {
    /// hardware(8).
    pub hardware: PathBuf,
    /// session(1).
    pub session: PathBuf,
    /// reader(1).
    pub reader: PathBuf,
    /// elevate(8).
    pub elevate: PathBuf,
    /// reader.toml(5).
    pub reader_settings: PathBuf,
    /// The system's pictures for the wallpaper.
    pub wallpapers: PathBuf,
}

impl Paths {
    /// The system's.
    #[must_use]
    pub fn of_the_system() -> Paths {
        Paths {
            hardware: "/system/commands/hardware".into(),
            session: "/system/commands/session".into(),
            reader: "/system/commands/reader".into(),
            elevate: "/system/commands/elevate".into(),
            reader_settings: "/system/state/reader/reader.toml".into(),
            wallpapers: "/system/resources/wallpapers".into(),
        }
    }

    /// Paths that all lie below `folder`, for a test.
    #[must_use]
    pub fn below(folder: &Path) -> Paths {
        Paths {
            hardware: folder.join("commands/hardware"),
            session: folder.join("commands/session"),
            reader: folder.join("commands/reader"),
            elevate: folder.join("commands/elevate"),
            reader_settings: folder.join("system/reader.toml"),
            wallpapers: folder.join("system/wallpapers"),
        }
    }
}

/// A screen that shows a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Its key in the settings files, such as `virtio0/1`.
    pub key: String,
    /// What its monitor calls itself, if it says.
    pub monitor: Option<String>,
}

fn cut(words: &str) -> String {
    words.chars().filter(|c| !c.is_control()).take(WORDS_MOST).collect()
}

/// Runs `command` and gives what it said.
///
/// # Errors
///
/// Why it did not run, or what it said of why it failed.
fn run(program: &Path, args: &[&str]) -> Result<String, String> {
    let failed = |why: std::io::Error| format!("{}: {why}", program.display());
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let done = command.output().map_err(failed)?;
    if !done.status.success() {
        let why = String::from_utf8_lossy(&done.stderr);
        return Err(cut(why.lines().last().unwrap_or_default()));
    }
    let said = &done.stdout[..done.stdout.len().min(ANSWER_MOST as usize)];
    Ok(String::from_utf8_lossy(said).into_owned())
}

/// The screens with a monitor; none where they cannot be asked for.
#[must_use]
pub fn screens(paths: &Paths) -> Vec<Screen> {
    let said = run(&paths.hardware, &["screens", "--json"]);
    said.ok().map_or_else(Vec::new, |said| screens_of(&said))
}

/// The screens in the document of `hardware screens --json`.
fn screens_of(document: &str) -> Vec<Screen> {
    let document: Value = serde_json::from_str(document).unwrap_or_default();
    let cards = document["cards"].as_array().into_iter().flatten();
    let screens = cards.flat_map(|card| {
        let name = card["name"].as_str().unwrap_or_default();
        let its = card["screens"].as_array().into_iter().flatten();
        its.filter(|screen| screen["plugged"] == true).filter_map(move |screen| {
            let number = screen["number"].as_u64()?;
            let monitor = screen["monitor"].as_str().map(cut);
            Some(Screen { key: cut(&format!("{name}/{number}")), monitor })
        })
    });
    screens.take(SCREENS_MOST).collect()
}

/// Whether the screen reader reads to who is at the screen; none where
/// sessiond does not say.
#[must_use]
pub fn reader_on(paths: &Paths) -> Option<bool> {
    match run(&paths.session, &["reader"]).ok()?.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Turns the screen reader on or off for who is at the screen.
///
/// # Errors
///
/// Why it was not done.
pub fn turn_reader(paths: &Paths, on: bool) -> Result<(), String> {
    run(&paths.session, &["reader", if on { "on" } else { "off" }]).map(drop)
}

/// The reader's voice and rate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    /// eSpeak NG's name of it, such as `en`.
    pub name: String,
    /// Words a minute.
    pub rate: u32,
}

/// What reader.toml(5) says of the voice, and what is so without it.
#[must_use]
pub fn voice(paths: &Paths) -> Voice {
    let mut text = String::new();
    if let Ok(file) = File::open(&paths.reader_settings) {
        // What is not read is as if it were not set.
        let _ = file.take(ANSWER_MOST).read_to_string(&mut text);
    }
    let value = |key: &str| {
        let lines = text.lines().filter_map(|line| line.split_once('='));
        let mut its = lines.filter(|(name, _)| name.trim() == key);
        its.next_back().map(|(_, value)| cut(value.trim().trim_matches('"')))
    };
    Voice {
        name: value("voice").filter(|name| !name.is_empty()).unwrap_or_else(|| "en".into()),
        rate: value("rate").and_then(|rate| rate.parse().ok()).unwrap_or(RATE),
    }
}

/// Sets the computer's voice and rate, which elevate asks an
/// administrator's password for.
///
/// # Errors
///
/// Why it was not done.
pub fn set_voice(paths: &Paths, from: &Voice, to: &Voice) -> Result<(), String> {
    let reader = paths.reader.to_string_lossy();
    let rate = to.rate.to_string();
    let changes = [
        (from.name != to.name).then_some(["voice", &to.name]),
        (from.rate != to.rate).then_some(["rate", &rate]),
    ];
    for [what, value] in changes.into_iter().flatten() {
        run(&paths.elevate, &[&reader, what, value])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn the_screens_with_a_monitor_have_the_keys_of_the_window_server() {
        let document = r#"{"cards": [{"name": "virtio0", "screens": [
            {"number": 1, "plugged": true, "monitor": "Example 24"},
            {"number": 2, "plugged": false, "monitor": null},
            {"number": 3, "plugged": true, "monitor": null}]}]}"#;
        let screens = screens_of(document);
        let of: Vec<_> = screens.iter().map(|s| (&s.key[..], s.monitor.as_deref())).collect();
        assert_eq!(of, [("virtio0/1", Some("Example 24")), ("virtio0/3", None)]);
        assert!(screens_of("no document").is_empty());
    }

    #[test]
    fn the_voice_is_as_the_reader_s_file_says_or_as_built() {
        let folder = Folder::with("", "");
        let paths = Paths::below(folder.path());
        assert_eq!(voice(&paths), Voice { name: "en".into(), rate: 175 });
        fs::write(&paths.reader_settings, "# voice = \"x\"\nvoice = \"de\"\nrate = 250\n").unwrap();
        assert_eq!(voice(&paths), Voice { name: "de".into(), rate: 250 });
    }
}
