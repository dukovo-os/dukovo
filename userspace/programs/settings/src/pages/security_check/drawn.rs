// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the points look: the lines of those that are open, kept, in order and
//! not looked at, and the dialog on what to do.

use dukui::dialog::{Dialog, dialog};
use dukui::icon::decorative;
use dukui::prelude::*;

use super::{ID, Points, PointsCommand, words};
use crate::checked::{Checked, Found, KeptPoints, NotKnown, Point};
use crate::look::title;
use crate::pages::date_time;
use crate::pages::overview::heading;
use crate::window::WindowCommand;

/// How many open points show on a page that has others things too. The rest
/// is a number there, beside the way to all of them.
const OPEN_MOST: usize = 5;

/// How wide what was found is beside a point that is in order.
const DETAIL: f64 = 260.0;

/// How wide the dialog on what to do is.
const DIALOG: f64 = 520.0;

/// The points by what counts of them.
struct Sorted<'a> {
    open: Vec<&'a Point>,
    kept: Vec<&'a Point>,
    in_order: Vec<&'a Point>,
    skipped: Vec<&'a Point>,
}

impl<'a> Sorted<'a> {
    fn of(checked: &'a Checked, keeps: &KeptPoints) -> Sorted<'a> {
        let (kept, open) = checked
            .points
            .iter()
            .filter(|point| point.is_open())
            .partition(|point| keeps.has(point));
        let found = |found| checked.points.iter().filter(move |point| point.found == found);
        let (in_order, skipped) = (found(Found::Passed), found(Found::Skipped));
        // What failed stands before what warns.
        let mut open: Vec<&Point> = open;
        open.sort_by_key(|point| point.found != Found::Failed);
        Sorted { open, kept, in_order: in_order.collect(), skipped: skipped.collect() }
    }
}

/// A point's words, with a caption under them.
fn said(words: Text, captions: impl IntoIterator<Item = Text>) -> Element<PointsCommand> {
    let captions = captions.into_iter().map(|words| text(words).caption().into_element());
    let parts = std::iter::once(text(words).into_element()).chain(captions);
    col(parts.collect::<Vec<_>>()).spacing(2.0).read_as_one()
}

fn icon(point: &Point) -> &'static str {
    match point.found {
        Found::Passed => "dialog-success",
        Found::Warning => "dialog-warning",
        Found::Failed => "dialog-error",
        Found::Skipped => "dialog-information",
    }
}

/// The button by which the system itself mends the point, if it can.
fn mends(point: &Point) -> Option<Element<PointsCommand>> {
    Some(match point.id.as_deref()? {
        "SEC-102" => button(PointsCommand::TurnOn).into_element(),
        "SEC-130" => button(WindowCommand::AskRestart).into_element(),
        "SEC-140" => button(WindowCommand::Go(date_time::PAGE.id))
            .content(text(t!("date-and-time")))
            .accessible_name(t!("date-and-time")),
        _ => return None,
    })
}

impl<const WHOLE: bool> Points<WHOLE> {
    pub(super) fn drawn(&self) -> Element<PointsCommand> {
        let shown = match &self.found {
            None => text(t!("promise-reading")).caption().into_element(),
            Some(Err(why)) => self.not_known(why),
            Some(Ok(checked)) if WHOLE => self.all(checked),
            Some(Ok(checked)) => self.some(checked),
        };
        let asked = self.shows.as_ref().and_then(|name| self.named(name));
        shown.dialog(asked.map(what_to_do))
    }

    /// The button that has somebody look now, called `words`.
    fn again(&self, words: Text) -> Element<PointsCommand> {
        let again = button(PointsCommand::Again).content(text(words.clone()));
        let again = if self.looks { again.progress(None) } else { again };
        again.accessible_name(words)
    }

    /// Why nothing is known, with what there is to do.
    fn not_known(&self, why: &NotKnown) -> Element<PointsCommand> {
        let (icon, words, more, again) = match why {
            NotKnown::Never => {
                let again = self.again(t!("points-now"));
                ("dialog-information", t!("points-never"), t!("points-never-more"), Some(again))
            }
            NotKnown::AdministratorsOnly => (
                "dialog-information",
                t!("points-administrators"),
                t!("points-administrators-more"),
                None,
            ),
            NotKnown::Unread(why) => {
                let again = self.again(t!("points-again"));
                ("dialog-warning", t!("points-unread"), why.clone(), Some(again))
            }
        };
        let line = box_line(said(words, [more])).icon(decorative(icon));
        let line = line.at_end(again.unwrap_or_else(Element::empty));
        let head = (!WHOLE).then(|| heading(t!("security-check")));
        col![head, line_box([line])].spacing(8.0).width(Length::Fill)
    }

    /// When it was looked.
    fn when(&self, checked: &Checked) -> Text {
        let day = match checked.at.date().days_until(self.now.date()) {
            0 => "today",
            1 => "yesterday",
            _ => "other",
        };
        let date = format::day(checked.at.date(), self.now.date());
        t!("points-checked", day = day, time = format::time(checked.at.time()), date = date)
    }

    /// What is open, for a page that has other things too.
    fn some(&self, checked: &Checked) -> Element<PointsCommand> {
        let keeps = self.kept.get();
        let sorted = Sorted::of(checked, &keeps);
        let open = sorted.open.len();
        let lines = sorted.open.iter().take(OPEN_MOST).map(|point| open_line::<WHOLE>(point));
        let more = open.checked_sub(OPEN_MOST).filter(|more| *more > 0).map(|more| {
            box_line(text(t!("points-more", count = more)))
                .icon(decorative("dialog-warning"))
                .at_end(Element::empty())
                .key("more")
        });
        let names = words::in_order(&checked.points, |point| point.found == Found::Passed);
        let names: Vec<String> = names.iter().map(format::in_words).collect();
        let when = self.when(checked);
        let when = if names.is_empty() {
            when
        } else {
            t!("points-among", names = format::list(names), checked = when)
        };
        let (kept, skipped) = (sorted.kept.len(), sorted.skipped.len());
        let captions = [
            Some(when),
            (kept > 0).then(|| t!("points-kept", count = kept)),
            (skipped > 0).then(|| t!("points-skipped", count = skipped)),
        ];
        let all = button(WindowCommand::Go(ID)).content(text(t!("points-all")));
        let all = all.accessible_name(t!("points-all"));
        let in_order = box_line(said(
            t!("points-in-order", count = sorted.in_order.len()),
            captions.into_iter().flatten(),
        ))
        .icon(decorative("dialog-success"))
        .at_end(all)
        .key("in order");
        let lines = line_box(lines.chain(more).chain([in_order]));
        col![heading(t!("points-heading", count = open)), lines].spacing(8.0).width(Length::Fill)
    }

    /// All of them.
    fn all(&self, checked: &Checked) -> Element<PointsCommand> {
        let keeps = self.kept.get();
        let sorted = Sorted::of(checked, &keeps);
        let open = sorted.open.len();
        let sign = if open == 0 { "dialog-success" } else { "dialog-warning" };
        let sum = box_line(said(t!("points-open", count = open), [self.when(checked)]))
            .icon(decorative(sign))
            .at_end(self.again(t!("points-again")));
        let part = |key, words: Text, points: &[&Point], line: fn(&Point) -> BoxLine<_>| {
            let lines = line_box(points.iter().map(|point| line(point)));
            let part = col![heading(words), lines].spacing(8.0).width(Length::Fill);
            (!points.is_empty()).then(|| part.key(key))
        };
        let parts = [
            Some(line_box([sum]).into_element().key("sum")),
            part("open", t!("points-are-open"), &sorted.open, open_line::<WHOLE>),
            part("kept", t!("points-are-kept"), &sorted.kept, kept_line),
            part("in order", t!("points-are-in-order"), &sorted.in_order, as_found),
            part("skipped", t!("points-are-skipped"), &sorted.skipped, as_found),
        ];
        col(parts.into_iter().flatten().collect::<Vec<_>>()).spacing(14.0).width(Length::Fill)
    }
}

/// One that is open.
fn open_line<const WHOLE: bool>(point: &Point) -> BoxLine<PointsCommand> {
    let wrong = words::wrong(point);
    let what = || {
        button(PointsCommand::What(point.name()))
            .accessible_name(t!("points-what-of", point = wrong.clone()))
    };
    let keep = point.may_be_kept().then(|| {
        button(PointsCommand::Keep(point.name()))
            .accessible_name(t!("points-keep-of", point = wrong.clone()))
    });
    let mends = mends(point);
    let what = (WHOLE || mends.is_none()).then(what);
    box_line(said(wrong.clone(), words::captions(point)))
        .icon(decorative(icon(point)))
        .at_end(row![mends, what, keep].spacing(8.0))
        .key(point.name())
}

/// One that the person keeps as it is.
fn kept_line(point: &Point) -> BoxLine<PointsCommand> {
    let wrong = words::wrong(point);
    let take_up = button(PointsCommand::TakeUp(point.name()))
        .accessible_name(t!("points-take-up-of", point = wrong.clone()));
    box_line(said(wrong, words::captions(point)))
        .icon(decorative("dialog-information"))
        .at_end(take_up)
        .key(point.name())
}

/// One that is in order or could not be looked at, with what was found.
fn as_found(point: &Point) -> BoxLine<PointsCommand> {
    let found = text(Text::data(&point.detail)).caption().into_element().max_width(DETAIL);
    box_line(said(words::name(point), words::why(point)))
        .icon(decorative(icon(point)))
        .beside(found)
        .key(format!("{} {} {}", point.area, point.check, point.detail))
}

/// What was found of the point, why it matters and what there is to do.
fn what_to_do(point: &Point) -> Dialog<PointsCommand> {
    let known = point.id.as_deref().and_then(words::warning);
    let does = known.map(|(_, does)| text(does));
    let found = t!("points-found", found = Text::data(&point.detail));
    // The check's own words name the commands for a terminal.
    let fix = point.fix.as_ref().map(|fix| {
        let words = text(t!("points-in-a-terminal")).caption();
        col![words, text(Text::data(fix))].spacing(2.0)
    });
    let content = col![
        title(words::wrong(point), TextStyle::heading(), 1),
        words::why(point).map(text),
        does,
        fix,
        text(found).caption(),
    ];
    dialog(content.spacing(10.0).width(Length::Fill))
        .width(DIALOG)
        .button(PointsCommand::Help)
        .button(PointsCommand::Close)
        .on_cancel(PointsCommand::Close)
}
