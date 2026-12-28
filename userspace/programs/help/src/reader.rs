// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the topics at the side, the way to the page above it, the
//! page, and the way back and forward.
//!
//! Where the person is is one [`Place`] of a history. What the window shows
//! of it is made once, when the person goes there (`show`), and never in
//! `view`.

use std::collections::HashMap;
use std::rc::Rc;

use dukui::Measure;
use dukui::prelude::*;
use dukui::rich::{BlockId, Heading, Link, RichText};
use help_pack::{Kind, Pack, Topic};

use crate::book;

/// The most places that Back goes through.
const MOST_PLACES: usize = 100;

/// The window's widths below which the topics stand above the page, and from
/// which the page's headings stand beside it.
const NARROW: f64 = 640.0;
const WIDE: f64 = 880.0;

/// How wide the topics are.
const PANE: f64 = 200.0;

/// A topic as a command names it.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Start,
    Desktop,
    Files,
    Apps,
    Network,
    Backups,
    Privacy,
    Accessibility,
    Commands,
    Reference,
}

impl Section {
    const ALL: [(Section, Topic, &'static str); 10] = [
        (Section::Start, Topic::Start, "go-home"),
        (Section::Desktop, Topic::Desktop, "computer"),
        (Section::Files, Topic::Files, "folder"),
        (Section::Apps, Topic::Apps, "folder-download"),
        (Section::Network, Topic::Network, "network-workgroup"),
        (Section::Backups, Topic::Backups, "folder-snapshots"),
        (Section::Privacy, Topic::Privacy, "shield"),
        (Section::Accessibility, Topic::Accessibility, "accessibility"),
        (Section::Commands, Topic::Commands, "utilities-terminal"),
        (Section::Reference, Topic::Reference, "x-office-document"),
    ];

    fn of(topic: Topic) -> Section {
        let all = Section::ALL.iter().find(|(_, of, _)| *of == topic);
        all.map_or(Section::Start, |(section, _, _)| *section)
    }

    fn topic(self) -> Topic {
        let all = Section::ALL.iter().find(|(section, _, _)| *section == self);
        all.map_or(Topic::Start, |(_, topic, _)| *topic)
    }

    fn label(self) -> Text {
        match self {
            Section::Start => t!("section-start"),
            Section::Desktop => t!("section-desktop"),
            Section::Files => t!("section-files"),
            Section::Apps => t!("section-apps"),
            Section::Network => t!("section-network"),
            Section::Backups => t!("section-backups"),
            Section::Privacy => t!("section-privacy"),
            Section::Accessibility => t!("section-accessibility"),
            Section::Commands => t!("section-commands"),
            Section::Reference => t!("section-reference"),
        }
    }
}

/// A place of the way shown above the page: Help itself (empty), a topic
/// (`@` and its place in the list) or the page by its title.
#[derive(CommandArg, Clone, Debug, PartialEq, Eq)]
pub struct Step(String);

impl Crumb for Step {
    fn name(&self) -> Text {
        match self.0.strip_prefix('@') {
            _ if self.0.is_empty() => t!("app-name"),
            Some(at) => {
                let section = at.parse().ok().and_then(|at: usize| Section::ALL.get(at));
                section.map_or_else(|| t!("app-name"), |(section, _, _)| section.label())
            }
            None => Text::data(&self.0),
        }
    }
}

/// Where the person can be.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Topic(Section),
    Page(String),
    Search(String),
}

/// What a person can do in Help.
#[derive(Commands)]
#[commands(prefix = "help")]
pub enum HelpCommand {
    /// Opens a page by its name: `backup(8)`, `desktop`.
    #[command(view)]
    OpenPage(String),
    /// Searches all pages.
    #[command(view)]
    Search(String),
    /// Lists the pages of a topic.
    #[command(view)]
    Show(Section),
    /// Goes to the page before.
    #[command(view, standard = Back)]
    Back,
    /// Goes to the page after.
    #[command(view, standard = Forward)]
    Forward,
    /// Goes to a place of the way shown above the page.
    #[command(internal)]
    Path(Vec<Step>),
    /// Goes to a heading of the page.
    #[command(internal)]
    Follow(u32),
    /// Keeps the heading that the person reads under.
    #[command(internal)]
    Read(String),
    /// Opens what the answer is about.
    DoIt,
}

/// The window of Help.
pub struct Help {
    pack: Rc<Pack>,
    places: Vec<Place>,
    at: usize,
    /// What shows of the place: for an answer with a button, what stands
    /// above it; `rest` what stands below.
    text: RichText,
    rest: Option<RichText>,
    /// For each page, the heading under which the person left it.
    left: HashMap<String, String>,
    /// The heading at which the page opens.
    anchor: Option<String>,
}

impl Help {
    /// A window that shows the page `page`, or the first one.
    pub fn new(pack: Rc<Pack>, page: Option<&str>) -> Help {
        let place = match page {
            Some(page) => match pack.page(page) {
                Some(page) => Place::Page(page.id.clone()),
                None => Place::Search(page.to_owned()),
            },
            None => Place::Topic(Section::Start),
        };
        let mut help = Help {
            pack,
            places: vec![place],
            at: 0,
            text: RichText::default(),
            rest: None,
            left: HashMap::new(),
            anchor: None,
        };
        help.show();
        help
    }

    fn place(&self) -> &Place {
        &self.places[self.at]
    }

    /// The page that the window shows, if it shows one.
    fn page(&self) -> Option<&help_pack::Page> {
        match self.place() {
            Place::Page(id) => self.pack.page(id),
            _ => None,
        }
    }

    fn section(&self) -> Section {
        match self.place() {
            Place::Topic(section) => *section,
            _ => self.page().map_or(Section::Start, |page| Section::of(page.topic)),
        }
    }

    fn go(&mut self, place: Place) {
        if *self.place() == place {
            return;
        }
        // Each letter of a search is not a place of its own.
        let typing = matches!(place, Place::Search(_)) && matches!(self.place(), Place::Search(_));
        if !typing {
            self.places.truncate(self.at + 1);
            self.places.push(place.clone());
            if self.places.len() > MOST_PLACES {
                self.places.remove(0);
            }
            self.at = self.places.len() - 1;
        } else {
            self.places[self.at] = place;
        }
        self.show();
    }

    fn show(&mut self) {
        self.rest = None;
        self.anchor = None;
        self.text = match self.places[self.at].clone() {
            Place::Topic(section) => book::topic(&self.pack, section.topic()),
            Place::Search(words) => book::found(&self.pack, &words),
            Place::Page(id) => {
                self.anchor = self.left.get(&id).cloned();
                match self.pack.page(&id) {
                    Some(page) if page.do_it.is_some() => {
                        let (first, rest) = book::parts(self.pack.markdown(page));
                        self.rest = Some(rest);
                        first
                    }
                    Some(page) => RichText::from_markdown(self.pack.markdown(page)),
                    None => RichText::default(),
                }
            }
        };
    }

    /// The heading above a list of pages, in the person's language, which a
    /// page has as part of its text.
    fn heading(&self) -> Option<Element<HelpCommand>> {
        let heading = match self.place() {
            Place::Topic(Section::Start) => t!("help-answers"),
            Place::Topic(section) => section.label(),
            Place::Search(words) => t!("help-results", words = words.clone()),
            Place::Page(_) => return None,
        };
        Some(text(heading).title().into_element())
    }

    /// The command of a link: to a page of Help, by its name or by the file
    /// name that chapters link with.
    fn link(pack: &Pack, link: &Link) -> Option<HelpCommand> {
        let address = link.as_str();
        let name = match address.strip_prefix("page:") {
            Some(name) => name,
            None => address.split_once(".md").map(|(name, _)| name)?,
        };
        pack.page(name).map(|page| HelpCommand::OpenPage(page.id.clone()))
    }

    /// The way to what shows, from Help down.
    fn path(&self) -> Vec<Step> {
        let mut path = vec![Step(String::new())];
        let section = self.section();
        let at = Section::ALL.iter().position(|(of, _, _)| *of == section);
        if let Some(at) = at.filter(|&at| at > 0) {
            path.push(Step(format!("@{at}")));
        }
        if let Some(page) = self.page() {
            path.push(Step(page.title.clone()));
        }
        path
    }

    fn reader(&self, text: &RichText, id: &'static str) -> Element<HelpCommand> {
        let pack = self.pack.clone();
        let view = rich_text(text)
            .measure(Measure::Start)
            .on_link(move |link| Help::link(&pack, link))
            .on_place(|heading: &Heading| HelpCommand::Read(heading.anchor().to_owned()))
            .scroll_to(self.anchor.as_deref());
        view.id(id)
    }

    fn body(&self) -> Element<HelpCommand> {
        // Each place has a text of its own, which starts at its top.
        let key = format!("{:?}", self.place());
        let Some(rest) = &self.rest else {
            let nothing = (self.text.is_empty() && matches!(self.place(), Place::Search(_)))
                .then(|| text(t!("help-nothing")));
            let shown = self.reader(&self.text, "text").height(Length::Fill);
            return col![self.heading(), nothing, shown].key(key).height(Length::Fill);
        };
        let do_it = self.page().and_then(|page| page.do_it.as_ref());
        let says = do_it.map_or_else(String::new, |do_it| do_it.says.clone());
        let button_line = card(row_ends(text(Text::data(&says)), button(HelpCommand::DoIt)));
        scroll(col![self.reader(&self.text, "text"), button_line, self.reader(rest, "rest")])
            .key(key)
            .height(Length::Fill)
    }

    /// The headings of the page and the answers near it, beside it.
    fn aside(&self) -> Option<Element<HelpCommand>> {
        let page = self.page()?;
        let whole = self.rest.as_ref().unwrap_or(&self.text);
        let headings: Vec<Element<HelpCommand>> = whole
            .outline()
            .iter()
            .filter(|heading| heading.level() == 2)
            .take(12)
            .map(|heading| {
                let block = u32::try_from(heading.block().place()).unwrap_or(0);
                link(HelpCommand::Follow(block)).words(Text::data(heading.words())).into_element()
            })
            .collect();
        let near: Vec<Element<HelpCommand>> = self
            .pack
            .pages()
            .iter()
            .filter(|other| other.topic == page.topic && other.id != page.id)
            .filter(|other| other.kind == Kind::Answer)
            .take(4)
            .map(|other| {
                link(HelpCommand::OpenPage(other.id.clone()))
                    .words(Text::data(&other.title))
                    .into_element()
            })
            .collect();
        if headings.is_empty() && near.is_empty() {
            return None;
        }
        let part = |title: Text, links: Vec<Element<HelpCommand>>| {
            (!links.is_empty()).then(|| {
                col![text(title).heading(), col(links).spacing(Space::Related)]
                    .spacing(Space::Related)
            })
        };
        Some(
            col![part(t!("help-on-this-page"), headings), part(t!("help-near-this"), near)]
                .spacing(Space::Margin)
                .padding(Space::Related)
                .width(Length::Fixed(220.0))
                .align_self(Align::Start),
        )
    }

    /// The topics with the page beside them. `nav_pane(..).beside(..)`
    /// scrolls its page as a whole, and a text to read scrolls itself, which
    /// lays out only what is in view: so the two stand in a row, and only a
    /// narrow window has the topics in a list above the page.
    fn below(&self, room: Room) -> Element<HelpCommand> {
        let section = self.section();
        let items = Section::ALL.map(|(section, _, icon)| nav_item(icon, section.label(), section));
        let pane = nav_pane(&section, HelpCommand::Show, items);
        if room.width() < NARROW {
            return pane.beside(self.body()).into_element();
        }
        let aside = (room.width() >= WIDE).then(|| self.aside()).flatten();
        row![
            pane.into_element().width(Length::Fixed(PANE)),
            self.body().width(Length::Fill),
            aside,
        ]
        .spacing(Space::Margin)
        .height(Length::Fill)
    }
}

impl Component for Help {
    type Command = HelpCommand;

    fn view(&self) -> Element<HelpCommand> {
        let query = match self.place() {
            Place::Search(words) => words.as_str(),
            _ => "",
        };
        let path = self.path();
        let top = row![
            button(HelpCommand::Back).icon_only(),
            button(HelpCommand::Forward).icon_only(),
            breadcrumb(&path, HelpCommand::Path).width(Length::Fill),
            search_field(query, HelpCommand::Search)
                .placeholder(t!("help-search"))
                .id("search")
                .width(Length::Fixed(260.0)),
        ]
        .spacing(Space::Related)
        .padding(Space::Related);
        let body = responsive(Help::below).height(Length::Fill);
        col![top, body].window_title(t!("app-name"))
    }

    fn run(&mut self, command: HelpCommand, cx: &mut Cx<Help>) {
        match command {
            HelpCommand::OpenPage(name) => match self.pack.page(&name) {
                Some(page) => {
                    let id = page.id.clone();
                    self.go(Place::Page(id));
                }
                None => cx.announce(t!("help-no-page", name = name)),
            },
            HelpCommand::Search(words) if words.trim().is_empty() => {
                if matches!(self.place(), Place::Search(_)) {
                    self.go_to(self.at.saturating_sub(1));
                }
            }
            HelpCommand::Search(words) => self.go(Place::Search(words)),
            HelpCommand::Show(section) => self.go(Place::Topic(section)),
            HelpCommand::Back => self.go_to(self.at.saturating_sub(1)),
            HelpCommand::Forward => self.go_to((self.at + 1).min(self.places.len() - 1)),
            HelpCommand::Path(path) => match (path.len(), self.section()) {
                (0 | 1, _) => self.go(Place::Topic(Section::Start)),
                (2, section) => self.go(Place::Topic(section)),
                _ => {}
            },
            HelpCommand::Follow(block) => {
                let whole = self.rest.as_ref().unwrap_or(&self.text);
                let id: Option<BlockId> = whole.id(block as usize);
                if let Some(id) = id {
                    cx.reveal(if self.rest.is_some() { "rest" } else { "text" }, id);
                }
            }
            HelpCommand::Read(anchor) => {
                if let Place::Page(id) = self.place() {
                    self.left.insert(id.clone(), anchor);
                }
            }
            HelpCommand::DoIt => {
                let link = self.page().and_then(|page| page.do_it.as_ref()).map(|d| d.link.clone());
                let Some(link) = link else { return };
                if let Some(name) = link.strip_prefix("settings://") {
                    cx.open_settings(name.to_owned());
                } else if let Some(name) = link.strip_prefix("page:") {
                    self.run(HelpCommand::OpenPage(name.to_owned()), cx);
                }
            }
        }
    }

    fn command_state(&self, command: &HelpCommand) -> CommandState {
        match command {
            HelpCommand::Back if self.at == 0 => CommandState::unavailable(t!("help-no-back")),
            HelpCommand::Forward if self.at + 1 >= self.places.len() => {
                CommandState::unavailable(t!("help-no-forward"))
            }
            _ => CommandState::available(),
        }
    }
}

impl Help {
    fn go_to(&mut self, at: usize) {
        if at != self.at {
            self.at = at;
            self.show();
        }
    }
}
