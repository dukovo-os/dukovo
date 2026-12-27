// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whatever is done to code in whatever order, the editor shows the text the
//! app has, and undoing all of it brings back what was there.

use super::{Do, Source, text};
use crate::access::Role;
use crate::style::Token;
use crate::{Decoration, Decorations, Folds, Indent, Standard};

/// Numbers that look like chance and are the same in every run.
struct Chance(u64);

impl Chance {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
        (self.0 >> 33) as usize % bound
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

const CODE: &str = "a {\n  b(\"ä\") {\r\n    c 👍🏽\n\n\t}\n  - d\n}\r\n  e {\n   שלום f\n }\n";

const KEYS: [&str; 34] = [
    "Enter",
    "Enter",
    "Tab",
    "Tab",
    "Shift+Tab",
    "Backspace",
    "Delete",
    "Left",
    "Right",
    "Up",
    "Down",
    "Home",
    "End",
    "Shift+Left",
    "Shift+Right",
    "Shift+Up",
    "Shift+Down",
    "Shift+End",
    "Ctrl+Left",
    "Ctrl+Shift+Right",
    "Ctrl+/",
    "Ctrl+D",
    "Ctrl+Shift+K",
    "Ctrl+Shift+Up",
    "Ctrl+Shift+Down",
    "Ctrl+Backspace",
    "Ctrl+Z",
    "Ctrl+Shift+Z",
    "Ctrl+Home",
    "Ctrl+End",
    "Ctrl+Alt+[",
    "Ctrl+Alt+]",
    "F3",
    "Ctrl+A",
];

const TYPED: [&str; 16] = [
    "(", ")", "{", "}", "\"", "ä", "👍🏽", "e", "\u{301}", " ", "\t", "-", "§", "¤", "ש", "\u{200d}",
];

const PUT: [&str; 8] = ["", "\n", "x\r\ny", "{\n  z\n", "\u{301}", "é", "\n\n", "  "];

/// Does `steps` things to `CODE`, after each of which what the editor shows
/// is what the app has, and undoes and redoes all of them.
fn done(seed: u64, steps: usize) {
    let mut source = Source::new(CODE).dressed(|_, editor| {
        editor
            .indent(Indent::Spaces(2))
            .pairs([('(', ')'), ('{', '}'), ('"', '"')])
            .comments(Some("//"), None)
            .lists(true)
            .wrap(true)
            .line_numbers(true)
            .folds(&Folds::by_indentation())
    });
    let marks =
        [(0..1), (6..14), (20..24)].map(|range| Decoration::new(range).color(Token::Accent));
    source.decorations = Some(Decorations::new(&source.text, marks));
    let shared = source.now.clone();
    let mut chance = Chance(seed);
    let mut app = source.shown();
    app.resize(160, 200);
    app.press("Ctrl+F");
    app.type_text("e|");
    app.click(Role::ToggleButton, "Pattern");
    app.press("Escape");
    let mut log = Vec::new();
    for _ in 0..steps {
        match chance.below(12) {
            0..=4 => {
                let key = chance.of(&KEYS);
                log.push(format!("{key:?}"));
                app.press(key);
            }
            5..=6 => {
                let typed = chance.of(&TYPED);
                log.push(format!("type {typed:?}"));
                app.type_text(typed);
            }
            7 | 8 => {
                let now = shared.borrow().clone();
                let mut ends = [chance.below(now.len() + 1), chance.below(now.len() + 1)];
                if chance.below(2) == 0 {
                    ends[1] = ends[0];
                }
                ends.sort_unstable();
                let [start, end] = ends.map(|at| now.floor_char_boundary(at));
                let put = chance.of(&PUT);
                log.push(format!("put {start}..{end} {put:?}"));
                app.run(Do::Put(start..end, put.to_owned()));
            }
            9 | 10 => {
                let (composed, written) = (chance.of(&TYPED), chance.of(&TYPED));
                log.push(format!("compose {composed:?} and write {written:?}"));
                app.compose(composed);
                app.commit(written);
            }
            _ => {
                log.push("fold all".to_owned());
                app.run_standard(Standard::FoldAll);
            }
        }
        app.settle();
        let now = shared.borrow().clone();
        assert_eq!(text(&mut app), now, "{log:?}");
    }
    while !app.redo_names().is_empty() {
        app.press("Ctrl+Shift+Z");
    }
    let last = text(&mut app);
    while !app.undo_names().is_empty() {
        app.press("Ctrl+Z");
    }
    assert_eq!(text(&mut app), CODE, "{log:?}");
    while !app.redo_names().is_empty() {
        app.press("Ctrl+Shift+Z");
    }
    assert_eq!(text(&mut app), last, "{log:?}");
}

#[test]
fn the_editor_shows_what_the_app_has_whatever_is_done() {
    for seed in 0..6 {
        done(seed, 60);
    }
}
