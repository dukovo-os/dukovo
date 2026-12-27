// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening and saving: the same bytes come back, whatever the file is
//! written in, and nothing is lost when a save cannot be.

use dukui::Edit;
use dukui::document::{Encoding, LineEnding};

use super::super::commands::{Code, Ends};
use super::*;
use crate::file::{LEGACY, UNICODE, encoding};

#[test]
fn a_file_that_is_not_there_is_begun_and_made_by_the_first_save() {
    let mut app = editor();
    let folder = app.test_folder();
    let file = folder.file("plan.txt", "");
    fs::remove_file(file.path()).unwrap();
    open(&mut app, &file);
    app.expect(Role::Label, "New file");
    app.type_text("First");
    save(&mut app);
    app.expect(Role::Label, "Saved");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), "First");
}

#[test]
fn a_file_opens_at_a_line_also_where_it_is_open_already() {
    let mut app = editor();
    let folder = app.test_folder();
    let file = folder.file("notes.txt", "one\ntwo\nthree\n");
    let stands = |app: &mut TestApp| app.find(Role::Button, "Go to line…").value();
    app.open_file_at(&file, 3);
    is_read(&mut app);
    assert_eq!(stands(&mut app), "Ln 3, Col 1");
    app.open_file_at(&file, 2);
    app.settle();
    wait_for(&mut app, "line 2", |app| stands(app) == "Ln 2, Col 1");
    assert_eq!(app.windows(), 1);
}
#[test]
fn a_change_that_is_undone_gives_the_same_bytes_in_every_encoding_and_line_ending() {
    let words = |name: &str| match name {
        "windows-1251" | "koi8-r" => "Привет, мир и всем привет",
        "windows-1253" => "Καλημέρα κόσμε και σε όλους",
        "windows-1255" => "שלום עולם וגם לכולם",
        "windows-1256" => "مرحبا بالعالم وللجميع",
        "shift_jis" => "こんにちは世界、みなさん",
        "gb18030" => "你好，世界，大家好",
        "big5" => "你好，世界，大家早安",
        "euc-kr" => "안녕하세요 세계 여러분",
        "windows-1254" => "Günaydın dünya, iyi akşamlar",
        "windows-1250" => "Dobrý večer, světe, příliš žluťoučký",
        _ => "Café, naïve façade, déjà vu",
    };
    let endings = [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr];
    for name in UNICODE.iter().chain(&LEGACY) {
        for ending in endings {
            for last in ["", "\n"] {
                let text = format!("{0}\n{0}{last}", words(name));
                let bytes = TextDocument::from(&*text).encode(encoding(name), ending).unwrap();
                let (mut app, _folder, file) = editor_of("letter.txt", &bytes);
                // A legacy encoding is guessed, or the person says it.
                if matches!(encoding(name), Encoding::Legacy(_)) {
                    app.run(EditorCommand::ReadAgain(Code((*name).into())));
                    app.settle();
                }
                type_at_end(&mut app, "x");
                save(&mut app);
                assert_ne!(file.bytes(), bytes, "{name} {ending:?} {last:?}");
                app.press("Ctrl+Z");
                save(&mut app);
                assert_eq!(file.bytes(), bytes, "{name} {ending:?} {last:?}");
            }
        }
    }
}

#[test]
fn a_text_without_a_file_asks_where_it_goes() {
    let mut app = editor();
    app.type_text("Milk");
    let folder = app.test_folder();
    let place = folder.path().join("Groceries.md");
    save(&mut app);
    app.answer_file_chooser([&place]);
    is_saved(&mut app);
    assert_eq!(fs::read(&place).unwrap(), b"Milk");
    assert_eq!(app.window(0).title(), "Groceries.md");
    app.expect(Role::PopupButton, "Markdown");
}

#[test]
fn save_as_leaves_the_first_file_alone() {
    let (mut app, folder, file) = editor_of("one.txt", "one");
    type_at_end(&mut app, "!");
    app.press("Ctrl+Shift+S");
    app.answer_file_chooser([folder.path().join("two.txt")]);
    is_saved(&mut app);
    assert_eq!(file.bytes(), b"one");
    assert_eq!(fs::read(folder.path().join("two.txt")).unwrap(), b"one!");
}

#[test]
fn a_file_another_program_changed_is_not_written_over_without_asking() {
    let (mut app, _folder, file) = editor_of("one.toml", "one");
    type_at_end(&mut app, "!");
    file.write("another");
    save(&mut app);
    assert_eq!(file.bytes(), b"another");
    app.click(Role::Button, "Keep mine");
    is_saved(&mut app);
    assert_eq!(file.bytes(), b"one!");
}

#[test]
fn a_letter_that_the_encoding_lacks_is_said_and_nothing_is_written() {
    let bytes = [b"Caf\xe9 du monde ".repeat(8), b"\n".to_vec()].concat();
    let (mut app, _folder, file) = editor_of("menu.txt", &bytes);
    app.expect(Role::PopupButton, "Western (Windows-1252)");
    type_at_end(&mut app, "ă");
    save(&mut app);
    assert_eq!(file.bytes(), bytes);
    app.find_containing(Role::Status, "Western (Windows-1252) has no “ă”.");
    app.find(Role::Button, "Go to it");
    app.click(Role::Button, "Save as UTF-8");
    is_saved(&mut app);
    assert_eq!(file.bytes(), format!("{}\nă", "Café du monde ".repeat(8)).as_bytes());
    app.expect(Role::PopupButton, "UTF-8");
}

#[test]
fn line_endings_change_with_the_next_save_and_undo_takes_them_back() {
    let (mut app, _folder, file) = editor_of("one.toml", "a\nb\r\nc\n");
    app.expect(Role::PopupButton, "Mixed endings");
    app.run(EditorCommand::EndLines(Ends::Both));
    save(&mut app);
    assert_eq!(file.bytes(), b"a\r\nb\r\nc\r\n");
    app.press("Ctrl+Z");
    save(&mut app);
    assert_eq!(file.bytes(), b"a\nb\r\nc\n");
}

#[test]
fn a_file_that_is_no_text_opens_for_reading_alone_when_the_person_says_so() {
    let bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let (mut app, _folder, file) = editor_of("picture.txt", bytes);
    app.expect(Role::Status, "This is not a text file.");
    app.click(Role::Button, "Open anyway");
    is_read(&mut app);
    app.expect(Role::Label, "Only for reading");
    app.find_containing(Role::Status, "This is not a text file, so it is only for reading.");
    app.press("Ctrl+End");
    app.type_text("x");
    assert!(!app.window(0).is_edited());
    assert_eq!(file.bytes(), bytes);
}

#[test]
fn a_file_whose_folder_is_gone_says_so() {
    let mut app = editor();
    let folder = app.test_folder();
    let file = folder.file("plans/one.txt", "one");
    fs::remove_dir_all(file.path().parent().unwrap()).unwrap();
    open(&mut app, &file);
    app.find_containing(Role::Heading, "could not be opened");
}

#[test]
fn spaces_at_the_ends_of_lines_go_with_a_save_when_the_person_prefers_so() {
    let prefs = Prefs { trims: true, ends_with_break: true, ..Prefs::default() };
    let (mut app, _folder, file) = editor_of_with(prefs, "one.txt", "a  \nb\t");
    type_at_end(&mut app, "c ");
    save(&mut app);
    assert_eq!(file.bytes(), b"a\nb\tc\n");
}

#[test]
fn what_comes_back_after_a_crash_is_still_written_as_its_file_is() {
    let bytes = [b"Caf\xe9 du monde ".repeat(8), b"\r\n".to_vec()].concat();
    let (mut app, _folder, file) = editor_of("menu.toml", &bytes);
    // The encoding has no such letter, so the file could not hold this.
    type_at_end(&mut app, "ă");
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, crate::app());
    app.settle();
    assert!(text(&mut app).ends_with("\nă"));
    app.expect(Role::PopupButton, "Western (Windows-1252)");
    app.expect(Role::PopupButton, "CRLF");
    app.press("Ctrl+End");
    app.press("Backspace");
    app.type_text("e");
    save(&mut app);
    assert_eq!(file.bytes(), [&bytes[..], b"e"].concat());
}

#[test]
fn a_text_that_no_file_would_be_read_as_comes_back_after_a_crash() {
    let (mut app, _folder, _file) = editor_of("one.toml", "one");
    app.run(EditorCommand::Edit(Edit::replace(3..3, "\0 = 1")));
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, crate::app());
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"one\0 = 1");
}
