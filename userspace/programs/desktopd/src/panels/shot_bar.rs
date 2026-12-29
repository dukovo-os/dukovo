// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a picture of the screen (ADR 1317): what the picture is of,
//! when it is taken, whether the pointer is in it, and Take it.
//!
//! windowd has the still screen, the marking and the keys that mark, and
//! says when the bar is there, on which screen and with which choices. The
//! bar shows those and sends what the person presses, each with that press,
//! and shows a choice once windowd says that it holds. When a press does
//! nothing, look at `shell_protocol::shots` of windowd, which takes none
//! that a program made.

use dukui::menu::{ContextMenu, radio_items_of};
use dukui::prelude::*;
use dukui::shell::{
    self, PanelPlace, SHOT_BAR, SHOT_DELAYS, ScreenId, ShellEvent, ShellRequest, Shot, ShotChoice,
    ShotChoices, edge,
};
use dukui::{Attributes, SetsValue};

use super::{EDGE, acts, over, points};
use crate::desk::Desk;
use crate::look::{Ground, ground, words};
use crate::menus::Action;

/// How wide the bar is, on a screen with the room.
const WIDE: f64 = 680.0;

/// How far over what the taskbar leaves free it stands.
const OVER_EDGE: i32 = 18;

/// Room between two controls of a group, and around them on the sheet.
const BETWEEN: f64 = 6.0;
const AROUND: f64 = 8.0;

/// Room between the line of help's plate and the bar.
const UNDER: f64 = 7.0;

/// The page of Settings for these pictures.
const PAGE: &str = "screen-capture";

/// What reaches the bar.
#[derive(Clone, Debug, PartialEq)]
enum ShotCommand {
    /// The picture is of this. The chosen one stays so when it is pressed.
    Of(Shot, bool),
    /// It is taken after so many seconds.
    After(u32),
    /// The pointer is in it, or not.
    Pointer(bool),
    /// A window has its shadow in it, or not.
    Shadow(bool),
    /// Take it.
    Take,
    /// Mark no more, and open the page of Settings.
    Settings,
    /// The window server told something.
    Told(ShellEvent),
}

impl SetsValue<bool> for ShotCommand {
    fn with_value(self, value: bool) -> ShotCommand {
        match self {
            ShotCommand::Of(of, _) => ShotCommand::Of(of, value),
            ShotCommand::Pointer(_) => ShotCommand::Pointer(value),
            ShotCommand::Shadow(_) => ShotCommand::Shadow(value),
            other => other,
        }
    }
}

/// The words for a delay of `seconds`.
fn when(seconds: u32) -> Text {
    if seconds == 0 { t!("shot-at-once") } else { t!("shot-after", seconds = seconds) }
}

impl Commands for ShotCommand {
    fn id(&self) -> &'static str {
        match self {
            ShotCommand::Of(..) => "shot-bar.of",
            ShotCommand::After(_) => "shot-bar.after",
            ShotCommand::Pointer(_) => "shot-bar.pointer",
            ShotCommand::Shadow(_) => "shot-bar.shadow",
            ShotCommand::Take => "shot-bar.take",
            ShotCommand::Settings => "shot-bar.settings",
            ShotCommand::Told(_) => "shot-bar.told",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ShotCommand::Of(Shot::Part, _) => Attributes::new().icon("screenshot"),
            ShotCommand::Settings => Attributes::new().icon("gear"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            ShotCommand::Of(Shot::Part, _) => t!("shot-area"),
            ShotCommand::Of(Shot::Window, _) => t!("shot-window"),
            ShotCommand::Of(Shot::Screen, _) => t!("shot-screen"),
            ShotCommand::After(seconds) => when(*seconds),
            ShotCommand::Pointer(_) => t!("shot-pointer"),
            ShotCommand::Shadow(_) => t!("shot-shadow"),
            ShotCommand::Take => t!("shot-take"),
            ShotCommand::Settings => t!("shot-settings"),
            ShotCommand::Told(_) => return None,
        })
    }
}

/// The bar while the person marks on `screen`.
struct ShotBar {
    desk: Shared<Desk>,
    screen: ScreenId,
    choices: ShotChoices,
}

/// Opens the bar on `screen`, with these choices.
pub(super) fn open<T: Component>(
    choices: ShotChoices,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let widest = desk.get().screen(screen).map_or(u32::MAX, |screen| screen.size.width);
    let width = points(WIDE).min(widest).max(1);
    let margin = [0, 0, OVER_EDGE, 0];
    let place = PanelPlace { size: (width, 0), edges: edge::BOTTOM, margin, reserve: 0 };
    // By this name windowd leaves it out of every picture.
    let panel = over(screen, SHOT_BAR, place);
    cx.open_window(
        Window::new(ShotBar { desk: desk.clone(), screen, choices }).panel(panel).unique(screen.0),
    );
}

/// What is said over the bar with these `choices`: how the person marks.
fn hint(choices: ShotChoices) -> Text {
    let seconds = choices.delay;
    match choices.of {
        Shot::Part if choices.stays => t!("shot-area-stays-hint"),
        Shot::Part => t!("shot-area-hint", seconds = seconds),
        Shot::Window => t!("shot-window-hint", seconds = seconds),
        Shot::Screen => t!("shot-screen-hint", seconds = seconds),
    }
}

impl ShotBar {
    fn delays(&self) -> ContextMenu<ShotCommand> {
        ContextMenu::untitled(|entries| {
            let delays = SHOT_DELAYS.map(|seconds| (seconds, when(seconds)));
            entries.push(radio_items_of(self.choices.delay, delays, ShotCommand::After));
        })
    }

    fn controls(&self) -> Element<ShotCommand> {
        let ShotChoices { of, delay, pointer, shadow, .. } = self.choices;
        let one = |shot: Shot| {
            toggle(of == shot, move |on| ShotCommand::Of(shot, on)).as_option().into_element()
        };
        let ways = row![one(Shot::Part), one(Shot::Window), one(Shot::Screen)].spacing(BETWEEN);
        // A window alone has a shadow of its own.
        let shadow = (of == Shot::Window)
            .then(|| toggle(shadow, ShotCommand::Shadow).as_option().into_element());
        let line = ground(Ground::Divide, spacer()).width(Length::Fixed(1.0));
        let how = row![
            menu_button(when(delay), self.delays()).as_option(),
            toggle(pointer, ShotCommand::Pointer).as_option(),
            shadow,
        ];
        let parts = wrap![
            ways.accessible_name(t!("shot-of")),
            line.height(Length::Fixed(20.0)),
            how.spacing(BETWEEN).accessible_name(t!("shot-how")),
        ];
        row![
            parts.spacing(2.0 * BETWEEN).width(Length::Fill),
            button(ShotCommand::Take).primary(),
            button(ShotCommand::Settings).icon_only().flat(),
        ]
        .spacing(BETWEEN)
        .align(Align::Center)
        .padding(AROUND)
        .width(Length::Fill)
    }
}

impl Component for ShotBar {
    type Command = ShotCommand;

    fn view(&self) -> Element<ShotCommand> {
        let hint = row![words(hint(self.choices)).centered()]
            .padding(Inset::vertical(3.0).horizontal(10.0));
        let hint = dukui::col![ground(Ground::Plate, hint)].align(Align::Center);
        let sheet = ground(Ground::Sheet, self.controls()).width(Length::Fill);
        let bar = ground(Ground::Frame, dukui::col![sheet].padding(EDGE).width(Length::Fill));
        dukui::col![hint.width(Length::Fill), bar.width(Length::Fill)]
            .spacing(UNDER)
            .width(Length::Fill)
            .window_title(t!("shot-bar"))
    }

    fn run(&mut self, command: ShotCommand, cx: &mut Cx<ShotBar>) {
        let choice = match command {
            ShotCommand::Of(of, _) => ShotChoice::Of(of),
            ShotCommand::After(seconds) => ShotChoice::Delay(seconds),
            ShotCommand::Pointer(on) => ShotChoice::Pointer(on),
            ShotCommand::Shadow(on) => ShotChoice::Shadow(on),
            ShotCommand::Take => return cx.ask_shell(ShellRequest::TakeShot),
            ShotCommand::Settings => {
                // The press is good for both in this order: a window that opens
                // would not show over the still screens.
                cx.ask_shell(ShellRequest::LeaveShot);
                return acts::act(Action::Settings(PAGE.to_owned()), self.screen, &self.desk, cx);
            }
            ShotCommand::Told(ShellEvent::ShotBar(bar)) => {
                match bar.filter(|(screen, _)| *screen == self.screen) {
                    Some((_, choices)) => self.choices = choices,
                    None => cx.close_window(),
                }
                return;
            }
            ShotCommand::Told(_) => return,
        };
        cx.ask_shell(ShellRequest::ChooseShot(choice));
    }

    fn subscriptions(&self) -> Subscriptions<ShotCommand> {
        subscriptions![shell::events(ShotCommand::Told)]
    }
}
