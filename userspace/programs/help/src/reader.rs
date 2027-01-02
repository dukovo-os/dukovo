// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the way back and forward, where the person is and the search
//! in its head, the topics at the side, the page, and beside it the page's
//! headings and what is near it.
//!
//! Where the person is is one [`Place`] of a history. What the window shows
//! of it is made once, when the person goes there (`show`), and never in
//! `view`.

use std::collections::HashMap;
use std::rc::Rc;

use dukui::Measure;
use dukui::prelude::*;
use dukui::rich::{BlockId, Heading, Link, RichText};
use dukui::style::Token;
use dukui::{NavItem, NoCommands, RichTextView, TextStyle, icon};
use help_pack::{Kind, Pack, Page, Topic};

use crate::book;

/// The most places that Back goes through.
const MOST_PLACES: usize = 100;

/// The width of the page and what is beside it from which the page's headings
/// stand beside it, and how wide they are.
const WIDE: f64 = 660.0;
const ASIDE: f64 = 212.0;

/// How wide the field for a search is, and the least column of the first
/// page.
const SEARCH: f64 = 190.0;
const COLUMN: f64 = 290.0;

/// The icon of an answer's button and of a group of the first page.
const LARGE_ICON: f64 = 24.0;

/// The room between two links of a list, and between two such lists.
const LINKS: f64 = 8.0;
const GROUPS: f64 = 22.0;

/// The most headings and the most answers beside a page.
const MOST_HEADINGS: usize = 40;
const MOST_NEAR: usize = 6;

/// The most pages that a search of an AI client finds, and the most lines of
/// a page that it reads at once.
const MOST_TOLD: usize = 20;
const MOST_LINES: usize = 400;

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
        (Section::Apps, Topic::Apps, "software-store"),
        (Section::Network, Topic::Network, "network-workgroup"),
        (Section::Backups, Topic::Backups, "backup"),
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
#[commands(prefix = "help", component = Help)]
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
    /// Whether the page is one of the file that does not read.
    damaged: bool,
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
            damaged: false,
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
        self.damaged = false;
        self.text = match self.places[self.at].clone() {
            // It is made of the answers' links, in groups.
            Place::Topic(Section::Start) => RichText::default(),
            Place::Topic(section) => book::topic(&self.pack, section.topic()),
            Place::Search(words) => book::found(&self.pack, &words),
            Place::Page(id) => {
                self.anchor = self.left.get(&id).cloned();
                let page = self.pack.page(&id);
                let markdown = page.map_or(Ok(String::new()), |page| self.pack.markdown(page));
                self.damaged = markdown.is_err();
                let markdown = markdown.unwrap_or_default();
                if page.is_some_and(|page| page.do_it.is_some()) && !self.damaged {
                    let (first, rest) = book::parts(&markdown);
                    self.rest = Some(rest);
                    first
                } else {
                    RichText::from_markdown(&markdown)
                }
            }
        };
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

    fn reader(&self, text: &RichText) -> RichTextView<HelpCommand> {
        let pack = self.pack.clone();
        rich_text(text)
            .measure(Measure::Start)
            .small_headings()
            .on_link(move |link| Help::link(&pack, link))
            .on_place(|heading: &Heading| HelpCommand::Read(heading.anchor().to_owned()))
            .scroll_to(self.anchor.as_deref())
    }

    /// The back and the forward button, the way to the page, and the search.
    fn head(&self) -> Element<HelpCommand> {
        let query = match self.place() {
            Place::Search(words) => words.as_str(),
            _ => "",
        };
        let search = search_field(query, HelpCommand::Search)
            .magnifier_at_end()
            .placeholder(t!("help-search"));
        row![
            button(HelpCommand::Back).ball(),
            button(HelpCommand::Forward).ball(),
            address_bar("help-browser", &self.path(), HelpCommand::Path).width(Length::Fill),
            search.id("search").width(Length::Fixed(SEARCH)),
        ]
        .spacing(Space::Related)
        .align(Align::Center)
        .padding(Inset::default().horizontal(4.0).bottom(6.0))
        .extend_glass()
    }

    fn body(&self) -> Element<HelpCommand> {
        // Each place has a text of its own, which starts at its top.
        let key = format!("{:?}", self.place());
        // The room at the end is the scroll bar's.
        let around = Inset::page().end(0.0).bottom(0.0);
        let list = |heading: Text| {
            let nothing = self.text.is_empty().then(|| text(t!("help-nothing")));
            let shown = self.reader(&self.text).id("text").height(Length::Fill);
            col![title(heading), nothing, shown].spacing(Space::Margin).padding(around)
        };
        let body = match (self.place(), &self.rest) {
            (Place::Topic(Section::Start), _) => self.start(),
            (Place::Topic(section), _) => list(section.label()),
            (Place::Search(words), _) => list(t!("help-results", words = words.clone())),
            (Place::Page(_), _) if self.damaged => {
                text(t!("help-page-damaged")).padding(Inset::page()).into_element()
            }
            (Place::Page(_), None) => self.reader(&self.text).around(Inset::page()).id("text"),
            (Place::Page(_), Some(rest)) => scroll(
                col![
                    self.reader(&self.text).id("text"),
                    self.offer(),
                    self.reader(rest).id("rest")
                ]
                .spacing(Space::Margin),
            )
            .around(Inset::page())
            .into_element(),
        };
        body.key(key).height(Length::Fill)
    }

    /// The first page: what people ask for most, in groups.
    fn start(&self) -> Element<HelpCommand> {
        let groups = Section::ALL.iter().filter_map(|(section, topic, icon)| {
            let answers = self.answers().filter(|page| page.topic == *topic);
            let links: Vec<_> = answers.map(link_to).collect();
            if links.is_empty() {
                return None;
            }
            let head = text(section.label()).subheading();
            let group = col![head, col(links).spacing(LINKS)].spacing(LINKS);
            Some(row![large(icon), group].spacing(LINKS).align(Align::Start).key(*icon))
        });
        let more = text(t!("help-start-more"));
        let groups = grid_auto(COLUMN, groups).spacing(GROUPS).line_spacing(GROUPS);
        scroll(col![title(t!("help-answers")), more, groups].spacing(GROUPS))
            .around(Inset::page())
            .into_element()
    }

    /// The answers of the pack.
    fn answers(&self) -> impl Iterator<Item = &Page> {
        self.pack.pages().iter().filter(|page| page.kind == Kind::Answer)
    }

    /// What the answer is about, with the button that opens it.
    fn offer(&self) -> Option<Element<HelpCommand>> {
        let do_it = self.page()?.do_it.as_ref()?;
        let says = text(Text::data(&do_it.says)).width(Length::Fill);
        let line = row![large(&do_it.icon), says, button(HelpCommand::DoIt)];
        Some(card(line.spacing(Space::Margin).align(Align::Center)).framed().width(Length::Fill))
    }

    /// The headings of the page and the answers near it, beside it.
    fn aside(&self) -> Option<Element<HelpCommand>> {
        let page = self.page()?;
        let whole = self.rest.as_ref().unwrap_or(&self.text);
        let sections = whole.outline().iter().filter(|heading| heading.level() == 2);
        let headings = sections.take(MOST_HEADINGS).map(|heading| {
            let block = u32::try_from(heading.block().place()).unwrap_or(0);
            link(HelpCommand::Follow(block)).words(Text::data(heading.words())).into_element()
        });
        let headings: Vec<_> = headings.collect();
        let near = self.answers().filter(|other| other.topic == page.topic && other.id != page.id);
        let near: Vec<_> = near.take(MOST_NEAR).map(link_to).collect();
        if headings.is_empty() && near.is_empty() {
            return None;
        }
        let part = |head: Text, links: Vec<Element<HelpCommand>>| {
            (!links.is_empty())
                .then(|| col![text(head).subheading(), col(links).spacing(LINKS)].spacing(LINKS))
        };
        let parts = col![part(t!("help-on-this-page"), headings), part(t!("help-near-this"), near)];
        let line = divider().width(Length::Fixed(1.0)).height(Length::Fill);
        let around = Inset::vertical(18.0).horizontal(Space::Margin);
        Some(
            row![
                line.padding(Inset::vertical(14.0)),
                scroll(parts.spacing(GROUPS))
                    .around(around)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .spacing(0.0)
            .width(Length::Fixed(ASIDE))
            .height(Length::Fill),
        )
    }

    /// The page, with its headings beside it where there is room.
    fn page_beside(&self, room: Room) -> Element<HelpCommand> {
        let aside = (room.width() >= WIDE).then(|| self.aside()).flatten();
        row![self.body().width(Length::Fill), aside].spacing(0.0).height(Length::Fill)
    }

    /// The topics. Commands are too many to guess from their name.
    fn topics(&self) -> impl Iterator<Item = NavItem<Section>> {
        Section::ALL.into_iter().map(|(section, topic, icon)| {
            let row = nav_item(icon, section.label(), section);
            match section {
                Section::Desktop | Section::Reference => row.apart(),
                Section::Commands => {
                    let pages = self.pack.pages().iter().filter(|page| page.topic == topic);
                    let count = u32::try_from(pages.count()).unwrap_or(u32::MAX);
                    row.count(count, t!("help-pages", count = count))
                }
                _ => row,
            }
        })
    }
}

/// The name of a page that is not written in it, as large as those that are.
fn title(words: Text) -> Element<HelpCommand> {
    let style = TextStyle::body().size(20.0).on_lines(26.0);
    text(words).style(style).color(Token::Instruction).into_element().heading_level(1)
}

fn link_to(page: &Page) -> Element<HelpCommand> {
    link(HelpCommand::OpenPage(page.id.clone())).words(Text::data(&page.title)).key(page.id.clone())
}

fn large(name: &str) -> Element<HelpCommand> {
    icon::decorative(name).width(Length::Fixed(LARGE_ICON)).height(Length::Fixed(LARGE_ICON))
}

/// A page that a search of an AI client found.
#[derive(QueryValue)]
pub struct FoundPage {
    /// Its name, by which it is opened and read.
    pub page: String,
    pub title: String,
    /// What it is about, where its title does not say it.
    pub about: String,
}

/// A part of a page's text.
#[derive(QueryValue)]
pub struct PageText {
    pub title: String,
    /// Its lines, as Markdown.
    pub text: String,
    /// The line to go on from, where there are more.
    pub next: Option<u32>,
}

#[queries]
impl Help {
    /// The pages of Help for a question or for words, the best first.
    #[query(local)]
    #[expect(clippy::needless_pass_by_value, reason = "a query is given its own words")]
    fn find_pages(&self, words: String) -> Vec<FoundPage> {
        let found = self.pack.search(&words, MOST_TOLD).into_iter();
        let told = found.map(|page| FoundPage {
            page: page.id.clone(),
            title: page.title.clone(),
            about: page.summary.clone(),
        });
        told.collect()
    }

    /// The text of a page of Help by its name, such as `backup(8)`, 400 lines
    /// at a time.
    #[query(local)]
    fn page_text(&self, page: String, from: Option<u32>) -> Result<PageText, Text> {
        let Some(found) = self.pack.page(&page) else {
            return Err(t!("help-no-page", name = page));
        };
        let from = from.unwrap_or(1).max(1) as usize;
        let markdown = self.pack.markdown(found).map_err(|_| t!("help-page-damaged"))?;
        let mut lines = markdown.lines().skip(from - 1);
        let text: Vec<&str> = lines.by_ref().take(MOST_LINES).collect();
        let next = lines.next().and_then(|_| u32::try_from(from + MOST_LINES).ok());
        Ok(PageText { title: found.title.clone(), text: text.join("\n"), next })
    }
}

/// The window where the pages cannot be read, which says so.
pub struct Unreadable {
    /// Why, as the log has it.
    pub why: String,
}

impl Component for Unreadable {
    type Command = NoCommands;

    fn view(&self) -> Element<NoCommands> {
        status_page("dialog-warning", t!("help-unreadable"))
            .description(t!("help-unreadable-more", why = self.why.clone()))
            .into_element()
            .window_title(t!("app-name"))
    }

    fn run(&mut self, command: NoCommands, _cx: &mut Cx<Unreadable>) {
        match command {}
    }
}

impl Component for Help {
    type Command = HelpCommand;

    fn declare(d: &mut Declare<Help>) {
        d.queries();
    }

    fn view(&self) -> Element<HelpCommand> {
        let pane = nav_pane(&self.section(), HelpCommand::Show, self.topics())
            .beside_filling(responsive(Help::page_beside).height(Length::Fill))
            .height(Length::Fill);
        col![self.head(), pane].spacing(0.0).window_title(t!("app-name"))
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
                match (self.place(), self.at) {
                    // The window opened with a search, so nothing lies before.
                    (Place::Search(_), 0) => {
                        self.places[0] = Place::Topic(Section::Start);
                        self.show();
                    }
                    (Place::Search(_), at) => self.go_to(at - 1),
                    _ => {}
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
                } else if let Some(name) = link.strip_prefix("tool://") {
                    cx.open_tool(name.to_owned());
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
