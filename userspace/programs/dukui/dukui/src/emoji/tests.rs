// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picker's data, its search, its choice and what it remembers; the
//! window's side is tested in `host/emoji/tests.rs`.

use dukui_render::geometry::{Point, Rect, Size};

use super::data::{Group, Tone, data};
use super::layer::place;
use super::picker::{COLUMNS, LINES, Move, Picker, Row, Section};
use super::{RECENT_MOST, Remembered};

fn names(found: &[usize]) -> Vec<&'static str> {
    found.iter().map(|index| data().entries()[*index].name).collect()
}

fn texts(picker: &Picker) -> Vec<String> {
    picker
        .visible()
        .into_iter()
        .flat_map(|row| match row {
            Row::Cells(cells, _) => cells.iter().map(|cell| cell.text.clone()).collect(),
            Row::Title(_) => Vec::new(),
        })
        .collect()
}

#[test]
fn every_group_of_the_data_has_entries_and_every_entry_a_name() {
    for group in Group::ALL {
        assert!(
            data().entries().iter().any(|entry| entry.group == group),
            "{group:?} has no entry"
        );
    }
    assert!(data().entries().iter().all(|entry| !entry.name.is_empty()));
}

#[test]
fn the_entries_follow_the_order_of_the_groups() {
    let order = |group: Group| Group::ALL.iter().position(|each| *each == group);
    let groups: Vec<_> = data().entries().iter().map(|entry| order(entry.group)).collect();
    assert!(groups.windows(2).all(|pair| pair[0] <= pair[1]));
}

#[test]
fn an_emoji_with_skin_tones_has_a_variant_of_each_tone_and_the_rest_have_none() {
    let (hand, _) = data().find("👋").expect("the waving hand is in the data");
    let hand = &data().entries()[hand];
    assert!(hand.has_tones());
    let variants: Vec<_> = Tone::ALL.iter().map(|tone| hand.text(*tone)).collect();
    assert_eq!(variants, ["👋", "👋🏻", "👋🏼", "👋🏽", "👋🏾", "👋🏿"]);
    let (face, _) = data().find("😀").expect("the grinning face is in the data");
    let face = &data().entries()[face];
    assert!(!face.has_tones());
    assert!(Tone::ALL.iter().all(|tone| face.text(*tone) == "😀"));
}

#[test]
fn a_text_is_found_with_the_tone_it_has() {
    let (entry, tone) = data().find("👋🏾").expect("a toned variant is found");
    assert_eq!((data().entries()[entry].name, tone), ("waving hand", Tone::MediumDark));
    assert_eq!(data().find("👋").map(|(_, tone)| tone), Some(Tone::Plain));
    assert_eq!(data().find("not an emoji"), None);
}

#[test]
fn a_word_finds_the_names_it_begins_before_the_keywords() {
    let found = names(&data().search("grin"));
    assert_eq!(found.first().copied(), Some("grinning face"));
    // "lol" is only a keyword of the first.
    let found = names(&data().search("lol"));
    assert!(found.contains(&"grinning face with smiling eyes"), "{found:?}");
    let named = names(&data().search("hand"));
    let keyed = data().search("hello");
    assert!(named.iter().take(5).all(|name| name.contains("hand")), "{named:?}");
    assert!(names(&keyed).contains(&"waving hand"));
}

#[test]
fn every_word_of_a_query_must_begin_a_word_of_the_entry() {
    let found = names(&data().search("waving hand"));
    assert!(found.contains(&"waving hand"));
    assert!(!found.contains(&"grinning face"));
    assert!(names(&data().search("waving zzz")).is_empty());
}

#[test]
fn a_query_ignores_case_and_the_space_around_it() {
    assert_eq!(data().search("  GRINNING Face "), data().search("grinning face"));
}

#[test]
fn a_symbol_is_found_by_its_character_and_by_its_unicode_name() {
    let by_text = names(&data().search("→"));
    assert_eq!(by_text.first().copied(), Some("rightwards arrow"));
    let by_name = names(&data().search("rightwards arrow"));
    assert_eq!(by_name.first().copied(), Some("rightwards arrow"));
    assert!(names(&data().search("euro")).contains(&"euro sign"));
    assert!(names(&data().search("e acute")).contains(&"latin small letter e with acute"));
}

#[test]
fn a_query_with_no_word_and_no_match_finds_nothing() {
    assert!(data().search("").is_empty());
    assert!(data().search("   ").is_empty());
    assert!(data().search("--").is_empty());
}

#[test]
fn the_waving_hand_is_drawn_in_each_tone() {
    assert_eq!(data().waving_hand(Tone::Plain), "👋");
    assert_eq!(data().waving_hand(Tone::Dark), "👋🏿");
}

#[test]
fn a_new_picker_lists_the_recent_picks_first_under_their_title() {
    let picker = Picker::new(vec!["👍".to_owned(), "😀".to_owned()], Tone::Plain);
    let rows = picker.visible();
    assert_eq!(rows[0], Row::Title(Section::Recent));
    assert!(matches!(&rows[1], Row::Cells(cells, 0) if cells.len() == 2 && cells[0].text == "👍"));
    assert_eq!(rows[2], Row::Title(Section::Group(Group::Smileys)));
    assert_eq!(picker.chosen_cell().map(|cell| cell.text.as_str()), Some("👍"));
}

#[test]
fn a_new_picker_without_recent_picks_starts_with_the_first_group() {
    let picker = Picker::new(Vec::new(), Tone::Plain);
    let rows = picker.visible();
    assert_eq!(rows[0], Row::Title(Section::Group(Group::Smileys)));
    assert_eq!(rows.len(), LINES);
    assert_eq!(picker.chosen_cell().map(|cell| cell.text.as_str()), Some("😀"));
}

#[test]
fn a_recent_pick_that_the_data_lacks_is_listed_as_it_is() {
    let picker = Picker::new(vec!["\u{1F9FF}\u{200D}\u{1F9FF}".to_owned()], Tone::Plain);
    let cell = picker.chosen_cell().expect("the recent pick is a cell");
    assert_eq!((cell.entry, cell.tone), (None, Tone::Plain));
}

#[test]
fn the_choice_stops_at_both_ends_of_the_list() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.go(Move::Along(-1));
    assert_eq!(picker.chosen(), Some(0));
    picker.go(Move::Last);
    let last = picker.chosen().expect("the list has cells");
    picker.go(Move::Along(1));
    assert_eq!(picker.chosen(), Some(last));
    picker.go(Move::First);
    assert_eq!(picker.chosen(), Some(0));
}

#[test]
fn moving_down_keeps_the_column_and_stops_in_the_last_cell_of_a_shorter_line() {
    // Ten recent picks make a line of eight cells and one of two.
    let recent = ('a'..='j').map(String::from).collect();
    let mut picker = Picker::new(recent, Tone::Plain);
    picker.go(Move::Along(5));
    picker.go(Move::Down(1));
    assert_eq!(picker.chosen(), Some(COLUMNS + 1));
    picker.go(Move::Down(-1));
    assert_eq!(picker.chosen(), Some(1));
    picker.go(Move::Down(-1));
    assert_eq!(picker.chosen(), Some(1));
}

#[test]
fn moving_down_goes_over_a_title_to_the_first_line_of_the_next_section() {
    let mut picker = Picker::new(vec!["👍".to_owned()], Tone::Plain);
    picker.go(Move::Down(1));
    assert_eq!(picker.chosen_cell().map(|cell| cell.text.as_str()), Some("😀"));
}

#[test]
fn the_line_of_the_choice_scrolls_into_view_with_its_title() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.go(Move::Last);
    let place = picker.chosen().expect("the list has cells");
    let shown = picker.visible();
    assert!(shown.iter().any(|row| matches!(row, Row::Cells(cells, first)
        if (*first..*first + cells.len()).contains(&place))));
    picker.go(Move::First);
    assert_eq!(picker.visible()[0], Row::Title(Section::Group(Group::Smileys)));
}

#[test]
fn moving_a_page_down_moves_by_the_lines_that_show() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    let page = isize::try_from(LINES).unwrap_or(1) - 1;
    picker.go(Move::Down(page));
    assert_eq!(picker.chosen(), Some(COLUMNS * usize::try_from(page).unwrap_or(0)));
}

#[test]
fn typing_finds_again_with_the_choice_on_the_first_cell() {
    let mut picker = Picker::new(vec!["👍".to_owned()], Tone::Plain);
    picker.go(Move::Last);
    picker.type_in("wav");
    assert_eq!(picker.query(), "wav");
    assert_eq!(picker.chosen(), Some(0));
    assert_eq!(texts(&picker).first().map(String::as_str), Some("👋"));
    assert!(picker.visible().iter().all(|row| matches!(row, Row::Cells(..))));
    picker.backspace();
    picker.backspace();
    picker.backspace();
    assert_eq!(picker.query(), "");
    assert_eq!(picker.visible()[0], Row::Title(Section::Recent));
}

#[test]
fn control_characters_are_not_typed() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.type_in("\u{8}\r\t");
    assert_eq!(picker.query(), "");
}

#[test]
fn a_query_that_finds_nothing_leaves_no_choice() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.type_in("qqqq");
    assert!(picker.is_empty());
    assert_eq!(picker.chosen(), None);
    assert_eq!(picker.chosen_cell(), None);
    picker.go(Move::Last);
    picker.go(Move::Down(3));
    assert_eq!(picker.chosen(), None);
}

#[test]
fn a_tone_changes_the_text_of_the_cells_that_have_one_and_keeps_the_choice() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.type_in("waving hand");
    picker.set_tone(Tone::Light);
    let cell = picker.chosen_cell().expect("the waving hand is found");
    assert_eq!((cell.text.as_str(), cell.tone), ("👋🏻", Tone::Light));
    picker.set_tone(Tone::Plain);
    assert_eq!(picker.chosen_cell().map(|cell| cell.text.as_str()), Some("👋"));
}

#[test]
fn the_choice_follows_its_emoji_when_the_tone_changes() {
    let mut picker = Picker::new(Vec::new(), Tone::Plain);
    picker.type_in("hand");
    picker.go(Move::Along(2));
    let before = picker.chosen_cell().and_then(|cell| cell.entry);
    picker.set_tone(Tone::Medium);
    assert_eq!(picker.chosen_cell().and_then(|cell| cell.entry), before);
}

#[test]
fn the_tone_after_wraps_around_the_six() {
    let picker = Picker::new(Vec::new(), Tone::Plain);
    assert_eq!(picker.tone_after(1), Tone::Light);
    assert_eq!(picker.tone_after(-1), Tone::Dark);
    let last = Picker::new(Vec::new(), Tone::Dark);
    assert_eq!(last.tone_after(1), Tone::Plain);
}

#[test]
fn a_pick_becomes_the_latest_recent_one_without_repeating() {
    let mut remembered = Remembered::default();
    remembered.picked("😀");
    remembered.picked("👍");
    remembered.picked("😀");
    assert_eq!(remembered.recent(), ["😀", "👍"]);
}

#[test]
fn the_oldest_recent_pick_is_forgotten_past_the_most_kept() {
    let mut remembered = Remembered::default();
    for number in 0..RECENT_MOST + 3 {
        remembered.picked(&format!("pick {number}"));
    }
    assert_eq!(remembered.recent().len(), RECENT_MOST);
    assert_eq!(remembered.recent()[0], format!("pick {}", RECENT_MOST + 2));
}

#[test]
fn the_skin_tone_is_kept() {
    let mut remembered = Remembered::default();
    assert_eq!(remembered.tone(), Tone::Plain);
    remembered.set_tone(Tone::MediumDark);
    assert_eq!(remembered.tone(), Tone::MediumDark);
}

fn window() -> Size {
    Size::new(640.0, 480.0)
}

fn caret() -> Rect {
    Rect::new(Point::new(100.0, 50.0), Size::new(1.0, 20.0))
}

#[test]
fn the_panel_goes_under_the_anchor_from_its_start_edge() {
    let at = place(caret(), Size::new(300.0, 200.0), window(), false);
    assert_eq!(at, Point::new(100.0, 76.0));
}

#[test]
fn the_panel_goes_over_the_anchor_when_there_is_no_room_under_it() {
    let anchor = Rect::new(Point::new(100.0, 400.0), Size::new(1.0, 20.0));
    let at = place(anchor, Size::new(300.0, 200.0), window(), false);
    assert_eq!(at, Point::new(100.0, 194.0));
}

#[test]
fn the_panel_stays_under_the_anchor_when_there_is_no_room_over_it_either() {
    let anchor = Rect::new(Point::new(100.0, 100.0), Size::new(1.0, 20.0));
    let at = place(anchor, Size::new(300.0, 400.0), window(), false);
    assert_eq!(at, Point::new(100.0, 72.0));
}

#[test]
fn the_panel_is_held_inside_the_window_by_a_margin() {
    let anchor = Rect::new(Point::new(600.0, 0.0), Size::new(1.0, 20.0));
    let at = place(anchor, Size::new(300.0, 200.0), window(), false);
    assert_eq!(at, Point::new(332.0, 26.0));
    let corner = Rect::new(Point::new(-50.0, -50.0), Size::new(1.0, 20.0));
    assert_eq!(place(corner, Size::new(300.0, 200.0), window(), false), Point::new(8.0, 8.0));
}

#[test]
fn a_panel_that_reads_right_to_left_ends_at_the_anchors_far_edge() {
    let anchor = Rect::new(Point::new(500.0, 50.0), Size::new(1.0, 20.0));
    let at = place(anchor, Size::new(300.0, 200.0), window(), true);
    assert_eq!(at, Point::new(201.0, 76.0));
}

mod marks {
    //! A chain of the app's own opens the picker unless it met a mark of a
    //! client or a page (section 9.6 of the design).

    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use crate::ids::Address;
    use crate::runtime::Runtime;
    use crate::{
        App, Attributes, Commands, Component, Cx, Declare, Element, Model, ModelCommands, ModelCx,
        Origin, Shared,
    };

    thread_local! {
        static ANSWERED: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    }

    /// Items a client may add.
    #[derive(Default)]
    struct Board {
        items: BTreeSet<u32>,
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Add(u32);

    impl Commands for Add {
        fn id(&self) -> &'static str {
            "board.add"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl ModelCommands for Add {
        type Model = Board;
    }

    impl Model for Board {
        type Command = Add;

        fn declare(d: &mut Declare<Board>) {
            d.reports_touched();
        }

        fn run(&mut self, Add(item): Add, cx: &mut ModelCx<Board>) {
            self.items.insert(item);
            cx.touched(item);
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    enum React {
        To(u32),
        Answered(Option<String>),
    }

    impl Commands for React {
        fn id(&self) -> &'static str {
            match self {
                React::To(_) => "react.to",
                React::Answered(_) => "react.answered",
            }
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    struct Reactions {
        board: Shared<Board>,
    }

    impl Component for Reactions {
        type Command = React;

        fn view(&self) -> Element<React> {
            Element::empty()
        }

        fn run(&mut self, command: React, cx: &mut Cx<Reactions>) {
            match command {
                React::To(item) => {
                    cx.sending_from(&self.board, &item);
                    cx.pick_emoji(React::Answered);
                }
                React::Answered(text) => ANSWERED.with_borrow_mut(|answered| answered.push(text)),
            }
        }
    }

    fn started() -> (Runtime, Address, crate::ids::InstanceId) {
        ANSWERED.with_borrow_mut(Vec::clear);
        let mut runtime = App::new("org.dukovo.test").model(Board::default()).start(
            Box::new(|| "2026-12-12T12:00:00Z".parse().unwrap()),
            crate::rng::Rng::seeded(1),
        );
        let board = Shared::<Board>::of_app();
        runtime.send(Address::Model(board.id()), Box::new(Add(5)), Origin::client("Terminal"));
        runtime.send(Address::Model(board.id()), Box::new(Add(6)), Origin::Person);
        let window = runtime.open_root(Reactions { board });
        runtime.run_until_idle();
        (runtime, Address::Instance(window), window)
    }

    #[test]
    fn a_chain_of_the_apps_own_that_met_a_clients_mark_never_opens_the_picker() {
        let (mut runtime, to, window) = started();
        runtime.send(to, Box::new(React::To(5)), Origin::App);
        runtime.run_until_idle();
        assert!(runtime.take_emoji_asks(window).is_empty());
        assert_eq!(ANSWERED.with_borrow(Clone::clone), [None]);
    }

    #[test]
    fn a_chain_of_the_apps_own_that_met_no_mark_opens_the_picker() {
        let (mut runtime, to, window) = started();
        runtime.send(to, Box::new(React::To(6)), Origin::App);
        runtime.run_until_idle();
        assert_eq!(runtime.take_emoji_asks(window).len(), 1);
        assert!(ANSWERED.with_borrow(Vec::is_empty));
    }

    #[test]
    fn the_person_s_chain_opens_the_picker_on_a_marked_item() {
        let (mut runtime, to, window) = started();
        runtime.send(to, Box::new(React::To(5)), Origin::Person);
        runtime.run_until_idle();
        assert_eq!(runtime.take_emoji_asks(window).len(), 1);
    }
}
