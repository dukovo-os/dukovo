// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The gallery's window: the sidebar of pages, under a field that looks for
//! what is on them, and the page beside it. Each page is a part, so what was
//! done on it stays while another shows.

use dukui::prelude::*;

use crate::code::{self, LookCommand, Looked};
use crate::pages::{
    bars, buttons, charts, choices, containers, display, drawing, fields, files, games, lists,
    merging, numbers, reading, sliders, source, text, versions, welcome, work,
};

/// The pages, in the sidebar's order.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageName {
    Welcome,
    Buttons,
    Text,
    Fields,
    Code,
    Reading,
    Choices,
    Sliders,
    Display,
    Numbers,
    Charts,
    Lists,
    Files,
    Containers,
    Bars,
    Drawing,
    Games,
    Work,
}

impl PageName {
    pub const ALL: [PageName; 18] = [
        PageName::Welcome,
        PageName::Buttons,
        PageName::Text,
        PageName::Fields,
        PageName::Code,
        PageName::Reading,
        PageName::Choices,
        PageName::Sliders,
        PageName::Display,
        PageName::Numbers,
        PageName::Charts,
        PageName::Lists,
        PageName::Files,
        PageName::Containers,
        PageName::Bars,
        PageName::Drawing,
        PageName::Games,
        PageName::Work,
    ];

    /// The name `--page` takes.
    pub fn slug(self) -> &'static str {
        match self {
            PageName::Welcome => "welcome",
            PageName::Buttons => "buttons",
            PageName::Text => "text",
            PageName::Fields => "fields",
            PageName::Code => "code",
            PageName::Reading => "reading",
            PageName::Choices => "choices",
            PageName::Sliders => "sliders",
            PageName::Display => "display",
            PageName::Numbers => "numbers",
            PageName::Charts => "charts",
            PageName::Lists => "lists",
            PageName::Files => "files",
            PageName::Containers => "containers",
            PageName::Work => "work",
            PageName::Bars => "bars",
            PageName::Drawing => "drawing",
            PageName::Games => "games",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            PageName::Welcome => "go-home",
            PageName::Buttons => "input-mouse",
            PageName::Text => "font-x-generic",
            PageName::Fields => "edit-rename",
            PageName::Code => "text-x-c++src",
            PageName::Reading => "x-office-document",
            PageName::Choices => "dialog-question",
            PageName::Sliders => "preferences-system",
            PageName::Display => "image-x-generic",
            PageName::Numbers => "office-calendar",
            PageName::Charts => "utilities-system-monitor",
            PageName::Lists => "view-list-details",
            PageName::Files => "folder",
            PageName::Containers => "preview-pane",
            PageName::Work => "office-calendar",
            PageName::Bars => "views",
            PageName::Drawing => "paint",
            PageName::Games => "input-gaming",
        }
    }

    /// The groups of the sidebar, each with its pages.
    fn groups() -> [(Text, &'static [PageName]); 3] {
        [
            (t!("section-controls"), &PageName::ALL[1..8]),
            (t!("section-content"), &PageName::ALL[8..14]),
            (t!("section-more"), &PageName::ALL[14..]),
        ]
    }

    pub fn named(name: &str) -> Option<PageName> {
        PageName::ALL.into_iter().find(|page| page.slug() == name)
    }

    pub fn title(self) -> Text {
        match self {
            PageName::Welcome => t!("page-name-welcome"),
            PageName::Buttons => t!("page-name-buttons"),
            PageName::Text => t!("page-name-text"),
            PageName::Fields => t!("page-name-fields"),
            PageName::Code => t!("page-name-code"),
            PageName::Reading => t!("page-name-reading"),
            PageName::Choices => t!("page-name-choices"),
            PageName::Sliders => t!("page-name-sliders"),
            PageName::Display => t!("page-name-display"),
            PageName::Numbers => t!("page-name-numbers"),
            PageName::Charts => t!("page-name-charts"),
            PageName::Lists => t!("page-name-lists"),
            PageName::Files => t!("page-name-files"),
            PageName::Containers => t!("page-name-containers"),
            PageName::Work => t!("page-name-work"),
            PageName::Bars => t!("page-name-bars"),
            PageName::Drawing => t!("page-name-drawing"),
            PageName::Games => t!("page-name-games"),
        }
    }
}

/// How wide the way to a page is at least on the first one.
const WAY: f64 = 220.0;

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum GalleryCommand {
    /// Shows a page.
    #[command(view)]
    Go(PageName),
}

pub struct Gallery {
    page: PageName,
    looked: Shared<Looked>,
    welcome: Part<welcome::Welcome>,
    buttons: Part<buttons::Buttons>,
    text: Part<text::Text>,
    fields: Part<fields::Fields>,
    source: Part<source::Source>,
    versions: Part<versions::TwoVersions>,
    merging: Part<merging::Merging>,
    reading: Part<reading::Reading>,
    choices: Part<choices::Choices>,
    sliders: Part<sliders::Sliders>,
    display: Part<display::Display>,
    numbers: Part<numbers::Numbers>,
    charts: Part<charts::Charts>,
    lists: Part<lists::Lists>,
    files: Part<files::Files>,
    containers: Part<containers::Containers>,
    work: Part<work::Work>,
    bars: Part<bars::Bars>,
    drawing: Part<drawing::Drawing>,
    games: Part<games::Games>,
}

/// The gallery, opened at `page` in a window as wide as a page beside the
/// pages' names needs with text at twice its size. Each window after the
/// first is a tab, so that two pages are looked at in turn.
// ANCHOR: app
pub fn app(page: PageName) -> App {
    App::new("org.dukovo.DukuiGallery").model(Looked::default()).window(move || {
        Window::new(Gallery::new(page)).size(1040.0, 680.0).tabbing(Tabbing::Preferred)
    })
}
// ANCHOR_END: app

impl Gallery {
    pub fn new(page: PageName) -> Gallery {
        Gallery {
            page,
            looked: Shared::of_app(),
            welcome: Part::new(welcome::Welcome),
            buttons: Part::new(buttons::Buttons::default()),
            text: Part::new(text::Text::default()),
            fields: Part::new(fields::Fields::default()),
            source: Part::new(source::Source::default()),
            versions: Part::new(versions::TwoVersions::default()),
            merging: Part::new(merging::Merging::default()),
            reading: Part::new(reading::Reading::default()),
            choices: Part::new(choices::Choices::default()),
            sliders: Part::new(sliders::Sliders::default()),
            display: Part::new(display::Display::default()),
            numbers: Part::new(numbers::Numbers::default()),
            charts: Part::new(charts::Charts::default()),
            lists: Part::new(lists::Lists::default()),
            files: Part::new(files::Files::default()),
            containers: Part::new(containers::Containers::default()),
            work: Part::new(work::Work::default()),
            bars: Part::new(bars::Bars::default()),
            drawing: Part::new(drawing::Drawing::default()),
            games: Part::new(games::Games::default()),
        }
    }

    fn shown(&self, page: PageName) -> Element<GalleryCommand> {
        match page {
            PageName::Welcome => part!(self.welcome).into(),
            PageName::Buttons => part!(self.buttons).into(),
            PageName::Text => part!(self.text).into(),
            PageName::Fields => part!(self.fields).into(),
            PageName::Code => col![part!(self.source), part!(self.versions), part!(self.merging)],
            PageName::Reading => part!(self.reading).into(),
            PageName::Choices => part!(self.choices).into(),
            PageName::Sliders => part!(self.sliders).into(),
            PageName::Display => part!(self.display).into(),
            PageName::Numbers => part!(self.numbers).into(),
            PageName::Charts => part!(self.charts).into(),
            PageName::Lists => part!(self.lists).into(),
            PageName::Files => part!(self.files).into(),
            PageName::Containers => part!(self.containers).into(),
            PageName::Work => part!(self.work).into(),
            PageName::Bars => part!(self.bars).into(),
            PageName::Drawing => part!(self.drawing).into(),
            PageName::Games => part!(self.games).into(),
        }
    }
}

/// The way to each page, with what is on it, which the first page shows.
fn ways() -> Element<GalleryCommand> {
    let way = |page: &PageName| {
        col![
            link(GalleryCommand::Go(*page)).words(page.title()),
            text(code::on(*page)).caption().max_lines(2),
        ]
        .spacing(Space::Tight)
        .key(page.slug())
    };
    let group = |(title, pages): (Text, &[PageName])| {
        col![text(title).subheading(), grid_auto(WAY, pages.iter().map(way))]
            .padding(Inset::default().top(Space::Section))
    };
    col(PageName::groups().into_iter().enumerate().map(|(at, one)| group(one).key(at)))
}

impl Component for Gallery {
    type Command = GalleryCommand;

    fn view(&self) -> Element<GalleryCommand> {
        let looked = self.looked.get();
        let found = code::pages(&looked.query);
        // The page that shows stays while it has something of what is looked
        // for, and is there again once the search is empty.
        let page = if found.contains(&self.page) { Some(&self.page) } else { found.first() };
        let item = |page: PageName| nav_item(page.icon(), page.title(), page);
        let section = |(title, pages): (Text, &[PageName])| {
            let mut pages = pages.iter().filter(|page| found.contains(page)).peekable();
            pages.peek().is_some().then(|| nav_section(title, pages.copied().map(item)))
        };
        let welcome = found.contains(&PageName::Welcome).then(|| item(PageName::Welcome));
        let items = PageName::groups().into_iter().map(section);
        let items = [welcome].into_iter().chain(items).flatten();
        let names =
            page.map(|page| scroll(nav_pane(page, GalleryCommand::Go, items)).height(Length::Fill));
        let search = search_field(&looked.query, LookCommand::For)
            .placeholder(t!("look-for"))
            .accessible_name(t!("look-for"))
            .width(Length::Fill)
            .padding(Space::Related);
        let page = page.copied().unwrap_or(self.page);
        let body = if found.is_empty() {
            col![text(t!("look-nothing")).heading(), text(t!("look-nothing-about"))]
        } else {
            let ways = (page == PageName::Welcome).then(ways);
            col![text(page.title()).heading(), self.shown(page), ways]
        };
        split![
            col![search, names].width(Length::Fixed(272.0)).min_width(160.0),
            // As narrow as the tabs on a page may be, each with its room.
            scroll(body.padding(Space::Margin)).id(page.slug()).key(page.slug()).min_width(240.0)
        ]
        .window_title(t!("app-name"))
    }

    fn run(&mut self, command: GalleryCommand, _cx: &mut Cx<Gallery>) {
        match command {
            GalleryCommand::Go(page) => self.page = page,
        }
    }
}
