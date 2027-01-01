// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What comes of a phone or a camera that was plugged in, as the person
//! chose in Settings. They are told that it is there and how many of its
//! photos are new, or what they have to do on it before it shows its files.
//! One notification stands for each phone; it says the next thing by itself
//! once the phone was unlocked, and goes when the phone does. Or Atlas opens
//! the phone, or brings its photos in, as soon as it shows its files.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::path::Path;
use std::pin::Pin;
use std::time::{Duration, Instant};

use file_kit::phones::words::{self, Counted};
use file_kit::phones::{Look, News, Phones};
use file_kit::photos::Before;
use file_work::phones::{Kind, Phone};
use futures_core::Stream;
use notifications::{Does, Request, Send};
use settings_file::files::Plugged;

use super::Opens;
use super::work::{button, send};
use crate::text::english;

/// What the notifications are said to be from, by what was plugged in.
pub const PHONE: &str = "Phone";
/// The same for a camera.
pub const CAMERA: &str = "Camera";
/// The same for something that plays music.
pub const PLAYER: &str = "Music player";

/// What the keys of the notifications begin with, before the name of the
/// phone.
const KEY: &str = "phone/";

/// How long a phone may take to show its files before the person is asked to
/// unlock it: one that is not locked shows them a moment after it is there.
const OPENS: Duration = Duration::from_secs(3);

/// How long counting may take before the phone is told of without a number.
const COUNTS: Duration = Duration::from_secs(3);

/// How far a phone's photos are counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Count {
    /// Nobody was asked to.
    Due,
    /// They are being.
    Runs,
    /// They were; none if the phone did not let them.
    Is(Option<Counted>),
}

/// What a notification says of a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// What to do on it before it shows its files.
    Closed,
    /// That it is there.
    Connected,
    /// How many of its photos are new as well.
    Counted,
}

/// A phone that is there.
#[derive(Clone, Debug)]
struct Seen {
    phone: Phone,
    /// Since when it has shown its files, or has not.
    since: Instant,
    count: Count,
    /// What the person was told, in the notification that stands, or was not
    /// because they want to hear nothing.
    told: Option<Said>,
    /// Whether it was plugged in while the desktop was there: one that was
    /// there before is told of, and not opened.
    is_new: bool,
    /// Whether Atlas was opened for it.
    was_opened: bool,
}

impl Seen {
    /// What Atlas is opened for now, where the person chose `chosen`.
    fn to_open(&self, chosen: Plugged) -> Option<Opens> {
        let is_told = matches!(self.told, Some(Said::Connected | Said::Counted));
        if !self.is_new || !self.phone.is_open || self.was_opened || is_told {
            return None;
        }
        let path = || self.phone.path.clone().into();
        match chosen {
            Plugged::Open => Some(Opens::Folder(path())),
            Plugged::Photos if self.phone.kind != Kind::Player => Some(Opens::BringIn(path())),
            _ => None,
        }
    }

    /// What there is to say of it, and from when on.
    fn to_say(&self) -> (Said, Instant) {
        match self.count {
            _ if !self.phone.is_open => (Said::Closed, self.since + OPENS),
            Count::Due | Count::Runs => (Said::Connected, self.since + COUNTS),
            Count::Is(_) => (Said::Counted, self.since),
        }
    }

    fn notice(&self) -> Send {
        let counted = if let Count::Is(counted) = self.count { counted } else { None };
        let words::Notice { title, body, actions } = words::notice(&self.phone, counted);
        let path = || self.phone.path.clone();
        let actions: Vec<_> = actions
            .iter()
            .filter_map(|action| {
                let (id, does) = match action {
                    words::Action::BringIn => ("bring-in", Does::BringInPhotos(path())),
                    words::Action::Open => ("open", Does::OpenFolder(path())),
                    words::Action::Disconnect => return None,
                };
                Some(button(id, &action.words(), does))
            })
            .collect();
        Send {
            title: english(&title),
            body: body.map_or_default(|body| english(&body)),
            app: Some(app(self.phone.kind).to_owned()),
            key: Some(key(&self.phone)),
            open: actions.first().map(|first| first.id.clone()),
            actions,
            ..Send::default()
        }
    }
}

/// What the desk is to do.
#[derive(Debug, Default, PartialEq)]
pub struct Asks {
    /// Of notifyd.
    pub requests: Vec<Request>,
    /// Of Atlas.
    pub opens: Vec<Opens>,
}

/// The phones that are there, and what the person was told of them.
#[derive(Debug, Default)]
pub struct Watch {
    /// By their paths.
    seen: BTreeMap<String, Seen>,
    /// Whether it was heard which are there.
    has_heard: bool,
}

impl Watch {
    /// Takes in which phones there are at `now`, and gives what is to be done
    /// for that, where the person chose `chosen`.
    pub fn hears(&mut self, News(phones): News, chosen: Plugged, now: Instant) -> Asks {
        let is_there = |path: &str| phones.iter().any(|phone| phone.path == path);
        let gone = self.seen.extract_if(.., |path, _| !is_there(path));
        let withdrawn = gone.filter(|(_, seen)| seen.told.is_some());
        let mut requests: Vec<_> =
            withdrawn.map(|(_, seen)| Request::Withdraw { key: key(&seen.phone) }).collect();
        let is_new = std::mem::replace(&mut self.has_heard, true);
        for phone in phones.iter() {
            match self.seen.get_mut(&phone.path) {
                Some(seen) if seen.phone == *phone => {}
                Some(seen) => {
                    *seen = Seen { phone: phone.clone(), since: now, count: Count::Due, ..*seen };
                }
                None => {
                    let phone = phone.clone();
                    let seen = Seen {
                        phone,
                        since: now,
                        count: Count::Due,
                        told: None,
                        is_new,
                        was_opened: false,
                    };
                    self.seen.insert(seen.phone.path.clone(), seen);
                }
            }
        }
        let asks = self.look(chosen, now);
        requests.extend(asks.requests);
        Asks { requests, opens: asks.opens }
    }

    /// The phones whose photos are to be [`count`]ed from now on, each once.
    pub fn to_count(&mut self) -> Vec<Phone> {
        let due =
            |seen: &&mut Seen| seen.phone.is_open && !seen.was_opened && seen.count == Count::Due;
        let due = self.seen.values_mut().filter(due).map(|seen| {
            seen.count = Count::Runs;
            seen.phone.clone()
        });
        due.collect()
    }

    /// Takes in that the photos on the phone at `path` were `counted`; none
    /// if it did not let them.
    pub fn counted(
        &mut self,
        path: &str,
        counted: Option<Counted>,
        chosen: Plugged,
        now: Instant,
    ) -> Asks {
        if let Some(seen) = self.seen.get_mut(path).filter(|seen| seen.phone.is_open) {
            seen.count = Count::Is(counted);
        }
        self.look(chosen, now)
    }

    /// Gives what is to be done at `now` for the phones for which it was not
    /// yet.
    pub fn look(&mut self, chosen: Plugged, now: Instant) -> Asks {
        let mut asks = Asks::default();
        for seen in self.seen.values_mut() {
            if let Some(opens) = seen.to_open(chosen) {
                asks.opens.push(opens);
                seen.was_opened = true;
                // What was asked of the person is done.
                if seen.told.take().is_some() {
                    asks.requests.push(Request::Withdraw { key: key(&seen.phone) });
                }
            }
            let (say, from) = seen.to_say();
            if seen.was_opened || from > now || seen.told == Some(say) {
                continue;
            }
            seen.told = Some(say);
            if chosen != Plugged::Nothing {
                asks.requests.push(send(seen.notice()));
            }
        }
        asks
    }

    /// When to look again.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let waits = self.seen.values().filter(|seen| !seen.was_opened);
        let untold = waits.map(|seen| (seen.told, seen.to_say()));
        untold.filter(|(told, (say, _))| *told != Some(*say)).map(|(_, (_, from))| from).min()
    }
}

fn app(kind: Kind) -> &'static str {
    match kind {
        Kind::Phone | Kind::Iphone => PHONE,
        Kind::Camera => CAMERA,
        Kind::Player => PLAYER,
    }
}

fn key(phone: &Phone) -> String {
    format!("{KEY}{}", phone.path)
}

/// Counts the photos on `phone`, new ones and those that came in before to
/// the person whose home folder is `home`. None if it did not let them be
/// counted.
pub async fn count(phones: Phones, phone: Phone, home: &Path) -> Option<Counted> {
    let before = Before::read(home);
    let mut looks = phones.photos(&phone.path);
    let mut counted = Counted::default();
    loop {
        match poll_fn(|context| Pin::new(&mut looks).poll_next(context)).await? {
            Look::Found(photos) => {
                let new = photos.iter().filter(|photo| !before.has(photo)).count();
                counted.new += new;
                counted.before += photos.len() - new;
            }
            Look::Done => return Some(counted),
            Look::AllBut(_) | Look::Failed(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(kind: Kind, is_open: bool) -> Phone {
        Phone {
            path: "/phones/Pixel 9".into(),
            name: "Pixel 9".into(),
            kind,
            known_by: "1".into(),
            is_open,
        }
    }

    fn news(phones: &[Phone]) -> News {
        News(phones.into())
    }

    #[test]
    fn a_phone_is_told_of_once_it_was_unlocked_and_counted() {
        let phone = |is_open| phone(Kind::Phone, is_open);
        let said = |asks: Asks| -> Vec<String> {
            let words = |ask| match ask {
                Request::Send(send) => {
                    send.check().unwrap();
                    let labels = send.actions.iter().map(|action| format!("[{}]", action.label));
                    format!("{}: {} {}", send.title, send.body, labels.collect::<String>())
                }
                Request::Withdraw { key } => format!("no {key}"),
                other => panic!("{other:?}"),
            };
            assert_eq!(asks.opens, []);
            asks.requests.into_iter().map(words).collect()
        };
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Watch::default();

        // A locked one, once it had the time to open by itself.
        assert_eq!(said(watch.hears(news(&[phone(false)]), Plugged::Notice, start)), [""; 0]);
        assert_eq!((watch.due(), watch.to_count()), (Some(start + OPENS), vec![]));
        let locked = "Unlock Pixel 9: Then choose File transfer on the phone. ";
        assert_eq!(said(watch.look(Plugged::Notice, after(3))), [locked]);
        assert_eq!((watch.due(), said(watch.look(Plugged::Notice, after(9)))), (None, vec![]));

        // Unlocked, its count takes the place of that.
        assert_eq!(said(watch.hears(news(&[phone(true)]), Plugged::Notice, after(10))), [""; 0]);
        assert_eq!(watch.to_count(), [phone(true)]);
        assert_eq!(watch.to_count(), []);
        let counted = Some(Counted { new: 38, before: 1204 });
        let path = "/phones/Pixel 9";
        let new = "Pixel 9 is connected: 38 new photos. [Bring in photos][Open]";
        assert_eq!(said(watch.counted(path, counted, Plugged::Notice, after(11))), [new]);
        assert_eq!(watch.due(), None);
        assert_eq!(said(watch.hears(news(&[phone(true)]), Plugged::Notice, after(12))), [""; 0]);
        assert_eq!(
            said(watch.hears(news(&[]), Plugged::Notice, after(13))),
            ["no phone//phones/Pixel 9"]
        );

        // One that takes long to count is told of before.
        watch.hears(news(&[phone(true)]), Plugged::Notice, after(20));
        assert_eq!(watch.to_count().len(), 1);
        assert_eq!(watch.due(), Some(after(20) + COUNTS));
        let connected = "Pixel 9 is connected:  [Bring in photos][Open]";
        assert_eq!(said(watch.look(Plugged::Notice, after(23))), [connected]);
        assert_eq!(said(watch.counted(path, counted, Plugged::Notice, after(30))), [new]);

        // One that goes before anything was said is not spoken of.
        watch.hears(news(&[]), Plugged::Notice, after(40));
        watch.hears(news(&[phone(false)]), Plugged::Notice, after(41));
        assert_eq!(said(watch.hears(news(&[]), Plugged::Notice, after(42))), [""; 0]);
        assert_eq!(said(watch.counted(path, counted, Plugged::Notice, after(43))), [""; 0]);
    }

    #[test]
    fn a_phone_is_opened_or_left_alone_as_the_person_chose() {
        let at = Instant::now();
        let later = at + OPENS;
        let open = |kind| phone(kind, true);
        let folder = || Opens::Folder("/phones/Pixel 9".into());
        let photos = || Opens::BringIn("/phones/Pixel 9".into());
        let there = || {
            let mut watch = Watch::default();
            assert_eq!(watch.hears(news(&[]), Plugged::Open, at), Asks::default());
            watch
        };
        for (chosen, kind, opens) in [
            (Plugged::Open, Kind::Phone, vec![folder()]),
            (Plugged::Photos, Kind::Camera, vec![photos()]),
            // It has none.
            (Plugged::Photos, Kind::Player, vec![]),
            (Plugged::Nothing, Kind::Phone, vec![]),
        ] {
            let mut watch = there();
            let asks = watch.hears(news(&[open(kind)]), chosen, at);
            assert_eq!(asks, Asks { requests: vec![], opens: opens.clone() }, "{chosen:?}");
            // It is told of only where neither was chosen.
            let asks = watch.look(chosen, at + COUNTS);
            let is_told = chosen == Plugged::Photos && opens.is_empty();
            assert_eq!((asks.requests.len(), asks.opens), (usize::from(is_told), vec![]));
        }

        // A locked one is told of, and opened once it is not.
        let mut watch = there();
        watch.hears(news(&[phone(Kind::Phone, false)]), Plugged::Open, at);
        assert_eq!(watch.look(Plugged::Open, later).requests.len(), 1);
        let asks = watch.hears(news(&[open(Kind::Phone)]), Plugged::Open, later);
        let requests = vec![Request::Withdraw { key: "phone//phones/Pixel 9".into() }];
        assert_eq!(asks, Asks { requests, opens: vec![folder()] });
        assert_eq!((watch.to_count(), watch.due()), (vec![], None));

        // One that was there before the desktop is told of alone.
        let mut watch = Watch::default();
        watch.hears(news(&[open(Kind::Phone)]), Plugged::Open, at);
        let asks = watch.look(Plugged::Open, later);
        assert_eq!((asks.requests.len(), asks.opens), (1, vec![]));
    }
}
