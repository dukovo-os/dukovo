// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use actions::boxes::Folder;

use super::*;
use crate::bundles::guarded::NOTHING;
use crate::linux::view::Mount;

/// A home for one test, which goes with it.
pub(in crate::bundles) struct Home(pub(in crate::bundles) PathBuf);

impl Home {
    pub(in crate::bundles) fn new(name: &str) -> Home {
        let path = std::env::temp_dir().join(format!("boxed-{}-{name}", std::process::id()));
        // It is there only after a run that was stopped.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Home(fs::canonicalize(path).unwrap())
    }

    pub(in crate::bundles) fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.0.display())
    }

    pub(in crate::bundles) fn folder(&self, name: &str) -> String {
        fs::create_dir_all(self.at(name)).unwrap();
        self.at(name)
    }

    pub(in crate::bundles) fn file(&self, name: &str) -> String {
        let (folder, _) = name.rsplit_once('/').unwrap_or(("", name));
        self.folder(folder);
        fs::write(self.at(name), "").unwrap();
        self.at(name)
    }

    /// The view of a box with `folders`, each to change with `true`.
    fn lays(&self, folders: &[(&str, bool)], internet: bool) -> Vec<Laid> {
        let home = self.0.to_str().unwrap();
        let places = Places {
            home,
            own_home: "/kept/home",
            private: "/tmp/.box-7",
            screen: Some("/system/live/authd/screens/4"),
        };
        layout(&boxed(folders, internet), &places, &Guarded::of_box(home), |_| true)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // What is left is in the system's folder for such files.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn boxed(folders: &[(&str, bool)], internet: bool) -> Boxed {
    let folders =
        folders.iter().map(|(path, write)| Folder { path: (*path).into(), write: *write });
    Boxed { name: "Code".into(), folders: folders.collect(), program: vec![], internet }
}

fn at<'a>(view: &'a [Laid], place: &str) -> &'a Laid {
    let found = view.iter().find(|laid| laid.at == place);
    found.unwrap_or_else(|| panic!("{place} is not in the box"))
}

fn path(laid: &Laid) -> &str {
    let From::Path(path) = &laid.from else { panic!("{laid:?} is no path") };
    path
}

#[test]
fn a_box_has_nothing_of_the_session_but_the_socket_of_the_actions_service() {
    let home = Home::new("session");
    let view = home.lays(&[(&home.folder("Code"), true)], true);
    let live = view.iter().filter(|laid| laid.at.starts_with("/system/live/"));
    let live: Vec<&str> = live.map(|laid| laid.at.as_str()).collect();
    assert_eq!(
        live,
        [
            "/system/live/network",
            "/system/live/box/devices",
            "/system/live/box/box.json",
            "/system/live/box/home",
            "/system/live/bundled",
            "/system/live/resolved",
            "/system/live/authd/screens/4",
        ]
    );
    let screen = at(&view, "/system/live/authd/screens/4");
    let actions = From::Names("/system/live/authd/screens/4".into(), "actions-0");
    assert_eq!((&screen.from, screen.write), (&actions, false));
    // The relay's folder, and not bundled's own.
    assert_eq!(path(at(&view, "/system/live/bundled")), "/tmp/.box-7/bundled");
    assert_eq!(at(&view, "/processes").from, From::Processes);
}

#[test]
fn a_box_without_the_internet_has_no_resolver() {
    let home = Home::new("resolver");
    let view = home.lays(&[(&home.folder("Code"), true)], false);
    assert!(view.iter().all(|laid| laid.at != "/system/live/resolved"));
}

#[test]
fn the_home_in_a_box_is_its_own_with_the_picked_folders_in_it() {
    let home = Home::new("home");
    let (code, notes) = (home.folder("Code"), home.folder("Notes"));
    let view = home.lays(&[(&code, true), (&notes, false)], false);
    let own = at(&view, home.0.to_str().unwrap());
    assert_eq!((path(own), own.under, own.write), ("/kept/home", true, true));
    assert_eq!((path(at(&view, &code)), at(&view, &code).write), (code.as_str(), true));
    assert_eq!((path(at(&view, &notes)), at(&view, &notes).write), (notes.as_str(), false));
    let place = |place: &str| view.iter().position(|laid| laid.at == place).unwrap();
    assert!(place(home.0.to_str().unwrap()) < place(&code), "what goes on top comes after");
    // No socket is reached in what is the person's (ADR 1482), and its own
    // programs reach each other in its home.
    let given: Vec<&str> = view.iter().filter(|laid| laid.given).map(|l| l.at.as_str()).collect();
    assert_eq!(given, [home.at("applications").as_str(), &code, &notes]);
    assert!(!at(&view, &home.at("applications")).write);
}

#[test]
fn what_decides_what_starts_is_read_alone_in_a_picked_folder_and_keys_are_not_there() {
    let home = Home::new("guarded");
    // The person keeps their settings in a folder that they link to.
    let dotfiles = home.folder("dotfiles");
    let shell = home.file("dotfiles/nukeshrc");
    symlink(&shell, home.at(".nukeshrc")).unwrap();
    home.file("dotfiles/ssh/id");
    symlink(home.at("dotfiles/ssh"), home.at(".ssh")).unwrap();
    let view = home.lays(&[(&dotfiles, true)], false);
    assert!(at(&view, &dotfiles).under && at(&view, &dotfiles).write);
    let shell = at(&view, &shell);
    assert_eq!((path(shell), shell.write), (home.at("dotfiles/nukeshrc").as_str(), false));
    let keys = at(&view, &home.at("dotfiles/ssh"));
    assert_eq!((path(keys), keys.write), (NOTHING, false));
}

#[test]
fn a_start_file_that_is_not_there_cannot_be_made_from_a_box() {
    let home = Home::new("missing");
    let config = home.folder(".config");
    let view = home.lays(&[(&config, true)], false);
    for name in [".config/nukesh", ".config/git", ".config/age"] {
        assert_eq!(path(at(&view, &home.at(name))), NOTHING, "{name}");
    }
}

#[test]
fn keys_are_hidden_also_in_a_folder_that_is_only_read() {
    let home = Home::new("read");
    home.file("dotfiles/ssh/id");
    symlink(home.at("dotfiles/ssh"), home.at(".ssh")).unwrap();
    let dotfiles = home.at("dotfiles");
    let view = home.lays(&[(&dotfiles, false)], false);
    assert_eq!(path(at(&view, &home.at("dotfiles/ssh"))), NOTHING);
    assert!(view.iter().all(|laid| !laid.at.starts_with(&dotfiles) || !laid.write));
}

#[test]
fn a_folder_that_the_keys_are_in_by_a_link_is_no_folder_of_a_box() {
    let home = Home::new("linked-keys");
    home.file("dotfiles/ssh/id");
    let deeper = home.folder("dotfiles/ssh/old");
    symlink(home.at("dotfiles/ssh"), home.at(".ssh")).unwrap();
    let of = home.0.to_str().unwrap();
    let checked = |folder: &str, write| {
        check_hidden(&boxed(&[(folder, write)], false), &Guarded::of_box(of), of)
    };
    for folder in [home.at("dotfiles/ssh"), deeper] {
        for write in [true, false] {
            let refused = checked(&folder, write).unwrap_err();
            assert!(refused.contains("no box has it"), "{folder}: {refused}");
        }
    }
    // The folder around them is one, without them.
    assert_eq!(checked(&home.at("dotfiles"), true), Ok(()));
}

#[test]
fn a_box_starts_in_the_folder_it_is_typed_in_or_its_first() {
    let of = boxed(&[("/users/ada/Code", true), ("/shared/work", true)], false);
    assert_eq!(starts_in(&of, Some("/shared/work/plans")), "/shared/work/plans");
    assert_eq!(starts_in(&of, Some("/users/ada/Codes")), "/users/ada/Code");
    assert_eq!(starts_in(&of, None), "/users/ada/Code");
}

#[test]
fn the_environment_in_a_box_leads_to_no_agent_and_no_desktop() {
    let user = accounts::User::parse("ada:x:1000:1000:Ada:/users/ada:/system/commands/nukesh");
    let user = user.unwrap();
    let caller = [
        ("SSH_AUTH_SOCK", "/tmp/agent"),
        ("WAYLAND_DISPLAY", "/system/live/authd/screens/4/wayland-0"),
        ("XDG_RUNTIME_DIR", "/system/live/authd/runtime/1000"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/x"),
        ("LD_PRELOAD", "/tmp/x.so"),
        ("API_TOKEN", "secret"),
        ("TERM", "xterm-256color"),
    ];
    let caller = caller.map(|(name, value)| (name.to_string(), value.to_string()));
    let env = box_environment(&boxed(&[("/x", true)], false), &user, "/users/ada", &caller);
    let names: Vec<&str> = env.iter().filter_map(|entry| Some(entry.split_once('=')?.0)).collect();
    assert_eq!(names, ["HOME", "USER", "LOGNAME", "TERM", "PATH", "PS1"]);
    assert!(env.contains(&"PS1=Code:\\w$ ".to_string()));
}

#[test]
fn a_program_s_words_reach_it_as_they_are() {
    let mut of = boxed(&[("/x", true)], false);
    assert_eq!(arguments(&of), ["nukesh"]);
    of.program = vec!["git".into(), "commit".into(), "-m".into(), "$HOME `x`".into()];
    let words = arguments(&of);
    assert_eq!(words[..4], ["nukesh", "-c", terminal::START, "nukesh"]);
    assert_eq!(words[4..], of.program);
}

#[test]
fn a_linux_program_in_a_box_has_the_box_s_home_and_folders() {
    let home = Home::new("linux");
    let path = home.0.to_str().unwrap();
    let code = home.folder("Code");
    let attach = |at: &str, source: Source| Attach {
        at: at.into(),
        source,
        write: true,
        under: false,
        locked: false,
        given: false,
    };
    let names = vec!["tty".to_string()];
    let mut view = View {
        attaches: vec![
            attach("/dev", Source::Names { folder: "/devices".into(), names: names.clone() }),
            attach(path, Source::Person(path.into())),
            attach("/shared/work/plans", Source::Person("/shared/work/plans".into())),
        ],
        mounts: Vec::<Mount>::new(),
        ..View::default()
    };
    let of = boxed(&[(&code, true), ("/shared/work", false)], false);
    in_linux(&mut view, &of, path, &Guarded::of_box(path));
    let of = |at: &str| view.attaches.iter().find(|attach| attach.at == at);
    let terminal = of("/dev").unwrap();
    assert_eq!(terminal.source, Source::Names { folder: DEVICES_AT.into(), names });
    let own = of(path).unwrap();
    assert!(own.under && own.source == Source::Person(HOME_AT.into()));
    assert!(of(&code).unwrap().write);
    assert!(!of("/shared/work").unwrap().write);
    assert!(of("/shared/work/plans").is_none(), "nothing goes beneath what is attached");
}
