// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Accessibility: what helps a person who sees, hears or moves with less.
//! The size of bars and words, contrast, transparency and motion have their
//! home on Colors and are here too, as this is where people look for them.

use std::time::Duration;

use dukui::command::uses;
use dukui::prelude::*;
use dukui::subscription::every;
use dukui::{Attributes, TextAlign};
use serde_json::{Value, json};
use settings_file::windows;

use super::colors::in_contrast;
use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::change::Edit;
use crate::computer::Outcome;
use crate::host::{self, Voice};
use crate::key::Key::{self, Windows};
use crate::rows::{Row, Shows, choice, heading, own, slider, ticks, word_ticks};
use crate::store::{Store, StoreCommand};
use crate::whole::Changing;

const MARK: Key = Windows("reader.mark");
const FOLLOW: Key = Windows("magnifier.follow");

/// What the magnifier can follow, by windowd.json(5)'s words.
const FOLLOWED: [&str; 4] = ["pointer", "focus", "caret", "reader"];

/// The voices offered, as eSpeak NG names them.
const VOICES: [&str; 8] = ["en", "en-us", "de", "es", "fr", "it", "pt", "cs"];

/// How many words a minute eSpeak NG can read.
const RATES: std::ops::RangeInclusive<u32> = 80..=450;

/// The element that says why the reader was not changed.
const REFUSED: &str = "reader-refused";

pub(super) const PAGE: Page = Page {
    id: "accessibility",
    group: Group::Accessibility,
    title: || t!("accessibility"),
    words: || t!("accessibility-words"),
    rows,
    ..Page::PLAIN
};

/// Whether the key of a switch is off, which its times then have no use for.
fn off(store: &Store, key: &'static str, why: Text) -> Option<Text> {
    (!store.is_on(Windows(key))).then_some(why)
}

fn rows() -> Vec<Row> {
    let mut rows = seeing();
    rows.extend(reading());
    rows.extend(keys());
    rows
}

fn seeing() -> Vec<Row> {
    vec![
        heading(t!("seeing")),
        choice(
            Windows("look.size"),
            t!("bars-and-words"),
            [
                ("normal", t!("size-normal")),
                ("larger", t!("size-larger")),
                ("largest", t!("size-largest")),
            ],
        )
        .across()
        .also(t!("also-text-size"))
        .ai(Ai::Change)
        .reads(),
        word_ticks([
            (Windows("look.theme"), t!("theme-high-contrast"), "high-contrast", "dark"),
            (Windows("look.transparency"), t!("less-transparency"), "reduced", "full"),
            (Windows("look.motion"), t!("less-motion"), "reduced", "full"),
            (Windows("look.time"), t!("more-time"), "longer", "usual"),
            (Windows("look.cursor"), t!("logical-cursor"), "logical", "visual"),
        ])
        .dimmed_some(&[Windows("look.transparency")], in_contrast)
        .ai(Ai::Change)
        .reads(),
        choice(
            Windows("colors.filter"),
            t!("color-filter"),
            [
                ("none", t!("filter-none")),
                (windows::FIRST_FILTER, t!("filter-weak-green")),
                ("red-green-weak-red", t!("filter-weak-red")),
                ("blue-yellow", t!("filter-weak-blue")),
                ("grayscale", t!("filter-grayscale")),
                ("inverted", t!("filter-inverted")),
                ("inverted-grayscale", t!("filter-inverted-grayscale")),
            ],
        )
        .also(t!("also-color-filter"))
        .ai(Ai::Change)
        .reads(),
        slider(Windows("colors.strength"), t!("filter-strength"))
            .ends(t!("faint"), t!("strong"))
            .dimmed(|store| {
                let filter = store.value(Windows("colors.filter"));
                if filter == "none" {
                    return Some(t!("no-filter"));
                }
                (filter == "inverted").then(|| t!("no-strength"))
            })
            .ai(Ai::Change)
            .reads(),
        ticks([(Windows("magnifier.on"), t!("magnify"))])
            .label(t!("magnifier"))
            .also(t!("also-magnifier"))
            .ai(Ai::Change)
            .reads(),
        own("magnifier", [FOLLOW], Magnifier::new)
            .words(t!("found-headed", heading = t!("magnifier"), row = t!("follows")))
            .words(t!("follow-focus"))
            .words(t!("follow-caret"))
            .ai(Ai::Read)
            .reads(),
        slider(Windows("magnifier.percent"), t!("magnify-percent")).ai(Ai::Change).reads(),
        choice(
            Windows("magnifier.shape"),
            t!("magnify-shape"),
            [("screen", t!("shape-screen")), ("lens", t!("shape-lens"))],
        )
        .across()
        .ai(Ai::Change)
        .reads(),
        choice(
            Windows("magnifier.pointer"),
            t!("magnify-pointer"),
            [("edge", t!("pointer-edge")), ("centered", t!("pointer-centered"))],
        )
        .across()
        .ai(Ai::Change)
        .reads(),
    ]
}

fn reading() -> Vec<Row> {
    let voices =
        Can::One { of: VOICES.map(|voice| (voice, voice_name(voice))).into(), unset: None };
    let rates = Can::Whole(RATES, Shows::Number);
    vec![
        heading(t!("screen-reader")),
        own("reader", [MARK], Reader::new)
            .words(t!("reader-on"))
            .words(t!("reader-mark"))
            .words(t!("reader-words"))
            .ai(Ai::Read)
            .reads()
            .lets(MARK, t!("reader-mark"), Can::OnOff(None), Ai::Change)
            .for_everyone("reader.voice", t!("whole-reader-voice"), voices, None)
            .for_everyone("reader.rate", t!("whole-reader-rate"), rates, None),
    ]
}

fn keys() -> Vec<Row> {
    vec![
        heading(t!("keys")),
        ticks([
            (Windows("keyboard.sticky_keys"), t!("sticky-keys")),
            (Windows("keyboard.slow_keys"), t!("slow-keys")),
        ])
        .ai(Ai::Ask)
        .reads(),
        slider(Windows("keyboard.slow_keys_delay_ms"), t!("slow-keys-wait"))
            .seconds()
            .ends(t!("short"), t!("long"))
            .dimmed(|store| off(store, "keyboard.slow_keys", t!("slow-keys-off")))
            .ai(Ai::Ask)
            .reads(),
        ticks([(Windows("keyboard.mouse_keys"), t!("mouse-keys"))]).ai(Ai::Ask).reads(),
        own("mouse-keys", [], MouseKeys::new).words(t!("mouse-keys")).ai(Ai::Read),
        slider(Windows("keyboard.mouse_keys_speed"), t!("mouse-keys-speed"))
            .ends(t!("slow"), t!("fast"))
            .dimmed(|store| off(store, "keyboard.mouse_keys", t!("mouse-keys-off")))
            .ai(Ai::Change)
            .reads(),
        slider(Windows("keyboard.mouse_keys_ramp_ms"), t!("mouse-keys-ramp"))
            .seconds()
            .ends(t!("short"), t!("long"))
            .dimmed(|store| off(store, "keyboard.mouse_keys", t!("mouse-keys-off")))
            .ai(Ai::Change)
            .reads(),
    ]
}

/// The keys of the row `id` of the table of keys, as the person has them
/// now.
fn keys_of(store: &Store, id: &str) -> Option<String> {
    store.windows().key_table().shown(id)
}

/// Keys such as `Super++` as a sentence says them: "Super and +".
fn spoken(keys: &str) -> Text {
    let parts = keys.strip_suffix("++").map(|held| (held, "+")).or_else(|| keys.rsplit_once('+'));
    match parts {
        Some((held, key)) => t!("keys-and", held = Text::data(held), key = Text::data(key)),
        None => Text::data(keys),
    }
}

/// The label's column left free before `element`, as under a row's control.
fn indented<C: 'static>(element: Element<C>) -> Element<C> {
    let side = Element::empty().width(Length::Fixed(190.0));
    row![side, element].spacing(12.0)
}

/// What the magnifier follows.
#[derive(Clone, Debug, PartialEq)]
enum FollowCommand {
    Follow(&'static str, bool),
}

impl Commands for FollowCommand {
    fn id(&self) -> &'static str {
        "magnifier.follow"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let FollowCommand::Follow(what, _) = self;
        Some(match *what {
            "pointer" => t!("follow-pointer"),
            "focus" => t!("follow-focus"),
            "caret" => t!("follow-caret"),
            _ => t!("follow-reader"),
        })
    }
}

impl SetsValue<bool> for FollowCommand {
    fn with_value(self, value: bool) -> FollowCommand {
        let FollowCommand::Follow(what, _) = self;
        FollowCommand::Follow(what, value)
    }
}

/// The words of `value`, the key's own; all of them without one, as
/// windowd(1) takes it.
fn followed(value: &Value) -> Vec<String> {
    match value.as_array() {
        Some(list) => list.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        None => FOLLOWED.map(str::to_owned).to_vec(),
    }
}

/// The keys that turn the magnifier, and what it follows.
struct Magnifier {
    store: Shared<Store>,
}

impl Magnifier {
    fn new(store: Shared<Store>) -> Magnifier {
        Magnifier { store }
    }
}

impl Component for Magnifier {
    type Command = FollowCommand;

    fn view(&self) -> Element<FollowCommand> {
        let store = self.store.get();
        let keys = keys_of(&store, "magnify").zip(keys_of(&store, "magnify_less"));
        let keys = keys.map(|(larger, smaller)| {
            let (larger, smaller) = (spoken(&larger), spoken(&smaller));
            text(t!("magnify-keys", larger = larger, smaller = smaller))
        });
        let has = followed(&store.value(FOLLOW));
        let ticks = FOLLOWED.map(|what| {
            let on = has.iter().any(|its| its == what);
            toggle(on, move |on| FollowCommand::Follow(what, on)).into_element()
        });
        let follows = col![text(t!("follows")).caption(), wrap(ticks).spacing(Space::Unrelated)]
            .spacing(Space::Tight);
        indented(col![keys, follows].spacing(8.0))
    }

    fn command_state(&self, _: &FollowCommand) -> CommandState {
        if self.store.get().is_fixed(FOLLOW) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: FollowCommand, cx: &mut Cx<Magnifier>) {
        let FollowCommand::Follow(what, on) = command;
        let edit = Edit::new(move |value| {
            let had = followed(&value);
            let has = |word: &str| had.iter().any(|its| its == word);
            let list =
                FOLLOWED.into_iter().filter(|word| if *word == what { on } else { has(word) });
            json!(list.collect::<Vec<_>>())
        });
        cx.send(&self.store, StoreCommand::Edit(FOLLOW, edit));
    }
}

/// Says the keys that turn the number pad into the pointer's.
struct MouseKeys {
    store: Shared<Store>,
}

/// Nothing is done with words.
#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }

    fn message(&self) -> Option<Text> {
        match *self {}
    }
}

impl MouseKeys {
    fn new(store: Shared<Store>) -> MouseKeys {
        MouseKeys { store }
    }
}

impl Component for MouseKeys {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        match keys_of(&self.store.get(), "mouse_keys") {
            Some(keys) => indented(text(t!("mouse-keys-by", keys = keys)).caption().into_element()),
            None => Element::empty(),
        }
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<MouseKeys>) {
        match command {}
    }
}

/// How often the page asks whether the screen reader is on, while it shows.
const LOOKS: Duration = Duration::from_secs(3);

/// What is done with the screen reader.
#[derive(Clone, Debug, PartialEq)]
enum ReaderCommand {
    Read(Option<bool>, Voice),
    Look,
    Seen(Option<bool>, Voice),
    Turn(bool),
    Mark(bool),
    Turned(Option<bool>, Result<(), Text>),
    Pick(String),
    Rate(u32),
    Save,
    Saved(Voice, Outcome),
}

impl Commands for ReaderCommand {
    fn id(&self) -> &'static str {
        match self {
            ReaderCommand::Read(..) => "reader.read",
            ReaderCommand::Look => "reader.look",
            ReaderCommand::Seen(..) => "reader.seen",
            ReaderCommand::Turn(_) => "reader.turn",
            ReaderCommand::Mark(_) => "reader.mark",
            ReaderCommand::Turned(..) => "reader.turned",
            ReaderCommand::Pick(_) => "reader.voice",
            ReaderCommand::Rate(_) => "reader.rate",
            ReaderCommand::Save => "reader.save",
            ReaderCommand::Saved(..) => "reader.saved",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ReaderCommand::Read(..)
            | ReaderCommand::Look
            | ReaderCommand::Seen(..)
            | ReaderCommand::Turned(..)
            | ReaderCommand::Saved(..) => Attributes::new().internal(),
            ReaderCommand::Save => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ReaderCommand::Turn(_) => Some(t!("reader-on")),
            ReaderCommand::Mark(_) => Some(t!("reader-mark")),
            ReaderCommand::Pick(_) => Some(t!("reader-voice")),
            ReaderCommand::Rate(_) => Some(t!("reader-speed")),
            ReaderCommand::Save => Some(t!("reader-save")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for ReaderCommand {
    fn with_value(self, value: bool) -> ReaderCommand {
        match self {
            ReaderCommand::Turn(_) => ReaderCommand::Turn(value),
            ReaderCommand::Mark(_) => ReaderCommand::Mark(value),
            other => other,
        }
    }
}

impl SetsValue<String> for ReaderCommand {
    fn with_value(self, value: String) -> ReaderCommand {
        match self {
            ReaderCommand::Pick(_) => ReaderCommand::Pick(value),
            other => other,
        }
    }
}

impl SetsValue<u32> for ReaderCommand {
    fn with_value(self, value: u32) -> ReaderCommand {
        match self {
            ReaderCommand::Rate(_) => ReaderCommand::Rate(value),
            other => other,
        }
    }
}

/// The screen reader: on or off for who is at the screen, and the
/// computer's voice and speed, which an administrator saves.
struct Reader {
    store: Shared<Store>,
    on: Option<bool>,
    /// Whether an answer to a turn of the switch is waited for, which an
    /// answer to a look from before it must not hide.
    turning: bool,
    /// What the file has, and what the controls show.
    saved: Option<Voice>,
    shown: Voice,
    saving: bool,
    trouble: Option<Text>,
}

fn voice_name(voice: &str) -> Text {
    match voice {
        "en" => t!("voice-en"),
        "en-us" => t!("voice-en-us"),
        "de" => t!("voice-de"),
        "es" => t!("voice-es"),
        "fr" => t!("voice-fr"),
        "it" => t!("voice-it"),
        "pt" => t!("voice-pt"),
        "cs" => t!("voice-cs"),
        other => Text::data(other),
    }
}

impl Reader {
    /// Shows why a change was not made, says it and brings it into sight.
    fn refused(&mut self, why: Text, cx: &mut Cx<Reader>) {
        cx.announce(t!("reader-failed", why = why.clone()));
        cx.scroll_into_sight(REFUSED);
        self.trouble = Some(why);
    }

    fn new(store: Shared<Store>) -> Reader {
        let shown = Voice { name: "en".into(), rate: 175 };
        Reader { store, on: None, turning: false, saved: None, shown, saving: false, trouble: None }
    }

    fn voice_rows(&self) -> Element<ReaderCommand> {
        let mut voices: Vec<String> = VOICES.map(str::to_owned).to_vec();
        if !voices.contains(&self.shown.name) {
            voices.push(self.shown.name.clone());
        }
        let voice = dukui::choice(self.shown.name.clone(), ReaderCommand::Pick)
            .of(voices)
            .label(|voice: &String| voice_name(voice))
            .combo()
            .accessible_name(t!("reader-voice"))
            .width(Length::Fixed(240.0));
        let speed = dukui::slider(self.shown.rate, ReaderCommand::Rate)
            .range(RATES)
            .step(5)
            .said(|rate| t!("words-a-minute", rate = rate))
            .ends(t!("slow"), t!("fast"))
            .accessible_name(t!("reader-speed"))
            .width(Length::Fixed(404.0));
        let number = number_field(self.shown.rate, ReaderCommand::Rate)
            .format(NumberFormat::integer().range(80..=450).step(5))
            .text_align(TextAlign::End)
            .accessible_name(t!("reader-speed"))
            .description(t!("type-number"))
            .width(Length::Fixed(58.0));
        let speed = row![speed, number].spacing(10.0).align(Align::Center);
        let labeled = |label: Text, control: Element<ReaderCommand>| {
            row![text(label).width(Length::Fixed(190.0)), control]
                .spacing(12.0)
                .align(Align::Center)
        };
        let save = row![
            icon::decorative("shield").width(Length::Fixed(14.0)).height(Length::Fixed(14.0)),
            button(ReaderCommand::Save),
            text(t!("for-everyone")).caption(),
        ]
        .spacing(8.0)
        .align(Align::Center);
        col![
            labeled(t!("reader-voice"), voice.into_element()),
            labeled(t!("reader-speed"), speed.into_element()),
            indented(save),
        ]
        .spacing(10.0)
    }
}

impl Component for Reader {
    type Command = ReaderCommand;

    fn view(&self) -> Element<ReaderCommand> {
        // Without sessiond's answer there is no switch to show.
        let turn = self.on.map(|on| toggle(on, ReaderCommand::Turn).min_height(24.0));
        let mark = toggle(self.store.get().is_on(MARK), ReaderCommand::Mark).min_height(24.0);
        let ticks =
            indented(wrap([turn.unwrap_or_else(Element::empty), mark]).spacing(Space::Unrelated));
        let trouble = self.trouble.as_ref().map(|why| {
            let words = text(t!("reader-failed", why = why.clone())).caption();
            indented(words.into_element()).id(REFUSED)
        });
        let voice = self.saved.is_some().then(|| self.voice_rows());
        col![ticks, voice, trouble].spacing(10.0)
    }

    /// The desktop's keys turn the reader on and off as well, and nothing
    /// tells a program of it.
    fn subscriptions(&self) -> Subscriptions<ReaderCommand> {
        subscriptions![Some(every(LOOKS, |_| ReaderCommand::Look))]
    }

    fn start(&self, cx: &mut Cx<Reader>) {
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(
            move || (host::reader_on(&computer), host::voice(&computer)),
            |(on, voice)| ReaderCommand::Read(on, voice),
        );
    }

    fn command_state(&self, command: &ReaderCommand) -> CommandState {
        let unchanged = self.saved.as_ref() == Some(&self.shown);
        match command {
            ReaderCommand::Mark(_) if self.store.get().is_fixed(MARK) => {
                CommandState::unavailable(t!("fixed")).managed()
            }
            ReaderCommand::Save if unchanged => CommandState::unavailable(t!("nothing-to-save")),
            ReaderCommand::Save if self.saving => CommandState::unavailable(t!("saving")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ReaderCommand, cx: &mut Cx<Reader>) {
        match command {
            ReaderCommand::Read(on, voice) => {
                (self.on, self.shown, self.saved) = (on, voice.clone(), Some(voice));
            }
            ReaderCommand::Look => {
                let computer = self.store.get().computer().clone();
                cx.spawn_blocking(
                    move || (host::reader_on(&computer), host::voice(&computer)),
                    |(on, voice)| ReaderCommand::Seen(on, voice),
                );
            }
            // Without an answer, as while sessiond starts again, the switch
            // stays as it was.
            ReaderCommand::Seen(on, voice) => {
                if !self.turning {
                    self.on = on.or(self.on);
                }
                // What the person picked and did not save stays picked.
                if !self.saving && self.saved.is_some() {
                    if self.saved.as_ref() == Some(&self.shown) {
                        self.shown = voice.clone();
                    }
                    self.saved = Some(voice);
                }
            }
            ReaderCommand::Turn(on) => {
                self.turning = true;
                let computer = self.store.get().computer().clone();
                cx.spawn_blocking(
                    move || {
                        let done = host::turn_reader(&computer, on);
                        (host::reader_on(&computer), done)
                    },
                    |(on, done)| ReaderCommand::Turned(on, done),
                );
            }
            ReaderCommand::Mark(on) => {
                let edit = Edit::new(move |_| json!(on));
                cx.send(&self.store, StoreCommand::Edit(MARK, edit));
            }
            ReaderCommand::Turned(on, done) => {
                (self.on, self.turning, self.trouble) = (on, false, None);
                if let Err(why) = done {
                    self.refused(why, cx);
                }
            }
            ReaderCommand::Pick(voice) => self.shown.name = voice,
            ReaderCommand::Rate(rate) => self.shown.rate = rate,
            ReaderCommand::Save => {
                let Some(from) = self.saved.clone() else { return };
                let (to, computer) = (self.shown.clone(), self.store.get().computer().clone());
                self.saving = true;
                let sets =
                    [("reader.voice", to.name.clone()), ("reader.rate", to.rate.to_string())]
                        .map(|(key, to)| (key.to_owned(), to));
                let changing = Changing::by_administrator(&self.store.get(), sets);
                cx.spawn_blocking(
                    move || {
                        let done = changing.made_by(|| host::set_voice(&computer, &from, &to));
                        (host::voice(&computer), done)
                    },
                    |(voice, done)| ReaderCommand::Saved(voice, done),
                );
            }
            ReaderCommand::Saved(voice, done) => {
                (self.saving, self.trouble) = (false, None);
                match done {
                    Outcome::Done => self.shown = voice.clone(),
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => self.refused(why, cx),
                }
                self.saved = Some(voice);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_magnifier_follows_everything_until_the_file_says_what() {
        assert_eq!(followed(&Value::Null), FOLLOWED);
        assert_eq!(followed(&json!(["caret"])), ["caret"]);
    }
}
