// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thing the reader is on, as a page of text: what the review keys
//! walk, and what a braille display shows.
//!
//! A terminal and a text are their own rows, with the cursor where the
//! program has it. Anything else is a row that says what it is, with
//! the things within it under that and the cursor on the one the
//! keyboard is on (`reading::says::rows`). The rules that read a page
//! are the consoles' (`reading::rules`), so a shell reads the same in a
//! terminal as on a console.

use display::loan::reader::{ROWS_MAX, Screen};
use reading::Page;
use reading::tree::{Role, State, Tree};

/// A page of text, with its cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    rows: Vec<String>,
    /// The cursor's column and row.
    cursor: (usize, usize),
    /// Whether the rows are a program's own text, which it writes and
    /// moves a cursor in: a terminal's or a text's.
    text: bool,
    /// Whether the program names what has its focus itself.
    names: bool,
}

impl Sheet {
    /// The page of the node `id` of `tree`.
    pub fn of(tree: &Tree, id: u32) -> Sheet {
        let (rows, x, y) = reading::says::rows(tree, id);
        let node = tree.node(id);
        let own = |role| matches!(role, Role::Terminal | Role::Text);
        // What a protected node holds is never read, sent or not.
        let text = node.is_some_and(|node| {
            own(node.role) && !node.lines.is_empty() && !node.is(State::Protected)
        });
        let names = node.is_some_and(|node| node.is(State::NamesItself));
        Sheet { rows, cursor: (x, y), text, names }
    }

    /// A page of the one row `row`: a window that says nothing of what
    /// it holds, or the desktop with no window.
    pub fn row(row: &str) -> Sheet {
        Sheet { rows: vec![row.to_owned()], ..Sheet::default() }
    }

    /// Whether the page is a program's own text.
    pub fn is_text(&self) -> bool {
        self.text
    }

    /// The page as a braille display is given it: the rows around the
    /// cursor's, when there are more than a text screen holds.
    pub fn screen(&self) -> Screen {
        let (x, y) = self.cursor;
        let most = ROWS_MAX as usize;
        // The cursor's row is the last that shows then, unless the rows
        // end before as many as a screen holds come after the first.
        let first = (y + 1).saturating_sub(most).min(self.rows.len().saturating_sub(most));
        Screen::of(&self.rows[first..], x, y - first)
    }
}

impl Page for Sheet {
    fn cols(&self) -> usize {
        let widest = self.rows.iter().map(|row| row.chars().count()).max().unwrap_or(0);
        widest.max(self.cursor.0 + 1)
    }

    fn rows(&self) -> usize {
        self.rows.len().max(1)
    }

    fn position(&self) -> (usize, usize) {
        self.cursor
    }

    fn row_text(&self, y: usize) -> String {
        self.rows.get(y).cloned().unwrap_or_default()
    }

    fn names_itself(&self) -> bool {
        self.names
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::Update;

    use super::*;

    fn tree(json: &str) -> Tree {
        let mut tree = Tree::default();
        tree.apply(Update::read(json.as_bytes()).expect("an update"));
        tree
    }

    #[test]
    fn a_terminal_is_its_rows_with_the_cursor_where_the_program_has_it() {
        let tree = tree(
            r#"{"root":1,"focus":2,"nodes":[
                {"id":1,"role":"window","children":[2]},
                {"id":2,"role":"terminal","name":"sh","lines":["$ ls","notes.txt","$ "],
                 "caret":[2,2]}]}"#,
        );
        let sheet = Sheet::of(&tree, 2);
        assert!(sheet.is_text());
        assert_eq!((sheet.cols(), Page::rows(&sheet), sheet.position()), (9, 3, (2, 2)));
        assert_eq!(sheet.row_text(1), "notes.txt");
        assert_eq!(sheet.row_text(7), "");
        let screen = sheet.screen();
        assert_eq!(screen.rows, ["$ ls", "notes.txt", "$ "]);
        assert_eq!((screen.shape.x, screen.shape.y), (2, 2));
    }

    #[test]
    fn a_thing_that_is_no_text_is_what_is_said_of_it_and_of_the_things_within_it() {
        let tree = tree(
            r#"{"root":1,"focus":4,"nodes":[
                {"id":1,"role":"window","children":[2]},
                {"id":2,"role":"list","name":"Files","children":[3,4]},
                {"id":3,"role":"item","name":"a.txt"},
                {"id":4,"role":"item","name":"b.txt"}]}"#,
        );
        let sheet = Sheet::of(&tree, 4);
        assert!(!sheet.is_text());
        let screen = sheet.screen();
        assert_eq!(screen.rows, ["Files, list", "a.txt, 1 of 2", "b.txt, 2 of 2"]);
        assert_eq!((screen.shape.x, screen.shape.y), (0, 2));
    }

    #[test]
    fn a_protected_text_is_never_a_page_of_what_it_holds() {
        let tree = tree(
            r#"{"root":1,"focus":2,"nodes":[
                {"id":1,"role":"window","children":[2]},
                {"id":2,"role":"text","name":"Passphrase","states":["protected"],
                 "value":"hunter2","lines":["hunter2"],"caret":[0,7]}]}"#,
        );
        let sheet = Sheet::of(&tree, 2);
        assert!(!sheet.is_text());
        let shown = sheet.screen().rows.join("\n");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("Passphrase"), "{shown}");
    }

    #[test]
    fn of_more_rows_than_a_display_is_given_those_around_the_cursor_show() {
        let lines: Vec<String> = (0..250).map(|line| format!("\"line {line}\"")).collect();
        let json = format!(
            r#"{{"root":1,"focus":1,"nodes":[{{"id":1,"role":"terminal",
                "lines":[{}],"caret":[180,3]}}]}}"#,
            lines.join(",")
        );
        let sheet = Sheet::of(&tree(&json), 1);
        let screen = sheet.screen();
        assert_eq!(screen.rows.len(), 100);
        assert_eq!(screen.rows[0], "line 81");
        // The cursor's row is the last that shows.
        assert_eq!((screen.shape.x, screen.shape.y), (3, 99));
        assert_eq!(screen.rows[99], "line 180");
        // The review keys walk every row.
        assert_eq!(Page::rows(&sheet), 250);
    }

    #[test]
    fn a_page_of_one_row_stands_for_what_says_nothing_of_itself() {
        let sheet = Sheet::row("Notes, window");
        assert_eq!(sheet.screen().rows, ["Notes, window"]);
        assert_eq!((sheet.cols(), Page::rows(&sheet), sheet.position()), (13, 1, (0, 0)));
        assert_eq!(Sheet::default().screen().rows, [""]);
    }
}
