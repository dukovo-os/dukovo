// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an app that also works in a terminal chooses its face (How an app
//! works).

// ANCHOR: start
const USAGE: &str = "usage: tally [--text | --help]";

/// Answers `--help`, plays in the terminal where that is asked for or no
/// window can open, and otherwise opens the app's window.
fn start(
    words: &[String],
    text: impl FnOnce(),
    window: impl FnOnce() -> dukui::Result,
) -> dukui::Result {
    let asked = |word: &str| words.iter().any(|given| given == word);
    if asked("--help") {
        println!("{USAGE}");
    } else if asked("--text") || !dukui::can_show_windows() {
        text();
    } else {
        window()?;
    }
    Ok(())
}
// ANCHOR_END: start

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_opens_nothing_and_text_plays_in_the_terminal() {
        let faces = |word: &str| {
            let mut played = false;
            let window = || panic!("no window is asked for");
            start(&[word.to_string()], || played = true, window).unwrap();
            played
        };
        assert!(!faces("--help"));
        assert!(faces("--text"));
    }
}
