// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The button that forgets how each folder was looked at, and the way to the
//! folder with the person's own templates, which Atlas offers under New.
//!
//! The views are no setting but the state of Atlas's windows, in a file of
//! their own (`file_kit::views`). A window that is open hears that they are
//! gone.

use std::fs;
use std::path::{Path, PathBuf};

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::menus::templates;
use file_kit::places::Places;
use file_kit::views::Views;

use crate::look::{Face, press};
use crate::rows::labeled;
use crate::start::{Shows, Starter};
use crate::store::Store;

/// What is done here.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ViewsCommand {
    /// Every folder loses the view of its own.
    Forget,
    /// They did, or why not.
    Forgot(Result<(), String>),
    /// The folder with the templates opens.
    Templates,
    /// It did, or why not.
    Opened(Result<(), String>),
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for ViewsCommand {
    fn id(&self) -> &'static str {
        match self {
            ViewsCommand::Forget => "views.forget",
            ViewsCommand::Forgot(_) => "views.forgot",
            ViewsCommand::Templates => "views.templates",
            ViewsCommand::Opened(_) => "views.opened",
            ViewsCommand::Dismiss => "views.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ViewsCommand::Forgot(_) | ViewsCommand::Opened(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ViewsCommand::Forget => Some(t!("views-forget")),
            ViewsCommand::Templates => Some(t!("templates-open")),
            ViewsCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

/// The button and the link.
pub(super) struct Forgets {
    store: Shared<Store>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
}

impl Forgets {
    pub(super) fn new(store: Shared<Store>) -> Forgets {
        Forgets { store, trouble: None }
    }

    fn places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }
}

/// Opens `folder` in Atlas, and makes it first if the person has no templates
/// yet.
fn open(starter: &Starter, launchers: &Path, folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    starter.atlas(launchers, Shows::Files, folder)
}

impl Component for Forgets {
    type Command = ViewsCommand;

    fn view(&self) -> Element<ViewsCommand> {
        let templates = press(Face::Link, t!("templates-open"), ViewsCommand::Templates);
        let both = wrap![button(ViewsCommand::Forget), templates];
        let both = both.spacing(Space::Related).align(Align::Center);
        let trouble = self.trouble.clone().map(|why| {
            info_bar(InfoKind::Error, why).command(ViewsCommand::Dismiss).into_element()
        });
        labeled(None, col![both, trouble].spacing(Space::Related))
    }

    fn run(&mut self, command: ViewsCommand, cx: &mut Cx<Forgets>) {
        match command {
            ViewsCommand::Forget => {
                let places = self.places();
                self.trouble = None;
                let forget = move || Views::read(&places).forget().write();
                cx.spawn_blocking(forget, ViewsCommand::Forgot);
            }
            ViewsCommand::Forgot(Ok(())) => {
                cx.show_note(t!("views-forgotten"));
            }
            ViewsCommand::Forgot(Err(why)) => {
                self.trouble = Some(t!("views-not-forgotten", why = why));
            }
            ViewsCommand::Templates => {
                let folder = PathBuf::from(templates::folder(&self.places()));
                let launchers = self.store.get().launchers().to_owned();
                self.trouble = None;
                let starter = self.store.get().computer().starter.clone();
                let open = move || open(&starter, &launchers, &folder);
                cx.spawn_blocking(open, ViewsCommand::Opened);
            }
            ViewsCommand::Opened(Ok(())) => {}
            ViewsCommand::Opened(Err(why)) => {
                self.trouble = Some(t!("atlas-not-opened", why = why));
            }
            ViewsCommand::Dismiss => self.trouble = None,
        }
    }
}
