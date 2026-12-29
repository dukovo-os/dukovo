// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! update(8) and updated(8): one command and one service for every
//! update (ADR 0502): the system, its firmware set and the apps, which
//! sysupdate(8) and bundle(1) keep doing underneath.
//!
//! - `update` (or `update check`) says what waits: the system update the
//!   channel offers, the firmware set it offers, and the apps' updates.
//! - `update apply` stages the system update, or the firmware set when
//!   no system update waits, into the spare slot, to start at the next
//!   restart the owner picks, and updates the apps. The stage is the
//!   `sysupdate-stage` service ([`crate::sysupdate::request`]), which
//!   holds the root's system subvolumes and no home folder.
//! - `update undo system|firmware|ID` goes back on one thing: the system
//!   or the firmware set by making the previous slot the default, an app
//!   as `bundle rollback` does.
//! - `update hold system|firmware|ID` holds one back at the version
//!   offered now, until `update unhold` or a newer version; an app as
//!   `bundle hold` does.
//! - `update history` lists each change of the system and firmware by
//!   the start that first ran it, then the apps' history.
//! - `update advisories` says which security advisories of the update
//!   server (DKSA, ADR 0534) apply to the release this system runs and to
//!   its apps, and how the fix stands; `update check` has a Security part
//!   that says the same in brief ([`advisories`]).
//! - `update`, `update advisories` and `update history` take `--json`,
//!   which says the same as one document each (ADR 0541, [`documents`]).
//! - `update last` says the last check that ran as root, which updated
//!   and `elevate update check --json` keep ([`last`]).
//! - `update settings` says how this system updates, and `update set`
//!   changes it ([`settings`]); `update checks` says what a new version
//!   must do to prove itself, and `update checks add`, `remove` and
//!   `essential` change that ([`checks`]).
//! - `update apply --only system|firmware|apps|ID` does one part alone.
//! - `update apply --restart` restarts into what it staged, and `update
//!   apply --tonight` has updated do so at the end of tonight's window
//!   ([`tonight`]); the buttons of the notification that says what waits
//!   ([`notice`]) ask for them.
//!
//! updated(8), a service, checks once a day, ten minutes after the
//! machine starts, and does what updates.toml(5) says: by default it
//! tells whoever is signed in. It never restarts the machine, unless it
//! is unattended and has a restart time, or an administrator asked for
//! tonight. A staged release the release
//! keys withdraw is unstaged at the next check; just before an
//! unattended restart into a staged release, updated asks the server
//! once more, and waits while its waves are held (ADRs 0456, 0469). A
//! canary checks every hour, and after its first check starts the job
//! that reports its state to the update server, so that a restart into a
//! new release is reported soon (ADR 0533).
//! Once a week it reads the running slot back against its signed list,
//! as `sysupdate verify` does. When a check finds that an advisory of
//! critical or high severity applies to the system, it tells whoever is
//! signed in, in one sentence.
//!
//! On a metered connection, which netd(8) says, a check still fetches
//! the channel's small signed files and tells of what it finds, but
//! downloads and stages nothing until a check finds the connection not
//! metered, unless updates.toml(5) says `metered = "download"`.

mod advisories;
pub(crate) mod checks;
mod documents;
mod held;
pub(crate) mod last;
mod later;
mod notice;
mod settings;
mod tonight;

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use settings_file::went_out::{self, What};
use sysapi::signal::{self, Caught};

use crate::alerts::client::Screen;
use crate::alerts::protocol::{About, Alert, Severity};
use crate::args::{Arg, Args};
use crate::bundles::tonight::Window;
use crate::notifyd::{self, Urgency};
use crate::sysupdate::checked::Found;
use crate::sysupdate::later::{self as reminder, Later};
use crate::sysupdate::online::{self, Apps, Check, Metered, Plan, Settings};
use crate::sysupdate::reasons::{Reason, Reasons};
use crate::sysupdate::starts::{self, Outcome};
use crate::sysupdate::verify::{self, Unverified};
use crate::sysupdate::{self, firmware, place, request, stage};
use crate::util::{self, Fail, fail};
use crate::wake::Wake;
use crate::{bundles, power, service, session};

use self::notice::Waiting;

const USAGE: &str = "usage: update [check [--json] | apply [--only PART | --restart | \
                     --tonight] [--yes] [--tell] | undo ITEM \
                     [--settings-from-before | --keep-settings] | hold ITEM [--why TEXT] | \
                     unhold ITEM | later ITEM (--for 1d | --for 7d | --off) | \
                     history [--json] | advisories [--json] | last [--json] | settings [--json] | \
                     set [--check WORD] [--apps WORD] [--unattended on|off] [--restart HH:MM | \
                     --no-restart] [--metered WORD] | checks [--json] | checks add NAME \
                     (--url URL [--insecure] | --service NAME) [--required] [--timeout S] | \
                     checks remove NAME | checks essential NAME on|off], where ITEM is system, \
                     firmware or an app's ID, and PART is system, firmware, apps or an app's ID";

/// How long updated waits after the machine starts before its first
/// check: the network is up by then.
const FIRST: Duration = Duration::from_mins(10);

/// How long it waits between checks.
const EVERY: Duration = Duration::from_hours(24);

/// How long a canary waits between checks: it takes each release as its
/// channel offers it, and the project learns of a bad one from it first
/// (ADR 0533).
const EVERY_CANARY: Duration = Duration::from_hours(1);

/// How long `settings` have updated wait between checks.
fn every(settings: &Settings) -> Duration {
    if settings.canary { EVERY_CANARY } else { EVERY }
}

/// SIGHUP, with which `update apply` has updated look again at once.
static RELOAD: Caught = Caught::new();

/// What netd(8) says of the connection: `yes` on the first line while the
/// one that carries the default route is metered.
const METERED: &str = "/system/live/netd/metered";

/// update(8).
pub fn update(args: &mut Args) -> Result<i32, Fail> {
    let action = args.subcommand().map(|a| a.to_string_lossy().into_owned());
    // These read their own options.
    match action.as_deref() {
        Some("last") => return last::last(args),
        Some("later") => return later::later(args),
        Some("settings") => return settings::settings(args),
        Some("set") => return settings::set(args),
        Some("checks") => return checks::checks(args),
        _ => {}
    }
    let mut yes = false;
    let mut then = Then::Nothing;
    let mut tells = false;
    let mut json = false;
    let mut item = None;
    let mut only = None;
    let mut keep = sysupdate::Keep::Unsaid;
    let mut why = None;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name)
                if name == "why" && action.as_deref() == Some("hold") && why.is_none() =>
            {
                why = Some(args.text()?);
            }
            Arg::Long(name)
                if name == "json"
                    && matches!(
                        action.as_deref(),
                        None | Some("check" | "history" | "advisories")
                    ) =>
            {
                json = true;
            }
            Arg::Long(name) if name == "yes" && action.as_deref() == Some("apply") => yes = true,
            Arg::Long(name) if name == "tell" && action.as_deref() == Some("apply") => tells = true,
            Arg::Long(name)
                if (name == "restart" || name == "tonight")
                    && action.as_deref() == Some("apply")
                    && then == Then::Nothing =>
            {
                then = if name == "restart" { Then::Restart } else { Then::Tonight };
            }
            Arg::Long(name)
                if name == "only" && action.as_deref() == Some("apply") && only.is_none() =>
            {
                only = Some(args.text()?);
            }
            Arg::Long(name)
                if name == "settings-from-before" && action.as_deref() == Some("undo") =>
            {
                keep = sysupdate::Keep::FromBefore;
            }
            Arg::Long(name) if name == "keep-settings" && action.as_deref() == Some("undo") => {
                keep = sysupdate::Keep::Today;
            }
            Arg::Operand(operand)
                if matches!(action.as_deref(), Some("undo" | "hold" | "unhold"))
                    && item.is_none() =>
            {
                item = Some(operand.to_string_lossy().into_owned());
            }
            _ => return Err(util::usage(USAGE.into())),
        }
    }
    if why.as_deref().is_some_and(|why| !bundles::protocol::why_ok(why)) {
        return Err(util::usage("--why takes one line of at most 200 characters".into()));
    }
    if only.is_some() && then != Then::Nothing {
        return Err(util::usage("--only goes with neither --restart nor --tonight".into()));
    }
    let needs_item = || item.clone().ok_or_else(|| util::usage(USAGE.into()));
    match action.as_deref() {
        None | Some("check") => check(json),
        Some("apply") => {
            let done = apply(yes, only.as_deref(), then);
            if tells {
                tell_asker(&done);
            }
            done
        }
        Some("undo") => undo(&needs_item()?, keep),
        Some("hold") => hold(&needs_item()?, true, why.as_deref()),
        Some("unhold") => hold(&needs_item()?, false, None),
        Some("history") => history(json),
        Some("advisories") => advise(json),
        Some(_) => Err(util::usage(USAGE.into())),
    }
}

/// Runs bundle(1) with `words`, in this process.
fn bundle(words: &[&str]) -> Result<i32, Fail> {
    let items = words.iter().map(OsString::from).collect();
    bundles::main(&mut Args::new("bundle", items))
}

/// `update check`: the system, the firmware set and the apps; with
/// `json`, as the document update(8) describes.
fn check(json: bool) -> Result<i32, Fail> {
    if json {
        let line = crate::json::line(&found())?;
        println!("{line}");
        last::keep(last::By::UpdateCheck, &line);
        return Ok(0);
    }
    // What the advisories say is read first: an update that fixes one is
    // not put off.
    let advice = advisories::gather(true);
    let later = Later::read();
    let now_ms = util::now_ns() / 1_000_000;
    let put_off = |item: &str, offered: &str| {
        later
            .standing(item, offered, advice.fixes(item, offered), now_ms)
            .map(|entry| later::standing_line(entry.until_ms))
    };
    println!("System:");
    match sysupdate::check_offering(None, false) {
        Ok((_, Some(offered))) => {
            if let Some(line) = put_off("system", &offered) {
                println!("  {line}");
            }
        }
        Ok(_) => {}
        Err(why) => println!("update: the system cannot be checked: {}", why.message),
    }
    if let Some(note) = withdrawn_running().ok().flatten() {
        println!("update: {}", note.0);
    }
    println!("\nFirmware:");
    match firmware_offer() {
        Ok(offer) => {
            println!("update: {}", offer.said);
            if offer.found == Found::Held
                && let Some(reason) = Reasons::read().standing("firmware", offer.held.as_deref())
            {
                println!("  held: {}", reason.text);
            }
            if offer.found == Found::Update
                && let Some(line) = offer.take.as_deref().and_then(|set| put_off("firmware", set))
            {
                println!("  {line}");
            }
        }
        Err(why) => println!("update: the firmware cannot be checked: {}", why.message),
    }
    println!("\nApps:");
    if let Err(why) = bundle(&["update", "--check"]) {
        println!("update: the apps cannot be checked: {}", why.message);
    }
    if let Ok(pending) = bundles::pending_updates() {
        for row in pending.rows.iter().filter(|row| !row.held) {
            if let Some(line) = put_off(&row.id, &row.to) {
                println!("  {}: {line}", row.id);
            }
        }
    }
    println!("\nSecurity:");
    for line in advisories::check_lines(&advice) {
        println!("update: {line}");
    }
    Ok(0)
}

/// `update advisories`: the advisories that apply to this system and the
/// flaws of its apps; with `json`, as the document update(8) describes.
/// The exit status is 0 when nothing applies, 1 when something does, and 3
/// when nothing was found but a part could not be checked.
fn advise(json: bool) -> Result<i32, Fail> {
    let found = advisories::gather(true);
    if json {
        crate::json::print(&found)?;
    } else {
        advisories::print(&found);
    }
    Ok(advisories::status(&found))
}

/// What the channel offers of firmware, against the running slot's set.
struct FirmwareOffer {
    /// The set to stage, when it is newer and not held back.
    take: Option<String>,
    /// What to say.
    said: String,
    /// The set the running slot names.
    running: Option<String>,
    /// The set the channel offers.
    offered: Option<String>,
    /// What the offer comes to: `Current` when it offers none or none
    /// newer, `Waiting` for its wave, `Held`, or `Update`.
    found: Found,
    /// The version the hold names, when the offer is held.
    held: Option<String>,
}

/// The firmware set the channel offers, and whether to take it.
fn firmware_offer() -> Result<FirmwareOffer, Fail> {
    let root = place::root()?;
    let running = firmware::named(&root.slot(root.running)).map(|named| named.set);
    let settings = Settings::load()?;
    let hold = settings.hold.firmware.clone();
    let mut client = online::Client::connect(settings)?;
    let Some(offered) = client.channel()?.firmware else {
        let said = match &running {
            Some(set) => format!("this system runs firmware {set}; its channel offers none"),
            None => "the channel offers no firmware set, and this system runs none".into(),
        };
        return Ok(FirmwareOffer {
            take: None,
            said,
            running,
            offered: None,
            found: Found::Current,
            held: None,
        });
    };
    let newer = running.as_ref().is_none_or(|set| {
        system_release::firmware::compare(&offered, set) == std::cmp::Ordering::Greater
    });
    let held = hold.as_ref().is_some_and(|held| {
        system_release::firmware::compare(&offered, held) != std::cmp::Ordering::Greater
    });
    let now =
        running.as_ref().map_or_else(|| "no firmware set".into(), |set| format!("firmware {set}"));
    // A set held back waits whatever its wave; one not held waits for its
    // wave (ADR 0544).
    let waiting =
        if newer && !held { online::firmware_waiting(&mut client, &offered)? } else { None };
    let (take, said, found) = if !newer {
        (None, format!("this system runs {now}, the newest offered"), Found::Current)
    } else if let Some(lines) = waiting {
        let said = format!(
            "firmware {offered} is offered, waiting for its wave: {}; this system runs {now}",
            lines.join("; ")
        );
        (None, said, Found::Waiting)
    } else if held {
        let said = format!(
            "firmware {offered} is offered, and held back: `update unhold firmware` lifts the \
             hold; this system runs {now}"
        );
        (None, said, Found::Held)
    } else {
        let said = format!(
            "firmware {offered} is offered; this system runs {now}: `update apply` stages it"
        );
        (Some(offered.clone()), said, Found::Update)
    };
    let held = if found == Found::Held { hold } else { None };
    Ok(FirmwareOffer { take, said, running, offered: Some(offered), found, held })
}

/// The system update and the firmware set the channel offers, and the
/// apps' updates, for `update --json`: a part that cannot be checked is
/// named, as the text form says it, and the others still are.
fn found() -> documents::Updates {
    let mut updates = documents::Updates {
        offers: Vec::new(),
        running_withdrawn: None,
        unchecked: Vec::new(),
        notes: Vec::new(),
        security: documents::Security { system: Vec::new(), app_flaws: 0 },
    };
    let held = held::Held::read();
    let reasons = Reasons::read();
    match system_offer(&mut updates.notes, held.as_ref(), &reasons) {
        Ok(offer) => updates.offers.push(offer),
        Err(why) => updates.unchecked.push(documents::Unchecked::new("system", &why.message)),
    }
    updates.running_withdrawn = running_withdrawal().ok().flatten().map(|(version, withdrawal)| {
        documents::RunningWithdrawn::new(&version, &withdrawal.reason, withdrawal.advice)
    });
    match firmware_offer() {
        Ok(offer) => {
            updates.offers.push(documents::Offer::firmware(&offer, held.as_ref(), &reasons));
        }
        Err(why) => updates.unchecked.push(documents::Unchecked::new("firmware", &why.message)),
    }
    match bundles::pending_updates() {
        Ok(pending) => {
            updates.offers.extend(pending.rows.iter().map(documents::Offer::app));
            updates.notes.extend(pending.notes);
        }
        Err(why) => updates.unchecked.push(documents::Unchecked::new("apps", &why.message)),
    }
    let security = advisories::gather(true);
    // An update put off says until when, while the entry stands.
    let later = Later::read();
    let now_ms = util::now_ns() / 1_000_000;
    for offer in &mut updates.offers {
        let until = offer.update().and_then(|(item, to)| {
            later.standing(item, to, security.fixes(item, to), now_ms).map(|entry| entry.until_ms)
        });
        offer.put_off(until);
    }
    updates.security =
        documents::Security { system: security.system, app_flaws: security.apps.len() };
    updates.unchecked.extend(
        security.unchecked.iter().map(|part| documents::Unchecked::new("security", &part.why)),
    );
    updates
}

/// What the channel offers of the system, as `sysupdate check` finds it:
/// the troubleshoot signatures it reads along are kept, and a note on
/// them goes to `notes`.
fn system_offer(
    notes: &mut Vec<String>,
    held: Option<&held::Held>,
    reasons: &Reasons,
) -> Result<documents::Offer, Fail> {
    let root = place::root()?;
    let running = stage::running_version(&root)?;
    let mut client = online::Client::connect(Settings::load()?)?;
    notes.extend(online::keep_signatures(&mut client));
    let plan = online::plan(&mut client, &running, None)?;
    let download = match &plan {
        Plan::Update { release, .. } => {
            let needed = online::needed(&root.slot(root.running), release)?;
            Some(documents::Download { files: needed.fetch.len() as u64, bytes: needed.bytes })
        }
        _ => None,
    };
    Ok(documents::Offer::system(&plan, &running, download, held, reasons))
}

/// The release this system runs and its withdrawal, if the release keys
/// signed one.
fn running_withdrawal() -> Result<Option<(String, system_release::rollout::Withdrawal)>, Fail> {
    let root = place::root()?;
    let running = stage::running_version(&root)?;
    let mut client = online::Client::connect(Settings::load()?)?;
    Ok(client.withdrawal(&running)?.map(|withdrawal| (running, withdrawal)))
}

/// When the release this system runs was withdrawn: what to say, and
/// whether its release keys advise going back.
fn withdrawn_running() -> Result<Option<(String, bool)>, Fail> {
    let Some((running, withdrawal)) = running_withdrawal()? else { return Ok(None) };
    let back = withdrawal.advice == system_release::rollout::Advice::Rollback;
    let advice = if back {
        "`update undo system` goes back to the version before it"
    } else {
        "stay on it until the next release"
    };
    Ok(Some((
        format!(
            "Dukovo {running}, which this system runs, was withdrawn: {}; {advice}",
            withdrawal.reason
        ),
        back,
    )))
}

/// What `update apply` does: all of it, or the part `--only` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Only<'a> {
    /// The system or the firmware set, and the apps.
    All,
    /// The system update alone.
    System,
    /// The firmware set alone.
    Firmware,
    /// Every app.
    Apps,
    /// One app, by its ID.
    App(&'a str),
}

impl<'a> Only<'a> {
    /// The part `word` names.
    fn of(word: Option<&'a str>) -> Only<'a> {
        match word {
            None => Only::All,
            Some("system") => Only::System,
            Some("firmware") => Only::Firmware,
            Some("apps") => Only::Apps,
            Some(id) => Only::App(id),
        }
    }
}

/// When what `update apply` staged starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    /// At the next restart someone chooses.
    Nothing,
    /// At once: the machine restarts.
    Restart,
    /// At the end of tonight's window.
    Tonight,
}

/// Tells who asked how `update apply` went, when it did not go well: the
/// window that the desktop ran it in closes as it ends.
fn tell_asker(done: &Result<i32, Fail>) {
    let why = match done {
        Ok(0) => return,
        Ok(_) => "`log updated` and `update history` say more.",
        Err(why) => &why.message,
    };
    let (urgency, to) = (Urgency::Normal, [asker()]);
    let title = "The update was not installed";
    if let Err(why) = notifyd::send_to(notice::APP, title, why, urgency, &to) {
        println!("update: cannot tell of it: {}", why.message);
    }
}

/// Has updated look again at what waits, if it runs.
fn wake_updated() {
    if let Err(why) = service::ask("reload updated") {
        println!("update: updated was not told: {}", why.message);
    }
}

/// `update apply`: stages the system update, or the firmware set, and
/// updates the apps; or, with `only`, one part of that. Nothing restarts,
/// unless `then` says so.
fn apply(yes: bool, only: Option<&str>, then: Then) -> Result<i32, Fail> {
    let only = Only::of(only);
    let part = match only {
        Only::System => Part::System,
        Only::Firmware => Part::Firmware,
        Only::All => Part::Either,
        Only::Apps | Only::App(_) => {
            let done = apps_only(yes, only);
            if last::is_root() {
                wake_updated();
            }
            return done;
        }
    };
    match &stage_offered(part)? {
        Some(Staged { what, said }) => {
            for line in said {
                println!("{line}");
            }
            println!("update: {what} is staged: it starts at the next restart you choose");
        }
        None => println!(
            "update: no {} update waits",
            match part {
                Part::System => "system",
                Part::Firmware => "firmware",
                Part::Either => "system or firmware",
            }
        ),
    }
    if only != Only::All {
        return Ok(0);
    }
    let mut words = vec!["update", "--for-everyone", "--unasked"];
    if then == Then::Tonight {
        words.push("--tonight");
    }
    if yes {
        words.push("--yes");
    }
    if let Err(why) = bundle(&words) {
        println!("update: the apps were not updated: {}", why.message);
    }
    match then {
        // The apps it told of may be done.
        Then::Nothing if last::is_root() => wake_updated(),
        Then::Nothing => {}
        _ if !staged_before() => println!("update: nothing needs a restart"),
        Then::Restart => {
            restart().map_err(|why| {
                fail(format!("the update waits for a restart, which was refused: {}", why.message))
            })?;
        }
        Then::Tonight => {
            tonight::want()?;
            let end = Window::of(Settings::load()?.restart.as_deref()).end();
            println!("update: Dukovo restarts into it tonight at {end}");
            wake_updated();
        }
    }
    Ok(0)
}

/// Restarts the computer. In a session at the screens every app is asked to
/// save first, as when the desktop restarts it; a console, a program over
/// SSH and a computer without screens restart as with reboot(8).
fn restart() -> Result<(), Fail> {
    let asked =
        if session::is_at_the_screens()? { session::ask("restart") } else { power::ask("reboot") };
    asked.map(|_| ())
}

/// `update apply --only apps` or `--only ID`: the apps alone. Unlike the
/// apps part of `update apply`, what goes wrong is the answer, since it
/// is all that was asked.
fn apps_only(yes: bool, only: Only) -> Result<i32, Fail> {
    let mut words = vec!["update"];
    if let Only::App(id) = only {
        if id.starts_with('-') {
            return Err(util::usage(format!(
                "--only takes system, firmware, apps or an app's ID, not '{id}'"
            )));
        }
        words.push(id);
    }
    words.push("--for-everyone");
    if yes {
        words.push("--yes");
    }
    bundle(&words)
}

/// Which of the two parts a stage takes: they share the spare slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The system update, and the firmware set when none waits.
    Either,
    /// The system update alone.
    System,
    /// The firmware set alone.
    Firmware,
}

/// What a stage staged.
struct Staged {
    /// Which release or firmware set: `Dukovo 0.16.0`.
    what: String,
    /// What the stage printed as it went.
    said: Vec<String>,
}

/// Stages the system update the channel offers, or else the firmware set
/// it offers, as the `sysupdate-stage` service, which holds the root's
/// system subvolumes and no home folder (ADR 0473); what was staged, if
/// anything. The two share the spare slot, so the firmware waits for a
/// system update to prove itself.
fn stage_offered(part: Part) -> Result<Option<Staged>, Fail> {
    let root = place::root()?;
    let running = stage::running_version(&root)?;
    let mut client = online::Client::connect(Settings::load()?)?;
    if part != Part::Firmware
        && let Plan::Update { release, .. } = online::plan(&mut client, &running, None)?
    {
        // A bridge release, when the one offered updates only from it.
        let staged = release.version;
        let said = request::ask(&request::What::System)?;
        if part == Part::Either && firmware_offer()?.take.is_some() {
            println!("update: the firmware set waits until Dukovo {staged} has proved itself");
        }
        return Ok(Some(Staged { what: format!("Dukovo {staged}"), said }));
    }
    if part == Part::System {
        return Ok(None);
    }
    if let Some(set) = firmware_offer()?.take {
        let said = request::ask(&request::What::Firmware(set.clone()))?;
        return Ok(Some(Staged { what: format!("firmware {set}"), said }));
    }
    Ok(None)
}

/// `update undo ITEM`.
fn undo(item: &str, keep: sysupdate::Keep) -> Result<i32, Fail> {
    if item != "system" && item != "firmware" {
        return bundle(&["rollback", item]);
    }
    let root = place::root()?;
    let (_, state) = place::state(&root)?;
    let previous = state
        .previous
        .filter(|&slot| slot != root.running)
        .ok_or_else(|| fail("there is no previous version to go back to".into()))?;
    let version = |slot| root.about(slot).map(|about| about.version);
    let set = |slot: slots::Slot| firmware::named(&root.slot(slot)).map(|named| named.set);
    let same_system = version(previous) == version(root.running);
    let same_set = set(previous) == set(root.running);
    match (item, same_system, same_set) {
        ("firmware", false, _) => {
            return Err(fail(format!(
                "the previous version is also another system, {}: `update undo system` goes back \
                 to both",
                place::named(&root, previous)
            )));
        }
        ("firmware", true, true) => {
            return Err(fail("the previous version runs the same firmware set".into()));
        }
        ("system", _, false) => println!(
            "update: the previous version names another firmware set, which comes back with it"
        ),
        _ => {}
    }
    sysupdate::rollback(keep)
}

/// The user who asked: the one `elevate` ran this for, when it is run as
/// root through it, else this process's own.
fn asker() -> u32 {
    util::asker()
}

/// `update hold ITEM [--why TEXT]` (`on`) or `update unhold ITEM`.
fn hold(item: &str, on: bool, why: Option<&str>) -> Result<i32, Fail> {
    if item != "system" && item != "firmware" {
        // The hold of an administrator, which the console's is, is of the
        // app everyone has; another person's is of their own.
        let mut words = vec![if on { "hold" } else { "unhold" }, item];
        if last::is_root() {
            words.push("--for-everyone");
        }
        if let Some(why) = why {
            words.extend(["--why", why]);
        }
        return bundle(&words);
    }
    let mut settings = Settings::load()?;
    let version = if !on {
        None
    } else if item == "system" {
        let root = place::root()?;
        let running = stage::running_version(&root)?;
        let mut client = online::Client::connect(settings.clone())?;
        let offered = client.channel()?.version;
        let newer = slots::version::Version::parse(&offered)
            .zip(slots::version::Version::parse(&running))
            .is_some_and(|(offered, running)| offered > running);
        Some(if newer { offered } else { running })
    } else {
        let offer = firmware_offer()?;
        let root = place::root()?;
        let running = firmware::named(&root.slot(root.running)).map(|named| named.set);
        Some(offer.take.or(running).ok_or_else(|| fail("no firmware set to hold".into()))?)
    };
    let slot =
        if item == "system" { &mut settings.hold.system } else { &mut settings.hold.firmware };
    slot.clone_from(&version);
    settings.save()?;
    if !on && item == "system" {
        // The record of a release the health check held goes with the hold.
        held::forget();
    }
    keep_reason(item, &settings, version.as_deref(), why)?;
    match version {
        Some(version) => println!(
            "update: {item} is held back at {version}: a newer version is taken as usual; until \
             then the held version gets no security fixes. `update unhold {item}` lifts the hold"
        ),
        None => println!("update: {item} is no longer held back"),
    }
    if let Some(why) = why {
        println!("update: the reason kept with it: {why}");
    }
    Ok(0)
}

/// The reasons after a hold of `item`: those `kept` that the holds in
/// `hold` still name, and the reason `said` for `item` when there is one.
fn reasons_after(kept: &Reasons, hold: &online::Hold, item: &str, said: Option<Reason>) -> Reasons {
    let mut reasons = kept.clone();
    reasons.drop_stale(hold);
    if said.is_some() {
        reasons.set(item, said);
    }
    reasons
}

/// Keeps the reason `why` for the hold of `item` at `version`, and
/// drops each reason the holds in `settings` no longer name; a hold that
/// was lifted has none. A hold put again at the version it had keeps the
/// reason it had, when none is given.
fn keep_reason(
    item: &str,
    settings: &Settings,
    version: Option<&str>,
    why: Option<&str>,
) -> Result<(), Fail> {
    let kept = Reasons::read();
    let said = why.zip(version).map(|(text, version)| Reason {
        version: version.into(),
        text: text.into(),
        by: asker(),
        at_ms: util::now_ns() / 1_000_000,
    });
    let reasons = reasons_after(&kept, &settings.hold, item, said);
    if reasons == kept {
        return Ok(());
    }
    reasons.save().map_err(|why| {
        fail(format!(
            "{item} is held, but its reason is not kept: {}: {}",
            crate::sysupdate::reasons::FILE,
            util::strip_os_error(&why)
        ))
    })
}

/// `update history`: each change of the system and the firmware set, by
/// the start that first ran it, then the apps'; with `json`, as the
/// document update(8) describes.
fn history(json: bool) -> Result<i32, Fail> {
    let records = starts::all();
    let changes = documents::changes(&records);
    if json {
        let apps = bundles::history_events(None)?.map_err(fail)?;
        let history = documents::History {
            changes,
            starts_kept: records.len(),
            apps: apps.iter().map(documents::AppEvent::of).collect(),
        };
        return crate::json::print(&history).map(|()| 0);
    }
    println!("System and firmware, by the start that first ran each:");
    for change in &changes {
        let what = if change.item == "system" { "Dukovo" } else { "firmware" };
        let outcome = match change.outcome {
            Outcome::Good => "good".to_string(),
            Outcome::Unfinished => "unfinished".to_string(),
            Outcome::Failed => format!("failed ({})", change.error.as_deref().unwrap_or("?")),
        };
        println!(
            "  start {} on {}: {what} {} to {}; {outcome}",
            change.start,
            util::local_time(change.time, "%Y-%m-%d %H:%M"),
            change.from.as_deref().unwrap_or("none"),
            change.to.as_deref().unwrap_or("none")
        );
    }
    if changes.is_empty() {
        println!("  no change in the {} starts kept", records.len());
    }
    println!("\nApps:");
    bundle(&["history"])
}

/// updated(8): checks once a day, or once with `--once`, and does what
/// updates.toml(5) says.
pub fn updated(args: &mut Args) -> Result<i32, Fail> {
    let mut once = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "once" => once = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let wake = Wake::on_each(&[&RELOAD]).map_err(|err| util::failed(&"a pipe", err))?;
    let _ = signal::catch(libc::SIGHUP, &RELOAD, 0);
    if let Ok(running) = place::root().and_then(|root| stage::running_version(&root)) {
        notice::started(&format!("Dukovo {running}"), tonight::is_wanted());
    }
    if !once {
        pause(&wake, FIRST);
    }
    let mut first = true;
    loop {
        let settings = Settings::load()?;
        // The weekly read of the slot is the service's, not a single
        // check's.
        if !once {
            weekly_verify();
        }
        let staged = if settings.check == Check::Off {
            println!("updated: checks are off (updates.toml)");
            false
        } else {
            // An update staged before, whose restart waited for its
            // waves, still waits for one.
            round(&settings) || staged_before()
        };
        if once {
            return Ok(0);
        }
        // A canary reports once the machine has started and checked, so
        // that a restart into a new release is reported soon, not at the
        // job's next hour.
        if std::mem::take(&mut first) {
            report_canary(&settings);
        }
        match (&settings.restart, staged) {
            (Some(restart), true) if settings.unattended => {
                let wait = until(restart);
                println!("updated: restarting into the update at {restart}");
                if pause(&wake, wait) {
                    restart_into_staged(&settings);
                    // It is that time for a minute, and a restart that
                    // waits is asked for again tomorrow.
                    pause(&wake, Duration::from_mins(1));
                }
            }
            _ => {
                pause(&wake, every(&settings));
            }
        }
    }
}

/// Restarts into the staged update, unless a pause or a withdrawal since
/// the stage stops that, or it was unstaged. It is tonight's restart too,
/// if one was asked for, so that the machine does not restart twice.
fn restart_into_staged(settings: &Settings) {
    tonight::forget();
    match staged_since(settings) {
        Some(Since::Withdrawn { version, reason }) => unstage_withdrawn(&version, &reason),
        Some(Since::Held { version, why }) => tell(&format!(
            "the waves of Dukovo {version} are held: {why}; the restart into it waits"
        )),
        None if !staged_before() => println!("updated: nothing is staged: no restart"),
        None => match power::ask("reboot") {
            // Nothing is checked or asked while the machine goes down.
            Ok(_) => std::thread::sleep(FIRST),
            Err(why) => println!("updated: Spark does not restart: {}", why.message),
        },
    }
}

/// Waits `time`, and does meanwhile what `update apply` asks for: the
/// restart it wants tonight. Whether the time passed; not when `update
/// apply` changed what waits, which a check then tells of at once.
fn pause(wake: &Wake, time: Duration) -> bool {
    let start = Instant::now();
    loop {
        let left = time.saturating_sub(start.elapsed());
        if left.is_zero() {
            return true;
        }
        let settings = Settings::load().unwrap_or_default();
        let wait = match tonight::next(settings.restart.as_deref()) {
            Some(tonight::Due::Now) => {
                println!("updated: restarting into the update, as asked for tonight");
                notice::withdraw();
                restart_into_staged(&settings);
                left
            }
            Some(tonight::Due::In(wait)) => wait.min(left),
            None => left,
        };
        wake.wait(Some(wait));
        if RELOAD.take() {
            if !tonight::is_wanted() {
                return false;
            }
            notice::tell_tonight(&Window::of(settings.restart.as_deref()).end());
        }
    }
}

/// Has the job that reports a canary's state do so now, when `settings`
/// name this machine a canary that reports; the job runs on its own each
/// hour as well (ADR 0533). It is not waited for: what it says is in its
/// log.
fn report_canary(settings: &Settings) {
    if !settings.canary || settings.canary_name.is_none() {
        return;
    }
    let started = crate::service::change(
        "start",
        sysupdate::canary::SERVICE,
        &["--no-wait".to_string(), "--quiet".to_string()],
    );
    if let Err(why) = started {
        println!("updated: cannot start {}: {}", sysupdate::canary::SERVICE, why.message);
    }
}

/// How long until the next `HH:MM`, local time.
fn until(time: &str) -> Duration {
    let wanted = online::minutes_of_day(time).unwrap_or(0);
    let now = i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(0);
    let local = online::minutes_of_day(&util::local_time(now, "%H:%M")).unwrap_or(0);
    Duration::from_secs(u64::from((wanted + 24 * 60 - local) % (24 * 60)) * 60)
}

/// What became, since its stage, of a system release staged in the
/// spare slot (ADRs 0456, 0469).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Since {
    /// The release keys withdrew it.
    Withdrawn { version: String, reason: String },
    /// Its waves are held: a pause, or a canary that is not green.
    Held { version: String, why: String },
}

/// What the server says now of the system release staged in the spare
/// slot: `None` when none is, when the spare slot holds the running
/// system with another firmware set, or when the server cannot be
/// asked, which leaves the staged release as it is.
fn staged_since(settings: &Settings) -> Option<Since> {
    let root = place::root().ok()?;
    let (_, state) = place::state(&root).ok()?;
    let slot = state.trying?;
    let version = root.about(slot)?.version;
    if root.about(root.running).is_some_and(|about| about.version == version) {
        return None;
    }
    let mut client = online::Client::connect(settings.clone()).ok()?;
    let withdrawal = client.withdrawal(&version).ok()?;
    let rollout = client.rollout(&version).ok()?;
    since(version, withdrawal, rollout)
}

/// [`Since`], from the release's withdrawal and its rollout, if the
/// server signs them.
fn since(
    version: String,
    withdrawal: Option<system_release::rollout::Withdrawal>,
    rollout: Option<system_release::rollout::Rollout>,
) -> Option<Since> {
    if let Some(withdrawal) = withdrawal {
        return Some(Since::Withdrawn { version, reason: withdrawal.reason });
    }
    rollout?.held.map(|why| Since::Held { version, why })
}

/// Whether an update staged before waits to be tried.
fn staged_before() -> bool {
    place::root()
        .and_then(|root| place::state(&root))
        .is_ok_and(|(_, state)| state.trying.is_some())
}

/// The release of the update staged before, if one waits to be tried.
fn staged_release() -> Option<String> {
    let root = place::root().ok()?;
    let (_, state) = place::state(&root).ok()?;
    Some(root.about(state.trying?)?.version)
}

/// Unstages the withdrawn release `version`, and says so.
fn unstage_withdrawn(version: &str, reason: &str) {
    match sysupdate::unstage() {
        Ok(_) => tell(&format!(
            "Dukovo {version}, which was staged, was withdrawn: {reason}; it is unstaged and will \
             not be tried"
        )),
        Err(why) => tell(&format!(
            "Dukovo {version}, which is staged, was withdrawn: {reason}; it cannot be unstaged: {}; \
             `elevate sysupdate unstage` does it",
            why.message
        )),
    }
}

/// Once a week, reads the running slot back against its signed list
/// (`sysupdate verify`), and tells whoever is signed in when it is not
/// the release. When there is no list to compare it with, only the log says
/// so, and the next check tries again.
fn weekly_verify() {
    let now = i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(0);
    if !verify::due(now) {
        return;
    }
    let why = match verify::verify(None) {
        Ok(()) => return,
        Err(Unverified::NotCompared(why)) => {
            println!(
                "updated: the system's files could not be compared with the release's: {}; the \
                 next check tries again",
                why.message
            );
            return;
        }
        Err(Unverified::Differs(why)) => why,
    };
    let text = format!(
        "the system's files are not the release's: {}; `elevate sysupdate verify` checks again, \
         and Rescue reinstalls the release",
        why.message
    );
    println!("updated: {text}");
    if let Err(why) = notifyd::send("updated", &text, "", Urgency::Critical) {
        println!("updated: cannot tell the consoles: {}", why.message);
    }
    tell_alertd(&not_verified_alert(&why.message));
}

/// The event that tells the owner that the system's files are not the
/// release's, for `why`. It is about no kind, so that every channel gets
/// it: no choice of kinds may hide it.
fn not_verified_alert(why: &str) -> Alert {
    let detail = format!(
        "{why}\n`elevate sysupdate verify` checks again, and Rescue reinstalls the release."
    );
    Alert::new(
        "update-not-verified".into(),
        Severity::Critical,
        "The system's files are not the release's",
        &detail,
    )
}

/// The event that tells the owner that an update could not be staged, for
/// `why`.
fn not_staged_alert(why: &str) -> Alert {
    let detail = format!("{why}\n`log updated` says more; the next check tries again.");
    Alert::new(
        "update-not-staged".into(),
        Severity::Warning,
        "An update could not be staged",
        &detail,
    )
    .about(About::Stopped)
}

/// Tells alertd of `alert`, an event that updated has told the consoles
/// of in its own words already; what keeps it from alertd goes in the
/// log.
fn tell_alertd(alert: &Alert) {
    if let Err(why) = crate::alerts::client::event(alert, Screen::Shown) {
        println!("updated: cannot tell alertd: {why}");
    }
}

/// Keeps the troubleshoot signatures the server offers, when they are
/// newer than those in use (ADR 0474).
fn signatures_round(settings: &Settings) {
    let Ok(mut client) = online::Client::connect(settings.clone()) else { return };
    if let Some(said) = online::keep_signatures(&mut client) {
        println!("updated: {said}");
    }
}

/// One check, as `settings` say; whether an update was staged.
fn round(settings: &Settings) -> bool {
    let metered = connection_is_metered();
    if waits(settings, metered) {
        println!("updated: the connection is metered: nothing is downloaded until it is not");
    } else {
        signatures_round(settings);
    }
    if let Some(Since::Withdrawn { version, reason }) = staged_since(settings) {
        unstage_withdrawn(&version, &reason);
    }
    let mut staged = false;
    if let Ok(Some((said, back))) = withdrawn_running() {
        if back && settings.unattended {
            match sysupdate::rollback(sysupdate::Keep::Today) {
                Ok(_) => tell(&format!("{said}; going back to it, as this machine is unattended")),
                Err(why) => tell(&format!("{said}; cannot go back: {}", why.message)),
            }
            staged = true;
        } else {
            tell(&said);
        }
    }
    // The reminders put off, and what the advisories say of the updates
    // they put off, which is read only when there is one: an update that
    // fixes an advisory is told of as any is.
    let later = Later::read();
    let advice = if later.later.is_empty() {
        advisories::Advisories::default()
    } else {
        advisories::gather(later.later.iter().any(|entry| reminder::is_app(&entry.item)))
    };
    let put_off = PutOff { later: &later, advice: &advice, now_ms: util::now_ns() / 1_000_000 };
    // What is not looked at below waits as it did.
    let mut waiting = Waiting {
        metered: waits(settings, metered),
        system_unseen: true,
        apps_unseen: true,
        ..Waiting::default()
    };
    if !staged {
        staged = system_round(settings, metered, &put_off, &mut waiting);
    }
    security_round();
    apps_round(settings, metered, &put_off, &mut waiting);
    if !waiting.system_unseen || !waiting.apps_unseen {
        note_went_out(settings);
    }
    // While the notification says that tonight is chosen, it stays.
    if !tonight::is_wanted() {
        notice::tell(waiting);
    }
    keep_last();
    staged
}

/// Notes that the update server was asked by itself, for Settings' Overview:
/// once for a round, whatever it read there.
fn note_went_out(settings: &Settings) {
    let clock = crate::timed::clock_of_notes();
    let noted = tuf::Url::parse(&settings.server).map_err(|why| why.to_string()).and_then(|url| {
        went_out::note(Path::new(went_out::UPDATES), What::Updates, url.host(), clock)
            .map_err(|why| util::strip_os_error(&why))
    });
    if let Err(why) = noted {
        println!("updated: cannot write {}: {why}", went_out::UPDATES);
    }
}

/// The updates put off, for a round of a check: the entries, what the
/// advisories say, and the time, which decide together whether an entry
/// stands ([`reminder::stands`]).
struct PutOff<'a> {
    later: &'a Later,
    advice: &'a advisories::Advisories,
    now_ms: u64,
}

impl PutOff<'_> {
    /// Whether the reminder of the update `offered` of `item` is put off.
    fn stands(&self, item: &str, offered: &str) -> bool {
        self.later.standing(item, offered, self.advice.fixes(item, offered), self.now_ms).is_some()
    }
}

/// Keeps what a check finds now as the last one, for `update last`.
fn keep_last() {
    match crate::json::line(&found()) {
        Ok(line) => last::keep(last::By::Updated, &line),
        Err(why) => println!("updated: cannot keep the check: {}", why.message),
    }
}

/// Whether the connection is metered now, as netd says; not when it says
/// nothing.
fn connection_is_metered() -> bool {
    std::fs::read_to_string(METERED).is_ok_and(|text| says_metered(&text))
}

/// Whether netd's metered file `text` says the connection is.
fn says_metered(text: &str) -> bool {
    text.lines().next().is_some_and(|line| line.trim() == "yes")
}

/// Whether a check holds its downloads back: the connection is metered
/// and the settings do not take it as any other.
fn waits(settings: &Settings, metered: bool) -> bool {
    metered && settings.metered == Metered::Wait
}

/// Whether a check updates the apps itself, instead of telling of their
/// updates.
fn takes_apps(settings: &Settings, metered: bool) -> bool {
    settings.apps == Apps::Auto && !waits(settings, metered)
}

/// What a check does with the system or firmware update it finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// Stages it, as an unattended machine does.
    Stage,
    /// Fetches its files, then tells.
    Download,
    /// Tells of it.
    Tell,
    /// Tells of it and says it waits for another connection.
    Wait,
}

/// What a check does with an update, for `settings` and a connection that
/// is `metered` or not. A check is not made at all with `check = "off"`.
fn choice(settings: &Settings, metered: bool) -> Choice {
    if waits(settings, metered) {
        Choice::Wait
    } else if settings.unattended {
        Choice::Stage
    } else if settings.check == Check::Download {
        Choice::Download
    } else {
        Choice::Tell
    }
}

/// What a check tells of the system update `offered`.
fn system_notice(offered: &str, choice: Choice) -> String {
    if choice == Choice::Wait {
        format!(
            "An update to Dukovo {offered} is ready to download. This connection is metered, so \
             it waits for another one, or for `elevate update apply`."
        )
    } else {
        format!("Dukovo {offered} is ready: `elevate update apply` stages it")
    }
}

/// What a check tells of the firmware set `set` on offer.
fn firmware_notice(set: &str, choice: Choice) -> String {
    if choice == Choice::Wait {
        format!(
            "Firmware {set} is ready to download. This connection is metered, so it waits for \
             another one, or for `elevate update apply`."
        )
    } else {
        format!("firmware {set} is ready: `elevate update apply` stages it")
    }
}

/// What a check tells of the apps' updates, `summary` being what
/// `bundle update` says.
fn apps_notice(summary: &str, waiting: bool) -> String {
    if waiting {
        format!(
            "App updates are ready to download: {summary}. This connection is metered, so they \
             wait for another one, or for `update apply`."
        )
    } else {
        format!("app updates are ready: {summary}; `update apply` takes them")
    }
}

/// What a check tells of the system and firmware updates on offer: the
/// system's, unless it is put off, else the firmware's, unless it is. The
/// firmware's is asked for only when it may be told.
#[derive(Debug, PartialEq, Eq)]
enum Told {
    System(String),
    Firmware(String),
}

/// The update to tell of, given the system's (`system`) and, asked for
/// when wanted, the firmware's (`firmware`).
fn to_tell(
    system: Option<String>,
    firmware: impl FnOnce() -> Option<String>,
    put_off: &PutOff<'_>,
) -> Option<Told> {
    if let Some(offered) = system.filter(|offered| !put_off.stands("system", offered)) {
        return Some(Told::System(offered));
    }
    firmware().filter(|set| !put_off.stands("firmware", set)).map(Told::Firmware)
}

/// The system and firmware part of a check.
fn system_round(
    settings: &Settings,
    metered: bool,
    put_off: &PutOff<'_>,
    waiting: &mut Waiting,
) -> bool {
    let choice = choice(settings, metered);
    if choice == Choice::Stage {
        return match stage_offered(Part::Either) {
            Ok(Some(Staged { what, .. })) => {
                println!("updated: {what} is staged: it starts at the next restart");
                let set = what.strip_prefix("firmware ").map(|set| format!("Firmware {set}"));
                waiting.system = Some(set.unwrap_or(what));
                waiting.staged = true;
                true
            }
            Ok(None) => {
                waiting.system_unseen = false;
                false
            }
            Err(why) => {
                tell(&format!("the update could not be staged: {}", why.message));
                tell_alertd(&not_staged_alert(&why.message));
                false
            }
        };
    }
    let plan = place::root().and_then(|root| {
        let running = stage::running_version(&root)?;
        let mut client = online::Client::connect(settings.clone())?;
        online::plan(&mut client, &running, None)
    });
    waiting.system_unseen = plan.is_err();
    let system = match plan {
        Ok(Plan::Update { offered, .. }) => Some(offered),
        _ => None,
    };
    let firmware = || {
        let offer = firmware_offer();
        waiting.system_unseen |= offer.is_err();
        offer.ok()?.take
    };
    match to_tell(system, firmware, put_off) {
        Some(Told::System(offered)) => {
            if choice == Choice::Download {
                let _ = sysupdate::check(None, true);
            }
            println!("updated: {}", system_notice(&offered, choice));
            waiting.staged = staged_release().as_ref() == Some(&offered);
            waiting.system = Some(format!("Dukovo {offered}"));
        }
        Some(Told::Firmware(set)) => {
            println!("updated: {}", firmware_notice(&set, choice));
            waiting.system = Some(format!("Firmware {set}"));
        }
        None => {}
    }
    false
}

/// The security part of a check: tells when an advisory of critical or
/// high severity applies to the system and its fix is not staged yet
/// (ADR 0534).
fn security_round() {
    if let Some(text) = advisories::notice(&advisories::gather(false).system) {
        tell(&text);
    }
}

/// What a check tells of the apps' updates, from what `bundle update
/// --check` printed in `text`: its summary, or the summary of those that
/// are not put off, or nothing when it listed none or all are put off.
///
/// With it, those that wait, each with the version on offer.
fn apps_to_tell(text: &str, put_off: &PutOff<'_>) -> Option<(String, Vec<String>)> {
    let summary = text.lines().last().unwrap_or_default().to_string();
    let mut lines = text.lines().skip_while(|line| !line.starts_with("ID "));
    lines.next()?;
    // The rows: an app's ID, the version it has, the one on offer.
    let rows: Vec<(&str, &str)> = lines
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let id = words.next().filter(|id| manifest::bundle::check_full_id(id).is_ok())?;
            Some((id, words.nth(1)?))
        })
        .collect();
    if rows.is_empty() {
        return Some((summary, Vec::new()));
    }
    let told: Vec<String> = rows
        .iter()
        .filter(|(id, to)| !put_off.stands(id, to))
        .map(|(id, to)| format!("{id} {to}"))
        .collect();
    match told.len() {
        0 => None,
        n if n == rows.len() => Some((summary, told)),
        n => Some((format!("{n} to update"), told)),
    }
}

/// The apps part of a check: updated for everyone, or told of. bundled(8) reads
/// the catalogs for it, and notes their servers for Settings' Overview.
fn apps_round(settings: &Settings, metered: bool, put_off: &PutOff<'_>, waiting: &mut Waiting) {
    let takes = takes_apps(settings, metered);
    let mut words = vec!["update", "--for-everyone", "--unasked"];
    words.push(if takes { "--yes" } else { "--check" });
    let ran = Command::new(Path::new("/system/commands/bundle")).args(&words).output();
    let Ok(output) = ran else { return };
    let text = String::from_utf8_lossy(&output.stdout);
    let summary = text.lines().last().unwrap_or_default().to_string();
    println!("updated: apps: {summary}");
    // Its last line names each catalog that could not be read. While the
    // update server is reached, one that is not is that catalog's trouble.
    let unread = !output.status.success() || waiting.system_unseen && summary.contains("; ");
    waiting.apps_unseen = unread;
    if !takes && let Some((summary, apps)) = apps_to_tell(&text, put_off) {
        println!("updated: {}", apps_notice(&summary, waiting.metered));
        waiting.apps = apps;
    }
}

/// Logs `text` and tells whoever is signed in.
fn tell(text: &str) {
    println!("updated: {text}");
    if let Err(why) = notifyd::send("updated", text, "", Urgency::Normal) {
        println!("updated: cannot tell the consoles: {}", why.message);
    }
}

#[cfg(test)]
mod tests {
    use system_release::rollout::{Advice, Rollout, Withdrawal};

    use super::*;

    #[test]
    fn files_that_are_not_the_releases_are_told_to_every_channel_and_a_staging_failure_is_not() {
        let unverified = not_verified_alert("usr/bin/ls differs");
        assert_eq!(
            (unverified.key.as_str(), unverified.severity),
            ("update-not-verified", Severity::Critical)
        );
        // About none, so that no choice of kinds hides it.
        assert_eq!(unverified.about, None);
        assert_eq!(unverified.invalid(), None);
        let unstaged = not_staged_alert("the disk is full");
        assert_eq!(
            (unstaged.key.as_str(), unstaged.severity),
            ("update-not-staged", Severity::Warning)
        );
        assert_eq!(unstaged.kind(), Some(About::Stopped));
        assert_eq!(unstaged.invalid(), None);
    }

    fn settings(check: Check, unattended: bool, metered: Metered, apps: Apps) -> Settings {
        Settings { check, unattended, metered, apps, ..Settings::default() }
    }

    const NOW_MS: u64 = 1_794_657_630_000;
    const DAY_MS: u64 = 86_400_000;

    /// The reminders of a machine that put off the system's update to
    /// 1.0.0-alpha.2 and the app notes' to 1.3.0, until `until_ms`.
    fn put_off_until(until_ms: u64) -> Later {
        let mut later = Later::default();
        for (item, version) in [("system", "1.0.0-alpha.2"), ("org.example.notes", "1.3.0")] {
            later.put(reminder::Entry {
                item: item.into(),
                version: version.into(),
                until_ms,
                by: 1000,
                at_ms: NOW_MS,
            });
        }
        later
    }

    /// An advisory the update to `release` of the system fixes, and one
    /// the update to `fixed_by` of notes does.
    fn advice(system_fix: Option<&str>, notes_fix: Option<&str>) -> advisories::Advisories {
        let system = system_fix.map(|release| advisories::SystemFlaw {
            id: "DKSA-2026-0007".into(),
            severity: dkv::flaws::Severity::High,
            summary: "A local user can read another user's files".into(),
            aliases: Vec::new(),
            fixed_in: vec![release.into()],
            action: None,
            fix: advisories::Fix::Offered,
            release: Some(release.into()),
        });
        let notes = notes_fix.map(|update| advisories::AppFlaw {
            item: "org.example.notes".into(),
            version: "1.2.0".into(),
            id: "DKSA-2026-0008".into(),
            severity: dkv::flaws::Severity::Medium,
            summary: "Notes leaks a path".into(),
            aliases: Vec::new(),
            fixed_in: vec![update.into()],
            action: None,
            source: "dksa",
            component: None,
            fixed_by_update: Some(update.into()),
        });
        advisories::Advisories {
            system: system.into_iter().collect(),
            apps: notes.into_iter().collect(),
            unchecked: Vec::new(),
            running: Some("1.0.0-alpha.1".into()),
            with_apps: true,
        }
    }

    #[test]
    fn a_check_tells_nothing_of_an_update_put_off_and_tells_of_it_once_it_no_longer_stands() {
        let tomorrow = put_off_until(NOW_MS + DAY_MS);
        let none = advice(None, None);
        let system = || Some("1.0.0-alpha.2".to_string());
        let nothing = || None;
        let at = |now_ms: u64, later: &Later, advice: &advisories::Advisories| {
            let put_off = PutOff { later, advice, now_ms };
            to_tell(system(), nothing, &put_off)
        };
        // Put off: nothing is told. Its time past, it is.
        assert_eq!(at(NOW_MS, &tomorrow, &none), None);
        assert_eq!(at(NOW_MS + DAY_MS - 1, &tomorrow, &none), None);
        let told = Some(Told::System("1.0.0-alpha.2".into()));
        assert_eq!(at(NOW_MS + DAY_MS, &tomorrow, &none), told);
        // An advisory that came after, with the fix in this release, ends it at once.
        assert_eq!(at(NOW_MS, &tomorrow, &advice(Some("1.0.0-alpha.2"), None)), told);
        // One whose fix is another release, does not.
        assert_eq!(at(NOW_MS, &tomorrow, &advice(Some("1.0.0-alpha.3"), None)), None);
        // Advisories that could not be read leave the reminder as it is told.
        let mut unread = advice(None, None);
        unread.unchecked.push(documents::Unchecked::new("security", "the server did not answer"));
        assert_eq!(at(NOW_MS, &tomorrow, &unread), told);
        // A newer release than the one put off is told of, and so is an item put off for none.
        let newer = |later: &Later| {
            let put_off = PutOff { later, advice: &none, now_ms: NOW_MS };
            to_tell(Some("1.0.0-alpha.3".into()), nothing, &put_off)
        };
        assert_eq!(newer(&tomorrow), Some(Told::System("1.0.0-alpha.3".into())));
        assert_eq!(at(NOW_MS, &Later::default(), &none), told);
    }

    #[test]
    fn a_firmware_update_is_told_of_when_the_system_s_is_put_off_and_not_when_its_own_is() {
        let none = advice(None, None);
        let mut later = put_off_until(NOW_MS + DAY_MS);
        let firmware = || Some("2026.3".to_string());
        let put_off = PutOff { later: &later, advice: &none, now_ms: NOW_MS };
        let system = Some("1.0.0-alpha.2".to_string());
        assert_eq!(
            to_tell(system.clone(), firmware, &put_off),
            Some(Told::Firmware("2026.3".into()))
        );
        // The system's is told of first, and then the firmware's is not asked for.
        let empty = Later::default();
        let told = PutOff { later: &empty, advice: &none, now_ms: NOW_MS };
        let never = || panic!("the firmware is not asked for when the system's is told of");
        assert_eq!(
            to_tell(system.clone(), never, &told),
            Some(Told::System("1.0.0-alpha.2".into()))
        );
        later.put(reminder::Entry {
            item: "firmware".into(),
            version: "2026.3".into(),
            until_ms: NOW_MS + DAY_MS,
            by: 1000,
            at_ms: NOW_MS,
        });
        let put_off = PutOff { later: &later, advice: &none, now_ms: NOW_MS };
        assert_eq!(to_tell(system, firmware, &put_off), None);
        assert_eq!(to_tell(None, firmware, &put_off), None);
    }

    /// What `bundle update --for-everyone --check` prints for two apps.
    const APPS_CHECKED: &str = "ID                 INSTALLED  NEWEST  CATALOG\n\
        org.example.notes  1.2.0      1.3.0   dukovo\n\
        org.example.tea    0.9.0      0.9.1   dukovo  (held)\n  held: tea 0.9 is the one the shop uses\n\
        Everyone's bundles update by themselves, daily, since 2026-10-02\n\
        2 to update, 5 up to date";

    #[test]
    fn a_check_tells_of_the_apps_that_are_not_put_off_and_nothing_when_all_are() {
        let none = advice(None, None);
        let told = |later: &Later, advice: &advisories::Advisories, now_ms: u64| {
            apps_to_tell(APPS_CHECKED, &PutOff { later, advice, now_ms }).map(|told| told.0)
        };
        let summary = "2 to update, 5 up to date";
        assert_eq!(told(&Later::default(), &none, NOW_MS).as_deref(), Some(summary));
        // One of the two is put off: the summary counts the other.
        let tomorrow = put_off_until(NOW_MS + DAY_MS);
        assert_eq!(told(&tomorrow, &none, NOW_MS).as_deref(), Some("1 to update"));
        let put_off = PutOff { later: &tomorrow, advice: &none, now_ms: NOW_MS };
        let (_, apps) = apps_to_tell(APPS_CHECKED, &put_off).unwrap();
        assert_eq!(apps, ["org.example.tea 0.9.1"]);
        // Its time past, or an advisory fixed by the update, and it is told of again.
        assert_eq!(told(&tomorrow, &none, NOW_MS + DAY_MS).as_deref(), Some(summary));
        assert_eq!(told(&tomorrow, &advice(None, Some("1.3.0")), NOW_MS).as_deref(), Some(summary));
        // Both put off: nothing.
        let mut both = put_off_until(NOW_MS + DAY_MS);
        both.put(reminder::Entry {
            item: "org.example.tea".into(),
            version: "0.9.1".into(),
            until_ms: NOW_MS + DAY_MS,
            by: 1000,
            at_ms: NOW_MS,
        });
        assert_eq!(told(&both, &none, NOW_MS), None);
        // No table, no notice; a table that cannot be read is told as it was.
        let put_off = PutOff { later: &both, advice: &none, now_ms: NOW_MS };
        assert_eq!(apps_to_tell("0 to update, 7 up to date", &put_off), None);
        let odd = "ID  INSTALLED  NEWEST\nnot an id\n1 to update";
        assert_eq!(apps_to_tell(odd, &put_off), Some(("1 to update".into(), Vec::new())));
    }

    fn said(version: &str, text: &str) -> Reason {
        Reason { version: version.into(), text: text.into(), by: 1000, at_ms: 1_794_000_000_000 }
    }

    fn hold(system: Option<&str>, firmware: Option<&str>) -> online::Hold {
        online::Hold { system: system.map(Into::into), firmware: firmware.map(Into::into) }
    }

    #[test]
    fn a_reason_is_refused_unless_it_is_one_line_of_at_most_200_characters() {
        let run = |words: &[&str]| {
            update(&mut Args::new("update", words.iter().map(OsString::from).collect()))
        };
        for why in ["two\nlines", "a\ttab", "bell\u{7}", &"x".repeat(201), ""] {
            let failed = run(&["hold", "system", "--why", why]).unwrap_err();
            assert!(failed.usage, "{why:?}");
            assert_eq!(failed.message, "--why takes one line of at most 200 characters", "{why:?}");
        }
        // Only a hold takes one, and one that has it before its item as well.
        assert!(run(&["unhold", "system", "--why", "no"]).unwrap_err().usage);
        assert!(run(&["undo", "system", "--why", "no"]).unwrap_err().usage);
        assert!(run(&["hold", "system", "--why"]).unwrap_err().usage);
    }

    #[test]
    fn a_hold_keeps_its_reason_and_the_next_hold_or_unhold_drops_what_no_longer_stands() {
        let nginx = said("1.0.0-alpha.2", "Waiting for the nginx fix");
        let dock = said("2026.3", "The new set breaks the dock");
        let kept = Reasons { system: Some(nginx.clone()), firmware: Some(dock.clone()) };
        let both = hold(Some("1.0.0-alpha.2"), Some("2026.3"));
        // A hold at the version it had, with no reason said, keeps the one it had.
        assert_eq!(reasons_after(&kept, &both, "system", None), kept);
        // A reason said replaces the one there, and only that item's.
        let newer = said("1.0.0-alpha.2", "Still waiting");
        let after = reasons_after(&kept, &both, "system", Some(newer.clone()));
        assert_eq!((after.system.as_ref(), after.firmware.as_ref()), (Some(&newer), Some(&dock)));
        // Held at another version since (or lifted), the reason of the old hold goes.
        let moved = hold(Some("1.0.0-alpha.3"), Some("2026.3"));
        let after = reasons_after(&kept, &moved, "system", None);
        assert_eq!((after.system, after.firmware.as_ref()), (None, Some(&dock)));
        let lifted = hold(None, Some("2026.3"));
        assert_eq!(reasons_after(&kept, &lifted, "system", None).system, None);
        // The reason of a hold made now is for the version it was made at.
        let fresh = said("1.0.0-alpha.3", "New hold");
        let after = reasons_after(&kept, &moved, "system", Some(fresh.clone()));
        assert_eq!(after.system, Some(fresh));
    }

    #[test]
    fn a_canary_checks_every_hour_and_any_other_machine_once_a_day() {
        let canary = Settings { canary: true, ..Settings::default() };
        assert_eq!(every(&canary), Duration::from_hours(1));
        assert_eq!(every(&Settings::default()), Duration::from_hours(24));
        // The name alone, which `canary = true` makes a canary of, changes nothing.
        let named = Settings { canary_name: Some("ref-box".into()), ..Settings::default() };
        assert_eq!(every(&named), Duration::from_hours(24));
    }

    #[test]
    fn netd_s_metered_file_is_read_by_its_first_line() {
        assert!(says_metered("yes\nnet0 yes\n"));
        assert!(!says_metered("no\nnet0 no\nnet1 yes\n"));
        assert!(!says_metered(""));
        assert!(!says_metered("maybe\n"));
        assert!(!says_metered("\nyes\n"));
    }

    #[test]
    fn a_metered_connection_holds_back_what_is_downloaded() {
        let (wait, download) = (Metered::Wait, Metered::Download);
        for check in [Check::Notify, Check::Download] {
            for unattended in [false, true] {
                let on = |metered, setting| {
                    choice(&settings(check, unattended, setting, Apps::Notify), metered)
                };
                // Off a metered connection updated does as it always did.
                let usual = match (unattended, check) {
                    (true, _) => Choice::Stage,
                    (false, Check::Download) => Choice::Download,
                    (false, _) => Choice::Tell,
                };
                assert_eq!(on(false, wait), usual);
                assert_eq!(on(false, download), usual);
                // On one it waits, unless the settings say to download.
                assert_eq!(on(true, wait), Choice::Wait);
                assert_eq!(on(true, download), usual);
            }
        }
    }

    #[test]
    fn apps_are_not_updated_on_a_metered_connection_that_waits() {
        let takes = |apps, metered, setting| {
            takes_apps(&settings(Check::Notify, false, setting, apps), metered)
        };
        assert!(takes(Apps::Auto, false, Metered::Wait));
        assert!(!takes(Apps::Auto, true, Metered::Wait));
        assert!(takes(Apps::Auto, true, Metered::Download));
        assert!(!takes(Apps::Notify, false, Metered::Wait));
        assert!(!takes(Apps::Notify, true, Metered::Download));
    }

    #[test]
    fn what_waits_is_said_with_why() {
        let wait = system_notice("0.17.0", Choice::Wait);
        assert!(wait.starts_with("An update to Dukovo 0.17.0 is ready to download."));
        assert!(wait.contains("metered") && wait.contains("`elevate update apply`"));
        assert_eq!(
            system_notice("0.17.0", Choice::Tell),
            "Dukovo 0.17.0 is ready: `elevate update apply` stages it"
        );
        assert!(firmware_notice("2026.3", Choice::Wait).contains("metered"));
        assert!(!firmware_notice("2026.3", Choice::Download).contains("metered"));
        assert!(apps_notice("2 apps", true).contains("metered"));
        assert_eq!(
            apps_notice("2 apps", false),
            "app updates are ready: 2 apps; `update apply` takes them"
        );
    }

    #[test]
    fn a_staged_release_withdrawn_or_held_is_not_restarted_into() {
        let version = || "0.16.0".to_string();
        let rollout = |held: Option<&str>| Rollout {
            release: version(),
            wave: 2,
            held: held.map(str::to_string),
        };
        let withdrawal = Withdrawal {
            release: version(),
            reason: "it loses files".into(),
            advice: Advice::Stay,
        };
        assert_eq!(
            since(version(), Some(withdrawal), Some(rollout(Some("paused")))),
            Some(Since::Withdrawn { version: version(), reason: "it loses files".into() })
        );
        assert_eq!(
            since(version(), None, Some(rollout(Some("paused: a disk check")))),
            Some(Since::Held { version: version(), why: "paused: a disk check".into() })
        );
        assert_eq!(since(version(), None, Some(rollout(None))), None);
        assert_eq!(since(version(), None, None), None);
    }
}
