// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that New makes new ones from: the system's, and those the
//! person put into their own folder.

use std::io;
use std::path::Path;

use dukui::format;
use dukui::{Text, t};

use crate::language::Language;
use crate::places::Places;

/// The system's templates.
const TEXT: &str = "/system/resources/templates/document.txt";
const MARKDOWN: &str = "/system/resources/templates/document.md";

/// The person's own, in their home folder.
const OWN: &str = ".local/share/templates";

/// How many of the person's own a menu holds.
const OWN_MOST: usize = 50;

/// A file that new ones are made from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Template {
    /// Its path.
    pub path: String,
    /// Its name, whose ending a new file gets.
    pub name: String,
}

impl Template {
    fn new(path: String) -> Template {
        let name = file_work::split(&path).map_or("", |(_, name)| name).to_owned();
        Template { path, name }
    }

    /// Its words: its name without the ending.
    #[must_use]
    pub fn words(&self) -> Text {
        match self.path.as_str() {
            TEXT => t!("file-kit-line-text-document"),
            MARKDOWN => t!("file-kit-line-markdown-document"),
            _ => {
                let stem = self.name.rsplit_once('.').map_or(&*self.name, |(stem, _)| stem);
                Text::from(
                    format::file_name(if stem.is_empty() { &self.name } else { stem }).into_owned(),
                )
            }
        }
    }

    /// What a file made from it is called: "Text document.txt", or for one
    /// of the person's own as it is called itself. docd numbers it where
    /// that is taken. As in [`names::link_to`], the marks around the parts
    /// do not belong into the name.
    #[must_use]
    pub fn new_name(&self) -> Text {
        if !self.is_systems() {
            return Text::from(self.name.clone());
        }
        let (_, ending) = file_work::names::stem_and_ending(&self.name);
        t!("file-kit-name-new-file", kind = self.words(), ending = ending.to_owned())
    }

    /// Whether the system brought it.
    #[must_use]
    pub fn is_systems(&self) -> bool {
        self.path == TEXT || self.path == MARKDOWN
    }

    /// The two that the system brings: a text and a Markdown document.
    #[must_use]
    pub fn of_the_system() -> [Template; 2] {
        [TEXT, MARKDOWN].map(|path| Template::new(path.to_owned()))
    }
}

/// The path of the folder with the person's own templates.
#[must_use]
pub fn folder(places: &Places) -> String {
    file_work::join(places.home(), OWN)
}

/// The same, which it makes unless the person has one. It waits for the disk,
/// so it is not for the thread that draws.
#[must_use]
pub fn made_folder(places: &Places) -> String {
    let folder = folder(places);
    // One that cannot be made is not there, which whoever needs it says.
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// The person's own templates, by name in their `language`. It reads the
/// folder, so it is not for the thread that draws. A folder that is not there
/// has none.
///
/// # Errors
///
/// Why the folder cannot be read.
pub fn own_templates(places: &Places, language: &Language) -> io::Result<Vec<Template>> {
    let folder = folder(places);
    let entries = match std::fs::read_dir(Path::new(&folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        // A name that is no text cannot be asked of docd.
        if let Ok(name) = entry.file_name().into_string()
            && !name.starts_with('.')
            && entry.file_type()?.is_file()
        {
            names.push(name);
        }
    }
    names.sort_by_cached_key(|name| language.sort_key(name));
    names.truncate(OWN_MOST);
    Ok(names.iter().map(|name| Template::new(file_work::join(&folder, name))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, said};

    #[test]
    fn a_new_file_can_be_made_from_what_the_person_put_there() {
        let home = Scratch::new();
        let places = Places::new(home.path(""));
        let language = Language::new("en-US");
        let own = || own_templates(&places, &language).unwrap();
        assert_eq!(own(), [], "most people have no such folder");
        assert_eq!(made_folder(&places), folder(&places));
        for name in ["Letter 10.odt", "Letter 9.odt", ".hidden", "invoice"] {
            home.write(&format!("{OWN}/{name}"), "");
        }
        home.folder(&format!("{OWN}/a folder"));
        let words: Vec<String> = own().iter().map(|template| said(&template.words())).collect();
        assert_eq!(words, ["invoice", "Letter 9", "Letter 10"]);
        assert_eq!(own()[1].name, "Letter 9.odt", "a new one gets its ending");
        assert!(!own()[1].is_systems());
        let systems = Template::of_the_system();
        assert!(systems.iter().all(Template::is_systems));
        let names = systems.map(|template| said(&template.new_name()));
        assert_eq!(names, ["Text document.txt", "Markdown document.md"]);
        assert_eq!(said(&own()[1].new_name()), "Letter 9.odt");
    }
}
