// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines the program gives its results in, one for each screen,
//! which `hardware check screens` reads (screen-check(8)):
//!
//! ```text
//! screen DP-1 1920x1080 whole
//! screen HDMI-A-1 3840x2160 flawed dots,cut
//! screen DP-2 2560x1440 skipped
//! screen DP-3 1920x1200 left
//! ```

use crate::walk::Answer;

/// The line for the screen `name` of `size` pixels, whose check ended
/// in `answer`.
pub fn line(name: &str, (width, height): (u32, u32), answer: &Answer) -> String {
    let ended = match answer {
        Answer::Whole => "whole".to_owned(),
        Answer::Flawed(flaws) => {
            let words: Vec<&str> = flaws.iter().map(|flaw| flaw.word()).collect();
            format!("flawed {}", words.join(","))
        }
        Answer::Skipped => "skipped".to_owned(),
        Answer::Left => "left".to_owned(),
    };
    format!("screen {name} {width}x{height} {ended}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walk::Flaw;

    #[test]
    fn a_screen_s_line_says_how_its_check_ended() {
        let size = (1920, 1080);
        assert_eq!(line("DP-1", size, &Answer::Whole), "screen DP-1 1920x1080 whole");
        assert_eq!(line("DP-1", size, &Answer::Skipped), "screen DP-1 1920x1080 skipped");
        assert_eq!(line("DP-1", size, &Answer::Left), "screen DP-1 1920x1080 left");
        let flawed = Answer::Flawed(vec![Flaw::Dots, Flaw::Lines, Flaw::Uneven, Flaw::Cut]);
        assert_eq!(
            line("HDMI-A-1", (3840, 2160), &flawed),
            "screen HDMI-A-1 3840x2160 flawed dots,lines,uneven,cut"
        );
    }
}
