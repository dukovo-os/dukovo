// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd draws its own things with (windowd(1), LOOKS): the
//! theme the person's settings name, in the scheme and the window
//! color they chose, and the letters of the fonts it names. The
//! tokens of the theme's `app` tables, resolved for the scheme, are
//! part of it: they are what every program is told it looks like
//! ([`crate::appearance`], ADR 1024).
//!
//! A theme is a file (windowd-theme(5), ADR 0870). The one called
//! `dukovo` is built in. A file of the name the settings give, the
//! person's own before the system's, is laid over it key by key: a
//! file of three keys changes three things. What a file has wrong is
//! said by the file's name and the key's, and the built-in value
//! stays, as a settings file's does (ADR 0722).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{fs, io};

use dukui_tokens::Resolved;
use window_frame::Theme;
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::{self, Chosen, Scheme, Size, Source};

use crate::settings::{BUILT_IN, Looks};

/// Where the system's themes are.
const SYSTEM_THEMES: &str = "/system/resources/themes";

/// Where a person's own themes are, below their home folder.
const PERSONAL_THEMES: &str = ".config/windowd/themes";

/// Where the system's sets of pointers are.
const SYSTEM_POINTERS: &str = "/system/resources/pointers";

/// Where a person's own sets of pointers are, below their home folder.
const PERSONAL_POINTERS: &str = ".config/windowd/pointers";

/// The file [`Places::fonts_tried`] names, below the person's home folder.
/// It is in the folder of windowd's that an app with all of the person's files
/// only reads, so no app takes the letters of a script away.
const FONTS_TRIED: &str = ".local/state/windowd/fonts-tried";

/// Where themes, pointers and fonts are read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// The folders a theme's file is looked for in, in their order.
    pub themes: Vec<PathBuf>,
    /// The folders a set of pointers' folder is looked for in, in
    /// their order.
    pub pointers: Vec<PathBuf>,
    /// The folders of the fonts, in the order they are taken: the
    /// image's, then those of bundles.
    pub fonts: Vec<PathBuf>,
    /// The file that says whether windowd lived through drawing with those of
    /// bundles ([`window_frame::letters::tried`]), if one is kept.
    pub fonts_tried: Option<PathBuf>,
}

impl Places {
    /// The places of the system that runs: the person's themes, if the
    /// environment says where their home folder is, then the system's.
    pub fn installed() -> Places {
        let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
        let within = |personal: &str, system: &str| -> Vec<PathBuf> {
            let personal = home.as_ref().map(|home| Path::new(home).join(personal));
            personal.into_iter().chain([PathBuf::from(system)]).collect()
        };
        Places {
            themes: within(PERSONAL_THEMES, SYSTEM_THEMES),
            pointers: within(PERSONAL_POINTERS, SYSTEM_POINTERS),
            fonts: font_index::folders::folders(),
            fonts_tried: home.as_ref().map(|home| Path::new(home).join(FONTS_TRIED)),
        }
    }
}

/// The theme as the settings have it, and the letters the words of
/// frames, panels and banners are written in.
#[derive(Clone, Debug)]
pub struct Dress {
    /// Which of the theme's schemes the sizes and colours are of.
    pub scheme: Scheme,
    /// The sizes and the colours.
    pub theme: Theme,
    /// The letters.
    pub letters: Rc<dyn Letters>,
    /// What every program draws with, resolved for the scheme.
    pub tokens: Rc<Resolved>,
    /// What the person chose of the window color: the name they gave
    /// it, or the theme's for the color it was designed in.
    pub color_name: String,
    /// The window color as it is drawn with, its intensity, and
    /// whether the frames are of glass.
    pub chosen: Chosen,
    /// How large the bars, the menus and the words are.
    pub size: Size,
    /// The fonts the letters were asked of: no family for the
    /// consoles' letters that stand in before any were.
    named: theme::Fonts,
}

impl Default for Dress {
    /// The theme that is built in, as it is designed, with the
    /// consoles' letters.
    fn default() -> Dress {
        Dress {
            scheme: Scheme::Dark,
            theme: Theme::basic(),
            letters: Rc::new(Fixed::new()),
            tokens: Rc::new(Resolved::built_in().clone()),
            color_name: Source::built_in().designed_name(),
            chosen: Source::built_in().first(),
            size: Size::Normal,
            named: theme::Fonts { family: String::new(), fallback: Vec::new() },
        }
    }
}

impl PartialEq for Dress {
    /// Whether the two draw the same: the same theme, with the very
    /// same letters.
    fn eq(&self, other: &Dress) -> bool {
        self.scheme == other.scheme
            && self.theme == other.theme
            && self.tokens == other.tokens
            && self.color_name == other.color_name
            && self.chosen == other.chosen
            && self.size == other.size
            && Rc::ptr_eq(&self.letters, &other.letters)
    }
}

/// The theme `looks` names: the built-in one, with the first file of
/// that name in `folders` laid over it. What is wrong is added to
/// `wrong`, a line for each thing.
fn source_of(looks: &Looks, folders: &[PathBuf], wrong: &mut Vec<String>) -> Source {
    let built_in = Source::built_in();
    let file = format!("{}.toml", looks.name);
    for folder in folders {
        let path = folder.join(&file);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                wrong.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let (source, refused) = built_in.laid_over(&text);
        wrong.extend(refused.into_iter().map(|refusal| match refusal.key.as_str() {
            "" => format!("{}: {}", path.display(), refusal.why),
            key => format!("{}: `{key}` is refused: {}", path.display(), refusal.why),
        }));
        return source;
    }
    if looks.name != BUILT_IN {
        let looked: Vec<String> =
            folders.iter().map(|folder| folder.join(&file).display().to_string()).collect();
        wrong.push(format!(
            "there is no theme {}: no {}; the theme is {BUILT_IN}",
            looks.name,
            looked.join(", no ")
        ));
    }
    built_in.clone()
}

impl Dress {
    /// What the desktop is drawn with as `looks`, the person's, have
    /// it, with what was wrong in the looks or in the theme's file: a
    /// line for each thing. The letters are `self`'s if the theme
    /// names the fonts they are of: fonts are read once, when they are
    /// first asked for or another family is.
    pub fn as_set(&self, looks: &Looks, places: &Places) -> (Dress, Vec<String>) {
        let mut wrong = Vec::new();
        let source = source_of(looks, &places.themes, &mut wrong);
        if let Some(name) = looks.colour.as_deref().filter(|name| source.colour(name).is_none()) {
            let names: Vec<String> = source.colours().into_keys().collect();
            wrong.push(format!(
                "`look.color` is \"{name}\", which the theme {} does not name ({}) and is not \
                 \"#RRGGBB\"",
                looks.name,
                names.join(", ")
            ));
        }
        let chosen = source.chosen(looks.scheme, looks.colour.as_deref(), looks.intensity);
        // Reduced transparency leaves no frame translucent.
        let chosen = Chosen { glass: looks.glass && !looks.opaque, ..chosen };
        let color_name = match looks.colour.as_deref().filter(|name| source.colour(name).is_some())
        {
            Some(name) => name.to_owned(),
            None => source.designed_name(),
        };
        let named = source.fonts();
        let letters = if named == self.named {
            Rc::clone(&self.letters)
        } else {
            match Fonts::load(&places.fonts, &named) {
                Ok(fonts) => match &places.fonts_tried {
                    Some(file) => Rc::new(fonts.minding(file, &places.fonts)) as Rc<dyn Letters>,
                    None => Rc::new(fonts),
                },
                Err(why) => {
                    wrong.push(format!("{why}; words are written in the consoles' letters"));
                    Rc::new(Fixed::new())
                }
            }
        };
        let theme = source.theme(chosen).sized(looks.size);
        let tokens = Rc::new(source.app_tokens(looks.scheme));
        let size = looks.size;
        let dress =
            Dress { scheme: looks.scheme, theme, letters, tokens, color_name, chosen, size, named };
        (dress, wrong)
    }
}

#[cfg(test)]
mod tests {
    use window_frame::Colour;

    use super::*;

    /// Places in a folder of the test's own, with no font in it.
    fn places(name: &str) -> (PathBuf, Places) {
        let dir = std::env::temp_dir().join(format!("windowd-look-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for folder in ["mine", "system", "fonts"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let places = Places {
            themes: vec![dir.join("mine"), dir.join("system")],
            pointers: Vec::new(),
            fonts: vec![dir.join("fonts")],
            fonts_tried: None,
        };
        (dir, places)
    }

    #[test]
    fn with_nothing_set_the_dress_is_the_built_in_theme_as_designed() {
        let (dir, places) = places("plain");
        let (dress, wrong) = Dress::default().as_set(&Looks::default(), &places);
        assert_eq!(dress.theme, Theme::basic());
        // No font is there: the consoles' letters, and a line that
        // says so, once.
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(wrong[0].contains("Noto Sans") && wrong[0].contains("consoles' letters"));
        let (again, wrong) = dress.as_set(&Looks::default(), &places);
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(again, dress);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_scheme_the_colour_and_the_intensity_are_the_persons() {
        let (dir, places) = places("chosen");
        let plain = Dress::default();
        let set = |looks: &Looks| plain.as_set(looks, &places);
        let light = Looks { scheme: Scheme::Light, ..Looks::default() };
        assert_eq!(set(&light).0.theme.ground, Colour::rgb(0xc3_cedb));
        let duke = Looks { colour: Some("duke".into()), ..Looks::default() };
        let strong = Looks { intensity: Some(85), ..duke.clone() };
        let (duke, strong) = (set(&duke).0.theme, set(&strong).0.theme);
        assert!(duke.active.fill.top.red > duke.active.fill.top.blue);
        assert_ne!(duke.active.fill, strong.active.fill);
        let own = Looks { colour: Some("#7A3FD0".into()), ..Looks::default() };
        assert_ne!(set(&own).0.theme.active.fill, Theme::basic().active.fill);
        // A colour the theme does not name is said, with its names, and
        // the frames are in the colour it is designed in.
        let mauve = Looks { colour: Some("mauve".into()), ..Looks::default() };
        let (dress, wrong) = set(&mauve);
        assert_eq!(dress.theme, Theme::basic());
        let said = wrong.iter().find(|line| line.contains("look.color")).unwrap();
        assert!(said.contains("\"mauve\"") && said.contains("twilight"), "{said}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_theme_file_is_laid_over_the_built_in_one_the_persons_before_the_systems() {
        let (dir, places) = places("files");
        let plain = Dress::default();
        let plum = Looks { name: "plum".into(), ..Looks::default() };
        // No file of the name: said, with where it was looked for.
        let (dress, wrong) = plain.as_set(&plum, &places);
        assert_eq!(dress.theme, Theme::basic());
        let said = wrong.iter().find(|line| line.contains("no theme plum")).unwrap();
        assert!(said.contains("mine/plum.toml") && said.contains("system/plum.toml"), "{said}");
        // The system's: its keys, and nothing else, change.
        fs::write(dir.join("system/plum.toml"), "bar = 40\nsparkle = 1\n").unwrap();
        let (dress, wrong) = plain.as_set(&plum, &places);
        assert_eq!(dress.theme, Theme { bar: 40, ..Theme::basic() });
        let said = wrong.iter().find(|line| line.contains("sparkle")).unwrap();
        let file = dir.join("system/plum.toml").display().to_string();
        assert!(
            said.starts_with(&format!("{file}: `sparkle` is refused: a theme has no key of that")),
            "{said}"
        );
        // The person's is found first, and the system's is not read.
        fs::write(dir.join("mine/plum.toml"), "bar = 44\n").unwrap();
        assert_eq!(plain.as_set(&plum, &places).0.theme.bar, 44);
        // A file named as the built-in theme is laid over it too.
        fs::write(dir.join("system/dukovo.toml"), "radius = 4\n").unwrap();
        assert_eq!(plain.as_set(&Looks::default(), &places).0.theme.radius, 4);
        fs::remove_dir_all(dir).unwrap();
    }
}
