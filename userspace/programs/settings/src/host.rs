// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page asks of the machine that no settings file has: its screens
//! (`hardware screens`, hardware(8)), the panel's brightness
//! (brightness(1)), and the screen reader, which sessiond
//! turns on and off (session(1)) and whose voice and speed are the
//! computer's (reader.toml(5), written by reader(1) through elevate(8)).
//! Every call waits, so none is for the thread that draws.

use std::fs::File;
use std::io::Read;

use dukui::Text;
use serde_json::Value;

use crate::computer::{Computer, Outcome, as_administrator, ask};

/// The most bytes read of the reader's file, far more than it has.
const FILE_MOST: u64 = 256 * 1024;

/// The most screens taken: more than any machine has sockets for.
const SCREENS_MOST: usize = 16;

/// The most modes taken of a screen: a monitor's descriptions name a few
/// dozen.
const MODES_MOST: usize = 128;

/// The most characters of a screen's name or a voice.
const WORDS_MOST: usize = 80;

/// The rate the reader speaks at where its file does not say.
const RATE: u32 = 175;

/// A screen that shows a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// Its name as programs are told it and as the settings files have it,
    /// such as `virtio0/0`.
    pub key: String,
    /// What its monitor calls itself, if it says.
    pub monitor: Option<String>,
    /// Its monitor's maker and model, as the settings files name it, or
    /// nothing.
    pub known_as: String,
    /// The picture's width and height in millimeters, if the monitor says.
    pub millimeters: Option<(u32, u32)>,
    /// The modes it offers, in the monitor's order.
    pub modes: Vec<Mode>,
    /// The mode it shows, if it is in use.
    pub mode: Option<Mode>,
}

/// A mode of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its frames in a thousand seconds.
    pub refresh_mhz: u32,
    /// Whether the monitor prefers it.
    pub preferred: bool,
}

fn mode_of(mode: &Value) -> Option<Mode> {
    let number = |key: &str| mode[key].as_u64().and_then(|it| u32::try_from(it).ok());
    let size = |key| number(key).filter(|it| (1..=SIDE_MOST).contains(it));
    Some(Mode {
        width: size("width")?,
        height: size("height")?,
        refresh_mhz: number("refresh_mhz")?,
        preferred: mode["preferred"] == true,
    })
}

/// The most pixels a side of a mode has: more than any screen's.
const SIDE_MOST: u32 = 32_768;

fn cut(words: &str) -> String {
    words.chars().filter(|c| !c.is_control()).take(WORDS_MOST).collect()
}

/// The screens with a monitor; none where they cannot be asked for.
#[must_use]
pub fn screens(computer: &Computer) -> Vec<Screen> {
    let said = ask(&computer.hardware, &["screens", "--json"]);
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
            // hardware(8) counts a card's screens from 1, and the names
            // programs are told count them from 0.
            let index = screen["number"].as_u64()?.checked_sub(1)?;
            let monitor = screen["monitor"].as_str().map(cut);
            let maker = cut(screen["maker"].as_str().unwrap_or_default());
            let known_as = format!("{maker} {}", monitor.as_deref().unwrap_or_default());
            let side = |key: &str| screen[key].as_u64().and_then(|it| u32::try_from(it).ok());
            let millimeters = side("width_mm").zip(side("height_mm"));
            let modes = screen["modes"].as_array().into_iter().flatten();
            Some(Screen {
                key: cut(&format!("{name}/{index}")),
                known_as: known_as.trim().to_owned(),
                monitor,
                millimeters: millimeters.filter(|(width, height)| *width > 0 && *height > 0),
                modes: modes.filter_map(mode_of).take(MODES_MOST).collect(),
                mode: mode_of(&screen["mode"]),
            })
        })
    });
    screens.take(SCREENS_MOST).collect()
}

/// The panel's brightness in percent; none where it cannot be asked, as on
/// a machine with no backlight.
#[must_use]
pub fn brightness(computer: &Computer) -> Option<u32> {
    let said = ask(&computer.brightness, &["--json"]).ok()?;
    let document: Value = serde_json::from_str(&said).ok()?;
    let percent = document["percent"].as_u64()?;
    u32::try_from(percent.min(100)).ok()
}

/// Sets the panel's brightness to `percent`.
///
/// # Errors
///
/// Why it was not done.
pub fn set_brightness(computer: &Computer, percent: u32) -> Result<(), Text> {
    ask(&computer.brightness, &[&percent.to_string()]).map(drop)
}

/// Whether the screen reader reads to who is at the screen; none where
/// sessiond does not say.
#[must_use]
pub fn reader_on(computer: &Computer) -> Option<bool> {
    match ask(&computer.session, &["reader"]).ok()?.trim() {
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
pub fn turn_reader(computer: &Computer, on: bool) -> Result<(), Text> {
    ask(&computer.session, &["reader", if on { "on" } else { "off" }]).map(drop)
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
pub fn voice(computer: &Computer) -> Voice {
    let mut text = String::new();
    if let Ok(file) = File::open(&computer.reader_settings) {
        // What is not read is as if it were not set.
        let _ = file.take(FILE_MOST).read_to_string(&mut text);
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
#[must_use]
pub fn set_voice(computer: &Computer, from: &Voice, to: &Voice) -> Outcome {
    let changes = [
        (from.name != to.name).then(|| ["voice".to_owned(), to.name.clone()]),
        (from.rate != to.rate).then(|| ["rate".to_owned(), to.rate.to_string()]),
    ];
    let words: Vec<String> = changes.into_iter().flatten().flatten().collect();
    as_administrator(&computer.elevate, &[vec!["reader".to_owned()], words].concat())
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
        assert_eq!(of, [("virtio0/0", Some("Example 24")), ("virtio0/2", None)]);
        assert!(screens_of("no document").is_empty());
    }

    #[test]
    fn a_screen_says_its_monitor_its_size_and_the_modes_it_can_have() {
        let document = r#"{"cards": [{"name": "virtio0", "screens": [{"number": 1,
            "plugged": true, "maker": "EXM", "monitor": "Big\n27", "width_mm": 597,
            "height_mm": 336, "mode": {"width": 800, "height": 600, "refresh_mhz": 60000},
            "modes": [{"width": 1920, "height": 1080, "refresh_mhz": 60000, "preferred": true},
                {"width": 0, "height": 1, "refresh_mhz": 1}]}]}]}"#;
        let screen = screens_of(document).remove(0);
        assert_eq!(screen.known_as, "EXM Big27");
        assert_eq!(screen.millimeters, Some((597, 336)));
        assert_eq!(screen.modes.len(), 1);
        assert!(screen.modes[0].preferred);
        assert_eq!(screen.mode.map(|mode| (mode.width, mode.height)), Some((800, 600)));
    }

    #[test]
    fn the_voice_is_as_the_reader_s_file_says_or_as_built() {
        let folder = Folder::with("", "");
        let computer = Computer::below(folder.path());
        fs::create_dir_all(folder.path().join("machine")).unwrap();
        assert_eq!(voice(&computer), Voice { name: "en".into(), rate: 175 });
        fs::write(&computer.reader_settings, "# voice = \"x\"\nvoice = \"de\"\nrate = 250\n")
            .unwrap();
        assert_eq!(voice(&computer), Voice { name: "de".into(), rate: 250 });
    }
}
