// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who chooses a folder that an app may not have in place, or moves folders
//! about while the runner looks, gets none. Each row of the table in the
//! design that the runner holds against has its test here, by its number.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use actions::boxes::{HIDDEN, STARTS};

use super::super::boxed::tests::Home;
use super::*;

const YES: &dyn Fn() -> bool = &|| true;

/// A run that notes what is done to it.
#[derive(Clone, Default)]
struct Noted {
    done: Arc<Mutex<Vec<String>>>,
    /// The path at which the kernel attaches nothing.
    fails: Arc<Mutex<Option<String>>>,
    /// Whether some of the app runs on after it was to end.
    stays: Arc<AtomicBool>,
}

impl Noted {
    fn note(&self, what: &str, path: &str) {
        let name = path.rsplit('/').next().unwrap();
        self.done.lock().unwrap().push(format!("{what} {name}"));
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut *self.done.lock().unwrap())
    }
}

impl Run for Noted {
    fn attach(&self, path: &str, folder: &OwnedFd) -> Result<(), String> {
        if self.fails.lock().unwrap().as_deref() == Some(path) {
            return Err("no room".into());
        }
        let there = Dir::open(path).and_then(|there| there.stat()).unwrap();
        assert_eq!(identity(folder), Some((there.st_dev, there.st_ino)), "{path}");
        self.note("attach", path);
        Ok(())
    }

    fn detach(&self, path: &str) -> Result<(), String> {
        self.note("detach", path);
        Ok(())
    }

    fn end(&self, line: String) -> bool {
        self.note("end", &line);
        !self.stays.load(Ordering::Relaxed)
    }
}

fn places(home: &Home, given: &[(String, bool)]) -> (Places, Noted) {
    let run = Noted::default();
    let home = home.0.to_str().unwrap();
    let app = "org.example.code".to_owned();
    (Places::new(Box::new(run.clone()), app, home, given.iter().cloned()), run)
}

fn asks(places: &mut Places, path: &str, step: Step) -> Result<(), NotInPlace> {
    // As docd opens it, where that finds anything.
    let folder = Dir::open_through_none(path).map_or_else(
        |_| OwnedFd::from(File::open(path).unwrap_or_else(|_| File::open("/").unwrap())),
        OwnedFd::from,
    );
    let asked = InPlace { number: 1, path: path.to_owned(), step };
    places.does(&asked, folder, YES)
}

/// Gives the app the folder as docd does: looked through, then attached.
fn gives(places: &mut Places, path: &str) -> Result<(), NotInPlace> {
    asks(places, path, Step::Search)?;
    asks(places, path, Step::Attach)
}

/// What becomes of the folder at `path` in a home with nothing else given.
fn given(home: &Home, path: &str) -> Result<(), NotInPlace> {
    let (mut places, run) = places(home, &[]);
    let glance = asks(&mut places, path, Step::Look);
    let given = gives(&mut places, path);
    assert_eq!(run.done().is_empty(), given.is_err(), "{path} is attached only if it is given");
    if given != Err(NotInPlace::OtherName) {
        assert_eq!(glance, given, "the chooser says so before it is pressed: {path}");
    }
    given
}

#[test]
fn no_app_has_the_home_or_what_is_not_the_persons() {
    let home = Home::new("place-b1");
    home.file("work/plan");
    assert_eq!(given(&home, &home.at("work")), Ok(()));
    let own = home.0.to_str().unwrap();
    for path in [own, home.0.parent().unwrap().to_str().unwrap(), "/"] {
        assert_eq!(given(&home, path), Err(NotInPlace::Home), "{path}");
    }
    for path in ["/usr", "/etc", "/proc"] {
        assert_eq!(given(&home, path), Err(NotInPlace::System), "{path}");
    }
    for name in ["applications/code", "app-data/org.example.other", "app-data"] {
        assert_eq!(given(&home, &home.folder(name)), Err(NotInPlace::System), "{name}");
    }
    assert_eq!(given(&home, &home.at("gone")), Err(NotInPlace::Moved));
}

#[test]
fn no_app_has_a_folder_with_keys_or_with_what_programs_start_from() {
    for place in HIDDEN.into_iter().chain(STARTS) {
        let home = Home::new("place-b2");
        // The place in the home, as the folder above it or itself.
        home.file(&format!("{place}/x"));
        let (above, _) = place.rsplit_once('/').unwrap_or((place, ""));
        assert_eq!(given(&home, &home.at(above)), Err(NotInPlace::Keys), "{above}");
        assert_eq!(given(&home, &home.at(place)), Err(NotInPlace::Keys), "{place}");
        // The place is a link into a folder that looks like any other.
        fs::remove_dir_all(home.at(place)).unwrap();
        home.file("dotfiles/kept/x");
        symlink(home.at("dotfiles/kept"), home.at(place)).unwrap();
        for led in ["dotfiles", "dotfiles/kept"] {
            assert_eq!(given(&home, &home.at(led)), Err(NotInPlace::Keys), "{place} to {led}");
        }
        assert_eq!(given(&home, &home.folder("work")), Ok(()), "{place} is elsewhere");
    }
}

#[test]
fn no_app_has_a_folder_that_a_link_among_the_keys_leads_into() {
    let home = Home::new("place-b2-link");
    home.folder(".config/git");
    home.file("dotfiles/git");
    symlink(home.at("dotfiles/git"), home.at(".config/git/config")).unwrap();
    assert_eq!(given(&home, &home.at("dotfiles")), Err(NotInPlace::OtherName));
}

#[test]
fn no_app_has_a_folder_with_another_name_of_a_key() {
    let home = Home::new("place-b3");
    let key = home.file(".ssh/id_ed25519");
    home.file("work/deep/plan");
    assert_eq!(given(&home, &home.at("work")), Ok(()));
    fs::hard_link(key, home.at("work/deep/notes")).unwrap();
    assert_eq!(given(&home, &home.at("work")), Err(NotInPlace::OtherName));
}

/// `swap` is done once between each two steps, in turn, and the
/// app never has a folder that is not the one that was looked at.
fn swapped(name: &str, swap: impl Fn(&Home) + Send + Sync + Clone + 'static) {
    let steps = 6;
    for at in 0..steps {
        for during in [Step::Search, Step::Attach] {
            let home = Arc::new(Home::new(name));
            home.file("team/work/plan");
            home.file(".ssh/id_ed25519");
            home.file("other/work/plan");
            let (mut places, run) = places(&home, &[]);
            let path = home.at("team/work");
            if during == Step::Attach {
                asks(&mut places, &path, Step::Search).unwrap();
            }
            let (in_home, swap) = (Arc::clone(&home), swap.clone());
            let mut was = false;
            places.between = Box::new(move |number| {
                if number == at && !std::mem::replace(&mut was, true) {
                    swap(&in_home);
                }
            });
            let first = asks(&mut places, &path, during);
            // What is no step of attaching was not swapped at.
            let (mut after, mut done) = (Ok(()), first);
            if during == Step::Search {
                after = asks(&mut places, &path, Step::Attach);
            } else if at > 3 {
                assert_eq!((done, run.done().len()), (Ok(()), 1), "{at}");
                continue;
            }
            done = done.and(after);
            assert!(done.is_err(), "swapped at {at} of {during:?}");
            assert_eq!(run.done(), [""; 0], "swapped at {at} of {during:?}");
        }
    }
}

#[test]
fn a_folder_that_is_swapped_for_a_link_at_any_step_is_not_attached() {
    swapped("place-b4", |home| {
        fs::rename(home.at("team/work"), home.at("team/was")).unwrap();
        symlink(home.at(".ssh"), home.at("team/work")).unwrap();
    });
}

#[test]
fn a_folder_that_became_another_between_looking_and_attaching_is_not_attached() {
    let home = Home::new("place-b4-other");
    let work = home.folder("work");
    let (mut places, run) = places(&home, &[]);
    asks(&mut places, &work, Step::Search).unwrap();
    fs::rename(&work, home.at("was")).unwrap();
    home.folder("work");
    assert_eq!(asks(&mut places, &work, Step::Attach), Err(NotInPlace::Moved));
    // One that nobody looked through is not attached either.
    assert_eq!(asks(&mut places, &home.at("was"), Step::Attach), Err(NotInPlace::Moved));
    assert_eq!(run.done(), [""; 0]);
}

#[test]
fn a_folder_whose_folder_is_renamed_at_any_step_is_not_attached() {
    swapped("place-b5", |home| {
        fs::rename(home.at("team"), home.at("was")).unwrap();
        fs::rename(home.at("other"), home.at("team")).unwrap();
    });
}

/// Somebody puts a harmless folder in the place of the one with keys for as
/// long as that is looked at, and has it back in time.
#[test]
fn keys_are_found_in_the_very_folder_and_not_in_one_that_stands_in_for_it() {
    let home = Arc::new(Home::new("place-b5-stands-in"));
    home.file("team/work/keys/id");
    home.file("other/plan");
    symlink(home.at("team/work/keys"), home.at(".gnupg")).unwrap();
    let (mut places, run) = places(&home, &[]);
    let in_home = Arc::clone(&home);
    let moves = |home: &Home, from: &str, to: &str| fs::rename(home.at(from), home.at(to)).unwrap();
    let back = move |home: &Home| {
        if Path::new(&home.at("team/was")).exists() {
            moves(home, "team/work", "other");
            moves(home, "team/was", "team/work");
        }
    };
    places.between = Box::new(move |number| match number {
        2 => {
            moves(&in_home, "team/work", "team/was");
            moves(&in_home, "other", "team/work");
        }
        3 => back(&in_home),
        _ => {}
    });
    for step in [Step::Look, Step::Search, Step::Attach] {
        assert_eq!(asks(&mut places, &home.at("team/work"), step), Err(NotInPlace::Keys));
        back(&home);
    }
    assert_eq!(run.done(), [""; 0]);
}

/// The folder of the keys itself stands at another path while docd opens it
/// there.
#[test]
fn keys_are_known_by_the_folder_that_they_are_in() {
    let home = Arc::new(Home::new("place-b5-known"));
    home.file("work/id_ed25519");
    home.file("other/plan");
    let (mut places, run) = places(&home, &[]);
    let in_home = Arc::clone(&home);
    let moves = |home: &Home, from: &str, to: &str| fs::rename(home.at(from), home.at(to)).unwrap();
    let back = move |home: &Home| {
        if Path::new(&home.at(".ssh")).exists() {
            moves(home, "work", "other");
            moves(home, ".ssh", "work");
        }
    };
    places.between = Box::new(move |number| match number {
        2 => {
            moves(&in_home, "work", ".ssh");
            moves(&in_home, "other", "work");
        }
        3 => back(&in_home),
        _ => {}
    });
    for step in [Step::Look, Step::Search, Step::Attach] {
        assert_eq!(asks(&mut places, &home.at("work"), step), Err(NotInPlace::Keys));
        back(&home);
    }
    assert_eq!(run.done(), [""; 0]);
}

#[test]
fn who_had_a_folder_looked_through_hears_that_it_was_moved_meanwhile() {
    let home = Arc::new(Home::new("place-b5-moved"));
    home.file("work/plan");
    let (mut places, _run) = places(&home, &[]);
    let in_home = Arc::clone(&home);
    places.between = Box::new(move |number| {
        if number == 5 {
            fs::rename(in_home.at("work"), in_home.at("was")).unwrap();
        }
    });
    assert_eq!(asks(&mut places, &home.at("work"), Step::Search), Err(NotInPlace::Moved));
}

#[test]
fn who_chooses_a_folder_by_a_link_hears_that_it_is_one() {
    let home = Home::new("place-b4-link");
    home.file("work/in/plan");
    symlink(home.at("work"), home.at("link")).unwrap();
    for path in ["link", "link/in"] {
        assert_eq!(given(&home, &home.at(path)), Err(NotInPlace::Link), "{path}");
    }
}

#[test]
fn no_app_has_a_folder_whose_name_hides_something() {
    let home = Home::new("place-b12");
    for name in NAMES {
        let path = home.folder(name);
        assert_eq!(given(&home, &path), Err(NotInPlace::Hidden), "{name:?}");
        assert_eq!(given(&home, &home.folder(&format!("{name}/in"))), Err(NotInPlace::Hidden));
    }
    for name in ["Bilder 2026", "Проекты", "作業", "👩\u{200d}💻"] {
        assert_eq!(given(&home, &home.folder(name)), Ok(()), "{name}");
    }
}

const NAMES: [&str; 9] = [
    "Pictures\n",
    "Pic\ttures",
    "\u{202e}serutciP",
    "Pictures\u{200b}",
    "\u{2066}Pictures\u{2069}",
    "Pic\u{ad}tures",
    "Pictures\u{fe0f}",
    "\u{feff}Pictures",
    "Pictures\u{3164}",
];

#[test]
fn no_app_has_a_folder_on_a_drive_or_on_another_computer() {
    let home = Home::new("place-b17");
    let work = home.folder("work");
    // The home is on another filesystem than the folder: as the kernel has it,
    // whatever the path says.
    let (mut places, run) = places(&home, &[]);
    places.fixed = vec![filesystem("/proc").unwrap()];
    for step in [Step::Look, Step::Search, Step::Attach] {
        assert_eq!(asks(&mut places, &work, step), Err(NotInPlace::Drive));
    }
    assert_eq!(run.done(), [""; 0]);
}

#[test]
fn a_folder_is_looked_through_only_for_as_long_as_somebody_waits() {
    let home = Home::new("place-b20");
    fs::hard_link(home.file(".netrc"), home.at("elsewhere")).unwrap();
    for name in 0..1200 {
        home.file(&format!("work/{name}"));
    }
    let work = home.at("work");
    let (mut places, run) = places(&home, &[]);
    let folder = || OwnedFd::from(Dir::open(&work).unwrap());
    let asked = InPlace { number: 1, path: work.clone(), step: Step::Search };
    assert_eq!(places.does(&asked, folder(), &|| false), Err(NotInPlace::TooLarge));
    assert_eq!(
        asks(&mut places, &work, Step::Attach),
        Err(NotInPlace::Moved),
        "not looked through"
    );
    assert_eq!(run.done(), [""; 0]);
    assert_eq!(gives(&mut places, &work), Ok(()));
}

#[test]
fn a_folder_that_the_app_can_change_already_is_not_attached_again() {
    let home = Home::new("place-overlap");
    let documents = (home.folder("documents"), true);
    let music = (home.folder("music"), false);
    let (mut places, run) = places(&home, &[documents, music]);
    assert_eq!(gives(&mut places, &home.folder("documents/plans")), Ok(()));
    assert_eq!(run.done(), [""; 0]);
    let why = Err(NotInPlace::ToRead);
    assert_eq!(asks(&mut places, &home.folder("music/old"), Step::Look), why);
    assert_eq!(gives(&mut places, &home.folder("music/old")), why);
    // One that the app has in place, one in it, and one around it.
    let code = home.folder("work/team/code");
    for path in [code.clone(), code.clone(), home.folder("work/team/code/in")] {
        assert_eq!(gives(&mut places, &path), Ok(()));
    }
    assert_eq!(run.done(), ["attach code"]);
    assert_eq!(gives(&mut places, &home.at("work/team")), Ok(()));
    assert_eq!(run.done(), ["detach code", "attach team"]);
    // The kernel refuses the outer one: the app keeps what it had.
    *run.fails.lock().unwrap() = Some(home.at("work"));
    assert_eq!(gives(&mut places, &home.at("work")), Err(NotInPlace::Failed));
    assert_eq!(run.done(), ["detach team", "attach team"]);
    assert_eq!(places.taken_back(&code), Ok(()));
    assert_eq!(run.done(), [""; 0], "it has the one around it still");
    assert_eq!(places.taken_back(&home.at("work/team")), Ok(()));
    assert_eq!(run.done().len(), 1, "the app ends");
}

/// An app asks for all that it has at once as it starts, and docd for each in
/// its turn.
#[test]
fn folders_are_looked_through_side_by_side_and_each_is_attached_once() {
    let home = Home::new("place-side");
    let (one, two) = (home.folder("one"), home.folder("two"));
    let (mut places, run) = places(&home, &[]);
    for (path, step) in [
        (&one, Step::Search),
        (&two, Step::Search),
        (&home.folder("three"), Step::Look),
        (&one, Step::Attach),
        (&two, Step::Attach),
    ] {
        assert_eq!(asks(&mut places, path, step), Ok(()), "{path} {step:?}");
    }
    assert_eq!(run.done(), ["attach one", "attach two"]);
    assert_eq!(places.paths().collect::<Vec<_>>(), [&one, &two]);
    assert_eq!(asks(&mut places, &one, Step::Attach), Err(NotInPlace::Moved), "once more");
}

#[test]
fn a_folder_that_is_taken_back_while_it_is_attached_is_not() {
    let home = Home::new("place-b9-between");
    let work = home.folder("work");
    let (mut places, run) = places(&home, &[]);
    asks(&mut places, &work, Step::Search).unwrap();
    assert_eq!(places.taken_back(&work), Ok(()));
    assert_eq!(asks(&mut places, &work, Step::Attach), Err(NotInPlace::Moved));
    assert_eq!(run.done(), [""; 0]);
}

#[test]
fn a_folder_is_not_taken_back_while_some_of_the_app_runs_on() {
    let home = Home::new("place-b9-stays");
    let work = home.folder("work");
    let (mut places, run) = places(&home, &[]);
    gives(&mut places, &work).unwrap();
    run.stays.store(true, Ordering::Relaxed);
    assert_eq!(places.taken_back(&work), Err(NotInPlace::Failed));
    assert_eq!(places.taken_back(&home.folder("other")), Ok(()), "it never had that one");
    run.stays.store(false, Ordering::Relaxed);
    assert_eq!(places.taken_back(&work), Ok(()));
}

/// The app keeps the folder under its old path. What is at that path by now is
/// another folder, which it has only once the person gives it that.
#[test]
fn a_folder_in_one_that_was_renamed_is_attached_in_its_place() {
    let home = Home::new("place-b18");
    let work = home.folder("work");
    let (mut places, run) = places(&home, &[]);
    gives(&mut places, &work).unwrap();
    fs::rename(&work, home.at("was")).unwrap();
    let inner = home.folder("work/in");
    assert_eq!(gives(&mut places, &inner), Ok(()));
    assert_eq!(run.done(), ["attach work", "detach work", "attach in"]);
    // It may have the first one open still.
    assert_eq!(places.taken_back(&work), Ok(()));
    assert_eq!(run.done().len(), 1, "the app ends");
}

#[test]
fn a_folder_around_one_that_the_app_was_given_is_refused() {
    let home = Home::new("place-around");
    let (mut places, _) = places(&home, &[(home.folder("work/shared"), true)]);
    assert_eq!(gives(&mut places, &home.at("work")), Err(NotInPlace::Around));
}

#[test]
fn an_app_has_64_folders_in_place_at_the_most() {
    let home = Home::new("place-many");
    let (mut places, _) = places(&home, &[]);
    for number in 0..IN_PLACE_MAX {
        assert_eq!(gives(&mut places, &home.folder(&format!("work/{number}"))), Ok(()));
    }
    assert_eq!(gives(&mut places, &home.folder("one-more")), Err(NotInPlace::TooMany));
    assert_eq!(gives(&mut places, &home.at("work")), Ok(()), "in the place of them all");
    assert_eq!(gives(&mut places, &home.at("one-more")), Ok(()));
}

#[test]
fn another_folder_at_the_path_of_one_in_place_takes_its_place() {
    let home = Home::new("place-again");
    let work = home.folder("work");
    let (mut places, run) = places(&home, &[]);
    gives(&mut places, &work).unwrap();
    fs::rename(&work, home.at("was")).unwrap();
    home.folder("work");
    assert_eq!(gives(&mut places, &work), Ok(()));
    assert_eq!(run.done(), ["attach work", "detach work", "attach work"]);
}
