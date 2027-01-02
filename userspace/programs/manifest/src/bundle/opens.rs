// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `entries.opens` and `entries.types` of a manifest (manifest.json(5),
//! ADR 0760): which files and links a bundle's apps open, and the types of
//! files it brings. Version 2 has them, and they are a preview until
//! 1.0.0.
//!
//! The checks here are those of the manifest by itself. That an app opens
//! nothing that runs, and brings no type that the system has, is checked by
//! who has the system's list of types (types(5)): `bundle check`, and
//! bundled(8), which passes over what breaks it.

use super::launchers::{LauncherId, LauncherName};
use super::*;

/// The most items `opens` has.
pub const OPENS_MAX: usize = 32;

/// The most types an item of `opens` names: a player of every song and
/// video has fewer.
pub const OPENED_MAX: usize = 128;

/// The most schemes an item of `opens` names.
pub const SCHEMES_MAX: usize = 16;

/// The most kinds of files that go along with one.
pub const RELATED_MAX: usize = 8;

/// The most types a bundle brings.
pub const TYPES_MAX: usize = 64;

/// The most endings, or other names, that a type has.
pub const ENDINGS_MAX: usize = 16;

/// The most bytes of a media type's name, twice what each half has as IANA
/// registers them, and the stroke.
pub const TYPE_MAX: usize = 127;

/// The most bytes of an ending.
pub const ENDING_MAX: usize = 32;

/// The most bytes of a scheme.
pub const SCHEME_MAX: usize = 32;

/// The groups of types whose members are alike enough for an app to open
/// them all.
pub const GROUPS: &[&str] = &["audio", "font", "image", "message", "model", "text", "video"];

/// The schemes no app opens: those that name a file or hold what a page
/// runs, and the system's own.
pub const SCHEMES_KEPT: &[&str] = &[
    "about",
    "atlas",
    "blob",
    "data",
    "dukovo",
    "file",
    "javascript",
    "manual",
    "settings",
    "skill",
    "tool",
    "ui",
    "vbscript",
];

/// What stands for the name of the file that is opened, in `related`.
pub const RELATED_NAME: &str = "NAME.";

/// The folder that the file which is opened is in, in `related`.
pub const RELATED_FOLDER: &str = ".";

text!(
    /// A media type, such as `image/png`.
    MediaType,
    "A media type in lowercase, such as image/png",
    @pattern "^[a-z0-9][a-z0-9.+_-]*/[a-z0-9][a-z0-9.+_-]*$",
    check_type
);

text!(
    /// A media type, or a group of them such as `image/*`.
    Opened,
    "A media type in lowercase, or a group such as image/*",
    @pattern "^([a-z0-9][a-z0-9.+_-]*/[a-z0-9][a-z0-9.+_-]*|(audio|font|image|message|model|text|video)/\\*)$",
    check_opened
);

text!(
    /// The scheme of links, such as `mailto`.
    Scheme,
    "The scheme of links in lowercase, without the colon, such as mailto",
    @pattern "^[a-z][a-z0-9.+-]{0,31}$",
    check_scheme
);

text!(
    /// The ending of files' names, such as `srt`.
    Ending,
    "The ending of files' names in lowercase, without the first dot, such as srt",
    @pattern "^[a-z0-9+_#-]+(\\.[a-z0-9+_#-]+)*$",
    check_ending
);

text!(
    /// What goes along with a file: `NAME.srt`, or `.` for its folder.
    Related,
    "NAME.srt for the file beside it with that ending, or . for the folder it is in",
    @pattern "^(NAME(\\.[a-z0-9+_#-]+)+|\\.)$",
    check_related
);

/// Checks a media type.
///
/// # Errors
///
/// When `name` is none, saying what one is.
pub fn check_type(name: &str) -> Result<(), String> {
    let is_part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'+' | b'-' | b'_')
            })
    };
    let fits = name.len() <= TYPE_MAX
        && name.split_once('/').is_some_and(|(group, own)| is_part(group) && is_part(own));
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a media type: two words of lowercase letters, digits, `.`, `+`, `-` and \
             `_` with a `/` between, such as image/png",
            name.escape_debug()
        ))
    }
}

/// Checks what an app opens: a media type, or a group of [`GROUPS`].
///
/// # Errors
///
/// When `name` is neither, saying why.
pub fn check_opened(name: &str) -> Result<(), String> {
    match name.strip_suffix("/*") {
        Some(group) if GROUPS.contains(&group) => Ok(()),
        Some(_) => Err(format!(
            "`{}` is no group of types: the groups are {}",
            name.escape_debug(),
            GROUPS.join("/*, ") + "/*"
        )),
        None => check_type(name),
    }
}

/// Checks the scheme of links that an app opens.
///
/// # Errors
///
/// When `scheme` is none, or one that no app opens, saying which.
pub fn check_scheme(scheme: &str) -> Result<(), String> {
    let fits = scheme.len() <= SCHEME_MAX
        && scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-')
        });
    if !fits {
        Err(format!(
            "`{}` is not a scheme: lowercase letters, digits, `.`, `+` and `-`, at most \
             {SCHEME_MAX}, without the colon, such as mailto",
            scheme.escape_debug()
        ))
    } else if SCHEMES_KEPT.contains(&scheme) {
        Err(format!("no app opens {scheme}: links"))
    } else {
        Ok(())
    }
}

fn check_ending(ending: &str) -> Result<(), String> {
    let is_part = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'+' | b'-' | b'_' | b'#')
            })
    };
    if ending.len() <= ENDING_MAX && ending.split('.').all(is_part) {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not an ending: lowercase letters, digits, `+`, `-`, `_` and `#`, at most \
             {ENDING_MAX}, without the first dot, such as srt",
            ending.escape_debug()
        ))
    }
}

/// Checks what goes along with a file: `NAME.srt`, or `.` for its folder.
///
/// # Errors
///
/// When `related` is neither, saying what one is.
pub fn check_related(related: &str) -> Result<(), String> {
    match related.strip_prefix(RELATED_NAME) {
        Some(ending) => check_ending(ending),
        None if related == RELATED_FOLDER => Ok(()),
        None => Err(format!(
            "`{}` is neither {RELATED_NAME}srt, the file beside it with that ending, nor \
             {RELATED_FOLDER}, the folder it is in",
            related.escape_debug()
        )),
    }
}

/// What an app does with the files it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// It changes them.
    Edit,
    /// It only shows them, and is handed them to read.
    View,
}

/// Files or links that a launcher's app opens.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Opens {
    /// The types of the files, at most [`OPENED_MAX`].
    #[serde(default)]
    pub types: Vec<Opened>,
    /// What it does with them.
    #[serde(default)]
    pub role: Option<Role>,
    /// The files that go along with one that is opened, if they are there,
    /// at most [`RELATED_MAX`].
    #[serde(default)]
    pub related: Vec<Related>,
    /// The schemes of the links, at most [`SCHEMES_MAX`].
    #[serde(default)]
    pub schemes: Vec<Scheme>,
    /// The launcher whose app opens them. A bundle with one launcher
    /// leaves it out.
    #[serde(default)]
    pub launcher: Option<LauncherId>,
}

/// A type of files that a bundle brings.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OwnType {
    /// Its name.
    #[serde(rename = "type")]
    pub name: MediaType,
    /// What a person calls such a file.
    pub words: LauncherName,
    /// The other names it goes by, at most [`ENDINGS_MAX`].
    #[serde(default)]
    pub also: Vec<MediaType>,
    /// The endings of its files' names, at most [`ENDINGS_MAX`].
    pub endings: Vec<Ending>,
    /// Its icon, an SVG file; the bundle's icon when left out.
    #[serde(default)]
    pub icon: Option<BundlePath>,
    /// The type it is a kind of.
    #[serde(default)]
    pub parent: Option<MediaType>,
}

impl Opens {
    /// Checks what goes beyond each field's own form. `launcher` is the
    /// caller's to check.
    ///
    /// # Errors
    ///
    /// The first thing wrong, in plain words.
    pub fn check(&self) -> Result<(), String> {
        let counts = [
            ("types", self.types.len(), OPENED_MAX),
            ("related", self.related.len(), RELATED_MAX),
            ("schemes", self.schemes.len(), SCHEMES_MAX),
        ];
        if let Some((key, _, most)) = counts.into_iter().find(|(_, count, most)| count > most) {
            return Err(format!("an item of opens has at most {most} {key}"));
        }
        match (self.types.is_empty(), self.schemes.is_empty()) {
            (true, true) => Err("an item of opens names types or schemes".into()),
            (false, false) => {
                Err("an item of opens names types or schemes, and not both: make it two".into())
            }
            (false, true) if self.role.is_none() => {
                Err("role says what the app does with these files: edit or view".into())
            }
            (true, false) if self.role.is_some() || !self.related.is_empty() => {
                Err("role and related are of files, and not of links".into())
            }
            _ => Ok(()),
        }
    }
}

impl Manifest {
    /// The checks of `entries.opens` and `entries.types` that need more
    /// than one field.
    pub(super) fn opens_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        use Step::{Index, Key};
        let Some(entries) = &self.entries else { return };
        let list = [Key("entries"), Key("opens")];
        if entries.opens.len() > OPENS_MAX {
            fail(&list, format!("opens has at most {OPENS_MAX} items"));
        }
        let launchers = self.launchers();
        let mut opened = BTreeSet::new();
        for (i, opens) in entries.opens.iter().enumerate() {
            let here = [&list[..], &[Index(i)]].concat();
            if let Err(why) = opens.check() {
                fail(&here, why);
            }
            match (&opens.launcher, launchers.as_slice()) {
                (Some(id), all) if all.iter().any(|launcher| launcher.id == *id) => {}
                (None, [_]) => {}
                (Some(id), _) => fail(&here, format!("there is no launcher {id}")),
                (None, []) => {
                    fail(&here, "opens is of an app the desktop shows: give it a launcher".into());
                }
                (None, all) => fail(
                    &here,
                    format!("the bundle has {} launchers: say which opens these", all.len()),
                ),
            }
            let names = opens.types.iter().map(|name| &name.0);
            for name in names.chain(opens.schemes.iter().map(|scheme| &scheme.0)) {
                if !opened.insert((opens.launcher.as_ref().map(|id| &id.0), name)) {
                    fail(&here, format!("opens names {name} twice for one launcher"));
                }
            }
        }
        own_type_problems(&entries.types, fail);
    }

    /// What the bundle's apps open, each item with the launcher it is of.
    #[must_use]
    pub fn opens(&self) -> Vec<Opens> {
        let mut opens = self.entries.as_ref().map_or_else(Vec::new, |e| e.opens.clone());
        if opens.iter().any(|opens| opens.launcher.is_none()) {
            let launcher = self.launchers().into_iter().next().map(|launcher| launcher.id);
            for opens in &mut opens {
                opens.launcher = opens.launcher.take().or_else(|| launcher.clone());
            }
        }
        opens
    }
}

/// The checks of `entries.types`.
fn own_type_problems(types: &[OwnType], fail: &mut impl FnMut(&[Step<'_>], String)) {
    use Step::{Index, Key};
    let list = [Key("entries"), Key("types")];
    if types.len() > TYPES_MAX {
        fail(&list, format!("a bundle brings at most {TYPES_MAX} types"));
    }
    let (mut names, mut endings) = (BTreeSet::new(), BTreeSet::new());
    for (i, own) in types.iter().enumerate() {
        let here = [&list[..], &[Index(i)]].concat();
        let name = &own.name;
        for name in core::iter::once(name).chain(&own.also) {
            if !names.insert(name) {
                fail(&here, format!("two types are {name}"));
            }
        }
        if own.endings.is_empty() {
            fail(&here, format!("{name} has no endings, by which its files are known"));
        }
        if own.endings.len() > ENDINGS_MAX || own.also.len() > ENDINGS_MAX {
            fail(&here, format!("{name} has at most {ENDINGS_MAX} endings and other names"));
        }
        for ending in &own.endings {
            if !endings.insert(ending) {
                fail(&here, format!("the ending {ending} is there twice"));
            }
        }
        if own.parent.as_ref() == Some(name) {
            fail(&here, format!("{name} is not a kind of itself"));
        }
        if own.icon.as_ref().is_some_and(|icon| !launchers::is_svg(&icon.0)) {
            fail(&here, format!("the icon of {name} is an SVG file"));
        }
    }
}
