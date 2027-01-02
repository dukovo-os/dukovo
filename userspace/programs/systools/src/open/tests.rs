// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use launchers::openers::Step;

use super::*;

/// A folder of a test's own, which goes with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("open-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Scratch(fs::canonicalize(folder).unwrap())
    }

    /// The path of `name` in it.
    fn at(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn asks_for(words: &[&str]) -> Result<(Options, Vec<OsString>), Fail> {
    options(&mut Args::new("open", words.iter().map(OsString::from).collect()))
}

#[test]
fn options_go_with_what_they_are_for() {
    let with = |does| Options { does, ..Options::default() };
    let (options, operands) = asks_for(&["a", "--with", "nano", "b", "--wait"]).unwrap();
    assert_eq!(options, Options { with: Some("nano".into()), wait: true, ..with(Does::Open) });
    assert_eq!(operands, ["a", "b"]);
    let (options, _) = asks_for(&["--default", ".md", "--clear", "--for-everyone"]).unwrap();
    assert_eq!(options, Options { clear: true, everyone: true, ..with(Does::Default) });
    assert_eq!(asks_for(&["--explain", "x"]).unwrap().0, with(Does::Explain));
    for wrong in [
        &["--explain", "--default", "x"][..],
        &["--explain", "--with", "nano", "x"],
        &["--default", "--wait", "x"],
        &["--clear", "x"],
        &["--for-everyone", "x"],
        &["-w", "x"],
        &["--with"],
    ] {
        assert!(asks_for(wrong).is_err_and(|fail| fail.usage), "{wrong:?}");
    }
}

#[test]
fn an_operand_is_a_file_first_and_then_a_link() {
    let scratch = Scratch::new("things");
    let of = |word: &str| thing(OsStr::new(word));
    let (notes, odd) = (scratch.at("a b#.txt"), scratch.at("mailto:dana"));
    fs::write(&notes, "").unwrap();
    fs::write(&odd, "").unwrap();
    std::os::unix::fs::symlink(&notes, scratch.at("link")).unwrap();
    let folder = scratch.at("");
    let folder = folder.trim_end_matches('/');
    assert_eq!(of(folder), Ok(Thing::Folder(folder.into())));
    assert_eq!(of(&scratch.at("link")), Ok(Thing::File(notes.clone())));
    assert_eq!(of(&odd), Ok(Thing::File(odd.clone())));
    let link = |link: &str| Thing::Link {
        scheme: link.split(':').next().unwrap().to_ascii_lowercase(),
        link: link.into(),
    };
    for word in ["https://example.org/a b", "MAILTO:dana@example.org", "web+chess:e4"] {
        assert_eq!(of(word), Ok(link(word)));
    }
    let escaped = format!("file://{}", notes.replace(' ', "%20").replace('#', "%23"));
    for word in [&escaped, &escaped.replace("file://", "FILE:"), &format!("{escaped}?a#b")] {
        assert_eq!(of(word), Ok(Thing::File(notes.clone())), "{word}");
    }
    assert_eq!(of(&escaped.replace("//", "//localhost")), Ok(Thing::File(notes.clone())));
    for (wrong, why) in [
        ("nothing-here", "No such file"),
        ("c:nothing-here", "No such file"),
        ("javascript:alert(1)", "no app opens javascript: links"),
        ("https://example.org/\u{1b}[2J", "no characters that nobody sees"),
        ("file://example.org/a", "another computer"),
        ("file:a.txt", "no link to a file"),
        ("file:///a%2", "no link to a file"),
        ("file:///a%+1", "no link to a file"),
        ("file:///%ff", "no link to a file"),
        ("file:///nothing-here", "No such file"),
    ] {
        let said = of(wrong).unwrap_err();
        assert!(said.contains(why), "{wrong}: {said}");
    }
}

#[test]
fn a_kind_is_a_type_an_ending_or_a_scheme() {
    let of = |word: &str| things::kind(word, file_types::system());
    let ending = |kind: &str, name: &str| (kind.to_owned(), Some(name.to_owned()));
    assert_eq!(of("Text/Plain"), ("text/plain".into(), None));
    for word in ["png", ".PNG", "*.png"] {
        assert_eq!(of(word), ending("image/png", "a.png"));
    }
    assert_eq!(of(".tar.gz").1.as_deref(), Some("a.tar.gz"));
    assert_eq!(of(".sketch-9"), ending(ANYTHING, "a.sketch-9"));
    for word in ["https", "https:", "HTTPS://example.org/a.png"] {
        assert_eq!(of(word), ("https".into(), None));
    }
}

fn opener(launcher: &str, name: &str, step: Option<Step>) -> Opener {
    Opener {
        launcher: launcher.into(),
        key: launcher.contains('/').then(|| "RWQkey".into()),
        name: name.into(),
        change: !launcher.contains('/'),
        terminal: !launcher.contains('/'),
        step,
        related: Vec::new(),
    }
}

/// The apps that open text.
fn text(step: Option<Step>) -> Openers {
    Openers {
        kind: "text/plain".into(),
        words: "Text document".into(),
        apps: [opener("org.example.notes/main", "Notes", step), opener("nano", "nano", None)]
            .into(),
    }
}

#[test]
fn an_app_is_named_by_any_of_its_names_that_only_it_has() {
    let pictures = Openers {
        kind: "image/png".into(),
        words: "PNG picture".into(),
        apps: [
            opener("org.example.notes/main", "Notes", None),
            opener("org.example.notes/sketch", "Sketch", None),
            opener("net.example.draw/main", "Draw", None),
        ]
        .into(),
    };
    let kinds = [text(None), pictures];
    let is = |word: &str| named(word, &kinds).map(|opener| opener.launcher);
    assert_eq!(is("nano").unwrap(), "nano");
    assert_eq!(is("org.example.notes/main").unwrap(), "org.example.notes/main");
    for word in ["net.example.draw", "draw", "DRAW"] {
        assert_eq!(is(word).unwrap(), "net.example.draw/main", "{word}");
    }
    assert_eq!(is("sketch").unwrap(), "org.example.notes/sketch");
    let several = is("org.example.notes").unwrap_err().message;
    assert!(several.contains("org.example.notes/main, org.example.notes/sketch"), "{several}");
    assert!(is("gimp").is_err());
    // One that runs from a folder has the name of its release and an ending.
    let trying = Openers {
        kind: "text/html".into(),
        words: "Web page".into(),
        apps: [
            opener("org.example.notes.dev/main", "Notes (developing)", None),
            opener("org.example.pages.dev/main", "Pages (developing)", None),
        ]
        .into(),
    };
    let named_here = |word: &str| named(word, std::slice::from_ref(&trying));
    assert_eq!(named_here("pages-dev").unwrap().launcher, "org.example.pages.dev/main");
    assert!(named_here("dev").is_err());
    let with = |app: &str, launcher: Option<&str>| With {
        app: app.into(),
        launcher: launcher.map(str::to_owned),
        way: None,
    };
    assert_eq!(
        With::of(&named("sketch", &kinds).unwrap().launcher),
        with("org.example.notes", Some("sketch"))
    );
    assert_eq!(With::of(&named("nano", &kinds).unwrap().launcher), with("nano", None));
}

#[test]
fn a_kind_is_explained_by_the_step_that_chose_its_app() {
    assert_eq!(
        said::kind(&text(Some(Step::Person)), At::Desktop),
        "Text document (text/plain)\n  Opens in Notes (org.example.notes/main): you chose it.\n  \
         Open with: nano, in a terminal\n"
    );
    let first = said::kind(&text(Some(Step::First)), At::Desktop);
    assert!(first.contains("of the apps that open it, it was installed first"), "{first}");
    let none = said::kind(&text(None), At::Desktop);
    assert!(none.contains("Nothing opens it by itself"), "{none}");
    assert!(none.contains("Open with: Notes (org.example.notes/main), to look at"), "{none}");
    let link = Openers { kind: "https".into(), ..Openers::default() };
    assert_eq!(said::kind(&link, At::Desktop), "https: links\n  No app here opens it.\n");
    assert!(
        said::no_app(&text(None)).contains("Notes (org.example.notes/main) or nano, by --with")
    );
}

/// What is said of a file `name` that begins with `head`.
fn explained(name: &str, head: &str, url: Option<&[u8]>) -> String {
    let origin = file_types::marks::Origin::of_values(url, None);
    let look = Look::of(file_types::system(), (name, head.as_bytes()), true, origin);
    said::file(&format!("/tmp/{name}"), &look, &text(Some(Step::System)), At::Desktop)
}

#[test]
fn a_file_is_explained_by_what_it_is_and_where_it_came_from() {
    let from = Some(&b"https://example.org/backup.sh"[..]);
    assert_eq!(
        explained("backup.sh", "", from),
        "/tmp/backup.sh: Shell script (text/x-shellscript)\n  It came from example.org.\n  It is \
         shown for what it is, and runs only from there.\n  Open with: Notes \
         (org.example.notes/main), to look at\n  Open with: nano, in a terminal\n"
    );
    let text = explained("a.txt", "", None);
    assert!(text.starts_with("/tmp/a.txt: Text document (text/plain)\n  Opens in Notes"), "{text}");
    let link = explained("site.url", "[InternetShortcut]\nURL=https://example.org/\n", None);
    assert!(link.ends_with("It is a link to https://example.org/\n"), "{link}");
}

#[test]
fn what_acts_is_said_and_how_a_shell_would_take_its_path() {
    let of = |name: &str, head: &str, may_run: bool, url: Option<&[u8]>| {
        let origin = file_types::marks::Origin::of_values(url, None);
        let look = Look::of(file_types::system(), (name, head.as_bytes()), may_run, origin);
        said::acts(&format!("/tmp/{name}"), &look)
    };
    let said = |name: &str, head: &str| of(name, head, true, None);
    assert_eq!(
        said("a.sh", ""),
        "Shell script: open runs none. open --with an editor shows what is in it. Its path as a \
         command runs it: /tmp/a.sh"
    );
    // One that nobody may run yet is said to be from elsewhere, and no
    // command is named that would not work.
    assert_eq!(
        of("a.sh", "", false, Some(b"https://example.org/a.sh")),
        "Shell script: open runs none. It came from example.org. open --with an editor shows what \
         is in it."
    );
    assert!(said("it's $(id).dkv", "").contains(r"bundle install '/tmp/it'\''s $(id).dkv'"));
    assert!(said("setup.exe", "MZ").contains("does not run on Dukovo"));
    assert!(said("libz.so.1", "").contains("programs load it"));
    assert!(said("tool", "\x7fELF\x02\x01\x01\0").contains("open runs none"));
}

#[test]
fn what_nobody_sees_is_shown_and_is_in_no_link() {
    assert_eq!(said::shown("photo\u{202e}gpj.sh\n"), "photo?gpj.sh?");
    assert_eq!(said::shown("H\u{f6}lderlin.txt"), "H\u{f6}lderlin.txt");
    assert!(things::thing("https://example.org/\u{202e}gpj".as_ref()).is_err());
}

#[test]
fn what_is_no_file_is_not_waited_for() {
    assert!(look("/dev/null").unwrap_err().contains("no file"));
    assert!(look("/").is_err());
}
