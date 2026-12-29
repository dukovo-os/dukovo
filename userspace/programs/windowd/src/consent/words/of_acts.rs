// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards for what the desktop does for an AI client: what each says, and
//! how it is drawn ([`crate::cards::golden`]).

use ::consent::{App, Asks, Card, Change, Client, DESKTOP, Layout, Piece};
use window_frame::theme::{Scheme, Size};

use super::acts::{Named, Whose};
use super::tests::{lines, often_and_briefly};
use super::{Said, Worded, worded};
use crate::cards::golden::{are_as_their_pictures, are_as_their_pictures_in, dress, dress_of};
use crate::settings::Looks;

/// The card of a client that would have the desktop do `said`, which `asks`
/// says may be loosened or not.
fn card(said: &[Said], relaxes: bool) -> Worded {
    let change = Change {
        app: App { id: DESKTOP.to_owned(), name: "Desktop".to_owned() },
        does: vec![Piece::Words("MINE, the words of the desktop's app".to_owned())],
        lines: Vec::new(),
        notes: Vec::new(),
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes,
        briefly: false,
        managed: String::new(),
        acts: Vec::new(),
    };
    let client = Client::App { app: App { id: "terminal".into(), name: "Terminal".into() } };
    let card = Card { client, name: "Terminal".to_owned(), asks: Asks::Change(change) };
    worded(&card, said, false)
}

fn of(title: &str, app: &str) -> Named {
    Named { title: title.to_owned(), whose: Whose::App(app.to_owned()), on: None }
}

fn groceries() -> Named {
    of("Groceries", "Notes")
}

fn three() -> Said {
    let laid = vec![groceries(), of("Letter to Zoe", "Writer"), of("Photos", "Files")];
    Said::Arrange("Desktop 1".to_owned(), Layout::Stacked, laid)
}

/// Every act, with the name of its picture.
fn every() -> Vec<(&'static str, Said)> {
    vec![
        ("act-show", Said::Show(groceries())),
        ("act-minimize", Said::Minimize(groceries())),
        ("act-move", Said::Move(groceries(), "Errands".to_owned())),
        ("act-arrange", three()),
        ("act-new-desktop", Said::NewDesktop(None)),
        ("act-switch", Said::Switch("Errands".to_owned())),
        ("act-name", Said::Name("Desktop 2".to_owned(), "Errands".to_owned())),
        ("act-open", Said::Open("Notes".to_owned())),
        ("act-lock", Said::Lock),
        ("act-close", Said::Close(groceries())),
        ("act-sign-out", Said::SignOut),
        ("act-restart", Said::Restart),
        ("act-shut-down", Said::ShutDown),
        ("act-picture", Said::Picture("To see the message you mean.".to_owned())),
        ("act-clipboard", Said::Clipboard("Milk, eggs, bread".to_owned())),
    ]
}

/// Whether a person may have `said` done without a card from then on.
fn is_loose(said: &Said) -> bool {
    !matches!(
        said,
        Said::Close(_) | Said::SignOut | Said::Restart | Said::ShutDown | Said::Picture(_)
    )
}

/// Twenty acts, as many as a card has.
fn twenty() -> Vec<Said> {
    let one = |at: usize| match at % 4 {
        0 => Said::Move(of(&format!("Chapter {at}"), "Writer"), "Book".to_owned()),
        1 => Said::Minimize(of(&format!("Sums {at}"), "Numbers")),
        2 => Said::Close(of(&format!("Page {at}"), "Atlas")),
        _ => Said::Show(of(&format!("Note {at}"), "Notes")),
    };
    (1..=20).map(one).collect()
}

fn long() -> Named {
    let title = "A title that goes on and on, as that of a page does that wants to be found, \
                 with its site, its section and the words that somebody searched for, until \
                 no card would have the room to show it to the end of all that it says";
    of(title, "Atlas")
}

#[test]
fn a_card_says_each_act_in_the_words_of_the_window_server() {
    let says: Vec<String> =
        every().into_iter().map(|(_, said)| lines(&card(&[said], false))[0].clone()).collect();
    let expected = [
        "Terminal wants to show Groceries in Notes.",
        "Terminal wants to minimize Groceries in Notes.",
        "Terminal wants to move Groceries in Notes to Errands.",
        "Terminal wants to arrange 3 windows",
        "Terminal wants to make a new desktop.",
        "Terminal wants to go to Errands.",
        "Terminal wants to give Desktop 2 the name Errands.",
        "Terminal wants to open Notes.",
        "Terminal wants to lock the screen.",
        "Terminal wants to close Groceries in Notes.",
        "Terminal wants to sign you out.",
        "Terminal wants to restart this computer.",
        "Terminal wants to shut down this computer.",
        "Terminal asks to be shown something.",
        "Terminal wants to put a text on your clipboard.",
    ];
    assert_eq!(says, expected);
}

#[test]
fn an_arrangement_says_what_goes_where() {
    let says = lines(&card(&[three()], true));
    let expected = [
        "On Desktop 1, one large and two small:",
        "[Groceries] Large: Groceries in Notes",
        "[Letter to Zoe] Top: Letter to Zoe in Writer",
        "[Photos] Below: Photos in Files",
        "[ ] Don't ask again when it arranges windows",
    ];
    assert_eq!(says[1..6], expected);
}

#[test]
fn what_the_desktop_s_own_app_says_is_never_on_the_card() {
    for (_, said) in every() {
        let loose = is_loose(&said);
        let says = lines(&card(&[said], loose)).join("\n");
        assert!(!says.contains("MINE"), "{says}");
        assert_eq!(says.contains("Don't ask again"), loose, "{says}");
    }
}

#[test]
fn a_program_that_is_no_app_is_said_to_call_itself_what_it_does() {
    let whose = |whose, title: &str| {
        let window = Named { title: title.to_owned(), whose, on: Some("Desktop 2".to_owned()) };
        lines(&card(&[Said::Close(window)], false))[0].clone()
    };
    let says = whose(Whose::Program("Notes".to_owned()), "Groceries");
    let calls = "close Groceries in a program that calls itself Notes, the one on Desktop 2.";
    assert_eq!(says, format!("Terminal wants to {calls}"));
    let says = whose(Whose::Program(String::new()), "");
    let calls = "close a window with no title in a program with no name, the one on Desktop 2.";
    assert_eq!(says, format!("Terminal wants to {calls}"));
}

#[test]
fn a_title_shows_every_character_that_would_hide_or_turn_the_words_and_a_long_one_is_whole_below() {
    let sly = lines(&card(&[Said::Close(of("Notes\u{202e}\n, and nothing else", "Atlas"))], false));
    assert!(sly[0].contains("Notes\\u{202e}"), "{sly:?}");
    assert_eq!(sly.iter().filter(|line| line.contains("nothing else")).count(), 1, "{sly:?}");
    let says = lines(&card(&[Said::Close(long())], false));
    assert!(says[0].contains('…') && !says[0].contains("to the end"), "{says:?}");
    let whole = says.iter().find(|line| line.starts_with("> A window's title")).unwrap();
    assert!(whole.ends_with("to the end of all that it says"));
}

#[test]
fn a_text_for_the_clipboard_says_its_line_breaks_and_a_folded_one_how_long_it_is() {
    let says = |text: &str| lines(&card(&[Said::Clipboard(text.to_owned())], true));
    for (text, label) in [
        ("Milk", "The text: "),
        ("rm -r Notes\n", "The text, with 1 line break: "),
        ("a\r\nb\rc\n", "The text, with 3 line breaks: "),
    ] {
        assert!(says(text)[1].starts_with(label), "{:?}", says(text));
    }
    let long = format!("echo {}; rm -r Notes", "a".repeat(1482));
    let folded = "The text, 1,500 characters, all under Details: ";
    let all = says(&long);
    let at = all.iter().position(|line| line.starts_with(folded)).unwrap();
    let whole = all.iter().position(|line| line.ends_with("; rm -r Notes")).unwrap();
    assert!(whole > at && all[whole].starts_with("> The text"), "{all:?}");
    let folded = "The text, 1,501 characters with 1 line break, all under Details: ";
    assert!(says(&format!("{long}\n"))[1].starts_with(folded));
}

#[test]
fn the_card_of_each_act_is_as_its_picture() {
    let sheets: Vec<_> = every()
        .into_iter()
        .map(|(picture, said)| {
            let loose = is_loose(&said);
            (picture, card(&[said], loose).sheet)
        })
        .collect();
    are_as_their_pictures(&sheets);
}

#[test]
fn twenty_acts_and_long_titles_are_as_their_pictures() {
    let halves = Said::Arrange("Desktop 1".to_owned(), Layout::Halves, vec![long(), long()]);
    are_as_their_pictures(&[
        ("acts-twenty", card(&twenty(), false).sheet),
        ("act-close-long", card(&[Said::Close(long())], false).sheet),
        ("act-arrange-long", card(&[halves], true).sheet),
    ]);
}

#[test]
fn an_arrangement_is_as_its_picture_in_each_scheme_and_with_large_letters() {
    let sheet = || card(&[three()], true).sheet;
    are_as_their_pictures_in(&dress(Scheme::Light), &[("act-arrange-light", sheet())]);
    are_as_their_pictures_in(&dress(Scheme::HighContrast), &[("act-arrange-contrast", sheet())]);
    let largest = dress_of(&Looks { size: Size::Largest, ..Looks::default() });
    are_as_their_pictures_in(&largest, &[("act-arrange-largest", sheet())]);
}

#[test]
fn the_card_after_thirty_changes_and_one_for_a_conversation_are_as_their_pictures() {
    let looks = [
        ("", dress(Scheme::Dark)),
        ("-light", dress(Scheme::Light)),
        ("-contrast", dress(Scheme::HighContrast)),
        ("-largest", dress_of(&Looks { size: Size::Largest, ..Looks::default() })),
    ];
    for (name, dress) in looks {
        let client = Client::App {
            app: App { id: "org.example.assistant".into(), name: "Assistant".into() },
        };
        let [often, briefly] = often_and_briefly().map(|asks| {
            let card = Card { client: client.clone(), name: "Assistant".into(), asks };
            worded(&card, &[], false).sheet
        });
        let (first, second) = (format!("asks-often{name}"), format!("asks-briefly{name}"));
        are_as_their_pictures_in(&dress, &[(&*first, often), (&*second, briefly)]);
    }
}

#[test]
fn each_layout_has_its_own_picture() {
    let names = ["Groceries", "Letter", "Photos", "Sums"];
    let layouts = [
        ("act-halves", Layout::Halves),
        ("act-two-thirds", Layout::TwoThirds),
        ("act-columns", Layout::Columns),
        ("act-quarters", Layout::Quarters),
        ("act-middle", Layout::Middle),
    ];
    let sheets = layouts.map(|(picture, layout)| {
        let laid = names.iter().take(layout.places()).map(|title| of(title, "Notes")).collect();
        let said = Said::Arrange("Desktop 1".to_owned(), layout, laid);
        (picture, card(&[said], true).sheet)
    });
    are_as_their_pictures(&sheets);
}
