// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What two people made of one text, brought together.
//!
//! [`Merge::new`] lays the three texts side by side (`regions`), as Git does,
//! and leaves a *place* wherever both changed the same lines or neighboring
//! ones. Rules then fill places in: those that hold shared lines (`alike`),
//! those where one side changed only spaces (`spaces`), and those that join by
//! lines or words (`join`), but for joined ones that are a guess (`doubt`).
//! [`Merge::use_structure`] adds the rules that need a grammar (`structure`),
//! and has the result read by it (`proof`). What is left is for the person to
//! answer, who may also make a place of a region that has none (`made`).

mod alike;
mod doubt;
mod join;
mod key;
mod list;
mod made;
mod operators;
mod proof;
mod regions;
mod spaces;
mod structure;
mod texts;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

pub use key::carry;
pub use proof::Proof;
pub use structure::{List, Structure, Structures};

use crate::compare::exact_changes;
use join::Joined;
use texts::Texts;

/// One of the three texts of a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// What was before, which both sides began with.
    Base,
    /// The one side.
    One,
    /// The other side.
    Other,
}

/// The lines that belong together in the three texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranges {
    /// The lines of the text before.
    pub base: Range<u32>,
    /// The lines of the one side.
    pub one: Range<u32>,
    /// The lines of the other side.
    pub other: Range<u32>,
}

impl Ranges {
    /// The lines of one text.
    #[must_use]
    pub fn of(&self, side: Side) -> Range<u32> {
        match side {
            Side::Base => self.base.clone(),
            Side::One => self.one.clone(),
            Side::Other => self.other.clone(),
        }
    }
}

/// What happened to the lines of a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// All three texts have the same lines.
    Same,
    /// Only the one side changed them, and its lines are taken.
    One,
    /// Only the other side changed them, and its lines are taken.
    Other,
    /// Both changed them, to the same.
    Alike,
    /// Both changed them, and Git would ask: the place with this number.
    Place(usize),
}

/// A stretch of the three texts. The regions of a merge cover them whole, in
/// order, and there is always one: that of three empty texts is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// What happened there.
    pub kind: Kind,
    /// Which lines it is made of.
    pub lines: Ranges,
}

/// A way to settle a place without the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// Both sides made the same change, which is taken once.
    SameChange,
    /// One side changed only spaces, tabs or the ends of lines: the other
    /// side's text is taken in that side's style.
    OnlySpaces,
    /// The sides changed neighboring lines, none of them the same. Also what
    /// one side alone changed beside lines that both changed alike.
    Neighbors,
    /// The sides changed different words of one line.
    Words,
    /// Both sides added to a list whose order has no meaning.
    List,
    /// One side moved the lines and the other changed them: the change goes
    /// to the new place.
    Moved,
}

/// Which rules may fill places in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// [`Rule::SameChange`], also for a part of a larger place.
    pub same_change: bool,
    /// [`Rule::OnlySpaces`].
    pub only_spaces: bool,
    /// Whether the space at the start of a line may have a meaning, as in
    /// Python, YAML and a Makefile, or the language is not known. Then a place
    /// where it changed is to be looked over.
    pub leading_space_matters: bool,
    /// [`Rule::Neighbors`].
    pub neighbors: bool,
    /// [`Rule::Words`].
    pub words: bool,
    /// [`Rule::List`], which needs [`Merge::use_structure`].
    pub lists: bool,
    /// [`Rule::Moved`], which needs [`Merge::use_structure`].
    pub moved: bool,
}

impl Rules {
    /// No rule: the merge is Git's.
    pub const NONE: Self = Self {
        same_change: false,
        only_spaces: false,
        leading_space_matters: true,
        neighbors: false,
        words: false,
        lists: false,
        moved: false,
    };

    /// Every rule, for a text whose language is not known.
    pub const ALL: Self = Self {
        same_change: true,
        only_spaces: true,
        leading_space_matters: true,
        neighbors: true,
        words: true,
        lists: true,
        moved: true,
    };
}

/// What the person wants at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The lines of the one side.
    One,
    /// The lines of the other side.
    Other,
    /// Both: word by word where the two changed different words of a line,
    /// else the lines of one below those of the other. Lines that both added
    /// are there once, where the rest of each side is whole without them.
    Both {
        /// Whether the one side's lines come first.
        one_first: bool,
    },
    /// Nothing.
    Neither,
    /// Single lines in the order they were chosen, each with its number in
    /// its side's lines of the place, counted from 0. So the answer means the
    /// same at another place with the same lines. A number that the place does
    /// not have is passed over.
    Lines(Vec<(Side, u32)>),
    /// A text of the person's own.
    Typed(Vec<u8>),
}

/// Where a place stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The person has to answer.
    Open,
    /// A rule filled it in.
    Filled {
        /// The rule.
        by: Rule,
        /// Whether the person should look at it, which [`Merge::accept`]
        /// ends.
        look_over: bool,
    },
    /// The person answered.
    Answered(Answer),
}

/// What the person should know of a place beside its state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// Joined, the words of both sides stand in one line with operators of
    /// different rank, as `a || b && c`, which were not together before. What
    /// belongs to what is the person's to say, by parentheses for example.
    MixedOperators {
        /// The one that binds less, `||` in `a || b && c`.
        looser: &'static str,
        /// The one that binds more, `&&` there.
        tighter: &'static str,
    },
}

/// Places are open, so that there is no result yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    /// How many.
    pub places: usize,
}

impl std::fmt::Display for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "places of the merge that are still open: {}", self.places)
    }
}

impl std::error::Error for Open {}

/// A merge's text before every place is settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSoFar {
    /// The text. An open place holds the lines from before.
    pub text: Vec<u8>,
    /// The bytes of the text that each region takes, in the regions' order.
    pub regions: Vec<Range<usize>>,
}

/// A place and how it is settled.
#[derive(Clone, Debug)]
struct Place {
    /// Its number among the regions.
    region: usize,
    state: State,
    /// What stands there while a rule fills it in, for a place that one did.
    filling: Option<Filling>,
    /// What happened in the region, for a place that the person made.
    made_of: Option<Kind>,
}

#[derive(Clone, Debug)]
struct Filling {
    by: Rule,
    text: Arc<[u8]>,
    /// For [`Rule::Moved`]: the region the lines moved to, and its text with
    /// the change in it.
    moved: Option<(usize, Arc<[u8]>)>,
}

/// A merge of three texts: what was before, and what two sides made of it.
/// With no rule on and no place answered it is the merge of Git, which takes
/// what one side alone changed, or both alike.
///
/// A clone shares the texts, so undoing is keeping the clone from before.
///
/// ```
/// use text_compare::{Answer, Merge, Rules};
///
/// let (base, one, other) = (b"a\nb\n", b"a\nmoon\n", b"a\ntide\n");
/// let mut merge = Merge::new(base, one, other, &Rules::ALL);
/// assert_eq!(merge.open(), 1);
/// merge.answer(0, Answer::Both { one_first: true });
/// assert_eq!(merge.result().unwrap(), b"a\nmoon\ntide\n");
/// ```
#[derive(Clone, Debug)]
pub struct Merge {
    texts: Arc<Texts>,
    regions: Arc<[Region]>,
    places: Vec<Place>,
}

impl Merge {
    /// Brings three texts together and lets the rules fill in what they can.
    /// [`Merge::use_structure`] goes on with those that need a grammar.
    #[must_use]
    pub fn new(base: &[u8], one: &[u8], other: &[u8], rules: &Rules) -> Self {
        let texts = Texts::new(base, one, other, rules.only_spaces);
        let changes = [Side::One, Side::Other].map(|side| {
            let (base, side) = (texts.of(Side::Base), texts.of(side));
            exact_changes(base.iter(0..base.len()), side.iter(0..side.len()))
        });
        let mut regions = Vec::new();
        let mut places = Vec::new();
        for region in regions::of(&texts, &changes) {
            if !matches!(region.kind, Kind::Place(_)) {
                regions.push(region);
                continue;
            }
            for (lines, settled) in settled(&texts, region.lines, *rules) {
                let (state, filling) = match settled {
                    Some(Settled { by, look_over, text }) => (
                        State::Filled { by, look_over },
                        Some(Filling { by, text: text.into(), moved: None }),
                    ),
                    None => (State::Open, None),
                };
                places.push(Place { region: regions.len(), state, filling, made_of: None });
                regions.push(Region { kind: Kind::Place(places.len() - 1), lines });
            }
        }
        if regions.is_empty() {
            regions.push(Region { kind: Kind::Same, lines: Ranges::default() });
        }
        Self { texts: Arc::new(texts), regions: regions.into(), places }
    }

    /// The regions, which cover the texts from start to end.
    #[must_use]
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// One of the three texts. It is the one given, but for the ends of its
    /// lines where [`Merge::line_ends_settled`], and for the mark at its start
    /// where [`Merge::mark_settled`].
    #[must_use]
    pub fn text(&self, side: Side) -> &[u8] {
        self.texts.of(side).all()
    }

    /// Lines of one of the three texts.
    ///
    /// # Panics
    ///
    /// If the text has no such lines.
    #[must_use]
    pub fn lines(&self, side: Side, lines: Range<u32>) -> &[u8] {
        self.texts.of(side).text(lines)
    }

    /// Whether one side changed how every line ends, as from `\n` to `\r\n`.
    /// [`Rule::OnlySpaces`] then gives all three texts that end before it
    /// compares them, as otherwise every line would be a place.
    #[must_use]
    pub fn line_ends_settled(&self) -> bool {
        self.texts.line_ends_settled
    }

    /// Whether one side put the mark of UTF-8 (a BOM) at the start of the text
    /// or took it away. [`Rule::OnlySpaces`] then does so in all three texts
    /// before it compares them, as otherwise the mark would stay with a line
    /// that is no longer the first.
    #[must_use]
    pub fn mark_settled(&self) -> bool {
        self.texts.mark_settled
    }

    /// How many places there are, whatever their state.
    #[must_use]
    pub fn places(&self) -> usize {
        self.places.len()
    }

    /// The region of a place.
    ///
    /// # Panics
    ///
    /// As all that take a place: if the merge has none with this number.
    #[must_use]
    pub fn region_of(&self, place: usize) -> usize {
        self.places[place].region
    }

    /// Where a place stands.
    #[must_use]
    pub fn state(&self, place: usize) -> &State {
        &self.places[place].state
    }

    /// The region that a change was carried to, while [`Rule::Moved`] fills
    /// the place in.
    #[must_use]
    pub fn moved_to(&self, place: usize) -> Option<usize> {
        let place = &self.places[place];
        let filled = matches!(place.state, State::Filled { by: Rule::Moved, .. });
        let moved = place.filling.as_ref()?.moved.as_ref();
        moved.filter(|_| filled).map(|(region, _)| *region)
    }

    /// What the person should know of a place that is open, or that took both
    /// sides.
    #[must_use]
    pub fn warning(&self, place: usize) -> Option<Warning> {
        match self.state(place) {
            State::Open | State::Answered(Answer::Both { .. }) => {
                let joining = join::join(&self.texts, self.lines_of(place))?;
                let (looser, tighter) = joining.mixed_operators?;
                Some(Warning::MixedOperators { looser, tighter })
            }
            _ => None,
        }
    }

    /// Settles a place as the person wants it, whatever stood there.
    pub fn answer(&mut self, place: usize, answer: Answer) {
        self.places[place].state = State::Answered(answer);
    }

    /// Puts back a state that [`Merge::state`] gave before, for undo: also
    /// that a rule filled the place in. One that never did leaves it open.
    pub fn put_back(&mut self, place: usize, state: State) {
        let Place { state: now, filling, .. } = &mut self.places[place];
        let held = filling.as_ref().map(|filling| filling.by);
        *now = match state {
            State::Filled { by, .. } if held != Some(by) => State::Open,
            state => state,
        };
    }

    /// Takes back what settled a place, a rule too: it is open again.
    pub fn clear(&mut self, place: usize) {
        self.places[place].state = State::Open;
    }

    /// The person looked over what a rule filled in, and it is right.
    pub fn accept(&mut self, place: usize) {
        if let State::Filled { look_over, .. } = &mut self.places[place].state {
            *look_over = false;
        }
    }

    /// How many places the person has to answer.
    #[must_use]
    pub fn open(&self) -> usize {
        self.places.iter().filter(|place| place.state == State::Open).count()
    }

    /// How many places were filled in and wait to be looked over. They are in
    /// the result: whether it may be used before that is the caller's to say.
    #[must_use]
    pub fn to_look_over(&self) -> usize {
        let waits = |place: &&Place| matches!(place.state, State::Filled { look_over: true, .. });
        self.places.iter().filter(waits).count()
    }

    /// The merged text.
    ///
    /// # Errors
    ///
    /// [`Open`] as long as a place is.
    pub fn result(&self) -> Result<Vec<u8>, Open> {
        match self.open() {
            0 => Ok(self.text_so_far().text),
            places => Err(Open { places }),
        }
    }

    /// The text as it stands, with what was before in the open places.
    #[must_use]
    pub fn text_so_far(&self) -> TextSoFar {
        let carried = self.carried();
        let mut joined = Joined::new(self.texts.line_end);
        let texts = (0..self.regions.len()).map(|region| match carried.get(&region) {
            Some(text) if !self.is_place(region) => Cow::Borrowed(*text),
            _ => self.own_text_of(region),
        });
        let regions = texts.map(|text| joined.push(&text)).collect();
        TextSoFar { text: joined.text, regions }
    }

    /// What one region puts into the text as it stands, for who keeps that
    /// text and changes it where an answer does. A last line without an end
    /// gets one in the text when something comes below it
    /// ([`Merge::line_end`]), and has none here.
    ///
    /// # Panics
    ///
    /// If the merge has no such region.
    #[must_use]
    pub fn text_of_region(&self, region: usize) -> Cow<'_, [u8]> {
        if !self.is_place(region)
            && let Some(text) = self.carried().remove(&region)
        {
            return Cow::Borrowed(text);
        }
        self.own_text_of(region)
    }

    /// The end for a line that has none and gets one below it.
    #[must_use]
    pub fn line_end(&self) -> &'static [u8] {
        self.texts.line_end
    }

    /// The regions that a change was carried to, with what it makes of them.
    fn carried(&self) -> BTreeMap<usize, &[u8]> {
        let filled = (0..self.places.len()).filter(|place| self.moved_to(*place).is_some());
        let moved = filled.filter_map(|place| self.places[place].filling.as_ref()?.moved.as_ref());
        moved.map(|(region, text)| (*region, &**text)).collect()
    }

    fn is_place(&self, region: usize) -> bool {
        matches!(self.regions[region].kind, Kind::Place(_))
    }

    /// What a region puts into the text, but for what was carried to it.
    fn own_text_of(&self, region: usize) -> Cow<'_, [u8]> {
        let Region { kind, lines } = &self.regions[region];
        let side = match kind {
            Kind::Same | Kind::One | Kind::Alike => Side::One,
            Kind::Other => Side::Other,
            Kind::Place(place) => return self.text_of(*place),
        };
        Cow::Borrowed(self.lines(side, lines.of(side)))
    }

    fn lines_of(&self, place: usize) -> &Ranges {
        &self.regions[self.places[place].region].lines
    }

    fn text_of(&self, place: usize) -> Cow<'_, [u8]> {
        let lines = self.lines_of(place);
        let Place { state, filling, .. } = &self.places[place];
        match (state, filling) {
            (State::Filled { .. }, Some(filling)) => Cow::Borrowed(&filling.text),
            (State::Answered(answer), _) => self.text_by(lines, answer),
            _ => Cow::Borrowed(self.lines(Side::Base, lines.base.clone())),
        }
    }

    /// What an answer puts into a place with these lines.
    fn text_by<'a>(&'a self, lines: &Ranges, answer: &'a Answer) -> Cow<'a, [u8]> {
        match answer {
            Answer::One => Cow::Borrowed(self.lines(Side::One, lines.one.clone())),
            Answer::Other => Cow::Borrowed(self.lines(Side::Other, lines.other.clone())),
            Answer::Both { one_first } => Cow::Owned(join::both(&self.texts, lines, *one_first)),
            Answer::Neither => Cow::default(),
            Answer::Lines(chosen) => {
                let mut joined = Joined::new(self.texts.line_end);
                for (side, line) in chosen {
                    let range = lines.of(*side);
                    if let Some(line) = range.clone().nth(*line as usize) {
                        joined.push(self.lines(*side, line..line + 1));
                    }
                }
                Cow::Owned(join::with_one_mark(&self.texts, lines, joined.text))
            }
            Answer::Typed(text) => Cow::Borrowed(text),
        }
    }
}

/// How a rule settles a place, and with what text.
struct Settled {
    by: Rule,
    look_over: bool,
    text: Vec<u8>,
}

/// The places that the rules make of one of Git's, in order.
fn settled(texts: &Texts, lines: Ranges, rules: Rules) -> Vec<(Ranges, Option<Settled>)> {
    let parts = if rules.same_change { alike::split(texts, &lines) } else { None };
    let Some(parts) = parts else {
        let settled = filled(texts, &lines, rules);
        return vec![(lines, settled)];
    };
    parts
        .into_iter()
        .map(|(shared, lines)| {
            if shared {
                let text = texts.of(Side::One).text(lines.one.clone()).to_vec();
                (lines, filled_by(Rule::SameChange, false, text))
            } else {
                let settled = filled(texts, &lines, rules);
                (lines, settled)
            }
        })
        .collect()
}

fn filled_by(by: Rule, look_over: bool, text: Vec<u8>) -> Option<Settled> {
    Some(Settled { by, look_over, text })
}

fn filled(texts: &Texts, lines: &Ranges, rules: Rules) -> Option<Settled> {
    if rules.only_spaces
        && let Some((text, leading)) = spaces::fill(texts, lines)
    {
        return filled_by(Rule::OnlySpaces, leading && rules.leading_space_matters, text);
    }
    let joining = join::join(texts, lines)?;
    let allowed = (rules.words || !joining.words)
        && (rules.neighbors || !joining.neighbors)
        && (rules.same_change || !joining.alike)
        && joining.mixed_operators.is_none()
        && !doubt::is_doubtful(texts, lines, &joining);
    if !allowed {
        return None;
    }
    match (joining.words, joining.neighbors) {
        (true, _) => filled_by(Rule::Words, true, joining.text),
        (false, true) => filled_by(Rule::Neighbors, true, joining.text),
        (false, false) => filled_by(Rule::SameChange, false, joining.text),
    }
}
