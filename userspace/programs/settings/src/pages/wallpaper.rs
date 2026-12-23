// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wallpaper: the picture behind the windows, how it fits, what each
//! screen has of its own, and the slide show (desktop.json(5)).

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
        ticks([(Desktop("wallpaper.match_theme"), t!("match-theme"))]),
        own("screens", [SPAN, SCREENS], Screens::new).words(t!("screens-words")),
        heading(t!("slide-show")),
        own("slides", [MINUTES, FOLDER], SlideShow::new)
            .words(t!("slide-show"))
            .words(t!("slide-words")),
    ]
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

fn set(key: Key, value: Value) -> StoreCommand {
    StoreCommand::Edit(key, Edit::new(move |_| value.clone()))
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
}

impl Pictures {
    fn new(store: Shared<Store>) -> Pictures {
        Pictures { store, colors: false, typed: String::new() }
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
        let own = match &now {
            Picture::File(path) => {
                let path = path.to_string_lossy().into_owned();
                Some((path.clone(), t!("your-picture"), path))
            }
            _ => None,
        };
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
        let colors = colors();
        let words = |color: &u32| {
            let its = colors.iter().find(|(its, _)| its == color);
            its.map_or_else(|| Text::verbatim(""), |(_, name)| name.clone())
        };
        let swatches = dukui::choice(now, PictureCommand::Color)
            .of(colors.iter().map(|(color, _)| *color))
            .label(words)
            .drawn(|color| {
                let face = dukui::style::Color::hex(&format!("#{color:06x}"));
                Sample::Swatch(face).drawn(words(color), *color == now)
            });
        let field = text_field(&self.typed, PictureCommand::Typed)
            .placeholder(t!("color-placeholder"))
            .on_submit(PictureCommand::Entered)
            .width(Length::Fixed(100.0));
        row![swatches, field].spacing(12.0).align(Align::Center)
    }
}

impl Component for Pictures {
    type Command = PictureCommand;

    fn view(&self) -> Element<PictureCommand> {
        let tiles = self.tiles();
        let buttons =
            wrap([button(PictureCommand::File), button(PictureCommand::Colors)]).spacing(8.0);
        col![tiles, buttons, self.colors.then(|| self.color_row())].spacing(10.0)
    }

    fn command_state(&self, _: &PictureCommand) -> CommandState {
        if self.store.get().is_fixed(PICTURE) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: PictureCommand, cx: &mut Cx<Pictures>) {
        let picture = match command {
            PictureCommand::Choose(word) => Some(word),
            PictureCommand::Color(color) => Some(Picture::Color(color).word()),
            PictureCommand::File => {
                let request =
                    FileRequest::open().title(t!("choose-picture-title")).kinds([FileKind::Image]);
                cx.choose_file(request, PictureCommand::Chosen);
                None
            }
            PictureCommand::Chosen(file) => file.and_then(|file| {
                let path = FileRef::at("/").path_of(&file);
                if path.is_none() {
                    cx.show_note(t!("picture-unnamed"));
                }
                path.map(|path| format!("/{path}"))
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
                color.map(|color| Picture::Color(color).word())
            }
        };
        if let Some(word) = picture {
            cx.send(&self.store, set(PICTURE, json!(word)));
        }
    }
}

/// What is done with the screens' own pictures.
#[derive(Clone, Debug, PartialEq)]
enum ScreensCommand {
    Found(Vec<Screen>),
    Span(bool),
    /// A screen's key, the box's words and the picture.
    Own(String, Text, String),
}

impl Commands for ScreensCommand {
    fn id(&self) -> &'static str {
        match self {
            ScreensCommand::Found(_) => "wallpaper.screens-found",
            ScreensCommand::Span(_) => "wallpaper.span",
            ScreensCommand::Own(..) => "wallpaper.screen",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ScreensCommand::Found(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ScreensCommand::Span(_) => Some(t!("span")),
            ScreensCommand::Own(_, label, _) => Some(label.clone()),
            ScreensCommand::Found(_) => None,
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
            other => other,
        }
    }
}

/// One picture across all screens, and each screen's own. Neither is there
/// with one screen.
struct Screens {
    store: Shared<Store>,
    screens: Vec<Screen>,
}

/// The word for a screen that shows what all show.
const AS_ALL: &str = "";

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
        Screens { store, screens: Vec::new() }
    }

    fn own(&self, screen: &Screen, at: usize) -> Element<ScreensCommand> {
        let wallpaper = self.store.get().desktop().wallpaper.clone();
        let own = wallpaper.screens.get(&screen.key).and_then(|own| own.picture.as_ref());
        let value = own.map_or_else(String::new, Picture::word);
        let mut of = vec![AS_ALL.to_owned()];
        of.extend(six().map(|(word, _)| word.to_owned()));
        if !of.contains(&value) {
            of.push(value.clone());
        }
        let label = match &screen.monitor {
            Some(monitor) => t!("screen-named", number = at + 1, monitor = Text::data(monitor)),
            None => t!("screen-number", number = at + 1),
        };
        let words = |word: &String| {
            let system = six().into_iter().find(|(its, _)| its == word);
            match system {
                Some((_, name)) => name,
                None if word == AS_ALL => t!("as-all"),
                None => Text::data(word),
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
        row![text(label).width(Length::Fixed(190.0)), pick].spacing(12.0).align(Align::Center)
    }
}

impl Component for Screens {
    type Command = ScreensCommand;

    fn view(&self) -> Element<ScreensCommand> {
        if self.screens.len() < 2 {
            return Element::empty();
        }
        let span = self.store.get().desktop().wallpaper.span;
        let tick = toggle(span, ScreensCommand::Span);
        let own = self.screens.iter().enumerate().filter(|_| !span);
        let own = own.map(|(at, screen)| self.own(screen, at));
        col(std::iter::once(tick.into_element()).chain(own)).spacing(10.0)
    }

    fn start(&self, cx: &mut Cx<Screens>) {
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(move || host::screens(&computer), ScreensCommand::Found);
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
            ScreensCommand::Span(span) => {
                cx.send(&self.store, set(SPAN, json!(span)));
            }
            ScreensCommand::Own(screen, _, picture) => {
                let edit = Edit::new(move |value| with_own(value, &screen, &picture));
                cx.send(&self.store, StoreCommand::Edit(SCREENS, edit));
            }
        }
    }
}

/// What is done with the slide show.
#[derive(Clone, Debug, PartialEq)]
enum SlideCommand {
    Every(String),
    From(String),
    Folder(Option<FileRef>),
}

impl Commands for SlideCommand {
    fn id(&self) -> &'static str {
        match self {
            SlideCommand::Every(_) => "wallpaper.every",
            SlideCommand::From(_) => "wallpaper.from",
            SlideCommand::Folder(_) => "wallpaper.folder",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SlideCommand::Folder(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            SlideCommand::Every(_) => Some(t!("slide-every")),
            SlideCommand::From(_) => Some(t!("slide-from")),
            SlideCommand::Folder(_) => None,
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
        SlideShow { store }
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
        let named = folder.map(|folder| folder.display().to_string());
        let source = dukui::choice(from.to_owned(), SlideCommand::From)
            .of(["system".to_owned(), "folder".to_owned()])
            .label(move |word: &String| match (word.as_str(), &named) {
                ("system", _) => t!("slide-system"),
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
        col![labeled(t!("slide-every"), how_often.into_element()), source].spacing(10.0)
    }

    fn command_state(&self, command: &SlideCommand) -> CommandState {
        let key = match command {
            SlideCommand::Every(_) => MINUTES,
            _ => FOLDER,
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
            SlideCommand::From(from) if from == "folder" => {
                let request = FolderRequest::new().title(t!("slide-folder-title"));
                cx.choose_folder(request, SlideCommand::Folder);
            }
            SlideCommand::From(_) => {
                cx.send(&self.store, set(FOLDER, Value::Null));
            }
            SlideCommand::Folder(folder) => {
                let path = folder.and_then(|folder| FileRef::at("/").path_of(&folder));
                if let Some(path) = path {
                    cx.send(&self.store, set(FOLDER, json!(format!("/{path}"))));
                }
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
