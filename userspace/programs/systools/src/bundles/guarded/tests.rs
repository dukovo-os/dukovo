// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes on top of a folder that an app may change, on homes made here.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use super::*;

/// A folder of a test's own that stands for `/users`, with ana's home in
/// it; gone with the test.
struct Users(PathBuf);

impl Users {
    fn new(name: &str) -> Users {
        let folder = std::env::temp_dir().join(format!("guarded-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("ana")).unwrap();
        Users(fs::canonicalize(folder).unwrap())
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().into()
    }

    fn home(&self) -> String {
        self.path("ana")
    }

    /// Makes the file `name` of her home, and the folders it is in.
    fn file(&self, name: &str) {
        let path = PathBuf::from(self.path(&format!("ana/{name}")));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}").unwrap();
    }

    fn folder(&self, name: &str) {
        fs::create_dir_all(self.path(&format!("ana/{name}"))).unwrap();
    }

    fn link(&self, target: &str, name: &str) {
        symlink(target, self.path(&format!("ana/{name}"))).unwrap();
    }

    /// What goes on top of `root` for an app that has it to change and no
    /// more, each as `NAME = WHAT` below it, with `way WHAT` for a folder on
    /// the way and paths below her home.
    fn within(&self, root: &str) -> Vec<String> {
        self.within_given(root, &[(root.into(), true)])
    }

    /// The same for an app that has the folders `given`.
    fn within_given(&self, root: &str, given: &[(String, bool)]) -> Vec<String> {
        let home = format!("{}/", self.home());
        let short = |path: &str| path.strip_prefix(&home).unwrap_or(path).to_string();
        let shown = Guarded::of(&self.home()).within(root, given);
        let line = |shown: &Shown| {
            let at = shown.at.strip_prefix(&format!("{root}/")).unwrap_or(&shown.at);
            let way = match shown.how {
                How::Way => "way ",
                How::Under => "under ",
                How::Alone => "",
            };
            format!("{at} = {way}{}", short(&shown.from))
        };
        shown.iter().map(line).collect()
    }
}

impl Drop for Users {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a home has on top that has each place, and no links.
const PLAIN: [&str; 14] = [
    ".config = way .config",
    ".local = way .local",
    ".config/.desktop.json.lock = /devices/null",
    ".config/.desktop.json.new = /devices/null",
    ".config/.windowd.json.lock = /devices/null",
    ".config/.windowd.json.new = /devices/null",
    ".config/desktop.json = .config/desktop.json",
    ".config/windowd.json = .config/windowd.json",
    ".local/share = way .local/share",
    ".local/state = way .local/state",
    ".local/share/launchers = .local/share/launchers",
    ".local/state/desktopd = .local/state/desktopd",
    ".local/state/settings-file = .local/state/settings-file",
    ".local/state/windowd = .local/state/windowd",
];

/// A home with every place in it.
fn plain(name: &str) -> Users {
    let users = Users::new(name);
    make_folders(&users.home());
    users.file(".config/desktop.json");
    users.file(".config/windowd.json");
    users
}

#[test]
fn every_place_that_docd_keeps_as_it_is_is_kept_here_too() {
    let of = |settings: bool| {
        let places = PLACES.iter().filter(|(_, kind)| (*kind == Kind::Settings) == settings);
        places.map(|(place, _)| *place).collect::<Vec<_>>()
    };
    assert_eq!(of(true), launchers::trusted::SETTINGS);
    let folders: Vec<_> = launchers::trusted::FOLDERS.into_iter().chain([NOTES]).collect();
    assert_eq!(of(false), folders);
}

#[test]
fn the_folder_that_apps_data_comes_from_is_read_alone_under_the_apps_own() {
    let users = plain("app-data");
    let home = users.home();
    // Where there is none the name is the view's own, as the app's own data is
    // attached in it.
    assert_eq!(users.within(&home), PLAIN);
    users.folder("app-data/linux");
    let shown = users.within(&home);
    assert_eq!(shown.len(), PLAIN.len() + 1);
    assert!(shown.contains(&"app-data = under app-data".into()), "{shown:#?}");
    assert!(Guarded::of(&home).reads_alone(&home, &users.path("ana/app-data/notes")));
    // The folder given by itself, and one in it.
    for name in ["app-data", "app-data/linux"] {
        let root = users.path(&format!("ana/{name}"));
        assert_eq!(users.within(&root), [format!("{root} = {name}")]);
    }
}

#[test]
fn a_box_with_the_home_puts_nothing_where_apps_data_comes_from() {
    let users = plain("app-data-box");
    let home = users.home();
    let data = |users: &Users| {
        let shown = Guarded::of_box(&home).within(&home, &[(home.clone(), true)]);
        let found = shown.into_iter().filter(|shown| shown.at == users.path("ana/app-data"));
        found.map(|shown| (shown.from, shown.how)).collect::<Vec<_>>()
    };
    assert_eq!(data(&users), [(NOTHING.into(), How::Alone)]);
    users.folder("app-data");
    assert_eq!(data(&users), [(users.path("ana/app-data"), How::Alone)]);
}

#[test]
fn what_put_back_goes_by_is_in_a_place_that_no_app_writes() {
    let users = plain("notes");
    let notes = settings_file::lately::Lately::file(Path::new(&users.home()));
    let guarded = Guarded::of(&users.home());
    assert!(guarded.reads_alone(&users.home(), notes.to_str().unwrap()));
}

#[test]
fn each_place_is_read_alone_and_each_folder_on_the_way_is_a_name_of_the_views() {
    let users = plain("plain");
    users.file(".config/notes.toml");
    users.file(".local/share/launchers/backup.json");
    assert_eq!(users.within(&users.home()), PLAIN);
}

#[test]
fn a_file_that_is_not_there_yet_cannot_be_made_and_its_folder_is_the_persons_alone() {
    let users = Users::new("missing");
    make_folders(&users.home());
    let mut shown = PLAIN.map(String::from);
    shown[6] = ".config/desktop.json = /devices/null".into();
    shown[7] = ".config/windowd.json = /devices/null".into();
    assert_eq!(users.within(&users.home()), shown);
    for folder in [
        ".config",
        ".local/share/launchers",
        ".local/state/desktopd",
        ".local/state/settings-file",
        ".local/state/windowd",
    ] {
        let found = fs::metadata(users.path(&format!("ana/{folder}"))).unwrap();
        assert_eq!(found.permissions().mode() & 0o777, 0o700, "{folder}");
    }
}

#[test]
fn a_folder_that_cannot_be_made_cannot_be_made_by_the_app_either() {
    let users = Users::new("no-folders");
    assert_eq!(users.within(&users.home()), [".config = /devices/null", ".local = /devices/null"]);
    // A file where a folder belongs stays the file it is.
    users.file(".config");
    make_folders(&users.home());
    assert_eq!(users.within(&users.home())[0], ".config = .config");
}

#[test]
fn a_file_put_in_a_places_place_while_the_app_runs_changes_nothing_that_the_view_holds() {
    let users = plain("replaced");
    let before = users.within(&users.home());
    let file = users.path("ana/.config/desktop.json");
    settings_file::change(Path::new(&file), |_| Ok(Some("{\"a\": 1}".into()))).unwrap();
    assert_eq!(users.within(&users.home()), before);
    // And nothing of the writing is left at a name that the view does not hold.
    let mut names: Vec<_> = fs::read_dir(users.path("ana/.config"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [".desktop.json.lock", "desktop.json", "windowd.json"]);
}

#[test]
fn a_folder_that_is_a_link_is_held_by_both_its_names() {
    let users = Users::new("folder-link");
    users.file("dotfiles/config/desktop.json");
    users.link("dotfiles/config", ".config");
    let shown = users.within(&users.home());
    for held in [
        ".config = way dotfiles/config",
        ".config/desktop.json = dotfiles/config/desktop.json",
        ".config/.desktop.json.new = /devices/null",
        ".config/.desktop.json.lock = /devices/null",
        ".config/windowd.json = /devices/null",
        "dotfiles = way dotfiles",
        "dotfiles/config = way dotfiles/config",
        "dotfiles/config/desktop.json = dotfiles/config/desktop.json",
        "dotfiles/config/.desktop.json.new = /devices/null",
        "dotfiles/config/windowd.json = /devices/null",
        "dotfiles/config/.windowd.json.new = /devices/null",
        "dotfiles/config/.windowd.json.lock = /devices/null",
    ] {
        assert!(shown.iter().any(|line| line == held), "{held}: {shown:#?}");
    }
}

#[test]
fn a_file_that_is_a_link_is_held_and_so_is_what_it_leads_to() {
    let users = plain("file-link");
    users.file("dotfiles/mine.json");
    fs::remove_file(users.path("ana/.config/desktop.json")).unwrap();
    // Through a second link, by a whole path, and with a folder that the
    // way leaves again.
    users.folder("other");
    users.link("../other/../first.json", ".config/desktop.json");
    users.link(&users.path("ana/dotfiles/mine.json"), "first.json");
    let shown = users.within(&users.home());
    for held in [
        ".config/desktop.json = dotfiles/mine.json",
        "other = way other",
        "first.json = dotfiles/mine.json",
        "dotfiles = way dotfiles",
        "dotfiles/mine.json = dotfiles/mine.json",
        "dotfiles/.mine.json.new = /devices/null",
        "dotfiles/.mine.json.lock = /devices/null",
    ] {
        assert!(shown.iter().any(|line| line == held), "{held}: {shown:#?}");
    }
    // One that leads to no file yet: the file cannot be made there.
    fs::remove_file(users.path("ana/dotfiles/mine.json")).unwrap();
    let shown = users.within(&users.home());
    for held in [".config/desktop.json = /devices/null", "dotfiles/mine.json = /devices/null"] {
        assert!(shown.iter().any(|line| line == held), "{held}: {shown:#?}");
    }
}

#[test]
fn a_link_out_of_what_an_app_is_given_shows_it_nothing_there() {
    let users = plain("out");
    let (home, family) = (users.home(), users.path("family"));
    fs::create_dir_all(users.path("family/config")).unwrap();
    fs::write(users.path("family/config/others.txt"), "theirs").unwrap();
    fs::remove_dir_all(users.path("ana/.config")).unwrap();
    symlink(users.path("family/config"), users.path("ana/.config")).unwrap();
    let launchers = users.path("ana/.local/share/launchers");
    // The home alone: neither the folder nor a name in it.
    let config = |shown: &[String]| -> Vec<String> {
        shown.iter().filter(|line| line.starts_with(".config")).cloned().collect()
    };
    let alone = users.within(&home);
    assert_eq!(config(&alone), [".config = /devices/null"]);
    // The folder is given as well, to change: the places in it are held.
    let given = |write| [(home.clone(), true), (family.clone(), write)];
    let both = users.within_given(&home, &given(true));
    assert_eq!(both[0], format!(".config = way {family}/config"));
    assert!(both.contains(&".config/desktop.json = /devices/null".into()), "{both:#?}");
    let there = users.within_given(&family, &given(true));
    assert!(there.contains(&"config/desktop.json = /devices/null".into()), "{there:#?}");
    // To read: it is read by this name too, and not changed by it.
    let to_read = users.within_given(&home, &given(false));
    assert_eq!(config(&to_read), [format!(".config = {family}/config")]);
    // And a place itself that is a link: a folder of launchers.
    fs::remove_dir(&launchers).unwrap();
    symlink(&family, &launchers).unwrap();
    let alone = users.within(&home);
    assert!(alone.contains(&".local/share/launchers = /devices/null".into()), "{alone:#?}");
    let to_read = users.within_given(&home, &given(false));
    assert!(to_read.contains(&format!(".local/share/launchers = {family}")), "{to_read:#?}");
}

#[test]
fn a_file_with_a_second_name_gets_its_own_before_an_app_could_write_it_by_the_other() {
    let users = plain("second-name");
    users.file(".local/share/launchers/backup.json");
    users.file(".local/state/desktopd/run.json");
    users.file(".local/state/windowd/screens.json");
    users.file("dotfiles/mail.json");
    users.link("../../../dotfiles/mail.json", ".local/share/launchers/mail.json");
    users.folder("before");
    let held = [
        ".config/desktop.json",
        ".local/share/launchers/backup.json",
        ".local/state/desktopd/run.json",
        ".local/state/windowd/screens.json",
        "dotfiles/mail.json",
    ];
    let path = |name: &str| users.path(&format!("ana/{name}"));
    let second = |name: &str| path(&format!("before/{}", name.replace('/', "-")));
    for name in held {
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o640)).unwrap();
        fs::hard_link(path(name), second(name)).unwrap();
    }
    let single = fs::metadata(path(".config/windowd.json")).unwrap().ino();
    assert_eq!(leave_one_name(&users.home()), [""; 0]);
    for name in held {
        fs::write(second(name), "what the app writes").unwrap();
        assert_eq!(fs::read_to_string(path(name)).unwrap(), "{}", "{name}");
        assert_eq!(fs::metadata(path(name)).unwrap().mode() & 0o777, 0o640, "{name}");
    }
    // A link stays one, a file with one name stays the file it is, and
    // nothing of the writing is left.
    let link = path(".local/share/launchers/mail.json");
    assert!(fs::symlink_metadata(link).unwrap().is_symlink());
    assert_eq!(fs::metadata(path(".config/windowd.json")).unwrap().ino(), single);
    assert_eq!(fs::read_dir(path(".local/share/launchers")).unwrap().count(), 2);
    assert_eq!(fs::read_dir(path("dotfiles")).unwrap().count(), 1);
}

#[test]
fn a_file_that_cannot_have_one_name_alone_is_told_and_the_others_get_theirs() {
    let users = plain("no-copy");
    let path = |name: &str| users.path(&format!("ana/{name}"));
    let (big, small) = (".local/share/launchers/big.json", ".local/share/launchers/small.json");
    users.file(big);
    users.file(small);
    let long = usize::try_from(settings_file::FILE_MOST).unwrap() + 1;
    fs::write(path(big), vec![b' '; long]).unwrap();
    for name in [big, small] {
        fs::hard_link(path(name), path(&format!("{}.kept", name.replace('/', "-")))).unwrap();
    }
    let failed = leave_one_name(&users.home());
    assert_eq!(failed, [format!("{}: more than {} bytes", path(big), long - 1)]);
    assert_eq!(fs::metadata(path(small)).unwrap().nlink(), 1);
}

#[test]
fn a_link_that_leads_round_is_held_as_it_is() {
    let users = plain("loop");
    fs::remove_file(users.path("ana/.config/desktop.json")).unwrap();
    users.link("desktop.json", ".config/desktop.json");
    let mut shown = PLAIN.map(String::from);
    shown[6] = ".config/desktop.json = /devices/null".into();
    assert_eq!(users.within(&users.home()), shown);
}

#[test]
fn a_launchers_file_that_is_a_link_is_read_alone_where_it_is() {
    let users = plain("launcher-link");
    users.file("dotfiles/backup.json");
    users.link("../../../dotfiles/backup.json", ".local/share/launchers/backup.json");
    let mut shown: Vec<String> = PLAIN.map(String::from).into();
    shown.insert(2, "dotfiles = way dotfiles".into());
    shown.insert(11, "dotfiles/backup.json = dotfiles/backup.json".into());
    assert_eq!(users.within(&users.home()), shown);
}

#[test]
fn a_folder_given_alone_is_held_to_what_it_has_of_the_way() {
    let users = plain("given");
    users.file("documents/letter");
    assert_eq!(users.within(&users.path("ana/documents")), [""; 0]);
    // The person keeps their launchers and a settings file there.
    fs::remove_dir(users.path("ana/.local/share/launchers")).unwrap();
    users.folder("documents/kept/launchers");
    users.link("../../documents/kept/launchers", ".local/share/launchers");
    let documents = users.path("ana/documents");
    let held = ["kept = way documents/kept", "kept/launchers = documents/kept/launchers"];
    assert_eq!(users.within(&documents), held);
    // By another path to the same folder too, as of a disk mounted twice.
    symlink(&documents, users.path("again")).unwrap();
    assert_eq!(users.within(&users.path("again")), held);
    // The place itself, and a folder in it.
    for name in ["documents/kept/launchers", "documents/kept/launchers/deeper"] {
        users.folder(name);
        let root = users.path(&format!("ana/{name}"));
        assert_eq!(users.within(&root), [format!("{root} = {name}")]);
    }
}

#[test]
fn a_home_is_known_by_its_real_path() {
    let users = plain("home-link");
    symlink("ana", users.path("nickname")).unwrap();
    let guarded = Guarded::of(&users.path("nickname"));
    let within = |root: &str| guarded.within(root, &[(root.into(), true)]);
    let shown = within(&users.path("nickname"));
    assert_eq!(shown.len(), PLAIN.len());
    assert!(shown.iter().all(|place| place.at.starts_with(&users.path("nickname/"))));
    assert_eq!(within(&users.home()).len(), PLAIN.len());
    assert_eq!(Guarded::of(&users.path("nobody")), Guarded::NONE);
}

#[test]
fn a_place_that_the_person_may_not_read_is_nothing_and_stops_no_app() {
    // Root reads every file.
    if sysapi::process::euid() == 0 {
        return;
    }
    let users = plain("unreadable");
    for (name, mode) in [(".config/desktop.json", 0o000), (".local", 0o600)] {
        let path = users.path(&format!("ana/{name}"));
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    let shown = users.within(&users.home());
    fs::set_permissions(users.path("ana/.local"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(shown.contains(&".config/desktop.json = /devices/null".into()), "{shown:#?}");
    assert!(shown.contains(&".local = /devices/null".into()), "{shown:#?}");
}

#[test]
fn a_run_is_given_the_home_under_its_places_and_a_folder_given_to_read_as_it_is() {
    let users = plain("laid");
    users.folder("documents");
    let home = users.home();
    let guarded = Guarded::of(&home);
    let mut given = Given { home: true, ..Given::default() };
    let all = laid(&given, &home, &guarded);
    let shown = guarded.within(&home, &[(home.clone(), true)]);
    let expected = Laid { path: home.clone(), write: true, shown };
    assert_eq!(all, [expected]);
    given.home = false;
    given.folders = vec![("documents".into(), true), (".local/share".into(), false)];
    let folders = laid(&given, &home, &guarded);
    let as_it_is =
        |name: &str, write| Laid { path: format!("{home}/{name}"), write, shown: Vec::new() };
    assert_eq!(folders, [as_it_is("documents", true), as_it_is(".local/share", false)]);
    // One that is a place itself is not given to change.
    given.folders = vec![(".local/share/launchers".into(), true)];
    assert_eq!(laid(&given, &home, &guarded), [as_it_is(".local/share/launchers", false)]);
}

#[test]
fn what_an_app_reads_alone_is_the_places_and_what_is_in_them() {
    let users = plain("alone");
    let (home, guarded) = (users.home(), Guarded::of(&users.home()));
    let alone = |path: &str| guarded.reads_alone(&home, &format!("{home}/{path}"));
    assert!(alone(".config/windowd.json"));
    assert!(alone(".local/share/launchers") && alone(".local/share/launchers/backup.json"));
    assert!(!alone(".config") && !alone(".config/notes.toml") && !alone(".local/share/other"));
    assert!(!Guarded::NONE.reads_alone(&home, &format!("{home}/.config/windowd.json")));
}

#[test]
fn a_box_reads_what_the_shell_goes_by_and_finds_no_key_of_the_developers() {
    let users = plain("box");
    users.file(".local/state/nukesh/trusted");
    users.file(".config/dukovo/developer.key");
    let home = users.home();
    let guarded = Guarded::of_box(&home);
    let shown = guarded.within(&home, &[(home.clone(), true)]);
    let from = |name: &str| {
        let at = format!("{home}/{name}");
        shown.iter().find(|shown| shown.at == at).map(|shown| shown.from.clone())
    };
    let shell = ".local/state/nukesh";
    assert_eq!(from(shell), Some(format!("{home}/{shell}")));
    assert_eq!(from(".config/dukovo").as_deref(), Some(NOTHING));
}

/// An app hands a folder that it has open to a child of its
/// ([`crate::bundles::less`]), and the kernel takes none that is the view's
/// own. A guarded place has such folders above it alone, so that a child never
/// sees what the place covers for its app.
#[test]
fn every_folder_above_a_guarded_place_is_the_view_s_own() {
    let users = Users::new("above");
    let home = users.home();
    for place in ["Documents", "Projects", ".config/fish", ".local/share/else", ".ssh"] {
        users.folder(place);
    }
    for file in [".bashrc", ".config/git/config", ".gitconfig"] {
        users.file(file);
    }
    users.link("Projects", "work");
    make_folders(&home);
    let guarded = Guarded::of(&home);
    let whole = Given { home: true, ..Given::default() };
    let parts = Given {
        folders: vec![
            (".config".into(), true),
            (".local/share".into(), true),
            ("work".into(), true),
        ],
        ..Given::default()
    };
    let mut places = 0;
    for laid in laid(&whole, &home, &guarded).iter().chain(&laid(&parts, &home, &guarded)) {
        for shown in &laid.shown {
            places += 1;
            assert!(is_in(&shown.at, &laid.path), "{shown:?} is in {}", laid.path);
            // What lies above it on top of the folder is under it as well, as
            // the folder is once it has one place on top (`build_and_start`).
            for above in laid.shown.iter().filter(|other| is_in(&shown.at, &other.at)) {
                assert!(above.how.is_under(), "{above:?} is real above {shown:?}");
            }
        }
        // And nothing that is read or changed in place holds one by another
        // name of its.
        for alone in laid.shown.iter().filter(|shown| !shown.how.is_under()) {
            for shown in &laid.shown {
                assert!(!is_in(&shown.from, &alone.from), "{alone:?} holds {shown:?}");
            }
        }
    }
    assert!(places > 10, "{places}");
}
