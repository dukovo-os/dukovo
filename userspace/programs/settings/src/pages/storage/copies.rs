// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The copies of earlier versions: how often they are made and how long they
//! are kept, by snap.toml(5), and the way for an administrator to change
//! that with snap(1).
//!
//! How much room they take is not said: they share it with the files as they
//! are now, and the filesystem does not count what is theirs alone.

use std::io;
use std::path::{Path, PathBuf};

use dukui::Attributes;
use dukui::prelude::*;
use file_versions::{Rule, Settings};
use file_work::is_in;

use crate::computer::{self, Outcome};
use crate::look::{Face, press};
use crate::store::Store;
use crate::whole::Changing;

/// How long the copies are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Term {
    Week,
    Month,
    Quarter,
    Year,
}

impl Term {
    /// All of them, with how many weeks keep their newest copy.
    const ALL: [(Term, usize); 4] =
        [(Term::Week, 0), (Term::Month, 4), (Term::Quarter, 13), (Term::Year, 52)];

    /// How many days keep theirs with each of them.
    const DAYS: usize = 7;

    /// The one that `rule` is, if it is one of them.
    fn of(rule: &Rule) -> Option<Term> {
        let all = Term::ALL.into_iter().filter(|_| rule.daily == Term::DAYS);
        all.into_iter().find(|(_, weeks)| *weeks == rule.weekly).map(|(term, _)| term)
    }

    fn words(self) -> Text {
        match self {
            Term::Week => t!("earlier-week"),
            Term::Month => t!("earlier-month"),
            Term::Quarter => t!("earlier-quarter"),
            Term::Year => t!("earlier-year"),
        }
    }

    /// The command that has them kept so long.
    fn command(self) -> [String; 6] {
        let weeks = Term::ALL.iter().find(|(term, _)| *term == self).map_or(0, |(_, weeks)| *weeks);
        let (days, weeks) = (Term::DAYS.to_string(), weeks.to_string());
        ["snap", "set", "--daily", &days, "--weekly", &weeks].map(str::to_owned)
    }
}

/// How long `rule` keeps a copy at the longest.
fn kept_for(rule: &Rule) -> Text {
    if let Some(term) = Term::of(rule) {
        return term.words();
    }
    if rule.weekly * 7 > rule.daily {
        t!("earlier-weeks", count = rule.weekly)
    } else if rule.daily * 24 >= rule.hourly {
        t!("earlier-days", count = rule.daily)
    } else {
        t!("earlier-hours", count = rule.hourly)
    }
}

/// What the page says of `settings` to the person whose home is `home`.
fn said(settings: &Settings, home: &str) -> Text {
    if !settings.places.iter().any(|place| is_in(home, place)) {
        return t!("earlier-none");
    }
    let time = kept_for(&settings.rule);
    if settings.rule.hourly > 0 {
        t!("earlier-every-hour", time = time)
    } else {
        t!("earlier-every-day", time = time)
    }
}

/// What is told and done here.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum CopiesCommand {
    /// The file changed.
    Look,
    /// What it says, or why it cannot be read.
    Read(Result<Settings, String>),
    /// How long they are kept is to be changed: asks.
    Ask,
    /// They are kept so long.
    Keep(Keeps),
    /// They will be, or why not.
    Kept(Outcome),
    /// The person left the question without an answer.
    Leave,
}

/// An answer to the question, which is a command of its own for each, so that
/// each has its own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Keeps(Term);

impl Commands for CopiesCommand {
    fn id(&self) -> &'static str {
        match self {
            CopiesCommand::Look => "copies.look",
            CopiesCommand::Read(_) => "copies.read",
            CopiesCommand::Ask => "copies.ask",
            CopiesCommand::Keep(_) => "copies.keep",
            CopiesCommand::Kept(_) => "copies.kept",
            CopiesCommand::Leave => "copies.leave",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            CopiesCommand::Look | CopiesCommand::Read(_) | CopiesCommand::Kept(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            CopiesCommand::Ask => Some(t!("earlier-change")),
            CopiesCommand::Keep(Keeps(term)) => Some(t!("earlier-keep", time = term.words())),
            _ => None,
        }
    }
}

/// The line.
pub(super) struct Copies {
    store: Shared<Store>,
    file: PathBuf,
    elevate: PathBuf,
    home: String,
    /// What the file says, once it was read.
    settings: Option<Result<Settings, String>>,
    asks: bool,
    /// Whether an administrator is being asked for.
    is_busy: bool,
}

fn read(file: &Path) -> Result<Settings, String> {
    Settings::read_at(file).map_err(|error: io::Error| error.to_string())
}

impl Copies {
    pub(super) fn new(shared: &Shared<Store>) -> Copies {
        let store = shared.get();
        let computer = store.computer();
        Copies {
            store: shared.clone(),
            file: computer.snap.clone(),
            elevate: computer.elevate.clone(),
            home: store.home().to_string_lossy().into_owned(),
            settings: None,
            asks: false,
            is_busy: false,
        }
    }

    fn look(&self, cx: &mut Cx<Copies>) {
        let file = self.file.clone();
        cx.spawn_blocking(move || read(&file), CopiesCommand::Read);
    }

    fn dialog() -> Dialog<CopiesCommand> {
        let dialog = task_dialog(t!("earlier-ask"))
            .icon("folder-snapshots")
            .content(t!("earlier-ask-line"))
            .on_cancel(CopiesCommand::Leave);
        let links = Term::ALL.into_iter().map(|(term, _)| CopiesCommand::Keep(Keeps(term)));
        links.fold(dialog, Dialog::command_link)
    }
}

impl Component for Copies {
    type Command = CopiesCommand;

    fn start(&self, cx: &mut Cx<Copies>) {
        self.look(cx);
    }

    fn subscriptions(&self) -> Subscriptions<CopiesCommand> {
        subscriptions![watch(FileRef::at(&self.file), |_| CopiesCommand::Look)]
    }

    fn view(&self) -> Element<CopiesCommand> {
        let line = match &self.settings {
            // It takes a moment, and is not worth a word.
            None => Text::verbatim(""),
            Some(Ok(settings)) => said(settings, &self.home),
            Some(Err(why)) => t!("earlier-unread", why = why.clone()),
        };
        let link = press(Face::Word, t!("earlier-change"), CopiesCommand::Ask);
        let link = link.dimmed(self.is_busy.then(|| t!("earlier-busy")));
        let share =
            matches!(&self.settings, Some(Ok(_))).then(|| text(t!("earlier-share")).caption());
        col![wrap![text(line), link].spacing(Space::Tight), share]
            .spacing(Space::Tight)
            .dialog(self.asks.then(Copies::dialog))
    }

    fn command_state(&self, command: &CopiesCommand) -> CommandState {
        let now = self.settings.as_ref().and_then(|read| read.as_ref().ok());
        match command {
            CopiesCommand::Keep(Keeps(term))
                if now.is_some_and(|now| Term::of(&now.rule) == Some(*term)) =>
            {
                CommandState::unavailable(t!("earlier-so-now"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: CopiesCommand, cx: &mut Cx<Copies>) {
        match command {
            CopiesCommand::Look => self.look(cx),
            CopiesCommand::Read(settings) => self.settings = Some(settings),
            CopiesCommand::Ask => self.asks = true,
            CopiesCommand::Leave => self.asks = false,
            CopiesCommand::Keep(Keeps(term)) => {
                (self.asks, self.is_busy) = (false, true);
                let elevate = self.elevate.clone();
                let [.., days, _, weeks] = term.command();
                let sets = [("copies.daily", days), ("copies.weekly", weeks)];
                let sets = sets.map(|(key, to)| (key.to_owned(), to));
                let changing = Changing::by_administrator(&self.store.get(), sets);
                let ask = move || {
                    changing.made_by(|| computer::as_administrator(&elevate, &term.command()))
                };
                cx.spawn_blocking(ask, CopiesCommand::Kept);
            }
            CopiesCommand::Kept(outcome) => {
                self.is_busy = false;
                match outcome {
                    Outcome::Done => self.look(cx),
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => {
                        cx.show_note(t!("not-changed", why = why));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(hourly: usize, daily: usize, weekly: usize) -> Rule {
        Rule { hourly, daily, weekly }
    }

    #[test]
    fn the_time_a_copy_is_kept_has_words() {
        for (rule, words) in [
            (rule(24, 7, 4), t!("earlier-month")),
            (rule(0, 7, 0), t!("earlier-week")),
            (rule(24, 7, 13), t!("earlier-quarter")),
            (rule(24, 7, 52), t!("earlier-year")),
            (rule(24, 14, 4), t!("earlier-weeks", count = 4)),
            (rule(24, 60, 4), t!("earlier-days", count = 60)),
            (rule(24, 0, 0), t!("earlier-hours", count = 24)),
        ] {
            assert_eq!(kept_for(&rule), words, "{rule:?}");
        }
    }

    #[test]
    fn the_command_sets_what_the_words_say() {
        for (term, weeks) in Term::ALL {
            let command = term.command();
            assert_eq!(command[..4], ["snap", "set", "--daily", "7"]);
            assert_eq!(command[5], weeks.to_string());
            assert_eq!(Term::of(&rule(24, Term::DAYS, weeks)), Some(term));
        }
    }

    #[test]
    fn a_home_in_no_place_has_no_copies() {
        let settings = Settings::default();
        assert_eq!(
            said(&settings, "/users/dana"),
            t!("earlier-every-hour", time = t!("earlier-month"))
        );
        assert_eq!(said(&settings, "/volumes/sdb1/dana"), t!("earlier-none"));
    }
}
