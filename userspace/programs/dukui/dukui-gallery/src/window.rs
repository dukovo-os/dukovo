// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The gallery's window: the sidebar of pages and the page beside it. Each
//! page is a part, so what was done on it stays while another shows.

use dukui::prelude::*;

use crate::pages::{
    bars, buttons, choices, containers, display, drawing, fields, files, lists, sliders, text,
    welcome,
};

/// The pages, in the sidebar's order.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageName {
    Welcome,
    Buttons,
    Text,
    Fields,
    Choices,
    Sliders,
    Display,
    Lists,
    Files,
    Containers,
    Bars,
    Drawing,
}

impl PageName {
    pub const ALL: [PageName; 12] = [
        PageName::Welcome,
        PageName::Buttons,
        PageName::Text,
        PageName::Fields,
        PageName::Choices,
        PageName::Sliders,
        PageName::Display,
        PageName::Lists,
        PageName::Files,
        PageName::Containers,
        PageName::Bars,
        PageName::Drawing,
    ];

    /// The name `--page` takes.
    pub fn slug(self) -> &'static str {
        match self {
            PageName::Welcome => "welcome",
            PageName::Buttons => "buttons",
            PageName::Text => "text",
            PageName::Fields => "fields",
            PageName::Choices => "choices",
            PageName::Sliders => "sliders",
            PageName::Display => "display",
            PageName::Lists => "lists",
            PageName::Files => "files",
            PageName::Containers => "containers",
            PageName::Bars => "bars",
            PageName::Drawing => "drawing",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            PageName::Welcome => "go-home",
            PageName::Buttons => "input-mouse",
            PageName::Text => "font-x-generic",
            PageName::Fields => "edit-rename",
            PageName::Choices => "dialog-question",
            PageName::Sliders => "preferences-system",
            PageName::Display => "image-x-generic",
            PageName::Lists => "view-list-details",
            PageName::Files => "folder",
            PageName::Containers => "preview-pane",
            PageName::Bars => "views",
            PageName::Drawing => "paint",
        }
    }

    pub fn named(name: &str) -> Option<PageName> {
        PageName::ALL.into_iter().find(|page| page.slug() == name)
    }

    fn title(self) -> Text {
        match self {
            PageName::Welcome => t!("page-name-welcome"),
            PageName::Buttons => t!("page-name-buttons"),
            PageName::Text => t!("page-name-text"),
            PageName::Fields => t!("page-name-fields"),
            PageName::Choices => t!("page-name-choices"),
            PageName::Sliders => t!("page-name-sliders"),
            PageName::Display => t!("page-name-display"),
            PageName::Lists => t!("page-name-lists"),
            PageName::Files => t!("page-name-files"),
            PageName::Containers => t!("page-name-containers"),
            PageName::Bars => t!("page-name-bars"),
            PageName::Drawing => t!("page-name-drawing"),
        }
    }
}

#[derive(Commands)]
pub enum GalleryCommand {
    /// Shows a page.
    #[command(view)]
    Go(PageName),
}

pub struct Gallery {
    page: PageName,
    welcome: Part<welcome::Welcome>,
    buttons: Part<buttons::Buttons>,
    text: Part<text::Text>,
    fields: Part<fields::Fields>,
    choices: Part<choices::Choices>,
    sliders: Part<sliders::Sliders>,
    display: Part<display::Display>,
    lists: Part<lists::Lists>,
    files: Part<files::Files>,
    containers: Part<containers::Containers>,
    bars: Part<bars::Bars>,
    drawing: Part<drawing::Drawing>,
}

/// The gallery, opened at `page` in a window as wide as a page beside the
/// pages' names needs with text at twice its size.
pub fn app(page: PageName) -> App {
    App::new("org.dukovo.DukuiGallery")
        .window(move || Window::new(Gallery::new(page)).size(1040.0, 680.0))
}

impl Gallery {
    pub fn new(page: PageName) -> Gallery {
        Gallery {
            page,
            welcome: Part::new(welcome::Welcome),
            buttons: Part::new(buttons::Buttons::default()),
            text: Part::new(text::Text::default()),
            fields: Part::new(fields::Fields::default()),
            choices: Part::new(choices::Choices::default()),
            sliders: Part::new(sliders::Sliders::default()),
            display: Part::new(display::Display::default()),
            lists: Part::new(lists::Lists::default()),
            files: Part::new(files::Files::default()),
            containers: Part::new(containers::Containers::default()),
            bars: Part::new(bars::Bars::default()),
            drawing: Part::new(drawing::Drawing::default()),
        }
    }

    fn shown(&self) -> Element<GalleryCommand> {
        match self.page {
            PageName::Welcome => part!(self.welcome).into(),
            PageName::Buttons => part!(self.buttons).into(),
            PageName::Text => part!(self.text).into(),
            PageName::Fields => part!(self.fields).into(),
            PageName::Choices => part!(self.choices).into(),
            PageName::Sliders => part!(self.sliders).into(),
            PageName::Display => part!(self.display).into(),
            PageName::Lists => part!(self.lists).into(),
            PageName::Files => part!(self.files).into(),
            PageName::Containers => part!(self.containers).into(),
            PageName::Bars => part!(self.bars).into(),
            PageName::Drawing => part!(self.drawing).into(),
        }
    }
}

impl Component for Gallery {
    type Command = GalleryCommand;

    fn view(&self) -> Element<GalleryCommand> {
        let item = |page: PageName| nav_item(page.icon(), page.title(), page);
        let section =
            |title: Text, pages: &[PageName]| nav_section(title, pages.iter().copied().map(item));
        let sidebar = nav_pane(
            &self.page,
            GalleryCommand::Go,
            [
                item(PageName::Welcome),
                section(t!("section-controls"), &PageName::ALL[1..6]),
                section(t!("section-content"), &PageName::ALL[6..10]),
                section(t!("section-more"), &PageName::ALL[10..]),
            ],
        );
        let body = col![text(self.page.title()).heading(), self.shown()].padding(Space::Margin);
        split![
            scroll(sidebar).width(Length::Fixed(272.0)).min_width(160.0),
            scroll(body).id(self.page.slug())
        ]
        .into()
    }

    fn run(&mut self, command: GalleryCommand, _cx: &mut Cx<Gallery>) {
        match command {
            GalleryCommand::Go(page) => self.page = page,
        }
    }
}
