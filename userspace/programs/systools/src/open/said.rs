// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What open(1) says of kinds, of apps and of what it does not open.

use std::fmt::Write;

use file_types::marks::Origin;
use file_types::{ANYTHING, Acts, Look, Opening};
use launchers::openers::{At, Opener, Openers, Step};
use manifest::unseen::{hides_characters, shown_as_is};

/// `text` as a terminal may show it, with a `?` for each character that
/// nobody would see, such as one that turns the text around.
pub(super) fn shown(text: &str) -> String {
    if hides_characters(text) { text.replace(|c| !shown_as_is(c), "?") } else { text.to_owned() }
}

/// What a person calls the kind of `openers`, with its name.
fn words(openers: &Openers) -> String {
    match openers.kind.as_str() {
        ANYTHING => "a file of a kind that nobody here knows".into(),
        scheme if !scheme.contains('/') => format!("{scheme}: links"),
        kind => format!("{} ({kind})", shown(&openers.words)),
    }
}

/// Why no app opens a file or link that is of the kind of `openers`.
pub(super) fn no_app(openers: &Openers) -> String {
    let words = words(openers);
    match openers.apps.as_slice() {
        [] => format!("no app here opens it: {words}"),
        apps => {
            let names: Vec<String> = apps.iter().map(named).collect();
            format!(
                "nothing is chosen to open it by itself: {words}. It opens with {}, by --with, or \
                 always once you choose that with --default",
                names.join(" or ")
            )
        }
    }
}

/// Why nothing in a terminal opens a file of the kind of `openers`.
pub(super) fn no_terminal_app(openers: &Openers) -> String {
    format!(
        "nothing that runs in a terminal opens it, and there is no desktop here: {}",
        words(openers)
    )
}

/// What the file at `path` is, which does something itself, where it came
/// from and what can be done with it.
pub(super) fn acts(path: &str, look: &Look<'_>) -> String {
    let words = look.kind.map_or("it", file_types::Kind::words);
    let acts = look.kind.and_then(file_types::Kind::acts);
    let is = match acts {
        Some(Acts::Program | Acts::Script) => "open runs none".into(),
        Some(Acts::Bundle) => format!("bundle install {} installs it", quoted(path)),
        Some(Acts::ForeignProgram) => "it does not run on Dukovo".into(),
        Some(Acts::Library) => "programs load it, and nothing opens it".into(),
        Some(Acts::Link) => "there is no address in it that could be opened".into(),
        Some(Acts::Launcher) | None => "nothing opens it".into(),
    };
    let mut said = format!("{words}: {is}.");
    if let Some(from) = look.origin.as_ref().map(from) {
        said = format!("{said} {from}");
    }
    if acts == Some(Acts::Script) {
        said += " open --with an editor shows what is in it.";
    }
    if look.may_run && matches!(acts, Some(Acts::Program | Acts::Script)) {
        said = format!("{said} Its path as a command runs it: {}", quoted(path));
    }
    said
}

/// `path` as a shell takes it for one word.
fn quoted(path: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+,@%:=".contains(c);
    if path.chars().all(is_plain) {
        path.to_owned()
    } else {
        format!("'{}'", shown(path).replace('\'', r"'\''"))
    }
}

/// An app's name, with how else it is called.
fn named(opener: &Opener) -> String {
    let name = shown(&opener.name);
    if name == opener.launcher { name } else { format!("{name} ({})", opener.launcher) }
}

/// What the file at `path` is, where it came from and what opens it.
pub(super) fn file(path: &str, look: &Look<'_>, openers: &Openers, at: At) -> String {
    let mut out = String::new();
    // What acts is said to be what it is, though apps have it as text.
    let kind = look.kind.filter(|kind| kind.acts().is_some());
    let is = kind.map_or_else(|| words(openers), |k| format!("{} ({})", k.words(), k.name()));
    let _ = writeln!(out, "{}: {is}", shown(path));
    if let Some(from) = look.origin.as_ref().map(from) {
        let _ = writeln!(out, "  {from}");
    }
    let does = match look.opening {
        Opening::App => return out + &apps(openers, at),
        Opening::Run => "It is shown for what it is, and runs only from there.",
        Opening::Said => "It is shown for what it is. Nothing here runs or opens it.",
        Opening::Install => "It shows the app in it, which can be installed.",
        Opening::Link => match &look.link {
            Some(link) => {
                let _ = writeln!(out, "  It is a link to {}", shown(link));
                return out;
            }
            None => "It is a link without an address.",
        },
    };
    let _ = writeln!(out, "  {does}");
    out + &others(&openers.apps)
}

/// Where a file with a mark came from.
fn from(origin: &Origin) -> String {
    let asks = if origin.asks_first() { "" } else { ", and was allowed" };
    match (&origin.host, &origin.app) {
        (Some(host), _) => format!("It came from {}{asks}.", shown(host)),
        (None, Some(app)) => format!("{} saved it{asks}.", shown(app)),
        (None, None) => format!("It came from another computer{asks}."),
    }
}

/// What opens the kind of `openers`.
pub(super) fn kind(openers: &Openers, at: At) -> String {
    format!("{}\n{}", words(openers), apps(openers, at))
}

/// The app that opens it by itself, why, and the others.
fn apps(openers: &Openers, at: At) -> String {
    let Some(first) = openers.first() else {
        let why = match (openers.apps.as_slice(), at) {
            ([], At::Desktop) => "No app here opens it.",
            ([], At::Console) => "Nothing that runs in a terminal opens it.",
            _ => "Nothing opens it by itself: open --default chooses.",
        };
        return format!("  {why}\n{}", others(&openers.apps));
    };
    let why = match first.step {
        Some(Step::Person) => "you chose it",
        Some(Step::Everyone) => "an administrator chose it for everyone",
        Some(Step::System) => "it is a program of Dukovo's",
        Some(Step::First) | None => "of the apps that open it, it was installed first",
    };
    format!("  Opens in {}: {why}.\n{}", named(first), others(&openers.apps[1..]))
}

fn others(apps: &[Opener]) -> String {
    let mut out = String::new();
    for app in apps {
        let how = if app.change { "" } else { ", to look at" };
        let place = if app.terminal { ", in a terminal" } else { "" };
        let _ = writeln!(out, "  Open with: {}{place}{how}", named(app));
    }
    out
}
