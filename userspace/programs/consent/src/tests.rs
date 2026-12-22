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

fn asks(asks: Asks) -> Card {
    Card { client: program(), asks }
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
            items: vec![item],
            always: true,
        }),
        Asks::Data { app: app("Mail"), change: false },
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
                    "asks":{"for":"use"}}"#;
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
fn many_long_values_make_a_card_too_long() {
    let mut change = change();
    let line = Line { label: "Text".to_owned(), value: "a".repeat(VALUE_MOST) };
    change.lines = vec![line; 5];
    assert_eq!(asks(Asks::Change(change)).write(), Err(Fault::Long("the card")));
}

#[test]
fn a_program_s_words_stay_on_their_line_and_in_their_order() {
    assert_eq!(plain("Plan.md"), "Plan.md");
    assert_eq!(plain("a\nb\tc"), "a b c");
    assert_eq!(plain("red\u{1b}[31m"), "red\\u{1b}[31m");
    // The marks that turn the direction of text, a zero-width space and
    // the separator of lines.
    assert_eq!(plain("\u{202e}fdp.\u{2066}exe\u{200b}\u{2069}\u{2028}x"), "fdp.exe x");
    assert_eq!(plain("خطة ✓ 計画"), "خطة ✓ 計画");
}
