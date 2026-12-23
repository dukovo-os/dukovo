// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

fn app(name: &str) -> App {
    App { id: format!("org.example.{}", name.to_lowercase()), name: name.to_owned() }
}

fn program() -> Client {
    Client::Program {
        owner: app("Terminal"),
        terminal: true,
        path: "/system/programs/node".to_owned(),
        command: "node agent.js --watch".to_owned(),
    }
}

fn change() -> Change {
    Change {
        app: app("Notes"),
        does: vec![
            Piece::Words("Move ".to_owned()),
            Piece::Name("Groceries".to_owned()),
            Piece::Words(" to the trash.".to_owned()),
        ],
        lines: vec![Line { label: "Place".to_owned(), value: String::new() }],
        notes: vec![Note::ReadFrom { app: "Mail".to_owned(), ago: 120 }],
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes: true,
        managed: String::new(),
    }
}

fn data(reach: Reach) -> Data {
    Data {
        app: app("Mail"),
        reach,
        program: "grep".into(),
        args: "-r Ada app-data/mail".into(),
        folder: "/users/ada".into(),
    }
}

fn asks(asks: Asks) -> Card {
    Card { client: program(), name: "Assistant".into(), asks }
}

#[test]
fn a_card_reads_as_it_was_written() {
    let offer = Offer {
        app: app("Notes"),
        says: "Keeps your notes.".to_owned(),
        events: String::new(),
        skills: true,
        added: vec!["Export".to_owned()],
    };
    let item = Item {
        name: "Draft 3".to_owned(),
        client: "Terminal's client".to_owned(),
        through: "Set Recipients".to_owned(),
        ago: 172_800,
    };
    let every = [
        Asks::Use { rule: Rule::Never },
        Asks::Grant { query: "notes".to_owned(), apps: vec![offer] },
        Asks::NoMatch { query: "chat".to_owned(), kept: vec!["Grindr".to_owned()] },
        Asks::Change(change()),
        Asks::Read(Read {
            app: app("Notes"),
            reads: change().does,
            lines: Vec::new(),
            notes: Vec::new(),
            stays: true,
            relaxes: true,
        }),
        Asks::Link { address: "https://example.org/".to_owned() },
        Asks::Marked(Marked {
            app: app("Mail"),
            wants: Wants::Send,
            address: None,
            items: vec![item],
            always: true,
        }),
        Asks::Data(data(Reach::Read)),
        Asks::Data(data(Reach::Change)),
        Asks::Data(data(Reach::Snapshot("hourly-1".into()))),
        Asks::Data(data(Reach::Arguments { once: true })),
        Asks::Remotes,
    ];
    for ask in every {
        let card = asks(ask);
        assert_eq!(Card::read(&card.write().unwrap()), Ok(card));
    }
}

#[test]
fn a_card_says_what_it_leaves_out_by_its_default() {
    let short = r#"{"client":{"is":"app","app":{"id":"org.example.a","name":"A"}},
                    "name":"A","asks":{"for":"use"}}"#;
    let card = Card::read(short.as_bytes()).unwrap();
    assert_eq!(card.client, Client::App { app: app("A") });
    assert_eq!(card.asks, Asks::Use { rule: Rule::Allowed });
}

#[test]
fn what_is_no_card_is_refused() {
    let unread = |text: &str| matches!(Card::read(text.as_bytes()), Err(Fault::Unread(_)));
    assert!(unread(""));
    assert!(unread("{}"));
    assert!(unread(r#"{"client":{"is":"friend"},"asks":{"for":"use"}}"#));
    // A field this window server does not know may change what the card
    // means, so it is not passed over.
    assert!(unread(
        r#"{"client":{"is":"app","app":{"id":"a","name":"A"}},"asks":{"for":"use"},"quick":true}"#
    ));
    assert_eq!(Card::read(&vec![b' '; CARD_MOST + 1]), Err(Fault::Long("the card")));
}

#[test]
fn a_card_that_says_nothing_or_too_much_is_refused() {
    let of = |edit: fn(&mut Change)| {
        let mut change = change();
        edit(&mut change);
        asks(Asks::Change(change)).write()
    };
    assert!(of(|_| ()).is_ok());
    assert_eq!(of(|c| c.does.clear()), Err(Fault::Count("words")));
    assert_eq!(
        of(|c| c.does = vec![Piece::Words(" ".to_owned())]),
        Err(Fault::Empty("a sentence"))
    );
    assert_eq!(of(|c| c.app.name.clear()), Err(Fault::Empty("an app's name")));
    assert_eq!(of(|c| c.lines[0].label.clear()), Err(Fault::Empty("an argument's label")));
    assert_eq!(
        of(|c| c.lines[0].value = "a".repeat(VALUE_MOST + 1)),
        Err(Fault::Long("an argument"))
    );
    assert_eq!(
        of(|c| c.lines = vec![c.lines[0].clone(); PARTS_MOST + 1]),
        Err(Fault::Count("arguments"))
    );
    assert_eq!(
        asks(Asks::Grant { query: "x".to_owned(), apps: Vec::new() }).write(),
        Err(Fault::Count("apps"))
    );
}

#[test]
fn a_card_about_an_app_s_data_needs_the_whole_of_its_command() {
    let of = |edit: fn(&mut Data)| {
        let mut data = data(Reach::Snapshot("daily-2".into()));
        edit(&mut data);
        asks(Asks::Data(data)).write()
    };
    assert!(of(|data| data.args.clear()).is_ok(), "a program may have no arguments");
    assert_eq!(of(|data| data.program.clear()), Err(Fault::Empty("a command's program")));
    assert_eq!(of(|data| data.folder.clear()), Err(Fault::Empty("a command's folder")));
    assert_eq!(of(|data| data.app.name.clear()), Err(Fault::Empty("an app's name")));
    let unnamed = of(|data| data.reach = Reach::Snapshot(" ".into()));
    assert_eq!(unnamed, Err(Fault::Empty("a snapshot's name")));
    let long = of(|data| data.args = "a".repeat(VALUE_MOST + 1));
    assert_eq!(long, Err(Fault::Long("a command's arguments")));
}

#[test]
fn a_card_that_tells_of_new_actions_names_them() {
    let of = |app: &str, added: &[&str]| {
        let added = added.iter().map(|&title| title.to_owned()).collect();
        let notes = vec![Note::Offers { app: app.to_owned(), added }];
        asks(Asks::Change(Change { notes, ..change() }))
    };
    let card = of("Notes", &["Export", "Share"]);
    assert_eq!(Card::read(&card.write().unwrap()), Ok(card));
    assert_eq!(of("Notes", &[]).write(), Err(Fault::Count("new actions")));
    assert_eq!(of("Notes", &["Export"; PARTS_MOST + 1]).write(), Err(Fault::Count("new actions")));
    assert_eq!(of("Notes", &[" "]).write(), Err(Fault::Empty("a new action")));
    assert_eq!(of("", &["Export"]).write(), Err(Fault::Empty("an app's name")));
}

#[test]
fn many_long_values_make_a_card_too_long() {
    let mut change = change();
    let line = Line { label: "Text".to_owned(), value: "a".repeat(VALUE_MOST) };
    change.lines = vec![line; 5];
    assert_eq!(asks(Asks::Change(change)).write(), Err(Fault::Long("the card")));
}

#[test]
fn a_program_s_words_stay_on_their_line_and_in_their_order() {
    assert_eq!(plain("Plan.md"), "Plan.md");
    assert_eq!(plain("a\nb\tc\u{2028}d"), "a b c d");
    assert_eq!(plain("red\u{1b}[31m"), "red\\u{1b}[31m");
    // The marks that turn the direction of text.
    let turned = "\u{202e}fdp.\u{2066}exe\u{2069}\u{200f}\u{61c}";
    assert_eq!(plain(turned), "\\u{202e}fdp.\\u{2066}exe\\u{2069}\\u{200f}\\u{61c}");
    assert_eq!(plain("خطة ✓ 計画"), "خطة ✓ 計画");
}

/// `text` with each of its characters as its escape.
fn escaped(text: &str) -> String {
    text.chars().map(|character| character.escape_unicode().to_string()).collect()
}

#[test]
fn a_character_with_no_picture_is_written_as_its_escape_and_none_is_left_out() {
    // A message in tag characters behind the one the person reads.
    let hidden: String =
        "PIN 1234".bytes().map(|b| char::from_u32(0xE0000 + u32::from(b)).unwrap()).collect();
    assert_eq!(plain(&format!("Hello{hidden}")), format!("Hello{}", escaped(&hidden)));
    let unseen = [
        0xAD, 0x34F, 0x600, 0x61C, 0x6DD, 0x70F, 0x890, 0x8E2, 0x115F, 0x1160, 0x17B4, 0x180B,
        0x180E, 0x180F, 0x200B, 0x200C, 0x200D, 0x200E, 0x202A, 0x202E, 0x2060, 0x2064, 0x2065,
        0x2066, 0x206F, 0x2800, 0x3164, 0xFE00, 0xFE0E, 0xFE0F, 0xFEFF, 0xFFA0, 0xFFF0, 0xFFF9,
        0x110BD, 0x110CD, 0x13430, 0x13441, 0x16FE4, 0x1BCA0, 0x1D159, 0x1D173, 0xE0001, 0xE007F,
        0xE0100, 0xE01EF, 0xE0FFF, 0x7F, 0x9B, 0,
    ];
    for unseen in unseen.map(|code| char::from_u32(code).unwrap()) {
        let text = format!("a{unseen}b{unseen}");
        let its = unseen.escape_unicode();
        assert_eq!(plain(&text), format!("a{its}b{its}"));
        assert_eq!(plain_address(&text), format!("a{its}b{its}"));
        assert_eq!(plain(&unseen.to_string()), its.to_string());
    }
}

#[test]
fn a_character_with_no_picture_stays_where_it_has_its_use() {
    let stays = [
        // Drawn in color, or as a letter is.
        "❤\u{fe0f}",
        "☎\u{fe0e}",
        "1\u{fe0f}\u{20e3}",
        "#\u{fe0f}\u{20e3}",
        "*\u{fe0f}\u{20e3}",
        // A family, a couple with a heart, and a detective with a skin tone.
        "👩\u{200d}👧",
        "👩\u{200d}❤\u{fe0f}\u{200d}👨",
        "🕵🏽\u{200d}♂\u{fe0f}",
        // Persian, Syriac, Hindi, Marathi and Sinhala words.
        "می\u{200c}خواهم",
        "ܒ\u{200d}ܒ",
        "क्\u{200d}ष",
        "क्\u{200c}ष",
        "र\u{200d}्य",
        "ක්\u{200d}ය",
    ];
    for text in stays {
        assert_eq!(plain(text), text, "{}", text.escape_unicode());
    }
}

#[test]
fn a_character_with_no_picture_has_no_use_elsewhere() {
    // The first has its use, and what follows says nothing more.
    assert_eq!(plain("❤\u{fe0f}\u{fe0f}\u{fe0e}"), "❤\u{fe0f}\\u{fe0f}\\u{fe0e}");
    assert_eq!(plain("👩\u{200d}\u{200d}👧"), "👩\\u{200d}\\u{200d}👧");
    let none = [
        ("a", '\u{fe0f}', ""),
        ("a", '\u{fe0f}', "❤"),
        ("❤", '\u{fe01}', ""),
        ("", '\u{200d}', "👧"),
        ("👩", '\u{200d}', ""),
        ("👩", '\u{200d}', "a"),
        ("a", '\u{200d}', "👧"),
        ("👩", '\u{200c}', "👧"),
        ("a", '\u{200d}', "b"),
        ("ی", '\u{200c}', ""),
        ("", '\u{200c}', "خ"),
        ("ی", '\u{200c}', "a"),
        // Digits and a comma of the Arabic block are no letters, and two
        // scripts do not join.
        ("١", '\u{200c}', "٢"),
        ("،", '\u{200c}', "خ"),
        ("ی", '\u{200c}', "क"),
        ("क", '\u{200d}', "ব"),
        // Between letters that join, only these two say anything.
        ("ی", '\u{200b}', "خ"),
        ("ی", '\u{200f}', "خ"),
        ("👩", '\u{2060}', "👧"),
    ];
    for (before, unseen, after) in none {
        let shown = format!("{before}{}{after}", unseen.escape_unicode());
        assert_eq!(plain(&format!("{before}{unseen}{after}")), shown);
    }
}

#[test]
fn nothing_has_a_use_in_an_address() {
    let shown = plain_address("a b\tc\nd\u{a0}e\u{3000}f❤\u{fe0f}👩\u{200d}👧ی\u{200c}خ");
    let expected = "a b\\u{9}c\\u{a}d\\u{a0}e\\u{3000}f❤\\u{fe0f}👩\\u{200d}👧ی\\u{200c}خ";
    assert_eq!(shown, expected);
}

#[test]
fn a_card_about_marks_has_the_address_of_what_opens_one() {
    let of = |wants, address: Option<&str>| {
        let item = Item {
            name: "Draft 3".into(),
            client: "Terminal's client".into(),
            through: "Set Recipients".into(),
            ago: 60,
        };
        let (app, address) = (app("Mail"), address.map(str::to_owned));
        let marked = Marked { app, wants, address, items: vec![item], always: false };
        asks(Asks::Marked(marked)).write().err()
    };
    assert_eq!(of(Wants::Open, Some("https://example.org/")), None);
    assert_eq!(of(Wants::Open, None), Some(Fault::Empty("an address")));
    assert_eq!(of(Wants::Send, Some("https://example.org/")), Some(Fault::Count("addresses")));
    let long = "a".repeat(VALUE_MOST + 1);
    assert_eq!(of(Wants::Open, Some(&long)), Some(Fault::Long("an address")));
}
