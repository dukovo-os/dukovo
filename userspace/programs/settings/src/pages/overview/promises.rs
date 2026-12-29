// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Dukovo keeps to, each with what shows it.
//!
//! Three services go to the internet by themselves, timed(8), updated(8) and
//! bundled(8), and each notes when, and to which server
//! ([`went_out`](settings_file::went_out)). The page counts those lines and
//! lists them. What bundled asked for an app that another person alone has is
//! in their list, and in nobody else's. Alerts, logs and backups go to where an administrator sends
//! them, a report of a problem only when the person sends it, and what an app
//! does is the app's: the list says that none of these are in it.
//!
//! "Kept" says when it is asked whether that was looked at just now or holds
//! by how Dukovo is built. The rule of the search is of the second kind, and
//! a test of this page reads the search's sources for it.

use std::path::PathBuf;
use std::time::Duration;

use dukui::command::Route;
use dukui::dialog::{Dialog, dialog};
use dukui::icon::decorative;
use dukui::link;
use dukui::prelude::*;
use dukui::subscription::at;
use dukui::time::Date;
use dukui::{Attributes, Uses};
use settings_file::went_out::{self, Went, What};

use crate::followed::Followed;
use crate::look::title;
use crate::pages::ai_assistants::{self, time, told};
use crate::pages::search;
use crate::place::Place;
use crate::rows::Leaves;
use crate::store::Store;
use crate::window::WindowCommand;

/// How long after actionsd told no more it is asked again.
const OFTEN: Duration = Duration::from_secs(3);

/// How wide the list of each time is, and how high at the most.
const DIALOG: f64 = 520.0;
const LIST: f64 = 260.0;

/// What was read of the computer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Known {
    /// Each day on which a service went to the internet, the last first.
    went: Result<Vec<Went>, Text>,
    /// The name of the person's account, if it is one of this computer's.
    account: Result<Option<String>, Text>,
}

/// What is done here.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PromisesCommand {
    /// The window went somewhere: if to this page, all of it is read.
    Look,
    /// It was read.
    Read(Box<Known>),
    /// How many AI clients there are, by the following of this number.
    Clients(u64, Option<Result<usize, Text>>),
    /// Shows each time that the system went to the internet.
    Each,
    /// The list closes.
    Close,
}

impl Commands for PromisesCommand {
    fn id(&self) -> &'static str {
        match self {
            PromisesCommand::Look => "promises.look",
            PromisesCommand::Read(_) => "promises.read",
            PromisesCommand::Clients(..) => "promises.clients",
            PromisesCommand::Each => "promises.each",
            PromisesCommand::Close => "promises.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PromisesCommand::Each | PromisesCommand::Close => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            PromisesCommand::Each => Some(t!("promise-each")),
            PromisesCommand::Close => Some(t!("dismiss")),
            _ => None,
        }
    }
}

impl Uses<WindowCommand> for PromisesCommand {
    fn route() -> Route {
        Route::holder::<WindowCommand>()
    }
}

/// The lines.
pub(super) struct Promises {
    store: Shared<Store>,
    place: Shared<Place>,
    known: Option<Known>,
    /// How many AI clients the person let in, once actionsd said it.
    clients: Option<Result<usize, Text>>,
    /// How that is told while the page shows, the number of this following and
    /// whether it told of any yet, and when actionsd is asked again after it
    /// told no more.
    told: Option<Followed>,
    followed: u64,
    has_told: bool,
    again: Option<DateTime>,
    /// The time when all of it was read, by which "this month" is said.
    now: DateTime,
    shows_each: bool,
}

impl Promises {
    pub(super) fn new(store: Shared<Store>, place: Shared<Place>) -> Promises {
        Promises {
            store,
            place,
            known: None,
            clients: None,
            told: None,
            followed: 0,
            has_told: false,
            again: None,
            now: DateTime::from(std::time::SystemTime::UNIX_EPOCH),
            shows_each: false,
        }
    }

    fn follow(&mut self, cx: &mut Cx<Promises>) {
        self.followed += 1;
        (self.has_told, self.again) = (false, None);
        let (number, sender) = (self.followed, cx.sender());
        // A client that may use no app has asked, and was not let in.
        let count =
            |seen: told::Seen| seen.clients.iter().filter(|its| !its.apps.is_empty()).count();
        let heard = move |told: Option<Result<told::Seen, Text>>| {
            sender.send(PromisesCommand::Clients(number, told.map(|told| told.map(count))))
        };
        match told::pages(self.store.get().computer().actions.clone(), heard) {
            Ok(told) => self.told = Some(told),
            Err(why) => {
                self.clients = Some(Err(t!("computer-silent", why = why.to_string())));
                self.again = Some(cx.now().plus(OFTEN));
            }
        }
    }

    /// The lines of the month in which the page was opened.
    fn this_month<'a>(&self, went: &'a [Went]) -> Vec<&'a Went> {
        let first = self.now.date().first_of_month();
        went.iter().filter(|went| time(went.last).date() >= first).collect()
    }

    /// How often the system went to the internet and what for.
    fn sent(&self, went: &[Went]) -> Text {
        let month = self.this_month(went);
        let count: u64 = month.iter().map(|went| u64::from(went.times)).sum();
        let is_for = |what: What| month.iter().any(|went| went.what == what);
        let what = match [What::Time, What::Updates, What::Apps].map(is_for) {
            [true, true, true] => "all",
            [true, true, false] => "time-updates",
            [true, false, true] => "time-apps",
            [false, true, true] => "updates-apps",
            [true, false, false] => "time",
            [false, true, false] => "updates",
            [false, false, true] => "apps",
            [false, false, false] => return t!("promise-went-none"),
        };
        let what = t!("promise-what", what = what);
        // A record that began in this month counts from its first day.
        let first: Option<Date> = went.last().map(|went| time(went.last).date());
        match first.filter(|first| *first > self.now.date().first_of_month()) {
            Some(day) => {
                let day = format::month_day(day);
                t!("promise-went-since", day = day, count = count, what = what)
            }
            None => t!("promise-went", count = count, what = what),
        }
    }

    fn lines(&self, known: &Known) -> Vec<BoxLine<PromisesCommand>> {
        let built = || Some(t!("promise-is-built"));
        let looked = || Some(t!("promise-is-looked-at"));
        let (went, sent) = match &known.went {
            Ok(went) => (self.sent(went), built()),
            Err(why) => (t!("promise-went-unknown", why = why.clone()), None),
        };
        let each = known.went.as_ref().is_ok_and(|went| !went.is_empty()).then(|| {
            link(PromisesCommand::Each)
                .caption()
                .into_element()
                .accessible_name(t!("promise-each-spoken"))
        });
        let rules = link(WindowCommand::Go(search::PAGE.id));
        let rules = rules.words(t!("promise-search-rules")).caption();
        let (account, own) = match &known.account {
            Ok(Some(name)) => (t!("promise-account-here", name = Text::data(name)), looked()),
            Ok(None) => (t!("promise-account-not-here"), None),
            Err(why) => (t!("promise-account-unknown", why = why.clone()), None),
        };
        let (clients, ai) = match &self.clients {
            None => (t!("promise-ai-asking"), None),
            Some(Ok(count)) => (t!("promise-ai-count", count = *count), looked()),
            Some(Err(why)) => (t!("promise-ai-unknown", why = why.clone()), None),
        };
        let assistants = link(WindowCommand::Go(ai_assistants::ID));
        let assistants = assistants.words(t!("ai-assistants")).caption();
        vec![
            line("web-browser", t!("promise-sent"), went, each, sent).key("sent"),
            line("edit-find", t!("promise-search"), t!("promise-search-why"), Some(rules), built())
                .key("search"),
            line("avatar-default", t!("promise-account"), account, None::<Element<_>>, own)
                .key("account"),
            line("starred", t!("promise-ai"), clients, Some(assistants), ai).key("ai"),
        ]
    }

    /// Each time that the system went to the internet.
    fn each(&self, went: &[Went]) -> Dialog<PromisesCommand> {
        let lines = went.iter().map(|went| {
            let what = match went.what {
                What::Time => t!("promise-for-time"),
                What::Updates => t!("promise-for-updates"),
                What::Apps => t!("promise-for-apps"),
            };
            let (at, times) = (time(went.last), went.times);
            let said = col![
                text(what),
                text(t!("promise-times", count = times, time = format::time(at.time()))).caption(),
            ];
            box_line(said.spacing(2.0).read_as_one())
                .before(text(format::day(at.date(), self.now.date())).caption())
                .beside(text(Text::data(&went.to)).caption())
        });
        let content = col![
            title(t!("promise-each-title"), TextStyle::heading(), 1),
            text(t!("promise-each-says")),
            text(t!("promise-each-apps")).caption(),
            scroll(line_box(lines)).max_height(LIST),
            text(t!("promise-each-not")).caption(),
        ];
        dialog(content.spacing(10.0).width(Length::Fill))
            .width(DIALOG)
            .button(PromisesCommand::Close)
            .on_cancel(PromisesCommand::Close)
    }
}

/// A promise with what shows it, where it is seen, and what "kept" says when
/// it is asked, if it stands there.
fn line(
    icon: &'static str,
    promise: Text,
    shown: Text,
    seen: Option<impl IntoElement<PromisesCommand>>,
    kept: Option<Text>,
) -> BoxLine<PromisesCommand> {
    let shown = text(shown).caption().into_element().key("shown");
    let seen = seen.map(|seen| seen.into_element().key("seen"));
    let shown = wrap(std::iter::once(shown).chain(seen).collect::<Vec<_>>()).spacing(8.0);
    let kept = kept.map_or_else(Element::empty, |says| {
        let kept = badge(t!("promise-kept")).tone(BadgeTone::Ok).into_element();
        kept.accessible_name(t!("promise-kept-spoken", says = says.clone())).tooltip(says)
    });
    box_line(col![text(promise), shown].spacing(2.0)).icon(decorative(icon)).at_end(kept)
}

/// Reads the record at `files` and whose account the person `uid` has in the
/// file `passwd`, on a thread that may wait.
fn read(files: &[PathBuf], passwd: &std::path::Path, uid: u32) -> Known {
    let said = |error: std::io::Error| Text::data(&error.to_string());
    let went = files.iter().map(|file| went_out::read(file)).collect::<Result<Vec<_>, _>>();
    let went = went.map(|went| {
        let mut went = went.concat();
        went.sort_by_key(|went| std::cmp::Reverse(went.last));
        went
    });
    let account = std::fs::read_to_string(passwd).map(|passwd| {
        let users = accounts::users(&passwd);
        users.entries().find(|user| user.uid == uid).map(|user| user.name.clone())
    });
    Known { went: went.map_err(said), account: account.map_err(said) }
}

impl Leaves for Promises {
    /// Nothing is followed while the page does not show, and all of it is read
    /// anew when it does again.
    fn leaves(&mut self) {
        (self.known, self.clients, self.told, self.again) = (None, None, None, None);
        self.shows_each = false;
    }
}

impl Component for Promises {
    type Command = PromisesCommand;

    fn start(&self, cx: &mut Cx<Promises>) {
        cx.run_next(PromisesCommand::Look);
    }

    fn subscriptions(&self) -> Subscriptions<PromisesCommand> {
        subscriptions![
            changes(&self.place, PromisesCommand::Look),
            self.again.map(|again| at(again, |_| PromisesCommand::Look)),
        ]
    }

    fn view(&self) -> Element<PromisesCommand> {
        let Some(known) = &self.known else {
            return text(t!("promise-reading")).caption().into_element();
        };
        let each = known.went.as_ref().ok().filter(|_| self.shows_each);
        line_box(self.lines(known)).into_element().dialog(each.map(|went| self.each(went)))
    }

    fn run(&mut self, command: PromisesCommand, cx: &mut Cx<Promises>) {
        match command {
            PromisesCommand::Look if self.place.get().on(super::ID).is_none() => {}
            PromisesCommand::Look => {
                self.now = cx.now();
                let computer = self.store.get().computer().clone();
                let uid = sysapi::process::uid();
                let work = move || read(&computer.went_out, &computer.household.passwd, uid);
                cx.spawn_blocking(work, |known| PromisesCommand::Read(Box::new(known)));
                self.follow(cx);
            }
            PromisesCommand::Read(known) => self.known = Some(*known),
            PromisesCommand::Clients(number, told) if number == self.followed => match told {
                Some(clients) => (self.has_told, self.clients) = (true, Some(clients)),
                None => {
                    // One that told a number and then went, as after an update,
                    // is asked again before the page says that it is gone.
                    if !self.has_told {
                        self.clients = Some(Err(t!("ai-silent")));
                    }
                    (self.told, self.again) = (None, Some(cx.now().plus(OFTEN)));
                }
            },
            PromisesCommand::Clients(..) => {}
            PromisesCommand::Each => self.shows_each = true,
            PromisesCommand::Close => self.shows_each = false,
        }
    }
}
