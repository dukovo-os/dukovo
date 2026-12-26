// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 85 questions of a person who looks for their files, and what stands
//! first for each.

#![forbid(unsafe_code)]

mod home;

use std::ops::ControlFlow;

use finding::question::Question;
use finding::text::PlainText;
use finding::walk::{Inside, Look, walk};
use home::{Asked, Home, questions};

/// What a walk finds, in its order.
fn walked(home: &Home, asked: &Asked) -> Vec<String> {
    let folder = home.path(&asked.folder);
    let mut rows = Vec::new();
    let mut plain = PlainText;
    let inside: Option<&mut dyn Inside> = if asked.inside { Some(&mut plain) } else { None };
    let question = Question::read(&asked.typed);
    let look = Look {
        folder: &folder,
        without: &[],
        hidden: false,
        question: &question,
        now: home::now(),
    };
    let near = walk(&look, inside, &mut |step| {
        rows.extend(step.rows);
        ControlFlow::Continue(())
    });
    rows.extend(near.unwrap());
    rows.sort_by_cached_key(|row| {
        (row.rank(&question, std::slice::from_ref(&folder)), row.path.clone())
    });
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
    assert_eq!(questions.len(), 85);
}
