// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 80 questions of a person who looks for their files, and what stands
//! first for each.

mod home;

use std::fs::File;
use std::ops::ControlFlow;
use std::path::Path;

use finding::question::Question;
use finding::text;
use finding::walk::{Inside, walk};
use home::{Asked, Home, questions};

struct Plain;

impl Inside for Plain {
    fn text(&mut self, path: &Path, _: &str) -> Option<String> {
        let read = text::plain(&File::open(path).ok()?, 1 << 20);
        read.ok().flatten().map(|(text, _)| text)
    }
}

/// What a walk finds, in its order.
fn walked(home: &Home, asked: &Asked) -> Vec<String> {
    let folder = home.path(&asked.folder);
    let mut rows = Vec::new();
    let mut plain = Plain;
    let inside: Option<&mut dyn Inside> = if asked.inside { Some(&mut plain) } else { None };
    let question = Question::read(&asked.typed);
    let near = walk(&folder, &question, home::now(), inside, &mut |step| {
        rows.extend(step.rows);
        ControlFlow::Continue(())
    });
    rows.extend(near.unwrap());
    rows.sort_by_cached_key(|row| (row.rank(std::slice::from_ref(&folder)), row.path.clone()));
    rows.iter().map(|row| home.name(&row.path)).collect()
}

#[test]
fn each_question_finds_its_files_in_their_order() {
    let home = Home::new("walk");
    let questions = questions();
    let mut wrong = String::new();
    for asked in &questions {
        let found = walked(&home, asked);
        if let Err(difference) = asked.check(&found) {
            wrong.push_str(&difference);
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    assert_eq!(questions.len(), 80);
}
