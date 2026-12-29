// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The quick settings, the month, the signs and the list of the volumes,
//! with files in the person's home folder and a stand-in for sessiond.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use dukui::layout::Vector;

use file_work::drives::{self, Drive, Kind, State, Whose};

use super::*;
use crate::quick::{List, QuickCommand, Switch, Tile};

const SOUND: &str = r#"{"percent":60,"muted":false,"outputs":[
    {"name":"hda-0","label":"Speakers","plays":true},{"name":"usb-1","label":"Headset"}]}"#;

/// volumed's list of the main disk and of `carried`: names, and what each is
/// on.
pub(super) fn drives(carried: &[(&str, Kind)]) -> String {
    let drive = |name: Option<&str>, place: String, kind| Drive {
        name: name.map(str::to_owned),
        device: name.map_or_else(|| "sda2".to_owned(), |name| format!("{}1", name.to_lowercase())),
        place: Some(place),
        kind,
        state: State::Open,
        format: None,
        size: 32_000_000_000,
        maker: None,
        number: None,
        whose: Whose::Files,
    };
    let main = drive(None, "/".to_owned(), Kind::System);
    let carried =
        carried.iter().map(|&(name, kind)| drive(Some(name), format!("/volumes/{name}"), kind));
    drives::List { drives: [main].into_iter().chain(carried).collect() }.write()
}

/// The files of a laptop with two outputs, a backlight and two volumes.
pub(super) fn laptop(home: &Path) {
    crate::first_time::shown(home).unwrap();
    fs::write(home.join("state.json"), SOUND).unwrap();
    let volumes = drives(&[("HOLIDAY", Kind::Usb), ("CAMERA", Kind::Card)]);
    fs::write(home.join("drives.json"), volumes).unwrap();
    for name in ["HOLIDAY", "CAMERA"] {
        fs::create_dir_all(home.join("volumes").join(name)).unwrap();
    }
    let light = home.join("backlight/panel");
    fs::create_dir_all(&light).unwrap();
    for (file, value) in
        [("type", "firmware"), ("max_brightness", "101"), ("actual_brightness", "65")]
    {
        fs::write(light.join(file), value).unwrap();
    }
}

/// What sessiond was asked.
pub(super) type Asked = Arc<Mutex<Vec<String>>>;

/// A stand-in for sessiond at the stage's socket, which answers each line
/// with what `answer` says.
pub(super) fn sessiond(
    stage: &Stage,
    answer: impl Fn(&str) -> &'static str + Send + 'static,
) -> Asked {
    serve(&stage.home, answer)
}

/// The same at the socket below `home`.
fn serve(home: &Path, answer: impl Fn(&str) -> &'static str + Send + 'static) -> Asked {
    let listener = UnixListener::bind(home.join("sessiond")).unwrap();
    let asked = Asked::default();
    let heard = Arc::clone(&asked);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let line = line.trim_end().to_owned();
            let said = answer(&line);
            heard.lock().unwrap().push(line);
            (&stream).write_all(said.as_bytes()).unwrap();
        }
    });
    asked
}

pub(super) fn lines(asked: &Asked) -> Vec<String> {
    asked.lock().unwrap().clone()
}

fn accepts(line: &str) -> &'static str {
    match line {
        "power-mode" => "{\"profile\":\"balanced\",\"may_change\":true}\n",
        _ => "ok\n",
    }
}

/// The desktop of a laptop.
pub(super) fn stage() -> Stage {
    let mut stage = Stage::made("{}", laptop);
    stage.app.set_screen(0, 0, 1280, 800);
    stage
}

/// Opens the center with the key that does, for the test to go on in it.
pub(super) fn center(stage: &mut Stage) {
    stage.key(ShellKeyKind::Center, 0);
    stage.app.settle();
    stage.app.window(2);
}

/// The desktop of a laptop whose sessiond accepts everything.
pub(super) fn accepting() -> (Stage, Asked) {
    let stage = stage();
    let asked = sessiond(&stage, accepts);
    (stage, asked)
}

/// The same with the center open.
fn open() -> (Stage, Asked) {
    let (mut stage, asked) = accepting();
    center(&mut stage);
    (stage, asked)
}

#[test]
fn a_computer_without_sound_backlight_or_volumes_shows_none_of_them() {
    let mut stage = Stage::made("{}", |home| {
        crate::first_time::shown(home).unwrap();
        fs::write(home.join("state.json"), r#"{"percent":0,"muted":false,"outputs":[]}"#).unwrap();
        fs::write(home.join("drives.json"), r#"{"drives":[{"name":"#).unwrap();
    });
    stage.app.settle();
    stage.app.expect_none(Role::PopupButton, "Sticks and cards");
    stage.app.expect_none(Role::Button, "Volume 60%");
    center(&mut stage);
    stage.app.expect_none(Role::Slider, "Volume");
    stage.app.expect_none(Role::Slider, "Brightness");
}

#[test]
fn a_slider_sends_the_first_value_and_the_last_and_keeps_its_own_meanwhile() {
    let (mut stage, asked) = open();
    for value in [61, 62, 63, 90] {
        stage.app.run(QuickCommand::Volume(value));
    }
    stage.app.settle();
    let sent: Vec<String> =
        lines(&asked).into_iter().filter(|line| line.starts_with("volume ")).collect();
    assert_eq!(sent.last().map(String::as_str), Some("volume 90%"), "{sent:?}");
    assert!(sent.len() <= 4, "{sent:?}");
}

#[test]
fn a_refusal_is_shown_in_its_words_and_the_slider_goes_back() {
    let mut stage = stage();
    sessiond(&stage, |line| match line {
        "volume 90%" => "no audiod is not running\n",
        _ => accepts(line),
    });
    center(&mut stage);
    stage.app.run(QuickCommand::Volume(90));
    stage.app.settle();
    stage.app.expect(Role::Label, "Volume: audiod is not running");
    stage.app.expect(Role::Slider, "Volume");
}

#[test]
fn the_tiles_ask_and_write_what_they_say() {
    let (mut stage, asked) = open();
    stage.app.run(QuickCommand::NextMode);
    stage.app.run(QuickCommand::Mute);
    stage.app.run(QuickCommand::Output("usb-1".into()));
    stage.app.run(QuickCommand::Brightness(40));
    stage.app.settle();
    let lines = lines(&asked);
    for line in ["power-mode full", "volume mute", "volume output usb-1", "brightness 40%"] {
        assert!(lines.iter().any(|asked| asked == line), "{line}: {lines:?}");
    }
    stage.app.click(Role::ToggleButton, "Night light");
    stage.app.settle();
    let text = fs::read(stage.home.join(".config/windowd.json")).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(file["tint"]["on"], true);
}

#[test]
fn the_ai_mark_names_who_acts_and_a_press_of_either_button_opens_the_list() {
    let mut stage = stage();
    stage.asked();
    stage.app.tell_shell(ShellEvent::Acting { names: vec!["Editor helper".into()], more: 1 });
    stage.app.settle();
    let mark = "Editor helper and others are acting, 2 in all";
    stage.app.click(Role::Button, mark);
    assert!(matches!(stage.asked()[..], [ShellRequest::ShowClients]));
    stage.app.right_click(Role::Button, mark);
    assert!(matches!(stage.asked()[..], [ShellRequest::ShowClients]));
    stage.app.expect_none(Role::MenuItem, "Show the desktop");
}

#[test]
fn the_month_turns_and_its_title_comes_back_to_today() {
    let (mut stage, _) = open();
    stage.app.expect(Role::Label, "Saturday, December 12, 2026");
    stage.app.click(Role::Button, "The month after");
    stage.app.expect_none(Role::Label, "Saturday, December 12, 2026");
    stage.app.click(Role::Button, "January 2027, back to today");
    stage.app.expect(Role::Label, "Saturday, December 12, 2026");
}

/// A picture `name` of `stage` as `open` leaves it, dark and light.
fn both(name: &str, stage: impl Fn() -> Stage, open: impl Fn(&mut Stage)) {
    for scheme in [Scheme::Dark, Scheme::Light] {
        let mut stage = stage();
        stage.look((scheme, 100, Direction::LeftToRight));
        open(&mut stage);
        stage.app.settle();
        stage.app.snapshot_in(name, Variants::one(scheme, 100, Direction::LeftToRight));
    }
}

/// The files of a laptop with a cable's card and a tunnel.
fn networked(home: &Path) {
    laptop(home);
    for (name, files) in [
        ("net0", [("ifindex", "2"), ("link", ""), ("ipv4", "192.168.1.20/24")]),
        ("wg0", [("ifindex", "3"), ("link", "tunnel"), ("ipv4", "10.8.0.2/24")]),
    ] {
        let card = home.join("net").join(name);
        fs::create_dir_all(&card).unwrap();
        fs::write(card.join("type"), "1").unwrap();
        fs::write(card.join("carrier"), "1").unwrap();
        for (file, value) in files {
            fs::write(card.join(file), value).unwrap();
        }
    }
}

/// The center open on a laptop with a network and a tunnel.
fn lists() -> Stage {
    let mut stage = Stage::made("{}", networked);
    stage.app.set_screen(0, 0, 1280, 800);
    sessiond(&stage, accepts);
    center(&mut stage);
    stage
}

#[test]
fn each_list_unfolds_in_place_of_the_tiles() {
    for (name, list) in [
        ("list-outputs", List::Outputs),
        ("list-aids", List::Aids),
        ("list-quiet", List::Quiet),
        ("list-night", List::Night),
        ("list-power", List::Power),
        ("list-network", List::Network),
        ("list-tiles", List::Tiles),
    ] {
        both(name, lists, |stage| {
            stage.app.run(QuickCommand::Unfold(Some(list)));
            stage.app.settle();
            if list == List::Power {
                let used = [("terminal", 41), ("windowd", 22), ("netd", 9)];
                let used = used.map(|(name, share)| {
                    (crate::machine::Named { name: name.to_owned(), folder: None }, share)
                });
                stage.app.run(QuickCommand::Uses(used.into()));
            }
            stage.app.window(2);
        });
    }
    let mut stage = lists();
    stage.app.run(QuickCommand::Unfold(Some(List::Network)));
    stage.app.settle();
    for said in ["net0", "192.168.1.20", "WireGuard wg0", "10.8.0.2"] {
        stage.app.expect(Role::Label, said);
    }
}

#[test]
fn the_menu_of_a_tile_looks_as_drawn() {
    both("menu-tile", lists, |stage| {
        stage.app.right_click(Role::ToggleButton, "Night light");
    });
}

#[test]
fn the_arrow_after_the_words_opens_the_list_and_the_tile_still_acts() {
    let (mut stage, asked) = open();
    stage.app.click(Role::Button, "Power mode");
    stage.app.settle();
    assert!(lines(&asked).iter().any(|line| line == "power-mode full"), "{:?}", lines(&asked));
    stage.app.click(Role::PopupButton, "Power mode: more");
    stage.app.expect(Role::Label, "Using the most power");
    stage.app.click(Role::Button, "Back");
    stage.app.click(Role::PopupButton, "Night light: more");
    stage.app.expect(Role::Label, "Warmth");
    stage.app.expect_none(Role::Label, "On until you turn it off");
    stage.app.click(Role::Button, "Back");
    stage.app.click(Role::ToggleButton, "Night light");
    stage.app.click(Role::PopupButton, "Night light: more");
    stage.app.expect(Role::Label, "On until you turn it off");
}

#[test]
fn arrows_go_between_the_tiles_right_opens_a_list_and_escape_goes_back() {
    let (mut stage, _) = open();
    stage.app.run(crate::panels::center::notes::NoteCommand::Focus("dark-theme"));
    stage.app.settle();
    let focused = |stage: &mut Stage, role, name| stage.app.find(role, name).has_focus();
    assert!(focused(&mut stage, Role::ToggleButton, "Dark theme"));
    stage.app.press("Left");
    stage.app.settle();
    assert!(focused(&mut stage, Role::ToggleButton, "Night light"));
    stage.app.press("Down");
    stage.app.settle();
    assert!(focused(&mut stage, Role::Button, "Power mode"));
    stage.app.press("Right");
    stage.app.expect(Role::Label, "Using the most power");
    stage.app.press("Escape");
    stage.app.expect(Role::ToggleButton, "Night light");
    stage.app.run(crate::panels::center::notes::NoteCommand::Focus("night-light"));
    stage.app.press("Right");
    stage.app.expect(Role::Label, "Warmth");
    stage.app.press("Left");
    stage.app.expect(Role::ToggleButton, "Night light");
}

#[test]
fn a_tile_is_taken_off_from_its_menu_and_the_gear_chooses_and_orders_them() {
    let mut stage =
        Stage::made(r#"{"center": {"tiles": ["night-light", "later-one", "dark-theme"]}}"#, laptop);
    sessiond(&stage, accepts);
    center(&mut stage);
    stage.app.expect_none(Role::ToggleButton, "Do not disturb");
    stage.app.right_click(Role::ToggleButton, "Dark theme");
    stage.app.expect(Role::MenuItem, "Theme settings");
    stage.app.click(Role::MenuItem, "Take this tile off");
    stage.app.expect_none(Role::ToggleButton, "Dark theme");
    assert_eq!(
        stage.settings()["center"]["tiles"],
        serde_json::json!(["night-light", "later-one"])
    );
    stage.app.click(Role::PopupButton, "Choose tiles...");
    stage.app.click(Role::CheckBox, "Network");
    stage.app.settle();
    stage.app.click(Role::Button, "Move Network up");
    assert_eq!(
        stage.settings()["center"]["tiles"],
        serde_json::json!(["network", "later-one", "night-light"])
    );
}

#[test]
fn high_contrast_goes_back_to_the_theme_there_was() {
    let (mut stage, _) = open();
    let windows = stage.home.join(".config/windowd.json");
    fs::write(&windows, r#"{"look": {"theme": "light"}}"#).unwrap();
    let theme = |stage: &mut Stage| {
        stage.app.settle();
        let text = fs::read(stage.home.join(".config/windowd.json")).unwrap();
        serde_json::from_slice::<serde_json::Value>(&text).unwrap()["look"]["theme"].clone()
    };
    stage.app.run(QuickCommand::Flip(Switch::Contrast, true));
    assert_eq!(theme(&mut stage), "high-contrast");
    stage.app.run(QuickCommand::Flip(Switch::Contrast, false));
    assert_eq!(theme(&mut stage), "light");
    stage.app.run(QuickCommand::Flip(Switch::Contrast, true));
    stage.app.run(QuickCommand::Flip(Switch::Contrast, false));
    assert_eq!(theme(&mut stage), "light");
}

#[test]
fn the_months_menu_shows_the_weeks_and_copies_the_date() {
    let (mut stage, _) = open();
    stage.app.right_click(Role::Label, "Saturday, December 12, 2026");
    stage.app.click(Role::MenuItem, "Copy the date");
    stage.app.settle();
    let copied = stage.app.clipboard().expect("the date is copied");
    let copied = copied.as_text().unwrap_or_default();
    assert!(copied.contains("December 12, 2026"), "{copied:?}");
    stage.app.right_click(Role::Label, "Saturday, December 12, 2026");
    stage.app.click(Role::CheckMenuItem, "Show week numbers");
    stage.app.expect(Role::Label, "Week 50");
    assert_eq!(stage.settings()["clock"]["week_numbers"], true);
    stage.app.click(Role::Button, "The month after");
    stage.app.right_click(Role::Button, "January 2027, back to today");
    stage.app.click(Role::MenuItem, "Go to today");
    stage.app.expect(Role::Label, "Saturday, December 12, 2026");
}

#[test]
fn the_signs_have_their_wheel_middle_press_and_menus_without_the_center() {
    // sessiond is there when the desktop starts.
    let mut heard = None;
    let mut stage = Stage::made("{}", |home| {
        laptop(home);
        heard = Some(serve(home, accepts));
    });
    stage.app.set_screen(0, 0, 1280, 800);
    let asked = heard.unwrap();
    stage.app.settle();
    stage.app.right_click(Role::Button, "On battery, 82%, about 4 h left");
    stage.app.expect(Role::RadioMenuItem, "Balanced");
    stage.app.click(Role::RadioMenuItem, "Saver");
    stage.app.scroll(Role::Button, "Volume 60%", Vector::new(0.0, -40.0));
    stage.app.settle();
    stage.app.middle_click(Role::Button, "Volume 60%");
    stage.app.settle();
    stage.app.right_click(Role::Button, "Volume 60%");
    stage.app.click(Role::RadioMenuItem, "Headset");
    stage.app.settle();
    let lines = lines(&asked);
    for line in ["power-mode saver", "volume 62%", "volume mute", "volume output usb-1"] {
        assert!(lines.iter().any(|asked| asked == line), "{line}: {lines:?}");
    }
}

#[test]
fn the_network_s_menu_copies_the_address_and_opens_its_list() {
    let mut stage = stage();
    stage.app.right_click(Role::Button, "Connected by cable, 192.168.1.20");
    let how = stage.app.find(Role::MenuItem, "Connected by cable, 192.168.1.20");
    assert!(!how.is_enabled(), "it only says how it is");
    stage.app.click(Role::MenuItem, "Copy the address");
    stage.app.settle();
    let copied = stage.app.clipboard().expect("the address is copied");
    assert_eq!(copied.as_text(), Some("192.168.1.20"));
    stage.app.right_click(Role::Button, "Connected by cable, 192.168.1.20");
    stage.app.click(Role::MenuItem, "Network status");
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::Button, "Back");
    stage.app.expect_none(Role::ToggleButton, "Night light");
}

#[test]
fn a_sign_that_is_hidden_shows_while_the_chevron_is_open() {
    let battery = "On battery, 82%, about 4 h left";
    let settings = r#"{"taskbar": {"hidden_icons": ["battery", "volume"]}}"#;
    let mut stage = Stage::made(settings, laptop);
    stage.app.expect_none(Role::Button, battery);
    stage.app.expect_none(Role::Button, "Volume 60%");
    stage.app.click(Role::PopupButton, "Hidden icons");
    stage.app.expect(Role::Button, battery);
    stage.app.expect(Role::Button, "Volume 60%");
    stage.app.click(Role::PopupButton, "Hidden icons");
    stage.app.expect_none(Role::Button, battery);
}

#[test]
fn there_is_no_chevron_when_nothing_that_the_machine_has_is_hidden() {
    let desktop = Machine { battery: None, ..machine() };
    for (machine, settings) in
        [(machine(), "{}"), (desktop, r#"{"taskbar": {"hidden_icons": ["battery"]}}"#)]
    {
        let mut stage = Stage::on(machine, Stage::person(), settings, |_| {});
        stage.app.expect(Role::Button, "Volume 60%");
        stage.app.expect_none(Role::PopupButton, "Hidden icons");
    }
}

#[test]
fn a_sign_that_can_be_hidden_has_the_line_that_opens_the_taskbars_page_of_settings() {
    for sign in
        ["Connected by cable, 192.168.1.20", "Volume 60%", "On battery, 82%, about 4 h left"]
    {
        let mut stage = stage();
        stage.app.right_click(Role::Button, sign);
        stage.asked();
        stage.app.click(Role::MenuItem, "Choose which icons show...");
        let asked = stage.asked();
        let [ShellRequest::Launch { launcher, task, .. }] = asked.as_slice() else {
            panic!("{sign}: {asked:?}")
        };
        assert_eq!((launcher.as_str(), task.as_deref()), ("settings", Some("taskbar")), "{sign}");
    }
}

#[test]
fn the_volumes_menu_opens_and_ejects_each() {
    let (mut stage, asked) = accepting();
    stage.app.right_click(Role::PopupButton, "Sticks and cards");
    stage.app.expect(Role::MenuItem, "Open CAMERA");
    stage.app.click(Role::MenuItem, "Eject HOLIDAY");
    stage.app.settle();
    assert!(lines(&asked).iter().any(|line| line == "eject HOLIDAY"), "{:?}", lines(&asked));
}

#[test]
fn what_a_sign_was_refused_is_a_notice_while_no_center_is_open() {
    let mut stage = stage();
    sessiond(&stage, |_| "no only root changes the sound\n");
    stage.app.middle_click(Role::Button, "Volume 60%");
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::Label, "Volume: only root changes the sound");
}

#[test]
fn what_was_read_before_a_change_was_written_does_not_undo_it() {
    let (mut stage, _) = open();
    // The write waits for this lock, so what was read comes before its end.
    let personal = stage.home.join(settings_file::desktop::PERSONAL);
    let folder = personal.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    let lock = fs::File::create(folder.join(settings_file::locked_by("desktop.json"))).unwrap();
    lock.lock().unwrap();
    stage.app.run_unasked(QuickCommand::Show(Tile::Dark, false));
    stage.app.run_unasked(QuickCommand::Files(Box::default()));
    drop(lock);
    stage.app.run_unasked(QuickCommand::Show(Tile::Night, false));
    stage.app.expect(Role::ToggleButton, "Do not disturb");
    let tiles = stage.settings()["center"]["tiles"].clone();
    assert_eq!(
        tiles,
        serde_json::json!(["do-not-disturb", "accessibility", "power-mode", "network"])
    );
}

#[test]
fn the_signs_menus_look_as_drawn() {
    for (name, role, sign) in [
        ("network", Role::Button, "Connected by cable, 192.168.1.20"),
        ("volume", Role::Button, "Volume 60%"),
        ("battery", Role::Button, "On battery, 82%, about 4 h left"),
        ("bell", Role::Button, "Notifications"),
        ("clock", Role::PopupButton, "12:00, Saturday, December 12, 2026"),
    ] {
        let mut stage = Stage::made("{}", |home| {
            laptop(home);
            serve(home, accepts);
        });
        stage.app.set_screen(0, 0, 1280, 800);
        stage.app.settle();
        stage.app.right_click(role, sign);
        stage.app.settle();
        stage.app.snapshot(&format!("menu-{name}"));
    }
}

#[test]
fn the_area_with_every_sign() {
    both("area", stage, |stage| {
        stage.app.tell_shell(ShellEvent::Acting { names: vec!["Editor helper".into()], more: 0 });
        stage.app.settle();
    });
}

#[test]
fn a_slider_that_is_held_keeps_its_value_while_the_file_changes() {
    let mut stage = stage();
    // A sessiond that answers slowly.
    let asked = sessiond(&stage, |line| {
        if line.starts_with("volume ") {
            thread::sleep(Duration::from_millis(300));
        }
        accepts(line)
    });
    stage.app.run(QuickCommand::Volume(30));
    let other = SOUND.replace("60", "75");
    fs::write(stage.home.join("state.json"), other).unwrap();
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    // Once answered for, the file's word holds.
    assert_eq!(lines(&asked).iter().filter(|line| *line == "volume 30%").count(), 1);
    stage.app.expect(Role::Button, "Volume 75%");
}

#[test]
fn the_reader_hears_how_a_tile_is_once() {
    let (mut stage, _) = open();
    stage.app.expect(Role::ToggleButton, "Night light");
    stage.app.expect_none(Role::Label, "Off");
}

/// The person's windowd.json, once all is written.
fn windows_of(stage: &mut Stage) -> serde_json::Value {
    stage.app.settle();
    let text = fs::read(stage.home.join(".config/windowd.json")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

#[test]
fn what_the_administrator_fixed_is_dimmed_and_a_flip_that_comes_anyway_writes_nothing() {
    let (mut stage, _) = accepting();
    let fixed = r#"{"fixed": ["tint.on", "look.theme"]}"#;
    fs::write(stage.home.join("windowd-system.json"), fixed).unwrap();
    center(&mut stage);
    let why = "Set by this computer's administrator";
    for tile in ["Night light", "Dark theme"] {
        assert_eq!(stage.app.find(Role::ToggleButton, tile).description(), why);
    }
    stage.app.run(QuickCommand::Flip(Switch::NightLight, true));
    stage.app.run(QuickCommand::Dark(false));
    stage.app.run(QuickCommand::Flip(Switch::Contrast, true));
    assert_eq!(windows_of(&mut stage), serde_json::Value::Null);
    stage.app.find_containing(Role::Label, "look.theme is set for everyone");
}

#[test]
fn the_night_light_says_when_it_comes_only_while_it_is_on_and_outside_its_hours() {
    let (mut stage, _) = open();
    let windows = stage.home.join(".config/windowd.json");
    fs::create_dir_all(windows.parent().unwrap()).unwrap();
    let mut says = |tint: &str| {
        fs::write(&windows, format!(r#"{{"tint": {tint}}}"#)).unwrap();
        stage.app.run(QuickCommand::Look);
        stage.app.settle();
        stage.app.find(Role::ToggleButton, "Night light").description()
    };
    assert_eq!(says(r#"{"on": false, "from": "21:00", "to": "06:00"}"#), "Off");
    assert_eq!(says(r#"{"on": true}"#), "On");
    assert_eq!(says(r#"{"on": true, "from": "00:00", "to": "23:59"}"#), "On");
    let waits = says(r#"{"on": true, "from": "03:00", "to": "03:01"}"#);
    assert!(waits.starts_with("At "), "{waits}");
}

#[test]
fn the_color_filters_are_on_only_with_a_filter_and_the_switch_chooses_one_if_none_is() {
    let (mut stage, _) = open();
    let windows = stage.home.join(".config/windowd.json");
    fs::create_dir_all(windows.parent().unwrap()).unwrap();
    fs::write(&windows, r#"{"colors": {"filter": "grayscale"}}"#).unwrap();
    stage.app.run(QuickCommand::Unfold(Some(List::Aids)));
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    stage.app.click(Role::CheckBox, "Color filters");
    assert_eq!(windows_of(&mut stage)["colors"]["on"], false);
    fs::write(&windows, "").unwrap();
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    stage.app.click(Role::CheckBox, "Color filters");
    let file = windows_of(&mut stage);
    assert_eq!(file["colors"], serde_json::json!({"filter": "red-green", "on": true}));
    stage.app.expect(Role::Label, "Color filter: Red and green, weak green.");
}

#[test]
fn what_high_contrast_and_larger_text_replaced_comes_back() {
    let (mut stage, _) = open();
    let windows = stage.home.join(".config/windowd.json");
    fs::create_dir_all(windows.parent().unwrap()).unwrap();
    fs::write(&windows, r#"{"look": {"theme": "by-time", "size": "largest"}}"#).unwrap();
    for (switch, key, was) in
        [(Switch::Contrast, "theme", "by-time"), (Switch::LargeText, "size", "largest")]
    {
        let first = switch == Switch::Contrast;
        stage.app.run(QuickCommand::Flip(switch, first));
        assert_ne!(windows_of(&mut stage)["look"][key], was);
        stage.app.run(QuickCommand::Flip(switch, !first));
        assert_eq!(windows_of(&mut stage)["look"][key], was);
    }
    // Turned off elsewhere, the memory goes, and does not come back later.
    stage.app.run(QuickCommand::Flip(Switch::Contrast, true));
    windows_of(&mut stage);
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    fs::write(&windows, r#"{"look": {"theme": "dark"}}"#).unwrap();
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    fs::write(&windows, r#"{"look": {"theme": "high-contrast"}}"#).unwrap();
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    stage.app.run(QuickCommand::Flip(Switch::Contrast, false));
    assert_eq!(windows_of(&mut stage)["look"]["theme"], "dark");
}

#[test]
fn the_brightness_follows_the_backlight_while_the_center_shows_it() {
    let (mut stage, _) = open();
    stage.app.expect(Role::Label, "80%");
    fs::write(stage.home.join("backlight/panel/actual_brightness"), "101").unwrap();
    stage.app.advance(Duration::from_millis(600));
    stage.app.settle();
    stage.app.expect(Role::Label, "100%");
}

#[test]
fn a_center_that_opens_without_sessiond_shows_no_refusal_that_nobody_asked_for() {
    let mut stage = stage();
    sessiond(&stage, |_| "no sessiond is away\n");
    center(&mut stage);
    stage.app.settle();
    stage.app.expect(Role::ToggleButton, "Night light");
    stage.app.expect_none(Role::Label, "Power mode: sessiond is away");
}

#[test]
fn a_long_list_of_outputs_scrolls_and_leaves_the_month_its_place() {
    let (mut stage, _) = open();
    let outputs: Vec<String> =
        (0..20).map(|n| format!(r#"{{"name":"o{n}","label":"Output {n}"}}"#)).collect();
    let sound = format!(r#"{{"percent":60,"muted":false,"outputs":[{}]}}"#, outputs.join(","));
    fs::write(stage.home.join("state.json"), sound).unwrap();
    stage.app.run(QuickCommand::Unfold(Some(List::Outputs)));
    stage.app.run(QuickCommand::Look);
    stage.app.settle();
    stage.app.snapshot("center-outputs-long");
}
