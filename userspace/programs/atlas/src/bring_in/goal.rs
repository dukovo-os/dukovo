// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where photos go, which is remembered for the next time: the folder, the
//! folders in it, and how large the photos show meanwhile.

use std::{fs, io};

use dukui::{Text, t};
use file_kit::photos::{BringIn, Folders};
use file_kit::places::Places;
use file_work::join;
use serde::{Deserialize, Serialize};

/// How large the photos show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Size {
    /// Six beside each other in a narrow window.
    #[default]
    Small,
    /// Half as large again.
    Medium,
    /// Twice as large.
    Large,
}

impl Size {
    /// All, the smallest first.
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    /// How wide and how high a photo is, in points.
    #[must_use]
    pub fn points(self) -> (f64, f64) {
        match self {
            Size::Small => (102.0, 57.0),
            Size::Medium => (153.0, 86.0),
            Size::Large => (204.0, 115.0),
        }
    }

    /// The words for it.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Size::Small => t!("atlas-photos-small"),
            Size::Medium => t!("atlas-photos-medium"),
            Size::Large => t!("atlas-photos-large"),
        }
    }

    /// The one `steps` larger, or smaller below 0, as far as there is one.
    #[must_use]
    pub fn zoomed(self, steps: i32) -> Size {
        let at = Size::ALL.iter().position(|size| *size == self).unwrap_or(0);
        let last = Size::ALL.len() - 1;
        let to = at.saturating_add_signed(isize::try_from(steps).unwrap_or(0)).min(last);
        Size::ALL[to]
    }
}

/// What is remembered of the page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    /// The folder that photos go to, if one was chosen.
    pub folder: Option<String>,
    /// The folders in it.
    pub folders: Folders,
    /// How large the photos show.
    pub size: Size,
}

impl Habits {
    /// The folder that photos go to, for the person whose places these are.
    #[must_use]
    pub fn folder(&self, places: &Places) -> String {
        self.folder.clone().unwrap_or_else(|| first(places)[0].clone())
    }

    /// The folders to choose from: the one in use, and those that everybody
    /// is offered.
    #[must_use]
    pub fn offered(&self, places: &Places) -> Vec<String> {
        let mut offered = first(places).to_vec();
        if let Some(folder) = self.folder.as_ref().filter(|folder| !offered.contains(folder)) {
            offered.insert(0, folder.clone());
        }
        offered
    }
}

/// The folders that everybody is offered. The first is what photos go to
/// unless the person chose another.
fn first(places: &Places) -> [String; 2] {
    let pictures = join(places.home(), "pictures");
    [join(&pictures, "Camera"), pictures]
}

/// The folder at `path` in words, from the home on: "Pictures › Camera".
#[must_use]
pub fn words(path: &str, places: &Places) -> Text {
    let steps = places.steps(path);
    let is_home = steps.len() > 1 && path.starts_with(places.home());
    let steps = steps.into_iter().skip(usize::from(is_home)).map(|step| step.words);
    let within = |above, below| t!("atlas-photos-within", above = above, below = below);
    steps.reduce(within).unwrap_or_else(crate::words::none)
}

/// Makes the folders that photos go to, those of them that are not there.
///
/// # Errors
///
/// When one cannot be made.
pub fn make(brings: &BringIn) -> io::Result<()> {
    fs::create_dir_all(&brings.folder)?;
    brings.folders.iter().try_for_each(fs::create_dir_all)
}
