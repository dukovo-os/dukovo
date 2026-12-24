// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The previews by the files they are in, those whose name holds what the
//! person looks for.

use std::collections::HashMap;

use dukui::menu::{self, ContextMenu};
use dukui::prelude::*;

use super::command::PreviewCommand;
use super::viewing::{View, ViewingCommand};
use super::{Width, Window};
use crate::session::Found;
use crate::session::screen::Starts;

/// The previews that are listed.
#[derive(Default)]
pub struct Listing {
    search: String,
    /// Their tests, by which they are known.
    rows: Keys<String>,
    /// The files, with how many of the rows are of each.
    files: Vec<(String, usize)>,
    /// Where each is among all of the app's.
    places: HashMap<String, usize>,
}

impl Listing {
    /// What the person looks for.
    pub fn search(&self) -> &str {
        &self.search
    }

    /// The tests of all previews, in the app's order.
    pub fn all(&self) -> Vec<String> {
        let mut all: Vec<_> = self.places.iter().collect();
        all.sort_unstable_by_key(|(_, place)| **place);
        all.into_iter().map(|(test, _)| test.clone()).collect()
    }

    /// Lists those of `previews` whose name holds `search`.
    pub fn look_for(&mut self, search: String, previews: &[Found]) {
        self.search = search;
        self.place(previews);
    }

    /// Lists `previews`, which are others than before.
    pub fn place(&mut self, previews: &[Found]) {
        let mut files: Vec<(String, Vec<String>)> = Vec::new();
        self.places.clear();
        for (place, Found { listed, .. }) in previews.iter().enumerate() {
            self.places.insert(listed.test.clone(), place);
            if !dukui::text::contains(&listed.name, &self.search) {
                continue;
            }
            let file = listed.file.display().to_string();
            match files.iter_mut().find(|(known, _)| *known == file) {
                Some((_, rows)) => rows.push(listed.test.clone()),
                None => files.push((file, vec![listed.test.clone()])),
            }
        }
        self.files = files.iter().map(|(file, rows)| (file.clone(), rows.len())).collect();
        self.rows = files.into_iter().flat_map(|(_, rows)| rows).collect();
    }

    /// The preview of `test` among `previews`.
    fn found<'a>(&self, test: &str, previews: &'a [Found]) -> Option<&'a Found> {
        previews.get(*self.places.get(test)?)
    }
}

impl<S: Starts + 'static> Window<S> {
    /// The pane with the list. Where there is little room it has neither a
    /// search nor the files' names.
    pub(super) fn list_pane(&self, width: Width) -> Element<PreviewCommand> {
        let is_wide = width != Width::Middle;
        let search = is_wide.then(|| {
            search_field(self.listing.search(), PreviewCommand::SetSearch)
                .placeholder(t!("preview-find"))
        });
        // There are none only once the app was asked for them.
        let count = self.session.previews().map(<[Found]>::len);
        col![
            search,
            self.list(is_wide).height(Length::Fill),
            count.map(|count| text(t!("preview-count", count = count)).caption()),
        ]
        .spacing(Space::Related)
        .padding(Space::Related)
    }

    fn list(&self, has_files: bool) -> Element<PreviewCommand> {
        let rows = list(Self::rows, |window: &Window<S>, test: &String| window.row(test))
            .row_name(|window: &Window<S>, test: &String| window.name_of(test))
            .selection(&self.chosen, PreviewCommand::Select)
            .single()
            .empty(self.no_rows());
        let element = if has_files {
            rows.sections(Self::files, |_: &Window<S>, file: &String| {
                text(Text::data(file)).caption().single_line().padding(Space::Tight)
            })
            .into_element()
        } else {
            rows.into_element()
        };
        element
            .accessible_name(t!("preview-list-name"))
            .context_menu(|_: &Self| Self::preview_menu())
            .id("previews")
    }

    fn rows(&self) -> Keys<String> {
        self.listing.rows.clone()
    }

    fn files(&self) -> &[(String, usize)] {
        &self.listing.files
    }

    /// The preview of `test`, if there is one.
    pub(super) fn found_by(&self, test: &str) -> Option<&Found> {
        self.listing.found(test, self.session.previews()?)
    }

    /// The name of the preview of `test`.
    pub(super) fn name_of(&self, test: &str) -> Text {
        self.found_by(test).map_or_else(|| Text::data(test), |found| Text::data(&found.listed.name))
    }

    fn row(&self, test: &str) -> Element<PreviewCommand> {
        let name = text(self.name_of(test)).single_line().width(Length::Fill);
        row![icon::decorative("text-x-rust"), name, self.mark_of(test)]
            .spacing(Space::Related)
            .align(Align::Center)
            .padding(Space::Tight)
    }

    /// What is to be looked at of a preview, at the end of its row.
    fn mark_of(&self, test: &str) -> Option<Element<PreviewCommand>> {
        let is_chosen = self.session.chosen().is_some_and(|found| found.listed.test == test);
        if is_chosen && self.session.is_dimmed() {
            return Some(icon("dialog-error", t!("preview-is-broken")));
        }
        let count = match self.viewing.get().view {
            View::All if is_chosen => self.to_look_at(),
            View::Differences => self.differing_of(test),
            _ => 0,
        };
        let shown = t!("preview-to-look-at", count = count);
        (count > 0).then(|| {
            row![icon("dialog-warning", shown), text(Text::data(&count.to_string()))]
                .spacing(Space::Tight)
        })
    }

    fn no_rows(&self) -> Element<PreviewCommand> {
        let words = match self.session.previews() {
            None => t!("preview-list-waits"),
            Some([]) => t!("preview-list-empty"),
            Some(_) => t!("preview-list-no-match"),
        };
        text(words).caption().into_element()
    }

    fn preview_menu() -> ContextMenu<PreviewCommand> {
        context_menu![
            menu::item(PreviewCommand::OpenInEditor),
            menu::item(PreviewCommand::CopyName),
            menu::separator(),
            menu::item(ViewingCommand::View(View::All)),
            menu::item(PreviewCommand::SavePictures),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dukui_host::report::Listed;

    use super::*;

    fn previews() -> Vec<Found> {
        let one = |file: &str, name: &str| {
            let listed = Listed {
                test: name.to_lowercase(),
                name: name.into(),
                file: PathBuf::from(file),
                line: 3,
                golden: false,
                page: false,
            };
            Found { program: PathBuf::from("/notes"), listed }
        };
        vec![
            one("src/library.rs", "Notes"),
            one("src/editor.rs", "Long titles"),
            one("src/library.rs", "No notes"),
        ]
    }

    #[test]
    fn previews_are_listed_by_the_files_they_are_in() {
        let mut listing = Listing::default();
        listing.place(&previews());
        assert_eq!(listing.files, [("src/library.rs".into(), 2), ("src/editor.rs".into(), 1)]);
        assert_eq!(listing.rows.iter().collect::<Vec<_>>(), ["notes", "no notes", "long titles"]);
        let all = previews();
        assert_eq!(listing.found("long titles", &all).unwrap().listed.name, "Long titles");
    }

    #[test]
    fn a_file_with_nothing_the_person_looks_for_is_not_listed() {
        let mut listing = Listing::default();
        listing.look_for("NOTE".into(), &previews());
        assert_eq!(listing.files, [("src/library.rs".into(), 2)]);
        listing.place(&previews()[..1]);
        assert_eq!(listing.rows.iter().collect::<Vec<_>>(), ["notes"], "what is looked for stays");
    }
}
