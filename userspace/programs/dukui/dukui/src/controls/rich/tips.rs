// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a link leads that leaves the app: its address, in a tip on the
//! link that the pointer rests on or the keyboard is at. Whoever wrote the
//! text chose the words of the link, so only its address says where it goes.

use std::fmt::Write as _;
use std::rc::Rc;

use dukui_render::geometry::Rect;

use super::input::{Does, Stop};
use super::widget::RichWidget;
use crate::element::{IntoElement, Node};
use crate::rich::Link;
use crate::{Text, Url, text};

/// How many lines of an address a tip has at the most. Whose it is stands at
/// its start.
const LINES: u32 = 4;

/// How much of the name of a computer a tip has at the most, in bytes, which
/// is about a line. Whose it is stands at the end of a name, so a longer one
/// loses its start.
const LONGEST_NAME: usize = 60;

/// `url` as the person is told of it, so that no part of it passes for
/// another one: without the name before the `@` of a page, which can look
/// like that of its computer, and with every sign that is no letter written
/// as numbers, as the network gets it, since one can look like the stroke
/// that ends the name, turn the direction of the rest or not show at all.
pub(crate) fn told(url: &Url) -> String {
    let is_mail = url.scheme().eq_ignore_ascii_case("mailto");
    let sign = if is_mail { ":" } else { "://" };
    let (scheme, rest) = url.as_str().split_once(sign).unwrap_or(("", url.as_str()));
    let end = rest.find(if is_mail { &['?'][..] } else { &['/', '?', '#'] });
    let (whose, rest) = rest.split_at(end.unwrap_or(rest.len()));
    let whose = if is_mail { whose } else { whose.rsplit_once('@').map_or(whose, |(_, it)| it) };
    let mut told = format!("{scheme}{sign}");
    let cut = whose.len().saturating_sub(LONGEST_NAME);
    if cut > 0 {
        told.push('\u{2026}');
    }
    for character in whose[whose.ceil_char_boundary(cut)..].chars().chain(rest.chars()) {
        if character.is_ascii_graphic() || character.is_alphanumeric() {
            told.push(character);
        } else {
            let mut bytes = [0; 4];
            for byte in character.encode_utf8(&mut bytes).bytes() {
                let _ = write!(told, "%{byte:02X}");
            }
        }
    }
    told
}

/// The link the person rests on, and what is said of it.
pub(super) struct Rest {
    stop: Stop,
    /// The same one for as long as the person rests there, by which the
    /// window knows the tip it shows.
    card: Rc<Node>,
    /// Where the link is in the widget.
    place: Rect,
    /// Whether the pointer has left the text since, perhaps for the card.
    left: bool,
}

impl RichWidget {
    /// The person rests on `stop`, or on none.
    pub(super) fn rest_on(&mut self, stop: Option<&Stop>) {
        let Some(stop) = stop else {
            self.rest = None;
            return;
        };
        if let Some(rest) = self.rest.as_mut().filter(|rest| rest.stop == *stop) {
            rest.left = false;
            return;
        }
        let Does::Follow(link) = &stop.does else {
            self.rest = None;
            return;
        };
        self.rest = self.address_of(link).and_then(|address| {
            let place = self.page.places(stop).into_iter().next()?;
            let place = Rect::new(place.origin + self.corner(), place.size);
            // Set apart: in a text that reads from the right it still begins
            // at the left.
            let address = format!("\u{2068}{address}\u{2069}");
            let card = text(Text::data(&address)).max_lines(LINES);
            let card = IntoElement::<()>::into_element(card).node;
            Some(Rest { stop: stop.clone(), card, place, left: false })
        });
    }

    /// The pointer left the text: what it rested on is only its tip's now.
    pub(super) fn rest_left(&mut self) {
        if let Some(rest) = &mut self.rest {
            rest.left = true;
        }
    }

    /// The tip of the link the person rests on, and where the link is; one
    /// that the pointer has left only while it may be `on_card`.
    pub(super) fn resting_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        let rest = self.rest.as_ref().filter(|rest| on_card || !rest.left)?;
        Some((Rc::clone(&rest.card), rest.place))
    }

    /// Where `link` leads, for one that opens outside the app.
    pub(super) fn address_of(&self, link: &Link) -> Option<String> {
        let stays = self.kind.on_link.as_ref().is_some_and(|make| make(link).is_some());
        link.opens().filter(|_| !stays).map(|url| told(&url))
    }
}

#[cfg(test)]
mod tests {
    use super::told;
    use crate::Url;

    fn of(address: &str) -> String {
        told(&Url::parse(address).unwrap())
    }

    #[test]
    fn an_address_is_told_as_it_is_opened() {
        for address in ["https://example.org:80/a%20b?c=d#e", "http://[::1]/", "mailto:a@b.org?x=y"]
        {
            assert_eq!(of(address), address);
        }
        assert_eq!(of("https://example.org/přehled"), "https://example.org/přehled");
    }

    #[test]
    fn a_name_before_the_computer_is_not_told_as_the_computer() {
        assert_eq!(of("https://bank.example@evil.example/a@b"), "https://evil.example/a@b");
        assert_eq!(of("https://bank.example:80@evil.example"), "https://evil.example");
    }

    #[test]
    fn a_long_name_of_a_computer_keeps_its_end() {
        let label = "bank.example.".repeat(8);
        let told = of(&format!("https://{label}evil.example/path"));
        assert!(told.starts_with("https://\u{2026}"), "{told}");
        assert!(told.ends_with("evil.example/path") && told.len() < 100, "{told}");
    }

    #[test]
    fn a_sign_that_looks_like_another_or_turns_the_text_is_told_as_numbers() {
        for sign in ['\u{202E}', '\u{2067}', '\u{200B}', '\u{2044}', '\u{A0}'] {
            let told = of(&format!("https://example.org/a{sign}b"));
            assert!(told.is_ascii() && told.starts_with("https://example.org/a%"), "{told}");
        }
    }
}
