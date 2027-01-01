// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens driven by keys, as a person drives them, on a computer
//! made by hand, and drawn on a test terminal of the design's 100 by 31.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{Access, App, Id, Modal, Outcome, Page, Row, SetupFile, user_name};
use super::draw::{self, wrap};
use super::speak::{self, Heard};
use manifest::feature;

use crate::answers::{Answers, Layout, Network, Profile, TextSize};
use crate::features::Offered;
use crate::log::{Event, Step};
use crate::machine::{Card, DiskInfo, Machine};
use crate::windows::{Refused, Windows};

/// A GPT on a disk of `gib` GiB, with a partition of each `(alias, MiB)`
/// in turn.
fn table(gib: u64, parts: &[(&str, u64)]) -> disk::Table {
    let mut rng = disk::Rng::seeded(3);
    let mut table = disk::Table::new(disk::Scheme::Gpt, 512, (gib << 30) / 512, &mut rng).unwrap();
    for (alias, mib) in parts {
        let kind = disk::types::parse(alias, disk::Scheme::Gpt).unwrap();
        let end = disk::End::Sectors(mib << 11);
        let new = disk::New { name: (*alias).to_string(), ..disk::New::of(kind, end) };
        table.add(new, &mut rng).unwrap();
    }
    table
}

/// A computer with a Windows SSD, its 100 GiB C: 41 GiB full, the
/// install stick, a blank disk, a disk with a data partition and room
/// beside it, and a network card; it started the stick by UEFI.
fn machine() -> Machine {
    let disk = |name: &str, gib: u64, model: &str, table: Option<disk::Table>, stick: bool| {
        let partitions = table.iter().flat_map(|t| &t.partitions);
        DiskInfo {
            name: name.into(),
            bytes: gib << 30,
            model: model.into(),
            rotational: Some(false),
            partitions: partitions.map(|p| p.kind.to_string().to_lowercase()).collect(),
            stick,
            sector_size: 512,
            table,
            windows: None,
        }
    };
    let windows =
        table(128, &[("efi", 100), ("windows-reserved", 16), ("windows-data", 100 << 10)]);
    let mut ssd = disk("sda", 128, "SK hynix SC311", Some(windows), false);
    ssd.windows = Some(Windows {
        partition: 3,
        bytes: 100 << 30,
        used: 41 << 30,
        smallest: 42 << 30,
        refused: None,
        boot_manager: 1,
    });
    Machine {
        disks: vec![
            ssd,
            disk("sdb", 16, "SanDisk Ultra", Some(table(16, &[("dukovo-live", 2048)])), true),
            disk("vda", 4, "", None, false),
            disk("vdb", 16, "", Some(table(16, &[("linux", 4096)])), false),
        ],
        cards: vec![Card {
            name: "net0".into(),
            model: "Intel 82574L".into(),
            carrier: true,
            speed: Some(1000),
            addresses: vec!["10.0.2.15/24".into()],
        }],
        memory: 1 << 30,
        layouts: vec![("us".into(), "English (US)".into()), ("de".into(), "German".into())],
        zones: vec!["UTC".into(), "America/Denver".into(), "Europe/Berlin".into()],
        boot_entries: true,
        tpm: false,
        serial_console: false,
        speech: false,
        edition: None,
        secure_boot: false,
        setup_mode: false,
    }
}

fn app() -> App {
    app_with(machine())
}

/// The screens on `machine`, with the features a release offers.
fn app_with(machine: Machine) -> App {
    let mut app = App::new(machine, "0.14.0", 600 << 20);
    app.features = offered();
    app
}

/// The features a release offers: File sharing, and one whose bundles
/// come from a catalog.
fn offered() -> Vec<Offered> {
    let sharing = "feature_version = 1\nname = \"File sharing\"\nabout = \"Shares \
                   folders.\"\nservices = [\"smbd\", \"nfsd\"]\n";
    let mail = "feature_version = 1\nname = \"Mail\"\nabout = \"Mail.\"\nbundles = \
                [\"org.postfix.postfix\"]\n";
    [("file-sharing", sharing), ("mail", mail)]
        .into_iter()
        .map(|(id, text)| Offered { id: id.into(), feature: feature::from_toml(text).unwrap() })
        .collect()
}

/// Goes on from the Software page as it is, and from the encryption page
/// before it.
fn through_software(app: &mut App) {
    if app.page == Page::Encryption {
        press(app, KeyCode::Enter);
    }
    assert_eq!(app.page, Page::Software, "{:?}", app.problem);
    focus(app, Id::Next);
    press(app, KeyCode::Enter);
}

/// What the screens show, a line a row.
fn screen(app: &App) -> String {
    screen_of(app, 100, 31)
}

/// What the screens show on a screen of `cols` by `rows`.
fn screen_of(app: &App, cols: u16, rows: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    assert_no_missing_messages(&text);
    text
}

/// Fails if `text` shows a message the messages file lacks: its id in
/// brackets, `[page-welcome]`.
fn assert_no_missing_messages(text: &str) {
    for (start, _) in text.match_indices('[') {
        let id: String =
            text[start + 1..].chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
        let closed = text[start + 1 + id.len()..].starts_with(']');
        assert!(!(closed && id.contains('-')), "a message is missing: [{id}]\n{text}");
    }
}

fn press(app: &mut App, code: KeyCode) -> Outcome {
    app.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// Focuses the field `id`.
fn focus(app: &mut App, id: Id) {
    app.focus = app
        .focusable()
        .iter()
        .position(|f| *f == id)
        .unwrap_or_else(|| panic!("{id:?} is not on {:?}", app.page));
}

/// Answers each page as a person would, up to the review.
fn to_review(app: &mut App) {
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Network);
    focus(app, Id::Hostname);
    for _ in 0.."dukovo".len() {
        press(app, KeyCode::Backspace);
    }
    type_text(app, "web01");
    focus(app, Id::Zone);
    press(app, KeyCode::Char('a'));
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Disk, "{:?}", app.problem);
    focus(app, Id::Disk(2));
    press(app, KeyCode::Char(' '));
    press(app, KeyCode::Enter);
    through_software(app);
    assert_eq!(app.page, Page::You, "{:?}", app.problem);
    type_text(app, "Alice Liddell");
    press(app, KeyCode::Tab);
    press(app, KeyCode::Tab);
    type_text(app, "queen of hearts");
    press(app, KeyCode::Tab);
    type_text(app, "queen of hearts");
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
}

#[test]
fn an_install_over_the_serial_port_keeps_a_console_there() {
    let mut app = App::new(Machine { serial_console: true, ..machine() }, "0.14.0", 600 << 20);
    app.features = offered();
    to_review(&mut app);
    let shown = screen(&app);
    let settings = "web01 · net0 DHCP · America/Denver · keyboard us · serial console ttyS0";
    assert!(shown.contains(settings), "{shown}");
    let answers = app.answers().unwrap();
    assert_eq!(answers.serial_console, Some(true));
    // The screen's installs say nothing of it, and keep none.
    let mut app = self::app();
    to_review(&mut app);
    assert!(!screen(&app).contains("serial console"));
    assert_eq!(app.answers().unwrap().serial_console, Some(false));
}

#[test]
fn the_serial_ports_screens_are_plain_ascii() {
    let app = App::new(Machine { serial_console: true, ..machine() }, "0.14.0", 600 << 20);
    let mut terminal = Terminal::new(TestBackend::new(100, 31)).unwrap();
    terminal
        .draw(|frame| {
            draw::draw(frame, &app);
            draw::plain(frame.buffer_mut());
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let shown: String = (0..buffer.area.height)
        .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
        .map(|at| buffer[at].symbol())
        .collect();
    // The box, its title and the marks, as the design draws them there.
    assert!(shown.contains("+- Install Dukovo 0.14.0 (serial console) ---"), "{shown}");
    assert!(shown.contains("Step 1 of 6 - Welcome"), "{shown}");
    assert!(shown.contains("< English (US) >"), "{shown}");
    assert!(shown.contains("(*) Step by step"), "{shown}");
    assert!(shown.is_ascii(), "{shown}");
}

#[test]
fn every_step_is_answered_by_keys_and_the_answers_check() {
    let mut app = app();
    let shown = screen(&app);
    assert!(shown.contains("Install Dukovo 0.14.0"), "{shown}");
    assert!(shown.contains("Step 1 of 6 · Welcome"), "{shown}");
    assert!(shown.contains("‹ English (US) ›"), "{shown}");
    assert!(shown.contains("< Next >"), "{shown}");
    to_review(&mut app);
    let shown = screen(&app);
    for needle in [
        "Erase     vda",
        "Dukovo root",
        "web01 · net0 DHCP · America/Denver · keyboard us",
        "alice (Alice Liddell), administrator",
        "Untouched sda",
        "Type vda to confirm",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(
        !shown.contains("sdb  SanDisk"),
        "the stick is not untouched, it is not a target:\n{shown}"
    );
    // Install asks for the disk's name first.
    focus(&mut app, Id::Install);
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Stay);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("Type vda")));
    assert_eq!(app.focused(), Some(Id::Confirm));
    type_text(&mut app, "vda");
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Install);
    assert_eq!(app.page, Page::Installing);
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!(answers.target(), "vda");
    assert_eq!(answers.disk.layout, Layout::Guided);
    assert_eq!(answers.disk.swap_gib, 1);
    assert_eq!(answers.hostname(), "web01");
    assert_eq!(answers.time_zone(), "America/Denver");
    assert_eq!(answers.keyboard, "us");
    assert_eq!(
        (answers.admin.name.as_str(), answers.admin.user.as_str()),
        ("Alice Liddell", "alice")
    );
    assert!(matches!(answers.network.get("net0"), Some(Network::Dhcp(word)) if word == "dhcp"));
    assert_eq!(app.passwords(), ["queen of hearts"]);
    app.forget_passwords();
    assert_eq!(app.passwords(), [""]);
}

#[test]
fn the_welcome_pages_accessibility_is_set_at_once_and_installed() {
    let mut app = app();
    assert_eq!(app.access, Access::default());
    let shown = screen(&app);
    for needle in
        ["[ ] Screen reader", "Text size", "‹ Normal ›", "[ ] Sticky keys", "[ ] Slow keys"]
    {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    // Each change is for the live system to take at once.
    focus(&mut app, Id::TextSize);
    assert_eq!(press(&mut app, KeyCode::Right), Outcome::Access);
    assert_eq!(app.access.text_size, TextSize::Larger);
    focus(&mut app, Id::StickyKeys);
    assert_eq!(press(&mut app, KeyCode::Char(' ')), Outcome::Access);
    assert!(app.access.sticky_keys);
    focus(&mut app, Id::Reader);
    assert_eq!(press(&mut app, KeyCode::Char(' ')), Outcome::Access);
    // Moving the focus changes nothing.
    assert_eq!(press(&mut app, KeyCode::Tab), Outcome::Stay);
    // The focused field is marked in the margin, not by colour alone.
    let shown = screen(&app);
    let line = shown.lines().find(|line| line.contains("Text size")).unwrap();
    assert!(line.contains("› Text size"), "{shown}");
    // The installed system has them, and the review says so.
    to_review(&mut app);
    let shown = screen(&app);
    assert!(shown.contains("keyboard us · screen reader · larger text ·"), "{shown}");
    let access = app.answers().unwrap().accessibility;
    assert_eq!(access.screen_reader, Some(true));
    assert_eq!(
        (access.text_size, access.sticky_keys, access.slow_keys),
        (TextSize::Larger, true, false)
    );
    // With the reader off, an install without speech says nothing of it;
    // one with speech says it is off.
    let app = self::app();
    assert_eq!(app.answers().map(|a| a.accessibility.screen_reader).ok(), Some(None));
    let mut app = App::new(Machine { speech: true, ..machine() }, "0.14.0", 600 << 20);
    assert!(app.access.reader);
    focus(&mut app, Id::Reader);
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.answers().map(|a| a.accessibility.screen_reader).ok(), Some(Some(false)));
}

#[test]
fn the_screen_reader_hears_each_page_its_focus_and_each_key() {
    let mut app = app();
    let heard = Heard::of(&app);
    let said = speak::speech(None, &heard).unwrap();
    assert!(
        said.starts_with("Install Dukovo 0.14.0. Welcome, step 1 of 6. This installs"),
        "{said}"
    );
    assert!(said.contains("Escape back"), "{said}");
    assert!(
        said.ends_with(
            "Language, list, English (United States). more languages come in a later release."
        ),
        "{said}"
    );
    // The focus moves: only the field is said.
    press(&mut app, KeyCode::Tab);
    let now = Heard::of(&app);
    assert_eq!(
        speak::speech(Some(&heard), &now).as_deref(),
        Some("Keyboard layout, list, English (US).")
    );
    // A choice, with its place among those beside it.
    focus(&mut app, Id::FromFile);
    let heard = Heard::of(&app);
    let said = speak::speech(Some(&now), &heard).unwrap();
    assert!(said.starts_with("From a setup file, choice, 2 of 2, not selected."), "{said}");
    press(&mut app, KeyCode::Char(' '));
    let now = Heard::of(&app);
    assert_eq!(speak::speech(Some(&heard), &now).as_deref(), Some("selected."));
    // A new page is said whole; a password's characters never are.
    focus(&mut app, Id::StepByStep);
    press(&mut app, KeyCode::Char(' '));
    to_review(&mut app);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::You);
    let heard = Heard::of(&app);
    let said = speak::speech(None, &heard).unwrap();
    assert!(said.starts_with("You, step 5 of 6."), "{said}");
    focus(&mut app, Id::Password);
    let before = Heard::of(&app);
    let said = speak::speech(Some(&heard), &before).unwrap();
    assert!(said.starts_with("Password, password, 15 characters."), "{said}");
    press(&mut app, KeyCode::Char('x'));
    let now = Heard::of(&app);
    assert_eq!(speak::speech(Some(&before), &now).as_deref(), Some("star."));
}

#[test]
fn a_note_too_long_for_its_line_goes_under_its_field() {
    let mut app = app();
    press(&mut app, KeyCode::Enter);
    let shown = screen(&app);
    let note = "Left and Right, or type the start of its name";
    let line = shown.lines().find(|line| line.contains(note)).unwrap_or_else(|| panic!("{shown}"));
    assert!(!line.contains("Time zone"), "{shown}");
    // A note that fits stays beside its field.
    assert!(
        shown
            .lines()
            .any(|line| line.contains("Automatic (DHCP)") && line.contains("got 10.0.2.15/24"))
    );
    press(&mut app, KeyCode::Esc);
    assert!(screen(&app).contains("more languages come in a later release"));
}

#[test]
fn a_zone_is_found_by_the_start_of_its_name() {
    let mut app = app();
    let zones = ["UTC", "Africa/Abidjan", "America/Danmarkshavn", "America/Denver", "Asia/Tokyo"];
    app.machine.zones = zones.map(String::from).to_vec();
    press(&mut app, KeyCode::Enter);
    focus(&mut app, Id::Zone);
    type_text(&mut app, "america/de");
    assert_eq!(app.machine.zones[app.zone], "America/Denver");
    // Left starts the letters again.
    press(&mut app, KeyCode::Left);
    assert_eq!(app.machine.zones[app.zone], "America/Danmarkshavn");
    type_text(&mut app, "as");
    assert_eq!(app.machine.zones[app.zone], "Asia/Tokyo");
    // One letter steps through the names it starts.
    press(&mut app, KeyCode::Right);
    type_text(&mut app, "a");
    assert_eq!(app.machine.zones[app.zone], "Africa/Abidjan");
}

#[test]
fn each_page_refuses_what_an_answers_file_would() {
    let mut app = app();
    press(&mut app, KeyCode::Enter);
    focus(&mut app, Id::Hostname);
    type_text(&mut app, " box");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Network);
    assert!(
        app.problem.as_deref().is_some_and(|p| p.starts_with("hostname:")),
        "{:?}",
        app.problem
    );
    assert!(screen(&app).contains("! hostname:"));
    // A fixed address must be one.
    focus(&mut app, Id::Hostname);
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    focus(&mut app, Id::Fixed);
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::Address);
    type_text(&mut app, "10.0.0.20");
    press(&mut app, KeyCode::Enter);
    assert!(
        app.problem.as_deref().is_some_and(|p| p.starts_with("network.net0:")),
        "{:?}",
        app.problem
    );
    type_text(&mut app, "/24");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Disk, "{:?}", app.problem);
    // The stick cannot be chosen, and swap is at most 64 GiB.
    assert!(!app.focusable().contains(&Id::Disk(1)));
    assert!(screen(&app).contains("the install stick, can't be chosen"));
    focus(&mut app, Id::Swap);
    type_text(&mut app, "00");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Disk);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("disk")), "{:?}", app.problem);
    for _ in 0..2 {
        press(&mut app, KeyCode::Backspace);
    }
    press(&mut app, KeyCode::Enter);
    through_software(&mut app);
    assert_eq!(app.page, Page::You, "{:?}", app.problem);
    // Passwords typed differently are refused, and a name must be given.
    type_text(&mut app, "Alice");
    focus(&mut app, Id::Password);
    type_text(&mut app, "abc");
    let shown = screen(&app);
    assert!(shown.contains("This password is short"), "{shown}");
    assert!(shown.contains("•••") && !shown.contains("abc"), "{shown}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::You);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("differ")));
    focus(&mut app, Id::Repeat);
    type_text(&mut app, "abc");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
    // Esc goes back, keeping the answers.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::You);
    assert_eq!(app.user, "alice");
}

#[test]
fn the_disk_page_warns_before_windows_is_erased() {
    let mut app = app();
    app.page = Page::Disk;
    app.focus = 0;
    let shown = screen(&app);
    assert!(shown.contains("Windows, 3 partitions"), "{shown}");
    assert!(shown.contains("Erasing sda deletes Windows and everything on it."), "{shown}");
    assert!(shown.contains("vda, vdb stay untouched"), "{shown}");
    focus(&mut app, Id::Disk(2));
    press(&mut app, KeyCode::Char(' '));
    let shown = screen(&app);
    assert!(!shown.contains("Erasing"), "{shown}");
    assert!(shown.contains("sda, vdb stay untouched"), "{shown}");
}

#[test]
fn the_disk_page_says_whether_secure_boot_is_on_and_offers_it_only_in_setup_mode() {
    let mut app = app_with(Machine { secure_boot: true, ..machine() });
    app.page = Page::Disk;
    let shown = screen(&app);
    assert!(shown.contains("Secure Boot is on in the firmware."), "{shown}");
    assert!(!app.focusable().contains(&Id::SecureBoot), "nothing to offer when it is on");

    let mut app = app_with(Machine { secure_boot: false, setup_mode: false, ..machine() });
    app.page = Page::Disk;
    let shown = screen(&app);
    assert!(!shown.contains("Secure Boot"), "nothing to say or offer:\n{shown}");
    assert!(!app.focusable().contains(&Id::SecureBoot));

    let mut bios = app_with(Machine { boot_entries: false, ..machine() });
    bios.page = Page::Disk;
    assert!(!screen(&bios).contains("Secure Boot"), "a BIOS has none to say");
}

#[test]
fn in_setup_mode_the_offer_is_off_until_chosen_and_the_answers_carry_it() {
    let mut app = app_with(Machine { setup_mode: true, ..machine() });
    app.page = Page::Disk;
    focus(&mut app, Id::SecureBoot);
    let shown = screen(&app);
    for needle in [
        "[ ] Turn on Secure Boot with Dukovo's certificate",
        "the firmware then starts only programs signed by Dukovo or Microsoft",
        "secureboot changes it",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!app.answers().unwrap().secure_boot, "off by default");
    focus(&mut app, Id::SecureBoot);
    press(&mut app, KeyCode::Char(' '));
    assert!(screen(&app).contains("[x] Turn on Secure Boot with Dukovo's certificate"));
    let answers = app.answers().unwrap();
    assert!(answers.secure_boot);
    // A choice made while the firmware was in setup mode is not carried
    // to a machine that is not.
    app.machine.setup_mode = false;
    assert!(!app.answers().unwrap().secure_boot);
}

#[test]
fn the_review_and_the_last_page_say_what_happened_to_secure_boot() {
    let mut app = app_with(Machine { setup_mode: true, ..machine() });
    app.secure_boot = true;
    to_review(&mut app);
    let shown = screen_of(&app, 100, 60);
    assert!(shown.contains("Secure Boot on with Dukovo's"), "{shown}");
    type_text(&mut app, "vda");
    press(&mut app, KeyCode::Enter);
    app.told(Event::SecureBoot(Ok("Secure Boot is on, with Dukovo's certificate.".into())));
    app.finished(Ok("Dukovo 0.14.0 is installed on vda.".into()));
    let shown = screen(&app);
    assert!(shown.contains("Secure Boot is on, with Dukovo's certificate."), "{shown}");
    assert!(shown.contains("Remove the install stick, then restart."), "{shown}");
    let spoken = speak::speech(None, &Heard::of(&app)).unwrap();
    assert!(spoken.contains("Secure Boot is on, with Dukovo's certificate."), "{spoken}");
}

#[test]
fn a_failure_to_turn_it_on_shows_on_the_last_page_and_the_install_still_succeeded() {
    let mut app = app_with(Machine { setup_mode: true, ..machine() });
    app.told(Event::SecureBoot(Err("Secure Boot was not turned on, so the system starts with it off. The command said: the firmware is not in setup mode".into())));
    app.finished(Ok("Dukovo 0.14.0 is installed on vda.".into()));
    assert_eq!(app.page, Page::Done);
    let shown = screen(&app);
    assert!(shown.contains("Secure Boot was not turned on"), "{shown}");
    assert!(shown.contains("not in setup mode"), "{shown}");
    assert!(shown.contains("< Restart >"), "{shown}");
}

/// Goes on from the Disk page, with `disk` and the layout `layout`
/// chosen.
fn choose_layout(app: &mut App, disk: usize, layout: Id) {
    app.page = Page::Disk;
    focus(app, Id::Disk(disk));
    press(app, KeyCode::Char(' '));
    focus(app, layout);
    press(app, KeyCode::Char(' '));
    press(app, KeyCode::Enter);
}

/// Answers the You page, so that the review shows.
fn answer_you(app: &mut App) {
    through_software(app);
    assert_eq!(app.page, Page::You, "{:?}", app.problem);
    type_text(app, "Alice Liddell");
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
}

#[test]
fn the_free_space_layout_keeps_the_partitions_there() {
    let mut app = app();
    app.page = Page::Disk;
    // A disk that starts Windows is not for it.
    focus(&mut app, Id::Disk(0));
    press(&mut app, KeyCode::Char(' '));
    let shown = screen(&app);
    assert!(shown.contains("sda starts a system already"), "{shown}");
    assert!(!app.focusable().contains(&Id::Free), "it cannot be chosen");
    choose_layout(&mut app, 3, Id::Free);
    answer_you(&mut app);
    let shown = screen(&app);
    for needle in [
        "Add to    vdb    (its partition is kept)",
        "3  BIOS boot",
        "2  EFI system        512 MiB   FAT32",
        "5  Dukovo root",
        "Dukovo's boot manager for UEFI, and GRUB for a BIOS",
        "Untouched sda",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains("Erase"), "{shown}");
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!((answers.disk.layout, answers.target()), (Layout::Free, "vdb"));
    focus(&mut app, Id::Install);
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("confirm the changes")));
}

#[test]
fn the_manual_layout_is_chosen_on_the_rdisk_screen() {
    let mut app = app();
    choose_layout(&mut app, 3, Id::Manual);
    assert_eq!(app.page, Page::Rdisk, "{:?}", app.problem);
    let shown = screen(&app);
    for needle in [
        "Step 3 of 6 · Partitions (rdisk)",
        " vdb 16.0 GiB ",
        "#  Name",
        "1  linux                Linux filesystem",
        "keep",
        "Free space",
        "Pending changes: 0",
        "N new · D delete",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains(" sdb "), "the stick is not a tab:\n{shown}");
    // Done with no root says what is missing.
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Rdisk);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("Dukovo root")));
    // D takes the partition out; D again keeps it; U undoes.
    press(&mut app, KeyCode::Char('d'));
    assert!(screen(&app).contains("DELETE"));
    press(&mut app, KeyCode::Char('u'));
    assert!(!screen(&app).contains("DELETE"));
    // F formats it for data, Right choosing exFAT.
    press(&mut app, KeyCode::Char('f'));
    assert!(matches!(app.modal, Some(Modal::Partition(_))));
    assert!(screen(&app).contains("‹ Data: Btrfs ›"));
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    let shown = screen(&app);
    assert!(shown.contains("exFAT") && shown.contains("/volumes/vdb1"), "{shown}");
    // N offers the EFI system partition first, then the root in the rest.
    press(&mut app, KeyCode::Char('n'));
    let shown = screen(&app);
    assert!(shown.contains("New partition") && shown.contains("‹ EFI system"), "{shown}");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('n'));
    assert!(screen(&app).contains("‹ Dukovo root"));
    // Left and Right choose the use from the size's box too.
    press(&mut app, KeyCode::Right);
    assert!(screen(&app).contains("‹ EFI system"));
    press(&mut app, KeyCode::Left);
    // A size needs its unit.
    for _ in 0..12 {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "4");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(&app.modal, Some(Modal::Partition(form)) if form.problem.is_some()));
    type_text(&mut app, " GiB");
    press(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none(), "{:?}", app.modal);
    let shown = screen(&app);
    assert!(shown.contains("Pending changes: 3"), "{shown}");
    assert!(shown.contains("make Dukovo root on vdb, 4.0 GiB"), "{shown}");
    press(&mut app, KeyCode::Enter);
    answer_you(&mut app);
    let shown = screen(&app);
    for needle in [
        "Change    vdb",
        "format  1  linux",
        "make    2  EFI system",
        "make    3  Dukovo root",
        "Dukovo's boot manager for UEFI (the disk has no BIOS boot partition)",
        "Type vdb to confirm",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!((answers.disk.layout, answers.target()), (Layout::Manual, "vdb"));
    assert_eq!(answers.disk.changes.len(), 1);
    assert_eq!(answers.disk.changes[0].partitions.len(), 3);
    // Back from Software is the rdisk screen, with its edits.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::Software);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::Encryption);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::Rdisk);
    assert!(screen(&app).contains("Pending changes: 3"));
}

#[test]
fn g_lays_out_the_guided_partitions_on_a_blank_disk() {
    let mut app = app();
    choose_layout(&mut app, 2, Id::Manual);
    assert_eq!(app.page, Page::Rdisk);
    assert!(screen(&app).contains("no partition table yet"));
    press(&mut app, KeyCode::F(1));
    assert!(screen(&app).contains("The same disk engine as rdisk"));
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    press(&mut app, KeyCode::Char('g'));
    let shown = screen(&app);
    assert!(shown.contains("guided layout on vda"), "{shown}");
    assert!(shown.contains("BIOS boot") && shown.contains("/system/boot"), "{shown}");
    press(&mut app, KeyCode::Enter);
    answer_you(&mut app);
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!(answers.target(), "vda");
    assert!(answers.disk.changes[0].new_table);
    assert!(screen(&app).contains("Dukovo's boot manager for UEFI, and GRUB for a BIOS"));
}

#[test]
fn other_people_are_added_and_removed() {
    let mut app = app();
    app.page = Page::You;
    type_text(&mut app, "Alice Liddell");
    focus(&mut app, Id::AddPerson);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.modal, Some(Modal::Person(_))));
    assert!(screen(&app).contains("Add a person"));
    // The administrator's name is taken.
    type_text(&mut app, "Alice Again");
    press(&mut app, KeyCode::Enter);
    assert!(matches!(&app.modal, Some(Modal::Person(form)) if form.problem.is_some()));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "Bob Smith");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "builder");
    press(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    assert!(screen(&app).contains("bob (Bob Smith)"));
    assert_eq!(app.passwords(), ["", "builder"]);
    let answers = app.answers().unwrap();
    assert_eq!(answers.users[0].user, "bob");
    focus(&mut app, Id::Person(0));
    press(&mut app, KeyCode::Delete);
    assert!(app.people.is_empty());
}

#[test]
fn a_setup_file_is_reviewed_before_it_installs() {
    let mut app = app();
    let text = r#"{"version": 1, "disk": {"layout": "guided", "target": "vda"},
        "admin": {"name": "Admin", "user": "admin", "password_hash": ""}}"#;
    let answers = Answers::parse(text.as_bytes()).unwrap();
    app.setup_files =
        vec![SetupFile { place: "install.json on this USB stick".into(), answers: Ok(answers) }];
    focus(&mut app, Id::FromFile);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::SetupFile);
    let shown = screen(&app);
    assert!(shown.contains("(•) install.json on this USB stick"), "{shown}");
    assert!(shown.contains("found, and every answer checks"), "{shown}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review);
    let shown = screen(&app);
    assert!(shown.contains("admin (Admin), administrator"), "{shown}");
    type_text(&mut app, "vda");
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Install);
    // A setup file's passwords are its hashes; none are typed.
    assert!(app.loaded.is_some());
    // Back from its review goes back to the setup file.
    app.page = Page::Review;
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::SetupFile);
    assert!(app.loaded.is_none());
}

#[test]
fn a_setup_file_from_the_web_is_checked_before_its_review() {
    let mut app = app();
    let text = br#"{"version": 1, "disk": {"layout": "guided", "target": "vda"},
        "admin": {"name": "Admin", "user": "admin", "password_hash": ""}}"#;
    let sha = crate::download::checked(text.to_vec(), None).unwrap().sha256;
    focus(&mut app, Id::FromFile);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::SetupFile);
    // With none on the stick, the web is chosen, and its fields shown.
    let shown = screen(&app);
    assert!(shown.contains("No setup file was found on this stick."), "{shown}");
    assert!(shown.contains("(•) Download it from a web address"), "{shown}");
    assert!(shown.contains("HTTPS only"), "{shown}");
    assert!(shown.contains("SHA-256 (optional)"), "{shown}");
    assert!(shown.contains("refused if it differs"), "{shown}");

    // http:// is refused before anything is fetched, and so is a SHA-256
    // that is not one, each with its field focused.
    focus(&mut app, Id::SetupUrl);
    type_text(&mut app, "http://setup.example/install.json");
    focus(&mut app, Id::Load);
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Stay);
    assert!(app.problem.as_deref().is_some_and(|p| p.starts_with("Only https://")));
    assert_eq!(app.focused(), Some(Id::SetupUrl));
    app.setup_url = "https://setup.example/install.json".into();
    focus(&mut app, Id::SetupSha);
    type_text(&mut app, "abc");
    focus(&mut app, Id::Load);
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("64 hexadecimal digits")));
    assert_eq!(app.focused(), Some(Id::SetupSha));

    // A good address and SHA-256 ask for the download, saying so.
    app.setup_sha = sha.to_uppercase();
    focus(&mut app, Id::Load);
    let Outcome::Download(url, expected) = press(&mut app, KeyCode::Enter) else {
        panic!("no download: {:?}", app.problem)
    };
    assert_eq!(url.host(), "setup.example");
    assert!(screen(&app).contains("Downloading the setup file…"));

    // A file that differs is not used.
    app.downloaded(crate::download::checked(b"{}".to_vec(), expected));
    assert_eq!(app.page, Page::SetupFile);
    assert_eq!(
        app.problem.as_deref(),
        Some("The SHA-256 does not match the downloaded file. It was not used.")
    );
    assert!(!screen(&app).contains("Downloading"));

    // The one that matches is reviewed, which says where it came from.
    app.downloaded(crate::download::checked(text.to_vec(), expected));
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
    let shown = screen(&app);
    assert!(
        shown.contains(
            "Downloaded from https://setup.example/install.json, and its SHA-256 matches."
        ),
        "{shown}"
    );
    assert!(shown.contains("admin (Admin), administrator"), "{shown}");
    // Back forgets it; without a SHA-256, the review says it was not
    // checked.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::SetupFile);
    assert!(app.loaded.is_none() && app.loaded_from.is_none());
    app.downloaded(crate::download::checked(text.to_vec(), None));
    assert!(screen(&app).contains("not checked: no SHA-256 was given"));
}

#[test]
fn a_setup_file_from_the_web_must_be_one() {
    let mut app = app();
    app.page = Page::SetupFile;
    app.setup_url = "https://setup.example/install.json".into();
    // Why it could not be downloaded is said as it came.
    app.downloaded(Err("The setup file could not be downloaded: refused".into()));
    assert_eq!(app.problem.as_deref(), Some("The setup file could not be downloaded: refused"));
    // A file that is no answers file, or whose answers do not check.
    app.downloaded(crate::download::checked(b"<html>".to_vec(), None));
    assert_eq!(app.page, Page::SetupFile);
    assert_eq!(
        app.problem.as_deref(),
        Some("The downloaded file is not a setup file: expected value at line 1 column 1")
    );
    app.downloaded(crate::download::checked(br#"{"version": 1}"#.to_vec(), None));
    assert_eq!(app.page, Page::SetupFile);
    assert!(app.problem.is_some());
}

#[test]
fn the_stick_or_the_web_is_chosen() {
    let mut app = app();
    let text = r#"{"version": 1, "disk": {"layout": "guided", "target": "vda"},
        "admin": {"name": "Admin", "user": "admin", "password_hash": ""}}"#;
    let answers = Answers::parse(text.as_bytes()).unwrap();
    app.setup_files =
        vec![SetupFile { place: "install.json on this USB stick".into(), answers: Ok(answers) }];
    app.page = Page::SetupFile;
    // The stick's file first, and the web's fields only once it is
    // chosen.
    let shown = screen(&app);
    assert!(shown.contains("(•) install.json on this USB stick"), "{shown}");
    assert!(shown.contains("( ) Download it from a web address"), "{shown}");
    assert!(!shown.contains("SHA-256 (optional)"), "{shown}");
    focus(&mut app, Id::SetupWeb);
    press(&mut app, KeyCode::Char(' '));
    let shown = screen(&app);
    assert!(shown.contains("( ) install.json on this USB stick"), "{shown}");
    assert!(shown.contains("SHA-256 (optional)"), "{shown}");
    focus(&mut app, Id::Load);
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Stay);
    assert!(app.problem.as_deref().is_some_and(|p| p.starts_with("Only https://")));
    focus(&mut app, Id::SetupFile(0));
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::Load);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
    assert!(app.loaded_from.is_none());
}

#[test]
fn a_setup_files_features_must_be_this_releases() {
    let mut app = app();
    let with = |features: &str| {
        let text = format!(
            r#"{{"version": 1, "disk": {{"layout": "guided", "target": "vda"}}, "profile": "server",
            "features": {{"add": [{features}]}},
            "admin": {{"name": "Admin", "user": "admin", "password_hash": ""}}}}"#
        );
        let answers = Answers::parse(text.as_bytes()).unwrap();
        vec![SetupFile { place: "install.json on this USB stick".into(), answers: Ok(answers) }]
    };
    app.page = Page::SetupFile;
    // A feature the release lacks, or one with bundles, is refused here,
    // before the review.
    for (features, problem) in [
        (r#""databases""#, "no feature databases; it has file-sharing, mail"),
        (r#""mail""#, "feature add mail"),
    ] {
        app.setup_files = with(features);
        focus(&mut app, Id::Load);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.page, Page::SetupFile);
        assert!(app.problem.as_deref().is_some_and(|p| p.contains(problem)), "{:?}", app.problem);
    }
    app.setup_files = with(r#""file-sharing""#);
    focus(&mut app, Id::Load);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
    assert!(screen(&app).contains("Software  Server · File sharing · web console on"));
}

#[test]
fn a_page_taller_than_the_screen_shows_the_focused_field_and_its_note() {
    // The Welcome page with the text larger on a 1280x800 screen: 80 by
    // 25. Each field, as the focus reaches it, shows with its note, and
    // the line that says there is more is below them.
    let mut app = app();
    for (id, label, note) in [
        (Id::Reader, "Screen reader", "speaks every screen"),
        (Id::TextSize, "Text size", "Ctrl+Alt+Plus and Minus"),
        (Id::StickyKeys, "Sticky keys", "Shift five times"),
        (Id::SlowKeys, "Slow keys", "held for 300 ms"),
    ] {
        focus(&mut app, id);
        let shown = screen_of(&app, 80, 25);
        let lines: Vec<&str> = shown.lines().collect();
        let at = lines.iter().position(|line| line.contains(label)).unwrap_or_else(|| {
            panic!("{label}:\n{shown}");
        });
        // The note is beside the field, or below it if it is long.
        let note_at = (at..=at + 1).find(|&y| lines[y].contains(note)).unwrap_or_else(|| {
            panic!("{label}'s note:\n{shown}");
        });
        if let Some(more) = lines.iter().position(|line| line.contains("… more")) {
            assert!(more > note_at, "{label}:\n{shown}");
        }
    }
}

#[test]
fn the_bar_of_steps_fits_a_serial_console() {
    let mut app = app();
    app.page = Page::Done;
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| draw::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let bar: String = (0..buffer.area.width).map(|x| buffer[(x, 1)].symbol()).collect();
    for step in ["✓ Welcome", "✓ Network", "✓ Disk", "✓ Software", "✓ You", "✓ Review"]
    {
        assert!(bar.contains(step), "{step}:\n{bar}");
    }
}

#[test]
fn the_progress_follows_the_log_to_the_end() {
    let mut app = app();
    to_review(&mut app);
    type_text(&mut app, "vda");
    press(&mut app, KeyCode::Enter);
    for step in
        [Step::Release, Step::Disk, Step::Partition, Step::Format, Step::Subvolumes, Step::Copy]
    {
        app.told(Event::Step(step));
    }
    app.told(Event::Copied { done: 50, total: 100 });
    app.told(Event::Line("$ subvolume create /tmp/install/root/@users".into()));
    assert_eq!(app.progress.percent(), 6 + 1 + 2 + 8 + 2 + 30);
    let shown = screen(&app);
    for needle in [
        "✓  Partitioning vda",
        "•  Copying Dukovo 0.14.0 into its slot",
        "○  Installing the boot loaders",
        "49%",
        "$ subvolume create",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    // Keys other than L do nothing while it runs.
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Stay);
    app.finished(Ok("Dukovo 0.14.0 is installed on vda.".into()));
    assert_eq!(app.page, Page::Done);
    let shown = screen(&app);
    for needle in [
        "Dukovo is installed",
        "100%",
        "✓  Saving the answers",
        "Remove the install stick, then restart.",
        "with \"hardware share\".",
        "< Restart >",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(shown.contains("< Save setup file to the stick >"), "{shown}");
    // Started from the install DVD, it says to take the disc out, and
    // offers no setup file to save on it.
    app.from_disc = true;
    let shown = screen(&app);
    assert!(shown.contains("Remove the install disc, then restart."), "{shown}");
    assert!(!shown.contains("Save setup file"), "{shown}");
    assert_eq!(press(&mut app, KeyCode::Enter), Outcome::Restart);
}

#[test]
fn from_the_install_dvd_the_pages_name_the_disc() {
    let mut app = app();
    app.from_disc = true;
    let shown = screen(&app);
    assert!(shown.contains("install.json on the web"), "{shown}");
    // A disc holds no setup file: the web is the only place for one.
    focus(&mut app, Id::FromFile);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::SetupFile);
    let shown = screen(&app);
    assert!(shown.contains("A disc holds none: it is downloaded from the web."), "{shown}");
    assert!(shown.contains("The install disc holds no setup file."), "{shown}");
    assert!(shown.contains("(•) Download it from a web address"), "{shown}");
    // The review names the disc's release.
    let mut app = self::app();
    app.from_disc = true;
    to_review(&mut app);
    let shown = screen(&app);
    assert!(shown.contains("Dukovo 0.14.0, the disc's signed system release"), "{shown}");
    assert!(!shown.contains("stick"), "{shown}");
}

#[test]
fn a_failed_install_says_why_and_where_the_log_is() {
    let mut app = app();
    app.page = Page::Installing;
    app.told(Event::Step(Step::Release));
    app.told(Event::Step(Step::Disk));
    app.finished(Err("disk.target: vda holds 512 MiB, and this install needs 2000 MiB".into()));
    assert_eq!(app.page, Page::Failed);
    let shown = screen(&app);
    assert!(shown.contains("!  Checking"), "{shown}");
    assert!(shown.contains("vda holds 512 MiB"), "{shown}");
    assert!(shown.contains("/tmp/install.log"), "{shown}");
}

#[test]
fn every_page_has_its_help() {
    let mut app = app();
    for page in [
        Page::Welcome,
        Page::SetupFile,
        Page::Network,
        Page::Disk,
        Page::Software,
        Page::You,
        Page::Review,
        Page::Done,
    ] {
        app.page = page;
        app.focus = 0;
        press(&mut app, KeyCode::F(1));
        assert!(matches!(app.modal, Some(Modal::Help(_))));
        let shown = screen(&app);
        assert!(shown.contains(" Help "), "{page:?}:\n{shown}");
        press(&mut app, KeyCode::Esc);
        assert!(app.modal.is_none());
    }
}

#[test]
fn the_screens_fit_a_small_console() {
    let app = app();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| draw::draw(frame, &app)).unwrap();
}

#[test]
fn names_make_user_names_and_text_wraps() {
    assert_eq!(user_name("Alice Liddell"), "alice");
    assert_eq!(user_name("  Zoë O'Brien"), "zo");
    assert_eq!(user_name(""), "");
    assert_eq!(wrap("one two three", 7), ["one two", "three"]);
    assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
    assert_eq!(wrap("  one two", 7), ["  one", "  two"]);
}

/// What `paint` draws on a terminal of 100 by 31, a line a row.
fn painted(paint: impl FnOnce(&mut ratatui::Frame<'_>)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 31)).unwrap();
    terminal.draw(paint).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    assert_no_missing_messages(&text);
    text
}

#[test]
fn the_startup_screen_fills_its_bar_and_tells_why_it_cannot_start() {
    let shown = painted(|frame| draw::startup(frame, 1, 3, "Looking for setup files"));
    assert!(shown.contains("D U K O V O"), "{shown}");
    assert!(shown.contains(&format!("{}{}", "█".repeat(10), "░".repeat(22))), "{shown}");
    assert!(shown.contains("Starting the installer"), "{shown}");
    assert!(shown.contains("Looking for setup files"), "{shown}");

    let why = "no disk has a DUKOVO_LIVE partition: start the computer from the install \
               stick, or give the release's folder with --release";
    let shown = painted(|frame| draw::cannot_start(frame, why));
    assert!(shown.contains("The installer cannot start"), "{shown}");
    assert!(shown.contains("no disk has a DUKOVO_LIVE partition"), "{shown}");
    // The reason wraps at 72 columns, so its end is on a line of its own.
    assert!(shown.contains("--release"), "{shown}");
    assert!(shown.contains("Enter leaves the installer for a shell"), "{shown}");
}

/// Chooses the layout next to Windows on sda, the Windows SSD.
fn choose_beside(app: &mut App) {
    app.page = Page::Disk;
    focus(app, Id::Disk(0));
    press(app, KeyCode::Char(' '));
    focus(app, Id::Beside);
    press(app, KeyCode::Char(' '));
}

/// Types `text` into the field `id`, in place of what it held.
fn retype(app: &mut App, id: Id, text: &str) {
    focus(app, id);
    for _ in 0..8 {
        press(app, KeyCode::Backspace);
    }
    type_text(app, text);
}

#[test]
fn next_to_windows_shrinks_it_and_reviews_each_change() {
    let mut app = app();
    choose_beside(&mut app);
    let shown = screen(&app);
    for needle in [
        "Install next to Windows",
        "shrinks Windows; a menu picks at startup",
        "Space for Dukovo (GiB)",
        "20.0 GiB to 49.0 GiB",
        "✓ BitLocker is off on C:",
        "✓ Windows was shut down fully",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains("Erasing"), "nothing is erased:\n{shown}");
    // Windows keeps 10 GiB beyond the 41 its files use: 49 at most, which
    // is suggested, as 60 does not fit.
    assert_eq!(app.space, "49");
    retype(&mut app, Id::Space, "60");
    press(&mut app, KeyCode::Enter);
    let problem = app.problem.clone().unwrap_or_default();
    assert!(problem.contains("between 20 and 49 GiB"), "{problem}");
    // The root needs 8 GiB beyond the swap and Dukovo's boot partition.
    retype(&mut app, Id::Swap, "16");
    retype(&mut app, Id::Space, "20");
    press(&mut app, KeyCode::Enter);
    let problem = app.problem.clone().unwrap_or_default();
    assert!(problem.contains("beyond the swap"), "{problem}");
    retype(&mut app, Id::Swap, "1");
    retype(&mut app, Id::Space, "30");
    press(&mut app, KeyCode::Enter);
    answer_you(&mut app);
    let shown = screen(&app);
    for needle in [
        "Shrink    Windows (C:) on sda from 100 GiB to 70.0 GiB",
        "41.0 GiB in use; its files are kept",
        "Keep      efi, windows-reserved",
        "Create    on sda:",
        "4  Dukovo boot       512 MiB   FAT32",
        "5  Swap              1.0 GiB",
        "6  Dukovo root",
        "(Windows Boot Manager found on sda1)",
        "Dukovo's boot manager for UEFI on Dukovo boot, and a UEFI boot entry",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!((answers.disk.layout, answers.disk.space_gib), (Layout::Beside, Some(30)));
    focus(&mut app, Id::Install);
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("confirm the changes")));
}

#[test]
fn windows_that_cannot_be_shrunk_says_what_to_do() {
    let mut machine = machine();
    let windows = machine.disks[0].windows.as_mut().unwrap();
    windows.refused = Some(Refused::FastStartup);
    let mut app = App::new(machine.clone(), "0.14.0", 600 << 20);
    app.page = Page::Disk;
    focus(&mut app, Id::Disk(0));
    press(&mut app, KeyCode::Char(' '));
    let shown = screen(&app);
    assert!(shown.contains("Windows can't be shrunk yet: see below"), "{shown}");
    assert!(shown.contains("Fast Startup, so it still holds C: open"), "{shown}");
    assert!(!app.focusable().contains(&Id::Beside), "it cannot be chosen");
    // Started by a BIOS, no boot entry can be made.
    machine.disks[0].windows.as_mut().unwrap().refused = None;
    machine.boot_entries = false;
    let mut app = App::new(machine, "0.14.0", 600 << 20);
    app.page = Page::Disk;
    focus(&mut app, Id::Disk(0));
    press(&mut app, KeyCode::Char(' '));
    let shown = screen(&app);
    assert!(shown.contains("needs the stick started by UEFI"), "{shown}");
    assert!(!app.focusable().contains(&Id::Beside));
    // A disk with no Windows.
    let mut other = self::app();
    other.page = Page::Disk;
    focus(&mut other, Id::Disk(3));
    press(&mut other, KeyCode::Char(' '));
    assert!(screen(&other).contains("no Windows on vdb"));
    assert!(!other.focusable().contains(&Id::Beside));
}

#[test]
fn a_mirror_erases_both_disks_and_reviews_each() {
    let mut app = app();
    app.page = Page::Disk;
    focus(&mut app, Id::Disk(2));
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::Mirror);
    press(&mut app, KeyCode::Char(' '));
    // The first disk there is, the Windows SSD, is offered first, and
    // its Windows would go.
    let shown = screen(&app);
    for needle in [
        "Mirror two disks (Btrfs RAID1)",
        "the smaller disk sets the size",
        "Mirror onto          ‹ sda  128 GiB ›",
        "Windows, 3 partitions",
        "Both disks are erased. If one fails, Dukovo keeps running from the other",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    // The warnings are at the page's end.
    let bottom = |app: &mut App| {
        focus(app, Id::Next);
        let shown = screen(app);
        focus(app, Id::MirrorDisk);
        shown
    };
    let shown = bottom(&mut app);
    assert!(shown.contains("Erasing sda deletes Windows and everything on it."), "{shown}");
    assert!(shown.contains("vdb stays untouched"), "{shown}");
    // Right takes the next disk; the stick is never one.
    press(&mut app, KeyCode::Right);
    let shown = bottom(&mut app);
    assert!(shown.contains("Erasing vdb deletes everything on it."), "{shown}");
    assert!(shown.contains("sda stays untouched"), "{shown}");
    press(&mut app, KeyCode::Right);
    assert!(bottom(&mut app).contains("Erasing sda deletes Windows"), "back to the first");
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Enter);
    answer_you(&mut app);
    // The review is longer than the test's terminal: its rows' text.
    let shown: String = app
        .rows()
        .into_iter()
        .filter_map(|row| match row {
            Row::Text(text, _) => Some(text + "\n"),
            _ => None,
        })
        .collect();
    for needle in [
        "Erase     vda",
        "Create    on vda:",
        "Erase     vdb",
        "(everything on it is deleted)",
        "Create    on vdb:",
        "2  EFI system        512 MiB   FAT32",
        "Btrfs RAID1, at /",
        "Dukovo's boot manager for UEFI, and GRUB for a BIOS, on both disks",
        "Untouched sda",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert_eq!(shown.matches("Btrfs RAID1, at /").count(), 2, "a root on each:\n{shown}");
    let answers = app.answers().unwrap();
    answers.check().unwrap();
    assert_eq!((answers.disk.layout, answers.target()), (Layout::Mirror, "vda"));
    assert_eq!(answers.mirror(), Some("vdb"));
    focus(&mut app, Id::Install);
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("confirm that it is erased")));
}

#[test]
fn the_software_page_picks_an_edition_and_its_features() {
    let mut app = app();
    app.page = Page::Software;
    app.focus = 0;
    let shown = screen(&app);
    for needle in [
        "Step 4 of 6 · Software",
        "What is this machine for?",
        "( ) Desktop",
        "(•) Server",
        // Under Server, past its mark.
        "│      [ ] Cloud setup",
        "[ ] File sharing",
        "turns on smbd and nfsd",
        "after installing: feature add mail",
        "[x] Turn on Dukovo Admin, the web console",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains("Minimal"), "{shown}");
    // A feature with bundles cannot be ticked: it is added after.
    assert!(app.focusable().contains(&Id::Feature(0)));
    assert!(!app.focusable().contains(&Id::Feature(1)));
    focus(&mut app, Id::Feature(0));
    press(&mut app, KeyCode::Char(' '));
    assert!(screen(&app).contains("[x] File sharing"));
    // Cloud setup is Server's, with the web console off.
    focus(&mut app, Id::CloudSetup);
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.profile, Profile::Cloud);
    assert!(!app.web_console);
    let shown = screen(&app);
    assert!(shown.contains("(•) Server") && shown.contains("[x] Cloud setup"), "{shown}");
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.profile, Profile::Server);
    assert!(app.web_console);
    // Desktop turns the web console off, and it can be turned on again.
    focus(&mut app, Id::Profile(0));
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.profile, Profile::Desktop);
    assert!(!app.web_console);
    // Picked again, an edition keeps the boxes as they are.
    focus(&mut app, Id::WebConsole);
    press(&mut app, KeyCode::Char(' '));
    assert!(app.web_console);
    focus(&mut app, Id::Profile(0));
    press(&mut app, KeyCode::Char(' '));
    assert!(app.web_console);
    // Cloud setup ticked on Desktop picks Server.
    focus(&mut app, Id::CloudSetup);
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.profile, Profile::Cloud);
    focus(&mut app, Id::Profile(0));
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::WebConsole);
    press(&mut app, KeyCode::Char(' '));
    // The answers carry them, and the review says them.
    let answers = app.answers().unwrap();
    assert_eq!(answers.profile, Profile::Desktop);
    assert_eq!(answers.chosen_features(), ["file-sharing"]);
    assert!(answers.web_console());
    focus(&mut app, Id::Next);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::You, "{:?}", app.problem);
    answer_you_here(&mut app);
    let shown = screen(&app);
    assert!(shown.contains("Software  Desktop · File sharing · web console on"), "{shown}");
    // Back from You is the Software page, as it was left.
    app.page = Page::You;
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.page, Page::Software);
    assert!(screen(&app).contains("[x] File sharing"));
}

#[test]
fn the_stick_s_menu_entry_picks_the_edition_the_software_page_starts_on() {
    let app =
        App::new(Machine { edition: Some(Profile::Desktop), ..machine() }, "0.14.0", 600 << 20);
    assert_eq!(app.profile, Profile::Desktop);
    assert!(!app.web_console);
    let app =
        App::new(Machine { edition: Some(Profile::Server), ..machine() }, "0.14.0", 600 << 20);
    assert_eq!(app.profile, Profile::Server);
    assert!(app.web_console);
    // A cloud machine's review names Server and its Cloud setup.
    let mut app = app_with(machine());
    app.profile = Profile::Cloud;
    app.web_console = false;
    let answers = app.answers().unwrap();
    assert_eq!(app.review_software(&answers), "Server · Cloud setup · web console off");
}

/// Answers the You page, already shown, so that the review shows.
fn answer_you_here(app: &mut App) {
    type_text(app, "Alice Liddell");
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
}

/// Answers each page up to the encryption page.
fn to_encryption(app: &mut App) {
    press(app, KeyCode::Enter);
    press(app, KeyCode::Enter);
    focus(app, Id::Disk(2));
    press(app, KeyCode::Enter);
    assert_eq!(app.page, Page::Encryption, "{:?}", app.problem);
}

/// Ticks the encryption box and types the passphrase twice.
fn encrypt(app: &mut App, passphrase: &str) {
    focus(app, Id::Encrypt);
    press(app, KeyCode::Char(' '));
    for id in [Id::Passphrase, Id::PassphraseRepeat] {
        focus(app, id);
        type_text(app, passphrase);
    }
}

/// Goes from the encryption page to the review, and says what it shows.
fn encrypted_review(app: &mut App) -> String {
    focus(app, Id::Next);
    press(app, KeyCode::Enter);
    answer_you(app);
    assert_eq!(app.page, Page::Review, "{:?}", app.problem);
    screen(app)
}

#[test]
fn encryption_is_off_until_it_is_chosen() {
    let mut app = app();
    to_encryption(&mut app);
    let shown = screen(&app);
    for needle in [
        "Step 3 of 6 · Encryption",
        "[ ] Encrypt this computer's disk?",
        "Nobody can read the disk without the passphrase, not even in another computer.",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains("Repeat passphrase"), "{shown}");
    // Enter goes on with the box left as it is.
    let shown = encrypted_review(&mut app);
    assert!(shown.contains("Encrypted: no"), "{shown}");
    assert!(app.answers().unwrap().encryption.is_none());
}

#[test]
fn the_passphrase_is_typed_twice_and_a_weak_one_is_said_not_refused() {
    let mut app = app();
    to_encryption(&mut app);
    focus(&mut app, Id::Encrypt);
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::Passphrase);
    type_text(&mut app, "abcdefg");
    assert!(screen(&app).contains("At least 8 characters."));
    focus(&mut app, Id::PassphraseRepeat);
    type_text(&mut app, "abcdefg");
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.starts_with("encryption.passphrase")));
    focus(&mut app, Id::Passphrase);
    type_text(&mut app, "h");
    let shown = screen(&app);
    assert!(shown.contains("This passphrase is easy to guess. You can keep it."), "{shown}");
    assert!(shown.contains("••••••••") && !shown.contains("abcdefg"), "{shown}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Encryption);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("differ")));
    focus(&mut app, Id::PassphraseRepeat);
    type_text(&mut app, "h");
    // No TPM, so nothing is asked about one.
    assert!(!screen(&app).contains("TPM"));
    let shown = encrypted_review(&mut app);
    for needle in
        ["Encrypted: yes, the passphrase at each start", "an encrypted disk does not start by BIOS"]
    {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
}

#[test]
fn with_a_tpm_it_can_open_the_disk_with_or_without_a_pin() {
    let mut app = app_with(Machine { tpm: true, ..machine() });
    to_encryption(&mut app);
    encrypt(&mut app, "correct horse");
    let shown = screen(&app);
    assert!(shown.contains("[ ] Open it with this computer's TPM, without asking at each start?"));
    assert!(!shown.contains("PIN"), "{shown}");
    focus(&mut app, Id::UseTpm);
    press(&mut app, KeyCode::Char(' '));
    focus(&mut app, Id::Pin);
    type_text(&mut app, "2468");
    focus(&mut app, Id::PinRepeat);
    type_text(&mut app, "2468");
    press(&mut app, KeyCode::Enter);
    assert!(app.problem.as_deref().is_some_and(|p| p.starts_with("encryption.pin")));
    for id in [Id::Pin, Id::PinRepeat] {
        focus(&mut app, id);
        type_text(&mut app, "13");
    }
    let shown = encrypted_review(&mut app);
    assert!(shown.contains("Encrypted: yes, opened by the TPM with a PIN"), "{shown}");
    let wanted = app.answers().unwrap().encryption.unwrap();
    assert_eq!((wanted.tpm, wanted.pin.as_deref()), (true, Some("246813")));
    app.pin.clear();
    assert!(screen(&app).contains("Encrypted: yes, opened by the TPM\u{20}"));
}

#[test]
fn a_computer_that_starts_with_bios_is_told_why_not() {
    let mut app = app_with(Machine { boot_entries: false, ..machine() });
    to_encryption(&mut app);
    let shown = screen(&app);
    assert!(shown.contains("this computer starts with BIOS"), "{shown}");
    assert!(!shown.contains("Encrypt this computer's disk?"), "{shown}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Software);
    // Nor does a setup file get past that.
    let text = crate::answers::tests::EXAMPLE.replacen(
        '{',
        r#"{ "encryption": { "passphrase": "correct horse" },"#,
        1,
    );
    app.setup_files = vec![SetupFile {
        place: "setup.json".into(),
        answers: Ok(Answers::parse(text.as_bytes()).unwrap()),
    }];
    app.page = Page::SetupFile;
    focus(&mut app, Id::Load);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::SetupFile);
    assert!(app.problem.as_deref().is_some_and(|p| p.contains("BIOS")), "{:?}", app.problem);
}

/// An encrypted install as it ends, with a recovery key that is known.
fn installed_encrypted(app: &mut App) {
    to_encryption(app);
    encrypt(app, "correct horse");
    encrypted_review(app);
    let key = app.new_recovery_key().unwrap().unwrap();
    assert_eq!(key.len(), 55);
    app.recovery = Some(zeroize::Zeroizing::new(
        "000011-111111-222222-333333-444444-555555-666666-123453".into(),
    ));
    app.forget_passwords();
    assert!(app.passphrase.is_empty() && app.passphrase_repeat.is_empty());
    app.page = Page::Installing;
    app.finished(Ok("installed".into()));
}

#[test]
fn the_recovery_key_is_shown_until_its_last_digits_are_typed_back() {
    let mut app = app();
    installed_encrypted(&mut app);
    assert_eq!(app.page, Page::Recovery);
    let shown = screen(&app);
    for needle in [
        "Recovery key",
        "0 0 0 0 1 1    1 1 1 1 1 1    2 2 2 2 2 2    3 3 3 3 3 3",
        "4 4 4 4 4 4    5 5 5 5 5 5    6 6 6 6 6 6    1 2 3 4 5 3",
        "It is shown only now.",
        "Last six digits",
        "█▀",
    ] {
        assert!(shown.contains(needle), "{needle}:\n{shown}");
    }
    assert!(!shown.contains("Restart"), "{shown}");
    // No code where there is no room for one, and none on a serial line.
    let small = screen_of(&app, 80, 25);
    assert!(small.contains("1 2 3 4 5 3") && !small.contains('█'), "{small}");
    app.machine.serial_console = true;
    assert!(!screen(&app).contains('█'));
    app.machine.serial_console = false;
    press(&mut app, KeyCode::Esc);
    type_text(&mut app, "123456");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Recovery);
    assert!(screen(&app).contains("Those are not its last six digits."));
    for _ in 0..3 {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "453");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.page, Page::Done, "{:?}", app.problem);
    assert!(app.recovery.is_none() && app.recovery_typed.is_empty());
    assert!(!screen(&app).contains("1 2 3 4 5 3"));
}

#[test]
fn a_failed_install_shows_no_recovery_key_and_an_unsealed_tpm_is_said_at_the_end() {
    let mut app = app();
    to_encryption(&mut app);
    encrypt(&mut app, "correct horse");
    encrypted_review(&mut app);
    app.new_recovery_key().unwrap();
    app.page = Page::Installing;
    app.told(Event::Step(Step::Encrypt));
    assert!(screen(&app).contains("Encrypting the root"));
    app.finished(Err("no".into()));
    assert_eq!(app.page, Page::Failed);
    assert!(app.recovery.is_none());
    app.told(Event::Unsealed("the TPM is held".into()));
    app.page = Page::Installing;
    app.finished(Ok("installed".into()));
    assert_eq!(app.page, Page::Done);
    let shown = screen(&app);
    assert!(shown.contains("The first start asks for the disk's passphrase and then sets the TPM up: the TPM is held"), "{shown}");
}

/// Writes the new pages as they are drawn, for a person to look at.
#[test]
#[ignore = "writes files"]
fn shots() {
    let dir = std::path::PathBuf::from(std::env::var("SHOTS").unwrap());
    let write = |name: &str, app: &App| {
        std::fs::write(dir.join(format!("installer-{name}.txt")), screen(app)).unwrap();
    };
    let mut app = app_with(Machine { tpm: true, ..machine() });
    to_encryption(&mut app);
    write("encryption-off", &app);
    encrypt(&mut app, "password");
    focus(&mut app, Id::UseTpm);
    press(&mut app, KeyCode::Char(' '));
    write("encryption-on", &app);
    encrypted_review(&mut app);
    write("review", &app);
    let mut app = app_with(Machine { boot_entries: false, ..machine() });
    to_encryption(&mut app);
    write("encryption-bios", &app);
    let mut app = self::app();
    installed_encrypted(&mut app);
    write("recovery", &app);
    app.page = Page::Installing;
    app.recovery = None;
    app.told(Event::Unsealed("no TPM".into()));
    app.finished(Ok("installed".into()));
    write("done-unsealed", &app);
}
