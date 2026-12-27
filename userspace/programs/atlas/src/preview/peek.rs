// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A look into one file: what a preview shows of it, wherever it does.
//!
//! What is inside a file is read by a worker that docd starts for that one
//! file, and comes back as pixels, words and names. A folder is counted
//! here, and its newest file found, as its rows are for the views. What was
//! seen of a file stays until there is something new of it, so that one that
//! changes does not flash.

use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::time::Duration;

use dukui::image::Image;
use dukui::prelude::*;
use dukui::{Edit, Subscription, TextDocument, subscription};
use file_kit::list::{self, Item};
use file_kit::names::Name;
use file_kit::work::{Docd, Inside};
use file_work::inside::{Nothing, SIDE_MAX};
use file_work::plan::Moment;

use super::shelves::{Shelf, shelves};

/// The shortest time that a picture of an animation shows: some files say
/// none at all, and mean this.
const SHORTEST: Duration = Duration::from_millis(20);

/// A component that shows a look into a file.
pub trait Peeks: Component {
    /// The look.
    fn peek(&self) -> &Peek;

    /// The command that brings `said` to [`Peek::hear`].
    fn peeked(said: OnPeek) -> Self::Command;
}

/// The file that is looked into.
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    /// Where it is.
    pub path: String,
    /// What its row says of it.
    pub item: Arc<Item>,
}

/// What comes back from a look.
#[derive(Clone, Debug, PartialEq)]
pub enum OnPeek {
    /// What is inside the file, of the look with this number.
    Came(u64, Carried<Result<Inside, Nothing>>),
    /// How much is in the folder, as far as it is counted.
    Counted(list::Inside),
    /// The newest file in the folder, and when it was changed.
    Newest(Option<(Name, Moment)>),
    /// The next picture of an animation is due.
    Next,
    /// Something of the text's own. The text is only read, so it never
    /// changes it.
    Read(Edit),
}

/// What was seen so far.
#[derive(Clone, Debug)]
pub enum Seen {
    /// Nothing yet.
    Reading,
    /// This is inside.
    Inside(Box<Inside>),
    /// It is a folder that holds this.
    Folder {
        /// How much, as far as it is counted.
        sum: Option<list::Inside>,
        /// The newest file, and when it was changed.
        newest: Option<(Name, Moment)>,
    },
    /// Nothing of it is shown, and why.
    Nothing(Nothing),
}

/// A look into a file.
#[derive(Debug)]
pub struct Peek {
    subject: Option<Subject>,
    seen: Seen,
    /// Its text, as the control for texts takes it.
    text: TextDocument,
    /// What it holds, if it is an archive.
    shelves: Vec<Shelf>,
    /// Which picture of an animation shows.
    frame: usize,
    /// The longest side of the picture that is asked for, in pixels.
    side: u32,
    usual: u32,
    /// The number of the look: an answer to an earlier one is late.
    look: u64,
    /// Held by the look for the newest file of a folder, which ends once
    /// this one lets go of it.
    looks: Arc<()>,
}

impl Peek {
    /// A look at nothing yet, for pictures whose longer side has `side`
    /// pixels.
    #[must_use]
    pub fn new(side: u32) -> Peek {
        Peek {
            subject: None,
            seen: Seen::Reading,
            text: TextDocument::default(),
            shelves: Vec::new(),
            frame: 0,
            side,
            usual: side,
            look: 0,
            looks: Arc::default(),
        }
    }

    /// The file that is looked into.
    #[must_use]
    pub fn subject(&self) -> Option<&Subject> {
        self.subject.as_ref()
    }

    /// What was seen so far.
    #[must_use]
    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    /// What is inside the file, once that is known.
    #[must_use]
    pub fn inside(&self) -> Option<&Inside> {
        match &self.seen {
            Seen::Inside(inside) => Some(inside),
            Seen::Reading | Seen::Folder { .. } | Seen::Nothing(_) => None,
        }
    }

    /// Its text.
    #[must_use]
    pub fn text(&self) -> &TextDocument {
        &self.text
    }

    /// What it holds, if it is an archive: each row with its place among
    /// them.
    pub fn shelves(&self) -> impl Iterator<Item = (usize, &Shelf)> {
        self.shelves.iter().enumerate()
    }

    /// The row `at` of these.
    #[must_use]
    pub fn shelf(&self, at: usize) -> Option<&Shelf> {
        self.shelves.get(at)
    }

    /// The picture of it that shows now.
    #[must_use]
    pub fn picture(&self) -> Option<&Image> {
        let picture = self.inside()?.picture.as_ref()?;
        Some(picture.frame(self.frame))
    }

    /// Looks into `subject` through `docd` from now on. One that is looked
    /// into and is as it was is not looked into again.
    pub fn at<T: Peeks>(&mut self, subject: Option<Subject>, docd: &Docd, cx: &mut Cx<T>) {
        if subject == self.subject {
            return;
        }
        let stamp = |subject: &Subject| {
            let facts = subject.item.facts.as_ref();
            facts.map(|facts| (facts.modified, facts.size))
        };
        let path = |subject: &Option<Subject>| subject.as_ref().map(|its| its.path.clone());
        let is_other = path(&subject) != path(&self.subject);
        let is_changed = subject.as_ref().map(stamp) != self.subject.as_ref().map(stamp);
        self.subject = subject;
        if is_other {
            self.seen = Seen::Reading;
            self.text = TextDocument::default();
            self.shelves = Vec::new();
            self.frame = 0;
            self.side = self.usual;
        }
        if is_other || is_changed {
            self.look(docd, cx);
        }
    }

    /// Asks for the picture as sharp as there is one, if it is asked for
    /// smaller.
    pub fn sharpen<T: Peeks>(&mut self, docd: &Docd, cx: &mut Cx<T>) {
        if self.side < SIDE_MAX {
            self.side = SIDE_MAX;
            self.look(docd, cx);
        }
    }

    fn look<T: Peeks>(&mut self, docd: &Docd, cx: &mut Cx<T>) {
        self.look += 1;
        self.looks = Arc::default();
        cx.cancel("peek");
        cx.cancel("peek-sum");
        cx.cancel("peek-newest");
        let Some(subject) = &self.subject else { return };
        let path = subject.path.clone();
        if subject.item.is_folder() {
            if !matches!(self.seen, Seen::Folder { .. }) {
                self.seen = Seen::Folder { sum: None, newest: None };
            }
            cx.stream(list::inside(vec![path.clone()]), |sum| T::peeked(OnPeek::Counted(sum)))
                .replacing("peek-sum");
            let looks = Arc::downgrade(&self.looks);
            let look = move || newest(&path, || looks.strong_count() > 0);
            cx.spawn_blocking(look, |newest| T::peeked(OnPeek::Newest(newest)))
                .replacing("peek-newest");
            return;
        }
        let (docd, side, look) = (docd.clone(), self.side, self.look);
        cx.spawn(async move { docd.preview(path, side).await }, move |said| {
            T::peeked(OnPeek::Came(look, Carried::new(said)))
        })
        .replacing("peek");
    }

    /// Takes in what `said` tells.
    pub fn hear(&mut self, said: OnPeek) {
        match said {
            OnPeek::Came(look, said) if look == self.look => match said.into_inner() {
                Ok(inside) => self.take(inside),
                // A sharper picture that does not come leaves the one there.
                Err(_) if self.side > self.usual && self.inside().is_some() => {}
                Err(why) => self.seen = Seen::Nothing(why),
            },
            OnPeek::Counted(now) => {
                if let Seen::Folder { sum, .. } = &mut self.seen {
                    *sum = Some(now);
                }
            }
            OnPeek::Newest(now) => {
                if let Seen::Folder { newest, .. } = &mut self.seen {
                    *newest = now;
                }
            }
            OnPeek::Next => self.frame += 1,
            OnPeek::Came(..) | OnPeek::Read(_) => {}
        }
    }

    fn take(&mut self, inside: Inside) {
        let text = inside.text.as_ref().map_or("", |text| &text.text);
        let is_same = self.inside().is_some_and(|before| {
            before.text.as_ref().map_or("", |text| text.text.as_str()) == text
        });
        if !is_same {
            self.text = TextDocument::from(text);
        }
        self.shelves = shelves(&inside.names);
        self.seen = Seen::Inside(Box::new(inside));
    }

    /// What it waits for: the next picture of an animation, unless the
    /// person asked that nothing moves.
    pub fn waits<T: Peeks>(&self) -> Option<Subscription<T::Command>> {
        let time = self.inside()?.picture.as_ref()?.time(self.frame)?;
        if dukui::system::accessibility().reduce_motion() {
            return None;
        }
        let next = subscription::every(time.max(SHORTEST), |_| T::peeked(OnPeek::Next));
        Some(next.key(("peek-frame", self.look, self.frame)))
    }
}

/// The file right in the folder at `path` that was changed last, and when.
/// Hidden ones do not count, as nobody sees them. None once `goes_on` says
/// no, as a folder can have a million files.
fn newest(path: &str, goes_on: impl Fn() -> bool) -> Option<(Name, Moment)> {
    let mut newest: Option<(Name, Moment)> = None;
    for entry in std::fs::read_dir(path).ok()?.flatten() {
        if !goes_on() {
            return None;
        }
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(about) = entry.metadata() else { continue };
        if name.starts_with('.') || about.is_dir() {
            continue;
        }
        let changed = Moment(about.mtime(), u32::try_from(about.mtime_nsec()).unwrap_or(0));
        if newest.as_ref().is_none_or(|(_, before)| (before.0, before.1) < (changed.0, changed.1)) {
            newest = Some((name.into(), changed));
        }
    }
    newest
}
