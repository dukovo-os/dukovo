// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command bar with its menus, the menus of the lanes, and the status
//! line.

use dukui::layout::Edge;
use dukui::menu::{ContextMenu, Menu, check_item, item, radio_items_of, separator, submenu};
use dukui::prelude::*;
use dukui::{Choices, Weight};
use trace_model::Trace;
use trace_model::lanes::Filter;
use window_parts::ground::ground;

use super::command::TraceCommand;
use super::viewing::{Group, View, ViewingCommand};
use super::{Shows, Width, Window};
use dkv::trace::Lost;

/// How wide the search is.
const SEARCH: f64 = 220.0;
/// The room between it and the side of the window.
const AFTER: f64 = 7.0;

impl Window {
    pub(super) fn bar(&self, width: Width) -> Element<TraceCommand> {
        let only_late = self.shows().is_some_and(|shows| shows.look.filter().late);
        let bar = command_bar![
            submenu(t!("bar-file"), |_: &Window| Self::file_menu()),
            submenu(t!("bar-lanes"), Self::lanes_menu),
            separator(),
            check_item(only_late, TraceCommand::OnlyLate),
        ];
        if width == Width::Narrow {
            let search = self.search().width(Length::Fill).padding(Space::Related);
            return col![bar, ground(Token::Pane, Some(Edge::Bottom), search)].spacing(0.0);
        }
        let search = self.search().width(Length::Fixed(SEARCH));
        let search = row![search, spacer().width(Length::Fixed(AFTER))].spacing(0.0);
        bar.into_element().overlay(search, Anchor::End)
    }

    fn search(&self) -> Element<TraceCommand> {
        let search = self.shows().map_or("", |shows| shows.look.filter().search.as_str());
        search_field(search, TraceCommand::SetSearch).placeholder(t!("trace-find")).into_element()
    }

    fn file_menu() -> Menu<TraceCommand> {
        menu![
            t!("bar-file"),
            item(TraceCommand::Open),
            item(TraceCommand::Save),
            item(TraceCommand::Export),
            item(TraceCommand::Again),
            separator(),
            item(Standard::Close),
        ]
    }

    fn lanes_menu(&self) -> Menu<TraceCommand> {
        use TraceCommand as Does;
        let viewing = self.viewing.get();
        let is_shown =
            |group| self.trace().and_then(|trace| viewing.shows(trace, group)).unwrap_or_default();
        let views = [View::Flame, View::Table].map(|view| (view, view.label()));
        menu![
            t!("bar-lanes"),
            check_item(is_shown(Group::Commands), Does::ShowCommands),
            check_item(is_shown(Group::Frames), Does::ShowFrames),
            check_item(is_shown(Group::Threads), Does::ShowThreads),
            check_item(is_shown(Group::Calls), Does::ShowCalls),
            separator(),
            radio_items_of(viewing.view, views, ViewingCommand::View),
            item(Does::ShowAll),
        ]
    }

    /// The menu of a thing that was done.
    pub(super) fn call_menu() -> ContextMenu<TraceCommand> {
        context_menu![
            item(TraceCommand::ShowLine),
            item(TraceCommand::CopyIt),
            separator(),
            item(TraceCommand::OnlyLikeThis),
            item(TraceCommand::LeaveOutLikeThis),
            separator(),
            item(TraceCommand::CloseIn),
        ]
    }

    /// The menu of the lanes: that of what is picked in the lane the
    /// keyboard is in, or of the lane itself.
    pub(super) fn lane_menu(&self) -> ContextMenu<TraceCommand> {
        if self.shows().is_some_and(|shows| shows.look.at().is_some()) {
            return Self::call_menu();
        }
        context_menu![
            item(TraceCommand::HideLane),
            item(TraceCommand::LaneUp),
            item(TraceCommand::LaneDown),
            separator(),
            item(TraceCommand::LanesAsBuilt),
        ]
    }

    /// How much was traced, and what is missing.
    pub(super) fn status(shows: &Shows, width: Width) -> Element<TraceCommand> {
        let trace = shows.look.trace();
        let frames =
            t!("status-frames", count = trace.frames.len(), late = shows.look.late().len());
        // An app without a window has none.
        let has_frames = !trace.frames.is_empty();
        let is_part = shows.look.filter() != &Filter::default();
        let bold = TextStyle::body().weight(Weight::Bold);
        let quiet = |words: Text| text(words).caption().single_line();
        let is_wide = width == Width::Wide;
        status_bar![
            has_frames.then(|| text(frames).style(bold).single_line()),
            calls(trace),
            slower(trace).filter(|_| width != Width::Narrow).map(quiet),
            is_part.then(|| quiet(t!("status-only"))),
            spacer(),
            is_wide.then(|| quiet(t!("status-hint"))),
        ]
    }
}

/// How many calls there are, and how much was lost.
fn calls(trace: &Trace) -> Element<TraceCommand> {
    let count = trace.calls_made();
    let (calls, marks) = (trace.lost(Lost::Calls), trace.lost(Lost::Marks));
    let words = match (calls, marks) {
        (0, 0) => t!("status-calls", count = count),
        (0, lost) => t!("status-marks-lost", lost = lost),
        (lost, _) => t!("status-calls-lost", count = count, lost = lost),
    };
    let sign = (calls > 0 || marks > 0).then(|| dukui::icon::decorative("dialog-warning"));
    row![sign, text(words).caption().single_line()].spacing(Space::Tight).align(Align::Center)
}

/// How much slower the app ran, if that is known.
fn slower(trace: &Trace) -> Option<Text> {
    let percent = trace.ended.as_ref()?.slower_by()?;
    Some(t!("status-slower", percent = percent))
}
