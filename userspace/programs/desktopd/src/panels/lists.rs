// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small lists that a sign of the notification area opens: the volumes,
//! each with its room, Open and Eject. It closes with the last of them.

use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::{Attributes, Weight};
use file_work::drives::{Drive, Kind};

use super::lay::{self, Over, ROOM};
use super::{EDGE, over, points};
use crate::desk::{Desk, DeskCommand};
use crate::files::Opens;
use crate::look::{Ground, aside, ground};
use crate::quick::{Quick, QuickCommand};

/// How wide the list is.
const WIDE: f64 = 330.0;

/// How high the row of a volume is.
const HIGH: f64 = 72.0;

/// What reaches the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ListCommand {
    /// Open the volume of this name in Atlas.
    Open(String),
    /// Make the volume of this name safe to pull out.
    Eject(String),
    /// The volumes or their room changed.
    Look,
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Open(_) => "volumes.open",
            ListCommand::Eject(_) => "volumes.eject",
            ListCommand::Look => "volumes.look",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            ListCommand::Open(_) => Some(t!("list-open")),
            ListCommand::Eject(_) => Some(t!("eject")),
            ListCommand::Look => None,
        }
    }
}

/// The list of the volumes while it is open.
struct Volumes {
    quick: Shared<Quick>,
    desk: Shared<Desk>,
    /// The names whose room was asked for.
    asked: Vec<String>,
}

/// The names of the volumes there are.
fn names(quick: &Quick) -> Vec<String> {
    quick.volumes().iter().map(|volume| volume.called().to_owned()).collect()
}

/// Opens the list of the volumes on `screen`.
pub(super) fn volumes<T: Component>(
    screen: ScreenId,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let asked = names(&quick.get());
    let place = lay::place(&desk.get(), screen, Over::Area, (points(WIDE), 0), ROOM);
    let mut panel = over(screen, "volumes", place);
    panel.dismiss = true;
    let list = Volumes { quick: quick.clone(), desk: desk.clone(), asked };
    let window = cx.open_window(Window::new(list).panel(panel).unique(()));
    cx.send(quick, QuickCommand::Volumes(screen, window));
}

/// How high the list of `count` volumes is, with its frame.
pub(super) fn high(count: usize) -> f64 {
    let lines = count.saturating_sub(1) as f64;
    2.0 * EDGE + count as f64 * HIGH + lines
}

/// Opens the volume `name` of `quick` in Atlas, if it is still there.
pub(super) fn open<T: Component>(
    name: &str,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let quick = quick.get();
    let volume = quick.volumes().iter().find(|volume| volume.called() == name);
    if let Some(place) = volume.and_then(|volume| volume.place.clone()) {
        cx.send(desk, DeskCommand::Do(Opens::Folder(place.into()).into()));
    }
}

/// The picture of what a volume is on.
fn sign(kind: Kind) -> &'static str {
    match kind {
        Kind::Usb => "drive-removable-media-usb",
        Kind::Card => "media-flash-sd",
        Kind::Disc => "media-optical",
        Kind::System | Kind::Inside => "drive-harddisk",
    }
}

fn row_of(quick: &Quick, volume: &Drive) -> Element<ListCommand> {
    let name = volume.called().to_owned();
    let shown = Text::data(&format::file_name(&name));
    let title = text(shown.clone()).style(TextStyle::body().weight(Weight::Semibold)).max_lines(1);
    let room = quick.room(&name).map(|(free, all)| {
        let words = t!("volume-room", free = format::bytes(free), all = format::bytes(all));
        let used = 1.0 - free as f64 / all.max(1) as f64;
        let bar = meter(used, 0.0..=1.0);
        let bar = bar.into_element().width(Length::Fill).height(Length::Fixed(6.0));
        col![bar, aside(words)].spacing(3.0).width(Length::Fill)
    });
    let about = col![title, room].spacing(4.0).width(Length::Fill);
    let open = button(ListCommand::Open(name.clone()))
        .into_element()
        .accessible_name(t!("open-volume", name = shown.clone()));
    let eject = button(ListCommand::Eject(name.clone()))
        .primary()
        .into_element()
        .accessible_name(t!("eject-volume", name = shown));
    let (side, wide) = (Length::Fixed(28.0), Length::Fixed(72.0));
    row![
        icon::decorative(sign(volume.kind)).width(side).height(side),
        about,
        col![open.width(wide), eject.width(wide)].spacing(5.0),
    ]
    .spacing(10.0)
    .align(Align::Center)
    .padding(10.0)
    .width(Length::Fill)
    .height(Length::Fixed(HIGH))
}

impl Component for Volumes {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let quick = self.quick.get();
        let mut rows = Vec::new();
        for volume in quick.volumes() {
            if !rows.is_empty() {
                let line = spacer().width(Length::Fill).height(Length::Fixed(1.0));
                rows.push(ground(Ground::Divide, line).key(format!("over {}", volume.called())));
            }
            rows.push(row_of(&quick, volume).key(volume.called().to_owned()));
        }
        let rows = col(rows).spacing(0.0).width(Length::Fill);
        let sheet = ground(Ground::Sheet, rows).width(Length::Fill);
        ground(Ground::Frame, dukui::col![sheet].padding(EDGE).width(Length::Fill))
            .width(Length::Fill)
            .window_title(t!("volumes"))
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<Volumes>) {
        match command {
            ListCommand::Open(name) => {
                open(&name, &self.quick, &self.desk, cx);
                cx.close_window();
            }
            ListCommand::Eject(name) => {
                cx.send(&self.desk, DeskCommand::Eject(name));
            }
            ListCommand::Look => {
                let there = names(&self.quick.get());
                if there.is_empty() {
                    cx.close_window();
                } else if there != self.asked {
                    self.asked = there;
                    cx.send(&self.quick, QuickCommand::ReadRooms);
                }
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<ListCommand> {
        subscriptions![changes(&self.quick, ListCommand::Look)]
    }
}
