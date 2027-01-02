// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the lines of the menus, the buttons and the keys do, each kind of
//! thing in a file of its own.

mod drives;
mod earlier;
mod files;
mod go;
mod lists;
mod open;
mod photos;
mod places;
mod sidebar;
mod tabs;
mod view;
mod work;

use dukui::Cx;
use file_kit::menus::Does;
use file_work::apps::With;
use file_work::plan::Act;

pub use drives::TrashOn;
pub use go::FieldId;

use crate::commands::About;
use crate::every_key::EveryKey;
use crate::history::Along;
use crate::searching::SearchField;
use crate::window::Atlas;

/// Atlas's page of the settings.
const SETTINGS_PAGE: &str = "atlas";
/// The page of the manual with everything Atlas does.
const MANUAL: &str = "atlas(1)";

impl Atlas {
    /// Does `does`, about `about`.
    pub(crate) fn act(&mut self, does: Does, about: &About, cx: &mut Cx<Atlas>) {
        match about {
            About::Lately(key) => return self.act_lately(&does, key, cx),
            About::These(chosen) => {
                if self.take_up(chosen, cx) {
                    self.act(does, &About::Chosen, cx);
                }
                return;
            }
            About::Folder(list) => {
                if let Some(place) = self.turn_to_list(*list, cx) {
                    self.act(does, &About::Place(place), cx);
                }
                return;
            }
            _ => {}
        }
        match does {
            Does::NewWindow => self.new_window(cx),
            Does::NewTab => self.new_tab(cx),
            Does::CloseTab => self.close_tab(self.tab_of(about), cx),
            Does::CloseOthers => self.close_others(self.tab_of(about), cx),
            Does::Reopen => self.reopen(cx),
            Does::NextTab => self.turn_tabs(1, cx),
            Does::TabBefore => self.turn_tabs(-1, cx),
            Does::PinTab => self.pin(self.tab_of(about)),
            Does::DuplicateTab => self.duplicate_tab(self.tab_of(about), cx),
            Does::TabLeft => self.shift_tab(self.tab_of(about), -1),
            Does::TabRight => self.shift_tab(self.tab_of(about), 1),
            Does::TabToWindow => self.tab_to_window(self.tab_of(about), cx),
            Does::TabBeside => self.tab_beside(self.tab_of(about), cx),
            Does::SidesToTabs => self.sides_to_tabs(cx),
            Does::TwoSides => self.two_sides(cx),
            Does::OtherSide => self.other_side(cx),

            Does::Back => self.walk(Along::Back, cx),
            Does::Forward => self.walk(Along::Forward, cx),
            Does::Up => self.up(cx),
            Does::Home => self.home(cx),
            Does::Go(path) => self.go_to(path, cx),
            Does::EditPath => self.edit_path(about, cx),
            Does::Search => cx.focus(SearchField),
            Does::ReadAgain => self.read_again(cx),

            Does::Open => self.open(about, cx),
            Does::OpenInTab => self.open_in_tabs(about, cx),
            Does::OpenInWindow => self.open_in_windows(about, cx),
            Does::OpenBeside => self.open_beside(about, cx),
            Does::OpenItsFolder => self.open_its_folder(cx),
            Does::OpenInTerminal => self.open_in_terminal(about, cx),
            Does::Run => self.look_at_chosen(cx),
            Does::OpenWith(app) => {
                self.hand_over(self.chosen_paths(), Some(With::of(&app)), cx);
            }
            Does::OpenWithOther => self.ask_for_app(cx),
            Does::Install => self.look_at_chosen(cx),
            Does::ExtractHere => self.unpack(&self.chosen_paths(), None, cx),
            Does::ExtractTo => Atlas::ask_where_to_unpack(self.chosen_paths(), cx),
            Does::Compress => self.compress(cx),
            does @ (Does::Share | Does::ShareWithPeople | Does::ShareOnNetwork) => {
                self.share(&does, cx);
            }
            Does::Preview => self.preview(cx),
            Does::Wallpaper => self.set_wallpaper(cx),
            Does::LookInside => self.look_inside(cx),
            Does::Uninstall => self.uninstall(cx),
            Does::ShowTarget => self.show_target(cx),
            Does::PointElsewhere => self.ask_where_link_leads(&self.held(), cx),

            Does::Cut => self.copy(true, cx),
            Does::Copy => self.copy(false, cx),
            Does::Paste => self.paste(false, cx),
            Does::PasteLink => self.paste(true, cx),
            Does::PasteInto => self.paste_into_chosen(cx),
            Does::CopyPath => self.copy_path(about, cx),
            Does::CopyInto(folder) => self.send_to(&Act::Copy, &self.held(), &folder, cx),
            Does::MoveInto(folder) => self.send_to(&Act::Move, &self.held(), &folder, cx),
            Does::CopyTo => self.ask_where(Act::Copy, cx),
            Does::MoveTo => self.ask_where(Act::Move, cx),
            Does::PutBackTo => self.ask_where(Act::PutBack, cx),
            Does::CopyBeside => self.send_beside(&Act::Copy, cx),
            Does::MoveBeside => self.send_beside(&Act::Move, cx),
            Does::Duplicate => self.duplicate(cx),
            Does::MakeLink => self.make_links(cx),
            Does::PutOnDesktop => self.put_on_desktop(cx),
            Does::NewFolder => self.new_folder(cx),
            Does::NewFolderWithThese => self.new_folder_with_these(cx),
            Does::NewFrom(template) => self.new_from(&template, cx),
            Does::UseAsTemplate => self.use_as_template(cx),
            Does::OpenTemplates => self.open_templates(cx),
            Does::Rename => self.rename(cx),
            Does::Trash => self.trash(cx),
            Does::DeleteForGood => self.ask_to_delete(cx),
            Does::PutBack => self.put_back(cx),
            Does::EmptyTrash => self.ask_to_empty(cx),
            Does::TakeOffList => self.forget(self.chosen_paths(), cx),
            // None that is named is all of them.
            Does::ClearList => self.forget(Vec::new(), cx),
            Does::Undo => self.undo(cx),
            Does::Redo => self.redo(cx),
            Does::DropCopy | Does::DropMove | Does::DropLink | Does::NeverMind => {
                let paste = self.asking.take().and_then(|asking| asking.chosen(&does));
                if let Some(paste) = paste {
                    self.bring(&paste, cx);
                }
            }

            Does::SelectAll => self.select_all(cx),
            Does::SelectOthers => self.select_others(),
            Does::SelectKind => self.select_kind(),
            Does::SelectByName => self.ask_for_name(cx),

            Does::Look(look) => self.look_as(look, cx),
            Does::Sort(column) => self.sort_by(column, cx),
            Does::Down(down) => self.sort_down(down, cx),
            Does::Group(groups) => self.group_by(groups, cx),
            Does::Larger => self.zoom(1, cx),
            Does::Smaller => self.zoom(-1, cx),
            Does::UsualSize => self.usual_size(cx),
            Does::ShowHidden => self.toggle_hidden(cx),
            Does::ViewForAll => self.view_for_all(cx),
            Does::Sidebar => self.toggle_sidebar(cx),
            Does::Details => self.toggle_details(cx),
            Does::PreviewPane => self.toggle_preview(cx),
            Does::RecentRow => self.toggle_recent_row(cx),
            Does::FullScreen => self.full_screen = !self.full_screen,
            Does::ShowMenu => cx.show_menu(self.used().list()),
            // The table has a menu of its own for its header, with these.
            Does::ShowColumn(_) | Does::FitColumn | Does::FitColumns | Does::ColumnsBack => {}

            Does::AddFavorite => self.add_favorites(about, cx),
            Does::RemoveFavorite => self.remove_favorites(about, cx),
            Does::RenameHere => match self.place_of(about) {
                Some(path) => self.ask_place_name(path, cx),
                None => self.rename_favorite(about, cx),
            },
            Does::HideFromSidebar => self.hide_from_sidebar(about, cx),
            Does::Eject => self.eject(about, cx),
            Does::Unlock => self.unlock(about, cx),
            Does::RenameDrive => self.rename_drive(about, cx),
            Does::WhatUsesSpace => self.what_uses_space(about, cx),
            Does::BringIn => self.photos_of_phone(about, cx),
            Does::Disconnect => match self.place_of(about) {
                Some(path) => self.leave_place(path, cx),
                None => self.disconnect(about, cx),
            },
            Does::Connect => self.connect(),
            Does::KeepPlace => self.keep_place(about, cx),
            Does::Forget => self.forget_place(about, cx),
            Does::CopyAddress => self.copy_address(about, cx),
            Does::LargestFiles => self.largest_files(cx),

            Does::EarlierVersions => self.earlier_versions(about, cx),
            Does::Properties => self.properties(about, cx),
            Does::FolderProperties => self.folder_properties(cx),
            Does::EditMenu | Does::Settings => cx.open_settings(SETTINGS_PAGE),
            Does::ShowWork => self.show_work(cx),
            Does::EveryKey => {
                cx.open_window(EveryKey::window());
            }
            Does::FindCommand => cx.show_palette(),
            Does::Handbook => cx.open_manual(MANUAL),
        }
    }
}
