// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card that asks which app opens links of a kind, when no app does by
//! itself: several could, or the one that was chosen is gone. The answer is
//! kept as Default apps in Settings keeps it, and the link opens.
//!
//! **Whoever is chosen learns where the person goes from then on.** An app
//! can send a link at the moment it likes, so that the card comes up under a
//! press that was meant for something else: nothing is chosen at first, and
//! it takes a second press, on another place, to go on. Each app has its ID
//! beside its name, as two may give themselves the same.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::widget::KeyCode;
use dukui::{Attributes, CommandState, Commands, SetsValue};
use file_work::apps::Which;

use super::dialog::{self, Dialog, dialog};
use crate::desk::{Desk, DeskCommand, WorkCommand};
use crate::look::{Stroke, strokes};

/// The most characters of a link that show.
const LINK_SHOWN: usize = 60;

/// What reaches the card.
#[derive(Clone, Debug, PartialEq)]
enum AskCommand {
    /// The app at this place.
    Pick(Option<u32>),
    /// It opens them.
    Go,
    /// Open nothing.
    Cancel,
}

impl Commands for AskCommand {
    fn id(&self) -> &'static str {
        match self {
            AskCommand::Pick(_) => "which.pick",
            AskCommand::Go => "which.go",
            AskCommand::Cancel => "which.cancel",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            AskCommand::Pick(_) => None,
            AskCommand::Go => Some(t!("which-open")),
            AskCommand::Cancel => Some(t!("cancel")),
        }
    }
}

impl SetsValue<Option<u32>> for AskCommand {
    fn with_value(self, place: Option<u32>) -> AskCommand {
        match self {
            AskCommand::Pick(_) => AskCommand::Pick(place),
            other => other,
        }
    }
}

/// The card while it is open.
struct Ask {
    desk: Shared<Desk>,
    which: Arc<Which>,
    chosen: Option<u32>,
}

/// Opens the card on `screen` that asks which app opens the link of `which`.
pub(super) fn open<T: Component>(
    which: Arc<Which>,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let panel = dialog::panel(&desk.get(), screen, "which", false);
    let ask = Ask { desk: desk.clone(), which, chosen: None };
    cx.open_window(Window::new(ask).panel(panel).unique("which"));
}

/// What the card asks for links of `kind`.
fn heading(kind: &str) -> Text {
    match kind {
        "https" => t!("which-web"),
        "mailto" => t!("which-mail"),
        kind => t!("which-links", scheme = Text::data(kind)),
    }
}

/// The icon that stands for links of `kind`: what they lead to, a page of
/// the web or a letter. No icon says what a scheme of an app's own is.
fn icon(kind: &str) -> &'static str {
    match kind {
        "https" => "web-browser",
        "mailto" => "internet-mail",
        _ => "emblem-symbolic-link",
    }
}

/// As much of `link` as shows. docd takes none with a character that hides.
fn shown(link: &str) -> String {
    let mut shown: String = link.chars().take(LINK_SHOWN).collect();
    if shown.len() < link.len() {
        shown.push('…');
    }
    shown
}

impl Ask {
    /// The app at `place`: its name and its ID.
    fn app(&self, place: Option<u32>) -> Text {
        let Some((with, name)) = place.and_then(|place| self.which.apps.get(place as usize)) else {
            return Text::verbatim("");
        };
        t!("which-app", name = Text::data(name), id = Text::data(&with.app))
    }
}

impl Component for Ask {
    type Command = AskCommand;

    fn view(&self) -> Element<AskCommand> {
        let desk = self.desk.get();
        let apps = choice(self.chosen, AskCommand::Pick)
            .of((0..).take(self.which.apps.len()).map(Some))
            .label(|place| self.app(*place))
            .radio()
            .into_element()
            .accessible_name(heading(&self.which.kind));
        let card = dialog(
            &desk,
            Dialog {
                title: t!("which-title"),
                picture: dialog::picture(icon(&self.which.kind)),
                heading: heading(&self.which.kind),
                says: vec![
                    text(Text::data(&shown(&self.which.link))).caption().into_element(),
                    apps,
                    text(t!("which-later")).caption().into_element(),
                ],
                buttons: vec![
                    button(AskCommand::Cancel).initial_focus(),
                    button(AskCommand::Go).primary().into_element(),
                ],
                close: AskCommand::Cancel,
            },
        );
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        strokes(vec![(escape, AskCommand::Cancel)], card).width(Length::Fill).height(Length::Fill)
    }

    fn command_state(&self, command: &AskCommand) -> CommandState {
        match command {
            AskCommand::Go if self.chosen.is_none() => {
                CommandState::unavailable(t!("which-choose"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: AskCommand, cx: &mut Cx<Ask>) {
        let place = match command {
            AskCommand::Pick(place) => {
                self.chosen = place;
                return;
            }
            AskCommand::Go => self.chosen.map(|place| place as usize),
            AskCommand::Cancel => None,
        };
        cx.send(&self.desk, DeskCommand::Work(WorkCommand::OpensWith(place)));
        cx.close_window();
    }
}
