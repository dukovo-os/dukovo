// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A notification as a banner and as the center show it, the rows of the
//! center's list, and what a press on one does.

use std::path::PathBuf;

use dukui::prelude::*;
use dukui::shell::{How, ScreenId};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands, Weight};
use notifications::{Does, Group, Notification, Progress, Request, Show};

use super::super::{app_icon, leave, lines};
use crate::desk::{Desk, DeskCommand, WorkCommand};
use crate::files::Opens;
use crate::icons::Side;
use crate::look::{Face, Ground, Stroke, aside, ground, plate, small_cross, strokes};
use crate::menus::{self, Icon, Line};
use crate::notes::{self, Notes, NotesCommand};
use crate::quick::QuickCommand;

/// How many of an app's show before they are folded.
const UNFOLDED: usize = 3;

/// What reaches the banners and the center.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::panels) enum NoteCommand {
    /// A notification, or the button of this ID and words, was pressed.
    Press(u64, Option<(String, String)>),
    /// Its ✕ was pressed, or Delete.
    Dismiss(u64),
    /// Its app's are to show so.
    Choose(Group, Show),
    /// The reply to this one holds this.
    Typed(u64, String),
    /// Send the reply.
    Reply(u64),
    /// A line of a menu was chosen.
    Act(Line),
    /// Be done with all.
    ClearAll,
    /// Show all of this sender's, or fold them again.
    Fold(String),
    /// The pointer or the keyboard is in this banner, or no longer.
    Held(u64, bool),
    /// The center's list was scrolled, near to the last row built or not.
    Scrolled(bool),
    /// One of the quick settings was used.
    Quick(QuickCommand),
    /// Do not disturb on, or off.
    Quiet(bool),
    /// The month by so many months, or with 0 back to today's.
    Month(i32),
    /// Give the keyboard to the part of the quick settings of this name.
    Focus(&'static str),
    /// The notifications or the desktop changed.
    Look,
    /// The minute changed.
    Minute(DateTime),
    /// It is to close.
    Close,
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Press(..) => "note.press",
            NoteCommand::Dismiss(_) => "note.dismiss",
            NoteCommand::Choose(..) => "note.choose",
            NoteCommand::Typed(..) => "note.typed",
            NoteCommand::Reply(_) => "note.reply",
            NoteCommand::Act(_) => "note.act",
            NoteCommand::ClearAll => "note.clear-all",
            NoteCommand::Fold(_) => "note.fold",
            NoteCommand::Held(..) => "note.held",
            NoteCommand::Scrolled(_) => "note.scrolled",
            NoteCommand::Quick(command) => command.id(),
            NoteCommand::Quiet(_) => "note.quiet",
            NoteCommand::Month(_) => "note.month",
            NoteCommand::Focus(_) => "note.focus",
            NoteCommand::Look => "note.look",
            NoteCommand::Minute(_) => "note.minute",
            NoteCommand::Close => "note.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::Act(line) => lines::attributes(line),
            NoteCommand::Close => Attributes::new().standard("app.close"),
            NoteCommand::Quick(command) => command.attributes(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            NoteCommand::Press(_, Some((_, label))) => Text::data(label),
            NoteCommand::Choose(_, Show::Banner) => t!("keep"),
            NoteCommand::Choose(_, Show::Center) => t!("quietly"),
            NoteCommand::Choose(_, Show::Off) => t!("turn-off"),
            NoteCommand::Reply(_) => t!("send"),
            NoteCommand::Typed(..) => t!("reply-to"),
            NoteCommand::ClearAll => t!("clear-all"),
            NoteCommand::Act(line) => return lines::message(line),
            NoteCommand::Quick(command) => return command.message(),
            NoteCommand::Month(0) => t!("go-to-today-line"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for NoteCommand {
    fn with_value(self, value: bool) -> NoteCommand {
        match self {
            NoteCommand::Quick(command) => NoteCommand::Quick(command.with_value(value)),
            other => other,
        }
    }
}

impl SetsValue<u8> for NoteCommand {
    fn with_value(self, value: u8) -> NoteCommand {
        match self {
            NoteCommand::Quick(command) => NoteCommand::Quick(command.with_value(value)),
            other => other,
        }
    }
}

impl SetsValue<String> for NoteCommand {
    fn with_value(self, value: String) -> NoteCommand {
        match self {
            NoteCommand::Typed(id, _) => NoteCommand::Typed(id, value),
            other => other,
        }
    }
}

/// The `icon` of a sender, or the plain program's.
pub(super) fn sign<C: Commands>(desk: &Desk, icon: Option<&Icon>) -> Element<C> {
    const SIDE: f64 = 16.0;
    match icon {
        Some(Icon::Set(name)) => {
            icon::decorative(name).width(Length::Fixed(SIDE)).height(Length::Fixed(SIDE))
        }
        Some(Icon::App(app)) => app_icon(desk, Some(app), Side::Bar, SIDE),
        // No sender has one of the desktop's own.
        Some(Icon::Own(_)) | None => app_icon(desk, None, Side::Bar, SIDE),
    }
}

/// When `note` came, in words, at `now`.
fn when(note: &Notification, now: DateTime) -> Option<Text> {
    let then: DateTime = note.time.parse().ok()?;
    let ago = now.since(then).as_secs();
    Some(if ago < 60 {
        t!("when-now")
    } else if ago < 3600 {
        t!("when-minutes", count = ago / 60)
    } else if then.date() == now.date() {
        t!("when-hours", count = ago / 3600)
    } else if then.date().plus_days(1) == now.date() {
        t!("when-yesterday")
    } else {
        format::date(then.date(), DateStyle::Short)
    })
}

/// The card of `note`, with `reply` in its field. In a banner `banner` is
/// how many more came that show none of their own.
pub(in crate::panels) fn card(
    desk: &Desk,
    notes: &Notes,
    note: &Notification,
    reply: &str,
    now: DateTime,
    banner: Option<u32>,
) -> Element<NoteCommand> {
    let id = note.id;
    let from = Notes::sender(note, desk.apps());
    let close =
        plate(Face::Item, t!("dismiss-of", title = note.title.clone()), NoteCommand::Dismiss(id))
            .holds([small_cross()])
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(18.0));
    let head = row![
        sign(desk, Notes::icon(note, desk.apps()).as_ref()),
        // The words below are named with it.
        aside(Text::data(&from)).unsaid(),
        when(note, now).map(aside),
        spacer().width(Length::Fill),
        close,
    ]
    .spacing(6.0)
    .align(Align::Center)
    .width(Length::Fill);
    let title = text(Text::data(&note.title))
        .style(TextStyle::body().size(12.0).weight(Weight::Semibold))
        .max_lines(2);
    let body = (!note.body.is_empty()).then(|| {
        let body = text(Text::data(&note.body)).max_lines(4);
        // What someone wrote is there to be read, not only told of.
        let written = note.reply.is_some();
        if written { body.style(TextStyle::body().size(12.0)) } else { body.caption() }
            .into_element()
    });
    let words = col![title.into_element(), body].spacing(2.0).align(Align::Start);
    let name = if note.body.is_empty() {
        format!("{from}: {}", note.title)
    } else {
        format!("{from}: {}. {}", note.title, note.body)
    };
    let mut press = plate(Face::Item, Text::data(&name), NoteCommand::Press(id, None));
    if banner.is_some() {
        press = press.swiped(NoteCommand::Dismiss(id));
    }
    let press = press.holds([words.width(Length::Fill)]).width(Length::Fill);
    let delete = Stroke { code: KeyCode::Delete, control: false, shift: false };
    let press = strokes(vec![(delete, NoteCommand::Dismiss(id))], press).width(Length::Fill);
    let bar = note.progress.map(|done| {
        let bar = match done {
            Progress::Percent(percent) => progress(f64::from(percent.min(100)) / 100.0),
            // How far nobody knows shows as a bar that is empty.
            Progress::Unknown => progress(0.0),
        };
        bar.into_element().width(Length::Fill)
    });
    let picture = notes.picture(id).map(|picture| {
        image::decorative(picture.clone())
            .fit(Fit::Contain)
            .width(Length::Fill)
            .height(Length::Fixed(96.0))
    });
    let buttons = (!note.actions.is_empty()).then(|| {
        let buttons = note.actions.iter().filter(|a| Some(&a.id) != note.open.as_ref()).map(|a| {
            let pressed = NoteCommand::Press(id, Some((a.id.clone(), a.label.clone())));
            button(pressed).into_element().key(a.id.clone())
        });
        // A button that the notification itself is too is shown all the same.
        let opens = note.actions.iter().filter(|a| Some(&a.id) == note.open.as_ref()).map(|a| {
            let pressed = NoteCommand::Press(id, Some((a.id.clone(), a.label.clone())));
            button(pressed).into_element().key(a.id.clone())
        });
        dukui::layout::wrap(opens.chain(buttons).collect::<Vec<_>>()).spacing(6.0).line_spacing(6.0)
    });
    let field = note.reply.as_ref().map(|empty| {
        row![
            text_field(reply, move |typed| NoteCommand::Typed(id, typed))
                .placeholder(Text::data(empty))
                .on_submit(NoteCommand::Reply(id))
                .width(Length::Fill),
            button(NoteCommand::Reply(id)).primary(),
        ]
        .spacing(6.0)
        .align(Align::Center)
        .width(Length::Fill)
    });
    let more = banner.filter(|more| *more > 0);
    let more = more.map(|more| text(t!("and-more", count = more)).caption());
    let asks = note.asks.then(|| {
        let group = note.group();
        let choose = |show| button(NoteCommand::Choose(group.clone(), show));
        // Its field has the one button that stands out, where there is one.
        let keep = choose(Show::Banner);
        let keep = if note.reply.is_none() { keep.primary() } else { keep };
        col![
            ground(Ground::Divide, spacer().width(Length::Fill).height(Length::Fixed(1.0))),
            aside(t!("keep-asks")),
            wrap![
                keep.into_element().key(0),
                choose(Show::Center).into_element().key(1),
                choose(Show::Off).into_element().key(2)
            ]
            .spacing(6.0)
            .line_spacing(6.0),
        ]
        .spacing(6.0)
        .width(Length::Fill)
    });
    let card = col![head, press, bar, picture, buttons, field, more, asks]
        .spacing(4.0)
        .width(Length::Fill);
    let card = card.padding(if banner.is_some() { 10.0 } else { 8.0 });
    let of_sender = notes.of_sender(note);
    let menu = menus::notification(note, &from, notes.shows(note), of_sender, desk.rules());
    card.context_menu(lines::menu(desk, menu, NoteCommand::Act))
}

/// A row of the center's list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    /// A notification, with what its reply field holds.
    Note(Box<Notification>, String),
    /// How many of a sender there are, folded or not.
    Fold {
        /// What tells the sender from others.
        key: String,
        /// What it is called.
        app: String,
        /// Its icon.
        icon: Option<Icon>,
        /// How many there are.
        count: usize,
        /// Whether they show.
        unfolded: bool,
    },
}

impl Row {
    /// What tells it from the others.
    pub(super) fn key(&self) -> (u64, String) {
        match self {
            Row::Note(note, _) => (note.id, String::new()),
            Row::Fold { key, .. } => (0, key.clone()),
        }
    }
}

/// The rows of `kept`, which is the newest first: by sender, the one with the
/// newest first, and more than [`UNFOLDED`] folded unless in `open` or while
/// the person writes a reply to one.
pub(super) fn rows(
    desk: &Desk,
    kept: &[Notification],
    open: &[String],
    replies: impl Fn(u64) -> String,
) -> Vec<Row> {
    let mut groups: Vec<(String, Vec<&Notification>)> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for note in kept {
        let key = Notes::sender_key(note);
        let index = *at.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[index].1.push(note);
    }
    let mut rows = Vec::new();
    for (key, notes) in groups {
        let note = |note: &Notification| Row::Note(Box::new(note.clone()), replies(note.id));
        if notes.len() > UNFOLDED {
            let written = notes.iter().any(|note| !replies(note.id).is_empty());
            let unfolded = written || open.contains(&key);
            rows.push(Row::Fold {
                key,
                app: Notes::sender(notes[0], desk.apps()),
                icon: Notes::icon(notes[0], desk.apps()),
                count: notes.len(),
                unfolded,
            });
            if !unfolded {
                continue;
            }
        }
        rows.extend(notes.into_iter().map(note));
    }
    rows
}

/// What the commands that the banners and the center share do.
pub(in crate::panels) fn run<T: Component>(
    command: &NoteCommand,
    screen: ScreenId,
    notes: &Shared<Notes>,
    desk: &Shared<Desk>,
    reply: &str,
    cx: &mut Cx<T>,
) {
    match command {
        NoteCommand::Press(id, action) => {
            press(*id, action.as_ref().map(|(id, _)| id.as_str()), screen, notes, desk, cx);
        }
        NoteCommand::Choose(group, show) => {
            cx.send(notes, NotesCommand::Ask(notes::choose(group.clone(), *show)));
        }
        NoteCommand::Reply(id) if !reply.trim().is_empty() => {
            let text = reply.chars().take(notifications::REPLY_MAX).collect();
            cx.send(notes, NotesCommand::Ask(Request::Reply { id: *id, text }));
        }
        NoteCommand::Act(line) => {
            if let Some(action) = line.action.clone() {
                super::super::acts::act(action, screen, desk, cx);
            }
        }
        _ => {}
    }
}

/// The app `app` starts, in `folder` if one is named, at this press of the
/// person's.
fn start<T: Component>(app: String, folder: Option<PathBuf>, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let (how, typed) = (How::Person, String::new());
    cx.send(desk, DeskCommand::Open { app, task: None, folder, how, typed });
}

/// Does what a press on the notification `id` asks, or on its button
/// `action`.
pub(in crate::panels) fn press<T: Component>(
    id: u64,
    action: Option<&str>,
    screen: ScreenId,
    notes: &Shared<Notes>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let plan = {
        let desk = desk.get();
        notes.get().plan(id, action, desk.apps(), desk.windows())
    };
    let Some(plan) = plan else { return };
    // The notification stays until updated(8) says that it is done, as an
    // administrator's password may be asked for first.
    if let Some(Does::UpdateNow | Does::UpdateTonight) = plan.does {
        match (&plan.does, notes.get().restarts(id)) {
            (Some(Does::UpdateTonight), _) => {
                cx.send(desk, DeskCommand::update("tonight"));
            }
            (_, true) => leave::open_to_update(screen, desk, cx),
            (_, false) => {
                cx.send(desk, DeskCommand::update("apps"));
            }
        }
        return;
    }
    match (plan.request, plan.comes) {
        (Some(Request::Press { id, action: Some(action), .. }), true) => {
            cx.send(notes, NotesCommand::Press(id, action));
        }
        (Some(request), _) => {
            cx.send(notes, NotesCommand::Ask(request));
        }
        (None, _) => {}
    }
    if let Some(launcher) = plan.start {
        start(launcher, None, desk, cx);
    }
    if let Some(window) = plan.raise {
        cx.send(desk, DeskCommand::Show(window));
    }
    match plan.does {
        Some(Does::OpenFolder(folder)) => {
            cx.send(desk, DeskCommand::Do(Opens::Folder(folder.into()).into()));
        }
        Some(Does::Eject(name)) => {
            cx.send(desk, DeskCommand::Eject(name));
        }
        Some(Does::OpenBySize(folder)) => {
            cx.send(desk, DeskCommand::Do(Opens::BySize(folder.into()).into()));
        }
        Some(Does::BringInPhotos(phone)) => {
            cx.send(desk, DeskCommand::Do(Opens::BringIn(phone.into()).into()));
        }
        Some(Does::EmptyTrash) => {
            cx.send(desk, DeskCommand::Do(Opens::EmptyTrash.into()));
        }
        Some(Does::ShowWork) => {
            cx.send(desk, DeskCommand::Do(Opens::Work.into()));
        }
        Some(Does::GoOn(job)) => {
            cx.send(desk, DeskCommand::Work(WorkCommand::GoOn(job)));
        }
        Some(Does::LeaveIt(job)) => {
            cx.send(desk, DeskCommand::Work(WorkCommand::LeaveIt(job)));
        }
        Some(Does::UpdateNow | Does::UpdateTonight) | None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::english;

    #[test]
    fn the_time_is_in_minutes_over_midnight_and_yesterday_after_an_hour() {
        let at = |time: &str, now: &str| {
            let note = Notification { time: time.into(), ..Notification::default() };
            when(&note, now.parse().unwrap()).map(|words| english(&words))
        };
        for (time, now, words) in [
            ("2026-12-11T23:50:00Z", "2026-12-12T00:10:00Z", "20 min"),
            ("2026-12-11T23:00:00Z", "2026-12-12T00:30:00Z", "Yesterday"),
            ("2026-12-12T09:00:00Z", "2026-12-12T12:30:00Z", "3 h"),
            ("2026-12-12T12:29:30Z", "2026-12-12T12:30:00Z", "now"),
            // The clock was set back since.
            ("2026-12-12T13:00:00Z", "2026-12-12T12:30:00Z", "now"),
        ] {
            assert_eq!(at(time, now).as_deref(), Some(words), "{time} at {now}");
        }
        assert_eq!(at("", "2026-12-12T00:10:00Z"), None);
    }
}
