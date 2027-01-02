// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shortcuts: every key of the desktop's by what it does, the keys that open
//! what the person chose, and those that apps were allowed. A press on keys
//! waits for others, and what is pressed then takes their place. Keys that
//! something has already are never taken unasked: the page says what has
//! them, and one more press gives them here and leaves that with none.
//!
//! The screen reader is told when keys are waited for, and what came of it.
//!
//! While keys are waited for the window server gives this window its own too
//! (windowd(1)), so that Super+E can be pressed here. What it never gives
//! does what it does: Super+Esc, the consoles' keys and the secure key,
//! which are the ones that cannot be changed.

use std::cell::RefCell;
use std::rc::Rc;

use desktop_keys::{Change, Group as Among, Keys, Row as Known};
use dukui::icon::decorative_or;
use dukui::prelude::*;
use dukui::text::contains;
use dukui::{Attributes, Weight};
use serde_json::Value;

use self::cap::{Shows, cap};
use self::given::{APPS, CHANGED, Given, OWN, Opens, What};
use self::press::{Pressed, pressed};
use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key;
use crate::look::{Face, Ground, press as link, title};
use crate::rows::{Row, own};
use crate::store::{Store, StoreCommand};

pub(super) mod cap;
mod given;
mod press;
#[cfg(test)]
mod tests;

/// How wide a list is at the most, and the box to search in.
const LIST: f64 = 640.0;
const FIND: f64 = 260.0;

/// The room between the parts of a row and before the first, the least
/// height of one, and its columns for an icon and for the link at its end.
const BETWEEN: f64 = 10.0;
const HIGH: f64 = 29.0;
const ICONS: f64 = 22.0;
const LINKS: f64 = 62.0;

/// The icon where the file of a program of the person's own names one that
/// the set lacks.
const OWN_ICON: &str = "utilities-terminal";

/// The least height of what is pressed.
const TARGET: f64 = 24.0;

/// The column of the labels of the pane that adds, and how high its list is.
const LABEL: f64 = 100.0;
const OFFERS: f64 = 190.0;

/// The most of what a key can open that show at a time: a person types a
/// few letters before they look through more.
const OFFERS_MOST: usize = 60;

/// The most characters of a search that are looked at.
const ASKED_MOST: usize = 100;

pub(super) const PAGE: Page = Page {
    id: "shortcuts",
    group: Group::Devices,
    title: || t!("shortcuts"),
    words: || t!("shortcuts-words"),
    rows,
    stays,
    ..Page::PLAIN
};

/// The keys that `command` of the app `bundle` has, as they show, if the person
/// gave it any.
pub(super) fn keys_of(store: &Store, bundle: &str, command: &str) -> Option<String> {
    Given::of(store).keys(&What::App(bundle.to_owned(), command.to_owned()))
}

/// The change that gives `command` of the app `bundle` the `keys` that its
/// manifest asks for.
///
/// # Errors
///
/// Why it cannot have them, such as what has them already: nothing is taken
/// from that here.
pub(super) fn allow(
    store: &Store,
    bundle: &str,
    command: &str,
    keys: &str,
) -> Result<StoreCommand, Text> {
    let (given, what) = (Given::of(store), What::App(bundle.to_owned(), command.to_owned()));
    let others = given.others(&what, Some(keys)).map_err(|why| given::why_not(why, keys))?;
    if others.is_empty() {
        return Ok(given.give(&what, Some(keys), &[]));
    }
    let by = listed(others.iter().map(|other| given.name(other)));
    Err(t!("shortcut-taken", keys = Text::data(keys), by = by))
}

/// The change that leaves `command` of the app `bundle` with no keys.
pub(super) fn take(store: &Store, bundle: &str, command: &str) -> StoreCommand {
    Given::of(store).remove(&What::App(bundle.to_owned(), command.to_owned()))
}

/// Whether the system's file says which keys apps have.
pub(super) fn is_fixed(store: &Store) -> bool {
    store.is_fixed(APPS)
}

fn rows() -> Vec<Row> {
    let does = desktop_keys::TABLE.iter().map(given::does);
    let row = own("shortcuts", [CHANGED, OWN, APPS], List::new).ai(Ai::Read).words(t!("shortcuts"));
    vec![does.fold(row, Row::words)]
}

/// What the person and their apps added are not how the page was built, so
/// putting it back leaves them.
fn stays(key: Key, _built: &Value, value: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    (key == OWN || key == APPS).then(|| value.clone())
}

/// What is done with the page.
#[derive(Clone, Debug, PartialEq)]
enum ListCommand {
    /// What is searched for.
    Asked(String),
    /// This waits for keys, or no longer.
    Waits(What, bool),
    /// These came for it.
    Came(What, Pressed),
    /// The waiting is over, after what came of it, if anything did.
    Ended(What),
    /// Its keys are to be as they were built.
    AsBuilt(What),
    /// It is to have no keys.
    TurnOff(What),
    /// It takes the keys that something else has.
    Instead,
    /// It goes from the page, or loses its keys if it is an app's.
    Remove(What),
    /// The pane that adds opens, or closes.
    Adds(bool),
    /// What is searched for there.
    Seeks(String),
    /// What the keys are to open; none to choose again.
    Opens(Option<Opens>),
    /// The pane is done.
    Add,
    /// What the store has changed.
    Look,
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Asked(_) => "shortcuts.asked",
            ListCommand::Waits(..) => "shortcuts.waits",
            ListCommand::Came(..) => "shortcuts.came",
            ListCommand::Ended(_) => "shortcuts.ended",
            ListCommand::AsBuilt(_) => "shortcuts.as-built",
            ListCommand::TurnOff(_) => "shortcuts.turn-off",
            ListCommand::Instead => "shortcuts.instead",
            ListCommand::Remove(_) => "shortcuts.remove",
            ListCommand::Adds(_) => "shortcuts.adds",
            ListCommand::Seeks(_) => "shortcuts.seeks",
            ListCommand::Opens(_) => "shortcuts.opens",
            ListCommand::Add => "shortcuts.add",
            ListCommand::Look => "shortcuts.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            // These are sent by what waits, and mean nothing by themselves.
            ListCommand::Waits(..) | ListCommand::Came(..) | ListCommand::Ended(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            ListCommand::Asked(_) => t!("shortcuts-find"),
            ListCommand::Instead => t!("shortcut-instead"),
            ListCommand::Adds(true) => t!("shortcut-adds"),
            ListCommand::Adds(false) => t!("shortcut-cancel"),
            ListCommand::Seeks(_) => t!("shortcut-seeks"),
            ListCommand::Opens(_) => t!("shortcut-choose-again"),
            ListCommand::Add => t!("shortcut-add"),
            _ => return None,
        })
    }
}

impl SetsValue<String> for ListCommand {
    fn with_value(self, value: String) -> ListCommand {
        let value = value.chars().take(ASKED_MOST).collect();
        match self {
            ListCommand::Asked(_) => ListCommand::Asked(value),
            ListCommand::Seeks(_) => ListCommand::Seeks(value),
            other => other,
        }
    }
}

/// What came of the keys that were pressed for something, where it did not
/// just get them.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    what: What,
    /// The keys as a setting writes them, or none for those as built.
    written: Option<String>,
    why: Why,
}

#[derive(Clone, Debug, PartialEq)]
enum Why {
    /// These have them, by the keys as they show.
    Taken(String, Vec<What>),
    /// It cannot have them, as these words say.
    Cannot(Text),
}

/// The pane that adds a shortcut.
#[derive(Clone, Debug, Default, PartialEq)]
struct Adding {
    seeks: String,
    opens: Option<Opens>,
    /// The keys, once some came that are free.
    keys: Option<String>,
}

struct List {
    store: Shared<Store>,
    /// What has keys, as it was read when the store stood at this stamp.
    given: RefCell<Option<(u64, Rc<Given>)>>,
    asked: String,
    waits: Option<What>,
    /// What waited last and when it stopped, while nothing is said of how
    /// its waiting ended.
    ending: Option<(What, DateTime)>,
    said: Option<Said>,
    adding: Option<Adding>,
}

/// Whether each word of `asked` is in one of `texts`.
fn finds(asked: &str, texts: &[&str]) -> bool {
    asked.split_whitespace().all(|word| texts.iter().any(|text| contains(text, word)))
}

/// `all` as one text with commas.
fn listed(mut all: impl Iterator<Item = Text>) -> Text {
    let first = all.next().unwrap_or_else(|| Text::verbatim(""));
    all.fold(first, |before, next| t!("shortcut-and", before = before, next = next))
}

/// Room of `width` where nothing shows.
fn room(width: f64) -> Element<ListCommand> {
    Element::empty().width(Length::Fixed(width))
}

impl List {
    fn new(store: Shared<Store>) -> List {
        List {
            store,
            given: RefCell::new(None),
            asked: String::new(),
            waits: None,
            ending: None,
            said: None,
            adding: None,
        }
    }

    /// What has keys as the store is. It is read when it is asked for and not
    /// when the page is made: the installed apps come later, and the page
    /// hears of the store only while it shows.
    fn given(&self) -> Rc<Given> {
        let store = self.store.get();
        let stamp = store.stamp();
        let mut kept = self.given.borrow_mut();
        match &*kept {
            Some((read, given)) if *read == stamp => Rc::clone(given),
            _ => {
                let given = Rc::new(Given::of(&store));
                *kept = Some((stamp, Rc::clone(&given)));
                given
            }
        }
    }

    /// Whether the search finds `what`: by its words, or because what is
    /// typed reads as keys that it has.
    fn is_asked(&self, what: &What) -> bool {
        let given = self.given();
        // The words are in American English alone, which is what shows.
        let name = given.name(what).in_english();
        let keys = given.keys(what).unwrap_or_default();
        finds(&self.asked, &[&name, &keys])
            || Keys::read(&self.asked).is_some_and(|asked| given.holds(what, asked))
    }

    fn is_fixed(&self, what: &What) -> bool {
        self.store.get().is_fixed(Given::setting(what))
    }

    /// The keys of `what`, as a button that waits for others where they can
    /// be changed.
    fn keys(&self, what: &What, words: Text, shows: Shows, name: Text) -> Element<ListCommand> {
        if self.waits.as_ref() != Some(what) && (!Given::can_change(what) || self.is_fixed(what)) {
            return cap(words, shows).into_element();
        }
        let (waiting, came) = (what.clone(), what.clone());
        let waits = self.waits.as_ref() == Some(what);
        let (words, shows) =
            if waits { (t!("shortcut-press"), Shows::Waits) } else { (words, shows) };
        // The button is higher than its cap, for a finger.
        let inside = row![cap(words.clone(), shows)].align(Align::Center).min_height(TARGET);
        next_keys(inside)
            .on_wait(move |waits| ListCommand::Waits(waiting.clone(), waits))
            .on_keys(move |event| Some(ListCommand::Came(came.clone(), pressed(&event))))
            .accessible_name(name)
            .description(words)
    }

    /// The link at the end of the row of `what`.
    fn end(&self, what: &What, name: &Text) -> Option<Element<ListCommand>> {
        let (words, called, command) = match what {
            What::Row(row) if self.given().is_changed(row) => (
                t!("shortcut-as-built"),
                t!("shortcut-as-built-of", name = name.clone()),
                ListCommand::AsBuilt(what.clone()),
            ),
            What::Row(Known { change: Change::Off, .. }) => (
                t!("shortcut-turn-off"),
                t!("shortcut-turn-off-of", name = name.clone()),
                ListCommand::TurnOff(what.clone()),
            ),
            What::Own(_) => (
                t!("shortcut-remove"),
                t!("shortcut-remove-of", name = name.clone()),
                ListCommand::Remove(what.clone()),
            ),
            // One that has none has nothing to take away.
            What::App(..) if self.given().keys(what).is_some() => (
                t!("shortcut-remove"),
                t!("shortcut-remove-of", name = name.clone()),
                ListCommand::Remove(what.clone()),
            ),
            _ => return None,
        };
        let why = self.is_fixed(what).then(|| t!("fixed"));
        let link = link(Face::Link, words, command).dimmed(why);
        Some(link.into_element().accessible_name(called))
    }

    fn row(&self, what: &What) -> Element<ListCommand> {
        let name = self.given().name(what);
        let changed = matches!(what, What::Row(row) if self.given().is_changed(row));
        let shows = if changed { Shows::Changed } else { Shows::Plain };
        let words = match self.given().keys(what) {
            Some(keys) => Text::data(&keys),
            None if *what == What::Reader => t!("keys-of-reader"),
            None => t!("shortcut-none"),
        };
        let given = self.given();
        let picture = given.icon(what).map(|icon| {
            decorative_or(icon, OWN_ICON).width(Length::Fixed(ICONS)).height(Length::Fixed(19.0))
        });
        let row = row![
            room(0.0),
            picture,
            text(name.clone()).single_line().width(Length::Fill),
            Given::is_kept(what).then(|| text(t!("shortcut-never")).caption()),
            self.keys(what, words, shows, name.clone()),
            row![self.end(what, &name)].width(Length::Fixed(LINKS)),
        ]
        .spacing(BETWEEN)
        .align(Align::Center)
        .width(Length::Fill)
        .min_height(HIGH);
        let said = self.said.as_ref().filter(|said| said.what == *what).map(|said| {
            let said = row![room(0.0), self.answer(said).width(Length::Fill)];
            let said = said.spacing(BETWEEN).width(Length::Fill);
            col![said, room(0.0)].spacing(4.0).width(Length::Fill)
        });
        // The row is made in one way with an answer and without: a button
        // that is made anew waits for nothing.
        Ground::Line.under(col![row, said].spacing(4.0).width(Length::Fill))
    }

    /// What is said of keys that something did not just get.
    fn answer(&self, said: &Said) -> Element<ListCommand> {
        match &said.why {
            Why::Cannot(why) => text(why.clone()).caption().into_element(),
            Why::Taken(keys, by) => {
                let by = listed(by.iter().map(|other| self.given().name(other)));
                let taken = t!("shortcut-taken", keys = Text::data(keys), by = by);
                wrap([
                    text(taken).caption().into_element(),
                    button(ListCommand::Instead).into_element(),
                ])
                .spacing(BETWEEN)
            }
        }
    }

    /// The rows of `all` that the search finds, under `heading`.
    fn section(&self, heading: Text, all: Vec<What>) -> Option<Element<ListCommand>> {
        let all: Vec<What> = all.into_iter().filter(|what| self.is_asked(what)).collect();
        if all.is_empty() {
            return None;
        }
        let waits = self.waits.as_ref().is_some_and(|waits| all.contains(waits));
        let rows = all.iter().map(|what| self.row(what).key(format!("{what:?}")));
        let list = dukui::col(rows).spacing(0.0).width(Length::Fill);
        let list = Ground::Edge.under(list).max_width(LIST);
        let style = TextStyle::body().weight(Weight::Semibold);
        let hint = waits.then(|| text(t!("shortcut-press-hint")).caption());
        Some(col![title(heading, style, 2), list, hint].spacing(8.0).width(Length::Fill))
    }

    /// The pane that adds a shortcut.
    fn pane(&self, adding: &Adding) -> Element<ListCommand> {
        let field = |label: Text, of: Element<ListCommand>| {
            row![text(label).width(Length::Fixed(LABEL)), of.width(Length::Fill)]
                .spacing(BETWEEN)
                .align(Align::Start)
                .width(Length::Fill)
        };
        let opens = match &adding.opens {
            Some(opens) => row![
                decorative_or(self.given().icon_of(&opens.launcher), OWN_ICON)
                    .width(Length::Fixed(ICONS))
                    .height(Length::Fixed(19.0)),
                text(self.given().opens(opens)),
                button(ListCommand::Opens(None)),
            ]
            .spacing(BETWEEN)
            .align(Align::Center),
            None => col![
                search_field(&adding.seeks, ListCommand::Seeks)
                    .placeholder(t!("shortcut-seeks"))
                    .width(Length::Fill),
                self.offers(&adding.seeks),
                text(t!("shortcut-own-note")).caption(),
            ]
            .spacing(6.0)
            .width(Length::Fill),
        };
        let none = || t!("shortcut-press-here");
        let words = adding.keys.as_deref().map_or_else(none, Text::data);
        let keys = self.keys(&What::New, words, Shows::Plain, t!("shortcut-keys"));
        let hint = (self.waits == Some(What::New)).then(|| text(t!("shortcut-new-hint")).caption());
        let said = self.said.as_ref().filter(|said| said.what == What::New);
        let keys = col![keys, hint, said.map(|said| self.answer(said))].spacing(6.0);
        let form = col![
            title(t!("shortcut-new"), TextStyle::body().weight(Weight::Semibold), 2),
            field(t!("shortcut-opens"), opens),
            field(t!("shortcut-keys"), keys),
            row![button(ListCommand::Add).primary(), button(ListCommand::Adds(false))].spacing(8.0),
        ]
        .spacing(BETWEEN)
        .padding(12.0)
        .width(Length::Fill);
        Ground::Edge.under(form).max_width(LIST)
    }

    /// What a key can open that is called by what was typed.
    fn offers(&self, seeks: &str) -> Element<ListCommand> {
        let named =
            self.given().offers().into_iter().map(|opens| (self.given().opens(&opens), opens));
        let found = named.filter(|(name, _)| finds(seeks, &[&name.in_english()]));
        let found = found.take(OFFERS_MOST).map(|(name, opens)| {
            let picture = decorative_or(self.given().icon_of(&opens.launcher), OWN_ICON);
            let inside = row![
                picture.width(Length::Fixed(ICONS)).height(Length::Fixed(19.0)),
                text(name.clone()).single_line().width(Length::Fill),
            ];
            let key = format!("{opens:?}");
            let one = button(ListCommand::Opens(Some(opens)))
                .content(inside.spacing(BETWEEN).align(Align::Center).width(Length::Fill));
            one.accessible_name(name).width(Length::Fill).key(key)
        });
        scroll(dukui::col(found).spacing(2.0).width(Length::Fill))
            .height(Length::Fixed(OFFERS))
            .into_element()
    }

    /// Takes in the keys `came` for `what`.
    fn came(&mut self, what: What, came: Pressed, cx: &mut Cx<List>) {
        self.ending = None;
        let written = match came {
            Pressed::Keep => return self.say_stays(&what, cx),
            Pressed::Without => String::new(),
            Pressed::Keys(keys) => Given::written(&what, keys),
            Pressed::NoKey => {
                return self.say(what, None, Why::Cannot(t!("keys-no-key")), cx);
            }
        };
        if self.try_out(what.clone(), Some(written.clone()), cx) {
            cx.announce(Given::shows(&what, &written));
        }
    }

    /// Has the screen reader say that keys are waited for, and how to end
    /// that without any.
    fn say_waits(what: &What, cx: &mut Cx<List>) {
        let hint =
            if *what == What::New { t!("shortcut-new-hint") } else { t!("shortcut-press-hint") };
        cx.announce(t!("shortcut-waits", press = t!("shortcut-press"), hint = hint));
    }

    /// Has the screen reader say that `what` has the keys it had.
    fn say_stays(&self, what: &What, cx: &mut Cx<List>) {
        let had = match what {
            What::New => self.adding.as_ref().and_then(|adding| adding.keys.clone()),
            _ => self.given().keys(what),
        };
        let had = had.map_or_else(|| t!("shortcut-none"), |keys| Text::data(&keys));
        cx.announce(t!("shortcut-stays", keys = had));
    }

    /// Has `what` have the keys `written`, or for none those it is built
    /// with, or says why it does not get them. Whether it got them.
    fn try_out(&mut self, what: What, written: Option<String>, cx: &mut Cx<List>) -> bool {
        let shown = written.clone().unwrap_or_else(|| self.given().as_built(&what));
        match self.given().others(&what, written.as_deref()) {
            Err(why) => {
                let why = Why::Cannot(given::why_not(why, &shown));
                self.say(what, written, why, cx);
                return false;
            }
            Ok(others) if !others.is_empty() => {
                self.say(what, written, Why::Taken(shown, others), cx);
                return false;
            }
            Ok(_) if what == What::New => {
                if let Some(adding) = &mut self.adding {
                    adding.keys = written.filter(|keys| !keys.is_empty());
                }
            }
            Ok(_) => {
                cx.send(&self.store, self.given().give(&what, written.as_deref(), &[]));
            }
        }
        true
    }

    fn say(&mut self, what: What, written: Option<String>, why: Why, cx: &mut Cx<List>) {
        if let Some(adding) = self.adding.as_mut().filter(|_| what == What::New) {
            adding.keys = None;
        }
        cx.announce(match &why {
            Why::Cannot(why) => why.clone(),
            Why::Taken(keys, by) => {
                let by = listed(by.iter().map(|other| self.given().name(other)));
                t!("shortcut-taken", keys = Text::data(keys), by = by)
            }
        });
        self.said = Some(Said { what, written, why });
    }

    /// Gives the keys that were asked for to what asked, and takes them from
    /// all that has them by now.
    fn instead(&mut self, cx: &mut Cx<List>) {
        let Some(Said { what, written, .. }) = self.said.take() else { return };
        let Ok(others) = self.given().others(&what, written.as_deref()) else { return };
        if what != What::New {
            cx.send(&self.store, self.given().give(&what, written.as_deref(), &others));
            return;
        }
        let opens = self.adding.take().and_then(|adding| adding.opens);
        if let (Some(opens), Some(written)) = (opens, written) {
            cx.send(&self.store, self.given().add(&opens, &written, &others));
        }
    }

    /// What changing `what` is, if the system's file fixes it or there is no
    /// room for more.
    fn state_of(&self, what: &What) -> CommandState {
        if self.is_fixed(what) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        if *what == What::New && !self.given().has_room() {
            let most = settings_file::windows::OWN_MOST;
            return CommandState::unavailable(t!("shortcut-full", most = most));
        }
        CommandState::available()
    }
}

impl Component for List {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let find = search_field(&self.asked, ListCommand::Asked)
            .placeholder(t!("shortcuts-find"))
            .width(Length::Fixed(FIND));
        let top = row![
            find,
            text(t!("shortcuts-how")).caption().width(Length::Fill),
            button(ListCommand::Adds(true)),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .max_width(LIST);
        let among = [
            (Among::Windows, t!("shortcuts-windows")),
            (Among::Desktops, t!("shortcuts-desktops")),
            (Among::Panels, t!("shortcuts-panels")),
            (Among::Pictures, t!("shortcuts-pictures")),
            (Among::Aids, t!("shortcuts-aids")),
        ];
        let rows = among.map(|(group, heading)| (heading, Given::rows(group).collect()));
        let added = [
            (t!("shortcuts-own"), self.given().own().collect::<Vec<What>>()),
            (t!("shortcuts-apps"), self.given().of_apps().collect()),
        ];
        let sections: Vec<Element<ListCommand>> = rows
            .into_iter()
            .chain(added)
            .enumerate()
            .filter_map(|(at, (heading, all))| Some(self.section(heading, all)?.key(at)))
            .collect();
        let none = sections.is_empty().then(|| text(t!("shortcuts-none-found")));
        let pane = self.adding.as_ref().map(|adding| self.pane(adding));
        let sections = dukui::col(sections).spacing(18.0).width(Length::Fill);
        col![top, pane, none, sections].spacing(18.0).width(Length::Fill)
    }

    fn command_state(&self, command: &ListCommand) -> CommandState {
        match command {
            ListCommand::Adds(true) => self.state_of(&What::New),
            ListCommand::AsBuilt(what) | ListCommand::TurnOff(what) | ListCommand::Remove(what) => {
                self.state_of(what)
            }
            ListCommand::Instead => {
                let Some(said) = &self.said else { return CommandState::available() };
                let opens = self.adding.as_ref().and_then(|adding| adding.opens.as_ref());
                if said.what == What::New && opens.is_none() {
                    return CommandState::unavailable(t!("shortcut-no-app"));
                }
                let others = match &said.why {
                    Why::Taken(_, others) => &others[..],
                    Why::Cannot(_) => &[],
                };
                let fixed = others.iter().find(|other| self.is_fixed(other));
                self.state_of(fixed.unwrap_or(&said.what))
            }
            ListCommand::Add => match &self.adding {
                Some(Adding { opens: None, .. }) => {
                    CommandState::unavailable(t!("shortcut-no-app"))
                }
                Some(Adding { keys: None, .. }) => {
                    CommandState::unavailable(t!("shortcut-no-keys"))
                }
                _ => self.state_of(&What::New),
            },
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ListCommand> {
        subscriptions![
            changes(&self.store, ListCommand::Look),
            self.ending.clone().map(|(what, at)| {
                subscription::at(at, move |_| ListCommand::Ended(what.clone()))
            }),
        ]
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<List>) {
        match command {
            ListCommand::Asked(asked) => self.asked = asked,
            ListCommand::Waits(what, true) => {
                Self::say_waits(&what, cx);
                (self.waits, self.said, self.ending) = (Some(what), None, None);
            }
            ListCommand::Waits(what, false) => {
                self.waits.take_if(|waits| *waits == what);
                // Keys that ended it come next, and say what came of them. A
                // time that is up is heard of after them.
                self.ending = Some((what, cx.now()));
            }
            ListCommand::Ended(what) => {
                if self.ending.take_if(|(ending, _)| *ending == what).is_some() {
                    self.say_stays(&what, cx);
                }
            }
            ListCommand::Came(what, came) => self.came(what, came, cx),
            ListCommand::AsBuilt(what) => {
                self.said = None;
                self.try_out(what, None, cx);
            }
            ListCommand::TurnOff(what) => {
                self.said = None;
                cx.send(&self.store, self.given().give(&what, Some(""), &[]));
            }
            ListCommand::Instead => self.instead(cx),
            ListCommand::Remove(what) => {
                self.said = None;
                cx.send(&self.store, self.given().remove(&what));
            }
            ListCommand::Adds(adds) => {
                self.said = None;
                self.adding = adds.then(Adding::default);
            }
            ListCommand::Seeks(seeks) => {
                if let Some(adding) = &mut self.adding {
                    adding.seeks = seeks;
                }
            }
            ListCommand::Opens(opens) => {
                if let Some(adding) = &mut self.adding {
                    adding.opens = opens;
                }
            }
            ListCommand::Add => {
                let keys = self.adding.as_ref().and_then(|adding| adding.keys.clone());
                // Something may have been given them since they came.
                self.try_out(What::New, keys, cx);
                let Some(Adding { opens: Some(opens), keys: Some(keys), .. }) = &self.adding else {
                    return;
                };
                cx.send(&self.store, self.given().add(opens, keys, &[]));
                self.adding = None;
            }
            ListCommand::Look => {}
        }
    }
}
