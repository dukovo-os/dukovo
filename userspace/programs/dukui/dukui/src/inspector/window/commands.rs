// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Commands panel of the inspector's window: the table of the steps,
//! what the chosen one changed, and at the foot the line of time, which
//! shows the app as it was in a second window.

use std::cell::Cell;
use std::rc::Rc;

use dukui_platform::{Key as Pressed, Named};
use dukui_render::geometry::{Circle, Point, Rect, Size};
use dukui_text::{TextStyle, Weight};
use dukui_tokens::Token;

use super::{Cmd, Inspector};
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::controls::canvas::{CanvasCx, CanvasNode};
use crate::controls::look::LookState;
use crate::element::{Element, IntoElement};
use crate::inspector::seen::{Ask, Key, Seen, message};
use crate::inspector::steps::{self, At, Row, TimeLine, step_of};
use crate::layout::{Align, Arrangement, Edge, Length, Space, arrange, scroll, spacer};
use crate::menu::{ContextMenu, item};
use crate::recording::past::Whose;
use crate::render::Painter;
use crate::widget::{KeyPhase, PointerPhase};
use crate::{
    Cx, FileRequest, Text, button, canvas, context_menu, info_bar, table, table_column, text,
};
use crate::{InfoKind, Selection};

/// The name of the table, for the row that the line of time stands at to
/// scroll into sight.
const TABLE: &str = "steps";

/// How tall the line of time is.
const LINE: f64 = 34.0;

/// How far from one bar to the next, at least, and how wide a bar is at
/// most.
const APART: f64 = 3.0;
const WIDEST: f64 = 4.0;

/// How many steps Page Up and Page Down go.
const PAGE: usize = 10;

/// How the line of time was last drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    width: f64,
    right_to_left: bool,
}

impl Drawn {
    /// Where on the line `step` of `steps` is.
    fn place(self, step: usize, steps: usize) -> f64 {
        let along = (step as f64 - 0.5) / steps.max(1) as f64 * self.width;
        if self.right_to_left { self.width - along } else { along }
    }

    /// The step of `steps` that is at `x`.
    fn step(self, x: f64, steps: usize) -> usize {
        let along = if self.right_to_left { self.width - x } else { x };
        let step = (along / self.width.max(1.0) * steps as f64).floor() + 1.0;
        (step.max(1.0) as usize).min(steps.max(1))
    }
}

/// The color of the bars of what came from `whose`.
fn color(whose: Whose) -> Token {
    match whose {
        Whose::Person => Token::Accent,
        Whose::Outside => Token::Ok,
        Whose::App => Token::Warn,
    }
}

/// What the line of time says where it stands `at`, of so many `steps`.
fn says(at: &At, steps: usize) -> Text {
    message("step-says")
        .arg("step", at.step)
        .arg("steps", steps)
        .arg("time", at.time.clone())
        .arg("command", at.command.clone())
}

/// A header over a part of the page, with a line after it.
fn header(words: Text) -> Element<Cmd> {
    let rule = canvas(|painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        painter.fill(&Rect::new(Point::default(), cx.size()), cx.color(Token::AreaBorder));
    });
    let rule = rule.into_element().width(Length::Fill).height(Length::Fixed(1.0));
    arrange(Arrangement::Row, [text(words).group_header().into_element(), rule])
        .spacing(Space::Related)
        .align(Align::Center)
}

impl Inspector {
    fn rows(&self) -> &[Row] {
        &self.seen.rows
    }

    /// The whole panel.
    pub(super) fn commands(&self) -> Element<Cmd> {
        let mut column = Vec::new();
        if let Some(trouble) = &self.seen.trouble {
            column.push(info_bar(InfoKind::Warning, trouble.clone()).into_element());
        }
        column.push(self.table());
        column.push(header(message("changed")));
        column.push(self.changed());
        let foot = match &self.seen.line {
            Some(line) => self.foot(line),
            None => arrange(
                Arrangement::Row,
                [
                    text(message("not-recorded")).caption().into_element().width(Length::Fill),
                    button(Cmd::Clear).into_element(),
                ],
            )
            .spacing(Space::Related)
            .align(Align::Center),
        };
        let above = arrange(Arrangement::Col, column)
            .spacing(Space::Related)
            .padding(Space::Related)
            .width(Length::Fill)
            .height(Length::Fill);
        let foot = foot.padding(Space::Tight).width(Length::Fill);
        arrange(Arrangement::Col, [above, crate::status_bar![foot]]).height(Length::Fill)
    }

    fn table(&self) -> Element<Cmd> {
        let muted = |words: &Text| text(words.clone()).single_line().muted();
        table(
            Inspector::rows,
            [
                table_column(message("column-time"), move |_: &Inspector, row: &Row| {
                    muted(&row.time)
                })
                .width(Length::Fixed(92.0)),
                table_column(message("column-place"), |_: &Inspector, row: &Row| {
                    text(row.place.clone()).single_line()
                })
                .width(Length::Fixed(130.0)),
                table_column(message("column-command"), |_: &Inspector, row: &Row| {
                    let name = text(row.command.clone()).single_line().into_element();
                    let wrong = row.wrong.then(|| crate::icon("dialog-warning", message("wrong")));
                    let row: Vec<Element<Cmd>> = wrong.into_iter().chain([name]).collect();
                    arrange(Arrangement::Row, row).spacing(Space::Tight).align(Align::Center)
                })
                .width(Length::Fixed(160.0)),
                table_column(message("column-with"), move |_: &Inspector, row: &Row| {
                    muted(&row.with)
                })
                .width(Length::Fill),
                table_column(message("column-from"), move |_: &Inspector, row: &Row| {
                    muted(&row.from)
                })
                .width(Length::Fixed(88.0)),
            ],
        )
        .key_by(|row| row.key)
        .selection(&self.selection, Cmd::Chosen)
        .single()
        .on_activate(|key: Key| Cmd::Go(step_of(key).unwrap_or_default()))
        .row_name(|_: &Inspector, row: &Row| row.command.clone())
        .anchor(Edge::Bottom)
        .empty(text(message("no-commands")))
        .into_element()
        .id(TABLE)
        .accessible_name(message("commands"))
        .context_menu(Inspector::row_menu)
        .width(Length::Fill)
        .height(Length::Share(3))
    }

    /// The menu of the chosen row.
    fn row_menu(&self) -> ContextMenu<Cmd> {
        if self.selection.only().is_none() {
            return context_menu![];
        }
        context_menu![item(Cmd::GoHere), item(Cmd::MakeTest), item(Cmd::Copy)]
    }

    /// What the chosen step changed.
    fn changed(&self) -> Element<Cmd> {
        let mut column: Vec<Element<Cmd>> = Vec::new();
        for fact in &self.seen.facts {
            let name = text(fact.name.clone()).single_line().into_element();
            let says = text(fact.says.clone()).muted().into_element();
            column.push(
                arrange(
                    Arrangement::Row,
                    [name.width(Length::Fixed(222.0)), says.width(Length::Fill)],
                )
                .spacing(Space::Related),
            );
        }
        if column.is_empty() {
            column.push(text(message("choose-step")).caption().into_element());
        }
        let column = arrange(Arrangement::Col, column).spacing(Space::Tight).width(Length::Fill);
        scroll(column)
            .into_element()
            .accessible_name(message("changed"))
            .width(Length::Fill)
            .height(Length::Share(2))
    }

    /// The line of time, over it the step it stands at and what can be done
    /// there, and under it what the bars mean.
    fn foot(&self, line: &TimeLine) -> Element<Cmd> {
        let stands = match &line.at {
            Some(at) => vec![
                text(message("step").arg("step", at.step).arg("steps", line.steps))
                    .style(TextStyle::body().weight(Weight::Semibold))
                    .single_line()
                    .into_element(),
                text(
                    message("step-of")
                        .arg("time", at.time.clone())
                        .arg("command", at.command.clone()),
                )
                .single_line()
                .muted()
                .into_element(),
            ],
            None => vec![text(message("no-steps")).into_element()],
        };
        let controls = [
            button(Cmd::Back).icon_only().into_element(),
            button(Cmd::Forward).icon_only().into_element(),
        ]
        .into_iter()
        .chain(stands)
        .chain([
            spacer(),
            button(Cmd::MakeTest).into_element(),
            button(Cmd::Save).into_element(),
            button(Cmd::Now).into_element(),
        ]);
        let kind = |whose, name: &str| {
            let square = canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
                painter.fill(&Rect::new(Point::default(), cx.size()), cx.color(color(whose)));
            });
            let square = square.into_element().width(Length::Fixed(8.0)).height(Length::Fixed(8.0));
            arrange(Arrangement::Row, [square, text(message(name)).caption().into_element()])
                .spacing(Space::Tight)
                .align(Align::Center)
        };
        let private = if line.full { "recorded-full" } else { "recorded-private" };
        let legend = [
            kind(Whose::Person, "legend-person"),
            kind(Whose::Outside, "legend-outside"),
            kind(Whose::App, "legend-app"),
            spacer(),
            text(message(private)).caption().into_element(),
        ];
        let row = |of: Vec<Element<Cmd>>| {
            arrange(Arrangement::Row, of).spacing(Space::Related).align(Align::Center)
        };
        arrange(
            Arrangement::Col,
            [row(controls.collect()), self.time_line(line), row(legend.into())],
        )
        .spacing(Space::Related)
    }

    fn time_line(&self, line: &TimeLine) -> Element<Cmd> {
        let steps = line.steps;
        let at = line.at.as_ref().map_or(steps, |at| at.step);
        let (drawn, pointed) = (Rc::clone(&self.line_drawn), Rc::clone(&self.line_drawn));
        let bars = line.clone();
        let mut node =
            CanvasNode::new(Rect::new(Point::default(), Size::new(1e6, LINE)), Role::Slider)
                .name(message("time-line"))
                .value(at as f64, 1.0..=steps.max(1) as f64);
        if let Some(at) = &line.at {
            node = node.value_text(says(at, steps));
        }
        canvas(move |painter, cx| draw(painter, cx, &bars, &drawn))
            .on_pointer(move |event| {
                let held =
                    event.phase() == PointerPhase::Move && event.buttons().iter().next().is_some();
                (event.phase() == PointerPhase::Down || held)
                    .then(|| Cmd::Go(pointed.get().step(event.position().x, steps)))
            })
            .on_key(move |key| {
                let held = key.modifiers();
                let of_shortcut = held.control || held.alt || held.logo || held.shift;
                if key.phase() == KeyPhase::Up || of_shortcut {
                    return None;
                }
                let to = match key.key() {
                    Pressed::Named(Named::Left | Named::Down) => at.saturating_sub(1),
                    Pressed::Named(Named::Right | Named::Up) => at + 1,
                    Pressed::Named(Named::PageDown) => at.saturating_sub(PAGE),
                    Pressed::Named(Named::PageUp) => at + PAGE,
                    Pressed::Named(Named::Home) => 1,
                    Pressed::Named(Named::End) => steps,
                    _ => return None,
                };
                Some(Cmd::Go(to.clamp(1, steps.max(1))))
            })
            .accessible([node])
            .redraw_when(line)
            .into_element()
            .width(Length::Fill)
            .height(Length::Fixed(LINE))
    }

    /// The mark at the end of the tabs that says whether the app is recorded.
    pub(super) fn recording(&self) -> Element<Cmd> {
        let name = if self.seen.recording { "recording" } else { "not-recording" };
        let words = text(message(name)).muted().into_element();
        let dot = self.seen.recording.then(|| {
            let round = canvas(|painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
                let middle = Point::new(cx.size().width / 2.0, cx.size().height / 2.0);
                painter.fill(&Circle::new(middle, middle.x), cx.color(Token::Text));
            });
            round.into_element().width(Length::Fixed(6.0)).height(Length::Fixed(6.0))
        });
        arrange(Arrangement::Row, dot.into_iter().chain([words]).collect::<Vec<_>>())
            .spacing(Space::Tight)
            .align(Align::Center)
            .padding(Space::Related)
    }

    /// Why `command` cannot run now.
    pub(super) fn why_not(&self, command: &Cmd) -> Option<Text> {
        let at = self.at();
        let steps = self.seen.line.as_ref().map_or(0, |line| line.steps);
        let shown = self.seen.line.as_ref().is_some_and(|line| line.shown);
        match command {
            Cmd::Clear if self.seen.rows.is_empty() => Some(message("no-commands")),
            Cmd::Go(_) | Cmd::GoHere | Cmd::Back | Cmd::Forward if !self.seen.beside.go => {
                Some(message("cannot-go"))
            }
            Cmd::Go(step) if !(1..=steps).contains(step) => Some(message("no-such-step")),
            Cmd::GoHere if self.chosen_step().is_none() => Some(message("no-such-step")),
            Cmd::Back if at.is_none_or(|at| at <= 1) => Some(message("no-such-step")),
            Cmd::Forward if at.is_none_or(|at| at >= steps) => Some(message("no-such-step")),
            Cmd::Now if !shown => Some(message("is-now")),
            Cmd::MakeTest | Cmd::Save if steps == 0 => Some(message("no-steps")),
            _ => None,
        }
    }

    /// The step the line of time stands at.
    fn at(&self) -> Option<usize> {
        Some(self.seen.line.as_ref()?.at.as_ref()?.step)
    }

    /// The step of the chosen row.
    fn chosen_step(&self) -> Option<usize> {
        self.selection.only().copied().and_then(step_of)
    }

    /// The host sent what it saw after `before`: the row the second window
    /// shows is the chosen one, until that window is closed.
    pub(super) fn follow(&mut self, before: &Seen, cx: &mut Cx<Inspector>) {
        let shown = |seen: &Seen| {
            let line = seen.line.as_ref().filter(|line| line.shown)?;
            Some(line.at.as_ref()?.step)
        };
        let (was, is) = (shown(before), shown(&self.seen));
        match is.map(steps::key_of) {
            _ if was == is => {}
            Some(key) => {
                self.selection = Selection::default();
                self.selection.select(key);
                cx.reveal(TABLE, key);
            }
            None if self.chosen_step() == was => self.selection = Selection::default(),
            None => {}
        }
    }

    /// Runs a command of this panel's. Returns what it asks of the host.
    pub(super) fn of_time(&mut self, command: Cmd, cx: &mut Cx<Inspector>) -> Option<Ask> {
        let at = self.at();
        match command {
            Cmd::Go(step) => Some(Ask::Go(Some(step))),
            Cmd::Back => Some(Ask::Go(Some(at?.saturating_sub(1).max(1)))),
            Cmd::Forward => Some(Ask::Go(Some(at? + 1))),
            Cmd::GoHere => Some(Ask::Go(Some(self.chosen_step()?))),
            Cmd::Now => {
                self.selection = Selection::default();
                Some(Ask::Go(None))
            }
            Cmd::MakeTest if self.seen.beside.make_tests => {
                cx.show_note(message("test-asked"));
                Some(Ask::MakeTest(at?))
            }
            Cmd::MakeTest => {
                let step = at?;
                let name = format!("step-{step}.jsonl");
                let request = FileRequest::save(name).title(message("test-title"));
                // The line may stand elsewhere by the time it is answered.
                cx.save_file(request, move |file| Cmd::TestSaved(step, file));
                None
            }
            Cmd::TestSaved(step, file) => {
                let file = file?;
                cx.copy(ClipboardData::text(test_of(step, &file.name())));
                cx.show_note(message("test-copied"));
                Some(Ask::Save(file, Some(step)))
            }
            Cmd::Save => {
                cx.save_file(FileRequest::save("recording.jsonl"), Cmd::Saved);
                None
            }
            Cmd::Saved(file) => Some(Ask::Save(file?, None)),
            Cmd::Copy => {
                let chosen = *self.selection.only()?;
                let row = self.seen.rows.iter().find(|row| row.key == chosen)?;
                cx.copy(ClipboardData::text(row.code.clone()));
                None
            }
            _ => None,
        }
    }
}

/// The code of a test that plays the recording in `file`, which ends after
/// the step `step`, for the developer to say at its end what is to be.
fn test_of(step: usize, file: &str) -> String {
    let file = format!("tests/recordings/{file}");
    format!(
        "#[test]
fn after_step_{step}() {{
    let recording = Recording::read({file:?}).unwrap();
    // The function that makes the app.
    let mut app = TestApp::new(app());
    let played = app.replay(&recording);
    assert!(played.is_whole(), \"{{played}}\");
    // What does the window show now?
    app.expect(Role::Label, \"\");
}}
"
    )
}

fn draw(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, line: &TimeLine, drawn: &Cell<Drawn>) {
    let size = cx.size();
    let now = Drawn { width: size.width, right_to_left: cx.right_to_left() };
    drawn.set(now);
    let whole = Rect::new(Point::default(), size);
    cx.field(painter, LookState::default(), whole);
    // Where the bars are closer than can be told apart, the tallest of
    // those that share a place shows.
    let room = (size.width / APART).max(1.0) as usize;
    let share = line.bars.len().div_ceil(room).max(1);
    let places = line.bars.len().div_ceil(share);
    let apart = size.width / places.max(1) as f64;
    // The field's own line is under them.
    let foot = size.height - 1.0;
    let half = (apart * 0.6).clamp(1.0, WIDEST) / 2.0;
    for (nth, bars) in line.bars.chunks(share).enumerate() {
        let Some(bar) = bars.iter().max_by(|a, b| a.height.total_cmp(&b.height)) else { continue };
        let middle = now.place(nth + 1, places);
        let top = size.height - f64::from(bar.height) * (size.height - 4.0);
        let (from, to) = (Point::new(middle - half, top), Point::new(middle + half, foot));
        painter.fill(&Rect::from_points(from, to), cx.color(color(bar.whose)));
    }
    if let Some(at) = &line.at {
        let middle = now.place(at.step, line.steps);
        let cursor = Rect::new(Point::new(middle - 1.0, 0.0), Size::new(2.0, size.height));
        painter.fill(&cursor, cx.color(Token::Text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_s_place_on_the_line_is_the_step_there() {
        for right_to_left in [false, true] {
            let drawn = Drawn { width: 840.0, right_to_left };
            for step in 1..=230 {
                assert_eq!(drawn.step(drawn.place(step, 230), 230), step);
            }
            let ends = [drawn.step(-20.0, 230), drawn.step(9_000.0, 230)];
            assert_eq!(ends, if right_to_left { [230, 1] } else { [1, 230] });
        }
        // Before it is drawn, and of an app that ran nothing.
        assert_eq!(Drawn::default().step(3.0, 0), 1);
    }

    #[test]
    fn the_test_it_writes_is_rust_that_ends_with_what_is_to_be_filled_in() {
        let code = test_of(118, "step-118.jsonl");
        assert!(code.starts_with("#[test]\nfn after_step_118() {\n"), "{code}");
        assert!(code.contains("Recording::read(\"tests/recordings/step-118.jsonl\")"), "{code}");
        assert!(code.ends_with("app.expect(Role::Label, \"\");\n}\n"), "{code}");
        let quoted = test_of(118, "a \"b\".jsonl");
        assert!(quoted.contains(r#"read("tests/recordings/a \"b\".jsonl")"#), "{quoted}");
    }
}
