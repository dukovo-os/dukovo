// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that installs an app from its file (ADR 1228). bundled(8)
//! unpacks and checks the file, and the sheet shows what it says: who made
//! the app, what it may do, and for whom it is to be installed. What cannot
//! be installed says why.
//!
//! bundled waits for the person's answer as long as the sheet is open.
//! Whoever closes it, or the window with it, said no.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::Subscription;
use dukui::format;
use dukui::prelude::*;
use file_kit::work::Asked;
use file_work::plan::{Act, Item as Planned};
use uninstall::ELEVATE;
use uninstall::install::{self, Adds, May, Offer, Question, Refusal, Trust};

use super::OnOpening;
use crate::commands::AtlasCommand;
use crate::look::{Ground, ground};
use crate::window::{Atlas, QUIET, Sheet};
use crate::words::plain_day;

/// How wide the sheet is, in points.
const WIDTH: f64 = 420.0;
/// How large the picture beside the app's name is, and one beside something
/// that it may do, in points.
const ICON: f64 = 36.0;
const SMALL: f64 = 18.0;
/// The highest that the list of what it may do is, in points.
const HIGHEST: f64 = 208.0;

/// The permissions with which an app sees files that nobody handed it,
/// beside those of files and those that administer. What debugs the person's
/// other programs reads what those have open.
const SEES_ALL: [&str; 2] = ["runs-with-your-access", "processes.debug"];

/// The number of the sheet that opens next.
static NUMBERS: AtomicU64 = AtomicU64::new(1);

/// For whom an app is installed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum InstallFor {
    /// The person alone.
    #[default]
    Me,
    /// Everyone on this computer, for which an administrator is asked.
    Everyone,
}

/// The sheet while it is open.
#[derive(Clone, Debug)]
pub struct Installing {
    number: u64,
    path: String,
    stage: Stage,
    whose: InstallFor,
    /// Whether the file goes to the Trash once the app is installed.
    trash: bool,
    /// What bundled waits to hear, while it does.
    question: Option<Question>,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// bundled unpacks and checks it, which shows once it has taken `long`.
    Looks { long: bool },
    /// This can be installed.
    Offers(Box<Offer>),
    /// It is being installed.
    Installs(Box<Offer>),
    /// It cannot be, for this reason.
    Refused(Refusal),
    /// The app with this name was not, for this reason.
    Failed(String, Text),
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnInstall {
    /// The file is still looked at after a while.
    Looks,
    /// What the file of the sheet with this number is, or why it is nothing
    /// to install.
    Offered(u64, Result<(Box<Offer>, Option<Question>), Refusal>),
    /// For whom it is to be installed.
    Whose(InstallFor),
    /// Whether the file goes to the Trash afterwards.
    Trash(bool),
    /// Install it, for everyone or for the person alone.
    Go(InstallFor),
    /// The file that cannot be installed goes to the Trash.
    Throw,
    /// Leave it.
    Leave {
        /// Whether nothing is given up with it, since it cannot be installed.
        close: bool,
    },
    /// The app of the sheet with this number was installed, or was not.
    Ended(u64, Result<(), Text>),
}

fn says(said: OnInstall) -> AtlasCommand {
    AtlasCommand::Opening(OnOpening::Install(said))
}

impl OnInstall {
    /// The words of its button.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        Some(match self {
            OnInstall::Whose(_) => t!("atlas-install-whose"),
            OnInstall::Trash(_) => t!("atlas-install-trash"),
            OnInstall::Go(_) => t!("atlas-install-go"),
            OnInstall::Throw => t!("atlas-install-throw"),
            OnInstall::Leave { close: true } => t!("atlas-reply-close"),
            OnInstall::Leave { close: false } => t!("atlas-reply-cancel"),
            _ => return None,
        })
    }
}

impl Installing {
    /// Whether `said` can be said now, and why not.
    #[must_use]
    pub fn state(&self, said: &OnInstall) -> CommandState {
        match (&self.stage, said) {
            (Stage::Installs(_), _) => CommandState::unavailable(t!("atlas-install-under-way")),
            (Stage::Looks { .. }, OnInstall::Go(_)) => {
                CommandState::unavailable(t!("atlas-install-looks-still"))
            }
            _ => CommandState::available(),
        }
    }

    /// What it waits for as long as the file is looked at.
    #[must_use]
    pub fn looks(&self) -> Option<Subscription<AtlasCommand>> {
        let is_quiet = self.stage == Stage::Looks { long: false };
        is_quiet.then(|| after(QUIET, |_| says(OnInstall::Looks)).key(self.number))
    }

    /// The sheet's window, once there is something to say.
    #[must_use]
    pub fn dialog(&self) -> Option<Dialog<AtlasCommand>> {
        match &self.stage {
            Stage::Looks { long: false } => None,
            Stage::Looks { long: true } => {
                let name = file_work::split(&self.path).map_or(&*self.path, |(_, name)| name);
                let name = shown(name);
                let leave = says(OnInstall::Leave { close: false });
                Some(
                    task_dialog(t!("atlas-install-looks", name = name))
                        .icon("package-x-bundle")
                        .on_cancel(leave),
                )
            }
            Stage::Offers(offer) => Some(self.offers(offer, false)),
            Stage::Installs(offer) => Some(self.offers(offer, true)),
            Stage::Refused(why) => {
                let dialog = task_dialog(t!("atlas-install-refused"))
                    .icon("dialog-error")
                    .button(says(OnInstall::Throw))
                    .on_cancel(says(OnInstall::Leave { close: true }))
                    .cancel_words(t!("atlas-reply-close"))
                    .cancel_by_default();
                Some(match why {
                    Refusal::Changed(what) => {
                        dialog.content(t!("atlas-install-refused-changed")).details(what.clone())
                    }
                    Refusal::For(why) => dialog.content(why.clone()),
                })
            }
            Stage::Failed(name, why) => Some(
                task_dialog(t!("atlas-install-failed", name = shown(name)))
                    .icon("dialog-error")
                    .content(why.clone())
                    .on_cancel(says(OnInstall::Leave { close: true }))
                    .cancel_words(t!("atlas-reply-close")),
            ),
        }
    }

    /// The sheet that shows `offer`, or that it is being installed.
    fn offers(&self, offer: &Offer, installs: bool) -> Dialog<AtlasCommand> {
        let picture = |name, size| {
            icon::decorative(name).width(Length::Fixed(size)).height(Length::Fixed(size))
        };
        let name =
            t!("atlas-install-name", name = shown(&offer.name), version = shown(&offer.version));
        let from = from(offer);
        let words = col![text(name).heading(), text(from).caption()].spacing(Space::Tight);
        let head = row![picture("package-x-bundle", ICON), words.width(Length::Fill)]
            .spacing(Space::Related)
            .align(Align::Center);
        let update = offer.installed.as_ref().filter(|now| **now != offer.version);
        let update = update.map(|now| text(t!("atlas-install-update", now = shown(now))));
        let may = col(may(offer).into_iter().enumerate().map(|(at, (name, lets, why))| {
            let why = why.map(|why| text(why).caption());
            row![picture(name, SMALL), col![text(lets), why].width(Length::Fill)]
                .spacing(Space::Related)
                .align(Align::Center)
                .padding(Space::Tight)
                .key(at)
        }));
        let may = scroll(may.width(Length::Fill)).max_height(HIGHEST);
        let whose = if offer.everyone_alone {
            text(t!("atlas-install-everyone-alone")).into_element()
        } else {
            choice(self.whose, |whose| says(OnInstall::Whose(whose))).radio().into_element()
        };
        let under_way = installs.then(|| text(t!("atlas-install-installs")).caption());
        let content = col![
            head,
            update,
            col![
                text(t!("atlas-install-may")).group_header(),
                ground(Ground::Card { chosen: false }, may.padding(1.0)),
            ]
            .spacing(Space::Tight),
            whose,
            toggle(self.trash, |trash| says(OnInstall::Trash(trash))),
            under_way,
        ];
        let sheet = dialog(content.spacing(Space::Related))
            .width(WIDTH)
            .button(says(OnInstall::Go(self.whose)))
            .on_cancel(says(OnInstall::Leave { close: false }));
        match offer.trust {
            // Enter pressed too soon installs nothing whose maker is unknown.
            Trust::New | Trust::Other => sheet.cancel_by_default(),
            Trust::Catalog(_) | Trust::Own | Trust::Known(_) => sheet,
        }
    }
}

/// `words` that the app says of itself, with a box for each character that
/// nobody sees.
fn shown(words: &str) -> String {
    format::file_name(words).into_owned()
}

/// Whose app it is, how that is known, and how large it is.
fn from(offer: &Offer) -> Text {
    let publisher = shown(&offer.publisher);
    let from = match &offer.trust {
        Trust::Catalog(catalog) => {
            let catalog = shown(catalog);
            t!("atlas-install-from-catalog", publisher = publisher, catalog = catalog)
        }
        Trust::Own => t!("atlas-install-from-own"),
        Trust::Known(Some(since)) => {
            let day = plain_day(since.date(), dukui::system::now().date());
            t!("atlas-install-from-known", publisher = publisher, day = day)
        }
        Trust::Known(None) => t!("atlas-install-from-known-key", publisher = publisher),
        Trust::New => t!("atlas-install-from-new", publisher = publisher),
        Trust::Other => t!("atlas-install-from-other", publisher = publisher),
    };
    t!("atlas-install-from", from = from, size = format::file_size(offer.size))
}

/// What the app may do: the icon of each line, its words, and what for, in
/// the app's own words.
fn may(offer: &Offer) -> Vec<(&'static str, Text, Option<Text>)> {
    let line = |May { name, lets, why }: &May| {
        let icon = match name.split('.').next() {
            Some("network") => "web-browser",
            Some("files") => "folder",
            Some("admin") => "shield",
            _ if SEES_ALL.contains(&&**name) => "folder",
            _ => "dialog-success",
        };
        (icon, Text::data(lets), why.as_ref().map(|why| Text::data(&shown(why))))
    };
    // What administers the computer reads the disks, or starts what reads them,
    // as a service or for an account that it makes.
    let sees = |May { name, .. }: &May| {
        ["files.", "admin."].iter().any(|kind| name.starts_with(kind))
            || SEES_ALL.contains(&&**name)
    };
    let keeps = ("dialog-success", t!("atlas-install-may-keep"), None);
    let blind = ("dialog-blocked", t!("atlas-install-may-not-see"), None);
    let blind = (!offer.may.iter().any(sees)).then_some(blind);
    let may = [keeps].into_iter().chain(offer.may.iter().map(line));
    may.chain(blind).chain(added(&offer.adds)).collect()
}

/// What the app adds to the system, a line each as [`may`]'s are. What waits
/// for the person's word says so.
fn added(adds: &Adds) -> Vec<(&'static str, Text, Option<Text>)> {
    const ICON: &str = "list-add";
    let names = |names: &[String]| {
        let names: Vec<String> = names.iter().map(|name| shown(name)).collect();
        (!names.is_empty()).then(|| Text::data(&names.join(", ")))
    };
    let mut lines = Vec::new();
    let actions = adds.file_actions.iter();
    lines.extend(
        actions.map(|name| (ICON, t!("atlas-install-adds-line", name = shown(name)), None)),
    );
    let links = names(&adds.links);
    lines.extend(links.map(|its| ("web-browser", t!("atlas-install-adds-links"), Some(its))));
    lines.extend(adds.start.then(|| (ICON, t!("atlas-install-adds-start"), None)));
    let search = adds.search.as_ref();
    lines.extend(
        search.map(|word| (ICON, t!("atlas-install-adds-search", word = shown(word)), None)),
    );
    lines.extend(adds.shortcuts.iter().map(|(keys, does)| {
        let does = Text::data(&shown(does));
        (ICON, t!("atlas-install-adds-keys", keys = shown(keys)), Some(does))
    }));
    let notices = names(&adds.notices);
    lines.extend(notices.map(|its| (ICON, t!("atlas-install-adds-notices"), Some(its))));
    let pages = names(&adds.settings);
    lines.extend(pages.map(|its| (ICON, t!("atlas-install-adds-settings"), Some(its))));
    lines
}

impl Atlas {
    /// Has bundled look at the app in the file at `path`, and opens the
    /// sheet that shows it.
    pub(super) fn offer_to_install(&mut self, path: String, cx: &mut Cx<Atlas>) {
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let socket = Arc::clone(self.common.get().bundled());
        let file = path.clone();
        let look = move || {
            let file = File::open(&file)
                .map_err(|why| t!("atlas-install-not-read", why = why.to_string()))?;
            let (offer, question) = install::offer(&socket, &file)?;
            Ok((Box::new(offer), question))
        };
        cx.spawn_blocking(look, move |offered| says(OnInstall::Offered(number, offered)))
            .replacing("install.look");
        let stage = Stage::Looks { long: false };
        let whose = InstallFor::Me;
        self.sheet = Some(Sheet::Install(Installing {
            number,
            path,
            stage,
            whose,
            trash: true,
            question: None,
        }));
    }

    /// Something was said in the sheet that installs an app, or of it.
    pub(super) fn installing(&mut self, said: OnInstall, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Install(sheet)) = &mut self.sheet else { return };
        match said {
            OnInstall::Looks => {
                if let Stage::Looks { long } = &mut sheet.stage {
                    *long = true;
                }
            }
            OnInstall::Offered(number, Ok((offer, question))) if number == sheet.number => {
                if offer.everyone_alone {
                    sheet.whose = InstallFor::Everyone;
                }
                sheet.question = question;
                sheet.stage = match &offer.refusal {
                    Some(why) => Stage::Refused(why.clone().into()),
                    None => Stage::Offers(offer),
                };
            }
            OnInstall::Offered(number, Err(why)) if number == sheet.number => {
                sheet.stage = Stage::Refused(why);
            }
            OnInstall::Whose(whose) => sheet.whose = whose,
            OnInstall::Trash(trash) => sheet.trash = trash,
            OnInstall::Go(whose) => sheet.go(whose, cx),
            OnInstall::Throw => {
                let path = sheet.path.clone();
                self.sheet = None;
                self.ask(&Act::Trash, vec![Planned::new(path)], cx);
            }
            OnInstall::Leave { .. } if matches!(sheet.stage, Stage::Installs(_)) => {}
            OnInstall::Leave { .. } => self.sheet = None,
            OnInstall::Ended(number, done) if number == sheet.number => {
                match (&sheet.stage, done) {
                    (Stage::Installs(offer), Err(why)) => {
                        sheet.stage = Stage::Failed(offer.name.clone(), why);
                    }
                    (_, Err(why)) => sheet.stage = Stage::Refused(why.into()),
                    (_, Ok(())) => self.installed(cx),
                }
            }
            // Of a sheet that was left meanwhile.
            OnInstall::Offered(..) | OnInstall::Ended(..) => {}
        }
    }

    /// The app of the sheet is installed.
    fn installed(&mut self, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Install(Installing { path, stage, trash, .. })) = self.sheet.take() else {
            return;
        };
        let Stage::Installs(offer) = stage else { return };
        let done = t!("atlas-install-done", name = shown(&offer.name));
        cx.show_note(done.clone());
        if trash {
            let file = vec![Planned::new(path)];
            let asked = Asked::new(&Act::Trash, &file, self.used().place().clone());
            // That the file went is said in the place of the note.
            self.ask_for(asked.after(done), file, cx);
        }
    }
}

impl Installing {
    /// Has the app installed for `whose`.
    fn go(&mut self, whose: InstallFor, cx: &mut Cx<Atlas>) {
        let Stage::Offers(offer) = &self.stage else { return };
        let Some(question) = self.question.take() else { return };
        self.whose = whose;
        let (path, sha256, number) = (self.path.clone(), offer.sha256.clone(), self.number);
        let install = move || match whose {
            InstallFor::Me => question.agree(),
            InstallFor::Everyone => {
                // For the person alone it is a no.
                drop(question);
                install::install_for_everyone(Path::new(ELEVATE), Path::new(&path), &sha256)
            }
        };
        // It goes on if the window closes, since the person said yes.
        cx.spawn_blocking(install, move |done| says(OnInstall::Ended(number, done)))
            .latest(("install", number));
        self.stage = Stage::Installs(offer.clone());
        cx.announce(t!("atlas-install-installs"));
    }
}
