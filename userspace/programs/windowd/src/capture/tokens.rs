// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens that have an app stream again what the person picked before.
//!
//! windowd keeps them in its memory: they are the person's whose session it
//! serves, and end with it. Each is one app's and counts once.

use std::fmt::Write as _;
use std::io;

use window_protocols::capture::TOKEN_CHARS;

use super::Source;

/// How many tokens an app has at the most: as many things as it shares by
/// turns. The oldest goes for one more.
pub const MOST_OF_APP: usize = 8;

/// How many tokens there are at the most, for as many apps as the person
/// shares with in a session. The oldest goes for one more.
pub const MOST_IN_ALL: usize = 256;

/// A token.
#[derive(Debug)]
struct Token {
    text: String,
    /// The bundle's ID of the app it is of.
    bundle: String,
    source: Source,
}

/// Every token, the oldest first.
#[derive(Debug, Default)]
pub struct Tokens(Vec<Token>);

impl Tokens {
    /// Another token that has the app `bundle` stream `source` again.
    ///
    /// # Errors
    ///
    /// What the kernel's random bytes fail with.
    pub fn make(&mut self, bundle: &str, source: Source) -> io::Result<String> {
        let mut bytes = [0; TOKEN_CHARS / 2];
        sysapi::random::fill(&mut bytes)?;
        let mut text = String::with_capacity(TOKEN_CHARS);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        let of_app = self.0.iter().filter(|token| token.bundle == bundle).count();
        let oldest = if of_app >= MOST_OF_APP {
            self.0.iter().position(|token| token.bundle == bundle)
        } else {
            (self.0.len() >= MOST_IN_ALL).then_some(0)
        };
        if let Some(oldest) = oldest {
            self.0.remove(oldest);
        }
        self.0.push(Token { text: text.clone(), bundle: bundle.to_owned(), source });
        Ok(text)
    }

    /// What the token `text` of the app `bundle` stands for, which it does no
    /// more. Another app's is as one that there is not.
    pub fn take(&mut self, bundle: &str, text: &str) -> Option<Source> {
        let is = |token: &Token| token.bundle == bundle && token.text == text;
        let at = self.0.iter().position(is)?;
        Some(self.0.remove(at).source)
    }

    /// The tokens of each app of which `is` is true are gone.
    pub fn forget(&mut self, is: impl Fn(&str) -> bool) {
        self.0.retain(|token| !is(&token.bundle));
    }
}

#[cfg(test)]
mod tests {
    use window_protocols::capture::is_token;

    use super::*;

    fn screen(name: usize) -> Source {
        Source::Screen(name.to_string())
    }

    #[test]
    fn a_token_is_one_app_s_and_counts_once() {
        let mut tokens = Tokens::default();
        let token = tokens.make("org.example.a", screen(1)).unwrap();
        assert!(is_token(token.as_bytes()));
        assert_eq!(tokens.take("org.example.b", &token), None);
        assert_eq!(tokens.take("org.example.a", &"0".repeat(TOKEN_CHARS)), None);
        assert_eq!(tokens.take("org.example.a", &token), Some(screen(1)));
        assert_eq!(tokens.take("org.example.a", &token), None);
    }

    #[test]
    fn an_app_that_is_given_many_loses_its_own_oldest() {
        let mut tokens = Tokens::default();
        let other = tokens.make("org.example.b", screen(0)).unwrap();
        let made: Vec<String> = (0..=MOST_OF_APP)
            .map(|name| tokens.make("org.example.a", screen(name)).unwrap())
            .collect();
        assert_eq!(tokens.take("org.example.a", &made[0]), None);
        assert_eq!(tokens.take("org.example.a", &made[1]), Some(screen(1)));
        assert_eq!(tokens.take("org.example.b", &other), Some(screen(0)));
    }

    #[test]
    fn there_are_no_more_than_the_bound_of_all_apps() {
        let mut tokens = Tokens::default();
        for app in 0..MOST_IN_ALL + 3 {
            tokens.make(&format!("org.example.a{app}"), screen(app)).unwrap();
        }
        assert_eq!(tokens.0.len(), MOST_IN_ALL);
        assert_eq!(tokens.0[0].bundle, "org.example.a3");
        tokens.forget(|bundle| bundle != "org.example.a7");
        assert_eq!(tokens.0.len(), 1);
    }
}
