// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card says of a command (sections 8.1 and 9.2 of the design): the
//! sentence, a line for each argument it does not place, what the command
//! acts on, and the names of the items it is about, all from the app's
//! state as it is.
//!
//! A card is made twice for a client's change, when it shows and at the
//! person's yes, and the command runs only if both read the same, so
//! nothing here may depend on anything but the state, the arguments, the
//! person's language and the day. When a yes is met with a new card for
//! no visible change, look for an `acts_on` that adds something that
//! differs from one call to the next.
//!
//! A client chooses the arguments, so a card is made to hold them: what one
//! of them takes leaves room for the label and the start of each other, a
//! list ends with how many more there are, and a command whose card has no
//! room for that is refused. What is not shown is in the digest whole.
//!
//! `tree.rs` reads the arguments with what each is, and `i18n/pieces.rs`
//! cuts a message into its words and its values.

mod tree;

#[cfg(test)]
pub(super) mod tests;

use std::cell::LazyCell;
use std::rc::Rc;

use dukui_actions_protocol::{Digest, Item, Line, Piece, Shown, Stricter};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

pub(crate) use tree::{Node, Treed};

use crate::command::{AnyCommand, label_message};
use crate::folder::Entry;
use crate::format;
use crate::i18n::Translations;
use crate::i18n::pieces::{self, Pieced, Raw, Var};
use crate::ids::{Address, ModelId};
use crate::runtime::Runtime;
use crate::text::{Arg, Parts};
use crate::time::{Date, DateTime, Time};
use crate::{AdministratorPlan, DesktopAct, FileRef, Text};

/// The most bytes of one value on a card, as windowd's cards take.
const VALUE_MOST: usize = consent::VALUE_MOST;

/// The most bytes of a label, a name or an ID.
const NAME_MOST: usize = consent::NAME_MOST;

/// The most pieces of a sentence, lines and items of a card.
const PARTS_MOST: usize = consent::PARTS_MOST;

/// The most bytes of all the values of a card together: half of a card's
/// file, so that the rest of it and the escapes of its JSON fit.
const WHOLE_MOST: usize = consent::CARD_MOST / 2;

/// What naming an ID costs, for which every model of the app may be asked,
/// beside any other single value.
const NAMING: usize = 16;

/// What reading the arguments of one card costs at most: as many IDs as a
/// card has items, or some thousand plain values, more than a person looks
/// through. It is read on the UI thread, in one piece.
const READING_MOST: usize = PARTS_MOST * NAMING;

/// The milliseconds of a day.
const DAY: i64 = 86_400_000;

/// What a command will read besides its arguments, as
/// [`Component::acts_on`](crate::Component::acts_on) adds it: each part is
/// a line of the card under its label, and the command runs at the
/// person's yes only if the same is added then.
///
/// A card has 64 lines for these and the arguments together, and a command
/// that needs more is refused with nobody asked. So a list is one part, and
/// not one for each of its items.
pub struct ActsOn {
    words: Words,
    lines: Vec<(String, String)>,
    /// How many parts were added.
    parts: usize,
    /// The arguments that have no line of their own.
    instead_of: Vec<&'static str>,
    /// How much stricter than its marks say this one is to be asked about.
    stricter: Option<Stricter>,
    /// What the desktop is to do.
    acts: Vec<DesktopAct>,
    /// What an administrator is asked to allow in the card's place.
    plan: Option<AdministratorPlan>,
    /// Of each part whole, whether or not its line fits the card.
    hash: Sha256,
}

#[expect(clippy::needless_pass_by_value, reason = "an app hands each label over, as any text")]
impl ActsOn {
    pub(crate) fn new() -> ActsOn {
        ActsOn {
            words: Words::current(),
            lines: Vec::new(),
            parts: 0,
            instead_of: Vec::new(),
            stricter: None,
            acts: Vec::new(),
            plan: None,
            hash: Sha256::new(),
        }
    }

    /// Whether nothing was added.
    #[cfg(feature = "testing")]
    pub(crate) fn is_empty(&self) -> bool {
        self.parts == 0
    }

    /// Adds `text` under `label`, such as a draft's subject.
    pub fn text(&mut self, label: Text, text: impl Into<Text>) {
        let value = self.words.format(&text.into());
        self.add(&label, &value, &[]);
    }

    /// Adds a file under `label`, which the card shows by its name, as
    /// [`format::file_name`] has it. Another file of the same name is not the
    /// same.
    pub fn file(&mut self, label: Text, file: &FileRef) {
        let identity = file.identity_text();
        self.add(&label, &format::file_name(&file.name()), identity.as_bytes());
    }

    /// Adds any other value under `label`, which the card shows as its
    /// JSON.
    pub fn data(&mut self, label: Text, value: &(impl Serialize + ?Sized)) {
        // Through a value, whose maps are in the order of their keys, so
        // that a `HashMap` reads the same each time.
        let json = serde_json::to_value(value).map(|value| value.to_string());
        let json = json.unwrap_or_else(|why| {
            crate::log::bug(format_args!("`acts_on` added a value that is no JSON: {why}"));
            self.words.format(&Text::message("dukui-card-unreadable"))
        });
        self.add(&label, &json, &[]);
    }

    /// Has the card leave out the argument named `argument`, because what is
    /// added shows what comes of it, as the lines before and after a change
    /// show the passages it replaces. The person's yes is held to it all
    /// the same.
    pub fn instead_of(&mut self, argument: &'static str) {
        self.instead_of.push(argument);
    }

    /// Has the person asked about this command as strictly as `stricter`
    /// says at the least, because of the values it is given, as a volume so
    /// low that nobody hears the screen reader. What the command's marks
    /// say stays the least there is: this can only add to it, and the
    /// strictest that was said counts.
    pub fn stricter(&mut self, stricter: Stricter) {
        self.stricter = self.stricter.max(Some(stricter));
    }

    /// Has the window server do `act` for the command, after those said
    /// before: the card says it in the window server's own words, and the
    /// command runs with a serial for all of them
    /// ([`Cx::may_act`](crate::Cx::may_act)). The desktop's own app alone
    /// has acts. The service ends the connection of any other that says one.
    pub fn act(&mut self, act: DesktopAct) {
        self.acts.push(act);
    }

    /// Has the system's trusted prompt ask an administrator to let `plan` be
    /// done, in the place of the card that an AI client's call would have: two
    /// questions about one change teach people to press through the first. The
    /// plan is all that the command changes.
    ///
    /// For a client's call the prompt is asked before the command runs, and
    /// after a no the command never does. After a yes the plan is done
    /// already, and [`Cx::as_administrator`](crate::Cx::as_administrator) of
    /// this plan answers so at once, so the command is written once for a
    /// client and for the person's press. Any other plan is refused in it.
    ///
    /// By then nothing may be left to change, so neither `command_state` nor
    /// `acts_on` is asked again, and `run` no longer reads how it was before:
    /// an app that lists what was changed from what keeps that as it says the
    /// plan here.
    ///
    /// The command names
    /// [`uses::SYSTEM_ELEVATE`](crate::command::uses::SYSTEM_ELEVATE) in its
    /// `uses`, or it is refused to clients. Only the programs of the system's
    /// image have work of an administrator's done: a client of any other app
    /// has a card first, and then hears that the app cannot change this.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # use dukui::command::uses;
    /// # use dukui::{ActsOn, AdministratorPlan, NotAdministered};
    /// # struct Clock;
    /// #[derive(Commands)]
    /// enum ClockCommand {
    ///     /// Has the computer use the time of `zone`.
    ///     #[command(uses(uses::SYSTEM_ELEVATE))]
    ///     Use { zone: String },
    ///     #[command(internal)]
    ///     Came(Result<(), NotAdministered>),
    /// }
    ///
    /// fn plan(zone: &str) -> AdministratorPlan {
    ///     AdministratorPlan::setting("time.zone", zone)
    /// }
    ///
    /// impl Component for Clock {
    ///     type Command = ClockCommand;
    /// #   fn view(&self) -> Element<ClockCommand> { Element::empty() }
    ///
    ///     fn acts_on(&self, command: &ClockCommand, on: &mut ActsOn) {
    ///         if let ClockCommand::Use { zone } = command {
    ///             on.administrator(plan(zone));
    ///         }
    ///     }
    ///
    ///     fn run(&mut self, command: ClockCommand, cx: &mut Cx<Self>) {
    ///         if let ClockCommand::Use { zone } = command {
    ///             cx.as_administrator(plan(&zone), ClockCommand::Came);
    ///         }
    ///     }
    /// }
    /// ```
    pub fn administrator(&mut self, plan: AdministratorPlan) {
        self.plan = Some(plan);
    }

    /// Whether the command needs a serial or an administrator's yes, or is to
    /// be asked about more strictly than its marks say, so that the service is
    /// told before it runs.
    pub(crate) fn is_told_first(&self) -> bool {
        self.stricter.is_some() || !self.acts.is_empty() || self.plan.is_some()
    }

    /// What an administrator is asked to allow in the card's place.
    pub(crate) fn plan(&self) -> Option<&AdministratorPlan> {
        self.plan.as_ref()
    }

    /// How strictly the person is to be asked, when that is more than the
    /// marks say.
    pub(crate) fn how_strict(&self) -> Option<Stricter> {
        self.stricter
    }

    fn add(&mut self, label: &Text, value: &str, besides: &[u8]) {
        let label = self.words.format(label);
        for part in [label.as_bytes(), value.as_bytes(), besides] {
            self.hash.update((part.len() as u64).to_le_bytes());
            self.hash.update(part);
        }
        self.parts += 1;
        // One more than a card holds, so that no card is made of them.
        if self.lines.len() <= PARTS_MOST {
            self.lines.push((label, cut_at(value, VALUE_MOST)));
        }
    }
}

impl std::fmt::Debug for ActsOn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActsOn").field("parts", &self.parts).finish_non_exhaustive()
    }
}

/// The translations a card's words are made with.
#[derive(Clone)]
pub(crate) struct Words {
    person: Rc<Translations>,
    /// The app's English, for a message that the person's languages lack
    /// and that carries none of its own. It is read for the first that
    /// needs it: a test makes these for each command.
    english: Rc<English>,
}

type English = LazyCell<Translations, Box<dyn FnOnce() -> Translations>>;

impl Words {
    pub(crate) fn current() -> Words {
        let (person, catalog) = pieces::current();
        let english = move || Translations::new(&["en-US"], &catalog);
        Words { person, english: Rc::new(LazyCell::new(Box::new(english))) }
    }

    /// The message `id`, or its attribute, filled with `vars`.
    pub(crate) fn pieces(
        &self,
        id: &str,
        english: Option<&'static str>,
        attribute: Option<&str>,
        vars: &[Var],
    ) -> Option<Pieced> {
        self.person
            .pieces(id, english, attribute, vars)
            .or_else(|| self.english.pieces(id, english, attribute, vars))
    }

    /// `text` as the person reads it, or none for a message that no
    /// language has.
    fn found(&self, text: &Text) -> Option<String> {
        match text.parts() {
            Parts::Words(words) => Some(words.to_owned()),
            Parts::Message { id, english, args } => {
                let vars = self.vars_of(args);
                self.pieces(id, english, None, &vars).map(|pieced| pieced.text())
            }
        }
    }

    /// `text` as the person reads it.
    pub(crate) fn format(&self, text: &Text) -> String {
        self.found(text).unwrap_or_else(|| text.untranslated().into_owned())
    }

    fn vars_of(&self, args: &[(std::borrow::Cow<'static, str>, Arg)]) -> Vec<Var> {
        args.iter()
            .map(|(name, arg)| {
                let (raw, shown) = match arg {
                    Arg::Text(text) => {
                        let shown = self.format(text);
                        (Raw::Text(shown.clone()), shown)
                    }
                    Arg::Integer(number) => {
                        (Raw::Integer(*number), self.number(Arg::Integer(*number)))
                    }
                    Arg::Number(number) => {
                        (Raw::Number(*number), self.number(Arg::Number(*number)))
                    }
                };
                Var { name: name.to_string(), raw, shown }
            })
            .collect()
    }

    /// A number as the person's language writes it.
    fn number(&self, number: Arg) -> String {
        let text = Text::message("dukui-card-number").arg("number", number);
        pieces::without_isolates(&self.person.format(&text))
    }

    /// The words at the end of a list that say that `count` more are not
    /// shown.
    fn left_out(&self, count: usize) -> String {
        self.format(&Text::message("dukui-card-left-out").arg("count", count))
    }

    /// The sentence that `text` is, its arguments as values apart from its
    /// words.
    fn sentence(&self, text: &Text) -> Vec<Piece> {
        match text.parts() {
            Parts::Words(words) if text.is_data() => vec![Piece::Name(words.to_owned())],
            Parts::Words(words) => vec![Piece::Words(words.to_owned())],
            Parts::Message { id, english, args } => {
                let vars = self.vars_of(args);
                self.pieces(id, english, None, &vars)
                    .map_or_else(|| vec![Piece::Words(id.to_owned())], |pieced| pieced.pieces)
            }
        }
    }
}

/// One argument as a card reads it.
pub(crate) struct Argument {
    name: String,
    /// The variables a message reads it by.
    pub(crate) vars: Vec<Var>,
    /// Its lines, when the sentence does not say it.
    said: Said,
    /// Whether a select's variant can say it: what the select chooses on is
    /// then no text of a client's.
    chooses: bool,
}

impl Argument {
    /// Whether the message `pieced` says it.
    fn is_in(&self, pieced: &Pieced) -> bool {
        pieced.placed.contains(&self.name) || self.chooses && pieced.chosen.contains(&self.name)
    }
}

/// A line of a card: its label and its value.
type Labeled = (String, String);

/// What the lines of a card say.
#[derive(Default)]
struct Said {
    /// A line for each single value, a record's fields among them.
    singles: Vec<Labeled>,
    /// The lists of records, after them.
    lists: Vec<Listed>,
}

/// A list of records.
struct Listed {
    label: String,
    /// The lines of each record that was read.
    records: Vec<Vec<Labeled>>,
    /// How many more there are.
    left: usize,
}

impl Said {
    fn add(&mut self, mut other: Said) {
        self.singles.append(&mut other.singles);
        self.lists.append(&mut other.lists);
    }

    /// Its lines, `room` at most, or none when a label has no place among
    /// them. What it leaves out goes into `unsaid`.
    fn lines(self, room: usize, words: &Words, unsaid: &mut Unsaid) -> Option<Vec<Labeled>> {
        let needs: Vec<usize> = self.lists.iter().map(Listed::len).collect();
        // A list that is cut has the start of its first record, and the line
        // that says how many more there are.
        let least = needs.iter().map(|need| (*need).min(2)).sum::<usize>();
        let room = room.checked_sub(self.singles.len()).filter(|room| least <= *room)?;
        let mut lines = self.singles;
        for (listed, room) in self.lists.into_iter().zip(shared(&needs, room)) {
            lines.extend(listed.lines(room, words, unsaid));
        }
        Some(lines)
    }
}

impl Listed {
    /// How many lines it has when none is left out.
    fn len(&self) -> usize {
        self.records.iter().map(Vec::len).sum::<usize>() + usize::from(self.left > 0)
    }

    fn lines(mut self, room: usize, words: &Words, unsaid: &mut Unsaid) -> Vec<Labeled> {
        if self.len() > room {
            let mut long = 0;
            let fits = |record: &&Vec<Labeled>| {
                long += record.len();
                long < room
            };
            let fit = self.records.iter().take_while(fits).count();
            let mut rest = self.records.split_off(fit);
            for (label, value) in rest.iter().flatten() {
                unsaid.add(label);
                unsaid.add(value);
            }
            self.left += rest.len();
            if fit == 0 {
                rest.truncate(1);
                rest.iter_mut().for_each(|first| first.truncate(room - 1));
                self.records = rest;
            }
        }
        let mut lines: Vec<Labeled> = self.records.into_iter().flatten().collect();
        if self.left > 0 {
            lines.push((self.label, words.left_out(self.left)));
        }
        lines
    }
}

/// What a card does not show, for its digest: a change of it asks again.
#[derive(Default)]
struct Unsaid {
    hash: Sha256,
    is_some: bool,
}

impl Unsaid {
    fn add(&mut self, text: &str) {
        self.hash.update((text.len() as u64).to_le_bytes());
        self.hash.update(text.as_bytes());
        self.is_some = true;
    }

    /// Cuts `texts`, each to as many bytes as it has beside it at most, so
    /// that a card holds them all.
    fn cut(&mut self, texts: Vec<(&mut String, usize)>) {
        let needs: Vec<usize> = texts.iter().map(|(text, most)| text.len().min(*most)).collect();
        for ((text, _), room) in texts.into_iter().zip(shared(&needs, WHOLE_MOST)) {
            if text.len() > room {
                self.add(text);
                *text = cut_at(text, room);
            }
        }
    }
}

/// `room` shared out among what has these `needs`: each gets what it needs,
/// or else no less than any other gets.
fn shared(needs: &[usize], mut room: usize) -> Vec<usize> {
    let mut by_need: Vec<usize> = (0..needs.len()).collect();
    by_need.sort_by_key(|&index| needs[index]);
    let mut rooms = vec![0; needs.len()];
    for (done, index) in by_need.into_iter().enumerate() {
        rooms[index] = needs[index].min(room / (needs.len() - done));
        room -= rooms[index];
    }
    rooms
}

/// What it costs to read `value` for a card, in plain values.
fn cost(value: &Node) -> usize {
    match value {
        Node::List(items) => items.iter().map(cost).sum::<usize>().max(1),
        Node::Record(fields) => fields.iter().map(|(_, value)| cost(value)).sum::<usize>().max(1),
        Node::Named(_, inner) => cost(inner).max(NAMING),
        _ => 1,
    }
}

/// What it costs to read each of `fields`.
fn costs(fields: &[(String, Node)]) -> Vec<usize> {
    fields.iter().map(|(_, value)| cost(value)).collect()
}

/// What reads the arguments of one card or log entry.
pub(crate) struct Reader<'r> {
    runtime: &'r mut Runtime,
    /// Where the command or the query runs, whose names come first.
    to: Address,
    pub(crate) words: Words,
    /// The items named so far.
    items: Vec<Item>,
    /// What of the arguments was not read.
    unsaid: Unsaid,
}

impl<'r> Reader<'r> {
    pub(crate) fn new(runtime: &'r mut Runtime, to: Address) -> Reader<'r> {
        let (words, unsaid) = (Words::current(), Unsaid::default());
        Reader { runtime, to, words, items: Vec::new(), unsaid }
    }

    /// The arguments `given`, by name: the label of each on its line is the
    /// attribute `.arg-<name>` of `source`, or else the name in sentence
    /// case.
    pub(crate) fn arguments(&mut self, source: &Entry, given: &[(String, Node)]) -> Vec<Argument> {
        let rooms = shared(&costs(given), READING_MOST);
        let read = given.iter().zip(rooms);
        read.map(|((name, value), room)| self.argument(source, name, value, room)).collect()
    }

    fn argument(&mut self, source: &Entry, name: &str, value: &Node, room: usize) -> Argument {
        let label = self.label(source, name);
        let mut said = Said::default();
        let shown = self.lines(source, &label, value, room, &mut said);
        let (raw, chooses) = Reader::raw(value, &shown);
        let mut vars = vec![Var { name: name.to_owned(), raw, shown }];
        if let Node::List(items) = value {
            let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
            let shown = self.words.number(Arg::Integer(count));
            vars.push(Var { name: format!("{name}-count"), raw: Raw::Integer(count), shown });
        }
        Argument { name: name.to_owned(), vars, said, chooses }
    }

    fn label(&self, source: &Entry, name: &str) -> String {
        let attribute = format!("arg-{name}");
        let given = self.words.pieces(&source.id, source.english, Some(&attribute), &[]);
        given.map_or_else(|| sentence_case(name), |pieced| pieced.text())
    }

    /// Adds the lines of `value` under `label`, and gives what a sentence
    /// that places it shows: as much of it as reading for `room` gives.
    fn lines(
        &mut self,
        source: &Entry,
        label: &str,
        value: &Node,
        room: usize,
        said: &mut Said,
    ) -> String {
        match value {
            Node::Record(fields) => self.record(fields, room, |reader, name, value, room| {
                let label = reader.label(source, name);
                let shown = reader.lines(source, &label, value, room, said);
                (label, shown)
            }),
            Node::List(items) if items.iter().any(|item| matches!(item, Node::Record(_))) => {
                let mut records = Vec::new();
                let shown = self.list(items, room, |reader, item, room| {
                    let mut record = Said::default();
                    let shown = reader.lines(source, label, item, room, &mut record);
                    records.extend(record.lines(usize::MAX, &reader.words, &mut reader.unsaid));
                    shown
                });
                let left = items.len() - records.len();
                said.lists.push(Listed { label: label.to_owned(), records, left });
                shown
            }
            _ => {
                let shown = self.shown(value, room);
                said.singles.push((label.to_owned(), shown.clone()));
                shown
            }
        }
    }

    /// A value that is no record, as a person reads it.
    fn shown(&mut self, value: &Node, room: usize) -> String {
        match value {
            Node::None => self.words.format(&Text::message("dukui-card-none")),
            Node::Bool(true) => self.words.format(&Text::message("dukui-card-yes")),
            Node::Bool(false) => self.words.format(&Text::message("dukui-card-no")),
            Node::Int(digits) | Node::Wide(digits) => digits
                .parse()
                .map_or_else(|_| digits.clone(), |number| self.words.number(Arg::Integer(number))),
            Node::Float(number) => self.words.number(Arg::Number(*number)),
            Node::Str(text) => text.clone(),
            Node::Choice { of, variant, label } => {
                let label = label.clone().unwrap_or_else(|| Entry::of(format!("{of}-{variant}")));
                let read = self.words.pieces(&label.id, label.english, None, &[]);
                read.map_or_else(|| sentence_case(variant), |pieced| pieced.text())
            }
            Node::Named(kind, inner) => self.named(kind, inner, room),
            Node::List(items) => self.list(items, room, Reader::shown),
            Node::Record(fields) => self.record(fields, room, |reader, name, value, room| {
                (sentence_case(name), reader.shown(value, room))
            }),
        }
    }

    /// The text of a record, of whose fields `read` gives the label and what
    /// is shown. Its type says how many there are, so each is read.
    fn record(
        &mut self,
        fields: &[(String, Node)],
        room: usize,
        mut read: impl FnMut(&mut Self, &str, &Node, usize) -> Labeled,
    ) -> String {
        let rooms = shared(&costs(fields), room);
        let fields = fields.iter().zip(rooms).map(|((name, value), room)| {
            let (label, shown) = read(self, name, value, room);
            format!("{label}: {shown}")
        });
        fields.collect::<Vec<_>>().join(", ")
    }

    /// The text of a list, whose items `read` reads one after the other
    /// while there is `room`. The digest has the rest.
    fn list(
        &mut self,
        items: &[Node],
        mut room: usize,
        mut read: impl FnMut(&mut Self, &Node, usize) -> String,
    ) -> String {
        let mut shown = Vec::new();
        for item in items {
            if room == 0 {
                break;
            }
            let takes = cost(item).min(room);
            shown.push(read(self, item, takes));
            room -= takes;
        }
        let rest = &items[shown.len()..];
        if !rest.is_empty() {
            rest.iter().for_each(|item| self.unsaid.add(&item.to_json().to_string()));
            shown.push(self.words.left_out(rest.len()));
        }
        self.words.format(&crate::format::list(&shown))
    }

    /// The value of a type of its own: a date or a time as the person
    /// writes it, an ID as the name of what it identifies, and anything
    /// else as it is written.
    fn named(&mut self, kind: &str, inner: &Node, room: usize) -> String {
        if let Node::Str(text) = inner {
            let formatted = match kind {
                "date" => text.parse::<Date>().ok().map(date_text),
                "time" => text.parse::<Time>().ok().map(crate::format::time),
                "date-time" => text.parse::<DateTime>().ok().map(|at| self.date_time(at)),
                _ => None,
            };
            if let Some(formatted) = formatted {
                return self.words.format(&formatted);
            }
        }
        if let Some(name) = self.runtime.name_of_id(self.to, kind, &inner.to_json()) {
            let name = self.words.format(&name);
            self.note(kind, inner, &name);
            return name;
        }
        match inner {
            // An ID reads as it is written, with no separators of thousands.
            Node::Int(digits) | Node::Wide(digits) => digits.clone(),
            inner => self.shown(inner, room),
        }
    }

    fn date_time(&self, at: DateTime) -> Text {
        let zone = crate::system::time_settings().zone();
        let date = self.words.format(&date_text(at.date_in(zone)));
        let time = self.words.format(&crate::format::time(at.time_in(zone)));
        Text::message("dukui-card-date-time")
            .arg("date", Text::data(&date))
            .arg("time", Text::data(&time))
    }

    fn note(&mut self, kind: &str, id: &Node, name: &str) {
        let id = match id.to_json() {
            serde_json::Value::String(id) => id,
            other => other.to_string(),
        };
        let known = self.items.iter().any(|item| item.kind == kind && item.id == id);
        // An ID past what a card takes names nothing the log could match.
        if !known && self.items.len() < PARTS_MOST && id.len() <= NAME_MOST {
            let (kind, name) = (kind.to_owned(), cut_at(name, NAME_MOST));
            self.items.push(Item { kind, id, name });
        }
    }

    /// What a select chooses on for `value`, which shows as `shown`, and
    /// whether that is a word of the app's or of the calendar's for it.
    fn raw(value: &Node, shown: &str) -> (Raw, bool) {
        let shows = || (Raw::Text(shown.to_owned()), false);
        match value {
            Node::None => (Raw::Text("none".to_owned()), true),
            Node::Bool(value) => (Raw::Text(value.to_string()), true),
            Node::Choice { variant, .. } => (Raw::Text(variant.clone()), true),
            Node::Int(digits) | Node::Wide(digits) => {
                digits.parse().map_or_else(|_| shows(), |number| (Raw::Integer(number), false))
            }
            Node::Float(number) => (Raw::Number(*number), false),
            Node::Named(kind, inner) => match (kind.as_str(), &**inner) {
                ("date", Node::Str(text)) => {
                    text.parse().map_or_else(|_| shows(), |date| (date_raw(date), true))
                }
                // What `DATETIME` takes: milliseconds since 1970.
                ("date-time", Node::Str(text)) => text
                    .parse::<DateTime>()
                    .ok()
                    .and_then(|at| i64::try_from(at.nanoseconds() / 1_000_000).ok())
                    .map_or_else(shows, |millis| (Raw::Integer(millis), false)),
                _ => shows(),
            },
            _ => shows(),
        }
    }

    /// The card: `describe`'s words, or else the `.card` of `source`, or
    /// its value, followed by the arguments the text does not say and by
    /// what `acts_on` added, lists of records last.
    ///
    /// # Errors
    ///
    /// Why the command cannot be asked about: a card has no room for the
    /// label of each argument.
    pub(crate) fn card(
        self,
        source: &Entry,
        describe: Option<Text>,
        arguments: Vec<Argument>,
        acts: Option<ActsOn>,
        confirm: bool,
    ) -> Result<Shown, Text> {
        let vars: Vec<Var> = arguments.iter().flat_map(|argument| argument.vars.clone()).collect();
        let of = |attribute| self.words.pieces(&source.id, source.english, attribute, &vars);
        let pieced = match describe {
            Some(text) => Pieced { pieces: self.words.sentence(&text), ..Pieced::default() },
            None => of(Some("card")).or_else(|| of(None)).unwrap_or_else(|| Pieced {
                pieces: vec![Piece::Words(source.id.clone())],
                ..Pieced::default()
            }),
        };
        let mut question = String::new();
        if confirm {
            let detail = [of(Some("confirm")), of(Some("confirm-detail"))];
            question = detail.into_iter().flatten().map(|p| p.text()).collect::<Vec<_>>().join(" ");
        }
        let mut said = Said::default();
        let mut unsaid = self.unsaid;
        for argument in arguments.into_iter().filter(|argument| !argument.is_in(&pieced)) {
            let is_shown = |acts: &ActsOn| acts.instead_of.contains(&&*argument.name);
            if acts.as_ref().is_some_and(is_shown) {
                for (label, value) in
                    argument.said.lines(usize::MAX, &self.words, &mut unsaid).into_iter().flatten()
                {
                    unsaid.add(&label);
                    unsaid.add(&value);
                }
            } else {
                said.add(argument.said);
            }
        }
        let stricter = acts.as_ref().and_then(ActsOn::how_strict);
        let to_do = acts.as_ref().map_or_default(|acts| acts.acts.clone());
        let plan = acts.as_ref().and_then(|acts| acts.plan.clone());
        if let Some(plan) = &plan {
            unsaid.add(&format!("{plan:?}"));
        }
        let acted = acts.filter(|acts| acts.parts > 0).map(|acts| {
            said.singles.extend(acts.lines);
            acts.hash.finalize()
        });
        let lines = said.lines(PARTS_MOST, &self.words, &mut unsaid);
        let lines = lines.ok_or_else(|| Text::message("dukui-card-too-much"))?;
        let mut lines: Vec<Line> =
            lines.into_iter().map(|(label, value)| Line { label, value }).collect();
        let mut says = joined(pieced.pieces);
        let mut texts = vec![(&mut question, VALUE_MOST)];
        texts.extend(says.iter_mut().map(|piece| match piece {
            Piece::Words(text) | Piece::Name(text) => (text, VALUE_MOST),
        }));
        for Line { label, value } in &mut lines {
            texts.extend([(label, NAME_MOST), (value, VALUE_MOST)]);
        }
        unsaid.cut(texts);
        let acts_on = (acted.is_some() || unsaid.is_some).then(|| {
            let mut hash = unsaid.hash;
            if let Some(acted) = acted {
                hash.update(acted);
            }
            Digest::of(hash)
        });
        Ok(Shown {
            says,
            lines,
            question,
            items: self.items,
            acts_on,
            stricter,
            acts: to_do,
            by_prompt: plan.is_some(),
        })
    }
}

/// The pieces of a sentence, as many as a card takes: the last one is the
/// rest.
fn joined(mut pieces: Vec<Piece>) -> Vec<Piece> {
    if pieces.len() > PARTS_MOST {
        let rest = pieces.split_off(PARTS_MOST - 1);
        pieces.push(Piece::Name(Pieced { pieces: rest, ..Pieced::default() }.text()));
    }
    pieces
}

/// `text` in at most `most` bytes, cut on a character with an ellipsis.
fn cut_at(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(most.saturating_sub('…'.len_utf8()));
    format!("{}…", &text[..end])
}

/// `set-at` as "Set at".
fn sentence_case(name: &str) -> String {
    let words = name.replace('-', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

fn date_text(date: Date) -> Text {
    crate::format::date(date, crate::format::DateStyle::Medium)
}

/// A date for a select: the days a person names, and else the noon of the
/// day, which `DATETIME` shows as that day in any time zone near UTC.
fn date_raw(date: Date) -> Raw {
    let today = crate::system::today();
    for (days, word) in [(-1, "yesterday"), (0, "today"), (1, "tomorrow")] {
        if date == today.plus_days(days) {
            return Raw::Text(word.to_owned());
        }
    }
    Raw::Integer(date.day_number() * DAY + DAY / 2)
}

/// The message `command`'s words come from.
fn source_of(command: &dyn AnyCommand) -> Entry {
    let message = command.message().unwrap_or_else(|| label_message(command));
    match message.parts() {
        Parts::Message { id, english, .. } => Entry { id: id.to_owned(), english },
        Parts::Words(words) => Entry::of(words),
    }
}

/// The arguments of `command`, by name, in its order. A choice has the
/// message that the command's own words place for it.
fn arguments_of(command: &dyn AnyCommand) -> Vec<(String, Node)> {
    let Some(Node::Record(mut arguments)) = command.args_tree() else { return Vec::new() };
    let message = command.message();
    let Some(Parts::Message { args: placed, .. }) = message.as_ref().map(Text::parts) else {
        return arguments;
    };
    for (name, value) in &mut arguments {
        let Node::Choice { label, .. } = value else { continue };
        let read = placed.iter().find(|(of, _)| of == name);
        if let Some((_, Arg::Text(text))) = read
            && let Parts::Message { id, english, .. } = text.parts()
        {
            *label = Some(Entry { id: id.to_owned(), english });
        }
    }
    arguments
}

impl Runtime {
    /// What a card is to say of `command`, which `to` would run.
    ///
    /// # Errors
    ///
    /// Why no card can say it, for whoever sent the command.
    pub(crate) fn card_of(&mut self, to: Address, command: &dyn AnyCommand) -> Result<Shown, Text> {
        let describe = self.describe_of(to, command);
        let source = source_of(command);
        let mut acts = ActsOn::new();
        self.acts_on_of(to, command, &mut acts);
        let confirm = command.attributes().confirm;
        let mut reader = Reader::new(self, to);
        let arguments = reader.arguments(&source, &arguments_of(command));
        reader.card(&source, describe, arguments, Some(acts), confirm)
    }

    /// The items `command` names, each with its name as it is now, which
    /// the log keeps from before and after a call.
    pub(crate) fn items_of(&mut self, to: Address, command: &dyn AnyCommand) -> Vec<Item> {
        let source = source_of(command);
        let mut reader = Reader::new(self, to);
        reader.arguments(&source, &arguments_of(command));
        reader.items
    }

    /// The name of the item of `model` whose key reads `key`, for a mark on
    /// it, or none when the model does not know it.
    pub(crate) fn name_of_key(&mut self, model: ModelId, key: &str) -> Option<String> {
        let to = Address::Model(model);
        // A key's text is a string's own, or else what JSON reads.
        let mut forms = vec![serde_json::Value::String(key.to_owned())];
        forms.extend(serde_json::from_str::<serde_json::Value>(key).ok());
        let names = self.offering_of(to)?.names;
        let mut found: Vec<Text> = names
            .iter()
            .filter_map(|names| {
                self.with_owner(to, |owner| {
                    forms.iter().find_map(|form| (names.name)(owner, form))
                })?
            })
            .collect();
        // A key has no type here, so where a note 3 and a folder 3 have
        // different names, neither is taken to be the one.
        found.dedup();
        match found.len() {
            1 => found.pop().map(|name| Words::current().format(&name)),
            _ => None,
        }
    }

    /// The name of the ID of the type `kind` that `id` writes, as `to`
    /// knows it, or else one of the app's models.
    pub(crate) fn name_of_id(
        &mut self,
        to: Address,
        kind: &str,
        id: &serde_json::Value,
    ) -> Option<Text> {
        let owners = std::iter::once(to).chain(self.app_model_addresses());
        for owner in owners.collect::<Vec<_>>() {
            let Some(offering) = self.offering_of(owner) else { continue };
            for names in offering.names.iter().filter(|names| names.kind == kind) {
                if let Some(name) = self.with_owner(owner, |state| (names.name)(state, id))? {
                    return Some(name);
                }
            }
        }
        None
    }
}
