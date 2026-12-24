// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The slide show behind the windows (`wallpaper.slide_minutes` of
//! desktop.json(5)): which picture comes next ([`list`], [`Slides::listed`])
//! and when. [`Slides`] has no timer of its own and reads no clock: the desk
//! tells it the time, and waits for [`Slides::due`], which is none while
//! there is no slide show or while it waits. A picture that the person
//! chooses meanwhile shows at once.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use settings_file::desktop::{Picture, Wallpaper};

use super::FILE_MOST;

/// The endings of the files that the picture reader takes.
const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];

/// The most entries of a folder that are looked at, which is more than a
/// folder of photographs has and ends the look at one that has no end.
const ENTRIES_MOST: usize = 10_000;

/// The most pictures taken: at one every 5 minutes they last three days.
const PICTURES_MOST: usize = 1000;

/// The most pictures remembered as ones that do not read.
const BAD_MOST: usize = 64;

/// The pictures of `folder`, or without one those of the system in
/// `system`, in the order of their names. Only regular files count.
///
/// # Errors
///
/// Why the folder is not read.
pub fn list(folder: Option<&Path>, system: &Path) -> io::Result<Vec<Picture>> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(folder.unwrap_or(system))?.take(ENTRIES_MOST) {
        let entry = entry?;
        let name = entry.file_name();
        let extension = Path::new(&name).extension().and_then(|end| end.to_str());
        let taken =
            extension.is_some_and(|end| EXTENSIONS.iter().any(|it| it.eq_ignore_ascii_case(end)));
        // A link is not followed: what it leads to is not in the folder.
        let Ok(kind) = entry.file_type() else { continue };
        if !taken || !kind.is_file() || entry.metadata().map_or(true, |m| m.len() > FILE_MOST) {
            continue;
        }
        let picture = if folder.is_some() {
            Some(Picture::File(entry.path()))
        } else {
            // A picture's light side goes with it and is none of its own.
            let name = name.to_str().and_then(|name| name.strip_suffix(".svg"));
            name.filter(|name| !name.contains('.')).map(|name| Picture::Named(name.to_owned()))
        };
        if let Some(picture) = picture {
            found.insert((entry.file_name(), Named(picture)));
        }
        if found.len() > PICTURES_MOST {
            found.pop_last();
        }
    }
    Ok(found.into_iter().map(|(_, Named(picture))| picture).collect())
}

/// A picture in a set, ordered by the file's name, which is before it.
#[derive(PartialEq, Eq)]
struct Named(Picture);

impl PartialOrd for Named {
    fn partial_cmp(&self, other: &Named) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Named {
    fn cmp(&self, other: &Named) -> std::cmp::Ordering {
        self.0.word().cmp(&other.0.word())
    }
}

/// The slide show as it goes.
#[derive(Debug, Default)]
pub struct Slides {
    /// How long a picture stays and the folder they are from, while there is
    /// a slide show.
    show: Option<(Duration, Option<PathBuf>)>,
    /// The person's picture as the settings last had it.
    chosen: Option<Picture>,
    /// The picture that shows.
    current: Option<Picture>,
    /// Whether the person chose it while the slide show went on: if it is
    /// not in the set, the first of the set comes after it.
    by_hand: bool,
    /// Why there was no picture, as it was said last.
    said: Option<String>,
    /// How long the picture still stays, while the slide show waits.
    left: Duration,
    /// When the next picture is due, while it goes on.
    until: Option<Instant>,
    /// Whether the folder is being read.
    asked: bool,
    /// The pictures that did not read.
    bad: BTreeSet<String>,
}

impl Slides {
    /// Takes the settings as they are at `now`, when the slide show `waits`
    /// or goes on.
    pub fn follow(&mut self, settings: &Wallpaper, waits: bool, now: Instant) {
        let stays = Duration::from_secs(u64::from(settings.slide_minutes) * 60);
        let show = (!stays.is_zero()).then(|| (stays, settings.slide_folder.clone()));
        if self.show != show {
            let folder = |show: &Option<(Duration, Option<PathBuf>)>| {
                show.as_ref().map(|(_, folder)| folder.clone())
            };
            // Another folder, or a slide show that begins, shows its first
            // picture at once. Another time only counts from now.
            let begins = folder(&self.show) != folder(&show);
            if begins {
                *self = Slides::default();
            } else {
                (self.left, self.until) = (stays, None);
            }
            self.show = show;
        }
        let other = self.chosen.replace(settings.picture.clone());
        if self.show.is_some() && other.is_some_and(|other| other != settings.picture) {
            // A folder that is being read is for the picture before.
            (self.current, self.by_hand) = (Some(settings.picture.clone()), true);
            (self.left, self.until, self.asked) = (stays, None, false);
        }
        if self.show.is_none() || self.asked {
            return;
        }
        match (waits, self.until) {
            (true, Some(until)) => {
                (self.left, self.until) = (until.saturating_duration_since(now), None);
            }
            (false, None) => self.until = Some(now + self.left),
            _ => {}
        }
    }

    /// When the next picture is due.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.until
    }

    /// The folder to read, none for the system's pictures, if the next
    /// picture is due at `now`. It is asked for once.
    pub fn ask(&mut self, now: Instant) -> Option<Option<PathBuf>> {
        let (_, folder) = self.show.as_ref()?;
        self.until.filter(|until| *until <= now)?;
        (self.until, self.asked) = (None, true);
        Some(folder.clone())
    }

    /// Takes the pictures that there are: the one after that which shows is
    /// shown, or the first. A slide show that begins starts with `chosen`,
    /// the person's picture, if that is one of them.
    pub fn listed(&mut self, pictures: &[Picture], chosen: &Picture) {
        let Some((stays, _)) = self.show else { return };
        if !std::mem::take(&mut self.asked) {
            return;
        }
        self.left = stays;
        let good = |picture: &&Picture| !self.bad.contains(&picture.word());
        let by_hand = std::mem::take(&mut self.by_hand);
        let next = match &self.current {
            Some(current) if by_hand && !pictures.contains(current) => pictures.iter().find(good),
            Some(current) => {
                let after = pictures.iter().filter(good).find(|p| p.word() > current.word());
                after.or_else(|| pictures.iter().find(good))
            }
            None => {
                let mine = pictures.iter().filter(good).find(|p| *p == chosen);
                mine.or_else(|| pictures.iter().find(good))
            }
        };
        self.current = next.cloned();
    }

    /// Whether `why` there is no picture is to be said: it is said once,
    /// until there are pictures again or the folder is another.
    pub fn says(&mut self, why: Option<&str>) -> bool {
        let another = why.is_some() && why != self.said.as_deref();
        self.said = why.map(str::to_owned);
        another
    }

    /// `picture`, which shows, did not read: the next one is due at once.
    /// Returns whether it was the slide show's.
    pub fn failed(&mut self, picture: &Picture, now: Instant) -> bool {
        if self.current.as_ref() != Some(picture) || self.bad.len() >= BAD_MOST {
            return false;
        }
        self.bad.insert(picture.word());
        self.left = Duration::ZERO;
        self.until = self.until.map(|_| now);
        true
    }

    /// The picture of the slide show, if it shows one.
    #[must_use]
    pub fn picture(&self) -> Option<&Picture> {
        self.current.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(minutes: u32) -> Wallpaper {
        let mut wallpaper = settings_file::desktop::Desktop::default().wallpaper;
        wallpaper.slide_minutes = minutes;
        wallpaper
    }

    fn named(names: &[&str]) -> Vec<Picture> {
        names.iter().map(|name| Picture::Named((*name).to_owned())).collect()
    }

    fn shown(slides: &Slides) -> String {
        slides.picture().map_or_else(String::new, Picture::word)
    }

    /// Goes to the time the next picture is due, and gives it.
    fn next(slides: &mut Slides, pictures: &[Picture]) -> Instant {
        let due = slides.due().expect("a picture is due");
        assert!(slides.ask(due).is_some());
        assert_eq!((slides.due(), slides.ask(due)), (None, None), "asked once, and no timer");
        slides.listed(pictures, &show(1).picture);
        slides.follow(&show(5), false, due);
        due
    }

    #[test]
    fn no_slide_show_has_no_timer_and_no_picture() {
        let (mut slides, now) = (Slides::default(), Instant::now());
        slides.follow(&show(0), false, now);
        assert_eq!(slides.ask(now), None);
        assert_eq!((slides.due(), slides.picture()), (None, None));
    }

    #[test]
    fn the_next_picture_comes_each_time_in_the_order_of_the_names() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        let pictures = named(&["aurora", "tide", "twilight"]);
        slides.follow(&show(5), false, start);
        assert_eq!(slides.due(), Some(start), "the first at once");
        assert!(slides.ask(start).is_some());
        slides.listed(&pictures, &Picture::Named("tide".into()));
        slides.follow(&show(5), false, start);
        assert_eq!(shown(&slides), "tide", "it starts with the person's own picture");
        let due = next(&mut slides, &pictures);
        assert_eq!((due, shown(&slides)), (start + Duration::from_mins(5), "twilight".into()));
        next(&mut slides, &pictures);
        assert_eq!(shown(&slides), "aurora", "after the last comes the first");
        // A picture that went is passed by its name.
        next(&mut slides, &named(&["ember", "tide"]));
        assert_eq!(shown(&slides), "ember");
    }

    #[test]
    fn a_slide_show_that_waits_goes_on_with_the_time_that_was_left() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        slides.follow(&show(5), false, start);
        next(&mut slides, &named(&["a", "b"]));
        let minute = |n: u64| start + Duration::from_mins(n);
        slides.follow(&show(5), true, minute(2));
        assert_eq!(slides.due(), None, "no timer while it waits");
        assert_eq!(slides.ask(minute(60)), None);
        slides.follow(&show(5), false, minute(60));
        assert_eq!(slides.due(), Some(minute(63)));
    }

    #[test]
    fn another_folder_starts_over_and_another_time_counts_from_now() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        slides.follow(&show(5), false, start);
        next(&mut slides, &named(&["a", "b"]));
        let later = start + Duration::from_secs(60);
        slides.follow(&show(30), false, later);
        assert_eq!(slides.due(), Some(later + Duration::from_mins(30)));
        assert_eq!(shown(&slides), "a");
        let mut folder = show(30);
        folder.slide_folder = Some("/pictures".into());
        slides.follow(&folder, false, later);
        assert_eq!((slides.due(), slides.picture()), (Some(later), None));
    }

    #[test]
    fn a_picture_that_the_person_chooses_shows_at_once_and_the_show_goes_on_from_there() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        let pictures = named(&["aurora", "tide", "twilight"]);
        slides.follow(&show(5), false, start);
        next(&mut slides, &pictures);
        let later = start + Duration::from_secs(60);
        let choose = |name: &str| Wallpaper { picture: Picture::Named(name.into()), ..show(5) };
        for (chosen, after) in [("tide", "twilight"), ("ember", "aurora")] {
            slides.follow(&choose(chosen), false, later);
            assert_eq!(shown(&slides), chosen, "at once");
            assert_eq!(slides.due(), Some(later + Duration::from_mins(5)));
            // The same settings told again change nothing.
            slides.follow(&choose(chosen), false, later);
            assert_eq!(shown(&slides), chosen);
            let due = slides.due().unwrap();
            assert!(slides.ask(due).is_some());
            slides.listed(&pictures, &choose(chosen).picture);
            assert_eq!(shown(&slides), after, "after {chosen}");
            slides.follow(&choose(chosen), false, later);
        }
    }

    #[test]
    fn a_picture_chosen_while_the_folder_is_read_is_not_taken_over_by_it() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        slides.follow(&show(5), false, start);
        assert!(slides.ask(start).is_some());
        let tide = Wallpaper { picture: Picture::Named("tide".into()), ..show(5) };
        slides.follow(&tide, false, start);
        slides.listed(&named(&["aurora"]), &tide.picture);
        assert_eq!(shown(&slides), "tide");
    }

    #[test]
    fn why_there_is_no_picture_is_said_once() {
        let mut slides = Slides::default();
        assert!(slides.says(Some("no picture is in it")));
        assert!(!slides.says(Some("no picture is in it")));
        assert!(!slides.says(None));
        assert!(slides.says(Some("no picture is in it")), "there were pictures between");
    }

    #[test]
    fn a_picture_that_does_not_read_is_passed_over_from_then_on() {
        let (mut slides, start) = (Slides::default(), Instant::now());
        let pictures = named(&["a", "b", "c"]);
        slides.follow(&show(5), false, start);
        next(&mut slides, &pictures);
        assert!(slides.failed(&pictures[0], start));
        assert_eq!(slides.due(), Some(start));
        next(&mut slides, &pictures);
        assert_eq!(shown(&slides), "b");
        next(&mut slides, &pictures);
        next(&mut slides, &pictures);
        assert_eq!(shown(&slides), "b", "c, and then past a");
        assert!(!slides.failed(&pictures[2], start), "it does not show");
    }

    #[test]
    fn the_pictures_of_a_folder_are_its_regular_files_that_read_by_name() {
        let folder = crate::scratch::folder("slides");
        for name in ["b.PNG", "a.jpg", "notes.txt", "twilight.svg", "twilight.light.svg"] {
            fs::write(folder.join(name), "x").unwrap();
        }
        fs::create_dir(folder.join("c.png")).unwrap();
        std::os::unix::fs::symlink("a.jpg", folder.join("d.jpg")).unwrap();
        let words = |list: Vec<Picture>| {
            let end = |p: &Picture| p.word().rsplit('/').next().unwrap_or_default().to_owned();
            list.iter().map(end).collect::<Vec<_>>()
        };
        let of = words(list(Some(&folder), Path::new("/nowhere")).unwrap());
        assert_eq!(of, ["a.jpg", "b.PNG", "twilight.light.svg", "twilight.svg"]);
        assert_eq!(words(list(None, &folder).unwrap()), ["twilight"]);
        assert!(list(None, &folder.join("nowhere")).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
