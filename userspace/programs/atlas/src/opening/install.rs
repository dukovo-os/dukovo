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
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use dukui::prelude::*;
use dukui::{Subscription, format};
use file_kit::names;
use file_work::plan::{Act, Item as Planned};
use uninstall::ELEVATE;
use uninstall::install::{self, May, Offer, Trust};

use super::OnOpening;
use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::look::{Ground, Inset, ground};
use crate::window::{Atlas, Sheet};
use crate::words::plain_day;

/// How wide the sheet is, in points.
const WIDTH: f64 = 420.0;
/// How large the picture beside the app's name is, and one beside something
/// that it may do, in points.
const ICON: f64 = 36.0;
const SMALL: f64 = 18.0;
/// The highest that the list of what it may do is, in points.
const HIGHEST: f64 = 208.0;
/// How long the file is looked at before the sheet says so: most are done
/// sooner, and show at once what they are.
const LOOK_AFTER: Duration = Duration::from_millis(400);

/// The permissions with which an app sees files that nobody handed it,
/// beside those of files.
const SEES_ALL: [&str; 2] = ["runs-with-your-access", "admin.users-files"];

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
    /// What bundled waits for.
    answer: Sender<bool>,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// bundled unpacks and checks it, for a while already or not.
    Looks { long: bool },
    /// This can be installed.
    Offers(Box<Offer>),
    /// It is being installed.
    Installs(Box<Offer>),
    /// It cannot be, for this reason.
    Refused(Text),
    /// The app with this name was not, for this reason.
    Failed(String, Text),
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnInstall {
    /// Looking at the file takes a while.
    TakesLong,
    /// What the file of the sheet with this number is.
    Offered(u64, Box<Offer>),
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
    /// The app of the sheet with this number was installed for them, or was
    /// not.
    Ended(u64, InstallFor, Result<(), Text>),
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
        let is_new = self.stage == Stage::Looks { long: false };
        is_new.then(|| every(LOOK_AFTER, |_| says(OnInstall::TakesLong)))
    }

    /// The sheet's window, once there is something to say.
    #[must_use]
    pub fn dialog(&self, common: &Common) -> Option<Dialog<AtlasCommand>> {
        match &self.stage {
            Stage::Looks { long: false } => None,
            Stage::Looks { long: true } => {
                let name = file_work::split(&self.path).map_or(&*self.path, |(_, name)| name);
                let name = names::shown(name).into_owned();
                let leave = says(OnInstall::Leave { close: false });
                Some(
                    task_dialog(t!("atlas-install-looks", name = name))
                        .icon("package-x-bundle")
                        .on_cancel(leave),
                )
            }
            Stage::Offers(offer) => Some(self.offers(offer, false, common)),
            Stage::Installs(offer) => Some(self.offers(offer, true, common)),
            Stage::Refused(why) => Some(
                task_dialog(t!("atlas-install-refused"))
                    .icon("dialog-error")
                    .content(why.clone())
                    .button(says(OnInstall::Throw))
                    .on_cancel(says(OnInstall::Leave { close: true }))
                    .cancel_by_default(),
            ),
            Stage::Failed(name, why) => Some(
                task_dialog(t!("atlas-install-failed", name = &**name))
                    .icon("dialog-error")
                    .content(why.clone())
                    .on_cancel(says(OnInstall::Leave { close: true })),
            ),
        }
    }

    /// The sheet that shows `offer`, or that it is being installed.
    fn offers(&self, offer: &Offer, installs: bool, common: &Common) -> Dialog<AtlasCommand> {
        let picture = |name, size| {
            icon::decorative(name).width(Length::Fixed(size)).height(Length::Fixed(size))
        };
        let name = t!("atlas-install-name", name = &*offer.name, version = &*offer.version);
        let from = from(offer, common);
        let words = col![text(name).heading(), text(from).caption()].spacing(Space::Tight);
        let head = row![picture("package-x-bundle", ICON), words.width(Length::Fill)]
            .spacing(Space::Related)
            .align(Align::Center);
        let update = offer.installed.as_ref().filter(|now| **now != offer.version);
        let update = update.map(|now| text(t!("atlas-install-update", now = &**now)));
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
                ground(Ground::Card { chosen: false }, Inset::of(1.0, 1.0).around(may)),
            ]
            .spacing(Space::Tight),
            whose,
            toggle(self.trash, |trash| says(OnInstall::Trash(trash))),
            under_way,
        ];
        dialog(content.spacing(Space::Related))
            .width(WIDTH)
            .button(says(OnInstall::Go(self.whose)))
            .on_cancel(says(OnInstall::Leave { close: false }))
    }
}

/// Whose app it is, how that is known, and how large it is.
fn from(offer: &Offer, common: &Common) -> Text {
    let publisher = &*offer.publisher;
    let from = match &offer.trust {
        Trust::Catalog(catalog) => {
            t!("atlas-install-from-catalog", publisher = publisher, catalog = &**catalog)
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
    t!("atlas-install-from", from = from, size = names::size(offer.size, common.units()))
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
        (icon, Text::data(lets), why.as_ref().map(|why| Text::data(why)))
    };
    let sees = |May { name, .. }: &May| name.starts_with("files.") || SEES_ALL.contains(&&**name);
    let keeps = ("dialog-success", t!("atlas-install-may-keep"), None);
    let blind = ("dialog-blocked", t!("atlas-install-may-not-see"), None);
    let blind = (!offer.may.iter().any(sees)).then_some(blind);
    [keeps].into_iter().chain(offer.may.iter().map(line)).chain(blind).collect()
}

impl Atlas {
    /// Has bundled look at the app in the file at `path`, and opens the
    /// sheet that shows it.
    pub(super) fn offer_to_install(&mut self, path: String, cx: &mut Cx<Atlas>) {
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let (answer, agreed) = mpsc::channel();
        let socket = Arc::clone(self.common.get().bundled());
        let (sender, file) = (cx.sender(), path.clone());
        let install = move || {
            let file = File::open(&file)
                .map_err(|why| t!("atlas-install-not-read", why = why.to_string()))?;
            let offered = |offer| {
                sender.send(says(OnInstall::Offered(number, Box::new(offer))));
            };
            install::install(&socket, &file, offered, &agreed)
        };
        // Once the person said yes it goes on, if the window closes too.
        cx.spawn_blocking(install, move |done| {
            says(OnInstall::Ended(number, InstallFor::Me, done))
        })
        .latest(("install", number));
        let stage = Stage::Looks { long: false };
        let whose = InstallFor::Me;
        self.sheet =
            Some(Sheet::Install(Installing { number, path, stage, whose, trash: true, answer }));
    }

    /// Something was said in the sheet that installs an app, or of it.
    pub(super) fn installing(&mut self, said: OnInstall, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Install(sheet)) = &mut self.sheet else { return };
        match said {
            OnInstall::TakesLong => {
                if let Stage::Looks { long } = &mut sheet.stage {
                    *long = true;
                }
            }
            OnInstall::Offered(number, offer) if number == sheet.number => {
                if offer.everyone_alone {
                    sheet.whose = InstallFor::Everyone;
                }
                sheet.stage = match &offer.refusal {
                    Some(why) => Stage::Refused(why.clone()),
                    None => Stage::Offers(offer),
                };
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
            OnInstall::Ended(number, whose, done) if number == sheet.number => {
                match (&sheet.stage, done) {
                    // bundled was told no for the person alone, since
                    // everyone is to have it.
                    (Stage::Installs(_), _) if whose != sheet.whose => {}
                    // Why was said with what it is already.
                    (Stage::Refused(_), _) => {}
                    (Stage::Installs(offer), Err(why)) => {
                        sheet.stage = Stage::Failed(offer.name.clone(), why);
                    }
                    (_, Err(why)) => sheet.stage = Stage::Refused(why),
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
        if let Stage::Installs(offer) = stage {
            cx.show_note(t!("atlas-install-done", name = offer.name));
        }
        if trash {
            self.ask(&Act::Trash, vec![Planned::new(path)], cx);
        }
    }
}

impl Installing {
    /// Has the app installed for `whose`.
    fn go(&mut self, whose: InstallFor, cx: &mut Cx<Atlas>) {
        let Stage::Offers(offer) = &self.stage else { return };
        self.whose = whose;
        // It ends without an answer only if it said why itself.
        let _ = self.answer.send(whose == InstallFor::Me);
        if whose == InstallFor::Everyone {
            let (path, sha256, number) = (self.path.clone(), offer.sha256.clone(), self.number);
            let install = move || {
                install::install_for_everyone(Path::new(ELEVATE), Path::new(&path), &sha256)
            };
            cx.spawn_blocking(install, move |done| says(OnInstall::Ended(number, whose, done)))
                .latest(("install-for-everyone", number));
        }
        self.stage = Stage::Installs(offer.clone());
        cx.announce(t!("atlas-install-installs"));
    }
}
