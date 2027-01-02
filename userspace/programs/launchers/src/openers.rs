// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which apps open a kind of files or links (ADR 0760), as bundled(8) says
//! it.
//!
//! [`request`] asks for one kind and [`all_request`] for every kind that
//! some app opens. The answer, which [`read`] reads, has a `kind` line for
//! each, and after it the `opener` lines of its apps, or an `as` line with a
//! kind before it that the same apps open: a thousand kinds are opened in a
//! dozen ways. `end` comes last. An `error` line says why there is no answer.
//!
//! [`choose_request`] makes an app the one that opens a kind, which bundled
//! has the person say yes to unless Settings or Atlas asks. It is answered
//! with an `ok` or an `error` line. [`ask`] sends both to bundled for a
//! program of the desktop.
//!
//! [`LINES`] asks for the lines that apps add to the menu of files
//! (ADR 1291), which [`read_lines`] reads: an answer of the same form, where
//! the `opener` lines of a kind are the lines that its files have, each by
//! its launcher and its way ([`ways`](crate::ways)). [`lines_request`] asks for
//! them in the languages that the person reads.

pub mod ask;

use std::io::{self, BufRead};
use std::sync::Arc;

use manifest::bundle::adds::is_entry_name;
use manifest::bundle::launchers::NAME_MAX;
use manifest::bundle::opens::{RELATED_MAX, TYPE_MAX, check_related, check_scheme, check_type};

use crate::ways::{self, check_way};
use crate::{LINE_MAX, bad, check_id, either, field, line, text};

/// What begins an item of [`Opener::related`] of a line of the menu of files
/// that is only there where a folder holds an entry: the entry's name
/// follows.
pub const HOLDS: &str = "holds:";

/// The names of entries one of which a folder must hold, itself or a folder
/// above it, for the line `opener` to be there; none for a line that is there
/// wherever the files of its kinds are.
pub fn holds(opener: &Opener) -> impl Iterator<Item = &str> {
    opener.related.iter().filter_map(|related| related.strip_prefix(HOLDS))
}

/// What begins the item of [`Opener::related`] of a line of the menu of files
/// that says whose it is: what people call the app follows.
pub const APP: &str = "app:";

/// What people call the app that added the line `opener` to the menu of files;
/// none for an app that opens files, which goes by its own name.
#[must_use]
pub fn app_of(opener: &Opener) -> Option<&str> {
    opener.related.iter().find_map(|related| related.strip_prefix(APP))
}

/// The request for the lines that apps add to the menu of files.
pub const LINES: &str = "file-lines";

/// The most languages of a [`lines_request`], and the most characters of one.
pub const LANGUAGES_MAX: usize = 8;
const LANGUAGE_MAX: usize = 35;

/// The most characters of what a kind is called.
const WORDS_MAX: usize = 80;

/// The most kinds of an answer: the system's list, and what apps bring.
const KINDS_MAX: usize = 1 << 13;

/// The most apps for one kind.
const OPENERS_MAX: usize = 1 << 10;

/// The most kinds of one [`choose_request`].
pub const CHOSEN_MAX: usize = 24;
const _: () = assert!((CHOSEN_MAX + 2) * (TYPE_MAX + 1) <= LINE_MAX);

/// The most characters of a key.
const KEY_MAX: usize = 100;

/// The most characters of a file's name.
const FILE_NAME_MAX: usize = 255;

/// Where a file is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// On a desktop, where an app that runs in a terminal opens a file only
    /// when the person chose it.
    Desktop,
    /// At a console with no desktop, which shows no other apps.
    Console,
}

impl At {
    fn word(self) -> &'static str {
        match self {
            At::Desktop => "desktop",
            At::Console => "console",
        }
    }

    /// The one its word names.
    #[must_use]
    pub fn from_word(word: &str) -> Option<At> {
        [At::Desktop, At::Console].into_iter().find(|at| at.word() == word)
    }
}

/// Why an app is the one that opens a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// The person chose it.
    Person,
    /// An administrator chose it for everyone.
    Everyone,
    /// It is the system's own.
    System,
    /// It was installed before the others that open the kind.
    First,
}

impl Step {
    const ALL: [Step; 4] = [Step::Person, Step::Everyone, Step::System, Step::First];

    fn word(self) -> &'static str {
        match self {
            Step::Person => "person",
            Step::Everyone => "everyone",
            Step::System => "system",
            Step::First => "first",
        }
    }
}

/// An app that opens a kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Opener {
    /// Its launcher, `BUNDLE/LAUNCHER`, and a bare word for a program of
    /// the system's, which alone runs outside a sandbox.
    pub launcher: String,
    /// The key that signed its bundle, as `run-of` says it: another
    /// publisher's app of the same ID is another app. None for a program of
    /// the system's.
    pub key: Option<String>,
    /// What people call it.
    pub name: String,
    /// Whether it changes such files, or only shows them.
    pub change: bool,
    /// Whether it runs in a terminal window.
    pub terminal: bool,
    /// Why it is the one that opens the kind by itself. At most one of a
    /// kind has it, the first.
    pub step: Option<Step>,
    /// What goes along with a file it is handed, if it is there: `NAME.srt`
    /// for the one beside it with that ending, `.` for its folder.
    pub related: Vec<String>,
}

/// The apps that open a kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Openers {
    /// The kind, a media type or the scheme of a link. It is another than
    /// was asked for if an app brings the kind that a name's ending tells.
    pub kind: String,
    /// What a person calls such a file; empty for links and for a kind that
    /// nobody knows.
    pub words: String,
    /// The apps: the one that opens it by itself, then those that name the
    /// kind, then those that name one it is a kind of. Kinds that the same
    /// apps open share them.
    pub apps: Arc<[Opener]>,
}

impl Openers {
    /// The app that opens it by itself, if one does.
    #[must_use]
    pub fn first(&self) -> Option<&Opener> {
        self.apps.first().filter(|app| app.step.is_some())
    }
}

/// The request for the apps that open `kind`, a media type or the scheme
/// of a link, with its newline. `name` is the file's name, by which it may
/// be of a kind that an app brings and the system's list has not.
#[must_use]
pub fn request(kind: &str, name: Option<&str>, at: At) -> String {
    let name = name.map_or_else(String::new, |name| field(name, FILE_NAME_MAX));
    format!("openers\t{}\t{kind}\t{name}\n", at.word())
}

/// The request for every kind that some app opens, with its newline.
#[must_use]
pub fn all_request(at: At) -> String {
    format!("openers\t{}\n", at.word())
}

/// The request for the lines that apps add to the menu of files, called as in
/// the first of `languages` that has each, with its newline. The language that
/// the person likes best comes first. What is no language is left out, and so
/// is what comes after [`LANGUAGES_MAX`].
#[must_use]
pub fn lines_request(languages: &[&str]) -> String {
    let known = languages.iter().filter(|language| check_language(language).is_ok());
    let known = known.take(LANGUAGES_MAX).fold(LINES.to_owned(), |line, tag| line + "\t" + tag);
    known + "\n"
}

/// Checks that `tag` has the form of a language's, such as `de` or `pt-BR`.
///
/// # Errors
///
/// When it has not.
pub fn check_language(tag: &str) -> Result<(), String> {
    let is_part = |part: &str| {
        (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    if tag.len() <= LANGUAGE_MAX && tag.split('-').all(is_part) {
        Ok(())
    } else {
        Err("a language is a tag such as de or pt-BR".into())
    }
}

/// The request that has the app `launcher` open `kinds` by itself, or with
/// none takes back what was chosen for them, for `everyone` or the person
/// who asks, with its newline. There are at most [`CHOSEN_MAX`].
#[must_use]
pub fn choose_request(kinds: &[impl AsRef<str>], launcher: Option<&str>, everyone: bool) -> String {
    let whose = if everyone { "everyone" } else { "me" };
    let mut request = launcher.map_or_else(
        || format!("unchoose\t{whose}"),
        |launcher| format!("choose\t{whose}\t{launcher}"),
    );
    for kind in kinds {
        request.push('\t');
        request += kind.as_ref();
    }
    request + "\n"
}

/// Checks a kind: a media type or the scheme of a link.
///
/// # Errors
///
/// When it is neither, saying what is wrong.
pub fn check_kind(kind: &str) -> Result<(), String> {
    if kind.contains('/') { check_type(kind) } else { check_scheme(kind) }
}

/// The answer's lines for `kinds`, and `end`.
#[must_use]
pub fn write(kinds: &[Openers]) -> Vec<u8> {
    let mut out = String::new();
    // Those whose apps were written, each with others than the rest.
    let mut written: Vec<&Openers> = Vec::new();
    for kind in kinds {
        out += &format!("kind\t{}\t{}\n", kind.kind, field(&kind.words, WORDS_MAX));
        if let Some(same) = written.iter().find(|before| before.apps == kind.apps) {
            out += &format!("as\t{}\n", same.kind);
            continue;
        }
        if !kind.apps.is_empty() {
            written.push(kind);
        }
        for app in &*kind.apps {
            let fields = [
                "opener",
                &app.launcher,
                app.key.as_deref().unwrap_or("-"),
                if app.change { "edit" } else { "view" },
                if app.terminal { "terminal" } else { "window" },
                app.step.map_or("-", Step::word),
                &field(&app.name, NAME_MAX),
            ];
            out += &fields.join("\t");
            for related in &app.related {
                out.push('\t');
                match related.strip_prefix(APP) {
                    Some(name) => out += &format!("{APP}{}", field(name, NAME_MAX)),
                    None => out += related,
                }
            }
            out.push('\n');
        }
    }
    out += "end\n";
    out.into_bytes()
}

/// Reads an answer from `input`. It passes over `changed`, which bundled
/// says between the answers of a connection that speaks for an account.
///
/// # Errors
///
/// When `input` fails or ends, when the answer is an `error` line, with what
/// it says, and when a line is not of an answer.
pub fn read(input: &mut impl BufRead) -> io::Result<Vec<Openers>> {
    read_with(input, check_id)
}

/// Reads the answer to a [`lines_request`] from `input`: for each kind of files that
/// some app has a line for, those lines, each as an [`Opener`] that is called
/// as the line and whose launcher ends in the line's way.
///
/// # Errors
///
/// As [`read`].
pub fn read_lines(input: &mut impl BufRead) -> io::Result<Vec<Openers>> {
    read_with(input, |id| {
        let (launcher, way) = ways::split(id);
        check_id(launcher)?;
        way.map_or_else(|| Err("a line of the menu of files without its way".into()), check_way)
    })
}

/// Reads an answer whose launchers `check` takes.
fn read_with(
    input: &mut impl BufRead,
    check: impl Fn(&str) -> Result<(), String>,
) -> io::Result<Vec<Openers>> {
    let mut kinds: Vec<Openers> = Vec::new();
    // The apps of the last kind, until all are there, and the places of the
    // kinds that came with apps of their own.
    let (mut apps, mut own) = (Vec::new(), Vec::new());
    while let Some(line) = line(input)? {
        if let Some(why) = line.strip_prefix("error ") {
            return Err(io::Error::other(field(why, LINE_MAX)));
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if !apps.is_empty() && matches!(fields[0], "kind" | "end") {
            let (last, before) = kinds.split_last_mut().ok_or_else(|| bad("an app of no kind"))?;
            // An `as` line names one of these, and could mean either of two.
            if own.iter().any(|at: &usize| before[*at].kind == last.kind) {
                return Err(bad("a kind that comes with apps of its own twice"));
            }
            last.apps = std::mem::take(&mut apps).into();
            own.push(before.len());
        }
        match fields.as_slice() {
            ["changed"] => {}
            ["end"] => return Ok(kinds),
            ["kind", kind, words] if kinds.len() < KINDS_MAX => {
                if kind.len() > TYPE_MAX {
                    return Err(bad("a kind with too long a name"));
                }
                check_kind(kind).map_err(bad)?;
                let words = text(words, WORDS_MAX)?;
                kinds.push(Openers { kind: (*kind).into(), words, apps: Arc::default() });
            }
            ["as", before] if apps.is_empty() => {
                let same = own.iter().map(|at| &kinds[*at]).find(|kind| kind.kind == *before);
                let same = same.ok_or_else(|| bad("the apps of a kind that has none"))?;
                let same = Arc::clone(&same.apps);
                let last = kinds.last_mut().filter(|kind| kind.apps.is_empty());
                last.ok_or_else(|| bad("the apps of no kind"))?.apps = same;
            }
            ["opener", rest @ ..]
                if kinds.last().is_some_and(|kind| kind.apps.is_empty())
                    && apps.len() < OPENERS_MAX =>
            {
                apps.push(opener(rest, &check)?);
            }
            _ => return Err(bad("a line that is not of the apps that open a kind")),
        }
    }
    Err(io::Error::new(io::ErrorKind::UnexpectedEof, "bundled went away as it answered"))
}

/// The app that the fields after `opener` say.
fn opener(fields: &[&str], check: &impl Fn(&str) -> Result<(), String>) -> io::Result<Opener> {
    let [launcher, key, role, place, step, name, related @ ..] = fields else {
        return Err(bad("an opener line with too few fields"));
    };
    check(launcher).map_err(bad)?;
    let key = if *key == "-" { None } else { Some(text(key, KEY_MAX)?) };
    if key.is_some() != launcher.contains('/') || key.as_deref() == Some("") {
        return Err(bad("a bundle's app has a key, and no other"));
    }
    let (apps, others): (Vec<&str>, Vec<&str>) =
        related.iter().partition(|name| name.starts_with(APP));
    if others.len() > RELATED_MAX || apps.len() > 1 {
        return Err(bad("an app with too many related files"));
    }
    for app in apps {
        text(&app[APP.len()..], NAME_MAX)?;
    }
    for name in others {
        if !name.strip_prefix(HOLDS).is_some_and(is_entry_name) {
            check_related(name).map_err(bad)?;
        }
    }
    let step = match *step {
        "-" => None,
        word => Some(
            Step::ALL
                .into_iter()
                .find(|step| step.word() == word)
                .ok_or_else(|| bad("an app that opens a kind for no known reason"))?,
        ),
    };
    Ok(Opener {
        launcher: (*launcher).into(),
        key,
        name: text(name, NAME_MAX)?,
        change: either(role, "edit", "view")?,
        terminal: either(place, "terminal", "window")?,
        step,
        related: related.iter().map(|name| (*name).to_owned()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_menu_of_files_has_its_way_and_an_app_that_opens_files_has_none() {
        let of = |launcher: &str| {
            let app = Opener { launcher: launcher.into(), step: None, ..player() };
            let kind = "text/plain".to_owned();
            write(&[Openers { kind, words: String::new(), apps: [app].into() }])
        };
        let line = of("org.example.player/main@file-count");
        assert_eq!(read_lines(&mut &line[..]).unwrap()[0].apps.len(), 1);
        assert!(read(&mut &line[..]).is_err());
        for wrong in
            ["org.example.player/main", "a/b/c@file-x", "org.example.player/main@file-../x"]
        {
            assert!(read_lines(&mut &of(wrong)[..]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_line_of_the_menu_of_files_says_whose_it_is_once_and_in_plain_letters() {
        let of = |related: &[&str]| {
            let related = related.iter().map(|&item| item.to_owned()).collect();
            let launcher = "org.example.player/main@file-count".into();
            let app = Opener { launcher, step: None, related, ..player() };
            let kind = "text/plain".to_owned();
            write(&[Openers { kind, words: String::new(), apps: [app].into() }])
        };
        let full = ["holds:.git"; RELATED_MAX];
        let read = read_lines(&mut &of(&[&full[..], &["app:Play\ter: Two"]].concat())[..]);
        let line = &read.unwrap()[0].apps[0];
        assert_eq!(app_of(line), Some("Player: Two"), "a tab would begin another field");
        assert_eq!(holds(line).count(), RELATED_MAX);
        assert_eq!(app_of(&player()), None);
        for wrong in [&["app:Player", "app:Other"][..], &["app:Play\u{1b}er"]] {
            let lines = String::from_utf8(of(&["app:-"])).unwrap();
            let lines = lines.replace("app:-", &wrong.join("\t"));
            assert!(read_lines(&mut lines.as_bytes()).is_err(), "{wrong:?}");
        }
    }

    fn player() -> Opener {
        Opener {
            launcher: "org.example.player/main".into(),
            key: Some("RWQkey".into()),
            name: "Player".into(),
            change: false,
            terminal: false,
            step: Some(Step::First),
            related: vec!["NAME.srt".into(), ".".into()],
        }
    }

    fn nano() -> Opener {
        Opener {
            launcher: "nano".into(),
            key: None,
            name: "nano".into(),
            change: true,
            terminal: true,
            step: None,
            related: Vec::new(),
        }
    }

    fn openers(kind: &str, words: &str, apps: Vec<Opener>) -> Openers {
        Openers { kind: kind.into(), words: words.into(), apps: apps.into() }
    }

    #[test]
    fn an_answer_reads_as_it_was_written() {
        let kinds = [
            openers("video/mp4", "MP4 video", vec![player(), nano()]),
            openers("application/x-odd", "Odd file", Vec::new()),
            openers("https", "", vec![Opener { step: Some(Step::Person), ..player() }]),
        ];
        let bytes = [b"changed\n".to_vec(), write(&kinds)].concat();
        let read_back = read(&mut bytes.as_slice()).unwrap();
        assert_eq!(read_back, kinds);
        assert_eq!(read_back[0].first(), Some(&player()));
        assert_eq!(read_back[1].first(), None);
        assert_eq!(openers("text/plain", "", vec![nano()]).first(), None, "none by itself");
        assert_eq!(read(&mut write(&[]).as_slice()).unwrap(), []);
    }

    #[test]
    fn the_apps_that_open_many_kinds_are_said_and_kept_once() {
        let kinds = [
            openers("video/mp4", "MP4 video", vec![player(), nano()]),
            openers("text/plain", "Text", vec![nano()]),
            openers("video/webm", "WebM video", vec![player(), nano()]),
            openers("application/x-odd", "Odd file", Vec::new()),
            openers("text/x-rust", "Rust source", vec![nano()]),
        ];
        let lines = String::from_utf8(write(&kinds)).unwrap();
        assert_eq!(lines.matches("opener\t").count(), 3, "{lines}");
        assert!(lines.contains("kind\tvideo/webm\tWebM video\nas\tvideo/mp4\n"), "{lines}");
        let read_back = read(&mut lines.as_bytes()).unwrap();
        assert_eq!(read_back, kinds);
        assert!(Arc::ptr_eq(&read_back[0].apps, &read_back[2].apps));
        for bad in [
            lines.replace("as\tvideo/mp4", "as\tvideo/ogg"),
            lines.replace("as\tvideo/mp4", "as\tapplication/x-odd"),
            lines.replace("as\tvideo/mp4", "as\tvideo/mp4\nas\ttext/plain"),
            format!("as\tvideo/mp4\n{lines}"),
        ] {
            assert!(read(&mut bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn lines_that_are_not_of_an_answer_are_refused() {
        let good = String::from_utf8(write(&[openers("video/mp4", "MP4", vec![player()])]));
        let good = good.unwrap();
        let bad = [
            String::new(),
            good.replace("end\n", ""),
            good.replace("kind\tvideo/mp4\tMP4\n", ""),
            good.replace("video/mp4", "video/"),
            good.replace("video/mp4", "file"),
            good.replace("video/mp4", &format!("video/{}", "x".repeat(TYPE_MAX))),
            good.replace("\tview\t", "\topen\t"),
            good.replace("\twindow\t", "\tscreen\t"),
            good.replace("\tfirst\t", "\tlast\t"),
            good.replace("org.example.player/main", "Player"),
            good.replace("RWQkey", "-"),
            good.replace("RWQkey", ""),
            good.replace("org.example.player/main", "player"),
            good.replace("NAME.srt", "../secret"),
            good.replace("NAME.srt", &["."; RELATED_MAX + 1].join("\t")),
            good.replace("Player", "Play\u{1b}er"),
            format!("nonsense\n{good}"),
            good.replace("end\n", &good.replace("Player", "Other")),
        ];
        for text in bad {
            assert!(read(&mut text.as_bytes()).is_err(), "{text:?}");
        }
    }

    #[test]
    fn an_error_line_says_why_there_is_no_answer() {
        let why = read(&mut b"error there is no kind a/b\n".as_slice()).unwrap_err();
        assert_eq!(why.to_string(), "there is no kind a/b");
    }

    #[test]
    fn each_request_is_one_line() {
        let asked = [
            request("text/plain", Some("sea\n.odd"), At::Desktop),
            request("mailto", None, At::Console),
            all_request(At::Desktop),
            choose_request(&["text/plain", "text/csv"], Some("nano"), false),
            choose_request(&["https"], None, true),
        ];
        let lines = [
            "openers\tdesktop\ttext/plain\tsea.odd\n",
            "openers\tconsole\tmailto\t\n",
            "openers\tdesktop\n",
            "choose\tme\tnano\ttext/plain\ttext/csv\n",
            "unchoose\teveryone\thttps\n",
        ];
        assert_eq!(asked, lines);
        assert_eq!(At::from_word("console"), Some(At::Console));
        assert_eq!(At::from_word("screen"), None);
    }
}
