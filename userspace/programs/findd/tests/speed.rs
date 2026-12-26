// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How fast 200,000 names are taken into the index and found in it. It is
//! run by hand, with the programs built as they ship:
//!
//! ```text
//! cargo test --release -p findd --test speed -- --ignored --nocapture
//! ```

#![forbid(unsafe_code)]

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use findd::bell::line;
use findd::inside::Plain;
use findd::keeper::{Keeper, Times};
use findd::power::{Places, Power};
use findd::questions::{Asker, Index, Known};
use findd::rules::Rules;
use findd::shared::Shared;
use findd::store::Store;
use finding::ask::{Answer, Does, Find, Inside};
use finding::question::Question;

const FOLDERS: usize = 20_000;
const FILES: usize = 180_000;

/// Words that names and texts are made of.
const WORDS: [&str; 24] = [
    "april", "budget", "car", "draft", "family", "garden", "house", "invoice", "january", "letter",
    "meeting", "notes", "offer", "photo", "plan", "receipt", "report", "school", "summer", "tax",
    "team", "trip", "video", "work",
];
const ENDINGS: [&str; 6] = ["jpg", "txt", "pdf", "ods", "mp3", "png"];

/// The next of a row of numbers that look like chance.
fn next(state: &mut u64) -> usize {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    usize::try_from(*state >> 33).unwrap()
}

/// The memory this program has now, in megabytes.
fn memory() -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kilobytes = line.and_then(|line| line.trim().trim_end_matches(" kB").parse::<u64>().ok());
    kilobytes.unwrap_or_default() / 1_000
}

fn fill(home: &Path) {
    let mut chance = 26;
    let mut folders = vec![home.to_owned()];
    while folders.len() < FOLDERS {
        let above = &folders[next(&mut chance) % folders.len()];
        let name = format!("{} {}", WORDS[next(&mut chance) % 24], folders.len());
        let folder = above.join(name);
        fs::create_dir_all(&folder).unwrap();
        folders.push(folder);
    }
    for at in 0..FILES {
        let folder = &folders[next(&mut chance) % folders.len()];
        let mut word = || WORDS[next(&mut chance) % 24];
        let name = format!("{} {} {at}", word(), word());
        let text = (at % 6 == 1).then(|| (0..200).map(|_| word()).collect::<Vec<_>>().join(" "));
        let path = folder.join(format!("{name}.{}", ENDINGS[at % 6]));
        fs::write(path, text.unwrap_or_default()).unwrap();
    }
}

#[test]
#[ignore = "a measurement, not a rule"]
fn two_hundred_thousand_names_are_found_at_each_letter() {
    let top = std::env::temp_dir().join(format!("findd-speed-{}", std::process::id()));
    let home = top.join("home");
    fs::create_dir_all(&home).unwrap();
    fill(&home);
    let rules = Rules {
        on: true,
        home: home.to_str().unwrap().to_owned(),
        inside: true,
        on_battery: true,
        ..Rules::default()
    };
    let file = top.join("index");
    let shared = Shared::new(file.clone(), rules.clone(), Box::new(Plain), Box::new(Vec::new));
    let shared = Arc::new(shared);
    let nowhere = PathBuf::from("/no/such/folder");
    let places = Places { supplies: nowhere.clone(), changes: nowhere.clone(), saving: nowhere };
    let times = Times { unchanged: Duration::ZERO, rests: 0, ..Times::default() };
    println!("before: {} MB", memory());
    let (tells, told) = line().unwrap();
    let keeper = Keeper::new(shared.clone(), told, Power::new(places), times);
    let since = Instant::now();
    let keeps = std::thread::spawn(|| keeper.run());
    let mut names = false;
    loop {
        let status = shared.status();
        if !names && matches!(status.does, Does::Inside | Does::Keeps) {
            println!("{} names in {:?}, {} MB", status.names, since.elapsed(), memory());
            names = true;
        }
        if status.does == Does::Keeps && status.unread == 0 {
            println!("{} files read in {:?}", status.read, since.elapsed());
            println!("the index has {} MB", status.bytes / 1_000_000);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("at rest: {} MB", memory());

    let store = Store::open_to_read(&file).unwrap();
    let since = Instant::now();
    shared.with_shelf((1, &store), |_| ()).unwrap();
    println!("made ready in {:?}, {} MB", since.elapsed(), memory());
    let mut known = Known::default();
    for typed in ["t", "ta", "tax", "tax r", "tax report 1", "qx", "kind:picture tax", "budgat"] {
        for inside in [Inside::No, Inside::Index] {
            let shelf =
                |asks: &mut dyn FnMut(&findd::shelf::Shelf)| shared.with_shelf((1, &store), asks);
            let index =
                Index { store: &store, shelf: &shelf, known: &mut known, unread: 0, half: false };
            let mut asker = Asker { rules: &rules, reads: &Plain, index: Some(index) };
            let question = Question::read(typed);
            let find = Find { question, inside, most: 200, ..Find::default() };
            let since = Instant::now();
            let mut first = None;
            let last = asker.find(&find, 1_800_000_000, &mut |_| {
                first.get_or_insert_with(|| since.elapsed());
                ControlFlow::Continue(())
            });
            let Ok(Answer::Done(done)) = last else { panic!("{last:?}") };
            let all = since.elapsed();
            println!("{typed:18} {inside:?}: {} in {first:?}, all in {all:?}", done.found);
        }
    }
    drop(store);
    shared.drop_shelf();
    println!("the names dropped: {} MB", memory());
    drop(tells);
    keeps.join().unwrap();
    fs::remove_dir_all(&top).unwrap();
}
