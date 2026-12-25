// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command bar: the menus, what is in the middle of the window, and
//! what is done with it the most.

use dukui::Choices;
use dukui::layout::Edge;
use dukui::menu::{Menu, check_item, item, radio_items, radio_items_of, separator, submenu};
use dukui::prelude::*;
use window_parts::ground::ground;

use super::command::PreviewCommand;
use super::viewing::{View, ViewingCommand};
use super::with::WithCommand;
use super::{PANEL, Width, Window};
use crate::session::screen::Starts;

impl<S: Starts + 'static> Window<S> {
    pub(super) fn bar(&self, width: Width) -> Element<PreviewCommand> {
        let view = self.viewing.get().view;
        let most_used = match view {
            View::Differences => PreviewCommand::TakeAll,
            _ => PreviewCommand::SavePicture,
        };
        let bar = command_bar![
            submenu(t!("bar-file"), |_: &Self| Self::file_menu()),
            submenu(t!("bar-view"), Self::view_menu),
            separator(),
            radio_items_of(view, Self::views(), ViewingCommand::View).keep_visible(),
            radio_items_of(view, self.differences_view(), ViewingCommand::View),
        ];
        // Both are in the menu "File" too.
        bar.end((width == Width::Wide).then(|| item(most_used)))
            .end((width != Width::Narrow).then(|| item(PreviewCommand::OpenInEditor)))
            .into_element()
            .id("bar")
    }

    /// What can be in the middle.
    fn views() -> [(View, Text); 3] {
        [View::One, View::All, View::Reader].map(|view| (view, view.label()))
    }

    /// And the pictures that differ, when there are some.
    fn differences_view(&self) -> Option<(View, Text)> {
        let count = self.session.golden().seen().differing.len();
        let is_offered = count > 0 || self.viewing.get().view == View::Differences;
        let label = || match count {
            0 => View::Differences.label(),
            _ => t!("bar-differences", count = count),
        };
        is_offered.then(|| (View::Differences, label()))
    }

    fn file_menu() -> Menu<PreviewCommand> {
        use PreviewCommand as Does;
        menu![
            t!("bar-file"),
            item(Does::OpenAnother),
            separator(),
            item(Does::SavePicture),
            item(Does::SaveAllPictures),
            item(Does::CopyPicture),
            separator(),
            item(Does::OpenInEditor),
            item(Does::ShowPrinted),
            separator(),
            item(Standard::Close),
        ]
    }

    fn view_menu(&self) -> Menu<PreviewCommand> {
        use PreviewCommand as Does;
        let viewing = self.viewing.get();
        menu![
            t!("bar-view"),
            radio_items(viewing.view, ViewingCommand::View),
            separator(),
            check_item(self.session.follows(), Does::Follow),
            check_item(viewing.list, ViewingCommand::List),
            check_item(viewing.panel, ViewingCommand::Panel),
            check_item(self.with.get().has_long_words(), WithCommand::LongWords),
            separator(),
            item(Does::Larger),
            item(Does::Smaller),
            item(Does::RealSize),
            separator(),
            item(WithCommand::BackToUsual),
            item(Does::StartAgain),
        ]
    }

    /// The previews to choose from and what they are shown with, where there
    /// is no room for either beside the picture.
    pub(super) fn narrow_lists(&self, has_panel: bool) -> Element<PreviewCommand> {
        let chosen = self.chosen.only().cloned();
        let previews = chosen.map(|test| {
            choice(test, PreviewCommand::Choose)
                .of(self.listing.all())
                .label(|test| self.name_of(test))
                .combo()
                .accessible_name(t!("preview-list-name"))
                .width(Length::Fill)
                .id("previews")
        });
        let panel = || {
            let pane = self.panel_pane();
            pane.width(Length::Fixed(PANEL + 24.0)).height(Length::Fixed(420.0))
        };
        let shown = super::panel::in_short(&self.with.get());
        let panel = has_panel.then(|| {
            popover_button(self.shows_panel, PreviewCommand::ShowPanel, panel)
                .content(text(shown.clone()).single_line())
                .width(Length::Fill)
                .tooltip(shown)
        });
        let lists = row![previews, panel].spacing(Space::Related).padding(Space::Related);
        ground(Token::Pane, Some(Edge::Bottom), lists.width(Length::Fill))
    }
}
