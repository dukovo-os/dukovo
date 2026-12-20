// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test seeing`: the program's part of the boot test of what
//! the desktop does for a person who sees the screen otherwise: the
//! color filters, the screen tint, the pointer locator and the magnifier
//! (windowd(1), COLOR FILTERS and MAGNIFIER; windowd.json(5), TINT and
//! `pointer.locate`; ADRs 0886, 0887, 1171 and 1172).
//!
//! The program shows one window and has the desktop take one color
//! filter after another, as a person chooses one: it writes the filter
//! into the system's windowd.json and sends the desktop SIGUSR1. At
//! each step it says what the screen shows with no filter, and the host
//! compares the screen with that as the step's filter changes it, pixel
//! for pixel, worked out by the library windowd filters with.
//!
//! | Step | The program has just | The host, once the screen is as said |
//! |---|---|---|
//! | `shown` | shown its window | |
//! | a filter's word, for each of the six | chosen that filter | |
//! | `half` | chosen grayscale at half its strength | turns the filter off and on again with Super+Ctrl+C |
//! | `warm` | chosen no filter and a tint of warmth 60 | |
//! | `warm-half` | chosen grayscale at half its strength and the tint | |
//! | `cool` | chosen no filter and the tint off, with its warmth left at 60 | |
//! | `locate-off` | chosen that Ctrl tapped alone shows nothing | taps Ctrl and Ctrl+C, and sees the screen unchanged |
//! | `locate-on` | chosen that Ctrl tapped alone shows rings about the pointer | taps Ctrl, sees the rings no further from the pointer's tip than they reach, and the screen as before a second later; Ctrl+C shows nothing |
//! | `plain` | chosen no filter, and a magnifier that enlarges a program's pixels as squares | enlarges the screen with Super+Plus, takes the pointer to a corner, turns the magnifier off with Super+Esc, and makes everything larger with Ctrl+Alt+Plus |
//! | `larger` | been told the screen's zoom of one and a quarter | makes everything smaller again with Ctrl+Alt+Minus |
//! | `back` | been told the zoom of one | |
//!
//! The host presses the space bar to end each step. Each file the
//! program writes has the keys repeat at another rate, which the window
//! server tells the program once it has read the file: the step is said
//! after that. At `larger` the host compares nothing: the program
//! draws for a zoom of one throughout, and what it says the screen
//! shows is so again at `back`. Last the program reads what the keys
//! left in the person's own file, which the desktop keeps for the next
//! start.

use std::path::Path;

use screen_colors::filter::Kind;
use window_test::{Client, Outcome};

use crate::ensure;
use crate::windows::{Desk, FIRST, settle_and_hear};

/// How long a key is held before it repeats in every file the program
/// writes, and how often it repeats in the first: each file after has
/// it repeat once more a second.
const DELAY: i32 = 400;
const RATE_FIRST: i32 = 11;

/// A zoom of one, as a window is told it, in 120ths, and the zoom
/// Ctrl+Alt+Plus takes a screen to from there (windowd(1), LARGER).
const ZOOM: u32 = 120;
const ZOOM_LARGER: u32 = 150;

/// The person's own settings file, below their home folder
/// (windowd.json(5)).
const OWN_SETTINGS: &str = ".config/windowd.json";

/// What the host's keys leave in the person's file, without its white
/// space: the filter on, as the second press of Super+Ctrl+C left it,
/// and the magnifier off at the 200 percent Super+Plus took it to.
const KEPT: [&str; 2] =
    ["\"colors\":{\"on\":true}", "\"magnifier\":{\"on\":false,\"percent\":200}"];

/// The settings file that has `chosen` and the keys repeat `rate` times
/// a second.
fn settings_of(chosen: &str, rate: i32) -> String {
    let keyboard =
        format!("\"keyboard\": {{\"repeat_delay_ms\": {DELAY}, \"repeat_rate\": {rate}}}");
    if chosen.is_empty() {
        format!("{{{keyboard}}}\n")
    } else {
        format!("{{{keyboard}, {chosen}}}\n")
    }
}

/// What the program has the desktop take, each with its step: the six
/// filters, grayscale at half strength, the tint alone, with grayscale
/// and off, the pointer locator off and on, and no filter with a
/// magnifier that does not smooth.
fn choices() -> Vec<(&'static str, String)> {
    let filter = |kind: Kind| format!("\"colors\": {{\"filter\": \"{}\"}}", kind.word());
    let mut choices: Vec<_> =
        Kind::ALL.into_iter().skip(1).map(|kind| (kind.word(), filter(kind))).collect();
    choices.push(("half", "\"colors\": {\"filter\": \"grayscale\", \"strength\": 50}".to_owned()));
    for (step, chosen) in [
        ("warm", "\"tint\": {\"on\": true, \"warmth\": 60}"),
        (
            "warm-half",
            "\"colors\": {\"filter\": \"grayscale\", \"strength\": 50}, \"tint\": {\"on\": \
             true, \"warmth\": 60}",
        ),
        ("cool", "\"tint\": {\"on\": false, \"warmth\": 60}"),
        ("locate-off", "\"pointer\": {\"locate\": false}"),
        ("locate-on", "\"pointer\": {\"locate\": true}"),
    ] {
        choices.push((step, chosen.to_owned()));
    }
    choices.push(("plain", "\"magnifier\": {\"smooth\": false}".to_owned()));
    choices
}

/// Fails unless the person's file `file` has what the host's keys chose.
fn kept(file: &Path) -> Outcome {
    let text = std::fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let dense: String = text.chars().filter(|letter| !letter.is_whitespace()).collect();
    for wanted in KEPT {
        ensure(dense.contains(wanted), || {
            format!("{} has not {wanted} after the keys: {dense}", file.display())
        })?;
    }
    Ok(())
}

/// Goes through the steps.
pub fn run() -> Outcome {
    let screens = Client::of_environment()?.screens();
    let [screen] = &screens[..] else {
        return Err(format!("the steps are for one screen, and the desktop has {screens:?}"));
    };
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).ok_or("HOME is not set")?;
    let own = Path::new(&home).join(OWN_SETTINGS);
    // What an earlier run's keys chose is not this one's.
    let _ = std::fs::remove_file(&own);
    let mut desk = Desk::on(vec![screen.clone()]);
    desk.open(0, FIRST)?;
    desk.step("shown")?;
    for (rate, (step, chosen)) in (RATE_FIRST..).zip(choices()) {
        let settings = settings_of(&chosen, rate);
        settle_and_hear(&mut desk.front().client, &settings, (DELAY, rate))?;
        desk.step(step)?;
    }
    for (step, zoom) in [("larger", ZOOM_LARGER), ("back", ZOOM)] {
        let what = format!("a zoom of {zoom} 120ths");
        desk.listen_until(&what, |desk| desk.front().client.zoom().1 == Some(zoom))?;
        desk.step(step)?;
    }
    kept(&own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_has_a_file_of_its_own_and_the_filters_are_the_six() {
        let choices = choices();
        let steps: Vec<&str> = choices.iter().map(|(step, _)| *step).collect();
        assert_eq!(
            steps,
            [
                "inverted",
                "grayscale",
                "inverted-grayscale",
                "red-green",
                "red-green-weak-red",
                "blue-yellow",
                "half",
                "warm",
                "warm-half",
                "cool",
                "locate-off",
                "locate-on",
                "plain"
            ]
        );
        assert_eq!(
            settings_of(&choices[0].1, 11),
            "{\"keyboard\": {\"repeat_delay_ms\": 400, \"repeat_rate\": 11}, \"colors\": \
             {\"filter\": \"inverted\"}}\n"
        );
        assert_eq!(
            settings_of("", 12),
            "{\"keyboard\": {\"repeat_delay_ms\": 400, \"repeat_rate\": 12}}\n"
        );
    }

    #[test]
    fn what_the_keys_chose_is_looked_for_whatever_the_file_s_white_space() {
        let folder =
            std::env::temp_dir().join(format!("window-test-seeing-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("windowd.json");
        let text = "{\n  \"colors\": {\n    \"on\": true\n  },\n  \"magnifier\": {\n    \"on\": \
                    false,\n    \"percent\": 200\n  }\n}\n";
        std::fs::write(&file, text).unwrap();
        assert_eq!(kept(&file), Ok(()));
        std::fs::write(&file, text.replace("200", "300")).unwrap();
        assert!(kept(&file).unwrap_err().contains("\"percent\":200"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(kept(&file).is_err());
    }
}
