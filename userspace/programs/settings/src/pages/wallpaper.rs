// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wallpaper: the picture behind the windows, how it fits, what each
//! screen has of its own, and the slide show (desktop.json(5)).
//!
//! The slide show puts its pictures over the chosen one, so a choice that is
//! none of them ends it: otherwise the choice would not stay.

use std::path::{Path, PathBuf};

use dukui::Attributes;
use dukui::prelude::*;
use serde_json::{Value, json};
use settings_file::desktop::Picture;

use super::{Group, Page};
use crate::change::Edit;
use crate::host::{self, Screen};
use crate::key::Key::{self, Desktop};
use crate::look::{Ground, Sample};
use crate::rows::{Row, choice, heading, own, ticks};
use crate::store::{Store, StoreCommand};

mod pictures;

const PICTURE: Key = Desktop("wallpaper.picture");
const SPAN: Key = Desktop("wallpaper.span");
const SCREENS: Key = Desktop("wallpaper.screens");
const MINUTES: Key = Desktop("wallpaper.slide_minutes");
const FOLDER: Key = Desktop("wallpaper.slide_folder");

/// How large a picture to choose is.
const TILE: (f64, f64) = (96.0, 54.0);

/// The times a picture of a slide show can stay, in minutes.
const TIMES: [u32; 7] = [0, 5, 15, 30, 60, 360, 1440];

pub(super) const PAGE: Page = Page {
    id: "wallpaper",
    group: Group::Personalize,
    title: || t!("wallpaper"),
    words: || t!("wallpaper-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        heading(t!("picture")),
        own("pictures", [PICTURE], Pictures::new).words(t!("picture")).words(t!("picture-words")),
        choice(
            Desktop("wallpaper.fit"),
            t!("fit"),
            [
                ("fill", t!("fit-fill")),
                ("fit", t!("fit-fit")),
                ("stretch", t!("fit-stretch")),
                ("center", t!("fit-center")),
                ("tile", t!("fit-tile")),
            ],
        ),
        ticks([(Desktop("wallpaper.match_theme"), t!("match-theme"))]).dimmed(one_sided),
        own("screens", [SPAN, SCREENS], Screens::new).words(t!("screens-words")),
        heading(t!("slide-show")),
        own("slides", [MINUTES, FOLDER], SlideShow::new)
            .words(t!("slide-show"))
            .words(t!("slide-words")),
    ]
}

/// Why the theme changes nothing of the wallpaper, if it does not: no
/// picture that can show has a light side.
fn one_sided(store: &Store) -> Option<Text> {
    let wallpaper = &store.desktop().wallpaper;
    let system = &store.computer().wallpapers;
    let sides = |picture: &Picture| pictures::has_two_sides(system, picture);
    // The system's slide show has Twilight in it.
    let shows_all = match (wallpaper.slide_minutes, &wallpaper.slide_folder) {
        (0, _) => sides(&wallpaper.picture),
        (_, folder) => folder.is_none(),
    };
    let own = wallpaper.screens.values().any(|screen| {
        let desktops = screen.desktops.values().filter(|_| !wallpaper.span);
        screen.picture.iter().filter(|_| !wallpaper.span).chain(desktops).any(sides)
    });
    (!shows_all && !own).then(|| t!("match-theme-none"))
}

/// The colors offered besides a field for any other.
fn colors() -> [(u32, Text); 8] {
    [
        (0x0c_1a30, t!("ground-night")),
        (0x27_508c, t!("color-twilight")),
        (0x1f_6f6f, t!("color-lagoon")),
        (0x2f_5d36, t!("color-fern")),
        (0x8a_3b12, t!("color-duke")),
        (0x5a_3a78, t!("color-orchid")),
        (0x3a_3f46, t!("color-graphite")),
        (0xc8_dcf0, t!("ground-day")),
    ]
}

/// The color that `words` writes as `#rrggbb`.
fn color_of(words: &str) -> Option<u32> {
    let digits = words.trim().strip_prefix('#')?;
    let hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

fn put(value: Value) -> Edit {
    Edit::new(move |_| value.clone())
}

fn set(key: Key, value: Value) -> StoreCommand {
    StoreCommand::Edit(key, put(value))
}

/// The path of the chosen `file` as the settings write it, if its name is
/// text.
fn path_of(file: &FileRef) -> Option<String> {
    FileRef::at("/").path_of(file).map(|path| format!("/{path}"))
}

/// Asks for a picture, and gives what was chosen to `then`.
fn ask_for_picture<P: Component>(
    cx: &mut Cx<P>,
    then: impl FnOnce(Option<FileRef>) -> P::Command + 'static,
) {
    let request = FileRequest::open().title(t!("choose-picture-title")).kinds([FileKind::Image]);
    cx.choose_file(request, then);
}

/// What a person calls a color: its name in the list, or its digits.
fn color_name(color: u32) -> Text {
    let its = colors().into_iter().find(|(its, _)| *its == color);
    its.map_or_else(|| Text::data(&Picture::Color(color).word()), |(_, name)| name)
}

/// The colors to choose one of, of which `now` is chosen, and a field for
/// any other, which holds `typed`.
fn color_row<C, G>(
    now: u32,
    typed: &str,
    label: Text,
    make: impl Fn(u32) -> G + 'static,
    typing: impl Fn(String) -> G + 'static,
    entered: G,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<u32> + SetsValue<String> + Clone,
{
    let colors = colors();
    let swatches = dukui::choice(now, make)
        .of(colors.iter().map(|(color, _)| *color))
        .label(|color: &u32| color_name(*color))
        .drawn(|color| {
            let face = dukui::style::Color::hex(&format!("#{color:06x}"));
            Sample::Swatch(face).drawn(color_name(*color), *color == now)
        })
        .accessible_name(label);
    let field = text_field(typed, typing)
        .placeholder(t!("color-placeholder"))
        .on_submit(entered)
        .width(Length::Fixed(100.0));
    row![swatches, field].spacing(12.0).align(Align::Center)
}

/// The six pictures of the system's, by their names.
fn six() -> [(&'static str, Text); 6] {
    [
        ("twilight", t!("picture-twilight")),
        ("daybreak", t!("picture-daybreak")),
        ("aurora", t!("picture-aurora")),
        ("ember", t!("picture-ember")),
        ("ridgeline", t!("picture-ridgeline")),
        ("tide", t!("picture-tide")),
    ]
}

/// What is done with the pictures.
#[derive(Clone, Debug, PartialEq)]
enum PictureCommand {
    Choose(String),
    File,
    Chosen(Option<FileRef>),
    Colors,
    Color(u32),
    Typed(String),
    Entered,
    /// The settings changed.
    Look,
}

impl Commands for PictureCommand {
    fn id(&self) -> &'static str {
        match self {
            PictureCommand::Choose(_) => "wallpaper.choose",
            PictureCommand::File => "wallpaper.file",
            PictureCommand::Chosen(_) => "wallpaper.chosen",
            PictureCommand::Colors => "wallpaper.colors",
            PictureCommand::Color(_) => "wallpaper.color",
            PictureCommand::Typed(_) => "wallpaper.typed",
            PictureCommand::Entered => "wallpaper.entered",
            PictureCommand::Look => "wallpaper.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PictureCommand::Chosen(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            PictureCommand::Choose(_) => Some(t!("picture")),
            PictureCommand::Color(_) => Some(t!("ground-colors")),
            PictureCommand::File => Some(t!("choose-picture")),
            PictureCommand::Colors => Some(t!("choose-color")),
            PictureCommand::Typed(_) => Some(t!("color-code")),
            _ => None,
        }
    }
}

impl SetsValue<String> for PictureCommand {
    fn with_value(self, value: String) -> PictureCommand {
        match self {
            PictureCommand::Choose(_) => PictureCommand::Choose(value),
            PictureCommand::Typed(_) => PictureCommand::Typed(value),
            other => other,
        }
    }
}

impl SetsValue<u32> for PictureCommand {
    fn with_value(self, value: u32) -> PictureCommand {
        match self {
            PictureCommand::Color(_) => PictureCommand::Color(value),
            other => other,
        }
    }
}

/// The pictures to choose one of, the person's own, and a color.
struct Pictures {
    store: Shared<Store>,
    colors: bool,
    typed: String,
    /// Whether the last choice ended the slide show, which the row says
    /// until there is one again.
    ended: bool,
    /// The last picture of the person's own that was chosen over here. Its
    /// tile stays, so that an arrow key that passes it does not lose it.
    own: Option<PathBuf>,
}

impl Pictures {
    fn new(store: Shared<Store>) -> Pictures {
        Pictures { store, colors: false, typed: String::new(), ended: false, own: None }
    }

    /// The picture called `name` with its name under it, lit if it is the
    /// `chosen` one.
    fn tile(chosen: bool, name: Text, path: &str) -> Element<PictureCommand> {
        let drawn = image::decorative(ImageSource::file(&FileRef::at(path)))
            .fit(dukui::Fit::Cover)
            .width(Length::Fixed(TILE.0))
            .height(Length::Fixed(TILE.1));
        let its = col![drawn, text(name).caption()].spacing(4.0);
        card(Ground::Lit(chosen).under(its)).into_element()
    }

    /// The system's pictures and the person's own, as one choice.
    fn tiles(&self) -> Element<PictureCommand> {
        let folder = self.store.get().computer().wallpapers.clone();
        let system = six().map(|(word, name)| {
            let path = folder.join(format!("{word}.svg"));
            (word.to_owned(), name, path.to_string_lossy().into_owned())
        });
        let now = self.store.get().desktop().wallpaper.picture.clone();
        let file = match &now {
            Picture::File(path) => Some(path),
            _ => self.own.as_ref(),
        };
        let own = file.map(|path| {
            let path = path.to_string_lossy().into_owned();
            (path.clone(), t!("your-picture"), path)
        });
        let pictures: Vec<_> = system.into_iter().chain(own).collect();
        let now = now.word();
        let its = |word: &String| pictures.iter().find(|(its, ..)| its == word);
        let words =
            |word: &String| its(word).map_or_else(|| Text::data(word), |(_, name, _)| name.clone());
        dukui::choice(now.clone(), PictureCommand::Choose)
            .of(pictures.iter().map(|(word, ..)| word.clone()))
            .label(words)
            .drawn(|word| match its(word) {
                Some((_, name, path)) => Self::tile(*word == now, name.clone(), path),
                None => Element::empty(),
            })
            .into_element()
    }

    fn color_row(&self) -> Element<PictureCommand> {
        // No color of the list is this, so none is chosen under a picture.
        let now = match self.store.get().desktop().wallpaper.picture {
            Picture::Color(color) => color,
            _ => u32::MAX,
        };
        color_row(
            now,
            &self.typed,
            t!("ground-colors"),
            PictureCommand::Color,
            PictureCommand::Typed,
            PictureCommand::Entered,
        )
    }

    /// Makes `picture` the wallpaper. A slide show that does not have it
    /// ends, as it would show another over it, and the page says so.
    fn choose(&mut self, picture: &Picture, cx: &mut Cx<Pictures>) {
        let store = self.store.get();
        let wallpaper = &store.desktop().wallpaper;
        let folder = wallpaper.slide_folder.as_deref();
        let ends = wallpaper.slide_minutes > 0
            && !store.is_fixed(MINUTES)
            && !pictures::in_set(folder, &store.computer().wallpapers, picture);
        if let Picture::File(before) = &wallpaper.picture {
            self.own = Some(before.clone());
        }
        drop(store);
        let word = json!(picture.word());
        if !ends {
            cx.send(&self.store, set(PICTURE, word));
            return;
        }
        self.ended = true;
        cx.announce(t!("slide-ended"));
        let both = vec![(PICTURE, put(word)), (MINUTES, put(json!(0)))];
        cx.send(&self.store, StoreCommand::EditAll(both));
    }
}

impl Component for Pictures {
    type Command = PictureCommand;

    fn view(&self) -> Element<PictureCommand> {
        let tiles = self.tiles();
        let buttons =
            wrap([button(PictureCommand::File), button(PictureCommand::Colors)]).spacing(8.0);
        let still = self.store.get().desktop().wallpaper.slide_minutes == 0;
        let ended = (self.ended && still).then(|| text(t!("slide-ended")).caption());
        col![tiles, buttons, self.colors.then(|| self.color_row()), ended].spacing(10.0)
    }

    fn subscriptions(&self) -> Subscriptions<PictureCommand> {
        subscriptions![changes(&self.store, PictureCommand::Look)]
    }

    fn command_state(&self, _: &PictureCommand) -> CommandState {
        if self.store.get().is_fixed(PICTURE) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: PictureCommand, cx: &mut Cx<Pictures>) {
        let picture = match command {
            PictureCommand::Choose(word) if word.starts_with('/') => {
                Some(Picture::File(PathBuf::from(word)))
            }
            PictureCommand::Choose(word) => {
                Some(color_of(&word).map_or(Picture::Named(word), Picture::Color))
            }
            PictureCommand::Color(color) => Some(Picture::Color(color)),
            PictureCommand::File => {
                ask_for_picture(cx, PictureCommand::Chosen);
                None
            }
            PictureCommand::Chosen(file) => file.and_then(|file| {
                let path = path_of(&file);
                if path.is_none() {
                    cx.show_note(t!("picture-unnamed"));
                }
                path.map(|path| Picture::File(PathBuf::from(path)))
            }),
            PictureCommand::Colors => {
                self.colors = !self.colors;
                None
            }
            PictureCommand::Typed(typed) => {
                self.typed = typed.chars().take(7).collect();
                None
            }
            PictureCommand::Entered => {
                let color = color_of(&self.typed);
                if color.is_none() {
                    cx.show_note(t!("color-wrong"));
                }
                color.map(Picture::Color)
            }
            PictureCommand::Look => {
                self.ended &= self.store.get().desktop().wallpaper.slide_minutes == 0;
                None
            }
        };
        if let Some(picture) = picture {
            self.choose(&picture, cx);
        }
    }
}

/// What is done with the screens' own pictures.
#[derive(Clone, Debug, PartialEq)]
enum ScreensCommand {
    Found(Vec<Screen>),
    Heard(SystemEvent),
    Span(bool),
    /// A screen's key, the box's words and the picture.
    Own(String, Text, String),
    /// The picture asked for a screen, by its key, was chosen or not.
    Chosen(String, Option<FileRef>),
    Color(String, u32),
    Typed(String, String),
    Entered(String),
}

impl Commands for ScreensCommand {
    fn id(&self) -> &'static str {
        match self {
            ScreensCommand::Found(_) => "wallpaper.screens-found",
            ScreensCommand::Heard(_) => "wallpaper.screens-heard",
            ScreensCommand::Span(_) => "wallpaper.span",
            ScreensCommand::Own(..) => "wallpaper.screen",
            ScreensCommand::Chosen(..) => "wallpaper.screen-chosen",
            ScreensCommand::Color(..) => "wallpaper.screen-color",
            ScreensCommand::Typed(..) => "wallpaper.screen-typed",
            ScreensCommand::Entered(_) => "wallpaper.screen-entered",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ScreensCommand::Found(_) | ScreensCommand::Heard(_) | ScreensCommand::Chosen(..) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ScreensCommand::Span(_) => Some(t!("span")),
            ScreensCommand::Own(_, label, _) => Some(label.clone()),
            ScreensCommand::Color(..) => Some(t!("ground-colors")),
            ScreensCommand::Typed(..) => Some(t!("color-code")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for ScreensCommand {
    fn with_value(self, value: bool) -> ScreensCommand {
        match self {
            ScreensCommand::Span(_) => ScreensCommand::Span(value),
            other => other,
        }
    }
}

impl SetsValue<String> for ScreensCommand {
    fn with_value(self, value: String) -> ScreensCommand {
        match self {
            ScreensCommand::Own(screen, label, _) => ScreensCommand::Own(screen, label, value),
            ScreensCommand::Typed(screen, _) => ScreensCommand::Typed(screen, value),
            other => other,
        }
    }
}

impl SetsValue<u32> for ScreensCommand {
    fn with_value(self, value: u32) -> ScreensCommand {
        match self {
            ScreensCommand::Color(screen, _) => ScreensCommand::Color(screen, value),
            other => other,
        }
    }
}

/// One picture across all screens, and each screen's own. Neither is there
/// with one screen.
struct Screens {
    store: Shared<Store>,
    screens: Vec<Screen>,
    /// The key of the screen whose colors show, and what is typed there.
    coloring: Option<String>,
    typed: String,
}

/// The word for a screen that shows what all show.
const AS_ALL: &str = "";

/// The words of the lines that ask for a picture and for a color, which no
/// picture's word is.
const ASK_PICTURE: &str = "?picture";
const ASK_COLOR: &str = "?color";

/// `screens`, the key's value, with `picture` as the own one of `screen`, or
/// none.
fn with_own(mut screens: Value, screen: &str, picture: &str) -> Value {
    if !screens.is_object() {
        screens = json!({});
    }
    if picture != AS_ALL {
        screens[screen]["picture"] = picture.into();
    } else if let Some(its) = screens.get_mut(screen).and_then(Value::as_object_mut) {
        its.remove("picture");
    }
    screens
}

impl Screens {
    fn new(store: Shared<Store>) -> Screens {
        Screens { store, screens: Vec::new(), coloring: None, typed: String::new() }
    }

    fn own(&self, screen: &Screen, at: usize) -> Element<ScreensCommand> {
        let wallpaper = self.store.get().desktop().wallpaper.clone();
        let own = wallpaper.screens.get(&screen.key).and_then(|own| own.picture.as_ref());
        let value = own.map_or_else(String::new, Picture::word);
        // The lines that ask stand over the pictures: the list shows its
        // first lines, and a person does not look below them for another
        // kind.
        let mut of = [AS_ALL, ASK_PICTURE, ASK_COLOR].map(str::to_owned).to_vec();
        of.extend(six().map(|(word, _)| word.to_owned()));
        if !of.contains(&value) {
            of.push(value.clone());
        }
        let label = match &screen.monitor {
            Some(monitor) => t!("screen-named", number = at + 1, monitor = Text::data(monitor)),
            None => t!("screen-number", number = at + 1),
        };
        let words = |word: &String| {
            if let Some((_, name)) = six().into_iter().find(|(its, _)| its == word) {
                return name;
            }
            match word.as_str() {
                AS_ALL => t!("as-all"),
                ASK_PICTURE => t!("screen-picture"),
                ASK_COLOR => t!("screen-color"),
                word => match (color_of(word), Path::new(word).file_name()) {
                    (Some(color), _) => color_name(color),
                    (None, Some(file)) => Text::data(&file.to_string_lossy()),
                    (None, None) => Text::data(word),
                },
            }
        };
        let key = screen.key.clone();
        let its = label.clone();
        let make = move |word| ScreensCommand::Own(key.clone(), its.clone(), word);
        let pick = dukui::choice(value, make)
            .of(of)
            .label(words)
            .combo()
            .accessible_name(label.clone())
            .width(Length::Fixed(240.0));
        let row = row![text(label.clone()).width(Length::Fixed(190.0)), pick]
            .spacing(12.0)
            .align(Align::Center);
        if self.coloring.as_ref() != Some(&screen.key) {
            return row;
        }
        let now = match own {
            Some(Picture::Color(color)) => *color,
            _ => u32::MAX,
        };
        let [to_color, to_type] = [screen.key.clone(), screen.key.clone()];
        let colors = color_row(
            now,
            &self.typed,
            t!("screen-color-of", screen = label),
            move |color| ScreensCommand::Color(to_color.clone(), color),
            move |typed| ScreensCommand::Typed(to_type.clone(), typed),
            ScreensCommand::Entered(screen.key.clone()),
        );
        let under = Element::empty().width(Length::Fixed(190.0));
        col![row, row![under, colors].spacing(12.0)].spacing(10.0)
    }

    /// Asks which screens there are.
    fn ask(&self, cx: &mut Cx<Screens>) {
        let computer = self.store.get().computer().clone();
        let work = move || host::screens(&computer).unwrap_or_default();
        // Of two answers the later one holds, whichever comes first.
        cx.spawn_blocking(work, ScreensCommand::Found).latest("screens");
    }

    /// Gives the screen `screen` the picture `word`, or none of its own.
    fn give(&self, screen: String, word: String, cx: &mut Cx<Screens>) {
        let edit = Edit::new(move |value| with_own(value, &screen, &word));
        cx.send(&self.store, StoreCommand::Edit(SCREENS, edit));
    }
}

impl Component for Screens {
    type Command = ScreensCommand;

    fn view(&self) -> Element<ScreensCommand> {
        if self.screens.len() < 2 {
            return Element::empty();
        }
        let span = self.store.get().desktop().wallpaper.span;
        // In the column of the other rows' controls.
        let before = Element::empty().width(Length::Fixed(190.0));
        let tick = row![before, toggle(span, ScreensCommand::Span)].spacing(12.0);
        let own = self.screens.iter().enumerate().filter(|_| !span);
        let own = own.map(|(at, screen)| self.own(screen, at));
        col(std::iter::once(tick.into_element()).chain(own)).spacing(10.0)
    }

    fn start(&self, cx: &mut Cx<Screens>) {
        self.ask(cx);
    }

    fn subscriptions(&self) -> Subscriptions<ScreensCommand> {
        subscriptions![system::events(ScreensCommand::Heard)]
    }

    fn command_state(&self, command: &ScreensCommand) -> CommandState {
        let key = match command {
            ScreensCommand::Span(_) => SPAN,
            _ => SCREENS,
        };
        if self.store.get().is_fixed(key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: ScreensCommand, cx: &mut Cx<Screens>) {
        match command {
            ScreensCommand::Found(screens) => self.screens = screens,
            ScreensCommand::Heard(SystemEvent::Returned | SystemEvent::ScreensChanged) => {
                self.ask(cx);
            }
            ScreensCommand::Heard(_) => {}
            ScreensCommand::Span(span) => {
                cx.send(&self.store, set(SPAN, json!(span)));
            }
            ScreensCommand::Own(screen, _, picture) if picture == ASK_PICTURE => {
                ask_for_picture(cx, |file| ScreensCommand::Chosen(screen, file));
            }
            ScreensCommand::Own(screen, _, picture) if picture == ASK_COLOR => {
                self.coloring = Some(screen);
                self.typed.clear();
            }
            ScreensCommand::Own(screen, _, picture) => {
                self.coloring = None;
                self.give(screen, picture, cx);
            }
            ScreensCommand::Chosen(screen, Some(file)) => match path_of(&file) {
                Some(path) => {
                    self.coloring = None;
                    self.give(screen, path, cx);
                }
                None => {
                    cx.show_note(t!("picture-unnamed"));
                }
            },
            ScreensCommand::Chosen(_, None) => {}
            ScreensCommand::Color(screen, color) => {
                self.give(screen, Picture::Color(color).word(), cx);
            }
            ScreensCommand::Typed(_, typed) => self.typed = typed.chars().take(7).collect(),
            ScreensCommand::Entered(screen) => match color_of(&self.typed) {
                Some(color) => self.give(screen, Picture::Color(color).word(), cx),
                None => {
                    cx.show_note(t!("color-wrong"));
                }
            },
        }
    }
}

/// What is done with the slide show.
#[derive(Clone, Debug, PartialEq)]
enum SlideCommand {
    Every(String),
    From(String),
    Folder(Option<FileRef>),
    /// The settings changed.
    Look,
    /// The folder was read: whether it has a picture, or none if it is not
    /// read.
    Looked(PathBuf, Option<bool>),
}

impl Commands for SlideCommand {
    fn id(&self) -> &'static str {
        match self {
            SlideCommand::Every(_) => "wallpaper.every",
            SlideCommand::From(_) => "wallpaper.from",
            SlideCommand::Folder(_) => "wallpaper.folder",
            SlideCommand::Look => "wallpaper.slide-look",
            SlideCommand::Looked(..) => "wallpaper.looked",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SlideCommand::Folder(_) | SlideCommand::Looked(..) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            SlideCommand::Every(_) => Some(t!("slide-every")),
            SlideCommand::From(_) => Some(t!("slide-from")),
            _ => None,
        }
    }
}

impl SetsValue<String> for SlideCommand {
    fn with_value(self, value: String) -> SlideCommand {
        match self {
            SlideCommand::Every(_) => SlideCommand::Every(value),
            SlideCommand::From(_) => SlideCommand::From(value),
            other => other,
        }
    }
}

/// How often the picture changes, and where the pictures are from.
struct SlideShow {
    store: Shared<Store>,
    /// What is wrong with the folder, by the last look at it.
    wrong: Option<(PathBuf, Text)>,
}

/// What a time of `minutes` is called.
fn every(minutes: u32) -> Text {
    match minutes {
        0 => t!("slide-off"),
        1440 => t!("slide-day"),
        minutes if minutes % 60 == 0 => t!("slide-hours", hours = minutes / 60),
        minutes => t!("slide-minutes", minutes = minutes),
    }
}

impl SlideShow {
    fn new(store: Shared<Store>) -> SlideShow {
        SlideShow { store, wrong: None }
    }

    /// The folder of the slide show, while there is one.
    fn folder(&self) -> Option<PathBuf> {
        let store = self.store.get();
        let wallpaper = &store.desktop().wallpaper;
        wallpaper.slide_folder.clone().filter(|_| wallpaper.slide_minutes > 0)
    }

    /// Has the folder be read, off the window's thread: it may be large, or
    /// on a disk that is slow.
    fn look(&mut self, cx: &mut Cx<SlideShow>) {
        let Some(folder) = self.folder() else {
            self.wrong = None;
            return;
        };
        let work = move || {
            let holds = pictures::holds_one(&folder).ok();
            (folder, holds)
        };
        cx.spawn_blocking(work, |(folder, holds)| SlideCommand::Looked(folder, holds));
    }
}

impl Component for SlideShow {
    type Command = SlideCommand;

    fn view(&self) -> Element<SlideCommand> {
        let wallpaper = self.store.get().desktop().wallpaper.clone();
        let minutes = wallpaper.slide_minutes;
        let mut times = TIMES.to_vec();
        if !times.contains(&minutes) {
            times.push(minutes);
            times.sort_unstable();
        }
        let how_often = dukui::choice(minutes.to_string(), SlideCommand::Every)
            .of(times.into_iter().map(|time| time.to_string()))
            .label(|time: &String| every(time.parse().unwrap_or(0)))
            .combo()
            .accessible_name(t!("slide-every"))
            .width(Length::Fixed(240.0));
        let folder = wallpaper.slide_folder;
        let from = if folder.is_some() { "folder" } else { "system" };
        let wrong = self.wrong.as_ref().filter(|(of, _)| Some(of) == folder.as_ref());
        let wrong = wrong.map(|(_, why)| text(why.clone()).caption().into_element());
        let named = folder.map(|folder| folder.display().to_string());
        let mut of = vec!["system".to_owned(), "folder".to_owned()];
        // The box sends nothing for the line that it holds, so another folder
        // has a line of its own.
        of.extend(named.is_some().then(|| "another".to_owned()));
        let source = dukui::choice(from.to_owned(), SlideCommand::From)
            .of(of)
            .label(move |word: &String| match (word.as_str(), &named) {
                ("system", _) => t!("slide-system"),
                ("another", _) => t!("slide-another"),
                (_, Some(folder)) => Text::data(folder),
                (_, None) => t!("slide-folder"),
            })
            .combo()
            .accessible_name(t!("slide-from"))
            .width(Length::Fixed(240.0));
        let labeled = |label: Text, control: Element<SlideCommand>| {
            row![text(label).width(Length::Fixed(190.0)), control]
                .spacing(12.0)
                .align(Align::Center)
        };
        let source = (minutes > 0).then(|| labeled(t!("slide-from"), source.into_element()));
        let wrong = wrong.filter(|_| minutes > 0).map(|why| labeled(Text::verbatim(""), why));
        col![labeled(t!("slide-every"), how_often.into_element()), source, wrong].spacing(10.0)
    }

    fn subscriptions(&self) -> Subscriptions<SlideCommand> {
        subscriptions![changes(&self.store, SlideCommand::Look)]
    }

    fn start(&self, cx: &mut Cx<SlideShow>) {
        cx.run_next(SlideCommand::Look);
    }

    fn command_state(&self, command: &SlideCommand) -> CommandState {
        let key = match command {
            SlideCommand::Every(_) => MINUTES,
            SlideCommand::From(_) => FOLDER,
            _ => return CommandState::available(),
        };
        if self.store.get().is_fixed(key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: SlideCommand, cx: &mut Cx<SlideShow>) {
        match command {
            SlideCommand::Every(minutes) => {
                let minutes = minutes.parse::<u32>().unwrap_or(0);
                cx.send(&self.store, set(MINUTES, json!(minutes)));
            }
            SlideCommand::From(from) if from != "system" => {
                let request = FolderRequest::new().title(t!("slide-folder-title"));
                cx.choose_folder(request, SlideCommand::Folder);
            }
            SlideCommand::From(_) => {
                cx.send(&self.store, set(FOLDER, Value::Null));
            }
            SlideCommand::Folder(Some(folder)) => match path_of(&folder) {
                Some(path) => {
                    cx.send(&self.store, set(FOLDER, json!(path)));
                }
                None => {
                    cx.show_note(t!("slide-unnamed"));
                }
            },
            SlideCommand::Folder(None) => {}
            SlideCommand::Look => self.look(cx),
            SlideCommand::Looked(folder, holds) => {
                // A look at a folder that is no longer chosen says nothing.
                if self.folder().as_ref() != Some(&folder) {
                    return;
                }
                let why = match holds {
                    Some(true) => None,
                    Some(false) => Some(t!("slide-empty")),
                    None => Some(t!("slide-unread")),
                };
                let had = self.wrong.take().map(|(_, why)| why);
                if let Some(why) = &why
                    && had.as_ref() != Some(why)
                {
                    cx.announce(why.clone());
                }
                self.wrong = why.map(|why| (folder, why));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_written_as_six_digits_after_a_hash() {
        assert_eq!(color_of(" #1b3A5c "), Some(0x1b_3a5c));
        for wrong in ["1b3a5c", "#1b3a5", "#1b3a5cc", "#+b3a5c", "blue", ""] {
            assert_eq!(color_of(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_screen_s_own_picture_is_set_and_taken_out_and_the_rest_stays() {
        let had = json!({"a/1": {"fit": "tile", "desktops": {"2": "tide"}}});
        let with = with_own(had, "a/1", "ember");
        let all = json!({"fit": "tile", "desktops": {"2": "tide"}, "picture": "ember"});
        assert_eq!(with["a/1"], all);
        assert!(with_own(with, "a/1", AS_ALL)["a/1"].get("picture").is_none());
        assert_eq!(with_own(Value::Null, "a/2", "tide"), json!({"a/2": {"picture": "tide"}}));
    }
}
