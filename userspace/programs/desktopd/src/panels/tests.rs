// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panels in a stand-in for the window server, with the system's own
//! launchers and a few apps beside them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::access::Role;
use dukui::shell::{
    EVERY_DESKTOP, How, Screen, ScreenId, ShellEvent, ShellKey, ShellKeyKind, ShellKeyPhase,
    ShellList, ShellLook, ShellRequest, ShellSession, ShellWindow, state,
};
use dukui::testing::{Direction, Modifiers, TestApp, Variants, screen};
use launchers::Launcher;

use serde_json::json;
use supplies::{Charge, State};

use super::*;
use crate::desk::{DeskCommand, Follows};
use crate::machine::{Battery, Machine, Network, Volume};
use crate::person::{Person, Places};
use crate::steady::Steady;

mod added;
mod bar;
mod captures;
mod copies;
mod desktop;
mod developed;
mod dialogs;
mod edges;
mod files;
mod follows;
mod for_clients;
mod found;
mod keys;
mod lists;
mod notes;
mod notice;
mod overview;
mod previews;
mod quick;
mod run;
mod shot_bar;
mod shot_taken;
mod startup;
mod states;
mod super_menu;
mod taskbar;
mod titles;
mod views;
mod work;

/// The looks of the pictures that are taken in more than one.
const LOOKS: [(Scheme, u32, Direction); 5] = [
    (Scheme::Dark, 100, Direction::LeftToRight),
    (Scheme::Light, 100, Direction::LeftToRight),
    (Scheme::HighContrast, 100, Direction::LeftToRight),
    (Scheme::Dark, 200, Direction::LeftToRight),
    (Scheme::Dark, 100, Direction::RightToLeft),
];

/// Apps beside the system's own, by their ID, name and icon.
const APPS: [(&str, &str, &str); 9] = [
    ("calculator", "Calculator", "accessories-calculator"),
    ("camera", "Camera", "camera-photo"),
    ("mail", "Mail", "internet-mail"),
    ("music", "Music", "music"),
    ("notes", "Notes", "notes"),
    ("paint", "Paint", "paint"),
    ("photos", "Photos", "photos"),
    ("store", "Store", "software-store"),
    ("web", "Web", "web-browser"),
];

/// The desktop of a test, whose person's home folder goes with it.
struct Stage {
    app: TestApp,
    home: PathBuf,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

impl Stage {
    /// A desktop with the pins `pins` on a screen of 1280 by 800.
    fn new(pins: &[&str]) -> Stage {
        Stage::with(&format!(r#"{{"taskbar": {{"pinned": {pins:?}}}}}"#))
    }

    /// A desktop whose person's settings are `settings`.
    fn with(settings: &str) -> Stage {
        Stage::made(settings, |home| crate::first_time::shown(home).unwrap())
    }

    /// A desktop whose person's settings are `settings` and whose home
    /// folder `made` made ready.
    fn made(settings: &str, made: impl FnOnce(&Path)) -> Stage {
        Stage::seated(Stage::person(), settings, made)
    }

    /// The person of a test, who is an administrator.
    fn person() -> Person {
        let shown = crate::super_menu::Person { name: "Dana Reyes".into(), picture: None };
        Person { uid: crate::scratch::NOBODY, shown, administrator: true, guest: false }
    }

    /// As [`Stage::made`], for `person`. Its notifications come from the
    /// socket `notifyd` of the home folder where `made` made one, and else
    /// from the window server.
    fn seated(person: Person, settings: &str, made: impl FnOnce(&Path)) -> Stage {
        Stage::on(machine(), person, settings, made)
    }

    /// As [`Stage::seated`], on a machine that is as `machine` says.
    fn on(machine: Machine, person: Person, settings: &str, made: impl FnOnce(&Path)) -> Stage {
        let home = crate::scratch::folder("panels");
        let personal = home.join(settings_file::desktop::PERSONAL);
        fs::create_dir_all(personal.parent().unwrap()).unwrap();
        fs::write(&personal, settings).unwrap();
        fs::write(home.join("system.json"), EVERYONES).unwrap();
        made(&home);
        // The list of pages as settings(1) prints it.
        let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../settings/search.json");
        fs::copy(pages, home.join("search.json")).unwrap();
        let places = Places {
            launchers: launchers_at(&home.join("launchers")),
            pages: home.join("search.json"),
            settings: home.join("system.json"),
            windows: home.join("windowd.json"),
            wallpapers: wallpapers_at(&home.join("wallpapers")),
            bundled: home.join("bundled"),
            sessiond: home.join("sessiond"),
            notifyd: Some(home.join("notifyd")).filter(|socket| socket.exists()),
            docd: Some(home.join("docd")),
            findd: Some(home.join("findd")).filter(|socket| socket.exists()),
            drives: home.join("drives.json"),
            updates: home.join("updates-told"),
            programs: vec![home.join("commands"), home.join("bin")],
            commands: home.join("commands"),
            runtime: Some(home.join(".run")),
            started: crate::startup::Started { session: 1, server: 1 },
            // On Dukovo there are apps to start, and a test starts none.
            start_app: |_, _| Err("a test starts no app".into()),
            home: home.clone(),
        };
        let mut desk = Desk::new(person, places, Follows::Nothing(Box::new(machine)));
        desk.count_on(Steady::by(dukui::testing::advanced));
        let mut app = TestApp::new(desktop(desk));
        app.tell_shell(ShellEvent::Session(ShellSession { front: true, ..Default::default() }));
        Stage { app, home }
    }

    /// Has the windows be `windows`, the last the one used last.
    fn windows(&mut self, windows: Vec<ShellWindow>) {
        let list = ShellList { windows, ..ShellList::default() };
        self.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
    }

    /// Has the person's settings be `settings` while the desktop runs.
    fn set(&mut self, settings: &str) {
        fs::write(self.home.join(settings_file::desktop::PERSONAL), settings).unwrap();
        self.app.run(DeskCommand::Settings);
        self.app.run(DeskCommand::SettingsOnceQuiet);
        self.app.settle();
    }

    /// How often docd has said something of the small picture of a file.
    fn pictured(&mut self) -> usize {
        let is_word = |command: &&&str| **command == "desktop-files.pictured";
        let chains = self.app.chains();
        chains.iter().flat_map(|chain| &chain.commands).filter(is_word).count()
    }

    /// Opens the Super menu with its key, for the test to go on with it.
    fn menu(&mut self) {
        self.key(ShellKeyKind::Menu, 0);
        self.app.window(2);
    }

    fn key(&mut self, kind: ShellKeyKind, number: i32) {
        let (phase, screen) = (ShellKeyPhase::Pressed, ScreenId(1));
        self.app.tell_shell(ShellEvent::Key(ShellKey { kind, phase, number, screen }));
    }

    /// Has the person use `scheme`, `text_size` percent text and
    /// `direction`, as the window server tells it.
    fn look(&mut self, (scheme, text_size, direction): (Scheme, u32, Direction)) {
        // The light theme's ground is behind a light taskbar.
        if scheme == Scheme::Light {
            let file = self.home.join("system.json");
            let text = fs::read(&file).unwrap();
            let mut settings: serde_json::Value = serde_json::from_slice(&text).unwrap();
            settings["wallpaper"]["picture"] = "#c8dcf0".into();
            fs::write(file, settings.to_string()).unwrap();
            self.app.run(DeskCommand::Settings);
            self.app.run(DeskCommand::SettingsOnceQuiet);
        }
        self.app.tell_shell(ShellEvent::Look(ShellLook { scheme, text_size }));
        self.app.set_scheme(scheme);
        self.app.set_text_size(text_size);
        self.app.set_direction(direction);
    }

    /// Has the apps of bundles be `bundles`.
    fn apps(&mut self, bundles: Vec<Launcher>) {
        self.app.run(DeskCommand::Apps(Ok(bundles)));
    }

    /// What the screen reader was told last, once all that was started is
    /// done.
    fn said(&mut self) -> String {
        self.heard().pop().unwrap_or_default()
    }

    /// All that the screen reader was told, once all that was started is
    /// done.
    fn heard(&mut self) -> Vec<String> {
        self.app.settle();
        self.app.announcements().into_iter().map(|said| said.text).collect()
    }

    /// What the screen reader was told in the windows that are open. What one
    /// says as it closes is said in any that is still there.
    fn heard_as_it_closed(&mut self) -> Vec<String> {
        let windows = 0..self.open();
        let mut said = Vec::new();
        for window in windows {
            self.app.window(window);
            said.extend(self.heard());
        }
        said
    }

    /// How many windows are open once all that was started is done.
    fn open(&mut self) -> usize {
        self.app.settle();
        self.app.windows()
    }

    /// The person's settings file once all that was started is done.
    fn settings(&mut self) -> serde_json::Value {
        self.app.settle();
        let text = fs::read(self.home.join(settings_file::desktop::PERSONAL)).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    /// The apps asked to start since the last call, each with as whom.
    fn launched(&mut self) -> Vec<(String, How)> {
        launches(self.asked())
    }

    /// What was asked of the window server since the last call, but the
    /// pictures behind the windows and the words for the screen reader.
    fn asked(&mut self) -> Vec<ShellRequest> {
        let asked = self.app.shell_asked().into_iter().map(|(request, _)| request);
        let shown = |request: &ShellRequest| {
            !matches!(request, ShellRequest::Wallpaper { .. } | ShellRequest::Say(_))
        };
        asked.filter(shown).collect()
    }
}

/// The apps that `asked` asks to start, each with as whom.
fn launches(asked: Vec<ShellRequest>) -> Vec<(String, How)> {
    let launches = asked.into_iter().filter_map(|request| match request {
        ShellRequest::Launch { launcher, how, .. } => Some((launcher, how)),
        _ => None,
    });
    launches.collect()
}

/// The launch of `app` by the person.
fn launch(app: &str) -> (String, How) {
    (app.to_owned(), How::Person)
}

/// A picture `name` of what `open` leaves on a desktop of `stage`, in every
/// one of [`LOOKS`].
fn pictures(name: &str, stage: impl Fn() -> Stage, open: impl Fn(&mut Stage)) {
    for look in LOOKS {
        let mut stage = stage();
        stage.look(look);
        open(&mut stage);
        stage.app.settle();
        // What the screen reader calls the panel, when the keyboard comes to it.
        assert!(!stage.app.panel_title().is_empty(), "{name} has no title");
        let (scheme, text_size, direction) = look;
        stage.app.snapshot_in(name, Variants::one(scheme, text_size, direction));
    }
}

/// A laptop on its battery, connected by cable.
fn machine() -> Machine {
    let charge = Charge {
        percent: 82,
        state: State::Discharging,
        on_mains: false,
        energy_uwh: None,
        full_uwh: None,
        power_uw: None,
    };
    Machine {
        battery: Some(Battery { charge, seconds: Some(4 * 3600) }),
        network: Some(Network { plugged: true, address: "192.168.1.20".parse().ok() }),
        volume: Some(Volume { percent: 60, muted: false }),
    }
}

/// The settings of everyone on a test's machine: a color behind the windows,
/// that of [`wallpapers_at`]'s picture. A picture is rasterized and scaled to
/// the screen on the threads that all tests of the process share, which takes
/// half a second without optimization: many tests at once then pass the time
/// that one has to settle.
///
/// Only apps have icons on the desktop. The tests of its files show the
/// others.
const EVERYONES: &str = r##"{"wallpaper": {"picture": "#102a4c"},
    "icons": {"home": false, "computer": false, "trash": false}}"##;

/// A folder with a plain picture under the default one's name. No test here
/// looks at it, and the real one takes seconds to draw without optimization.
fn wallpapers_at(folder: &Path) -> PathBuf {
    let plain = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="10"><rect width="16" height="10" fill="#102a4c"/></svg>"##;
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("twilight.svg"), plain).unwrap();
    folder.to_owned()
}

/// The system's launchers and [`APPS`] in `folder`, with their icons where
/// the tree has them.
fn launchers_at(folder: &Path) -> PathBuf {
    let tree = Path::new(env!("CARGO_MANIFEST_DIR"));
    let system = tree.join("../../launchers").canonicalize().unwrap();
    let icons = tree.join("../dukui/dukui-render/icons").canonicalize().unwrap();
    fs::create_dir_all(folder.join("icons")).unwrap();
    for at in [&system, &system.join("icons")] {
        for file in fs::read_dir(at).unwrap().map(|entry| entry.unwrap().path()) {
            if file.is_file() {
                fs::copy(&file, folder.join(file.strip_prefix(&system).unwrap())).unwrap();
            }
        }
    }
    for (id, name, icon) in APPS {
        let picture = format!("icons/{id}.svg");
        fs::copy(icons.join(format!("{icon}.svg")), folder.join(&picture)).unwrap();
        let program = format!("/system/commands/{id}");
        let text = format!(
            "id = {id:?}\nname = {name:?}\nsummary = {name:?}\nprogram = {program:?}\nicon = {picture:?}\n"
        );
        fs::write(folder.join(format!("{id}.toml")), text).unwrap();
    }
    folder.to_owned()
}

/// The window `id` of the app `app` on the first screen, last used at `id`.
fn window(id: u64, app: &str) -> ShellWindow {
    ShellWindow {
        id,
        title: format!("{app} {id}"),
        launcher: Some(app.to_owned()),
        program: app.to_owned(),
        screen: Some(ScreenId(1)),
        used: id as u32,
        ..ShellWindow::default()
    }
}

/// `window`, with the bits `bits` of its state.
fn with(window: ShellWindow, bits: u32) -> ShellWindow {
    ShellWindow { state: bits, ..window }
}

/// The pictures given to the window server since the last call: for which
/// desktop, their first pixel as 0xRRGGBB, and how long they take to come.
fn hung(stage: &mut Stage) -> Vec<(u32, u32, u32)> {
    stage.app.settle();
    let asked = stage.app.shell_asked().into_iter().filter_map(|(request, _)| match request {
        ShellRequest::Wallpaper { desktop, picture, fade_ms, .. } => {
            let file = fs::File::from(picture.file.try_clone().unwrap());
            let mut pixel = [0; 4];
            std::os::unix::fs::FileExt::read_exact_at(&file, &mut pixel, 0).unwrap();
            Some((desktop, u32::from_le_bytes(pixel) & 0x00ff_ffff, fade_ms))
        }
        _ => None,
    });
    asked.collect()
}

/// A desktop on the mains, or on the battery, with a slide show of three
/// plain pictures of the system's: aurora, tide and twilight.
fn slide_show(machine: Machine) -> Stage {
    let settings = r#"{"wallpaper": {"picture": "twilight", "slide_minutes": 5}}"#;
    let mut stage = Stage::on(machine, Stage::person(), settings, |home| {
        let folder = home.join("wallpapers");
        fs::create_dir_all(&folder).unwrap();
        for (name, color) in [("aurora", "#110000"), ("tide", "#001100")] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="10"><rect width="16" height="10" fill="{color}"/></svg>"#
            );
            fs::write(folder.join(format!("{name}.svg")), svg).unwrap();
        }
    });
    // Their pictures are rasterized, which a small screen does at once.
    let size = dukui::shell::Size { width: 64, height: 40 };
    let screen = Screen { id: ScreenId(1), name: "DP-1".into(), place: (0, 0), size, pixels: size };
    stage.app.set_screens(vec![screen]);
    stage
}

const FIVE_MINUTES: Duration = Duration::from_mins(5);

#[test]
fn a_slide_show_shows_the_next_picture_each_time_and_waits_while_the_screen_is_covered() {
    let mut stage = slide_show(Machine { battery: None, ..machine() });
    // It starts with the person's own picture, which is one of them.
    assert_eq!(hung(&mut stage).last().map(|it| it.1), Some(0x10_2a4c));
    stage.app.advance(FIVE_MINUTES);
    assert_eq!(hung(&mut stage).iter().map(|it| it.1).collect::<Vec<_>>(), [0x11_0000]);
    let full = with(window(1, "a"), state::FULLSCREEN);
    stage.windows(vec![full]);
    stage.app.advance(FIVE_MINUTES * 3);
    assert_eq!(hung(&mut stage), [], "a full-screen window covers it");
    stage.windows(Vec::new());
    stage.app.advance(FIVE_MINUTES);
    assert_eq!(hung(&mut stage).iter().map(|it| it.1).collect::<Vec<_>>(), [0x00_1100]);
    let locked = ShellSession { front: true, locked: true, ..Default::default() };
    stage.app.tell_shell(ShellEvent::Session(locked));
    stage.app.advance(FIVE_MINUTES * 3);
    assert_eq!(hung(&mut stage), [], "the session is locked");
}

#[test]
fn a_picture_that_is_chosen_during_a_slide_show_shows_at_once() {
    let mut stage = slide_show(Machine { battery: None, ..machine() });
    hung(&mut stage);
    stage.app.advance(FIVE_MINUTES);
    hung(&mut stage);
    let settings = r##"{"wallpaper": {"slide_minutes": 5, "picture": "#0000ff"}}"##;
    fs::write(stage.home.join(settings_file::desktop::PERSONAL), settings).unwrap();
    stage.app.run(DeskCommand::Settings);
    stage.app.run(DeskCommand::SettingsOnceQuiet);
    let colors = |hung: Vec<(u32, u32, u32)>| hung.iter().map(|it| it.1).collect::<Vec<_>>();
    assert_eq!(colors(hung(&mut stage)), [0x00_00ff]);
    // A color is none of the set, which starts over after it.
    stage.app.advance(FIVE_MINUTES);
    assert_eq!(colors(hung(&mut stage)), [0x11_0000]);
}

#[test]
fn a_slide_show_waits_on_the_battery() {
    let mut stage = slide_show(machine());
    hung(&mut stage);
    stage.app.advance(FIVE_MINUTES * 3);
    assert_eq!(hung(&mut stage), []);
}

#[test]
fn a_desktop_with_a_picture_of_its_own_is_given_it_over_that_of_all() {
    let settings = r##"{"wallpaper": {"screens": {"DP-1": {"desktops": {"1": "#ff0000"}}}}}"##;
    let mut stage = Stage::made(settings, |_| {});
    let given = hung(&mut stage);
    let of: Vec<_> = given.iter().map(|&(desktop, color, _)| (desktop, color)).collect();
    assert_eq!(of, [(EVERY_DESKTOP, 0x10_2a4c), (0, 0xff_0000)]);
    assert_eq!(given[1].2, 0, "it comes at once");
}

#[test]
fn the_systems_startup_apps_start_when_bundled_lists_nothing_in_time() {
    let mut stage =
        Stage::with(r#"{"session": {"startup": ["terminal", "org.example.zed/main"]}}"#);
    stage.app.advance(Duration::from_secs(9));
    assert_eq!(stage.launched(), []);
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    assert_eq!(stage.launched(), [("terminal".to_owned(), How::Quiet)]);
}
