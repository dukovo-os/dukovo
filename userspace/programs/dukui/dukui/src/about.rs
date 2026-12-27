// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The About window, which the standard `About` command opens in every app
//! that does not handle it itself (section 9.6 of the design, ADR 1091):
//! what the bundle's manifest says of the app, and its Licenses page,
//! which lists what the app was built from with each component's license.
//!
//! Nothing in the app describes the window. The build writes the licenses
//! into the bundle and fails on one it cannot find ([`licenses`]), so the
//! notices a license requires are always there to read. An app outside a
//! bundle is part of the system, and shows the system's.
//!
//! The page is read on a pool thread when the person opens it.

use std::path::{Path, PathBuf};

use manifest::bundle::Manifest;

use crate::command::{Attributes, Commands, SetsValue};
use crate::element::{Element, IntoElement};
use crate::file::FileRef;
use crate::image::{ImageSource, decorative};
use crate::layout::{Align, Arrangement, Length, Space, arrange};
use crate::window::{Window, WindowKind};
use crate::{
    Component, Cx, Edit, Page, Text, TextDocument, button, list, pages, text, text_editor,
};

mod licenses;
#[cfg(test)]
mod tests;

pub(crate) use licenses::Licenses;
use licenses::Part;

/// The window's size, and the icon's, in logical pixels.
const SIZE: (f64, f64) = (440.0, 440.0);
const ICON: f64 = 96.0;

/// The pages, by number: the app's own, the list of its components, and
/// from [`FIRST_PART`] on each component's.
const APP: u32 = 0;
const LICENSES: u32 = 1;
const FIRST_PART: u32 = 2;

/// What the window says of the app.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    /// Its name, in the person's language where the app has one.
    name: Text,
    icon: Option<PathBuf>,
    /// The lines under its name, in order.
    lines: Vec<Text>,
    licenses: Licenses,
}

impl Facts {
    /// Those of the app named `name` in the bundle in `folder`, whose
    /// manifest is `manifest`.
    pub(crate) fn of_bundle(name: Option<Text>, folder: &Path, manifest: &Manifest) -> Facts {
        let line = |name: &str, says: &str| message(name).arg("says", says);
        let mut lines = vec![
            line("version", &manifest.version.0),
            Text::data(&manifest.summary.0),
            line("publisher", &manifest.publisher.name.0),
            line("license", &manifest.license.0),
        ];
        lines.extend(manifest.homepage.as_ref().map(|url| line("website", &url.0)));
        lines.extend(manifest.support.as_ref().map(|support| line("support", &support.0)));
        Facts {
            name: name.unwrap_or_else(|| Text::data(&manifest.name.0)),
            icon: manifest.icon.as_ref().map(|icon| folder.join(&icon.0)),
            lines,
            licenses: Licenses::of_bundle(folder),
        }
    }

    /// Those of the app named `name` that is part of the system.
    pub(crate) fn of_system(name: Text) -> Facts {
        let lines = vec![message("system")];
        Facts { name, icon: None, lines, licenses: Licenses::of_system() }
    }
}

/// What the window's controls and tasks send.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    /// Shows the page the path ends in.
    GoTo(Vec<u32>),
    /// The components were read, or could not be, and why.
    Listed(Result<Vec<Part>, String>),
    /// The texts of the component of that page were read.
    Read(u32, String),
    /// The cursor moved in a text, which nothing changes.
    Edited(Edit),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::GoTo(_) => "dukui-about.go-to",
            Cmd::Listed(_) => "dukui-about.listed",
            Cmd::Read(..) => "dukui-about.read",
            Cmd::Edited(_) => "dukui-about.edited",
        }
    }

    // Internal, so that no palette, menu or client offers them.
    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        matches!(self, Cmd::GoTo(_)).then(|| message("licenses"))
    }
}

impl SetsValue<Vec<u32>> for Cmd {
    fn with_value(self, value: Vec<u32>) -> Cmd {
        match self {
            Cmd::GoTo(_) => Cmd::GoTo(value),
            other => other,
        }
    }
}

impl SetsValue<Edit> for Cmd {
    fn with_value(self, value: Edit) -> Cmd {
        match self {
            Cmd::Edited(_) => Cmd::Edited(value),
            other => other,
        }
    }
}

/// The message `dukui-about-{name}`.
fn message(name: &str) -> Text {
    Text::message(format!("dukui-about-{name}"))
}

/// The window's content.
pub(crate) struct About {
    facts: Facts,
    path: Vec<u32>,
    /// What the app was built from, once it is read.
    parts: Option<Result<Vec<Part>, String>>,
    /// The number of each of `parts`.
    rows: Vec<u32>,
    /// The texts of the component the path ends in, once they are read.
    shown: Option<TextDocument>,
}

impl About {
    fn new(facts: Facts) -> About {
        About { facts, path: vec![APP], parts: None, rows: Vec::new(), shown: None }
    }

    /// The window that shows `facts`, of which an app has one.
    pub(crate) fn window(facts: Facts) -> Window<About> {
        Window::new(About::new(facts)).kind(WindowKind::Utility).size(SIZE.0, SIZE.1).unique(())
    }

    fn part(&self, page: u32) -> Option<&Part> {
        let index = page.checked_sub(FIRST_PART)? as usize;
        self.parts.as_ref()?.as_ref().ok()?.get(index)
    }

    fn page(&self, page: u32) -> Page<Cmd> {
        match page {
            APP => Page::new(self.facts.name.clone(), self.app()).header(false),
            LICENSES => Page::new(message("licenses"), self.components()),
            part => match self.part(part) {
                Some(part) => Page::new(titled(part), self.texts(part)),
                None => Page::new(message("licenses"), text(message("loading"))),
            },
        }
    }

    fn app(&self) -> Element<Cmd> {
        let icon = self.facts.icon.as_ref().map(|path| {
            let icon = ImageSource::file(&FileRef::chosen(path.clone()));
            let icon = decorative(icon).size_hint(ICON, ICON);
            icon.into_element().width(Length::Fixed(ICON)).height(Length::Fixed(ICON))
        });
        let mut shown: Vec<Element<Cmd>> = icon.into_iter().collect();
        shown.push(text(self.facts.name.clone()).heading().into_element());
        shown.extend(self.facts.lines.iter().map(|line| text(line.clone()).into_element()));
        shown.push(button(Cmd::GoTo(vec![APP, LICENSES])).into_element());
        arrange(Arrangement::Col, shown)
            .spacing(Space::Related)
            .align(Align::Center)
            .padding(Space::Section)
            .width(Length::Fill)
    }

    fn components(&self) -> Element<Cmd> {
        let none = match &self.parts {
            None => message("loading"),
            Some(Ok(_)) => message("none"),
            Some(Err(reason)) => message("unread").arg("reason", reason.as_str()),
        };
        list(About::rows, |about: &About, row: &u32| about.row(*row))
            .row_name(|about: &About, row| about.part(*row).map_or_else(|| message("none"), titled))
            .on_activate(|row| Cmd::GoTo(vec![APP, LICENSES, row]))
            .empty(text(none))
            .into_element()
            .id("components")
            .accessible_name(message("components"))
            .width(Length::Fill)
            .height(Length::Fill)
    }

    fn rows(&self) -> &[u32] {
        &self.rows
    }

    fn row(&self, row: u32) -> Element<Cmd> {
        let part = self.part(row);
        let license = part.map_or("", |part| part.license.as_str());
        let words = vec![
            text(part.map_or_else(|| message("none"), titled)).into_element(),
            text(Text::data(license)).caption().into_element(),
        ];
        arrange(Arrangement::Col, words).spacing(Space::Tight).padding(Space::Related)
    }

    fn texts(&self, part: &Part) -> Element<Cmd> {
        let texts = match &self.shown {
            None => text(message("loading")).into_element(),
            Some(texts) if texts.is_empty() => text(message("no-text")).into_element(),
            Some(texts) => text_editor(texts, Cmd::Edited)
                .read_only(true)
                .accessible_name(titled(part))
                .into_element()
                .width(Length::Fill)
                .height(Length::Fill),
        };
        let license = message("license").arg("says", part.license.as_str());
        arrange(Arrangement::Col, vec![text(license).into_element(), texts])
            .spacing(Space::Related)
            .padding(Space::Margin)
            .width(Length::Fill)
            .height(Length::Fill)
    }
}

/// The name and version of `part`.
fn titled(part: &Part) -> Text {
    match &part.version {
        Some(version) => Text::data(&format!("{} {version}", part.name)),
        None => Text::data(&part.name),
    }
}

impl Component for About {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        pages(&self.path, Cmd::GoTo, |about: &About, page: &u32| about.page(*page))
            .into_element()
            .width(Length::Fill)
            .height(Length::Fill)
            .window_title(message("title").arg("name", self.facts.name.clone()))
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<About>) {
        match command {
            Cmd::GoTo(path) => {
                self.path = path;
                self.shown = None;
                let licenses = self.facts.licenses.clone();
                match self.path.last() {
                    Some(&LICENSES) if self.parts.is_none() => {
                        cx.spawn_blocking(
                            move || licenses.read().map_err(|error| error.to_string()),
                            Cmd::Listed,
                        );
                    }
                    Some(&page) if page >= FIRST_PART => {
                        let Some(part) = self.part(page).cloned() else { return };
                        cx.spawn_blocking(
                            move || licenses.text_of(&part),
                            move |texts: String| Cmd::Read(page, texts),
                        )
                        .replacing("texts");
                    }
                    _ => {}
                }
            }
            Cmd::Listed(parts) => {
                let count = parts.as_ref().map_or(0, Vec::len);
                self.rows = (FIRST_PART..).take(count).collect();
                self.parts = Some(parts);
            }
            Cmd::Read(page, texts) if self.path.last() == Some(&page) => {
                self.shown = Some(TextDocument::from(texts));
            }
            Cmd::Read(..) | Cmd::Edited(_) => {}
        }
    }
}
