// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What may stand in a link that goes from one app to another: the check of
//! docd(8), which carries it, and of the app that is given it. A link that
//! does not arrive is one of these refuses, or one whose sender is not in
//! front ([`crate::apps::Start::asked`]).

/// The most bytes of a link: longer than the addresses that pages and
/// mail hold, and short enough to be an argument of a program.
pub const LINK_MAX: usize = 8192;

/// The environment variable in which an app that is started with a link finds
/// the number by which docd says who sent it
/// ([`Ask::SentBy`](crate::apps::Ask::SentBy)). It says nothing itself: what
/// any program could write there is worth no more than a link of nobody's.
pub const SENT_BY: &str = "DUKUI_SENT_BY";

/// The environment variable in which a program that starts another gives it
/// the token its window comes forward by (`xdg-activation-v1`).
pub const ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

/// The most characters of an activation token.
pub const TOKEN_MAX: usize = 256;

/// Whether `text` looks like an activation token. The window server alone
/// says what one is worth.
#[must_use]
pub fn is_token(text: &str) -> bool {
    (1..=TOKEN_MAX).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Whether `text` looks like a number of [`SENT_BY`].
#[must_use]
pub fn is_sent(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The most bytes of a scheme, as manifest.json(5) has it.
const SCHEME_MAX: usize = 32;

/// The schemes that hold what a page runs or shows as its own: no app is
/// given one.
const HOLDS_CODE: &[&str] = &["about", "blob", "data", "javascript", "vbscript"];

/// The schemes of the system's own, which no app sends another.
const SYSTEM: &[&str] = &["dukovo", "file", "manual", "settings", "skill", "tool", "ui"];

/// The scheme of `link` in lowercase, if it is one that an app can be given:
/// an address of at most [`LINK_MAX`] bytes with nothing in it that a person
/// would not see, and no scheme that holds code.
#[must_use]
pub fn arriving(link: &str) -> Option<String> {
    if link.len() > LINK_MAX || link.chars().any(is_unseen) {
        return None;
    }
    let (scheme, rest) = link.split_once(':')?;
    let fits = scheme.len() <= SCHEME_MAX
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'));
    let scheme = scheme.to_ascii_lowercase();
    (fits && !rest.is_empty() && !HOLDS_CODE.contains(&scheme.as_str())).then_some(scheme)
}

/// The scheme of `link`, as [`arriving`] says it, if an app may send it:
/// none of the system's own.
#[must_use]
pub fn sendable(link: &str) -> Option<String> {
    arriving(link).filter(|scheme| !SYSTEM.contains(&scheme.as_str()))
}

/// Whether `c` breaks a line, turns the text's direction or has no picture.
fn is_unseen(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_that_is_long_broken_hidden_or_holds_code_is_given_to_no_app() {
        let long = format!("mailto:{}", "a".repeat(1 << 20));
        for link in [
            long.as_str(),
            "mailto:a\nb",
            "mailto:a\r",
            "https://example.org/\u{202e}fdp",
            "https://example.org/\u{200f}",
            "https://example.org/a b",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "vbscript:x",
            "mailto:",
            "no-scheme",
            "1x:a",
            ":a",
        ] {
            assert_eq!(arriving(link), None, "{:?}", &link[..link.len().min(40)]);
            assert_eq!(sendable(link), None);
        }
    }

    #[test]
    fn no_app_sends_an_address_of_the_systems_own() {
        for link in ["settings://network", "manual://ls(1)", "file:///etc/passwd", "DUKOVO:x"] {
            assert_eq!(sendable(link), None, "{link}");
        }
        assert_eq!(sendable("MailTo:ana@example.org").as_deref(), Some("mailto"));
        assert_eq!(sendable("https://example.org/é").as_deref(), Some("https"));
    }
}
