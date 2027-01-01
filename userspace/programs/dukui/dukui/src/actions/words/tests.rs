// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card says of a command, and the shelf that these tests and those
//! of queries by their IDs ask.

use std::cell::Cell;
use std::collections::BTreeMap;

use dukui_actions_protocol::{Item, Line, Piece, Shown};
use serde_json::json;

use crate::command::AnyCommand;
use crate::testing::TestApp;
use crate::time::Date;
use crate::{
    ActsOn, App, Attributes, CommandArg, Commands, Component, Cx, Declare, Element, FileRef,
    IntoElement, Keys, Later, Model, ModelCommands, ModelCx, Names, Prompt, Stored, Text, prompts,
    queries, t, text,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub(crate) struct BookId(pub(crate) u64);

/// An ID that JSON writes as a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(crate) struct RowId(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub(crate) enum Mood {
    Calm,
    Busy,
}

#[derive(Commands)]
#[commands(component = Shelf, prefix = "shelf")]
pub(crate) enum ShelfCommand {
    /// Lends a book.
    Lend { book: BookId, to: String },
    /// Removes books.
    #[command(confirm, destructive)]
    Remove { books: Keys<BookId> },
    /// Sets the mood.
    SetMood { mood: Mood },
    /// Cheers a friend up.
    Cheer { mood: Mood },
    /// Sets the day.
    Due { day: Date },
    /// Rates a book.
    Rate { book: BookId, stars: u32 },
    /// Puts a book in a row.
    Shelve { row: RowId },
    /// Keeps a note.
    Note { words: Option<String>, loud: bool },
    /// Asks a friend for a book.
    Ask { mood: Mood, to: String, day: Date, loud: bool },
    /// Sets how a reminder sounds.
    Sound { loud: bool, long: bool },
    /// Mails two letters.
    Mail { letter: String, reply: String, to: String },
    /// Orders books.
    Order { loans: Vec<Loan>, address: String },
}

/// A book for someone, in an order.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub(crate) struct Loan {
    book: BookId,
    to: String,
}

thread_local! {
    /// How often a book was named.
    static NAMED: Cell<usize> = const { Cell::new(0) };
}

pub(crate) struct Shelf {
    pub(crate) books: BTreeMap<BookId, String>,
    /// What `acts_on` reads of a note.
    pub(crate) address: String,
    pub(crate) record: BTreeMap<String, u32>,
    pub(crate) file: Option<FileRef>,
}

impl Component for Shelf {
    type Command = ShelfCommand;

    fn declare(d: &mut Declare<Shelf>) {
        d.names::<BookId>().names::<RowId>().queries().prompts();
    }

    fn view(&self) -> Element<ShelfCommand> {
        text(Text::data("Shelf")).into_element()
    }

    fn run(&mut self, _: ShelfCommand, _: &mut Cx<Shelf>) {}

    fn describe(&self, command: &ShelfCommand) -> Option<Text> {
        match command {
            ShelfCommand::Rate { book, stars: 0 } => {
                Some(t!("shelf-described", book = self.name(book)?))
            }
            _ => None,
        }
    }

    fn acts_on(&self, command: &ShelfCommand, on: &mut ActsOn) {
        if let ShelfCommand::Mail { letter, .. } = command {
            // As many lines as the letter has.
            for line in letter.lines().skip(1) {
                on.text(Text::message("shelf-record"), Text::data(line));
            }
        }
        if let ShelfCommand::Order { address, .. } = command
            && address == "home"
        {
            on.instead_of("loans");
            on.text(Text::message("shelf-record"), Text::data("the loans"));
        }
        if let ShelfCommand::Note { .. } = command {
            on.text(Text::message("shelf-address"), Text::data(&self.address));
            on.data(Text::message("shelf-record"), &self.record);
            if let Some(file) = &self.file {
                on.file(Text::message("shelf-file"), file);
            }
        }
    }
}

impl Names<BookId> for Shelf {
    fn name(&self, id: &BookId) -> Option<Text> {
        NAMED.set(NAMED.get() + 1);
        self.books.get(id).map(|title| Text::data(title))
    }
}

impl Names<RowId> for Shelf {
    fn name(&self, id: &RowId) -> Option<Text> {
        (id.0 == 3).then(|| Text::data("Poetry"))
    }
}

/// A model that names books by their keys.
#[derive(Stored, Clone, Default)]
#[stored(name = "catalog")]
struct Catalog {
    books: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
enum CatalogCommand {}

impl crate::Commands for CatalogCommand {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

impl ModelCommands for CatalogCommand {
    type Model = Catalog;
}

impl Model for Catalog {
    type Command = CatalogCommand;

    fn declare(d: &mut Declare<Catalog>) {
        d.names::<BookId>();
    }

    fn run(&mut self, command: CatalogCommand, _: &mut ModelCx<Catalog>) {
        match command {}
    }
}

impl Names<BookId> for Catalog {
    fn name(&self, id: &BookId) -> Option<Text> {
        self.books.get(&id.0.to_string()).map(|title| Text::data(title))
    }
}

// Methods as an app writes them, whatever each reads.
#[allow(clippy::unused_self, clippy::needless_pass_by_value)]
#[queries]
impl Shelf {
    /// Every book's ID.
    fn books(&self) -> Vec<BookId> {
        self.books.keys().copied().collect()
    }

    /// A book's title.
    fn title(&self, book: BookId) -> Result<String, Text> {
        self.books.get(&book).cloned().ok_or_else(|| Text::data("no such book"))
    }

    /// The tags there are.
    fn tags(&self) -> Vec<String> {
        vec!["old".to_owned(), "new".to_owned()]
    }

    /// The books of a tag, in a mood.
    fn tagged(&self, #[arg(choices = tags)] tag: String, mood: Mood) -> u32 {
        u32::from(tag == "old") + u32::from(mood == Mood::Busy)
    }

    /// How many books, when a task has counted them.
    fn count(&self) -> Later<u32> {
        let count = u32::try_from(self.books.len()).unwrap_or(u32::MAX);
        Later::spawn(async move { count })
    }

    /// Where the books are.
    #[query(sensitive)]
    fn address(&self) -> String {
        self.address.clone()
    }

    /// For the app's own tests.
    #[query(private)]
    fn record(&self) -> u32 {
        7
    }
}

// Methods as an app writes them, whatever each reads.
#[allow(clippy::unused_self, clippy::needless_pass_by_value)]
#[prompts]
impl Shelf {
    /// Asks for a review.
    fn review(&self, book: BookId, word: String) -> Prompt {
        // The word is placed by the prompt's message alone.
        drop(word);
        Prompt::new().query(Shelf::TITLE, book).user(Text::message("shelf-prompt-ask"))
    }

    /// Asks to count.
    fn count_up(&self, most: u32) -> Result<Prompt, Text> {
        if most == 0 {
            return Err(Text::data("nothing to count"));
        }
        Ok(Prompt::new())
    }
}

pub(crate) fn shelf() -> Shelf {
    Shelf {
        books: [(BookId(1), "Emma".to_owned()), (BookId(2), "Ulysses".to_owned())].into(),
        address: "Hall 3".to_owned(),
        record: [("loans".to_owned(), 2)].into(),
        file: None,
    }
}

pub(crate) fn app() -> TestApp {
    TestApp::new(App::new("org.example.shelf").window(shelf))
}

fn card(app: &mut TestApp, command: &dyn AnyCommand) -> Shown {
    let (runtime, root) = app.runtime();
    runtime.card_of(root, command).expect("a card holds it")
}

/// The sentence, each name in brackets.
pub(crate) fn said(shown: &Shown) -> String {
    let piece = |piece: &Piece| match piece {
        Piece::Words(words) => words.clone(),
        Piece::Name(name) => format!("[{name}]"),
    };
    shown.says.iter().map(piece).collect()
}

fn line(label: &str, value: &str) -> Line {
    Line { label: label.to_owned(), value: value.to_owned() }
}

fn lend(book: u64, to: &str) -> ShelfCommand {
    ShelfCommand::Lend { book: BookId(book), to: to.to_owned() }
}

fn note() -> ShelfCommand {
    ShelfCommand::Note { words: None, loud: true }
}

#[test]
fn a_card_places_names_apart_from_the_messages_words() {
    let shown = card(&mut app(), &lend(1, "Sam"));
    assert_eq!(said(&shown), "Lend [Emma] to [Sam]");
    assert!(shown.lines.is_empty(), "{:?}", shown.lines);
    assert_eq!(shown.items.len(), 1);
    assert_eq!((shown.items[0].id.as_str(), shown.items[0].name.as_str()), ("1", "Emma"));
    assert_eq!(shown.acts_on, None);
}

#[test]
fn an_id_no_owner_names_reads_as_it_is_written() {
    let shown = card(&mut app(), &lend(4000, "Sam"));
    assert_eq!(said(&shown), "Lend [4000] to [Sam]");
    assert!(shown.items.is_empty());
}

#[test]
fn a_list_of_ids_is_a_list_of_names_with_its_count() {
    let books = [BookId(1), BookId(2)].into_iter().collect();
    let shown = card(&mut app(), &ShelfCommand::Remove { books });
    assert_eq!(said(&shown), "Remove [2] books");
    // A count in a sentence does not say which books.
    assert_eq!(shown.lines, [line("Books", "Emma and Ulysses")]);
    assert_eq!(shown.question, "Remove them for good?");
}

#[test]
fn an_argument_that_a_select_shows_has_no_line() {
    let shown = card(&mut app(), &ShelfCommand::SetMood { mood: Mood::Busy });
    assert_eq!(said(&shown), "Be busy");
    assert!(shown.lines.is_empty(), "{:?}", shown.lines);
}

#[test]
fn a_date_is_chosen_on_by_the_day_a_person_names() {
    let mut app = app();
    app.settle();
    let tomorrow = crate::system::today().plus_days(1);
    let shown = card(&mut app, &ShelfCommand::Due { day: tomorrow });
    assert_eq!(said(&shown), "Due tomorrow");
    let day = "2031-05-09".parse().expect("a date");
    assert_eq!(said(&card(&mut app, &ShelfCommand::Due { day })), "Due on [May 9, 2031]");
}

#[test]
fn an_argument_the_sentence_leaves_out_is_a_line_under_its_label() {
    let shown = card(&mut app(), &ShelfCommand::Rate { book: BookId(2), stars: 5 });
    assert_eq!(shown.lines, [line("Book", "Ulysses"), line("Number of stars", "5")]);
}

#[test]
fn what_only_a_variant_that_is_not_shown_says_is_a_line() {
    let mut app = app();
    let mut ask = |mood| {
        let (to, day) = ("Ada".to_owned(), "2026-12-24".parse().unwrap());
        card(&mut app, &ShelfCommand::Ask { mood, to, day, loud: true })
    };
    let shown = ask(Mood::Busy);
    assert_eq!(said(&shown), "Write to [Ada] by [December 24, 2026] at once");
    assert_eq!(shown.lines, []);
    // The default says that the mood is none of the others, not which.
    let shown = ask(Mood::Calm);
    assert_eq!(said(&shown), "Write to nobody");
    let day = line("Day", "Dec 24, 2026");
    assert_eq!(shown.lines, [line("Mood", "Calm"), line("To", "Ada"), day, line("Loud", "Yes")]);
}

#[test]
fn the_default_beside_the_other_of_two_says_which_it_is() {
    let mut app = app();
    let mut sound = |loud, long| card(&mut app, &ShelfCommand::Sound { loud, long });
    let shown = sound(true, true);
    assert_eq!((said(&shown).as_str(), shown.lines), ("Loud and long", Vec::new()));
    let shown = sound(false, false);
    assert_eq!((said(&shown).as_str(), shown.lines), ("Quiet and short", Vec::new()));
}

#[test]
fn what_describe_says_is_the_sentence() {
    let shown = card(&mut app(), &ShelfCommand::Rate { book: BookId(2), stars: 0 });
    assert_eq!(said(&shown), "Forget [Ulysses]");
}

#[test]
fn what_acts_on_adds_is_lines_after_the_arguments_and_a_digest() {
    let mut app = app();
    let shown = card(&mut app, &note());
    assert_eq!(said(&shown), "Keep a note");
    let lines = [
        line("Words", "None"),
        line("Loud", "Yes"),
        line("Address", "Hall 3"),
        line("Record", "{\"loans\":2}"),
    ];
    assert_eq!(shown.lines, lines);
    assert!(shown.acts_on.is_some());
    assert_eq!(card(&mut app, &note()).acts_on, shown.acts_on, "the same is read the same");
}

#[test]
fn what_is_added_stands_instead_of_an_argument_that_the_digest_still_has() {
    let order = |to: &str| {
        let loans = vec![Loan { book: BookId(1), to: to.to_owned() }];
        card(&mut app(), &ShelfCommand::Order { loans, address: "home".to_owned() })
    };
    let (one, other) = (order("Ada"), order("Bob"));
    let lines = [line("Address", "home"), line("Record", "the loans")];
    assert_eq!(one.lines, lines);
    assert_eq!(one.lines, other.lines);
    assert_ne!(one.acts_on, other.acts_on);
}

#[test]
fn a_change_of_what_is_acted_on_changes_the_digest() {
    let digest = |address: &str| {
        let address = address.to_owned();
        let app = App::new("org.example.shelf")
            .window(move || Shelf { address: address.clone(), ..shelf() });
        card(&mut TestApp::new(app), &note()).acts_on.expect("a note acts on the address")
    };
    assert_ne!(digest("Hall 3"), digest("Hall 4"));
    // A change past where a line is cut asks again too.
    let long = "a".repeat(consent::VALUE_MOST);
    assert_ne!(digest(&format!("{long}b")), digest(&format!("{long}c")));
}

#[test]
fn a_long_value_is_cut_on_a_character_and_digested_whole() {
    let card_of = |end: &str| {
        let to = format!("{}{end}", "é".repeat(consent::VALUE_MOST));
        card(&mut app(), &lend(1, &to))
    };
    let (one, other) = (card_of("b"), card_of("c"));
    assert_eq!(one.says, other.says);
    let Some(Piece::Name(to)) = one.says.last() else { panic!("{:?}", one.says.len()) };
    assert!(to.len() <= consent::VALUE_MOST && to.ends_with('…'));
    assert_ne!(one.acts_on, other.acts_on);
}

#[test]
fn long_values_leave_each_other_argument_its_line_and_its_start() {
    let long = |end: &str| format!("{}{end}", "a".repeat(2 * consent::VALUE_MOST));
    let mail = |letter: String, reply: String, to: &str| {
        card(&mut app(), &ShelfCommand::Mail { letter, reply, to: to.to_owned() })
    };
    let shown = mail(long("b"), long("b"), "ada@example.org");
    let labels: Vec<&str> = shown.lines.iter().map(|line| &*line.label).collect();
    assert_eq!(labels, ["Letter", "Reply", "To"]);
    assert_eq!(shown.lines[2].value, "ada@example.org");
    let cut = &shown.lines[..2];
    assert!(cut.iter().all(|line| line.value.len() > 1000 && line.value.ends_with('…')));
    // Each end that is cut off is in the digest.
    let others = [(long("c"), long("b")), (long("b"), long("c"))];
    for (letter, reply) in others {
        let other = mail(letter, reply, "ada@example.org");
        assert_eq!(other.lines, shown.lines);
        assert_ne!(other.acts_on, shown.acts_on);
    }
    let Line { value, .. } = &mail(long(""), long(""), &long("")).lines[2];
    assert!(value.len() > 1000, "three of one length share the room");
}

#[test]
fn a_list_of_records_is_cut_after_a_record_and_says_how_many_are_left() {
    let order = |count: u64, last: &str| {
        let to = |at| if at + 1 == count { last.to_owned() } else { format!("Friend {at}") };
        let loans = (0..count).map(|at| Loan { book: BookId(at % 2 + 1), to: to(at) }).collect();
        card(&mut app(), &ShelfCommand::Order { loans, address: "Hall 3".to_owned() })
    };
    let shown = order(2, "Ada");
    let lines = [
        line("Address", "Hall 3"),
        line("Book", "Emma"),
        line("To", "Friend 0"),
        line("Book", "Ulysses"),
        line("To", "Ada"),
    ];
    assert_eq!((shown.lines, shown.acts_on), (lines.into(), None));
    let shown = order(100, "Ada");
    assert_eq!((shown.lines.len(), &shown.lines[0]), (64, &line("Address", "Hall 3")));
    let end = [line("To", "Friend 30"), line("Loans", "69 more that are not shown")];
    assert_eq!(shown.lines[62..], end);
    let other = order(100, "Bob");
    assert_eq!(other.lines, shown.lines);
    assert_ne!(other.acts_on, shown.acts_on, "what is left out is in the digest");
}

#[test]
fn a_text_with_the_marks_of_a_place_for_a_value_leaves_every_line() {
    let loans = vec![Loan { book: BookId(1), to: "Ada".to_owned() }];
    // The mark says that the message places the first argument.
    let address = "Hall \u{e000}0\u{e001}".to_owned();
    let shown = card(&mut app(), &ShelfCommand::Order { loans, address });
    assert_eq!(said(&shown), "Order books for Hall 0");
    let labels: Vec<&str> = shown.lines.iter().map(|line| &*line.label).collect();
    assert_eq!(labels, ["Address", "Book", "To"]);
}

#[test]
fn what_has_more_parts_than_a_card_has_lines_for_is_refused() {
    let mut app = app();
    let (runtime, root) = app.runtime();
    let mut mail = |lines: usize| {
        let (letter, to) = ("a\n".repeat(lines), "Ada".to_owned());
        runtime.card_of(root, &ShelfCommand::Mail { letter, reply: String::new(), to })
    };
    assert_eq!(mail(consent::PARTS_MOST - 2).expect("it fits").lines.len(), consent::PARTS_MOST);
    let why = mail(consent::PARTS_MOST - 1).expect_err("one has no line").in_english();
    assert_eq!(why, "A card has no room for all that this would do. Ask for less at once.");
}

#[test]
fn the_name_of_an_item_has_a_limit_of_its_own() {
    let title = "\u{1}".repeat(consent::VALUE_MOST);
    let app = App::new("org.example.shelf")
        .window(move || Shelf { books: [(BookId(1), title.clone())].into(), ..shelf() });
    let shown = card(&mut TestApp::new(app), &lend(1, "Ada"));
    let [Item { name, .. }] = &*shown.items else { panic!("{:?}", shown.items.len()) };
    assert!(name.len() <= consent::NAME_MOST && name.ends_with('…'));
    let Some(Piece::Name(shown)) = shown.says.get(1) else { panic!("{:?}", shown.says.len()) };
    assert!(shown.len() > consent::NAME_MOST, "the sentence has more of it");
}

#[test]
fn naming_stops_where_a_card_is_full_and_the_digest_has_the_rest() {
    let remove = |last: u64| {
        let mut app = app();
        NAMED.set(0);
        let books = (0..5000).chain([last]).map(BookId).collect();
        card(&mut app, &ShelfCommand::Remove { books })
    };
    let shown = remove(5000);
    assert!((1..=consent::PARTS_MOST).contains(&NAMED.get()), "{} were named", NAMED.get());
    let [Line { label, value }] = &*shown.lines else { panic!("{:?}", shown.lines) };
    assert_eq!(label, "Books");
    assert!(value.contains("Emma") && value.ends_with("4,937 more that are not shown"), "{value}");
    let other = remove(5001);
    assert_eq!(other.lines, shown.lines);
    assert_ne!(other.acts_on, shown.acts_on);
}

#[test]
fn a_card_is_in_the_persons_language_and_else_in_english() {
    let mut app = app();
    app.settle();
    app.set_languages(&["de"], "de");
    assert_eq!(said(&card(&mut app, &lend(1, "Sam"))), "[Emma] an [Sam] verleihen");
    let mood = card(&mut app, &ShelfCommand::SetMood { mood: Mood::Calm });
    assert_eq!(said(&mood), "Be calm");
}

#[test]
fn the_items_of_a_command_are_named_as_they_are_now() {
    let mut app = app();
    let (runtime, root) = app.runtime();
    let books = [BookId(2), BookId(9)].into_iter().collect();
    let items = runtime.items_of(root, &ShelfCommand::Remove { books });
    let named: Vec<_> = items.iter().map(|item| (&*item.kind, &*item.id, &*item.name)).collect();
    assert_eq!(named, [("book-id", "2", "Ulysses")]);
}

#[test]
fn a_date_reads_and_writes_as_before_in_json() {
    let date: Date = "2026-01-02".parse().expect("a date");
    assert_eq!(serde_json::to_value(date).expect("a date is JSON"), json!("2026-01-02"));
}

#[test]
fn an_id_that_json_writes_as_a_number_is_named() {
    let shown = card(&mut app(), &ShelfCommand::Shelve { row: RowId(3) });
    assert_eq!(shown.lines, [line("Row", "Poetry")]);
}

#[test]
fn a_marked_key_is_named_by_its_model() {
    let catalog = || Catalog { books: [("5".to_owned(), "Emma".to_owned())].into() };
    let app = App::new("org.example.shelf").model_with(catalog).window(shelf);
    let mut app = TestApp::new(app);
    let (runtime, _) = app.runtime();
    let Some(crate::ids::Address::Model(model)) = runtime.app_model_addresses().pop() else {
        panic!("the app has its catalog")
    };
    assert_eq!(runtime.name_of_key(model, "5"), Some("Emma".to_owned()));
    assert_eq!(runtime.name_of_key(model, "6"), None);
}
