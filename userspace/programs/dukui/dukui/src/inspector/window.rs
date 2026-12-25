// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The inspector's window (section 24.1 of the design): a component like
//! an app's own, which shows the last [`Seen`] its host sent and asks the
//! host for the rest. It reads nothing of the app itself, so what it shows
//! is always of one moment.

mod commands;

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect};
use dukui_tokens::Token;

use super::memory::LEVELS;
use super::seen::{Ask, Asks, Chart, Key, Look, Panel, Seen, message};
use super::switches::Switch;
use crate::command::{Attributes, Commands, SetsValue};
use crate::controls::tabs_among;
use crate::controls::{form, section};
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Arrangement, Length, Space, arrange, scroll};
use crate::window::{Window, WindowKind};
use crate::{
    CommandState, Component, Cx, FileRef, Keys, Selection, SelectionChange, Text, TreeChildren,
    button, canvas, choice, icon, pane, split, tab, text, toggle, tree,
};

/// The window's size, in logical pixels.
const SIZE: (f64, f64) = (880.0, 660.0);

/// How tall the chart of the frames is.
const CHART: f64 = 120.0;

/// How deep a panel's lines are open when they first show.
const OPEN: usize = 6;

/// What the window's controls and its host send.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    /// The app is now as this shows it.
    Seen(Look),
    Show(Panel),
    Inspect(u32),
    /// A line was chosen in the panel.
    Chosen(SelectionChange<Key>),
    /// The lines that are open in the panel.
    Opened(Keys<Key>),
    /// A line was chosen in the app's window: it shows, with those around
    /// it open.
    Reveal(Key),
    Pick(bool),
    Flash(bool),
    Clear,
    Trim(u32),
    Switch(Switch, u32),
    /// Shows the app as it was after a step: this one, the one before or
    /// after the one the line of time stands at, or the chosen row's.
    Go(usize),
    Back,
    Forward,
    GoHere,
    /// Shows it so no more.
    Now,
    /// Makes a test that begins after the step the line of time stands at.
    MakeTest,
    /// The file for the recording that such a test plays.
    TestSaved(usize, Option<FileRef>),
    /// Saves the recording, into this file.
    Save,
    Saved(Option<FileRef>),
    /// Copies the chosen row's command.
    Copy,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Seen(_) => "dukui-inspector.seen",
            Cmd::Show(_) => "dukui-inspector.show",
            Cmd::Inspect(_) => "dukui-inspector.inspect",
            Cmd::Chosen(_) => "dukui-inspector.chosen",
            Cmd::Opened(_) => "dukui-inspector.opened",
            Cmd::Reveal(_) => "dukui-inspector.reveal",
            Cmd::Pick(_) => "dukui-inspector.pick",
            Cmd::Flash(_) => "dukui-inspector.flash",
            Cmd::Clear => "dukui-inspector.clear",
            Cmd::Trim(_) => "dukui-inspector.trim",
            Cmd::Switch(..) => "dukui-inspector.switch",
            Cmd::Go(_) => "dukui-inspector.go",
            Cmd::Back => "dukui-inspector.back",
            Cmd::Forward => "dukui-inspector.forward",
            Cmd::GoHere => "dukui-inspector.go-here",
            Cmd::Now => "dukui-inspector.now",
            Cmd::MakeTest => "dukui-inspector.make-test",
            Cmd::TestSaved(..) => "dukui-inspector.test-saved",
            Cmd::Save => "dukui-inspector.save",
            Cmd::Saved(_) => "dukui-inspector.saved",
            Cmd::Copy => "dukui-inspector.copy",
        }
    }

    // What only a control of the window sends is internal, so that no
    // palette or menu offers it. No client is told of the window at all.
    fn attributes(&self) -> Attributes {
        let attributes = Attributes::new();
        match self {
            Cmd::Back => attributes.icon("go-previous"),
            Cmd::Forward => attributes.icon("go-next"),
            Cmd::Clear | Cmd::GoHere | Cmd::Now | Cmd::MakeTest | Cmd::Save | Cmd::Copy => {
                attributes
            }
            _ => attributes.internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Cmd::Show(_) => message("panels"),
            Cmd::Inspect(_) => message("window"),
            Cmd::Pick(_) => message("pick"),
            Cmd::Flash(_) => message("flash"),
            Cmd::Clear => message("clear"),
            Cmd::Trim(level) => message(&format!(
                "trim-{}",
                LEVELS.get(*level as usize).map_or("", |level| level.0)
            )),
            Cmd::Switch(switch, _) => switch.label(),
            Cmd::Back => message("back"),
            Cmd::Forward => message("forward"),
            Cmd::GoHere => message("go-here"),
            Cmd::Now => message("now"),
            Cmd::MakeTest => message("make-test"),
            Cmd::Save => message("save"),
            Cmd::Copy => message("copy"),
            Cmd::Seen(_)
            | Cmd::Chosen(_)
            | Cmd::Opened(_)
            | Cmd::Reveal(_)
            | Cmd::Go(_)
            | Cmd::TestSaved(..)
            | Cmd::Saved(_) => return None,
        })
    }
}

macro_rules! sets_value {
    ($($kind:ty: $($variant:ident)|+;)*) => {$(
        impl SetsValue<$kind> for Cmd {
            fn with_value(self, value: $kind) -> Cmd {
                match self {
                    $(Cmd::$variant(_) => Cmd::$variant(value),)+
                    other => other,
                }
            }
        }
    )*};
}

sets_value! {
    Panel: Show;
    bool: Pick | Flash;
    Keys<Key>: Opened;
    SelectionChange<Key>: Chosen;
}

impl SetsValue<u32> for Cmd {
    fn with_value(self, value: u32) -> Cmd {
        match self {
            Cmd::Inspect(_) => Cmd::Inspect(value),
            Cmd::Switch(switch, _) => Cmd::Switch(switch, value),
            other => other,
        }
    }
}

/// The window's content.
pub(crate) struct Inspector {
    asks: Rc<Asks>,
    seen: Arc<Seen>,
    selection: Selection<Key>,
    open: Keys<Key>,
    /// The lines that have shown in the panel, which stay closed where the
    /// person closed them.
    met: HashSet<Key>,
    /// How wide the line of time was drawn, for the step under the pointer.
    line_drawn: Rc<Cell<commands::Drawn>>,
}

impl Inspector {
    /// The window of an app, of which it has one, that asks its host
    /// through `asks`.
    pub(crate) fn window(asks: Rc<Asks>) -> Window<Inspector> {
        let inspector = Inspector {
            asks,
            seen: Arc::default(),
            selection: Selection::default(),
            open: Keys::default(),
            met: HashSet::new(),
            line_drawn: Rc::default(),
        };
        Window::new(inspector).kind(WindowKind::Utility).size(SIZE.0, SIZE.1).unique(())
    }

    /// Opens the lines that show for the first time, down to [`OPEN`]
    /// levels, in the panels that are trees of the app's.
    fn open_new(&mut self) {
        let shallow = match self.seen.panel {
            Panel::Elements | Panel::Accessibility | Panel::State => OPEN,
            _ => 0,
        };
        let outline = &self.seen.outline;
        let mut opened: Vec<Key> = Vec::new();
        let mut level = outline.roots.clone();
        for _ in 0..shallow {
            let mut below = Vec::new();
            for key in level {
                let Some(line) = outline.line(key).filter(|line| !line.children.is_empty()) else {
                    continue;
                };
                if self.met.insert(key) {
                    opened.push(key);
                }
                below.extend(&line.children);
            }
            level = below;
        }
        if !opened.is_empty() {
            self.open = self.open.iter().copied().chain(opened).collect();
        }
    }

    fn roots(&self) -> &[Key] {
        &self.seen.outline.roots
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "`tree` calls it so")]
    fn children(&self, key: &Key) -> TreeChildren<Key> {
        match self.seen.outline.line(*key) {
            Some(line) if !line.children.is_empty() => line.children.as_slice().into(),
            _ => TreeChildren::None,
        }
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "`tree` calls it so")]
    fn row(&self, key: &Key) -> Element<Cmd> {
        let Some(line) = self.seen.outline.line(*key) else { return Element::empty() };
        let wrong = line.wrong.then(|| icon("dialog-warning", message("wrong")));
        let note = line.note.clone().map(|note| text(note).caption().single_line());
        let title = text(line.title.clone()).single_line().into_element();
        let mut row: Vec<Element<Cmd>> = wrong.into_iter().collect();
        row.push(title);
        row.extend(note.map(IntoElement::into_element));
        arrange(Arrangement::Row, row).spacing(Space::Related).align(Align::Center)
    }

    /// The controls of the panel, over its lines.
    fn controls(&self) -> Element<Cmd> {
        let mut row: Vec<Element<Cmd>> = Vec::new();
        if self.seen.windows.len() > 1 {
            let windows = &self.seen.windows;
            let count = u32::try_from(windows.len()).unwrap_or(u32::MAX);
            let title = |place: &u32| titled(windows.get(*place as usize));
            row.push(
                choice(self.seen.window, Cmd::Inspect)
                    .of(0..count)
                    .label(title)
                    .combo()
                    .into_element(),
            );
        }
        match self.seen.panel {
            Panel::Elements => row.push(toggle(self.seen.picking, Cmd::Pick).into_element()),
            Panel::Frames => row.push(toggle(self.seen.flashing, Cmd::Flash).into_element()),
            Panel::Memory => {
                let levels = 0..u32::try_from(LEVELS.len()).unwrap_or_default();
                row.extend(levels.map(|level| button(Cmd::Trim(level)).into_element()));
            }
            _ => {}
        }
        arrange(Arrangement::Row, row).spacing(Space::Related).align(Align::Center)
    }

    /// The lines of the panel, with what holds for all of them over them.
    fn lines(&self) -> Element<Cmd> {
        let panel = self.seen.panel;
        let mut column = vec![self.controls()];
        column.extend(self.seen.summary.iter().map(|line| text(line.clone()).into_element()));
        column.extend(self.seen.chart.as_ref().map(chart));
        column.push(
            tree(Inspector::roots, Inspector::children, Inspector::row)
                .selection(&self.selection, Cmd::Chosen)
                .single()
                .expanded(&self.open, Cmd::Opened)
                .row_name(|inspector: &Inspector, key| {
                    titled(inspector.seen.outline.line(*key).map(|line| &line.title))
                })
                .empty(text(message(&format!("no-{}", panel.name()))))
                .into_element()
                .key(panel)
                .accessible_name(message(panel.name()))
                .width(Length::Fill)
                .height(Length::Fill),
        );
        arrange(Arrangement::Col, column).spacing(Space::Related).padding(Space::Related)
    }

    /// What is told of the chosen line.
    fn facts(&self) -> Element<Cmd> {
        let mut column = Vec::new();
        for fact in &self.seen.facts {
            column.push(
                arrange(
                    Arrangement::Col,
                    [
                        text(fact.name.clone()).caption().into_element(),
                        text(fact.says.clone()).mono().into_element(),
                    ],
                )
                .spacing(Space::Tight),
            );
        }
        if column.is_empty() {
            column.push(text(message("no-facts")).caption().into_element());
        }
        let column = arrange(Arrangement::Col, column)
            .spacing(Space::Related)
            .padding(Space::Related)
            .width(Length::Fill);
        scroll(column).into_element().accessible_name(message("facts"))
    }

    fn switches(&self) -> Element<Cmd> {
        let row = |switch: Switch| match switch.unavailable() {
            Some(why) => arrange(
                Arrangement::Col,
                [text(switch.label()).into_element(), text(why).caption().into_element()],
            )
            .spacing(Space::Tight),
            None => {
                let options = switch.options();
                let count = u32::try_from(options.len()).unwrap_or(u32::MAX);
                choice(self.seen.switches.get(switch), move |option| Cmd::Switch(switch, option))
                    .of(0..=count)
                    .label(move |option| match option.checked_sub(1) {
                        None => message("as-system"),
                        Some(at) => titled(options.get(at as usize)),
                    })
                    .combo()
                    .into_element()
            }
        };
        let (features, settings): (Vec<Switch>, Vec<Switch>) =
            Switch::all().into_iter().partition(|switch| matches!(switch, Switch::Feature(_)));
        let shown = form([
            section(message("settings"), settings.into_iter().map(row)),
            section(message("features"), features.into_iter().map(row)),
        ]);
        let shown = shown.padding(Space::Margin).width(Length::Fill);
        scroll(shown).into_element().width(Length::Fill).height(Length::Fill)
    }
}

/// The words of a line or an option, or none where the place it is asked by
/// is no longer there.
fn titled(words: Option<&Text>) -> Text {
    words.cloned().unwrap_or_else(|| Text::verbatim(""))
}

/// The chart of the last frames: a bar for each, of its steps one on the
/// other, against the line of the time it may take.
fn chart(shown: &Chart) -> Element<Cmd> {
    const COLORS: [Token; 4] = [Token::Accent, Token::Category, Token::Warn, Token::Bad];
    let chart = shown.clone();
    let slowest = shown.frames.iter().map(|steps| steps.iter().sum::<f64>()).fold(0.0, f64::max);
    let describes = message("chart")
        .arg("count", shown.frames.len())
        .arg("slowest", super::seen::tenths(slowest))
        .arg("budget", super::seen::tenths(shown.budget));
    canvas(move |painter, cx| {
        let size = cx.size();
        // The line of the budget is halfway up, and a slower frame's bar
        // is cut at the top.
        let height = |time: f64| (time / (chart.budget * 2.0) * size.height).min(size.height);
        let wide = (size.width / chart.frames.len().max(1) as f64).min(8.0);
        for (at, steps) in chart.frames.iter().enumerate() {
            let left = at as f64 * wide;
            let mut below = 0.0;
            for (step, token) in steps.iter().zip(COLORS) {
                let above = below + step;
                let bar = Rect::from_points(
                    Point::new(left, size.height - height(above)),
                    Point::new(left + (wide - 1.0).max(1.0), size.height - height(below)),
                );
                painter.fill(&bar, cx.color(token));
                below = above;
            }
        }
        let line = size.height - height(chart.budget);
        let line = Rect::from_points(Point::new(0.0, line), Point::new(size.width, line + 1.0));
        painter.fill(&line, cx.color(Token::Text));
    })
    .describe(describes)
    .redraw_when(shown)
    .into_element()
    .width(Length::Fill)
    .height(Length::Fixed(CHART))
}

impl Component for Inspector {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let page = |panel| {
            tab(message(Panel::name(panel)), move || match panel {
                Panel::Switches => self.switches(),
                Panel::Commands => self.commands(),
                _ => split([
                    pane(self.lines()).min_width(240.0).title(message("lines")),
                    pane(self.facts()).min_width(160.0).title(message("facts")),
                ])
                .into_element()
                .padding(Space::Related)
                .width(Length::Fill)
                .height(Length::Fill),
            })
        };
        let of = self.seen.windows.get(self.seen.window as usize);
        let pages = Panel::ALL.map(page).into();
        tabs_among(&Panel::ALL, &self.seen.panel, Cmd::Show, pages, Some(self.recording()))
            .width(Length::Fill)
            .height(Length::Fill)
            .window_title(match of {
                Some(window) => message("title-of").arg("window", window.clone()),
                None => message("title"),
            })
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        self.why_not(command).map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Inspector>) {
        let ask = match command {
            Cmd::Seen(Look(seen)) => {
                if seen.panel != self.seen.panel || seen.window != self.seen.window {
                    self.selection = Selection::default();
                    self.open = Keys::default();
                    self.met.clear();
                }
                let before = std::mem::replace(&mut self.seen, seen);
                self.follow(&before, cx);
                return self.open_new();
            }
            Cmd::Opened(open) => {
                self.open = open;
                return;
            }
            Cmd::Reveal(key) => {
                let around = self.seen.outline.around(key);
                self.met.extend(&around);
                let closed = around.into_iter().filter(|line| !self.open.contains(line));
                let closed: Vec<Key> = closed.collect();
                self.open = self.open.iter().copied().chain(closed).collect();
                self.selection.select(key);
                return;
            }
            Cmd::Chosen(change) => {
                self.selection.apply(change);
                Ask::Choose(self.selection.only().copied())
            }
            Cmd::Show(panel) => Ask::Show(panel),
            Cmd::Inspect(window) => Ask::Inspect(window),
            Cmd::Pick(on) => Ask::Pick(on),
            Cmd::Flash(on) => Ask::Flash(on),
            Cmd::Clear => Ask::Clear,
            Cmd::Trim(level) => Ask::Trim(level),
            Cmd::Switch(switch, option) => Ask::Switch(switch, option),
            Cmd::Go(_)
            | Cmd::Back
            | Cmd::Forward
            | Cmd::GoHere
            | Cmd::Now
            | Cmd::MakeTest
            | Cmd::TestSaved(..)
            | Cmd::Save
            | Cmd::Saved(_)
            | Cmd::Copy => match self.of_time(command, cx) {
                Some(ask) => ask,
                None => return,
            },
        };
        self.asks.push(ask);
    }
}
