// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who sent the links that are on their way from one app to another.
//!
//! The app that opens a link is started with it as any program could start it,
//! so nothing on its command line or in its environment says who sent it. It
//! finds a number there, and docd says what it stands for: which app, as the
//! kernel names it, for which client, by that app's word, and whether the
//! window server found a press of the person's in it, by the desktop's.
//!
//! A number that nobody knows, was asked for before, or went to another app
//! says nothing, and an app takes such a link for nobody's. So what is
//! forgotten here, or a desktop that says no more, makes a link count for
//! less and never for more.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use file_work::apps::{Sender, With};

/// How long an app has to ask who sent a link: longer than one takes to start
/// from a slow disk.
const ASKED_WITHIN: Duration = Duration::from_secs(120);

/// How many links are known at the most. An app sends one a second, and the
/// oldest goes first.
const LINKS_MAX: usize = 256;

#[derive(Debug)]
struct Link {
    sender: Sender,
    /// The app that it went to, once that is known.
    to: Option<With>,
    until: Duration,
}

/// The links that were sent lately.
#[derive(Debug, Default)]
pub struct Links(BTreeMap<String, Link>);

impl Links {
    /// The number of a link that `sender` sends at `now`.
    ///
    /// # Errors
    ///
    /// When the system has no random numbers.
    pub fn sends(&mut self, sender: Sender, now: Duration) -> io::Result<String> {
        self.0.retain(|_, link| link.until > now);
        if self.0.len() >= LINKS_MAX {
            let oldest = self.0.iter().min_by_key(|(_, link)| link.until);
            if let Some(oldest) = oldest.map(|(number, _)| number.clone()) {
                self.0.remove(&oldest);
            }
        }
        let random: [u8; 16] = sysapi::random::bytes()?;
        let number = format!("{:032x}", u128::from_be_bytes(random));
        let until = now + ASKED_WITHIN;
        self.0.insert(number.clone(), Link { sender, to: None, until });
        Ok(number)
    }

    /// The link goes to the app `to`.
    pub fn goes_to(&mut self, number: &str, to: &With) {
        if let Some(link) = self.0.get_mut(number) {
            link.to = Some(to.clone());
        }
    }

    /// A press of the person's led to the link. One that came for a client
    /// stays the client's.
    pub fn pressed(&mut self, number: &str) {
        if let Some(link) = self.0.get_mut(number) {
            link.sender.pressed = link.sender.client.is_none();
        }
    }

    /// Who sent the link, once, to the app `app` that it went to, or to a
    /// program outside a sandbox if it went to one of the system's.
    #[must_use]
    pub fn sender(&mut self, number: &str, app: Option<&str>, now: Duration) -> Option<Sender> {
        let link = self.0.get(number).filter(|link| link.until > now)?;
        let to = link.to.as_ref()?;
        // A program of the system's is no launcher of a bundle's.
        let is_its =
            app.map_or(to.launcher.is_none(), |app| to.launcher.is_some() && app == to.app);
        is_its.then(|| self.0.remove(number)).flatten().map(|link| link.sender)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn mail() -> With {
        With::of("org.mail/main")
    }

    fn from(app: &str) -> Sender {
        Sender { app: Some(app.to_owned()), ..Sender::default() }
    }

    #[test]
    fn who_sent_a_link_is_told_once_to_the_app_that_it_went_to() {
        let mut links = Links::default();
        let number = links.sends(from("org.draw"), at(0)).unwrap();
        assert!(file_work::links::is_sent(&number));
        assert_eq!(links.sender(&number, Some("org.mail"), at(1)), None, "it goes nowhere yet");
        links.goes_to(&number, &mail());
        assert_eq!(links.sender(&number, Some("org.draw"), at(1)), None);
        assert_eq!(links.sender(&number, None, at(1)), None, "it is a bundle's");
        assert_eq!(links.sender(&number, Some("org.mail"), at(1)), Some(from("org.draw")));
        assert_eq!(links.sender(&number, Some("org.mail"), at(1)), None, "it was told");
        let number = links.sends(from("org.draw"), at(0)).unwrap();
        links.goes_to(&number, &With::of("settings"));
        assert_eq!(links.sender(&number, Some("org.mail"), at(1)), None);
        assert_eq!(links.sender(&number, None, at(120)), None, "it is too late");
        assert_eq!(links.sender(&number, None, at(119)), Some(from("org.draw")));
    }

    #[test]
    fn a_link_is_the_persons_only_once_a_press_is_said_and_never_a_clients() {
        let mut links = Links::default();
        for (client, pressed) in [(None, true), (Some("Notetaker".to_owned()), false)] {
            let sender = Sender { client, ..from("org.draw") };
            let number = links.sends(sender.clone(), at(0)).unwrap();
            links.goes_to(&number, &mail());
            links.pressed(&number);
            let told = links.sender(&number, Some("org.mail"), at(1));
            assert_eq!(told, Some(Sender { pressed, ..sender }));
        }
        // One that is not known is not made by a word.
        links.pressed("0123456789abcdef0123456789abcdef");
        assert!(links.0.is_empty());
    }

    #[test]
    fn a_flood_of_links_makes_none_count_for_more() {
        let mut links = Links::default();
        let first = links.sends(from("org.draw"), at(0)).unwrap();
        links.goes_to(&first, &mail());
        for second in 1..=LINKS_MAX as u64 {
            let number = links.sends(from("org.draw"), at(0) + at(second) / 1000).unwrap();
            links.goes_to(&number, &mail());
        }
        assert_eq!(links.0.len(), LINKS_MAX);
        assert_eq!(links.sender(&first, Some("org.mail"), at(1)), None);
    }
}
