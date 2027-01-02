// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows that a page is a list of. Most are bound to a key: the row shows
//! what the key is and changes it, and the page does nothing for either.
//!
//! ```
//! use settings::rows::{Row, choice, heading, slider, switch, ticks};
//! # use dukui::prelude::Text;
//! # use settings::key::Key;
//! # fn words(text: &'static str) -> Text { Text::verbatim(text) }
//! let rows: Vec<Row> = vec![
//!     heading(words("Place and look")),
//!     slider(Key::Desktop("taskbar.size"), words("Size")).whole(28..=72, 2),
//!     ticks([(Key::Desktop("taskbar.locked"), words("Lock the taskbar"))]),
//!     choice(
//!         Key::Desktop("taskbar.windows"),
//!         words("On other screens"),
//!         [("this-screen", words("That screen's windows")), ("every", words("All windows"))],
//!     ),
//!     switch(Key::Desktop("taskbar.hide"), words("Hide it")).label(words("Taskbar")),
//! ];
//! assert_eq!(rows[1].keys(), [Key::Desktop("taskbar.size")]);
//! ```
//!
//! A row's words are what a search finds it by; [`Row::words`] gives more,
//! such as what others call the same thing. A key that the system's file
//! fixes dims its row with the reason by itself.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dukui::prelude::*;
use dukui::{TextAlign, Weight};
use serde_json::Value;
use settings_file::desktop::Edge;
use settings_file::windows::{self, Takes};

use crate::ai::{Ai, Can, Setting};
use crate::key::{Key, word_of};
use crate::look::{Face, Sample, press, title};
use crate::place::Place;
use crate::search::Finds;
use crate::store::{Changes, FILTER, FILTERS_ON, Store, StoreCommand, hundredths, rounded};
use crate::window::{Frame, WindowCommand};

/// The column of the labels, and the room between it and the controls.
const LABELS: f64 = 190.0;
const BETWEEN: f64 = 12.0;

/// A box that opens a list, and a slider's own row: its track with the
/// words at its ends.
pub(crate) const COMBO: f64 = 240.0;
pub(crate) const TRACK: f64 = 404.0;

/// The field of a slider's number.
pub(crate) const NUMBER: f64 = 58.0;

/// The least a box to tick is high, so that a finger hits it.
pub(crate) const TARGET: f64 = 24.0;

/// One row of a page.
pub struct Row {
    label: Option<Text>,
    kind: Kind,
    words: Vec<Text>,
    dimmed: Option<Why>,
    there: Option<fn(&Store) -> bool>,
    /// Why some of several boxes are dimmed, and the keys of these.
    dimmed_some: Option<(&'static [Key], Why)>,
    /// Whether the reason for dimming is left to the row above to say.
    unsaid: bool,
    /// Whether a note or a link stands in the column of the controls.
    beside: bool,
    /// What a screen reader calls a box or a list whose words another on
    /// the page has too.
    spoken: Option<Text>,
    /// What else people call it, as a search says of the first it found.
    also: Option<Text>,
    /// Whether its control shows without the label beside it, among what a
    /// search found.
    bare: bool,
    /// What an AI client may do with it, which each row with a key says.
    ai: Option<Ai>,
    /// Whether an AI client that wants to know what it is is asked about.
    reads: bool,
    /// The settings of an element of the page's own that can be set without
    /// it.
    lets: Vec<Lets>,
    /// Those of the whole computer that an AI client can change without it.
    whole: Vec<Whole>,
}

/// A setting of the whole computer.
struct Whole {
    /// Its key, as authd(8) lists it.
    key: &'static str,
    title: Text,
    can: Can,
    there: Option<fn(&Store) -> bool>,
}

/// A setting that an element of a page's own changes.
struct Lets {
    key: Key,
    title: Text,
    can: Can,
    ai: Ai,
}

/// A setting of a row by itself, as the desktop's search lists it.
pub(crate) struct Single {
    /// The name of its key, or the row's own.
    pub(crate) name: &'static str,
    /// What it is called.
    pub(crate) title: Text,
    /// What else finds it.
    pub(crate) words: Vec<Text>,
    /// Whether it is there, if the computer or another setting says so.
    pub(crate) there: Option<fn(&Store) -> bool>,
    /// Whether it is a box of the row, which has the name of its key.
    pub(crate) is_box: bool,
}

/// Why a row is dimmed, by the settings as they are.
type Why = fn(&Store) -> Option<Text>;

enum Kind {
    Heading(Text),
    Note(Text),
    /// A note whose words follow the settings.
    Said(fn(&Store) -> Text),
    /// Boxes to tick, or switches, side by side.
    Flags {
        flags: Vec<(Key, Text)>,
        switch: bool,
    },
    Choice {
        key: Key,
        of: Vec<(&'static str, Text)>,
        look: Choose,
        /// What a value is called that is none of these.
        by_hand: Option<fn(&str) -> Text>,
        /// The one that counts while the key has no value.
        unset: Option<fn() -> &'static str>,
    },
    /// Pictures to choose one of.
    Faces {
        key: Key,
        of: Vec<(&'static str, Text, Sample)>,
        /// The one chosen while the key has no value.
        built: Option<&'static str>,
    },
    Words(Vec<(Key, Text, &'static str, &'static str)>),
    Slider(Slide),
    Own(Own),
    /// Words that go to another page, after what leads to them.
    Link {
        lead: Option<Text>,
        words: Text,
        page: &'static str,
    },
}

/// How a choice shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choose {
    Box,
    Across,
}

struct Slide {
    key: Key,
    label: Text,
    takes: Option<Span>,
    ends: Option<(Text, Text)>,
    shows: Shows,
    /// Whether the most stands at the left end.
    backwards: bool,
}

/// How a slider's number reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    /// As it is.
    Number,
    /// In percent.
    Percent,
    /// Milliseconds, as seconds.
    Seconds,
    /// So many times a second.
    ASecond,
}

impl Shows {
    /// What the slider says of `number`.
    #[must_use]
    pub fn words(self, number: u32) -> Text {
        match self {
            Shows::Percent => t!("percent", value = f64::from(number) / 100.0),
            Shows::Seconds => t!("seconds", value = f64::from(number) / 1000.0),
            Shows::ASecond => t!("times-a-second", value = number),
            Shows::Number => t!("number", value = number),
        }
    }

    /// What the number in the file counts, behind it, for whoever writes it
    /// there.
    #[must_use]
    pub fn unit(self) -> &'static str {
        match self {
            Shows::Number => "",
            Shows::Percent => " percent",
            Shows::Seconds => " milliseconds",
            Shows::ASecond => " a second",
        }
    }
}

/// The values of a slider: the least and the most, and how far apart they
/// are.
#[derive(Clone, Debug)]
enum Span {
    Whole(RangeInclusive<u32>, u32),
    Number(RangeInclusive<f64>, f64),
}

/// Makes the component of a row that a page draws itself.
type Makes = Rc<dyn Fn(&Shared<Store>, &Shared<Place>) -> Box<dyn Any>>;

/// An element that a page draws itself.
struct Own {
    name: &'static str,
    keys: Vec<Key>,
    part: TypeId,
    make: Makes,
    show: fn(&Owns) -> Option<Element<WindowCommand>>,
    /// Tells it that its page is left, if it is to hear of it.
    leaves: Option<fn(&mut Owns)>,
}

fn row(kind: Kind) -> Row {
    Row {
        label: None,
        kind,
        words: Vec::new(),
        dimmed: None,
        there: None,
        dimmed_some: None,
        unsaid: false,
        beside: false,
        spoken: None,
        also: None,
        bare: false,
        ai: None,
        reads: false,
        lets: Vec::new(),
        whole: Vec::new(),
    }
}

/// The words over the rows of one matter.
#[must_use]
pub fn heading(words: Text) -> Row {
    row(Kind::Heading(words))
}

/// A line that says something of the rows under it.
#[must_use]
pub fn note(words: Text) -> Row {
    row(Kind::Note(words))
}

/// A note whose words `say` makes of the settings.
#[must_use]
pub fn said_of(say: fn(&Store) -> Text) -> Row {
    row(Kind::Said(say))
}

/// A switch for a key that is true or false, which says `words`.
#[must_use]
pub fn switch(key: Key, words: Text) -> Row {
    row(Kind::Flags { flags: vec![(key, words)], switch: true })
}

/// Boxes to tick, side by side, each for a key that is true or false, with
/// its words.
#[must_use]
pub fn ticks(flags: impl IntoIterator<Item = (Key, Text)>) -> Row {
    row(Kind::Flags { flags: flags.into_iter().collect(), switch: false })
}

/// A box that opens a list for a key that is one of several words, each of
/// which reads as the text beside it. For a key that takes numbers or flags,
/// [`Key::value_of`] says how the words stand for them.
#[must_use]
pub fn choice(key: Key, label: Text, of: impl IntoIterator<Item = (&'static str, Text)>) -> Row {
    let of = of.into_iter().collect();
    row(Kind::Choice { key, of, look: Choose::Box, by_hand: None, unset: None }).label(label)
}

/// A slider with a field for its number. It takes what windowd.json(5) says
/// that its key does, or what [`Row::whole`] or [`Row::number`] says, and
/// has a mark where the key is as built.
#[must_use]
pub fn slider(key: Key, label: Text) -> Row {
    let takes = match key {
        Key::Windows(name) => windows::takes(name),
        Key::Desktop(_) | Key::Files(_) | Key::Documents(_) => None,
    };
    let takes = match takes {
        Some(Takes::Whole { range: (least, most), step, .. }) => {
            Some(Span::Whole(least..=most, step))
        }
        Some(Takes::Number { range: (least, most), step, .. }) => {
            Some(Span::Number(least..=most, step))
        }
        _ => None,
    };
    let its = label.clone();
    let shows = Shows::Number;
    let slide = Slide { key, label, takes, ends: None, shows, backwards: false };
    row(Kind::Slider(slide)).label(its)
}

/// A link to the page `page`, which says `words`, after `lead` if there is
/// one.
#[must_use]
pub fn link(lead: Option<Text>, words: Text, page: &'static str) -> Row {
    row(Kind::Link { lead, words, page })
}

/// Colors to choose one of, each as the file has it (`#rrggbb`) with its
/// name.
#[must_use]
pub fn swatches(key: Key, label: Text, of: impl IntoIterator<Item = (&'static str, Text)>) -> Row {
    let face = |color| Sample::Swatch(Color::hex(color));
    let of = of.into_iter().map(|(color, name)| (color, name, face(color))).collect();
    row(Kind::Faces { key, of, built: None }).label(label)
}

/// Colors to choose one of by their names, each with the color it looks
/// like. Without a value in either file `built` is the one chosen.
#[must_use]
pub fn named_swatches(
    key: Key,
    label: Text,
    of: impl IntoIterator<Item = (&'static str, Text, &'static str)>,
    built: &'static str,
) -> Row {
    let face = |color| Sample::Swatch(Color::hex(color));
    let of = of.into_iter().map(|(word, name, color)| (word, name, face(color))).collect();
    row(Kind::Faces { key, of, built: Some(built) }).label(label)
}

/// Boxes to tick, side by side, each for a key that is one of two words: the
/// one it has while the box is ticked, and the one while it is not.
#[must_use]
pub fn word_ticks(flags: impl IntoIterator<Item = (Key, Text, &'static str, &'static str)>) -> Row {
    row(Kind::Words(flags.into_iter().collect()))
}

/// Little screens to choose one of, each with the taskbar at an edge.
#[must_use]
pub fn screens(
    key: Key,
    label: Text,
    of: impl IntoIterator<Item = (&'static str, Text, Edge)>,
) -> Row {
    let of = of.into_iter().map(|(word, name, edge)| (word, name, Sample::Screen(edge))).collect();
    row(Kind::Faces { key, of, built: None }).label(label)
}

/// An element that the page draws itself: a component of its own, which
/// `make` makes when the window opens and which changes `keys` by
/// [`StoreCommand::Edit`]. `name` is another for each of a page's. Give it
/// [`Row::words`], as the search knows nothing else of it.
#[must_use]
pub fn own<P: Component>(
    name: &'static str,
    keys: impl IntoIterator<Item = Key>,
    make: fn(Shared<Store>) -> P,
) -> Row {
    own_made::<P>(name, keys, Rc::new(move |store, _| Box::new(Part::new(make(store.clone())))))
}

/// An [`own`] element of a page that has places of its own, which it reads and
/// goes to by the window's [`Place`].
#[must_use]
pub(crate) fn own_placed<P: Component>(
    name: &'static str,
    make: fn(Shared<Store>, Shared<Place>) -> P,
) -> Row {
    let make = move |store: &Shared<Store>, place: &Shared<Place>| -> Box<dyn Any> {
        Box::new(Part::new(make(store.clone(), place.clone())))
    };
    own_made::<P>(name, [], Rc::new(make))
}

/// An element of type `P` that `make` makes.
fn own_made<P: Component>(
    name: &'static str,
    keys: impl IntoIterator<Item = Key>,
    make: Makes,
) -> Row {
    row(Kind::Own(Own {
        name,
        keys: keys.into_iter().collect(),
        part: TypeId::of::<P>(),
        make,
        show: |owns| {
            let its = owns.of::<P>()?;
            Some(part(its, |frame: &mut Frame| frame.owns_mut().of_mut::<P>()).into_element())
        },
        leaves: None,
    }))
}

/// Something that a page draws itself and that keeps what goes as the person
/// leaves the page, such as an administrator's yes.
pub trait Leaves: Component {
    /// The person goes to another page.
    fn leaves(&mut self);
}

/// An [`own`] element that hears when the person leaves its page.
#[must_use]
pub fn own_that_leaves<P: Leaves>(
    name: &'static str,
    keys: impl IntoIterator<Item = Key>,
    make: fn(Shared<Store>) -> P,
) -> Row {
    own(name, keys, make).leaving::<P>()
}

impl Row {
    /// With its element, of type `P`, told when the person leaves its page.
    #[must_use]
    pub(crate) fn leaving<P: Leaves>(mut self) -> Row {
        if let Kind::Own(own) = &mut self.kind {
            own.leaves = Some(|owns| {
                if let Some(its) = owns.of_mut::<P>() {
                    its.leaves();
                }
            });
        }
        self
    }

    /// What its element shows, without the row around it, for a page that is
    /// one element from edge to edge.
    pub(crate) fn element(&self, owns: &Owns) -> Option<Element<WindowCommand>> {
        match &self.kind {
            Kind::Own(own) => (own.show)(owns),
            _ => None,
        }
    }

    /// With `label` in the column of the labels.
    #[must_use]
    pub fn label(self, label: Text) -> Row {
        Row { label: Some(label), ..self }
    }

    /// Found by these words too, which do not show: what else a person
    /// calls it.
    #[must_use]
    pub fn words(mut self, words: Text) -> Row {
        self.words.push(words);
        self
    }

    /// Also called `words`, which a search says of it.
    #[must_use]
    pub fn also(self, words: Text) -> Row {
        Row { also: Some(words), ..self }
    }

    /// Dimmed while `why` gives a reason, which the row then says.
    #[must_use]
    pub fn dimmed(self, why: fn(&Store) -> Option<Text>) -> Row {
        Row { dimmed: Some(why), ..self }
    }

    /// Dimmed while `why` gives a reason, which a row above it says.
    #[must_use]
    pub fn dimmed_as_above(self, why: fn(&Store) -> Option<Text>) -> Row {
        Row { unsaid: true, ..self.dimmed(why) }
    }

    /// A note, a link or an element of the page's own that stands in the
    /// column of the controls.
    #[must_use]
    pub fn beside(self) -> Row {
        Row { beside: true, ..self }
    }

    /// Called `name` by a screen reader, where the words that show are
    /// another control's too.
    #[must_use]
    pub fn spoken(self, name: Text) -> Row {
        Row { spoken: Some(name), ..self }
    }

    /// With the boxes of `keys`, some of [`ticks`] or [`word_ticks`], dimmed
    /// while `why` gives a reason, which the row then says.
    #[must_use]
    pub fn dimmed_some(self, keys: &'static [Key], why: fn(&Store) -> Option<Text>) -> Row {
        Row { dimmed_some: Some((keys, why)), ..self }
    }

    /// A choice as radio buttons side by side, for a few short answers.
    #[must_use]
    pub fn across(self) -> Row {
        self.chosen_as(Choose::Across)
    }

    /// Colors to choose one of, each with its name beside it.
    #[must_use]
    pub fn with_names(mut self) -> Row {
        if let Kind::Faces { of, .. } = &mut self.kind {
            for (.., sample) in of {
                if let Sample::Swatch(color) = *sample {
                    *sample = Sample::Named(color);
                }
            }
        }
        self
    }

    /// A value that is none of the choice's, which somebody wrote into the
    /// file, is one of them while it is set, and `words` says it.
    #[must_use]
    pub fn by_hand(mut self, words: fn(&str) -> Text) -> Row {
        if let Kind::Choice { by_hand, .. } = &mut self.kind {
            *by_hand = Some(words);
        }
        self
    }

    /// A choice whose key neither file need have: `counts` says which of the
    /// words it is then, such as the country's.
    #[must_use]
    pub fn unset(mut self, counts: fn() -> &'static str) -> Row {
        if let Kind::Choice { unset, .. } = &mut self.kind {
            *unset = Some(counts);
        }
        self
    }

    fn chosen_as(mut self, as_: Choose) -> Row {
        if let Kind::Choice { look, .. } = &mut self.kind {
            *look = as_;
        }
        self
    }

    fn slide(mut self, change: impl FnOnce(&mut Slide)) -> Row {
        if let Kind::Slider(slide) = &mut self.kind {
            change(slide);
        }
        self
    }

    /// A slider of whole numbers in `range`, `step` apart.
    #[must_use]
    pub fn whole(self, range: RangeInclusive<u32>, step: u32) -> Row {
        self.slide(|slide| slide.takes = Some(Span::Whole(range, step)))
    }

    /// A slider of numbers in `range`, `step` apart.
    #[must_use]
    pub fn number(self, range: RangeInclusive<f64>, step: f64) -> Row {
        self.slide(|slide| slide.takes = Some(Span::Number(range, step)))
    }

    /// A slider with words at its ends, such as "Small" and "Large".
    #[must_use]
    pub fn ends(self, low: Text, high: Text) -> Row {
        self.slide(|slide| slide.ends = Some((low, high)))
    }

    /// A slider whose whole numbers, 0 to 100, are said in percent.
    #[must_use]
    pub fn percent(self) -> Row {
        self.slide(|slide| slide.shows = Shows::Percent)
    }

    /// A slider of a key in milliseconds (`_ms`), which is said in seconds.
    #[must_use]
    pub fn seconds(self) -> Row {
        self.slide(|slide| slide.shows = Shows::Seconds)
    }

    /// A slider of how many times a second.
    #[must_use]
    pub fn a_second(self) -> Row {
        self.slide(|slide| slide.shows = Shows::ASecond)
    }

    /// A slider of whole numbers with the most at the left, for a time that
    /// is shorter the faster it is.
    #[must_use]
    pub fn backwards(self) -> Row {
        self.slide(|slide| slide.backwards = true)
    }

    /// There only while `there` says so: a control whose thing the computer
    /// does not have is not shown.
    #[must_use]
    pub fn only_with(self, there: fn(&Store) -> bool) -> Row {
        Row { there: Some(there), ..self }
    }

    /// What an AI client may do with the settings of the row:
    /// think of who loses by it. A row with a key that does not say it is
    /// [`Ai::Never`], and a test names it.
    #[must_use]
    pub fn ai(self, ai: Ai) -> Row {
        Row { ai: Some(ai), ..self }
    }

    /// What the settings of the row are says something of the person, as
    /// which aids they use does: a client is asked about before it hears it.
    #[must_use]
    pub fn reads(self) -> Row {
        Row { reads: true, ..self }
    }

    /// An element of the page's own changes `key`, called `title`, which can
    /// be what `can` says also without the element, and with which an AI
    /// client may do `ai`.
    #[must_use]
    pub fn lets(mut self, key: Key, title: Text, can: Can, ai: Ai) -> Row {
        self.lets.push(Lets { key, title, can, ai });
        self
    }

    /// The row changes the setting `key` of the whole computer, called
    /// `title`, which can be what `can` says and is on the computers that
    /// `there` says. An AI client may have it changed by an administrator's yes
    /// at the trusted prompt, each time ([`Ai::Ask`]); no other class fits what
    /// everyone here lives with. What keeps others out, or lets more run than
    /// before, as `developers.allow`, is not said here at all.
    #[must_use]
    pub fn for_everyone(
        mut self,
        key: &'static str,
        title: Text,
        can: Can,
        there: Option<fn(&Store) -> bool>,
    ) -> Row {
        self.whole.push(Whole { key, title, can, there });
        self
    }

    /// Whether it shows.
    pub(crate) fn is_there(&self, store: &Store) -> bool {
        self.there.is_none_or(|there| there(store))
    }
}

/// What the rows of the pages draw themselves, one of each type, which stays
/// while other pages show.
#[derive(Default)]
pub(crate) struct Owns {
    each: HashMap<TypeId, Box<dyn Any>>,
    /// What tells those of them that hear of it that their page is left.
    leaves: Vec<fn(&mut Owns)>,
}

impl Owns {
    /// Those of `rows`, which change `store`, in a window that is at `place`.
    pub(crate) fn of_rows(
        rows: impl IntoIterator<Item = Row>,
        store: &Shared<Store>,
        place: &Shared<Place>,
    ) -> Owns {
        let mut owns = Owns::default();
        for row in rows {
            if let Kind::Own(own) = row.kind {
                owns.each.insert(own.part, (own.make)(store, place));
                owns.leaves.extend(own.leaves);
            }
        }
        owns
    }

    /// The person goes to another page. Each is told, since those of a page
    /// that does not show have nothing left to let go of.
    pub(crate) fn leave(&mut self) {
        for leaves in self.leaves.clone() {
            leaves(self);
        }
    }

    fn of<P: Component>(&self) -> Option<&Part<P>> {
        self.each.get(&TypeId::of::<P>())?.downcast_ref()
    }

    fn of_mut<P: Component>(&mut self) -> Option<&mut Part<P>> {
        self.each.get_mut(&TypeId::of::<P>())?.downcast_mut()
    }
}

impl Row {
    /// The keys that it changes.
    #[must_use]
    pub fn keys(&self) -> Vec<Key> {
        match &self.kind {
            Kind::Heading(_) | Kind::Note(_) | Kind::Said(_) | Kind::Link { .. } => Vec::new(),
            Kind::Flags { flags, .. } => flags.iter().map(|(key, _)| *key).collect(),
            // Choosing a filter turns the filters on too.
            Kind::Choice { key: FILTER, .. } => vec![FILTER, FILTERS_ON],
            Kind::Choice { key, .. } | Kind::Faces { key, .. } => vec![*key],
            Kind::Slider(slide) => vec![slide.key],
            Kind::Own(own) => own.keys.clone(),
            Kind::Words(flags) => flags.iter().map(|(key, ..)| *key).collect(),
        }
    }

    /// What it is called where it is scrolled to: its first key, or its
    /// own name.
    pub(crate) fn name(&self) -> Option<&'static str> {
        match &self.kind {
            Kind::Own(own) => Some(own.name),
            _ => self.keys().first().map(|key| key.name()),
        }
    }

    /// What it says, if it is a heading.
    pub(crate) fn heading(&self) -> Option<&Text> {
        match &self.kind {
            Kind::Heading(words) => Some(words),
            _ => None,
        }
    }

    /// The words that a search shows for it, when it finds it.
    pub(crate) fn title(&self) -> Option<Text> {
        let first = match &self.kind {
            Kind::Heading(_) | Kind::Note(_) | Kind::Said(_) | Kind::Link { .. } => return None,
            Kind::Flags { flags, .. } => flags.first().map(|(_, words)| words.clone()),
            Kind::Words(flags) => flags.first().map(|(_, words, ..)| words.clone()),
            _ => None,
        };
        self.label.clone().or(first).or_else(|| self.words.first().cloned())
    }

    /// Every word that finds it.
    pub(crate) fn found_by(&self) -> Vec<Text> {
        let its: Vec<Text> = match &self.kind {
            Kind::Flags { flags, .. } => flags.iter().map(|(_, words)| words.clone()).collect(),
            Kind::Words(flags) => flags.iter().map(|(_, words, ..)| words.clone()).collect(),
            Kind::Choice { of, .. } => of.iter().map(|(_, words)| words.clone()).collect(),
            Kind::Faces { of, .. } => of.iter().map(|(_, words, _)| words.clone()).collect(),
            _ => Vec::new(),
        };
        let shown = self.label.iter().chain(&self.spoken).cloned();
        shown.chain(its).chain(self.words.iter().cloned()).chain(self.also.clone()).collect()
    }

    /// Its settings, each called what it is called where nothing stands around
    /// it. An element of a page's own is one, and so is each thing that it
    /// changes by a name of its own.
    pub(crate) fn singles(&self) -> Vec<Single> {
        let Some(name) = self.name() else { return Vec::new() };
        let one =
            |name, title, words| Single { name, title, words, there: self.there, is_box: false };
        // What else is said of the whole row finds each of its settings.
        let of_all: Vec<Text> = self.words.iter().chain(&self.also).cloned().collect();
        let flag = |key: &Key, words: &Text| {
            let title = match &self.label {
                Some(label) => t!("found-headed", heading = label.clone(), row = words.clone()),
                None => words.clone(),
            };
            Single { is_box: true, ..one(key.name(), title, of_all.clone()) }
        };
        match &self.kind {
            Kind::Flags { flags, .. } if flags.len() > 1 || self.spoken.is_none() => {
                flags.iter().map(|(key, words)| flag(key, words)).collect()
            }
            Kind::Words(flags) => flags.iter().map(|(key, words, ..)| flag(key, words)).collect(),
            kind => {
                let own = match kind {
                    Kind::Slider(slide) => Some(slide.label.clone()),
                    _ => self.spoken.clone().or_else(|| self.title()),
                };
                let own = own.map(|title| one(name, title, self.found_by()));
                let lets = self.lets.iter().map(|its| (its.key.name(), &its.title, None));
                let whole = self.whole.iter().map(|its| (its.key, &its.title, its.there));
                let its = lets.chain(whole).map(|(name, title, there)| Single {
                    there: there.or(self.there),
                    ..one(name, title.clone(), Vec::new())
                });
                own.into_iter().chain(its).collect()
            }
        }
    }

    /// What else people call it.
    pub(crate) fn also_called(&self) -> Option<Text> {
        self.also.clone()
    }

    /// Whether it has a control that shows wherever the row is: a page's
    /// own elements live on their page.
    pub(crate) fn has_control(&self) -> bool {
        !matches!(
            self.kind,
            Kind::Heading(_) | Kind::Note(_) | Kind::Said(_) | Kind::Link { .. } | Kind::Own(_)
        )
    }

    /// Its control without the label beside it.
    pub(crate) fn bare(self) -> Row {
        Row { bare: true, ..self }
    }

    /// Whether it says what an AI client may do with it, or has nothing that
    /// one could do.
    #[cfg(test)]
    pub(crate) fn has_class(&self) -> bool {
        self.ai.is_some() || self.name().is_none()
    }

    /// Its settings, on the page `page`.
    pub(crate) fn settings(&self, page: &'static str) -> Vec<Setting> {
        let Some(row) = self.name() else { return Vec::new() };
        let ai = self.ai.unwrap_or(Ai::Never);
        let its = |key: Option<Key>, title: Text, can: Can, ai: Ai| Setting {
            page,
            name: key.map_or_else(|| format!("{page}/{row}"), |key| key.name().to_owned()),
            row,
            key,
            called: title.clone(),
            title,
            heading: None,
            words: self.label.iter().chain(&self.spoken).chain(&self.words).cloned().collect(),
            can,
            ai,
            reads: self.reads,
            whole: false,
            there: self.there,
            finds: Finds::default(),
        };
        let of_key = |key: Key, title: &Text, can| its(Some(key), title.clone(), can, ai);
        let called = || self.title().unwrap_or_else(|| Text::verbatim(""));
        match &self.kind {
            Kind::Heading(_) | Kind::Note(_) | Kind::Said(_) | Kind::Link { .. } => Vec::new(),
            Kind::Flags { flags, .. } => {
                flags.iter().map(|(key, words)| of_key(*key, words, Can::OnOff(None))).collect()
            }
            Kind::Words(flags) => {
                let one = |(key, words, on, off): &(Key, Text, &'static str, &'static str)| {
                    of_key(*key, words, Can::OnOff(Some([on, off])))
                };
                flags.iter().map(one).collect()
            }
            Kind::Choice { key, of, unset, .. } => {
                let can = Can::One { of: of.clone(), unset: unset.map(|counts| counts()) };
                vec![of_key(*key, &called(), can)]
            }
            Kind::Faces { key, of, built } => {
                let of = of.iter().map(|(word, words, _)| (*word, words.clone())).collect();
                vec![of_key(*key, &called(), Can::One { of, unset: *built })]
            }
            Kind::Slider(slide) => {
                let can = match &slide.takes {
                    Some(Span::Whole(range, _)) => Can::Whole(range.clone(), slide.shows),
                    Some(Span::Number(range, _)) => Can::Number(range.clone()),
                    None => Can::ByHand,
                };
                vec![of_key(slide.key, &slide.label, can)]
            }
            Kind::Own(_) => {
                let lets = self
                    .lets
                    .iter()
                    .map(|lets| its(Some(lets.key), lets.title.clone(), lets.can.clone(), lets.ai));
                let whole = self.whole.iter().map(|whole| Setting {
                    name: whole.key.to_owned(),
                    whole: true,
                    there: whole.there,
                    ..its(None, whole.title.clone(), whole.can.clone(), Ai::Ask)
                });
                let own = its(None, called(), Can::ByHand, ai);
                [own].into_iter().chain(lets).chain(whole).collect()
            }
        }
    }

    /// Whether the row can be drawn: a slider needs to know its values.
    #[cfg(test)]
    pub(crate) fn is_whole(&self) -> bool {
        !matches!(&self.kind, Kind::Slider(Slide { takes: None, .. }))
    }

    /// Every value that it can give a key.
    #[cfg(test)]
    pub(crate) fn answers(&self) -> Vec<(Key, Value)> {
        match &self.kind {
            Kind::Heading(_) | Kind::Note(_) | Kind::Said(_) | Kind::Link { .. } | Kind::Own(_) => {
                Vec::new()
            }
            Kind::Flags { flags, .. } => {
                let both = |(key, _): &(Key, Text)| [(*key, true.into()), (*key, false.into())];
                flags.iter().flat_map(both).collect()
            }
            Kind::Words(flags) => {
                let both = |(key, _, on, off): &(Key, Text, &str, &str)| {
                    [(*key, (*on).into()), (*key, (*off).into())]
                };
                flags.iter().flat_map(both).collect()
            }
            Kind::Choice { key, of, .. } => {
                of.iter().map(|(word, _)| (*key, key.value_of(word))).collect()
            }
            Kind::Faces { key, of, .. } => {
                of.iter().map(|(word, ..)| (*key, (*word).into())).collect()
            }
            Kind::Slider(slide) => match &slide.takes {
                Some(Span::Whole(range, _)) => {
                    [range.start(), range.end()].map(|end| (slide.key, (*end).into())).into()
                }
                Some(Span::Number(range, _)) => {
                    [range.start(), range.end()].map(|end| (slide.key, (*end).into())).into()
                }
                None => Vec::new(),
            },
        }
    }

    /// Whether it begins a matter of its own, further under what is over it.
    pub(crate) fn begins(&self) -> bool {
        matches!(self.kind, Kind::Heading(_))
    }

    /// The row as it shows for what `store` has.
    pub(crate) fn shown(&self, store: &Store, owns: &Owns) -> Element<WindowCommand> {
        let why = self.dimmed.and_then(|why| why(store));
        let control = match &self.kind {
            Kind::Heading(words) => {
                let style = TextStyle::body().weight(Weight::Semibold);
                return title(words.clone(), style, 2).into_element();
            }
            Kind::Note(words) => return self.placed(text(words.clone()).caption().into_element()),
            Kind::Said(say) => {
                return self.placed(text(say(store)).caption().into_element());
            }
            Kind::Link { lead, words, page } => {
                let lead = lead.clone().map(|lead| text(lead).into_element().key("lead"));
                let end = lead.is_some().then(|| text(t!("sentence-end")));
                let link = press(Face::Word, words.clone(), WindowCommand::Go(page));
                let link = row![link, end].spacing(0.0).key("link");
                return self.placed(wrap(lead.into_iter().chain([link])).spacing(Space::Tight));
            }
            Kind::Own(own) => {
                let own = (own.show)(owns).unwrap_or_else(Element::empty);
                // Its controls are dimmed with their reason in a tip only.
                let own = if self.keys().iter().any(|key| store.is_fixed(*key)) {
                    col![own, text(t!("fixed")).caption()].spacing(Space::Tight)
                } else {
                    own
                };
                return match &self.label {
                    None => self.placed(own),
                    Some(label) => labeled_at_the_top(label, own),
                };
            }
            Kind::Flags { flags, switch } => {
                let why = |key| self.why_not(key, store);
                shown_flags(flags, *switch, store, why, self.spoken.as_ref())
            }
            Kind::Choice { key, of, look, by_hand, unset } => {
                let now = match (store.value(*key), unset) {
                    (Value::Null, Some(counts)) => counts().to_owned(),
                    (value, _) => word_of(&value),
                };
                let mut of: Vec<(&str, Text)> = of.clone();
                if let Some(words) = by_hand
                    && !of.iter().any(|(word, _)| *word == now)
                {
                    of.push((&now, words(&now)));
                }
                self.shown_choice(*key, &now, &of, *look, why.as_ref())
            }
            Kind::Faces { key, of, built } => {
                self.shown_faces(*key, of, *built, store, why.as_ref())
            }
            Kind::Words(flags) => shown_words(flags, store, |key| self.why_not(key, store)),
            Kind::Slider(slide) => slide.shown(store, why.as_ref()),
        };
        // A key that is fixed says so under its control, not only in the
        // tip of what is dimmed.
        let fixed = self.keys().iter().any(|key| store.is_fixed(*key));
        let some = self.dimmed_some.and_then(|(_, why)| why(store));
        let why = why.filter(|_| !self.unsaid);
        let said = if fixed { Some(t!("fixed")) } else { why.or(some) };
        let beside = |label: Option<&Text>, control| {
            if self.bare { control } else { labeled(label, control) }
        };
        let row = beside(self.label.as_ref(), control);
        match said {
            // On a line of its own, so that the label stays in line with
            // the control.
            Some(why) => {
                col![row, beside(None, text(why).caption().into_element())].spacing(Space::Tight)
            }
            None => row,
        }
    }

    /// Why the box of `key` is dimmed, if it is.
    fn why_not(&self, key: Key, store: &Store) -> Option<Text> {
        let some = self.dimmed_some.filter(|(keys, _)| keys.contains(&key));
        let all = self.dimmed.and_then(|why| why(store));
        all.or_else(|| some.and_then(|(_, why)| why(store)))
    }

    /// `element` where the row puts its note or link.
    fn placed(&self, element: Element<WindowCommand>) -> Element<WindowCommand> {
        if self.beside { labeled(None, element) } else { element }
    }

    fn shown_choice(
        &self,
        key: Key,
        now: &str,
        of: &[(&str, Text)],
        look: Choose,
        why: Option<&Text>,
    ) -> Element<WindowCommand> {
        let label = self.label.clone().unwrap_or_else(|| Text::verbatim(""));
        let words = |word: &String| {
            let its = of.iter().find(|(its, _)| its == word);
            its.map_or_else(|| Text::data(word), |(_, words)| words.clone())
        };
        let make = set(key, label, why, false);
        let choice = dukui::choice(now.to_owned(), move |value: String| make(key.value_of(&value)))
            .of(of.iter().map(|(word, _)| (*word).to_owned()))
            .label(words);
        let choice = match look {
            Choose::Across => choice.radio_row().id(key.name()),
            Choose::Box => choice.combo().id(key.name()).width(Length::Fixed(COMBO)),
        };
        spoken_as(choice, self.spoken.as_ref())
    }

    fn shown_faces(
        &self,
        key: Key,
        of: &[(&'static str, Text, Sample)],
        built: Option<&'static str>,
        store: &Store,
        why: Option<&Text>,
    ) -> Element<WindowCommand> {
        let label = self.label.clone().unwrap_or_else(|| Text::verbatim(""));
        let value = store.value(key);
        let value = built.filter(|_| value.is_null()).map_or(value, Value::from);
        let value = value.as_str().unwrap_or_default().to_owned();
        let its = |word: &str| of.iter().find(|(its, ..)| *its == word);
        let words = |word: &String| {
            its(word).map_or_else(|| Text::data(word), |(_, words, _)| words.clone())
        };
        let chosen = value.clone();
        let make = set(key, label, why, false);
        dukui::choice(value, move |value: String| make(value.into()))
            .of(of.iter().map(|(word, ..)| (*word).to_owned()))
            .label(words)
            .describe(|_| Text::verbatim(""))
            .drawn(|word| match its(word) {
                Some((_, name, sample)) => sample.drawn(name.clone(), *word == chosen),
                None => Element::empty(),
            })
            .id(key.name())
    }
}

/// `control` beside its `label`, or where it would be beside one.
pub(crate) fn labeled<C: Commands>(label: Option<&Text>, control: Element<C>) -> Element<C> {
    let label = match label {
        Some(label) => text(label.clone()).into_element(),
        None => Element::empty(),
    };
    row![label.width(Length::Fixed(LABELS)), col![control].width(Length::Fill)]
        .spacing(BETWEEN)
        .align(Align::Center)
}

/// `own` beside its `label`, which stands in line with the first of what
/// may be several lines.
fn labeled_at_the_top(label: &Text, own: Element<WindowCommand>) -> Element<WindowCommand> {
    let label = row![text(label.clone())].align(Align::Center).min_height(TARGET);
    let own = col![row![own].align(Align::Center).min_height(TARGET)].width(Length::Fill);
    row![label.width(Length::Fixed(LABELS)), own].spacing(BETWEEN).align(Align::Start)
}

/// Makes the command that gives `key` a value, from a control that is
/// called `label` and dimmed for the reason `why`.
fn set(
    key: Key,
    label: Text,
    why: Option<&Text>,
    percent: bool,
) -> impl Fn(Value) -> WindowCommand + use<> {
    let dimmed = why.cloned();
    move |value| {
        let (label, dimmed) = (label.clone(), dimmed.clone());
        let changes = Changes { key, label, dimmed, value, percent, mirror: None };
        WindowCommand::Store(StoreCommand::Set(changes))
    }
}

/// `command` for a slider whose numbers are taken from `sum`.
fn mirrored(command: WindowCommand, sum: u32) -> WindowCommand {
    match command {
        WindowCommand::Store(StoreCommand::Set(changes)) => {
            WindowCommand::Store(StoreCommand::Set(Changes { mirror: Some(sum), ..changes }))
        }
        other => other,
    }
}

fn shown_flags(
    flags: &[(Key, Text)],
    switch: bool,
    store: &Store,
    why: impl Fn(Key) -> Option<Text>,
    spoken: Option<&Text>,
) -> Element<WindowCommand> {
    let flags = flags.iter().map(|(key, words)| {
        let make = set(*key, words.clone(), why(*key).as_ref(), false);
        let flag = toggle(store.is_on(*key), move |on| make(on.into()));
        let flag = if switch { flag.switch().id(key.name()) } else { flag.id(key.name()) };
        spoken_as(flag.key(key.name()).min_height(TARGET), spoken)
    });
    wrap(flags).spacing(Space::Unrelated)
}

/// `element`, called `name` by a screen reader if it is given.
fn spoken_as(element: Element<WindowCommand>, name: Option<&Text>) -> Element<WindowCommand> {
    match name {
        Some(name) => element.accessible_name(name.clone()),
        None => element,
    }
}

fn shown_words(
    flags: &[(Key, Text, &'static str, &'static str)],
    store: &Store,
    why: impl Fn(Key) -> Option<Text>,
) -> Element<WindowCommand> {
    let flags = flags.iter().map(|(key, words, on, off)| {
        let changes = Changes {
            key: *key,
            label: words.clone(),
            dimmed: why(*key),
            value: Value::Null,
            percent: false,
            mirror: None,
        };
        let words = [*on, *off];
        let flag = toggle(store.value(*key) == *on, move |ticked| {
            WindowCommand::Store(StoreCommand::Tick(changes.clone(), words, ticked))
        });
        flag.id(key.name()).key(key.name()).min_height(TARGET)
    });
    wrap(flags).spacing(Space::Unrelated)
}

/// What a slider's thumb and the field beside it say of `value`: more where
/// it is as `built`.
fn said(value: Text, built: bool) -> Text {
    if built { t!("as-built", value = value) } else { value }
}

/// How many digits after the point tell values `step` apart.
fn places(step: f64) -> u32 {
    let whole = |places: &i32| {
        let moved = step * 10_f64.powi(*places);
        (moved - moved.round()).abs() < 1e-9
    };
    (0..4).find(whole).unwrap_or(4) as u32
}

impl Slide {
    fn shown(&self, store: &Store, why: Option<&Text>) -> Element<WindowCommand> {
        let (track, field) = match &self.takes {
            None => return Element::empty(),
            Some(Span::Whole(range, step)) => self.whole(store, why, range, *step),
            Some(Span::Number(range, step)) => self.number(store, why, range, *step),
        };
        let track = track.id(self.key.name());
        // A slider that has its field already is one element.
        let Some(field) = field else { return track.max_width(TRACK + 10.0 + NUMBER) };
        let track = track.width(Length::Fill);
        // The field is named as the slider is: this tells the two apart.
        let field = field.description(t!("type-number"));
        row![track, field.width(Length::Fixed(NUMBER))]
            .spacing(10.0)
            .align(Align::Center)
            .max_width(TRACK + 10.0 + NUMBER)
    }

    /// The slider and the field of a key that takes a whole number.
    fn whole(
        &self,
        store: &Store,
        why: Option<&Text>,
        range: &RangeInclusive<u32>,
        step: u32,
    ) -> (Element<WindowCommand>, Option<Element<WindowCommand>>) {
        let make = || set(self.key, self.label.clone(), why, self.shows == Shows::Percent);
        let whole = |value: &Value| {
            let value = value.as_u64().and_then(|value| u32::try_from(value).ok());
            value.unwrap_or(*range.start()).clamp(*range.start(), *range.end())
        };
        let (value, built) = (whole(&store.value(self.key)), whole(&store.built(self.key)));
        let (set, shows) = (make(), self.shows);
        // The track of a slider that goes backwards holds the mirror of the
        // value.
        let (ends, backwards) = (range.start() + range.end(), self.backwards);
        let turned = move |value: u32| if backwards { ends - value } else { value };
        let make_of = move |value: u32| {
            let command = set(turned(value).into());
            if backwards { mirrored(command, ends) } else { command }
        };
        let track = dukui::slider(turned(value), make_of)
            .range(range.clone())
            .step(step)
            .page(5 * step)
            .mark(turned(built))
            .said(move |value| {
                let value = turned(value);
                said(shows.words(value), value == built)
            });
        // A plain number that is what its field holds takes the slider's own.
        if shows == Shows::Number && !backwards {
            return (self.ended(track.field(), dukui::Slider::ends), None);
        }
        let set = make();
        let field = if shows == Shows::Seconds {
            let of = |value: u32| f64::from(value) / 1000.0;
            let range = of(*range.start())..=of(*range.end());
            let places = places(of(value)).min(2);
            number_field(of(value), move |value: f64| set(((value * 1000.0).round() as u32).into()))
                .format(NumberFormat::decimal(places).range(range).step(of(step)))
                .text_align(TextAlign::End)
                .unit(t!("unit-seconds"))
                .into_element()
        } else if shows == Shows::Percent {
            let of = |value: u32| f64::from(value) / 100.0;
            let range = of(*range.start())..=of(*range.end());
            number_field(of(value), move |value: f64| set(hundredths(value)))
                .format(NumberFormat::percent().range(range).step(0.01))
                .text_align(TextAlign::End)
                .unit(t!("unit-percent"))
                .into_element()
        } else {
            let field = number_field(value, move |value: u32| set(value.into()))
                .format(NumberFormat::integer().range(range.clone()).step(step))
                .text_align(TextAlign::End);
            match shows {
                Shows::ASecond => field.unit(t!("unit-a-second")).into_element(),
                _ => field.into_element(),
            }
        };
        (self.ended(track, dukui::Slider::ends), Some(field))
    }

    /// The slider and the field of a key that takes any number.
    fn number(
        &self,
        store: &Store,
        why: Option<&Text>,
        range: &RangeInclusive<f64>,
        step: f64,
    ) -> (Element<WindowCommand>, Option<Element<WindowCommand>>) {
        let make = || set(self.key, self.label.clone(), why, self.shows == Shows::Percent);
        let number = |value: &Value| {
            value.as_f64().unwrap_or(*range.start()).clamp(*range.start(), *range.end())
        };
        let (value, built) = (number(&store.value(self.key)), number(&store.built(self.key)));
        let set = make();
        let track = dukui::slider(value, move |value: f64| set(rounded(value)))
            .range(range.clone())
            .step(step)
            .page(5.0 * step)
            .mark(built)
            .said(move |value| {
                let near = (value - built).abs() < step / 100.0;
                said(t!("number", value = value), near)
            });
        let set = make();
        // "0" and not "0.0", as the slider's thumb says it.
        let format = NumberFormat::decimal(places(value).min(places(step)));
        let format = format.range(range.clone()).step(step);
        let field = number_field(value, move |value: f64| set(rounded(value)))
            .format(format)
            .text_align(TextAlign::End);
        (self.ended(track, dukui::Slider::ends), Some(field.into_element()))
    }

    /// `track` with the words at its ends, which `ends` puts there.
    fn ended<S: IntoElement<WindowCommand>>(
        &self,
        track: S,
        ends: fn(S, Text, Text) -> S,
    ) -> Element<WindowCommand> {
        match self.ends.clone() {
            Some((low, high)) => ends(track, low, high).into_element(),
            None => track.into_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_as_many_digits_as_tell_its_steps_apart() {
        assert_eq!([1.0, 0.5, 0.1, 0.25, 0.05].map(places), [0, 1, 1, 2, 2]);
    }
}
