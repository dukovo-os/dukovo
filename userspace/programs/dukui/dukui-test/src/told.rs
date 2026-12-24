// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test tells the window on its socket: one line each.

/// What one line asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// Draw the window in this color, as 0xRRGGBB.
    Color(u32),
    /// Copy a secret at the next key that the window hears. Only the
    /// `window` mode copies.
    Secret,
    /// Say the window's frame timeline. Only the `frames` mode keeps one.
    Timeline,
    /// Close the window and end.
    Quit,
}

impl Told {
    /// What `line` asks for.
    ///
    /// # Errors
    ///
    /// What is wrong with the line, in words for the test's author.
    pub fn parse(line: &str) -> Result<Told, String> {
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["secret"] => Ok(Told::Secret),
            ["timeline"] => Ok(Told::Timeline),
            ["quit"] => Ok(Told::Quit),
            ["color", rgb] => color(rgb).map(Told::Color),
            _ => Err(format!(
                "`{line}` is not a line the window takes: `color RRGGBB`, `secret`, `timeline` or \
                 `quit`"
            )),
        }
    }
}

/// The color the six hexadecimal digits `digits` write.
fn color(digits: &str) -> Result<u32, String> {
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("`{digits}` is not a color: six hexadecimal digits, RRGGBB"));
    }
    u32::from_str_radix(digits, 16).map_err(|why| format!("`{digits}` is not a color: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_six_hexadecimal_digits_in_either_case() {
        assert_eq!(Told::parse("color 2266aa"), Ok(Told::Color(0x2266aa)));
        assert_eq!(Told::parse("color 2266AA"), Ok(Told::Color(0x2266aa)));
        assert_eq!(Told::parse("color 000000"), Ok(Told::Color(0)));
    }

    #[test]
    fn a_color_of_another_length_or_with_other_characters_is_refused_by_name() {
        for line in ["color 226", "color 2266aa00", "color #2266aa", "color 22 66 aa", "color"] {
            assert!(Told::parse(line).is_err(), "{line}");
        }
        assert!(Told::parse("color 2266ag").unwrap_err().contains("`2266ag`"));
        assert!(Told::parse("color +22666").unwrap_err().contains("not a color"));
    }

    #[test]
    fn quit_takes_nothing_after_it() {
        assert_eq!(Told::parse("quit"), Ok(Told::Quit));
        assert_eq!(Told::parse("  quit  "), Ok(Told::Quit));
        assert!(Told::parse("quit now").is_err());
    }

    #[test]
    fn secret_takes_nothing_after_it() {
        assert_eq!(Told::parse("secret"), Ok(Told::Secret));
        assert!(Told::parse("secret word").is_err());
    }

    #[test]
    fn timeline_takes_nothing_after_it() {
        assert_eq!(Told::parse("timeline"), Ok(Told::Timeline));
        assert!(Told::parse("timeline 3").is_err());
    }

    #[test]
    fn a_line_that_is_neither_is_named() {
        assert!(Told::parse("dance").unwrap_err().contains("`dance`"));
        assert!(Told::parse("").is_err());
    }
}
