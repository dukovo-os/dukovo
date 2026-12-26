// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 85 questions of the crate `finding`, asked of the index: it finds
//! what a walk finds, in the same order.

#![forbid(unsafe_code)]

#[path = "../../finding/tests/home/mod.rs"]
mod home;

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use findd::bell::line;
use findd::inside::Plain;
use findd::keeper::{Keeper, Times};
use findd::power::{Places, Power};
use findd::questions::{Asker, Index, Known};
use findd::rules::Rules;
use findd::shared::Shared;
use findd::store::Store;
use finding::ask::{Answer, Does, Find, Inside, MOST, Row};
use finding::question::Question;
use home::{Asked, Home, questions};

/// The index of `home`, once all is in it, in the file `file`.
fn kept(home: &Home, file: PathBuf) -> Arc<Shared> {
    let rules =
        Rules { on: true, home: home.path(""), inside: true, on_battery: true, ..Rules::default() };
    let shared = Arc::new(Shared::new(file, rules, Box::new(Plain), Box::new(Vec::new)));
    let nowhere = PathBuf::from("/no/such/folder");
    let places = Places { supplies: nowhere.clone(), changes: nowhere.clone(), saving: nowhere };
    let times = Times { unchanged: Duration::ZERO, rests: 0, ..Times::default() };
    let (tells, told) = line().unwrap();
    let keeper = Keeper::new(shared.clone(), told, Power::new(places), times);
    let keeps = std::thread::spawn(|| keeper.run());
    while shared.status().does != Does::Keeps {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(tells);
    keeps.join().unwrap();
    shared
}

/// What the index finds, in the order in which it is shown.
fn found(
    home: &Home,
    shared: &Shared,
    store: &Store,
    known: &mut Known,
    asked: &Asked,
) -> Vec<String> {
    let folders = vec![home.path(&asked.folder)];
    let find = Find {
        question: Question::read(&asked.typed),
        folders: folders.clone(),
        inside: if asked.inside { Inside::All } else { Inside::No },
        hidden: false,
        most: MOST,
    };
    let shelf = |asks: &mut dyn FnMut(&findd::shelf::Shelf)| shared.with_shelf((1, store), asks);
    let index = Index { store, shelf: &shelf, known, unread: 0, half: false };
    let rules = shared.rules();
    let mut asker = Asker { rules: &rules, reads: &Plain, index: Some(index) };
    let mut rows: Vec<Row> = Vec::new();
    let last = asker.find(&find, home::now(), &mut |answer| {
        if let Answer::Found(more) = answer {
            rows.extend(more);
        }
        ControlFlow::Continue(())
    });
    let Ok(Answer::Done(done)) = last else { panic!("{} is answered {last:?}", asked.typed) };
    assert_eq!(done.found, rows.len() as u64, "{}", asked.typed);
    // Hidden folders are in no index.
    assert_eq!(done.walked.is_empty(), !asked.folder.starts_with('.'), "{}", asked.typed);
    rows.sort_by_cached_key(|row| (row.rank(&find.question, &find.folders), row.path.clone()));
    rows.iter().map(|row| home.name(&row.path)).collect()
}

#[test]
fn the_index_answers_each_question_as_a_walk_does() {
    let home = Home::new("index");
    let file = PathBuf::from(home.path("") + "-index");
    let shared = kept(&home, file.clone());
    let store = Store::open_to_read(&file).unwrap();
    let mut known = Known::default();
    let mut wrong = String::new();
    for asked in &questions() {
        if let Err(difference) = asked.check(&found(&home, &shared, &store, &mut known, asked)) {
            wrong.push_str(&difference);
        }
    }
    drop(store);
    findd::store::throw_away(&file).unwrap();
    assert!(wrong.is_empty(), "\n{wrong}");
}
