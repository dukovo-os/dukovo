// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures of files that views show in place of their kinds'
//! icons (design 8.2).
//!
//! A view says what it shows, and what comes next in the direction the
//! person scrolls ([`Pictures::want`]). What it no longer wants before it
//! came is taken back, so that docd makes the pictures of what the person
//! looks at. A picture stays until its file changes, and then until there is
//! the new one, so nothing jumps. Those that no view wants go when they take
//! too much memory, the ones that were wanted longest ago first.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use dukui::image::Image;
use dukui::prelude::*;
use dukui::{Picture, Subscription};
use file_work::inside::{Fact, Nothing};
use file_work::phones::Photo;
use file_work::plan::Moment;
use futures_core::Stream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::kinds::Class;
use crate::list::{Item, There, What};
use crate::work::{Asking, Docd, Inside};

/// A small picture of what is in a file, as a print, no larger than it is.
#[must_use]
pub fn print<C: Commands>(picture: &Image) -> Picture<C> {
    dukui::image::decorative(ImageSource::held(picture.clone())).framed()
}

/// The `icon` of `item`, so many `points` large, or what there is in its
/// place: a print of its own `picture`. A folder's looks out over its front.
#[must_use]
pub fn icon_of<C: Commands>(
    item: &Item,
    icon: Element<C>,
    picture: Option<&Image>,
    points: f64,
) -> Element<C> {
    match picture {
        Some(strip) if item.is_folder() => peeking(icon, strip, points),
        Some(picture) => framed(picture, points),
        None => icon,
    }
}

/// The print of `picture` in the middle of the room of an icon of so many
/// `points`.
#[must_use]
pub fn framed<C: Commands>(picture: &Image, points: f64) -> Element<C> {
    let room = Length::Fixed(points);
    stack![print(picture).center()].width(room).height(room)
}

/// The `icon` of a folder, so many `points` large, with the `strip` of the
/// pictures in it, which look out over its front.
fn peeking<C: Commands>(icon: Element<C>, strip: &Image, points: f64) -> Element<C> {
    // The front of the folder begins this far down, and is this wide between
    // its corners.
    let (front, width) = (points * 0.39, points * 2.0 / 3.0);
    let height = width / 2.0;
    let strip = dukui::image::decorative(ImageSource::held(strip.clone()));
    let strip = strip.width(Length::Fixed(width)).height(Length::Fixed(height));
    icon.overlay(col![strip].padding(Inset::default().top(front - height)), Anchor::Top)
}

/// The smallest icon of a folder that the pictures in it can be made out on.
const PEEK: f64 = 48.0;

/// How many bytes the pictures take that no view wants.
const SPARE: usize = if cfg!(test) { 20_000 } else { 64 << 20 };
/// The sides that are asked for, in pixels. A few are enough, and what one
/// view has serves the next.
const SIDES: [u32; 3] = [128, 256, 512];

/// A file whose picture a view wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    path: String,
    /// What it was when the view read it: another one has another picture.
    stamp: Stamp,
    side: u32,
    /// Whether the view shows a line about what is in it too.
    with_facts: bool,
}

/// When a file was changed, and how large it was then.
type Stamp = (Moment, u64);

impl Wanted {
    /// The picture of `item` in `folder` for an icon of so many `points`,
    /// and what the file says of itself if `with_facts`. That of a folder is
    /// the strip that [`icon_of`] shows on it. None for one that has no
    /// picture, or of which too little is known yet.
    #[must_use]
    pub fn of(item: &Item, folder: &str, points: f64, with_facts: bool) -> Option<Wanted> {
        let is_folder = item.what == What::Folder;
        let says = with_facts && item.kind.class() == Class::Text;
        if !(may_have_one(item) || says || is_folder && points >= PEEK) {
            return None;
        }
        let with_facts = with_facts && !is_folder;
        let facts = item.facts.as_ref()?;
        let stamp = (facts.modified, facts.size);
        Some(Wanted { path: item.path(folder), stamp, side: side(points), with_facts })
    }

    /// The picture of `photo`, which is on a phone, for a place whose longer
    /// side has so many `points`.
    #[must_use]
    pub fn of_photo(photo: &Photo, points: f64) -> Wanted {
        let taken = Moment(photo.taken.unwrap_or_default(), 0);
        let (path, stamp) = (photo.path.clone(), (taken, photo.size));
        Wanted { path, stamp, side: side(points), with_facts: false }
    }
}

/// The side to ask for, for a picture of so many `points`.
fn side(points: f64) -> u32 {
    // Two pixels for a point: sharp on every screen.
    let least = (points * 2.0).ceil() as u32;
    SIDES.into_iter().find(|side| *side >= least).unwrap_or(SIDES[2])
}

/// Whether `item` is of a kind that has pictures.
fn may_have_one(item: &Item) -> bool {
    let is_file = match item.what {
        What::File => true,
        What::Link => item.there() == Some(There::Is(What::File)),
        What::Folder | What::Special => false,
    };
    let is_font = item.kind.icon().starts_with("font");
    is_file
        && (is_font || matches!(item.kind.class(), Class::Picture | Class::Song | Class::Document))
}

/// A line of what is in a file, for a view with room for one.
#[derive(Clone, Debug, Default)]
pub struct About {
    /// What the file says of itself.
    pub facts: Vec<Fact>,
    /// The start of its text.
    pub text: Option<String>,
}

/// What is known of the inside of a file.
#[derive(Debug, Default)]
struct Known {
    stamp: Stamp,
    /// Its picture, and the side it was asked for with.
    picture: Option<(u32, Image)>,
    about: Option<About>,
    /// Why there is none, once docd said so of this very file.
    nothing: Option<Nothing>,
    /// What docd is asked for now, until somebody lets go of it.
    asked: Option<(Wanted, Asking)>,
    /// When a view last wanted it, by the count of [`Pictures::now`].
    used: u64,
}

impl Known {
    fn bytes(&self) -> usize {
        self.picture.as_ref().map_or(0, |(_, picture)| picture.bytes())
    }

    /// Whether there is what `wanted` asks for, or docd said that there is
    /// nothing.
    fn has(&self, wanted: &Wanted) -> bool {
        if self.stamp != wanted.stamp {
            return false;
        }
        if let Some(why) = self.nothing {
            return why != Nothing::Busy;
        }
        let is_large = match &self.picture {
            Some((side, _)) => *side >= wanted.side,
            // A preview had none.
            None => self.about.is_some(),
        };
        is_large && (self.about.is_some() || !wanted.with_facts)
    }
}

/// What docd said of the picture of a file.
#[derive(Clone, Debug)]
pub struct News {
    wanted: Wanted,
    said: Result<Inside, Nothing>,
}

/// The small pictures that the views of a program share. Each view is told
/// apart by a `V`.
#[derive(Debug)]
pub struct Pictures<V> {
    docd: Docd,
    files: HashMap<String, Known>,
    /// What each view wants.
    views: HashMap<V, Vec<Wanted>>,
    now: u64,
    to: UnboundedSender<News>,
    answers: Arc<Mutex<UnboundedReceiver<News>>>,
}

/// The answers, for the subscription that brings them.
struct Answers(Arc<Mutex<UnboundedReceiver<News>>>);

impl Stream for Answers {
    type Item = News;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<News>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).poll_recv(context)
    }
}

impl<V: Hash + Eq> Pictures<V> {
    /// The pictures that `docd` gives, on a connection of their own.
    #[must_use]
    pub fn new(docd: &Docd) -> Pictures<V> {
        let (to, answers) = unbounded_channel();
        Pictures {
            docd: docd.apart(),
            files: HashMap::new(),
            views: HashMap::new(),
            now: 0,
            to,
            answers: Arc::new(Mutex::new(answers)),
        }
    }

    /// Brings what docd says as commands, for [`Pictures::hear`]. A program
    /// subscribes to it once.
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let answers = Arc::clone(&self.answers);
        subscription::stream("file-kit.pictures", move || Answers(Arc::clone(&answers))).map(make)
    }

    /// Takes that `view` shows the `files`, the first ones most of all, and
    /// no other ones any more.
    pub fn want(&mut self, view: V, files: Vec<Wanted>) {
        if files.is_empty() {
            self.views.remove(&view);
        } else {
            self.views.insert(view, files);
        }
        self.ask();
    }

    /// Takes that `view` is gone.
    pub fn let_go(&mut self, view: &V) {
        self.keep(|other| other != view);
    }

    /// Takes that the views are gone that `is_there` does not say of.
    pub fn keep(&mut self, is_there: impl Fn(&V) -> bool) {
        let before = self.views.len();
        self.views.retain(|view, _| is_there(view));
        if self.views.len() != before {
            self.ask();
        }
    }

    /// Asks for all anew: the person set otherwise whose pictures are shown.
    pub fn forget(&mut self) {
        self.files.clear();
        self.ask();
    }

    /// Takes in what docd said. Returns whether a view has something new to
    /// show.
    pub fn hear(&mut self, News { wanted, said }: News) -> bool {
        let Some(known) = self.files.get_mut(&wanted.path) else { return false };
        if known.asked.as_ref().is_none_or(|(asked, _)| *asked != wanted) {
            // It was taken back, or the file is another one by now.
            return false;
        }
        known.asked = None;
        known.stamp = wanted.stamp;
        match said {
            Ok(inside) => {
                known.nothing = None;
                let picture = inside.picture.map(|picture| picture.first().clone());
                known.picture = picture.map(|picture| (wanted.side, picture));
                if wanted.with_facts {
                    let text = inside.text.map(|text| text.text);
                    known.about = Some(About { facts: inside.facts, text });
                }
            }
            Err(why) => {
                known.nothing = Some(why);
                (known.picture, known.about) = (None, None);
            }
        }
        self.make_room();
        true
    }

    /// The picture of the file at `path`, if there is one by now.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Image> {
        self.files.get(path)?.picture.as_ref().map(|(_, picture)| picture)
    }

    /// What the file at `path` says of itself, if that is known by now.
    #[must_use]
    pub fn about(&self, path: &str) -> Option<&About> {
        self.files.get(path)?.about.as_ref()
    }

    /// Asks docd for what the views want and is not there, and takes back
    /// what they no longer want.
    fn ask(&mut self) {
        self.now += 1;
        // What one view wants larger than another one is asked for once.
        let mut wanted: HashMap<&str, Wanted> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        for one in self.views.values().flatten() {
            let most = wanted.entry(&one.path).or_insert_with(|| {
                order.push(&one.path);
                one.clone()
            });
            most.side = most.side.max(one.side);
            most.with_facts |= one.with_facts;
        }
        for (path, known) in &mut self.files {
            if !wanted.contains_key(&**path) {
                known.asked = None;
            }
        }
        for path in order {
            let Some(wanted) = wanted.remove(path) else { continue };
            let known = self.files.entry(path.to_owned()).or_default();
            known.used = self.now;
            let is_asked = known.asked.as_ref().is_some_and(|(asked, _)| *asked == wanted);
            if is_asked || known.has(&wanted) {
                continue;
            }
            let (to, news) = (self.to.clone(), wanted.clone());
            let tell = move |said| {
                // Nobody hears it once the program ends.
                let _ = to.send(News { wanted: news, said });
            };
            let path = wanted.path.clone();
            let asking = if wanted.with_facts {
                self.docd.ask_preview(path, wanted.side, tell)
            } else {
                self.docd.ask_picture(path, wanted.side, tell)
            };
            known.asked = Some((wanted, asking));
        }
        self.make_room();
    }

    /// Lets go of what no view wants and is too much.
    fn make_room(&mut self) {
        let is_spare = |known: &Known| known.used < self.now && known.asked.is_none();
        let spare = self.files.values().filter(|known| is_spare(known));
        let mut over = spare.map(Known::bytes).sum::<usize>().saturating_sub(SPARE);
        if over == 0 {
            return;
        }
        let spare = self.files.iter().filter(|(_, known)| is_spare(known));
        let mut spare: Vec<_> =
            spare.map(|(path, known)| (known.used, path.clone(), known.bytes())).collect();
        spare.sort_unstable();
        let mut gone = HashSet::new();
        for (_, path, bytes) in spare {
            if over == 0 {
                break;
            }
            over = over.saturating_sub(bytes);
            gone.insert(path);
        }
        self.files.retain(|path, _| !gone.contains(path));
    }
}

#[cfg(test)]
mod tests;
