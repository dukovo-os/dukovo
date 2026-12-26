// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a version of the app weighs: the size of its bundle by part, and how
//! long its previews take to open. `dukovo pack` keeps both beside the
//! manifest of the version last packed, and what has grown since is advice:
//! nobody notices a program that gets a little larger and slower each month.
//!
//! A time is worth something only beside another of the same computer, so the
//! record names the one it was taken on, by a number this program made up.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use app_build::project::Project;
use app_build::{Context, Error, Result, stage};
use serde::{Deserialize, Serialize};

use super::{Finding, Level, outside, packed};
use crate::Env;
use crate::say::size_in_words;

/// What a bundle grows by before that is worth a word: a tenth of what it
/// was, and this many bytes.
const BYTES_LEAST: u64 = 1_000_000;
/// The same of the time a preview takes to open: a tenth, and what a person
/// begins to notice, which is also far more than the same program differs by.
const OPENING_LEAST: Duration = Duration::from_millis(100);
/// The parts that `dukovo pack` makes itself, and `dukovo check` does not
/// have. No folder of a project that is carried along has one of these names.
const MADE: [&str; 3] = ["bin", "licenses", "manifest.json"];
/// The most a record holds: a few hundred previews and parts.
const RECORD_MOST: u64 = 1 << 20;
/// How deep a bundle's folders are read, which `stage` has bounded before.
const DEPTH_MOST: usize = 64;
/// The file below the home folder with this computer's number.
const COMPUTER: &str = "computer";

/// How long each preview takes to open, by the name of its test.
pub type Openings = BTreeMap<String, Opening>;

/// How long a preview takes to open.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Opening {
    /// The preview's name.
    pub name: String,
    /// The time, in milliseconds.
    pub ms: u64,
}

/// What a version weighs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Weight {
    /// The version.
    pub version: String,
    /// The bytes of each part: a folder or a file at the top of the bundle.
    pub parts: BTreeMap<String, u64>,
    /// The number of the computer the times were taken on.
    pub computer: String,
    /// The times.
    pub openings: Openings,
    /// The bytes of the package, once it is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed: Option<u64>,
}

impl Weight {
    /// What the version last packed of the app `id` weighs, if `builds` has
    /// a record of it that reads. The next `dukovo pack` writes it anew.
    #[must_use]
    pub fn last(builds: &Path, id: &str) -> Option<Weight> {
        let text = outside::read_if_there(&record(builds, id), RECORD_MOST).ok()??;
        serde_json::from_str(&text).ok()
    }

    /// Keeps this as what the version last packed of the app `id` weighs.
    ///
    /// # Errors
    ///
    /// If the record cannot be written.
    pub fn keep(&self, builds: &Path, id: &str) -> Result<()> {
        let text = serde_json::to_string(self).map_err(|why| Error::new(why.to_string()))?;
        outside::replace(&record(builds, id), text.as_bytes())
    }

    /// The parts of the whole bundle in `folder`.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read.
    pub fn of_bundle(folder: &Path) -> Result<BTreeMap<String, u64>> {
        let reading = || format!("reading {}", folder.display());
        let mut parts = BTreeMap::new();
        for entry in std::fs::read_dir(folder).context(reading)? {
            let entry = entry.context(reading)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            parts.insert(name, bytes(&entry.path(), DEPTH_MOST)?);
        }
        Ok(parts)
    }

    /// The parts that a bundle takes from `project` as they are.
    #[must_use]
    pub fn of_files(project: &Project) -> BTreeMap<String, u64> {
        let mut parts = BTreeMap::new();
        // What keeps them from being listed is a finding of its own.
        for (inside, file) in stage::own_files(project).unwrap_or_default() {
            let part = inside.split('/').next().unwrap_or_default().to_string();
            let bytes = std::fs::metadata(project.folder.join(file)).map_or(0, |meta| meta.len());
            *parts.entry(part).or_default() += bytes;
        }
        parts
    }
}

/// Where the record of the app `id` is, beside its manifest.
fn record(builds: &Path, id: &str) -> std::path::PathBuf {
    packed(builds, id).with_extension("weight.json")
}

/// The bytes of the file `path`, or of all the files below it.
fn bytes(path: &Path, depth: usize) -> Result<u64> {
    let reading = || format!("reading {}", path.display());
    let meta = std::fs::symlink_metadata(path).context(reading)?;
    if !meta.is_dir() || depth == 0 {
        return Ok(meta.len());
    }
    let mut sum = 0;
    for entry in std::fs::read_dir(path).context(reading)? {
        sum += bytes(&entry.context(reading)?.path(), depth - 1)?;
    }
    Ok(sum)
}

/// `parts` with their sizes, the largest first.
#[must_use]
pub fn in_words(parts: &BTreeMap<String, u64>) -> String {
    let mut parts: Vec<_> = parts.iter().collect();
    parts.sort_by_key(|(name, bytes)| (std::cmp::Reverse(**bytes), *name));
    let parts = parts.into_iter().map(|(name, bytes)| format!("{name} {}", size_in_words(*bytes)));
    parts.collect::<Vec<_>>().join(", ")
}

/// The number of this computer, which is made up when it is first asked for,
/// and again when its file does not hold one.
///
/// # Errors
///
/// If it cannot be kept.
pub fn computer(env: &Env) -> Result<String> {
    let folder = env.home.data();
    let path = folder.join(COMPUTER);
    let is_number = |text: &String| u64::from_str_radix(text, 16).is_ok();
    if let Some(number) = outside::read(&path, 16).ok().filter(is_number) {
        return Ok(number);
    }
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|why| Error::new(format!("random numbers: {why}")))?;
    let number = format!("{:016x}", u64::from_le_bytes(bytes));
    // The folder is not there before the first SDK is.
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    outside::replace(&path, number.as_bytes())?;
    Ok(number)
}

/// Whether `now` is more than a tenth above `before`, and `least` more.
fn has_grown(before: u64, now: u64, least: u64) -> bool {
    now.saturating_sub(before) > least.max(before / 10)
}

/// Advice when `parts` are much larger than those of `last`, the version
/// packed before. `whole` says that they are all of the bundle, and not the
/// project's files alone.
#[must_use]
pub fn grown(last: &Weight, parts: &BTreeMap<String, u64>, whole: bool) -> Option<Finding> {
    let is_compared = |part: &str| whole || !MADE.contains(&part);
    let sum = |parts: &BTreeMap<String, u64>| {
        let compared = parts.iter().filter(|(part, _)| is_compared(part));
        // A record may say anything.
        compared.fold(0_u64, |sum, (_, bytes)| sum.saturating_add(*bytes))
    };
    let (before, now) = (sum(&last.parts), sum(parts));
    if !has_grown(before, now, BYTES_LEAST) {
        return None;
    }
    let more: BTreeMap<_, _> = parts
        .iter()
        .map(|(part, bytes)| {
            (part.clone(), bytes.saturating_sub(last.parts.get(part).copied().unwrap_or(0)))
        })
        .filter(|(_, more)| *more > 0)
        .collect();
    let what = format!(
        "{} {} now, {} more than in version {}; what grew: {}",
        if whole { "the bundle has" } else { "the app's own files have" },
        size_in_words(now),
        size_in_words(now - before),
        last.version,
        in_words(&more),
    );
    Some(Finding::new(Level::Advice, "size", what).fixed_by(
        "Look for a picture that is larger than it is ever shown, and for a crate that\n\
         came with features the app does not use.",
    ))
}

/// Advice for each preview that takes much longer to open than in `last`,
/// the version packed before, on the same computer.
#[must_use]
pub fn slower(last: &Weight, openings: &Openings) -> Vec<Finding> {
    let least = u64::try_from(OPENING_LEAST.as_millis()).unwrap_or(u64::MAX);
    let slower =
        openings.iter().filter_map(|(test, now)| {
            let before = last.openings.get(test)?;
            if !has_grown(before.ms, now.ms, least) {
                return None;
            }
            let what = format!(
                "the preview \"{}\" takes {} ms to open, {} ms more than in version {}",
                now.name,
                now.ms,
                now.ms - before.ms,
                last.version
            );
            Some(Finding::new(Level::Advice, "start", what).fixed_by(
                "Do what takes long once the window shows: `cx.spawn_blocking` in `start`.",
            ))
        });
    slower.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(sizes: &[(&str, u64)]) -> BTreeMap<String, u64> {
        sizes.iter().map(|(part, bytes)| ((*part).to_string(), *bytes)).collect()
    }

    fn weight(sizes: &[(&str, u64)], ms: u64) -> Weight {
        let opening = Opening { name: "Empty".into(), ms };
        let openings = [("empty::dukui_preview".to_string(), opening)].into();
        Weight {
            version: "1.2.0".into(),
            parts: parts(sizes),
            computer: "a".into(),
            openings,
            packed: None,
        }
    }

    const MB: u64 = 1_000_000;

    #[test]
    fn a_bundle_that_grew_by_a_tenth_and_a_megabyte_says_where() {
        let last = weight(&[("bin", 20 * MB), ("i18n", 10_000), ("fonts", MB)], 0);
        let now = parts(&[("bin", 24 * MB), ("i18n", 9_000), ("fonts", MB), ("pictures", 2 * MB)]);
        let finding = grown(&last, &now, true).unwrap();
        let what = "the bundle has 27 MB now, 6.0 MB more than in version 1.2.0; what grew: \
                    bin 4.0 MB, pictures 2.0 MB";
        assert_eq!((finding.level, &*finding.message), (Level::Advice, what));
    }

    #[test]
    fn a_bundle_that_grew_by_less_than_either_is_as_it_was() {
        let large = weight(&[("bin", 40 * MB)], 0);
        assert_eq!(grown(&large, &parts(&[("bin", 44 * MB)]), true), None, "a tenth");
        let small = weight(&[("bin", MB)], 0);
        assert_eq!(grown(&small, &parts(&[("bin", 2 * MB)]), true), None, "a megabyte");
        assert_eq!(grown(&large, &parts(&[("bin", MB)]), true), None, "it shrank");
    }

    #[test]
    fn a_projects_files_are_compared_without_what_a_build_makes() {
        let last = weight(&[("bin", 40 * MB), ("licenses", MB), ("fonts", MB)], 0);
        assert_eq!(grown(&last, &parts(&[("fonts", 2 * MB)]), false), None);
        let finding = grown(&last, &parts(&[("fonts", 5 * MB)]), false).unwrap();
        assert!(finding.message.starts_with("the app's own files have 5.0 MB now, 4.0 MB more"));
    }

    #[test]
    fn what_a_build_makes_is_no_folder_that_a_project_carries_along() {
        let parse = |folder: &str| {
            let app = "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"\"\n";
            let text = format!("{app}[files]\nfolders = [\"{folder}\"]\n");
            app_build::bundle::Bundle::parse(&text)
        };
        assert_eq!(parse("commands").unwrap().folders, ["commands"]);
        for made in MADE {
            let why = parse(made).unwrap_err().message;
            assert!(why.ends_with("none to carry along"), "{made}: {why}");
        }
    }

    #[test]
    fn a_record_with_sizes_that_no_bundle_has_is_only_larger() {
        let last = weight(&[("a", u64::MAX), ("b", u64::MAX)], 0);
        assert_eq!(grown(&last, &parts(&[("a", 5 * MB)]), true), None);
    }

    #[test]
    fn a_computer_keeps_its_number_and_makes_one_up_where_there_is_none_to_read() {
        let folder = outside::Scratch::new("computer");
        let home = folder.0.join("not-there-yet");
        let env = Env {
            say: crate::say::Say::uncolored(crate::say::Form::Quiet),
            home: crate::home::Home::in_folder(&home),
            here: folder.0.clone(),
            package: None,
            confined: None,
        };
        let number = computer(&env).unwrap();
        assert_eq!((number.len(), computer(&env).unwrap()), (16, number.clone()));
        for damaged in ["", "0123456789abcdef0", "\u{1b}[2J"] {
            std::fs::write(home.join(COMPUTER), damaged).unwrap();
            let another = computer(&env).unwrap();
            assert_ne!(another, number);
            assert_eq!(computer(&env).unwrap(), another);
        }
    }

    #[test]
    fn a_preview_is_slower_by_a_tenth_and_what_a_person_notices() {
        let slower = |before: u64, now: u64| {
            slower(&weight(&[], before), &weight(&[], now).openings).pop().map(|f| f.message)
        };
        let what = "the preview \"Empty\" takes 350 ms to open, 150 ms more than in version 1.2.0";
        assert_eq!(slower(200, 350).as_deref(), Some(what));
        assert_eq!(slower(200, 300), None);
        assert_eq!(slower(2000, 2150), None);
        assert_eq!(slower(300, 100), None);
    }

    #[test]
    fn a_record_is_read_as_it_was_kept_and_one_that_does_not_read_is_none() {
        let folder = std::env::temp_dir().join(format!("dukovo-weight-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("packed")).unwrap();
        let (kept, id) = (weight(&[("bin", 5)], 12), "org.example.notes");
        assert_eq!(Weight::last(&folder, id), None);
        kept.keep(&folder, id).unwrap();
        assert_eq!(Weight::last(&folder, id), Some(kept));
        assert!(!packed(&folder, id).exists(), "the manifest has a file of its own");
        std::fs::write(folder.join("packed/org.example.notes.weight.json"), "{").unwrap();
        assert_eq!(Weight::last(&folder, id), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_bundles_parts_are_what_is_at_its_top() {
        let folder = std::env::temp_dir().join(format!("dukovo-parts-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("i18n/de-DE")).unwrap();
        std::fs::write(folder.join("i18n/de-DE/main.ftl"), "1234").unwrap();
        std::fs::write(folder.join("i18n/note"), "1").unwrap();
        std::fs::write(folder.join("manifest.json"), "{}").unwrap();
        let found = Weight::of_bundle(&folder);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(found.unwrap(), parts(&[("i18n", 5), ("manifest.json", 2)]));
        assert_eq!(in_words(&parts(&[("a", 5), ("b", 1000)])), "b 1 kB, a 5 B");
    }
}
