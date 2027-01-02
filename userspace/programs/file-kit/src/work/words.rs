// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas, the desktop and a notice say of work on files: what it does,
//! how it is, how it ended, what is in its way, and what can be undone.
//!
//! What was done is only said once it is, and with its number: "212 of 214
//! copied. 2 could not be read".

use std::io;

use dukui::format;
use dukui::{Text, t};
use file_work::allow::Refused;
use file_work::apps as hands;
use file_work::archive::Trouble;
use file_work::ask::{Doing, End, Refusal, Row, State};
use file_work::places::Keeper;
use file_work::plan::Act;
use file_work::said::{Checked, How, Limits, NotKept, Why};
use file_work::split;

use super::Failure;
use crate::places::Places;

/// Time left is said in these steps at the least: a guess to the second
/// jumps about.
const LEAST_LEFT: u64 = 5;

/// The name of the first item, as it may be shown.
fn first(doing: &Doing) -> String {
    let name = file_work::split(&doing.first).map_or(&*doing.first, |(_, name)| name);
    format::file_name(name).into_owned()
}

/// The words of the folder `path`; those of the main disk for none.
fn folder(path: Option<&String>, places: &Places) -> Text {
    places.words(path.map_or("/", |path| path))
}

/// What a job does, as its row says it: "Copying 14 items from Pictures to
/// SANDISK", "Copying film.mkv to SANDISK".
#[must_use]
pub fn doing(row: &Row, places: &Places) -> Text {
    for_client(&row.doing, under_way(row, places))
}

/// `what`, with the name of the AI client that it is done for: "Moving a.txt
/// to Letters (Helper)".
fn for_client(doing: &Doing, what: Text) -> Text {
    match &doing.client {
        Some(client) => {
            t!("file-kit-for-client", what = what, client = format::file_name(client).into_owned())
        }
        None => what,
    }
}

fn under_way(row: &Row, places: &Places) -> Text {
    let doing = &row.doing;
    let (count, name) = (doing.count, first(doing));
    if row.back {
        return t!("file-kit-doing-back", what = undone(doing));
    }
    let to = folder(doing.to.as_ref(), places);
    match (&doing.act, &doing.from) {
        (Act::Copy, Some(from)) => {
            let from = places.words(from);
            t!("file-kit-doing-copy-from", count = count, name = name, from = from, to = to)
        }
        (Act::Copy, None) => t!("file-kit-doing-copy", count = count, name = name, to = to),
        (Act::Move, Some(from)) => {
            let from = places.words(from);
            t!("file-kit-doing-move-from", count = count, name = name, from = from, to = to)
        }
        (Act::Move, None) => t!("file-kit-doing-move", count = count, name = name, to = to),
        (Act::Link, _) => t!("file-kit-doing-link", count = count, name = name, to = to),
        (Act::Point(_), _) => t!("file-kit-doing-point", count = count, name = name),
        (Act::Rename, _) => t!("file-kit-doing-rename", count = count, name = name),
        (Act::Trash, _) => t!("file-kit-doing-trash", count = count, name = name),
        (Act::PutBack, _) => t!("file-kit-doing-put-back", count = count, name = name),
        (Act::Delete, _) => t!("file-kit-doing-delete", count = count, name = name),
        (Act::MakeFolder, _) => t!("file-kit-doing-make-folder", count = count, name = name),
        (Act::MakeFile, _) => t!("file-kit-doing-make-file", count = count, name = name),
        (Act::Rights(_), _) => t!("file-kit-doing-rights", count = count, name = name),
        (Act::Share(_), _) => t!("file-kit-doing-share", name = name),
        (Act::Pack(_), _) => t!("file-kit-doing-pack", count = count, name = name, to = to),
        (Act::Unpack(_), _) => t!("file-kit-doing-unpack", count = count, name = name, to = to),
        (Act::Empty, _) => t!("file-kit-doing-empty"),
        (Act::Undo, _) => t!("file-kit-doing-undo"),
        (Act::Look, _) => t!("file-kit-doing-look", name = name),
    }
}

/// What was done, as a thing: "copying 3 items", for what is undone.
fn undone(doing: &Doing) -> Text {
    let (count, name) = (doing.count, first(doing));
    match doing.act {
        Act::Copy => t!("file-kit-act-copy", count = count, name = name),
        Act::Move => t!("file-kit-act-move", count = count, name = name),
        Act::Link => t!("file-kit-act-link", count = count, name = name),
        Act::Point(_) => t!("file-kit-act-point", count = count, name = name),
        Act::Rename => t!("file-kit-act-rename", count = count, name = name),
        Act::Trash => t!("file-kit-act-trash", count = count, name = name),
        Act::PutBack => t!("file-kit-act-put-back", count = count, name = name),
        Act::Delete => t!("file-kit-act-delete", count = count, name = name),
        Act::MakeFolder => t!("file-kit-act-make-folder", name = name),
        Act::MakeFile => t!("file-kit-act-make-file", name = name),
        Act::Rights(_) => t!("file-kit-act-rights", count = count, name = name),
        Act::Share(_) => t!("file-kit-act-share", name = name),
        Act::Pack(_) => t!("file-kit-act-pack", count = count, name = name),
        Act::Unpack(_) => t!("file-kit-act-unpack", count = count, name = name),
        Act::Empty | Act::Undo | Act::Look => t!("file-kit-act-last"),
    }
}

/// The line of a menu that undoes it: "Undo moving 3 items".
#[must_use]
pub fn undo(doing: &Doing) -> Text {
    for_client(doing, t!("file-kit-undo", what = undone(doing)))
}

/// The line of a menu that does it again: "Redo moving 3 items".
#[must_use]
pub fn redo(doing: &Doing) -> Text {
    for_client(doing, t!("file-kit-redo", what = undone(doing)))
}

/// What the bar at the bottom of a window says once something was done:
/// "3 items moved to the Trash". Its button undoes it.
#[must_use]
pub fn done(doing: &Doing, places: &Places) -> Text {
    let (count, name) = (doing.count, first(doing));
    let to = folder(doing.to.as_ref(), places);
    match doing.act {
        Act::Copy => t!("file-kit-done-copy", count = count, name = name, to = to),
        Act::Move => t!("file-kit-done-move", count = count, name = name, to = to),
        Act::Link => t!("file-kit-done-link", count = count, name = name, to = to),
        Act::Point(_) => t!("file-kit-done-point", count = count, name = name),
        Act::Rename => t!("file-kit-done-rename", count = count, name = name),
        Act::Trash => t!("file-kit-done-trash", count = count, name = name),
        Act::PutBack => t!("file-kit-done-put-back", count = count, name = name),
        Act::Delete => t!("file-kit-done-delete", count = count, name = name),
        Act::MakeFolder | Act::MakeFile => t!("file-kit-done-make", count = count, name = name),
        Act::Rights(_) => t!("file-kit-done-rights", count = count, name = name),
        Act::Share(_) => t!("file-kit-done-share", name = name),
        Act::Pack(_) => t!("file-kit-done-pack", count = count, name = name, to = to),
        Act::Unpack(_) => t!("file-kit-done-unpack", count = count, name = name, to = to),
        Act::Empty => t!("file-kit-done-empty"),
        Act::Undo | Act::Look => t!("file-kit-done-undo"),
    }
}

/// How long a job still takes: "About 20 seconds left". It is rounded, and
/// never under five seconds.
#[must_use]
pub fn time_left(seconds: u64) -> Text {
    match seconds {
        0..=LEAST_LEFT => t!("file-kit-left-few"),
        6..=55 => t!("file-kit-left-seconds", count = seconds.next_multiple_of(5)),
        56..=3_570 => t!("file-kit-left-minutes", count = seconds.div_ceil(60)),
        _ => t!("file-kit-left-hours", count = (seconds + 1_800) / 3_600),
    }
}

/// How a job is, under what it does: "About 20 seconds left", "Waits for the
/// one above", "SANDISK is full. Free some room and go on".
#[must_use]
pub fn state(row: &Row, places: &Places) -> Text {
    match &row.state {
        State::Waiting => t!("file-kit-state-waiting"),
        State::Running => match row.progress.as_ref().and_then(|progress| progress.left_s) {
            Some(seconds) => time_left(seconds),
            None => t!("file-kit-state-running"),
        },
        State::Stopping => t!("file-kit-state-stopping"),
        State::Paused => t!("file-kit-state-paused"),
        State::Before(_) => t!("file-kit-state-before"),
        State::Clashes(count) => t!("file-kit-state-clashes", count = *count),
        State::Held { why, path, by_itself } => held(why, path, *by_itself, places),
        State::Locked { wrong: false, .. } => t!("file-kit-state-locked"),
        State::Locked { wrong: true, .. } => t!("file-kit-state-locked-wrong"),
        State::Asking => t!("file-kit-state-asking"),
        State::Ended(end) => row_ended(row, end, places),
        State::CutOff => cut_off(row, places),
    }
}

/// What holds a job, and what lets it go on.
fn held(why: &Why, path: &str, by_itself: bool, places: &Places) -> Text {
    let drive = places.drive_words(path);
    match why {
        Why::Full => t!("file-kit-held-full", drive = drive),
        Why::DriveGone => t!("file-kit-held-drive-gone", drive = drive),
        Why::ServerGone if by_itself => t!("file-kit-held-server-again", drive = drive),
        Why::ServerGone => t!("file-kit-held-server-gone", drive = drive),
        Why::Denied => t!("file-kit-held-denied"),
        Why::ReadOnly => t!("file-kit-held-read-only", drive = drive),
        Why::Archive(Trouble::Swells) => t!("file-kit-held-swells"),
        why => t!("file-kit-held-other", why = self::why(why)),
    }
}

/// How the job of `row` ended: as [`ended`] says it, or "Undone: copying 14
/// items".
#[must_use]
pub fn row_ended(row: &Row, end: &End, places: &Places) -> Text {
    let is_whole = end.ended.how == How::Done && end.ended.left == 0 && end.ended.stayed == 0;
    match row.back {
        true if is_whole => t!("file-kit-ended-back", what = undone(&row.doing)),
        true => {
            let doing = Doing { act: Act::Undo, ..row.doing.clone() };
            ended(&doing, end, places)
        }
        false => ended(&row.doing, end, places),
    }
}

/// How a job ended: "14 items copied to SANDISK", "212 of 214 copied. 2
/// could not be read", "12 of 14 copied. 2 were there already".
#[must_use]
pub fn ended(doing: &Doing, end: &End, places: &Places) -> Text {
    let how = &end.ended;
    if how.how == How::Stopped {
        return t!("file-kit-ended-stopped", done = how.done, of = how.of);
    }
    if how.left == 0 && how.stayed == 0 {
        // An archive may have got another name than was asked for.
        let done = match (&doing.act, &end.made[..]) {
            (Act::Pack(_), [made]) => {
                self::done(&Doing { to: Some(made.clone()), ..doing.clone() }, places)
            }
            _ => self::done(doing, places),
        };
        return match how.checked {
            Checked::No => done,
            Checked::Some(count) => {
                t!("file-kit-ended-some-checked", done = done, count = count)
            }
            Checked::All => t!("file-kit-ended-checked", done = done),
        };
    }
    let there = || t!("file-kit-were-there", count = how.stayed);
    let left = match (how.left, how.stayed) {
        (0, _) => there(),
        (_, 0) => left_out(end),
        _ => t!("file-kit-left-and-there", left = left_out(end), there = there()),
    };
    // What stayed was gone through like the rest, and is not done.
    let (done, of) = (how.done.saturating_sub(how.stayed), how.of);
    match doing.act {
        Act::Copy => t!("file-kit-ended-some-copied", done = done, of = of, left = left),
        Act::Move => t!("file-kit-ended-some-moved", done = done, of = of, left = left),
        Act::Trash | Act::Delete | Act::Empty => {
            t!("file-kit-ended-some-deleted", done = done, of = of, left = left)
        }
        Act::Pack(_) => t!("file-kit-ended-some-packed", done = done, of = of, left = left),
        Act::Unpack(_) => t!("file-kit-ended-some-unpacked", done = done, of = of, left = left),
        _ => t!("file-kit-ended-some-done", done = done, of = of, left = left),
    }
}

/// What was left out, with the reason if it is one for all: "2 could not be
/// read".
fn left_out(end: &End) -> Text {
    let count = end.ended.left;
    let first = end.left.first().map(|left| &left.why);
    let one = first.filter(|&first| end.left.iter().all(|left| left.why == *first));
    match one {
        Some(Why::Unreadable) => t!("file-kit-left-out-unreadable", count = count),
        Some(Why::Denied) => t!("file-kit-left-out-denied", count = count),
        Some(Why::Missing) => t!("file-kit-left-out-missing", count = count),
        Some(Why::Changed) => t!("file-kit-left-out-changed", count = count),
        Some(Why::InUse) => t!("file-kit-left-out-in-use", count = count),
        _ => t!("file-kit-left-out", count = count),
    }
}

/// The same where the person sees what became of the files and only wants to
/// know what can be undone. None for a file with another name, which it shows
/// itself, unless that makes it another kind.
#[must_use]
pub fn ended_here(doing: &Doing, end: &End, places: &Places) -> Option<Text> {
    match (&doing.act, &doing.to) {
        (Act::Rename, Some(to)) if doing.count == 1 => changed_ending(&doing.first, to),
        _ => Some(ended(doing, end, places)),
    }
}

/// That docd ended before the work did.
#[must_use]
pub fn lost() -> Text {
    t!("file-kit-work-lost")
}

/// What to say when a file called `from` is at `to` now, with another
/// ending.
fn changed_ending(from: &str, to: &str) -> Option<Text> {
    let ending = |path: &str| {
        let name = split(path).map_or(path, |(_, name)| name);
        let at = name.rfind('.').filter(|&at| at > 0)?;
        Some(name[at..].to_owned())
    };
    match (ending(from), ending(to)) {
        (Some(from), Some(to)) if from != to => {
            Some(t!("file-kit-ending-changed", from = from, to = to))
        }
        (Some(from), None) => Some(t!("file-kit-ending-gone", ending = from)),
        _ => None,
    }
}

/// What the drive of `to` could not keep of the files that were copied to
/// it, for the details of the job: "SANDISK does not keep who may use a
/// file".
#[must_use]
pub fn not_kept(what: NotKept, to: &str, places: &Places) -> Text {
    let drive = places.drive_words(to);
    match what {
        NotKept::Times => t!("file-kit-not-kept-times", drive = drive),
        NotKept::Rights => t!("file-kit-not-kept-rights", drive = drive),
        NotKept::Notes => t!("file-kit-not-kept-notes", drive = drive),
        NotKept::Names => t!("file-kit-not-kept-names"),
    }
}

/// What a notice says of a job that a crash or a power cut ended: "Copying
/// 214 items to SANDISK was cut off after 120".
#[must_use]
pub fn cut_off(row: &Row, places: &Places) -> Text {
    let done = row.progress.as_ref().map_or(0, |progress| progress.done);
    t!("file-kit-cut-off", what = doing(row, places), done = done)
}

/// What the system said when something could not be read, in words.
#[must_use]
pub fn error(error: &io::Error) -> Text {
    why(&file_job::why::why(error))
}

/// Why one file was left out, as its row in the list says it.
#[must_use]
pub fn why(why: &Why) -> Text {
    match why {
        Why::Denied => t!("file-kit-why-denied"),
        Why::Missing => t!("file-kit-why-missing"),
        Why::Unreadable => t!("file-kit-why-unreadable"),
        Why::Full => t!("file-kit-why-full"),
        Why::ReadOnly => t!("file-kit-why-read-only"),
        Why::Name => t!("file-kit-why-name"),
        Why::Unnamed => t!("file-kit-why-unnamed"),
        Why::TooLarge => t!("file-kit-why-too-large"),
        Why::InUse => t!("file-kit-why-in-use"),
        Why::Changed => t!("file-kit-why-changed"),
        Why::Taken => t!("file-kit-why-taken"),
        Why::Special => t!("file-kit-why-special"),
        Why::OtherDrive => t!("file-kit-why-other-drive"),
        Why::IntoItself => t!("file-kit-why-into-itself"),
        Why::NoLinks => t!("file-kit-why-no-links"),
        Why::NoTrash => t!("file-kit-why-no-trash"),
        Why::TooDeep => t!("file-kit-why-too-deep"),
        Why::Differs => t!("file-kit-why-differs"),
        Why::DriveGone => t!("file-kit-why-drive-gone"),
        Why::ServerGone => t!("file-kit-why-server-gone"),
        Why::Kept(keeper) => kept(*keeper),
        Why::Archive(trouble) => archive(*trouble),
        Why::NotBack => t!("file-kit-why-not-back"),
        Why::Other(words) => t!("file-kit-why-other", words = words.clone()),
    }
}

/// What is wrong with an archive, or with what is in it.
fn archive(trouble: Trouble) -> Text {
    match trouble {
        Trouble::Damaged => t!("file-kit-archive-damaged"),
        Trouble::Locked => t!("file-kit-archive-locked"),
        Trouble::Method => t!("file-kit-archive-method"),
        Trouble::Outside => t!("file-kit-archive-outside"),
        Trouble::Swells => t!("file-kit-archive-swells"),
        Trouble::TooMany => t!("file-kit-archive-too-many"),
    }
}

/// Why docd did not do what was asked.
#[must_use]
pub fn refused(failure: &Failure, places: &Places) -> Text {
    let refusal = match failure {
        Failure::NoService => return t!("file-kit-refused-no-service"),
        Failure::Refused(refusal) => refusal,
        Failure::App(refused) => return not_handed(refused),
    };
    match refusal {
        Refusal::Kept(path) => match file_work::places::keeper(path, places.home()) {
            Some(keeper) => kept(keeper),
            // It is the folder it was to go to that somebody looks after.
            None => t!("file-kit-kept-system"),
        },
        Refusal::Handed(_) => t!("file-kit-refused-handed"),
        Refusal::NotLast => t!("file-kit-refused-not-last"),
        Refusal::NotAllowed(refused) => not_allowed(refused),
        Refusal::NoJob => t!("file-kit-refused-no-job"),
        Refusal::TooLong | Refusal::TooMany => t!("file-kit-refused-too-much"),
        Refusal::Words => t!("file-kit-refused-unclear"),
    }
}

/// Why files were not handed to an app.
fn not_handed(refused: &hands::Refused) -> Text {
    match refused {
        hands::Refused::NoApp => t!("file-kit-refused-no-app"),
        hands::Refused::Busy => t!("file-kit-refused-chooser-open"),
        hands::Refused::TooMany => t!("file-kit-refused-too-much"),
        hands::Refused::InPlace(why) => not_in_place(*why),
        hands::Refused::StillRuns => t!("file-kit-refused-still-runs"),
        hands::Refused::Failed(failed) => why(failed),
        // The app is started again, and so is what the person asked for.
        hands::Refused::Unknown
        | hands::Refused::NotAllowed
        | hands::Refused::NotYours
        | hands::Refused::NoTicket
        | hands::Refused::NotKept(_)
        | hands::Refused::NoDesktop => t!("file-kit-refused-unclear"),
    }
}

/// Why an app does not work in a folder that was chosen for it.
#[must_use]
pub fn not_in_place(why: hands::NotInPlace) -> Text {
    use hands::NotInPlace;

    match why {
        NotInPlace::Home => t!("file-kit-in-place-home"),
        NotInPlace::Keys => t!("file-kit-in-place-keys"),
        NotInPlace::System => t!("file-kit-in-place-system"),
        NotInPlace::Link => t!("file-kit-in-place-link"),
        NotInPlace::Drive => t!("file-kit-in-place-drive"),
        NotInPlace::Hidden => t!("file-kit-in-place-hidden"),
        NotInPlace::OtherName => t!("file-kit-in-place-other-name"),
        NotInPlace::TooLarge => t!("file-kit-in-place-too-large"),
        NotInPlace::ToRead => t!("file-kit-in-place-to-read"),
        NotInPlace::Around => t!("file-kit-in-place-around"),
        NotInPlace::Moved => t!("file-kit-in-place-moved"),
        NotInPlace::TooMany => t!("file-kit-in-place-too-many"),
        NotInPlace::AtTerminal => t!("file-kit-in-place-at-terminal"),
        NotInPlace::Failed => t!("file-kit-in-place-failed"),
    }
}

/// Why no administrator allowed it.
fn not_allowed(refused: &Refused) -> Text {
    match refused {
        Refused::Canceled => t!("file-kit-refused-not-allowed"),
        Refused::NotAdministrator => t!("file-kit-refused-no-administrator"),
        Refused::NoScreen => t!("file-kit-refused-no-screen"),
        Refused::Busy => t!("file-kit-refused-busy"),
        Refused::Kept { keeper, .. } => kept(*keeper),
        Refused::Changed => why(&Why::Changed),
        Refused::TooLong => t!("file-kit-refused-too-much"),
        Refused::Unclear(_) | Refused::NotAllowed | Refused::NoPress | Refused::PersonOnly => {
            t!("file-kit-refused-unclear")
        }
        Refused::Failed(words) => t!("file-kit-why-other", words = words.clone()),
    }
}

/// Why something cannot be moved, renamed or deleted by hand.
#[must_use]
pub fn kept(keeper: Keeper) -> Text {
    match keeper {
        Keeper::System => t!("file-kit-kept-system"),
        Keeper::App => t!("file-kit-kept-app"),
        Keeper::Home => t!("file-kit-kept-home"),
        Keeper::HomeFolder => t!("file-kit-kept-home-folder"),
        Keeper::Device => t!("file-kit-kept-device"),
    }
}

/// What a job cannot do, a line for each thing, before it starts.
#[must_use]
pub fn limits(limits: &Limits, to: &str, places: &Places) -> Vec<Text> {
    let drive = || places.drive_words(to);
    let mut lines = Vec::new();
    if let Some((needs, has)) = limits.room {
        let (needs, has) = (format::file_size(needs), format::file_size(has));
        lines.push(t!("file-kit-limit-room", needs = needs, drive = drive(), has = has));
    }
    if let Some((path, size)) = limits.too_large.first() {
        let name = format::file_name(file_work::split(path).map_or(path, |(_, name)| name));
        lines.push(t!(
            "file-kit-limit-too-large",
            count = limits.too_large_of,
            drive = drive(),
            name = name.into_owned(),
            size = format::file_size(*size)
        ));
    }
    if let Some((name, instead)) = limits.renamed.first() {
        lines.push(t!(
            "file-kit-limit-renamed",
            count = limits.renamed_of,
            drive = drive(),
            name = format::file_name(name).into_owned(),
            instead = format::file_name(instead).into_owned()
        ));
    }
    lines
}

/// The question before something is deleted for good: "Delete 3 items for
/// good?".
#[must_use]
pub fn delete_question(count: u64, first: &str) -> Text {
    t!("file-kit-delete-question", count = count, name = format::file_name(first).into_owned())
}

/// What stands below [`delete_question`]: "budget.ods and 2 more. This cannot
/// be undone.", or the end of it alone where the question has the name.
#[must_use]
pub fn delete_question_more(count: u64, first: &str) -> Text {
    let (more, name) = (count.saturating_sub(1), format::file_name(first).into_owned());
    t!("file-kit-delete-question-more", more = more, name = name)
}

#[cfg(test)]
mod tests {
    use super::changed_ending;
    use crate::scratch::said;

    #[test]
    fn another_ending_is_worth_a_word() {
        let says = |from, to| changed_ending(from, to).as_ref().map(said);
        assert_eq!(says("a.txt", "/x/b.txt"), None);
        assert_eq!(
            says("a.txt", "/x/a.jpg").as_deref(),
            Some("The ending changed from .txt to .jpg")
        );
        assert_eq!(says("a.txt", "/x.y/a").as_deref(), Some("The ending .txt is gone"));
        assert_eq!(says("a", "/x/a.txt"), None);
        assert_eq!(says(".a", "/x/.b"), None);
    }
}
