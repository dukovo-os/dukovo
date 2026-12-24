// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel over the arrow of the notification area, with the icons that
//! the person hid from the bar (`taskbar.hidden_icons`), each as it is in the
//! area. A right press or the menu key on one has the line that chooses which
//! icons show.

use dukui::layout::Rect;
use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::super::lay::{self, Over};
use super::super::{acts, lines, over};
use super::area::{self, PLACE};
use super::point;
use crate::desk::{Desk, DeskCommand, Open};
use crate::look::{Ground, Stroke, Under, ground, strokes};
use crate::menus::{self, Line};

/// The room around the icons and between two of them, and the room that
/// what a battery holds takes beside its icon, in points of the screen.
const AROUND: f64 = 6.0;
const AMONG: f64 = 2.0;
const PERCENT: f64 = 40.0;

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "a press of a person's sends one at a time")]
pub(super) enum TrayCommand {
    /// The desktop's state changed.
    Look,
    /// It is to close.
    Close,
    /// A line of the menu was chosen.
    Act(Line),
}

impl Commands for TrayCommand {
    fn id(&self) -> &'static str {
        match self {
            TrayCommand::Look => "tray.look",
            TrayCommand::Close => "tray.close",
            TrayCommand::Act(_) => "tray.act",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            TrayCommand::Look => Attributes::new().internal(),
            TrayCommand::Close => Attributes::new().standard("app.close"),
            TrayCommand::Act(line) => lines::attributes(line),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            TrayCommand::Act(line) => lines::message(line),
            TrayCommand::Look | TrayCommand::Close => None,
        }
    }
}

/// The panel while it is open.
struct Tray {
    desk: Shared<Desk>,
    screen: ScreenId,
    /// The middle of the arrow along the bar, in points of the screen.
    middle: f64,
    number: u64,
}

/// Over the arrow that is drawn at `arrow` in the taskbar, wide enough for
/// `icons` of which one says what a battery holds if `percent`.
fn place(desk: &Desk, screen: ScreenId, middle: f64, icons: usize, percent: bool) -> PanelPlace {
    let text = system::accessibility().text_size();
    let percent = if percent { PERCENT * text } else { 0.0 };
    let among = AMONG * icons.saturating_sub(1) as f64;
    let width = 2.0 * AROUND + PLACE.width * icons as f64 + among + percent;
    let height = 2.0 * AROUND + PLACE.height;
    let size = (width.ceil() as u32, height.ceil() as u32);
    let edge = desk.settings().taskbar.edge;
    let long = desk
        .screen(screen)
        .map_or(0, |found| if edge.is_side() { found.size.height } else { found.size.width });
    let aside = lay::over_the_point(edge, Over::Area, (middle, f64::from(long)), size);
    lay::place(desk, screen, Over::Area, size, aside)
}

/// How many icons the panel has, and whether one says what a
/// battery holds.
fn holds(desk: &Desk) -> (usize, bool) {
    let hidden = area::hidden(desk, desk.machine());
    let percent = desk.settings().taskbar.battery_percent
        && hidden.contains(&settings_file::desktop::AreaIcon::Battery);
    (hidden.len(), percent)
}

/// Opens the panel on `screen`, over the arrow that is at `arrow` in the
/// taskbar.
pub(super) fn open<T: Component>(
    arrow: Rect,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let (place, middle, number) = {
        let desk = desk.get();
        let center = arrow.center();
        let along = if desk.settings().taskbar.edge.is_side() { center.y } else { center.x };
        let middle = along / point();
        let (icons, percent) = holds(&desk);
        (place(&desk, screen, middle, icons, percent), middle, desk.next_tray())
    };
    let tray = Tray { desk: desk.clone(), screen, middle, number };
    let panel = Panel { dismiss: true, ..over(screen, "hidden-icons", place) };
    let window = cx.open_window(Window::new(tray).panel(panel).unique(()));
    cx.send(desk, DeskCommand::Tray(Ok(Open { window, screen, number })));
}

impl Tray {
    fn close(&self, cx: &mut Cx<Tray>) {
        cx.send(&self.desk, DeskCommand::Tray(Err(self.number)));
        cx.close_window();
    }
}

impl Component for Tray {
    type Command = TrayCommand;

    fn view(&self) -> Element<TrayCommand> {
        let desk = self.desk.get();
        let machine = desk.machine();
        let under = Under::on_frame();
        let marks = area::marks(&desk, machine, under, PLACE.height);
        let marks = marks.into_iter().filter(|(icon, _)| desk.settings().taskbar.hides(*icon));
        let marks = marks.enumerate().map(|(at, (icon, mark))| {
            let mark = if at == 0 { mark.initial_focus() } else { mark };
            mark.key(icon.word())
        });
        let row = dukui::row(marks).spacing(AMONG * point()).align(Align::Center);
        let inside = col![spacer().height(Length::Fill), row, spacer().height(Length::Fill)]
            .spacing(0.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .scheme(desk.on_frame());
        let menu = menus::hidden_icons(desk.rules());
        let frame = ground(Ground::Frame, inside)
            .width(Length::Fill)
            .height(Length::Fill)
            .context_menu(lines::menu(&desk, menu, TrayCommand::Act));
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        let (icons, percent) = holds(&desk);
        strokes(vec![(escape, TrayCommand::Close)], frame)
            .width(Length::Fill)
            .height(Length::Fill)
            .offer(TrayCommand::Close)
            .panel_place(place(&desk, self.screen, self.middle, icons, percent))
    }

    fn run(&mut self, command: TrayCommand, cx: &mut Cx<Tray>) {
        match command {
            TrayCommand::Look => {
                // Nothing is left behind the arrow, which is gone too.
                if holds(&self.desk.get()).0 == 0 {
                    self.close(cx);
                }
            }
            TrayCommand::Close => self.close(cx),
            TrayCommand::Act(line) => {
                if let Some(action) = line.action {
                    acts::act(action, self.screen, &self.desk, cx);
                    self.close(cx);
                }
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<TrayCommand> {
        subscriptions![changes(&self.desk, TrayCommand::Look)]
    }
}
