// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps added to the Super menu, such as the web apps of a
//! browser (ADR 1408): which app each is of, and its removal, after which
//! the app that added it lets go of it too.

use std::collections::HashMap;

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::image;
use dukui::prelude::*;

use super::LIST;
use crate::look::Ground;
use crate::store::{Added, Icons, Store, StoreCommand};

/// How large the picture of one is, the room beside it, and around a row.
const PICTURE: f64 = 28.0;
const BESIDE: f64 = 11.0;
const AROUND: f64 = 8.0;

/// What is done with the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ByAppsCommand {
    /// The installed apps may be others now.
    Look,
    /// The icons that were fetched, by their files.
    Icons(Icons),
    /// Asks whether the one with this ID is removed.
    Ask(String),
    /// The person said so.
    Remove,
    /// bundled removed it, or why not.
    Removed(Result<(), String>),
    /// The person left the question without an answer.
    Leave,
}

impl Commands for ByAppsCommand {
    fn id(&self) -> &'static str {
        match self {
            ByAppsCommand::Look => "added-by-apps.look",
            ByAppsCommand::Icons(_) => "added-by-apps.icons",
            ByAppsCommand::Ask(_) => "added-by-apps.ask",
            ByAppsCommand::Remove => "added-by-apps.remove",
            ByAppsCommand::Removed(_) => "added-by-apps.removed",
            ByAppsCommand::Leave => "added-by-apps.leave",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ByAppsCommand::Look | ByAppsCommand::Icons(_) | ByAppsCommand::Removed(_) => {
                Attributes::new().internal()
            }
            // The app it is of lets go of it for good, so Enter does not
            // run it.
            ByAppsCommand::Remove => Attributes::new().destructive(),
            ByAppsCommand::Ask(_) | ByAppsCommand::Leave => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ByAppsCommand::Ask(_) => Some(t!("added-by-apps-remove")),
            ByAppsCommand::Remove => Some(t!("added-by-apps-remove-it")),
            _ => None,
        }
    }
}

/// The list, and the question about one of it.
pub(super) struct ByApps {
    store: Shared<Store>,
    /// The icon of each file that was asked for: none while it is on its
    /// way, and for one that does not read.
    icons: HashMap<String, Option<Image>>,
    /// The one that the open question is about.
    asks: Option<Added>,
    /// Whether it is being removed.
    removing: bool,
    /// Why it was not.
    why: Option<String>,
}

impl ByApps {
    pub(super) fn new(store: Shared<Store>) -> ByApps {
        ByApps { store, icons: HashMap::new(), asks: None, removing: false, why: None }
    }

    /// Fetches the icons that the list names since.
    fn fetch_icons(&mut self, cx: &mut Cx<ByApps>) {
        let store = self.store.get();
        let new = store.added().into_iter().filter(|added| !self.icons.contains_key(&added.icon));
        let new: Vec<_> = new.map(|added| [added.icon.clone(), added.id, added.icon]).collect();
        if new.is_empty() {
            return;
        }
        self.icons.extend(new.iter().map(|[file, ..]| (file.clone(), None)));
        let bundled = store.bundled().to_owned();
        cx.spawn_blocking(move || Icons::fetch(&bundled, new), ByAppsCommand::Icons);
    }

    fn row(&self, added: &Added) -> Element<ByAppsCommand> {
        let picture = match self.icons.get(&added.icon) {
            Some(Some(icon)) => image::decorative(icon.clone()).into_element(),
            _ => decorative("application-x-executable"),
        };
        let picture = picture.width(Length::Fixed(PICTURE)).height(Length::Fixed(PICTURE));
        let name = Text::data(&added.name);
        let by = text(t!("added-by-apps-by", app = Text::data(&added.by))).caption();
        let words = col![text(name.clone()), by].spacing(1.0).width(Length::Fill);
        let remove = button(ByAppsCommand::Ask(added.id.clone()))
            .accessible_name(t!("added-by-apps-remove-named", name = name));
        row![picture, words, remove]
            .spacing(BESIDE)
            .align(Align::Center)
            .padding(AROUND)
            .width(Length::Fill)
    }

    fn question(&self, asks: &Added) -> Dialog<ByAppsCommand> {
        let content = match &self.why {
            Some(why) => t!("added-by-apps-stayed", why = Text::data(why)),
            None => t!("added-by-apps-goes", app = Text::data(&asks.by)),
        };
        task_dialog(t!("added-by-apps-question", name = Text::data(&asks.name)))
            .content(content)
            .button(ByAppsCommand::Remove)
            .on_cancel(ByAppsCommand::Leave)
    }
}

impl Component for ByApps {
    type Command = ByAppsCommand;

    fn start(&self, cx: &mut Cx<ByApps>) {
        cx.run_next(ByAppsCommand::Look);
    }

    fn view(&self) -> Element<ByAppsCommand> {
        let added = self.store.get().added();
        let last = added.len().saturating_sub(1);
        let rows = added.iter().enumerate().map(|(at, added)| {
            let row = self.row(added);
            let row = if at == last { row } else { Ground::Line.under(row) };
            row.key(added.id.clone())
        });
        Ground::Edge
            .under(dukui::col(rows).spacing(0.0).width(Length::Fill))
            .max_width(LIST)
            .dialog(self.asks.as_ref().map(|asks| self.question(asks)))
    }

    fn subscriptions(&self) -> Subscriptions<ByAppsCommand> {
        subscriptions![changes(&self.store, ByAppsCommand::Look)]
    }

    fn command_state(&self, command: &ByAppsCommand) -> CommandState {
        match command {
            ByAppsCommand::Remove | ByAppsCommand::Leave if self.removing => {
                CommandState::unavailable(t!("added-by-apps-removing"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ByAppsCommand, cx: &mut Cx<ByApps>) {
        match command {
            ByAppsCommand::Look => self.fetch_icons(cx),
            ByAppsCommand::Icons(fetched) => {
                self.icons.extend(fetched.each().map(|(file, icon)| (file, Some(icon))));
            }
            ByAppsCommand::Ask(id) => {
                self.asks = self.store.get().added().into_iter().find(|added| added.id == id);
                self.why = None;
            }
            ByAppsCommand::Remove => {
                let Some(Added { id, .. }) = self.asks.clone() else { return };
                let bundled = self.store.get().bundled().to_owned();
                self.removing = true;
                let remove =
                    move || launchers::added::remove(&bundled, &id).map_err(|why| why.to_string());
                cx.spawn_blocking(remove, ByAppsCommand::Removed);
            }
            ByAppsCommand::Removed(done) => {
                self.removing = false;
                match done {
                    Ok(()) => {
                        if let Some(gone) = self.asks.take() {
                            cx.announce(t!("own-removed", name = Text::data(&gone.name)));
                        }
                        cx.send(&self.store, StoreCommand::List);
                    }
                    Err(why) => self.why = Some(why),
                }
            }
            ByAppsCommand::Leave => self.asks = None,
        }
    }
}
