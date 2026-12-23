// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The banners: one panel in the bottom corner by the notification area,
//! there only while a banner shows, the newest nearest the corner. It never
//! takes the keyboard by itself.

use std::collections::HashMap;

use dukui::Weight;
use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId, edge};

use super::center::notes::{self, NoteCommand, card};
use super::{ABOVE, BAR, EDGE, lists, over, own_picture, points};
use crate::desk::Desk;
use crate::look::{Face, Ground, Watch, aside, ground, held, plate, small_cross};
use crate::notes::{Notes, NotesCommand};
use crate::pictures::Own;
use crate::quick::Quick;

/// How wide a banner is.
const WIDE: f64 = 300.0;

/// Whether the person's language is written from the right, which puts the
/// notification area at the left.
pub(super) fn from_the_right() -> bool {
    let locale = system::locale().to_string();
    let language = locale.split(['-', '_']).next().unwrap_or_default();
    ["ar", "dv", "fa", "he", "ps", "sd", "ug", "ur", "yi"].contains(&language)
}

/// The place of a panel `width` wide in the corner by the notification area,
/// `gap` above the taskbar.
pub(super) fn corner(width: u32, height: u32, gap: i32) -> PanelPlace {
    let (side, margin) = if from_the_right() {
        (edge::LEFT, [0, 0, gap, gap])
    } else {
        (edge::RIGHT, [0, gap, gap, 0])
    };
    PanelPlace { size: (width, height), edges: side | edge::BOTTOM, margin, reserve: 0 }
}

/// The banners while they show.
struct Banners {
    notes: Shared<Notes>,
    quick: Shared<Quick>,
    desk: Shared<Desk>,
    screen: ScreenId,
    replies: HashMap<u64, String>,
    now: DateTime,
}

/// Opens the banners on `screen`.
pub(super) fn open<T: Component>(
    screen: ScreenId,
    notes: &Shared<Notes>,
    quick: &Shared<Quick>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) -> WindowId {
    let place = corner(points(WIDE), 0, EDGE as i32);
    let panel = Panel { lent: true, ..over(screen, "banners", place) };
    let banners = Banners {
        notes: notes.clone(),
        quick: quick.clone(),
        desk: desk.clone(),
        screen,
        replies: HashMap::new(),
        now: cx.now(),
    };
    cx.open_window(Window::new(banners).panel(panel).unique(screen.0))
}

/// How high the banner `id` is at the most: its frame and first line, and
/// then each part that it has.
fn height(notes: &Notes, id: u64) -> f64 {
    let lines = |text: &str, across: usize, most: usize| {
        (text.chars().count().div_ceil(across).min(most) * 16) as f64
    };
    let Some(note) = notes.get(id) else { return 80.0 };
    let part = |there: bool, height: f64| if there { height } else { 0.0 };
    let buttons = note.actions.len().div_ceil(2) as f64;
    60.0 + lines(&note.title, 30, 2)
        + lines(&note.body, 34, 4)
        + part(note.progress.is_some(), 14.0)
        + part(notes.picture(id).is_some(), 100.0)
        + 32.0 * buttons
        + part(note.reply.is_some(), 34.0)
        + part(note.asks, 84.0)
}

/// How many of the banners, the newest first, have room in `room`. One
/// always shows.
fn that_fit(notes: &Notes, room: f64) -> usize {
    let mut left = room;
    let fit = notes.banners().iter().take_while(|banner| {
        left -= height(notes, banner.id) + EDGE;
        left >= 0.0
    });
    fit.count().max(1)
}

/// `inside` on a sheet of its own in a frame, as a panel has them.
fn framed(inside: Element<NoteCommand>) -> Element<NoteCommand> {
    // The words stand a little farther from the sheet's sides than from its
    // top, as in the drawing.
    let side = || spacer().width(Length::Fixed(2.0));
    let inside = row![side(), inside.width(Length::Fill), side()].spacing(0.0);
    let sheet = ground(Ground::Sheet, inside.width(Length::Fill)).width(Length::Fill);
    ground(Ground::Frame, col![sheet].padding(EDGE).width(Length::Fill)).width(Length::Fill)
}

/// The word that `missed` notifications came while the person was not to be
/// disturbed.
fn quiet_over(desk: &Desk, missed: u32) -> Element<NoteCommand> {
    let side = Length::Fixed(16.0);
    let close = plate(Face::Item, t!("dismiss"), NoteCommand::Dismiss(0))
        .holds([small_cross()])
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(18.0));
    let head = row![
        own_picture(desk, Own::Quiet).width(side).height(side),
        aside(t!("do-not-disturb")),
        spacer().width(Length::Fill),
        close,
    ]
    .spacing(6.0)
    .align(Align::Center)
    .width(Length::Fill);
    let words = text(t!("quiet-over", count = missed));
    let words = words.style(TextStyle::body().size(12.0).weight(Weight::Semibold));
    col![head, words].spacing(4.0).padding(10.0).width(Length::Fill)
}

impl Component for Banners {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        let desk = self.desk.get();
        let notes = self.notes.get();
        let high = desk.screen(self.screen).map_or(600, |screen| screen.size.height);
        let mut place = corner(points(WIDE), 0, EDGE as i32);
        let mut room = (f64::from(high) - BAR) / system::accessibility().text_size();
        // The list of the volumes has the corner, and they are over it if
        // one has room there.
        let list = {
            let quick = self.quick.get();
            quick.lists_on(self.screen).then(|| lists::high(quick.volumes().len()))
        };
        let newest = notes.banners().first().map_or(0.0, |banner| height(&notes, banner.id));
        if let Some(list) = list.filter(|list| list + newest + EDGE <= room) {
            place.margin[2] += ABOVE + points(list) as i32;
            room -= list;
        }
        let fit = that_fit(&notes, room);
        // The newest is the last, which lies nearest the corner.
        let banners = notes.banners().iter().take(fit).rev().filter_map(|banner| {
            let id = banner.id;
            let inside = if id == 0 {
                quiet_over(&desk, notes.missed())
            } else {
                let note = notes.get(id)?;
                let reply = self.replies.get(&id).map_or("", String::as_str);
                // Those that came too fast show none of their own.
                let sender = Notes::sender_key(note);
                let more = notes
                    .kept()
                    .iter()
                    .filter(|other| !other.banner && Notes::sender_key(other) == sender)
                    .map(|other| other.crowded)
                    .max()
                    .unwrap_or(0);
                card(&desk, &notes, note, reply, self.now, Some(more))
            };
            let watch = Watch {
                held: NoteCommand::Held(id, true),
                left: NoteCommand::Held(id, false),
                swiped: NoteCommand::Dismiss(id),
            };
            Some(held(watch, framed(inside)).width(Length::Fill).key(id))
        });
        dukui::col(banners.collect::<Vec<_>>()).spacing(EDGE).width(Length::Fill).panel_place(place)
    }

    fn run(&mut self, command: NoteCommand, cx: &mut Cx<Banners>) {
        match &command {
            NoteCommand::Look => {
                // Another screen's taskbar has them when it is the main one.
                let here = self.desk.get().main_screen() == Some(self.screen);
                if !here || self.notes.get().banners().is_empty() {
                    cx.close_window();
                }
            }
            NoteCommand::Dismiss(id) => {
                cx.send(&self.notes, NotesCommand::Away(*id));
            }
            NoteCommand::Held(id, held) => {
                cx.send(&self.notes, NotesCommand::Held(*id, *held));
            }
            NoteCommand::Typed(id, typed) => {
                self.replies.insert(*id, typed.clone());
            }
            NoteCommand::Minute(now) => self.now = *now,
            other => {
                let reply = match other {
                    NoteCommand::Reply(id) => self.replies.remove(id).unwrap_or_default(),
                    _ => String::new(),
                };
                notes::run(other, self.screen, &self.notes, &self.desk, &reply, cx);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<NoteCommand> {
        subscriptions![
            changes(&self.notes, NoteCommand::Look),
            changes(&self.desk, NoteCommand::Look),
            every(Duration::from_secs(60), NoteCommand::Minute),
        ]
    }
}
