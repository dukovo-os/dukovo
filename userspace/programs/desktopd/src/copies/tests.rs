// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is kept of what was copied, and for how long.

use std::io::{self, PipeWriter, Write};
use std::sync::OnceLock;
use std::thread;
use std::time::Instant;

use dukui::shell::copied;
use dukui_render::image::{Alpha, Image, ImageKind};

use super::*;

const HOURS: Duration = Duration::from_hours(8);
const SOON: Duration = Duration::from_millis(150);

fn noon() -> DateTime {
    "2026-12-12T12:00:00Z".parse().unwrap()
}

/// `wait` after noon, by both clocks.
fn later(wait: Duration) -> Now {
    static START: OnceLock<Instant> = OnceLock::new();
    Now { wall: noon().plus(wait), steady: *START.get_or_init(Instant::now) + wait }
}

/// `minutes` after noon.
fn after(minutes: u64) -> Now {
    later(Duration::from_mins(minutes))
}

fn copy(state: CopyState, number: u32) -> ShellCopy {
    let kinds = if state == CopyState::Held { copied::TEXT } else { 0 };
    ShellCopy { state, number, app: "notes".into(), kinds }
}

fn text(text: &str) -> Taken {
    Taken::new(Contents::of_text(text), true)
}

/// Copies whose history is on.
fn on() -> Copies {
    let mut copies = Copies::default();
    copies.follow(true, HOURS, after(0));
    copies
}

/// Has `words` be copied as `number`, `minutes` after noon.
fn copies_text(copies: &mut Copies, number: u32, words: &str, minutes: u64) {
    let told = copies.told(&copy(CopyState::Held, number), after(minutes));
    assert!(matches!(told, Some(Next::Read(read)) if read == number), "{told:?}");
    copies.read(number, Some(text(words)), after(minutes));
}

/// What is offered when the program of the copy `number` ends at `now`.
fn ended(copies: &mut Copies, number: u32, now: Now) -> Option<Arc<Contents>> {
    match copies.told(&copy(CopyState::ProgramEnded, number), now) {
        Some(Next::Offer(of, contents)) if of == number => Some(contents),
        _ => None,
    }
}

/// The texts of the history.
fn texts(copies: &Copies) -> Vec<String> {
    let shown = copies.entries().iter().map(|entry| match &entry.taken.shown {
        Shown::Text(text) => text.clone(),
        other => format!("{other:?}"),
    });
    shown.collect()
}

fn id(copies: &Copies, words: &str) -> u64 {
    let entry = copies.entries().iter().find(|e| e.taken.shown == Shown::Text(words.into()));
    entry.unwrap().id
}

#[test]
fn the_last_copy_is_offered_when_its_program_ends_with_the_history_off() {
    let mut copies = Copies::default();
    copies.follow(false, HOURS, after(0));
    copies_text(&mut copies, 7, "kept", 0);
    assert!(!copies.on() && copies.entries().is_empty(), "it is off until it is turned on");
    let offered = ended(&mut copies, 7, after(1)).unwrap().offer(false);
    assert_eq!(&*offered.bytes("text/plain;charset=utf-8").unwrap().get(), b"kept");
    assert!(ended(&mut copies, 7, after(1)).is_none(), "it is offered once");
}

#[test]
fn what_is_copied_next_drops_the_last_copy_whatever_it_is() {
    for state in [CopyState::Hidden, CopyState::Cleared, CopyState::Held] {
        let mut copies = Copies::default();
        copies_text(&mut copies, 1, "before", 0);
        copies.told(&copy(state, 2), after(1));
        assert!(ended(&mut copies, 1, after(1)).is_none(), "{state:?}");
        assert!(ended(&mut copies, 2, after(1)).is_none(), "{state:?} was not read");
    }
}

#[test]
fn a_read_that_ends_after_the_next_copy_is_let_go() {
    let mut copies = on();
    copies.told(&copy(CopyState::Held, 1), after(0));
    copies.told(&copy(CopyState::Hidden, 0), after(0));
    copies.read(1, Some(text("late")), after(0));
    assert!(copies.entries().is_empty());
    assert!(ended(&mut copies, 1, after(0)).is_none());
}

#[test]
fn a_program_that_ends_before_it_was_read_leaves_nothing() {
    let mut copies = on();
    copies.told(&copy(CopyState::Held, 1), after(0));
    assert!(ended(&mut copies, 1, after(0)).is_none());
    assert_eq!(copies.wanted().load(Ordering::Relaxed), 0, "the read goes on for nothing");
    copies.read(1, Some(text("half")), after(0));
    assert!(copies.entries().is_empty());
}

#[test]
fn a_long_copy_whose_program_ends_as_it_was_read_is_not_kept() {
    let long = "a".repeat(PIPE + 1);
    for (ends, kept) in [(Duration::ZERO, false), (CUT_SHORT, true)] {
        let mut copies = on();
        copies_text(&mut copies, 1, &long, 0);
        assert_eq!(ended(&mut copies, 1, later(ends)).is_some(), kept);
        assert_eq!(copies.entries().len(), usize::from(kept));
    }
    let mut copies = on();
    copies_text(&mut copies, 1, "short", 0);
    assert!(ended(&mut copies, 1, after(0)).is_some(), "a short one was in the pipe whole");
}

#[test]
fn the_same_copied_twice_is_one_entry_that_moves_to_the_top() {
    let mut copies = on();
    copies_text(&mut copies, 1, "one", 0);
    copies_text(&mut copies, 2, "two", 1);
    let one = id(&copies, "one");
    copies.pin(one);
    copies_text(&mut copies, 3, "one", 2);
    assert_eq!(texts(&copies), ["one", "two"]);
    let entry = copies.entry(one).unwrap();
    assert!(entry.pinned && entry.at == after(2), "{entry:?}");
}

#[test]
fn the_oldest_that_is_not_pinned_goes_when_there_are_too_many() {
    let mut copies = on();
    copies_text(&mut copies, 1, "0", 0);
    let first = id(&copies, "0");
    copies.pin(first);
    for number in 1..=ENTRIES_MOST {
        copies_text(&mut copies, number as u32 + 1, &number.to_string(), 0);
    }
    let texts = texts(&copies);
    assert_eq!(texts.len(), ENTRIES_MOST);
    assert!(texts.contains(&"0".into()) && !texts.contains(&"1".into()), "{texts:?}");
}

#[test]
fn the_history_holds_no_more_bytes_than_it_may() {
    let mut copies = on();
    for (number, letter) in ["a", "b", "c"].into_iter().enumerate() {
        copies_text(&mut copies, number as u32 + 1, &letter.repeat(COPY_MOST), 0);
    }
    assert_eq!(copies.entries().len(), 2);
    assert!(copies.entries()[1].taken.sought.starts_with('b'));
    // With all of it pinned, the new one is the oldest that is not.
    let pinned: Vec<u64> = copies.entries().iter().map(|entry| entry.id).collect();
    pinned.iter().for_each(|id| copies.pin(*id));
    copies_text(&mut copies, 9, "small", 0);
    assert_eq!(copies.entries().iter().map(|entry| entry.id).collect::<Vec<_>>(), pinned);
}

#[test]
fn a_copy_is_dropped_after_its_hours_and_a_pinned_one_stays() {
    let mut copies = on();
    copies_text(&mut copies, 1, "pinned", 0);
    let pinned = id(&copies, "pinned");
    copies.pin(pinned);
    assert_eq!(copies.due(HOURS, after(2)), None);
    copies_text(&mut copies, 2, "old", 1);
    copies_text(&mut copies, 3, "new", 2);
    assert_eq!(copies.due(HOURS, after(2)), Some(after(1).wall.plus(HOURS)));
    assert!(copies.follow(true, HOURS, later(Duration::from_mins(1) + HOURS)), "one is over");
    assert_eq!(texts(&copies), ["new", "pinned"]);
}

#[test]
fn a_clock_that_is_set_back_keeps_no_copy_longer_than_its_hours() {
    let mut copies = on();
    copies_text(&mut copies, 1, "password", 0);
    let day = Duration::from_hours(24);
    let set_back = |ran| Now { wall: noon().plus(ran).minus(day), ..later(ran) };
    let hour = Duration::from_hours(1);
    assert!(!copies.follow(true, HOURS, set_back(hour)), "nothing changed");
    assert_eq!(texts(&copies), ["password"]);
    // The timer is set by the clock as it is now.
    let due = copies.due(HOURS, set_back(hour));
    assert_eq!(due, Some(set_back(HOURS).wall));
    assert!(copies.follow(true, HOURS, set_back(HOURS)));
    assert!(copies.entries().is_empty());
}

#[test]
fn a_copy_is_over_by_the_wall_clock_after_the_machine_slept() {
    let mut copies = on();
    copies_text(&mut copies, 1, "password", 0);
    let woke = Now { wall: noon().plus(HOURS), ..after(1) };
    copies.follow(true, HOURS, woke);
    assert!(copies.entries().is_empty());
}

#[test]
fn turning_the_history_off_empties_it_and_keeps_the_last_copy() {
    let mut copies = on();
    copies_text(&mut copies, 1, "pinned", 0);
    let pinned = id(&copies, "pinned");
    copies.pin(pinned);
    copies.told(&copy(CopyState::Hidden, 0), after(0));
    copies_text(&mut copies, 2, "last", 0);
    assert!(copies.follow(false, HOURS, after(0)));
    assert!(copies.follow(true, HOURS, after(0)));
    assert!(copies.entries().is_empty() && !copies.left_out());
    assert!(ended(&mut copies, 2, after(1)).is_some());
}

#[test]
fn a_secret_is_only_known_to_have_been_left_out() {
    let mut copies = on();
    copies.told(&copy(CopyState::Hidden, 0), after(0));
    assert!(copies.left_out() && copies.entries().is_empty());
    assert_eq!(copies.due(HOURS, after(2)), Some(after(0).wall.plus(HOURS)));
    assert!(copies.follow(true, HOURS, later(HOURS)));
    assert!(!copies.left_out(), "that is over too");
}

#[test]
fn what_is_removed_leaves_the_clipboard_if_the_desktop_offers_it() {
    let mut copies = on();
    copies_text(&mut copies, 1, "one", 0);
    copies_text(&mut copies, 2, "two", 0);
    let (one, two) = (id(&copies, "one"), id(&copies, "two"));
    assert!(ended(&mut copies, 2, after(1)).is_some());
    assert!(!copies.remove(Some(one)), "the last copy is another");
    assert!(copies.remove(Some(two)));
    assert!(copies.entries().is_empty());
    // One that its program offers still is not kept for its end.
    copies_text(&mut copies, 3, "three", 2);
    assert!(!copies.remove(None));
    assert!(ended(&mut copies, 3, after(4)).is_none());
}

#[test]
fn clearing_leaves_what_is_pinned_and_forgets_that_something_was_left_out() {
    let mut copies = on();
    copies_text(&mut copies, 1, "pinned", 0);
    let pinned = id(&copies, "pinned");
    copies.pin(pinned);
    copies_text(&mut copies, 2, "other", 0);
    copies.told(&copy(CopyState::Hidden, 0), after(0));
    assert!(!copies.remove(None));
    assert_eq!(texts(&copies), ["pinned"]);
    assert!(!copies.left_out());
    copies.pin(pinned);
    assert!(!copies.entries()[0].pinned, "a second time unpins it");
}

#[test]
fn a_refused_paste_leaves_the_last_copy_as_it_was() {
    let mut copies = on();
    copies_text(&mut copies, 1, "one", 0);
    copies_text(&mut copies, 2, "two", 0);
    let one = Arc::clone(&copies.entries()[1].taken.contents);
    copies.pastes(Arc::clone(&one));
    copies.answered(Pasted::Refused);
    assert_eq!(copies.pasted(), (1, Some(Pasted::Refused)));
    assert!(ended(&mut copies, 2, after(1)).is_some(), "the last copy is still the program's");
    copies.pastes(one);
    copies.answered(Pasted::Pressed);
    let one = id(&copies, "one");
    assert!(copies.remove(Some(one)), "the desktop offers what it pasted");
}

/// Pipes for a copy of `kinds`, and their ends to write to.
fn reading(kinds: &[u32]) -> (Reading, Vec<PipeWriter>) {
    let ends: Vec<_> = kinds.iter().map(|_| io::pipe().unwrap()).collect();
    let (readers, writers): (Vec<_>, Vec<_>) = ends.into_iter().unzip();
    let pipes = kinds.iter().copied().zip(readers).collect();
    (Reading { number: 1, pipes, wanted: Arc::new(AtomicU32::new(1)) }, writers)
}

/// What is read when `written` is written as each kind.
fn written(written: &[(u32, Vec<u8>)]) -> Option<Contents> {
    let kinds: Vec<u32> = written.iter().map(|(kind, _)| *kind).collect();
    let (reading, writers) = reading(&kinds);
    let read = thread::spawn(move || reading.read(WRITTEN_WITHIN));
    for (mut writer, (_, bytes)) in writers.into_iter().zip(written) {
        // The reader closes the pipe of a copy that is too long.
        let _ = writer.write_all(bytes);
    }
    read.join().unwrap()
}

/// A picture of 30 by 20 pixels.
fn picture() -> Vec<u8> {
    let pixels = [40, 120, 90, 255].repeat(30 * 20);
    Image::new(30, 20, pixels, Alpha::Straight).unwrap().encode(ImageKind::Png).unwrap()
}

#[test]
fn a_copy_is_read_in_every_way_that_is_worth_keeping() {
    let files = b"file:///home/dana/My%20plan.txt\r\nfile:///home/dana/b.txt\r\n".to_vec();
    let contents = written(&[
        (copied::TEXT, b"words".to_vec()),
        (copied::RICH, b"<b>words</b>".to_vec()),
        (copied::PICTURE, picture()),
        (copied::FILES, files),
    ]);
    let contents = contents.unwrap();
    let offer = contents.offer(false);
    for kind in ["text/plain", "UTF8_STRING", "text/html", "image/png", "text/uri-list"] {
        assert!(offer.bytes(kind).is_some(), "{kind}");
    }
    let plain = contents.offer(true);
    let kinds = plain.kinds();
    assert!(kinds.iter().all(|kind| offer.bytes(kind) == offer.bytes("text/plain")), "{kinds:?}");
    assert_eq!(
        Taken::new(contents, true).shown,
        Shown::Files(vec!["My plan.txt".into(), "b.txt".into()], 2)
    );
}

#[test]
fn a_copied_file_is_named_as_every_app_names_it() {
    let files = b"file:///home/dana/Trip%E2%80%AEgpj.exe\r\n".to_vec();
    let contents = written(&[(copied::FILES, files)]).unwrap();
    assert_eq!(
        Taken::new(contents, true).shown,
        Shown::Files(vec!["Trip\u{25a1}gpj.exe".into()], 1)
    );
}

#[test]
fn a_part_that_is_not_what_it_is_called_is_left_out() {
    let contents = written(&[
        (copied::TEXT, vec![0xff, 0xfe]),
        (copied::RICH, Vec::new()),
        (copied::PICTURE, b"no picture".to_vec()),
    ]);
    assert_eq!(contents, None);
}

#[test]
fn a_copy_that_is_too_long_is_not_kept() {
    let most = vec![b'a'; COPY_MOST];
    assert_eq!(written(&[(copied::TEXT, most.clone())]).unwrap().len(), COPY_MOST);
    let and_one = [(copied::TEXT, most), (copied::RICH, b"b".to_vec())];
    assert_eq!(written(&and_one), None, "all that it is read as counts");
}

#[test]
fn a_program_that_never_closes_its_pipe_holds_back_that_part_alone() {
    let (reading, mut writers) = reading(&[copied::TEXT, copied::RICH]);
    writers[1].write_all(b"<b>").unwrap();
    writers[0].write_all(b"words").unwrap();
    writers.remove(0);
    let began = Instant::now();
    let contents = reading.read(SOON).unwrap();
    assert!(began.elapsed() < WRITTEN_WITHIN);
    assert_eq!(contents, Contents::of_text("words"));
}

#[test]
fn a_read_ends_when_something_else_is_copied() {
    let (reading, _writers) = reading(&[copied::TEXT]);
    let wanted = Arc::clone(&reading.wanted);
    let read = thread::spawn(move || reading.read(Duration::from_hours(1)));
    wanted.store(2, Ordering::Relaxed);
    assert_eq!(read.join().unwrap(), None);
}

#[test]
fn a_list_shows_the_first_two_lines_with_nothing_that_hides_the_rest() {
    let taken = text("\n\n  first\tline \u{1b}[31m\r\n \nsec\u{202e}ond\nthird");
    assert_eq!(taken.shown, Shown::Text("first line [31m\nsecond".into()));
    let long = text(&"é".repeat(1 << 20));
    let Shown::Text(shown) = &long.shown else { panic!("{long:?}") };
    assert!(shown.chars().count() < 200 && long.sought.chars().count() < 5000);
}

#[test]
fn a_picture_is_shown_small_unless_pictures_are_left_out() {
    let contents = written(&[(copied::PICTURE, picture())]).unwrap();
    let Shown::Picture(Some(small), size) = Taken::new(contents.clone(), true).shown else {
        panic!("no picture")
    };
    assert_eq!((size, small.0.width(), small.0.height()), ((30, 20), 30, 20));
    assert_eq!(Taken::new(contents, false).shown, Shown::Picture(None, (30, 20)));
}

#[test]
fn nothing_that_was_copied_is_in_what_the_copies_print() {
    let mut copies = on();
    copies_text(&mut copies, 1, "hunter2", 0);
    copies.pastes(Arc::clone(&copies.entries()[0].taken.contents));
    let printed = format!("{copies:?} {:?}", text("hunter2"));
    assert!(!printed.contains("hunter2"), "{printed}");
}

#[test]
fn a_pin_that_would_leave_no_place_for_the_next_copy_is_refused() {
    let mut copies = on();
    for number in 1..=ENTRIES_MOST {
        copies_text(&mut copies, number as u32, &number.to_string(), 0);
        let newest = id(&copies, &number.to_string());
        assert_eq!(copies.may_pin(newest), number < ENTRIES_MOST);
        copies.pin(newest);
    }
    copies_text(&mut copies, 99, "next", 0);
    assert!(texts(&copies).contains(&"next".into()));
}
