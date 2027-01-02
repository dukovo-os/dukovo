// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The center, in the corner by the notification area and as high as the
//! screen: the quick settings, the notifications by app and the month. The rows far
//! below what is in sight are built as the person scrolls to them.
//!
//! Neither it nor the banners are in what an app captures: a list that
//! scrolls is ahead of any boxes around what its notifications say, and who
//! records a screen has each frame of it.

mod month;
pub(super) use month::week;
pub(super) mod notes;
mod quick;

use std::collections::HashMap;

use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId};
use dukui::style::Token;
use dukui::widget::KeyCode;
use notifications::{Change, Request, Switch};

use self::notes::{NoteCommand, Row, card, rows, sign};
use super::lay::{self, Over, ROOM};
use super::{EDGE, over, points, super_menu};
use crate::desk::Desk;
use crate::look::{Face, Ground, Stroke, Way, arrow, aside, ground, plate, strokes, words};
use crate::notes::{Notes, NotesCommand};
use crate::quick::{List, Quick, QuickCommand, Switch as Turns, Tile};

/// How wide it is.
const WIDE: f64 = 344.0;

/// How many rows are built at first, and how many more each time the person
/// comes near the last: more than a screen shows.
const BUILT: usize = 16;

/// The least height that leaves the notifications a list of their own
/// between the quick settings and the month. In less all of it scrolls.
const ROOMY: f64 = 620.0;

/// How far the month can be turned from today's, which is a hundred years.
const MONTHS: i32 = 1200;

/// How often the backlight is read while the center shows its slider.
const LIT_AGAIN: Duration = Duration::from_millis(500);

/// The center while it is open.
struct Center {
    notes: Shared<Notes>,
    quick: Shared<Quick>,
    desk: Shared<Desk>,
    screen: ScreenId,
    rows: Vec<Row>,
    /// How many of them are built: more as the person scrolls to them.
    built: usize,
    /// The senders whose notifications are all shown.
    open: Vec<String>,
    replies: HashMap<u64, String>,
    now: DateTime,
    /// How many months after today's the month is.
    ahead: i32,
}

/// Opens the center on `screen`, or closes the one that is open.
pub(super) fn toggle<T: Component>(
    screen: ScreenId,
    notes: &Shared<Notes>,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    // The press that closed it does not open it again.
    let closed = notes.get().just_closed();
    if !close(notes, cx) && !closed {
        open_on(screen, notes, quick, desk, cx);
    }
}

/// Closes the center, and returns whether it was open.
pub(super) fn close<T: Component>(notes: &Shared<Notes>, cx: &mut Cx<T>) -> bool {
    let Some(window) = notes.get().center() else { return false };
    cx.send(notes, NotesCommand::CenterClosed(window));
    cx.close_window_id(window);
    true
}

/// Opens the center on `screen` at `list` of its quick settings.
pub(super) fn open_at<T: Component>(
    list: List,
    screen: ScreenId,
    notes: &Shared<Notes>,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let open = notes.get().center().is_some();
    if !open {
        open_on(screen, notes, quick, desk, cx);
    }
    cx.send(quick, QuickCommand::Unfold(Some(list)));
}

/// Opens the center, in place of the Super menu if that is open: a key opens
/// one while the other has the keyboard, and the person is done with that.
fn open_on<T: Component>(
    screen: ScreenId,
    notes: &Shared<Notes>,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    super_menu::close(desk, cx);
    let mut center = Center {
        notes: notes.clone(),
        quick: quick.clone(),
        desk: desk.clone(),
        screen,
        rows: Vec::new(),
        built: BUILT,
        open: Vec::new(),
        replies: HashMap::new(),
        now: cx.now(),
        ahead: 0,
    };
    center.settle();
    let place = center.place();
    let panel = Panel { dismiss: true, unshared: true, ..over(screen, "center", place) };
    let window = cx.open_window(Window::new(center).panel(panel).unique(()));
    cx.send(notes, NotesCommand::CenterOpened(window));
    cx.send(quick, QuickCommand::Opened);
}

impl Center {
    fn settle(&mut self) {
        let desk = self.desk.get();
        let notes = self.notes.get();
        let reply = |id| self.replies.get(&id).cloned().unwrap_or_default();
        self.rows = rows(&desk, notes.kept(), &self.open, reply);
    }

    /// How high it is, in the points of the screen.
    fn height(&self) -> u32 {
        let (_, high) = lay::beside_bar(&self.desk.get(), self.screen).size();
        high.saturating_sub(2 * ROOM)
    }

    fn place(&self) -> PanelPlace {
        let size = (points(WIDE), self.height());
        lay::place(&self.desk.get(), self.screen, Over::Area, size, ROOM)
    }

    fn row(&self, row: &Row) -> Element<NoteCommand> {
        let desk = self.desk.get();
        match row {
            Row::Note(note, reply) => {
                let card = card(&desk, &self.notes.get(), note, reply, self.now, None);
                ground(Ground::Card, card).width(Length::Fill)
            }
            Row::Fold { key, app, icon, count, unfolded } => {
                let name = t!("group-folded", app = app.clone(), count = *count);
                let way = if *unfolded { Way::Up } else { Way::Down };
                let inside = row![
                    sign(&desk, icon.as_ref()),
                    aside(name.clone()).into_element().width(Length::Fill),
                    arrow(way, Token::Muted),
                ]
                .spacing(6.0)
                .align(Align::Center)
                .padding(6.0)
                .width(Length::Fill);
                plate(Face::Item, name, NoteCommand::Fold(key.clone()))
                    .opens(*unfolded)
                    .holds([inside])
                    .width(Length::Fill)
            }
        }
    }

    /// The pictures of the rows that are built are asked for.
    fn want(&self, cx: &mut Cx<Center>) {
        let shown = self.rows.iter().take(self.built);
        let ids: Vec<u64> = shown.map(|row| row.key().0).filter(|&id| id > 0).collect();
        cx.send(&self.notes, NotesCommand::Want(ids));
    }

    /// The first rows, each as the list's own, under the word of the
    /// reminders that passed.
    fn list(&self) -> Element<NoteCommand> {
        let passed = self.notes.get().passed();
        let passed = (passed > 0).then(|| {
            let words = text(t!("reminders-passed", count = passed)).caption();
            ground(Ground::Card, col![words].padding(8.0).width(Length::Fill))
                .width(Length::Fill)
                .key("passed")
        });
        if self.rows.is_empty() && passed.is_none() {
            let none = text(t!("no-new")).caption();
            return col![none].padding(16.0).align(Align::Center).width(Length::Fill);
        }
        let rows = self.rows.iter().take(self.built).map(|row| {
            let (id, sender) = row.key();
            self.row(row).key(format!("{id} {sender}"))
        });
        let lines: Vec<_> = passed.into_iter().chain(rows).collect();
        dukui::col(lines).spacing(4.0).padding(4.0).width(Length::Fill)
    }

    /// "Notifications", on the frame, and the way to be done with all.
    fn head(&self) -> Element<NoteCommand> {
        let title = TextStyle::body().size(14.0).weight(dukui::Weight::Semibold);
        let clears = !self.rows.is_empty() || self.notes.get().passed() > 0;
        let clear = clears.then(|| {
            let small = words(t!("clear-all")).style(TextStyle::body().size(12.0));
            plate(Face::Place, t!("clear-all"), NoteCommand::ClearAll)
                .holds([row![small].padding(4.0)])
        });
        row![words(t!("notifications")).style(title).into_element().width(Length::Fill), clear]
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fixed(24.0))
    }
}

impl Component for Center {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let tiles = quick::tiles(&self.quick.get(), &self.desk.get(), &self.notes.get());
        let month = month::month(&self.quick.get(), self.now.date(), self.ahead);
        let scrolled = |at: ScrollPosition| NoteCommand::Scrolled(at.fraction().y > 0.8);
        let tall = f64::from(self.height()) / system::accessibility().text_size();
        let inside = if tall >= ROOMY {
            let list = scroll(self.list())
                .on_scroll(scrolled)
                .into_element()
                .width(Length::Fill)
                .height(Length::Fill);
            let list = ground(Ground::Sheet, list).width(Length::Fill).height(Length::Fill);
            col![tiles, self.head(), list, month]
        } else {
            let list = ground(Ground::Sheet, self.list()).width(Length::Fill);
            let all = col![tiles, self.head(), list, month].spacing(EDGE).width(Length::Fill);
            col![scroll(all).on_scroll(scrolled).width(Length::Fill).height(Length::Fill)]
        };
        let inside = inside.spacing(EDGE).padding(EDGE).width(Length::Fill).height(Length::Fill);
        let framed = ground(Ground::Frame, inside).width(Length::Fill).height(Length::Fill);
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        // Escape leaves a list of the quick settings before the center.
        let leaves = if self.quick.get().unfolded().is_some() {
            NoteCommand::Quick(QuickCommand::Unfold(None))
        } else {
            NoteCommand::Close
        };
        strokes(vec![(escape, leaves)], framed)
            .width(Length::Fill)
            .height(Length::Fill)
            .panel_place(self.place())
            .window_title(t!("notifications"))
    }

    fn run(&mut self, command: NoteCommand, cx: &mut Cx<Center>) {
        match &command {
            NoteCommand::Look => self.settle(),
            NoteCommand::Dismiss(id) => {
                let ids = vec![*id];
                cx.send(&self.notes, NotesCommand::Ask(Request::Clear { ids }));
            }
            NoteCommand::ClearAll => {
                cx.send(&self.notes, NotesCommand::Ask(Request::ClearAll));
            }
            NoteCommand::Fold(key) => {
                if self.open.contains(key) {
                    self.open.retain(|open| open != key);
                } else {
                    self.open.push(key.clone());
                }
                self.settle();
                self.want(cx);
            }
            NoteCommand::Typed(id, typed) => {
                self.replies.insert(*id, typed.clone());
                self.settle();
            }
            NoteCommand::Scrolled(near_end) => {
                if *near_end && self.built < self.rows.len() {
                    self.built += BUILT;
                    self.want(cx);
                }
            }
            NoteCommand::Minute(now) => self.now = *now,
            NoteCommand::Focus(name) => cx.focus(*name),
            NoteCommand::Month(0) => self.ahead = 0,
            NoteCommand::Month(by) => self.ahead = (self.ahead + by).clamp(-MONTHS, MONTHS),
            NoteCommand::Quick(command) => {
                cx.send(&self.quick, command.clone());
            }
            NoteCommand::Quiet(on) => {
                let switch = if *on { Switch::On } else { Switch::Off };
                let change = Change::DoNotDisturb(switch);
                cx.send(&self.notes, NotesCommand::Ask(Request::Set { change }));
            }
            NoteCommand::Close => {
                let open = self.notes.get().center();
                if let Some(window) = open {
                    cx.send(&self.notes, NotesCommand::CenterClosed(window));
                }
                cx.close_window();
            }
            other => {
                let reply = match other {
                    NoteCommand::Reply(id) => self.replies.remove(id).unwrap_or_default(),
                    _ => String::new(),
                };
                notes::run(other, self.screen, &self.notes, &self.desk, &reply, cx);
            }
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        let quick = self.quick.get();
        let fixed = match command {
            NoteCommand::Quick(QuickCommand::Flip(switch, _)) => quick.is_fixed(*switch),
            NoteCommand::Quick(QuickCommand::On(Tile::Night, _)) => {
                quick.is_fixed(Turns::NightLight)
            }
            NoteCommand::Quick(QuickCommand::On(Tile::Dark, _) | QuickCommand::Dark(_)) => {
                quick.is_fixed(Turns::Contrast)
            }
            NoteCommand::Quick(QuickCommand::Warmth(_)) => quick.warmth_fixed(),
            _ => false,
        };
        if fixed {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn start(&self, cx: &mut Cx<Center>) {
        self.want(cx);
    }

    fn subscriptions(&self) -> Subscriptions<NoteCommand> {
        subscriptions![
            changes(&self.notes, NoteCommand::Look),
            changes(&self.quick, NoteCommand::Look),
            every(Duration::from_secs(60), NoteCommand::Minute),
            // The brightness keys change the backlight, which tells nobody.
            self.quick
                .get()
                .brightness()
                .is_some()
                .then(|| { every(LIT_AGAIN, |_| NoteCommand::Quick(QuickCommand::Backlight)) }),
        ]
    }
}
