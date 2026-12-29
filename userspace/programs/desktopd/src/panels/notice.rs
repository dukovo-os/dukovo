// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one notice of the desktop's own, beside the Super button: how to begin
//! the first time, or why something that was asked for was not done. It
//! never takes the keyboard by itself: the reader says it, and Super+B goes
//! to it.

use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::shell::{self, How, PanelPlace, ScreenId, ShellEvent, ShellKeyKind};
use dukui::style::{Border, Corner, Token};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands, Weight, keys_label};
use uninstall::was_removed;

use super::lay::{self, Over};
use super::{EDGE, beside, over, own_picture, points};
use crate::desk::{Desk, DeskCommand, Gone, OwnCommand, Said, StartupCommand};
use crate::first_time::Notice as First;
use crate::look::{Face, Ground, Stroke, cross, ground, mark, plate, strokes};
use crate::pictures::Own;

/// How wide it is where the screen has the room.
const WIDE: f64 = 440.0;

/// How long it says why something was not done.
const SHOWN: Duration = Duration::from_secs(15);

/// How long what was removed can be put back.
const UNDO: Duration = Duration::from_secs(10);

/// How wide the names of the keys are, before what they do.
const KEYS: f64 = 84.0;

/// How high the drawn keys are.
const KEY: f64 = 38.0;

/// What reaches the notice.
#[derive(Clone, Debug, PartialEq)]
enum NoticeCommand {
    /// The desktop's state changed.
    Look,
    /// The window server told something.
    Told(ShellEvent),
    /// It showed for long enough.
    Late,
    /// The system told of a change.
    System(SystemEvent),
    /// Show the manual's page of the desktop's keys.
    Keys,
    /// Put back what was removed.
    Undo,
    /// Open the apps that were open again.
    OpenThem,
    /// Leave them closed.
    NotNow,
    /// It was read.
    Close,
}

impl Commands for NoticeCommand {
    fn id(&self) -> &'static str {
        match self {
            NoticeCommand::Look => "notice.look",
            NoticeCommand::Told(_) => "notice.told",
            NoticeCommand::Late => "notice.late",
            NoticeCommand::System(_) => "notice.system",
            NoticeCommand::Keys => "notice.keys",
            NoticeCommand::Undo => "notice.undo",
            NoticeCommand::OpenThem => "notice.open-them",
            NoticeCommand::NotNow => "notice.not-now",
            NoticeCommand::Close => "notice.close",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            NoticeCommand::Keys => Some(t!("see-keys")),
            NoticeCommand::Undo => Some(t!("undo")),
            NoticeCommand::OpenThem => Some(t!("open-them")),
            NoticeCommand::NotNow => Some(t!("not-now")),
            _ => None,
        }
    }
}

/// The notice while it is open.
struct Notice {
    desk: Shared<Desk>,
    screen: ScreenId,
    said: Said,
    /// Since when it says that.
    since: DateTime,
}

/// Opens the notice of what the desk says on `screen`.
pub(super) fn open<T: Component>(
    said: Said,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let panel = over(screen, "notice", place(&desk.get(), screen));
    let notice = Notice { desk: desk.clone(), screen, said, since: cx.now() };
    cx.open_window(Window::new(notice).panel(panel).unique(()));
}

/// Beside the Super button, as high as its view.
fn place(desk: &Desk, screen: ScreenId) -> PanelPlace {
    let widest = desk.screen(screen).map_or(u32::MAX, |screen| screen.size.width);
    let width = points(WIDE).min(widest.saturating_sub(2 * EDGE as u32));
    lay::place(desk, screen, Over::Orb, (width.max(1), 0), EDGE as u32)
}

/// That the launcher `gone` was removed.
fn removed(gone: &Gone) -> Text {
    was_removed(&gone.own.name)
}

/// `line` in the weight of a title.
fn title(line: Text) -> Element<NoticeCommand> {
    text(line).style(TextStyle::group_header().weight(Weight::Semibold)).into_element()
}

/// A ring around a dot: what is on the Super key differs from keyboard to
/// keyboard, and this is none of them.
fn ball() -> Element<NoticeCommand> {
    canvas(|painter, cx| {
        let middle = Point::new(cx.size().width / 2.0, cx.size().height / 2.0);
        let ink = cx.color(Token::Text);
        painter.stroke(&Circle::new(middle, 9.0), ink, &StrokeStyle::new(2.0));
        painter.fill(&Circle::new(middle, 3.0), ink);
    })
    .into_element()
    .width(Length::Fixed(22.0))
    .height(Length::Fixed(22.0))
}

/// The keys beside the Super key, which is raised, for who looks for it.
fn keys() -> Element<NoticeCommand> {
    let key = |name: Option<Text>, width: f64| {
        let name = name.map(|name| text(name).caption());
        let inside = row![spacer(), name, spacer()].spacing(0.0).align(Align::Center);
        inside
            .border(Border::Strong)
            .clip(Outline::Rounded(Corner::Button))
            .width(Length::Fixed(width))
            .height(Length::Fixed(KEY))
    };
    // A drawing of a key, not one to press.
    let raised = mark(Face::Button, t!("super-menu"))
        .reached(true)
        .holds([ball()])
        .width(Length::Fixed(52.0))
        .height(Length::Fixed(48.0));
    row![
        key(Some(t!("key-control")), 58.0),
        raised,
        key(Some(t!("key-alt")), 50.0),
        key(None, 150.0),
    ]
    .spacing(8.0)
    .align(Align::End)
    .keep_direction()
    .read_as_one()
}

/// What the keys `shortcut` do now.
fn does(shortcut: &str, what: Text) -> Element<NoticeCommand> {
    row![
        col![keys_label(shortcut)].align(Align::Start).width(Length::Fixed(KEYS)),
        text(what).into_element().width(Length::Fill),
    ]
    .spacing(0.0)
    .align(Align::Center)
    .width(Length::Fill)
}

impl Notice {
    /// Has the reader say what it says, and what gives it the keyboard.
    fn announce(&self, cx: &mut Cx<Notice>) {
        let (title, why) = match &self.said {
            Said::First(First::New) if self.shown("super_menu").is_none() => {
                (t!("begin-button"), None)
            }
            Said::First(First::New) => (t!("begin"), Some(t!("begin-says"))),
            Said::First(First::Moved) => (t!("moved"), Some(t!("moved-rest"))),
            Said::Refused(why) => (t!("not-done"), Some(why.clone())),
            Said::Removed(gone) => (removed(gone), Some(t!("own-removed"))),
            Said::OpenAgain(open) => (t!("open-again-asks"), Some(self.were_open(open))),
        };
        cx.announce(title);
        if let Some(why) = why {
            cx.announce(why);
        }
        if let Some(keys) = self.shown("area") {
            cx.announce(t!("notice-key", keys = keys));
        }
    }

    /// The keys of the row `id` of the desktop's, as they are now.
    fn shown(&self, id: &str) -> Option<String> {
        self.desk.get().keys().shown(id)
    }

    /// Which apps were open, by their names, at most a handful of them.
    fn were_open(&self, open: &[String]) -> Text {
        /// What the notice has room for.
        const NAMED_MOST: usize = 6;
        let desk = self.desk.get();
        let names: Vec<&str> = open
            .iter()
            .filter_map(|id| desk.apps().get(id))
            .map(|app| app.launcher.name.as_str())
            .take(NAMED_MOST)
            .collect();
        let more = if open.len() > NAMED_MOST { ", ..." } else { "" };
        t!("open-again-says", apps = Text::data(&format!("{}{more}", names.join(", "))))
    }

    fn says(&self) -> Element<NoticeCommand> {
        match &self.said {
            // The Super key can be turned off, and then only the button is
            // named.
            Said::First(First::New) if self.shown("super_menu").is_none() => {
                col![title(t!("begin-button"))]
            }
            Said::First(First::New) => {
                col![title(t!("begin")), text(t!("begin-says")).caption(), keys()].spacing(8.0)
            }
            Said::First(First::Moved) => col![
                title(t!("moved")),
                self.shown("super_menu").map(|keys| does(&keys, t!("moved-super"))),
                self.shown("switch").map(|keys| does(&keys, t!("moved-switch"))),
                self.shown("spread").map(|keys| does(&keys, t!("moved-overview"))),
                text(t!("moved-rest")).caption(),
                button(NoticeCommand::Keys),
            ]
            .spacing(8.0)
            .align(Align::Start),
            Said::Refused(why) => col![title(t!("not-done")), text(why.clone())].spacing(4.0),
            Said::Removed(gone) => {
                col![title(removed(gone)), text(t!("own-removed")), button(NoticeCommand::Undo)]
                    .spacing(8.0)
                    .align(Align::Start)
            }
            Said::OpenAgain(open) => col![
                title(t!("open-again-asks")),
                text(self.were_open(open)),
                row![button(NoticeCommand::OpenThem).primary(), button(NoticeCommand::NotNow)]
                    .spacing(8.0),
            ]
            .spacing(8.0)
            .align(Align::Start),
        }
    }
}

impl Component for Notice {
    type Command = NoticeCommand;

    fn view(&self) -> Element<NoticeCommand> {
        let desk = self.desk.get();
        let close = plate(Face::Item, t!("close"), NoticeCommand::Close)
            .holds([cross()])
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .initial_focus();
        let head = row![
            own_picture(&desk, Own::OrbSmall),
            beside(8.0),
            text(t!("notice-of")).caption(),
            spacer().width(Length::Fill),
            close,
        ]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill);
        let inside = col![head, self.says().width(Length::Fill)]
            .spacing(4.0)
            .padding(14.0)
            .width(Length::Fill);
        let sheet = ground(Ground::Sheet, inside).width(Length::Fill);
        let frame = ground(Ground::Frame, col![sheet].padding(EDGE).width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill);
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        strokes(vec![(escape, NoticeCommand::Close)], frame)
            .width(Length::Fill)
            .height(Length::Fill)
            .panel_place(place(&desk, self.screen))
            .window_title(t!("notice-of"))
    }

    fn run(&mut self, command: NoticeCommand, cx: &mut Cx<Notice>) {
        match command {
            NoticeCommand::Look => {
                let said = self.desk.get().said().cloned();
                match said {
                    Some(said) if said != self.said => {
                        (self.said, self.since) = (said, cx.now());
                        self.announce(cx);
                    }
                    Some(_) => {}
                    None => cx.close_window(),
                }
            }
            NoticeCommand::Told(ShellEvent::Key(key)) => {
                if key.kind == ShellKeyKind::Area && key.screen == self.screen {
                    cx.take_keyboard();
                }
            }
            NoticeCommand::Told(_) => {}
            // The notice's time begins again, as its timer is one of the
            // wall clock.
            NoticeCommand::System(SystemEvent::ClockChanged) => self.since = cx.now(),
            NoticeCommand::System(_) => {}
            NoticeCommand::Late | NoticeCommand::Close => {
                cx.send(&self.desk, DeskCommand::Read);
            }
            NoticeCommand::Undo => {
                if let Said::Removed(gone) = &self.said {
                    let back = OwnCommand::Back(gone.clone());
                    cx.send(&self.desk, DeskCommand::Own(back));
                }
                cx.send(&self.desk, DeskCommand::Read);
            }
            NoticeCommand::OpenThem => {
                if let Said::OpenAgain(open) = &self.said {
                    let again = StartupCommand::OpenAgain(open.clone());
                    cx.send(&self.desk, DeskCommand::Startup(again));
                }
                cx.send(&self.desk, DeskCommand::Read);
            }
            NoticeCommand::NotNow => {
                cx.send(&self.desk, DeskCommand::Read);
            }
            NoticeCommand::Keys => {
                cx.send(
                    &self.desk,
                    DeskCommand::Open {
                        app: "help".to_owned(),
                        task: Some("desktop".to_owned()),
                        folder: None,
                        how: How::Person,
                        typed: String::new(),
                    },
                );
                cx.send(&self.desk, DeskCommand::Read);
            }
        }
    }

    fn start(&self, cx: &mut Cx<Notice>) {
        self.announce(cx);
    }

    fn subscriptions(&self) -> Subscriptions<NoticeCommand> {
        let shown = match self.said {
            // A question waits for its answer.
            Said::First(_) | Said::OpenAgain(_) => None,
            Said::Refused(_) => Some(SHOWN),
            Said::Removed(_) => Some(UNDO),
        };
        let until = |shown| self.since.plus(system::accessibility().timeout(shown));
        subscriptions![
            changes(&self.desk, NoticeCommand::Look),
            shell::events(NoticeCommand::Told),
            system::events(NoticeCommand::System),
            shown.map(|shown| at(until(shown), |_| NoticeCommand::Late)),
        ]
    }
}
