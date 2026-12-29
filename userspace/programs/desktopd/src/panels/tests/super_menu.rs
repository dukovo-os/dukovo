// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu: its pictures, its keyboard, its pointer and what the
//! reader hears of it.

use super::*;

/// Pins of the Super menu, two rows of them.
const PINNED: &str = r#"{"super_menu": {"pinned":
    ["terminal", "web", "mail", "photos", "calculator", "music", "notes"]}}"#;

/// A desktop with the menu open over [`PINNED`].
fn opened() -> Stage {
    let mut stage = Stage::with(PINNED);
    stage.menu();
    stage
}

/// Whether the tile or result `name` is the chosen one.
fn chosen(stage: &mut Stage, name: &str) -> bool {
    stage.app.find(Role::ListItem, name).is_selected()
}

/// What the search field holds.
fn typed(stage: &mut Stage) -> String {
    stage.app.find(Role::SearchField, "Search").value()
}

#[test]
fn the_menu_shows_what_is_pinned_then_what_was_open() {
    pictures("super-menu", || Stage::with(PINNED), Stage::menu);
}

/// The room that the taskbar takes is the window server's to leave.
#[test]
fn the_menu_stands_just_above_the_taskbar() {
    let mut stage = opened();
    let (menu, screen) = (stage.app.panel_area(), screen(1).size);
    let taskbar = f64::from(screen.height) - 40.0;
    assert_eq!((menu.left(), menu.bottom()), (2.0, taskbar - 2.0));
}

#[test]
fn all_apps_are_listed_by_their_letters() {
    let mut stage = opened();
    stage.app.click(Role::Button, "All apps");
    stage.app.settle();
    stage.app.snapshot("super-menu-all");
}

#[test]
fn typing_finds_apps_windows_and_actions() {
    pictures(
        "search",
        || Stage::with(PINNED),
        |stage| {
            stage.windows(vec![window(1, "notes")]);
            stage.menu();
            stage.app.type_text("no");
        },
    );
}

#[test]
fn app_details_say_what_is_known_of_the_app() {
    let mut stage = opened();
    stage.app.type_text("notes");
    stage.app.click(Role::Button, "App details");
    stage.app.settle();
    stage.app.snapshot("super-menu-details");
}

#[test]
fn a_small_screen_holds_the_whole_menu() {
    let mut stage = Stage::with(PINNED);
    let small = dukui::shell::Screen {
        size: dukui::shell::Size { width: 640, height: 480 },
        pixels: dukui::shell::Size { width: 640, height: 480 },
        ..screen(1)
    };
    stage.app.set_screens(vec![small]);
    stage.menu();
    stage.app.settle();
    stage.app.snapshot("super-menu-small");
}

#[test]
fn typing_searches_from_anywhere_in_the_menu() {
    let mut stage = opened();
    // To the places, past the pins.
    stage.app.press("Tab Tab");
    stage.app.type_text("mus");
    assert_eq!(typed(&mut stage), "mus");
    assert!(chosen(&mut stage, "Music, App"));
    assert_eq!(stage.said(), "Music, App");
}

#[test]
fn arrows_move_through_the_tiles_and_the_reader_is_told() {
    let mut stage = opened();
    stage.app.press("Down");
    assert_eq!(stage.said(), "All apps");
    stage.app.press("Down");
    assert_eq!(stage.said(), "Terminal");
    stage.app.press("Right");
    assert_eq!(stage.said(), "Web");
    assert!(chosen(&mut stage, "Web") && !chosen(&mut stage, "Terminal"));
    stage.app.press("Down");
    assert_eq!(stage.said(), "Notes");
    stage.app.press("Up");
    assert_eq!(stage.said(), "Web");
}

#[test]
fn arrows_are_mirrored_in_a_language_read_from_right_to_left() {
    let mut stage = Stage::with(PINNED);
    stage.app.set_direction(Direction::RightToLeft);
    stage.menu();
    stage.app.press("Down Down Left");
    assert_eq!(stage.said(), "Web");
    stage.app.press("Right");
    assert_eq!(stage.said(), "Terminal");
}

#[test]
fn enter_opens_what_is_chosen_and_closes_the_menu() {
    let mut stage = opened();
    stage.asked();
    stage.app.press("Down Down Right Enter");
    assert_eq!(stage.launched(), [launch("web")]);
    assert_eq!(stage.open(), 2);
}

#[test]
fn ctrl_enter_asks_for_another_window() {
    let mut stage = Stage::with(PINNED);
    stage.windows(vec![with(window(1, "terminal"), state::ACTIVE)]);
    stage.menu();
    stage.asked();
    stage.app.press("Down Down Ctrl+Enter");
    assert_eq!(stage.launched(), [launch("terminal")]);
}

#[test]
fn ctrl_shift_enter_opens_a_program_of_the_systems_as_administrator() {
    let mut stage = opened();
    stage.asked();
    stage.app.press("Down Down Ctrl+Shift+Enter");
    assert_eq!(stage.launched(), [("terminal".to_owned(), How::Administrator)]);
}

#[test]
fn tab_goes_through_the_areas_and_back() {
    let mut stage = opened();
    stage.app.press("Tab");
    assert_eq!(stage.said(), "All apps");
    stage.app.press("Tab");
    assert_eq!(stage.said(), "Dana Reyes, account");
    // The field, where nothing is chosen.
    stage.app.press("Tab");
    assert!(!stage.app.find(Role::PopupButton, "Dana Reyes, account").is_selected());
    stage.app.press("Shift+Tab");
    assert_eq!(stage.said(), "Dana Reyes, account");
    stage.app.press("Shift+Tab");
    assert_eq!(stage.said(), "All apps");
}

#[test]
fn escape_clears_the_search_first_and_closes_second() {
    let mut stage = opened();
    stage.app.type_text("no");
    stage.app.press("Escape");
    assert_eq!(typed(&mut stage), "");
    stage.app.expect(Role::ListItem, "Terminal");
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
}

#[test]
fn shift_f10_opens_the_menu_of_what_is_chosen() {
    let mut stage = opened();
    stage.app.press("Down Down Shift+F10");
    stage.app.expect(Role::MenuItem, "Unpin from Super menu");
}

#[test]
fn shift_f10_with_nothing_chosen_opens_the_menu_of_the_empty_part() {
    let mut stage = opened();
    stage.app.press("Shift+F10");
    stage.app.expect(Role::CheckMenuItem, "Show recent");
}

#[test]
fn a_letter_of_all_apps_jumps_to_its_apps() {
    let mut stage = opened();
    stage.app.click(Role::Button, "All apps");
    stage.app.click(Role::Button, "Apps under N");
    assert_eq!(stage.said(), "Notes");
    assert!(chosen(&mut stage, "Notes") && !chosen(&mut stage, "Calculator"));
}

#[test]
fn a_tile_dragged_to_another_takes_its_place() {
    let mut stage = opened();
    stage.app.drag((Role::ListItem, "Mail"), (Role::ListItem, "Web"));
    let pins = &stage.settings()["super_menu"]["pinned"];
    let order = ["terminal", "mail", "web", "photos", "calculator", "music", "notes"];
    assert_eq!(*pins, serde_json::json!(order));
}

#[test]
fn the_reader_hears_that_nothing_was_found() {
    let mut stage = opened();
    stage.app.type_text("zzzz");
    stage.app.expect(Role::Label, "Nothing here is called that.");
    assert_eq!(stage.said(), "Nothing here is called that.");
}

#[test]
fn the_reader_hears_which_part_of_the_menu_came_to_show() {
    let mut stage = opened();
    stage.app.click(Role::Button, "All apps");
    assert_eq!(stage.said(), "All apps");
    stage.app.right_click(Role::ListItem, "Notes");
    stage.app.click(Role::MenuItem, "App details");
    assert_eq!(stage.said(), "Notes, app details");
}

#[test]
fn a_new_app_is_said_to_be_new_and_a_recent_one_when_it_was_open() {
    let mut stage = Stage::with(PINNED);
    stage.app.run(DeskCommand::Open {
        app: "web".into(),
        task: None,
        folder: None,
        how: How::Person,
        typed: String::new(),
    });
    let zed = Launcher {
        id: "org.example.zed/main".into(),
        name: "Zed".into(),
        listed: true,
        ..Launcher::default()
    };
    stage.apps(Vec::new());
    stage.apps(vec![zed]);
    stage.menu();
    stage.app.expect(Role::ListItem, "Web, now");
    stage.app.click(Role::Button, "All apps");
    stage.app.expect(Role::ListItem, "Zed, new");
}

#[test]
fn a_found_window_has_its_menu_and_an_action_has_that_of_the_empty_part() {
    let mut stage = Stage::with(PINNED);
    stage.windows(vec![window(3, "photos")]);
    stage.menu();
    stage.asked();
    stage.app.type_text("photos 3");
    stage.app.press("Shift+F10");
    stage.app.click(Role::MenuItem, "Close window");
    assert!(matches!(stage.asked()[..], [ShellRequest::Close(3)]));
    stage.app.press("Escape");
    stage.app.type_text("lock");
    stage.app.press("Shift+F10");
    stage.app.expect(Role::CheckMenuItem, "Show recent");
}

#[test]
fn page_down_goes_as_many_rows_as_show() {
    let apps = |at: u32| Launcher {
        id: format!("org.example.app{at:02}/main"),
        name: format!("App {at:02}"),
        listed: true,
        ..Launcher::default()
    };
    let mut stage = Stage::with(r#"{"super_menu": {"show_pinned": false, "show_recent": false}}"#);
    stage.apps((0..60).map(apps).collect());
    stage.menu();
    stage.app.press("Down PageDown");
    // Eleven rows of two show under the head, over the foot.
    assert_eq!(stage.said(), "App 22");
}

#[test]
fn the_persons_own_picture_shows_by_their_name() {
    let picture = crate::scratch::folder("portrait").join("picture");
    let of = Path::new(env!("CARGO_MANIFEST_DIR")).join("../session-screens/tests/picture.jpg");
    fs::copy(of, &picture).unwrap();
    let shown =
        crate::super_menu::Person { picture: Some(picture.clone()), ..Stage::person().shown };
    let person = Person { shown, ..Stage::person() };
    let mut stage = Stage::seated(person, PINNED, |home| crate::first_time::shown(home).unwrap());
    stage.menu();
    stage.app.settle();
    stage.app.snapshot("super-menu-portrait");
    fs::remove_dir_all(picture.parent().unwrap()).unwrap();
}

/// Run is on, which is off as built, with a folder that was added, and the
/// person is hidden.
const PLACED: &str = r#"{"super_menu": {"show_person": false,
    "places": {"added": ["run", "/shared/Projects"]}}}"#;

#[test]
fn the_places_column_has_what_the_person_chose() {
    pictures("super-menu-places", || Stage::with(PLACED), Stage::menu);
}

#[test]
fn a_place_that_is_a_folder_opens_atlas_and_closes_the_menu() {
    for place in ["Documents", "Computer"] {
        let mut stage = opened();
        stage.asked();
        stage.app.click(Role::ListItem, place);
        assert_eq!(stage.launched(), [launch("atlas")], "{place}");
        assert_eq!(stage.open(), 2, "{place}");
    }
    let mut stage = opened();
    stage.asked();
    stage.app.right_click(Role::ListItem, "Documents");
    stage.app.click(Role::MenuItem, "Open in Terminal");
    assert_eq!(stage.launched(), [launch("terminal")]);
}

#[test]
fn more_places_than_there_is_room_for_scroll_to_what_is_chosen() {
    let added: Vec<String> = (0..20).map(|number| format!("/shared/{number}")).collect();
    let settings = serde_json::json!({
        "super_menu": { "pinned": [], "places": { "added": added } }
    });
    for width in [1280, 640] {
        let mut stage = Stage::with(&settings.to_string());
        let size = dukui::shell::Size { width, height: 800 };
        stage.app.set_screens(vec![dukui::shell::Screen { size, pixels: size, ..screen(1) }]);
        stage.menu();
        let menu = stage.app.panel_area();
        let in_sight = |stage: &mut Stage| {
            let place = stage.app.find(Role::ListItem, "Help").place();
            let [left, top, wide, high] = place.expect("it is somewhere").map(f64::from);
            let lock = stage.app.find(Role::Button, "Lock").place().unwrap();
            left + wide <= menu.width() && top + high <= f64::from(lock[1])
        };
        assert!(!in_sight(&mut stage), "{width}");
        // Backward from the field, the keyboard comes to the name, and from
        // there to one place after the other.
        stage.app.press("Shift+Tab");
        let step = if width == 640 { "Right" } else { "Down" };
        for _ in 0..28 {
            stage.app.press(step);
        }
        assert_eq!(stage.said(), "Help", "{width}");
        assert!(in_sight(&mut stage), "{width}");
    }
}

#[test]
fn a_place_can_be_taken_out_and_the_menu_stays() {
    let mut stage = opened();
    stage.app.right_click(Role::ListItem, "Help");
    stage.app.click(Role::MenuItem, "Remove from Super menu");
    assert_eq!(stage.settings()["super_menu"]["places"]["hidden"], serde_json::json!(["help"]));
    stage.app.expect_none(Role::ListItem, "Help");
    stage.app.expect(Role::ListItem, "Settings");
}

#[test]
fn a_place_dragged_onto_another_takes_its_place() {
    let mut stage = opened();
    stage.app.drag((Role::ListItem, "Help"), (Role::ListItem, "Settings"));
    let order = stage.settings()["super_menu"]["places"]["order"].clone();
    let folders = ["home", "documents", "pictures", "music", "downloads", "computer"];
    assert_eq!(order, serde_json::json!([&folders[..], &["help", "settings", "run"]].concat()));
}

#[test]
fn a_search_finds_a_page_of_settings_and_a_press_opens_it() {
    pictures(
        "search-settings",
        || Stage::with(PINNED),
        |stage| {
            stage.menu();
            stage.app.type_text("taskbar");
        },
    );
    let mut stage = opened();
    stage.app.type_text("taskbar");
    stage.asked();
    stage.app.press("Enter");
    let asked = stage.asked();
    assert!(
        matches!(
            &asked[..],
            [ShellRequest::Launch { launcher, task, .. }]
                if launcher == "settings" && task.as_deref() == Some("taskbar")
        ),
        "{asked:?}"
    );
}

#[test]
fn a_search_finds_one_setting_with_its_page_and_enter_opens_settings_at_it() {
    let search = |stage: &mut Stage| {
        stage.app.type_text("clock");
        stage.app.settle();
    };
    pictures(
        "search-setting",
        || Stage::with(PINNED),
        |stage| {
            stage.menu();
            search(stage);
        },
    );
    let mut stage = opened();
    search(&mut stage);
    let setting = "Clock: Show seconds, on the page Taskbar of Settings";
    stage.app.expect(Role::ListItem, setting);
    while !chosen(&mut stage, setting) {
        stage.app.press("Down");
    }
    assert_eq!(stage.said(), setting);
    stage.asked();
    stage.app.press("Enter");
    let asked = stage.asked();
    let [ShellRequest::Launch { launcher, task: Some(task), .. }] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!((launcher.as_str(), task.as_str()), ("settings", "taskbar/taskbar-seconds"));
    // authd starts what the launcher of Settings says for that.
    let launchers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let command = launchers::system_launcher(&launchers, launcher).unwrap().command(Some(task));
    assert_eq!(command.unwrap()[1..], ["taskbar", "taskbar-seconds"]);
}

/// The list that "Edit this menu" makes of the menu of the taskbar.
fn edit_taskbar_menu(stage: &mut Stage) {
    stage.app.set_screen(0, 760, 1280, 760);
    stage.app.right_click_at((700.0, 20.0));
    stage.app.click(Role::MenuItem, "Edit this menu");
    stage.app.settle();
    stage.app.window(2);
}

#[test]
fn edit_this_menu_lists_every_line_and_a_box_takes_one_out() {
    pictures("edit-menu", || Stage::new(&[]), edit_taskbar_menu);
    let mut stage = Stage::new(&[]);
    edit_taskbar_menu(&mut stage);
    stage.app.click(Role::CheckBox, "Show the desktop");
    let hidden = stage.settings()["menus"]["hidden"].clone();
    assert_eq!(hidden, serde_json::json!({ "taskbar": ["desktop"] }));
    assert_eq!(stage.app.find(Role::CheckBox, "Show the desktop").description(), "hidden");
    stage.app.click(Role::Button, "Put back");
    assert_eq!(stage.settings()["menus"]["hidden"], serde_json::json!({}));
    assert_eq!(stage.app.find(Role::CheckBox, "Show the desktop").description(), "shown");
    stage.app.click(Role::Button, "Done");
    assert_eq!(stage.open(), 2);
}

#[test]
fn enter_presses_the_button_that_has_the_keyboard_in_edit_this_menu() {
    let mut stage = Stage::new(&[]);
    edit_taskbar_menu(&mut stage);
    stage.app.click(Role::CheckBox, "Show the desktop");
    stage.app.click(Role::CheckBox, "Lock the taskbar");
    while !stage.app.find(Role::Button, "Put back").has_focus() {
        stage.app.press("Tab");
    }
    stage.app.press("Enter");
    assert_eq!(stage.settings()["menus"]["hidden"], serde_json::json!({}));
    assert_eq!(stage.open(), 3, "the list stays");
    // "Done" has the keyboard as the list opens. One desktop runs on a
    // thread at a time.
    drop(stage);
    let mut stage = Stage::new(&[]);
    edit_taskbar_menu(&mut stage);
    stage.app.press("Enter");
    assert_eq!(stage.open(), 2);
}

#[test]
fn edit_this_menu_opens_where_the_menu_of_the_taskbar_was_opened() {
    let aside = |open: fn(&mut Stage)| {
        let mut stage = Stage::new(&APPS.map(|(id, ..)| id));
        stage.app.set_screen(0, 760, 1280, 760);
        open(&mut stage);
        stage.app.click(Role::MenuItem, "Edit this menu");
        stage.app.settle();
        stage.app.window(2);
        let (place, _) = stage.app.panel();
        place.margin[3]
    };
    let empty = aside(|stage| stage.app.right_click_at((1000.0, 20.0)));
    let app = aside(|stage| stage.app.right_click(Role::Button, "Web"));
    let orb = aside(|stage| stage.app.right_click(Role::PopupButton, "Super menu"));
    assert!(orb < 20, "over the Super button: {orb}");
    assert!((150..600).contains(&app), "over the app's button: {app}");
    assert!(empty > 800, "at the other end of the bar: {empty}");
}

#[test]
fn the_empty_part_of_all_apps_alone_offers_to_add_a_program() {
    let mut stage = opened();
    stage.app.press("Shift+F10");
    stage.app.expect_none(Role::MenuItem, "Add a program...");
    stage.app.press("Escape");
    stage.app.click(Role::Button, "All apps");
    stage.app.press("Shift+F10");
    stage.asked();
    stage.app.click(Role::MenuItem, "Add a program...");
    stage.app.settle();
    let asked = stage.asked().into_iter().find_map(|request| match request {
        ShellRequest::Launch { launcher, task, .. } => Some((launcher, task)),
        _ => None,
    });
    assert_eq!(asked, Some(("settings".to_owned(), Some("added-by-you/new".to_owned()))));
}

#[test]
fn a_line_that_nothing_is_called_is_offered_to_the_run_box() {
    let mut stage = opened();
    stage.app.type_text("qqqq now");
    stage.app.expect(Role::Label, "Nothing here is called that.");
    stage.app.find_containing(Role::ListItem, "Run it as a command");
    stage.app.expect(Role::Button, "Run in a terminal");
    stage.app.snapshot("super-menu-nothing");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.window(2);
    let said = stage.app.find(Role::TextField, "Command").description();
    assert_eq!(said, "There is no program called qqqq.");
}

#[test]
fn the_power_menu_offers_to_update_only_while_a_system_update_waits() {
    for (told, offered) in [
        ("Dukovo 1.6.1\norg.example.app 2.0\n", true),
        ("org.example.app 2.0\n", false),
        ("Dukovo 1.6.1\ntonight 03:00\n", false),
    ] {
        let mut stage = Stage::made(PINNED, |home| {
            crate::first_time::shown(home).unwrap();
            std::fs::write(home.join("updates-told"), told).unwrap();
        });
        stage.menu();
        stage.app.right_click(Role::PopupButton, "More ways to leave");
        if offered {
            stage.app.click(Role::MenuItem, "Update and restart");
            stage.app.settle();
            stage.app.window(2);
            stage.app.find_containing(Role::Heading, "Update and restart this computer?");
        } else {
            stage.app.expect_none(Role::MenuItem, "Update and restart");
        }
    }
}
