// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sysupdate(8): Dukovo's atomic updates (ADRs 0451 to 0454). The system
//! runs from one of two read-only slots, `@system.a` and `@system.b`, on
//! its Btrfs root; an update is built into the other, the spare, while
//! the system runs (`stage`), and starts at the next restart, with three
//! tries to prove itself to the health check (`health`, a service). One
//! that does not falls back to the version before it, with its settings.
//! Updates come from the update server through the channel this system
//! follows (`check`, `download`, `channel`, ADR 0466), or from a
//! repository folder or an update file the owner names. `status` says
//! which slot runs and what the other holds, `unstage` takes a staged
//! update back, `rollback` makes the previous version the one that
//! starts, and `verify` reads the running slot back against its signed
//! list. `firmware` stages the optional firmware package's sets the
//! same way, each a slot of its own (ADR 0468). Which slot starts is the slot state on the EFI
//! system partitions, which GRUB's menu reads and counts the tries in
//! (`place`).
//!
//! When an update will not stage, `sysupdate stage` says why in one line:
//! start there. When one fell back, the health check's line in the log
//! (`log sysupdate`) says what failed, and the settings it had
//! are kept in `@snapshots/update/settings-failed`.

pub(crate) mod bisect;
pub(crate) mod canary;
pub(crate) mod checked;
mod devices;
mod documents;
pub(crate) mod esp_slot;
pub(crate) mod firmware;
pub mod health;
pub(crate) mod held;
pub(crate) mod keep_boot;
pub(crate) mod keep_rescue;
pub(crate) mod later;
mod older;
pub(crate) mod online;
pub(crate) mod place;
pub(crate) mod reasons;
pub(crate) mod request;
pub(crate) mod space;
pub(crate) mod speech_file;
pub(crate) mod stage;
pub(crate) mod starts;
pub(crate) mod verify;

use std::path::{Path, PathBuf};

use slots::Slot;
use slots::restore;

use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail};

/// sysupdate(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let usage = || {
        util::usage(
            "say status, check, download, stage, unstage, rollback, verify, channel, firmware, \
             canary or health"
                .into(),
        )
    };
    let Some(action) = args.subcommand() else { return Err(usage()) };
    let action = action.to_str().unwrap_or_default().to_string();
    if action == "firmware" {
        return firmware::main(args);
    }
    if action == "canary" {
        return canary::main(args);
    }
    let (mut version, mut stop, mut repo, mut asked_in) = (None, None, None, None);
    let mut keep = Keep::Unsaid;
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" && action == "status" => json = true,
            Arg::Long(name)
                if name == "version"
                    && matches!(action.as_str(), "stage" | "check" | "download") =>
            {
                version = Some(args.text()?);
            }
            // What the sysupdate-stage service goes by (ADR 0473).
            Arg::Long(name) if name == "request" && action == "stage" => {
                asked_in = Some(PathBuf::from(args.value()?));
            }
            // For the boot tests: stop where a power cut is to fall.
            Arg::Long(name) if name == "test-stop-after" && action == "stage" => {
                stop = match args.text()?.as_str() {
                    "build" => Some(stage::Stop::Built),
                    other => return Err(util::usage(format!("no step called {other}"))),
                };
            }
            Arg::Long(name) if name == "settings-from-before" && action == "rollback" => {
                keep = Keep::FromBefore;
            }
            Arg::Long(name) if name == "keep-settings" && action == "rollback" => {
                keep = Keep::Today;
            }
            Arg::Operand(path)
                if matches!(action.as_str(), "stage" | "channel" | "verify") && repo.is_none() =>
            {
                repo = Some(PathBuf::from(path));
            }
            other => return Err(args.unknown(&other)),
        }
    }
    match action.as_str() {
        "status" => status(json),
        "stage" => {
            if let Some(file) = &asked_in {
                if version.is_some() || repo.is_some() || stop.is_some() {
                    return Err(util::usage(
                        "stage --request takes no other option or operand".into(),
                    ));
                }
                return request::serve(file);
            }
            let root = place::root()?;
            let asked = stage::Asked { repo: repo.as_deref(), version: version.as_deref(), stop };
            stage::stage(&root, &asked).map(|()| 0)
        }
        "check" => check(version.as_deref(), false),
        "download" => check(version.as_deref(), true),
        "channel" => channel(repo.as_deref().and_then(|p| p.to_str())),
        "unstage" => unstage(),
        "verify" => verify::main(repo.as_deref()),
        "rollback" => rollback(keep),
        "health" => health::run(),
        _ => Err(usage()),
    }
}

/// `sysupdate status`: which slot runs, what each holds, and what starts
/// next; with `json`, as the document sysupdate(8) describes.
fn status(json: bool) -> Result<i32, Fail> {
    let root = place::root()?;
    let facts = read_facts(&root)?;
    if json {
        let settings = online::Settings::load()?;
        return crate::json::print(&documents::Status::of(&facts, &settings, online::wave_kept()))
            .map(|()| 0);
    }
    say_status(&facts);
    Ok(0)
}

/// What `sysupdate status` says, read from the slots, the slot state and
/// the files the health check and a stage keep, which a canary's report
/// reads as well (ADR 0533).
fn read_facts(root: &place::Root) -> Result<documents::Facts, Fail> {
    let (copies, state) = place::state(root)?;
    Ok(documents::Facts {
        running: root.running,
        state,
        slots: [Slot::A, Slot::B].map(|slot| documents::SlotFacts {
            slot,
            exists: root.slot(slot).exists(),
            version: root.about(slot).map(|about| about.version),
            firmware: firmware::named(&root.slot(slot)).map(|named| named.set),
        }),
        health: std::fs::read_to_string(health::LAST)
            .ok()
            .and_then(|text| documents::Health::parse(&text)),
        update: stage::about_update(root).map(|about| {
            let get = |key: &str| about.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
            documents::Update {
                from: get("from"),
                to: get("to"),
                slot: get("slot"),
                staged: get("staged").and_then(|at| at.parse().ok()),
                restored: stage::restored(root),
            }
        }),
        rescue: keep_rescue::held(),
        waiting: held::Waiting::read(Path::new(held::FOLDER)),
        partitions: copies
            .iter()
            .map(|copy| documents::Partition {
                name: copy.partition.clone(),
                generation: copy.newest().map(|(newest, _)| newest.generation),
            })
            .collect(),
    })
}

/// What `sysupdate status` prints for `facts`.
fn say_status(facts: &documents::Facts) {
    let state = &facts.state;
    let letter = |slot: Slot| slot.letter().to_ascii_uppercase();
    let held = |slot: Slot| &facts.slots[usize::from(slot == Slot::B)];
    let version = |slot: Slot| match (&held(slot).version, &held(slot).firmware) {
        (None, _) => "nothing".to_string(),
        (Some(version), None) => format!("Dukovo {version}"),
        (Some(version), Some(set)) => format!("Dukovo {version}, firmware {set}"),
    };
    println!("Running:  slot {}, {}", letter(facts.running), version(facts.running));
    for slot in [Slot::A, Slot::B] {
        let what = if !held(slot).exists {
            "empty".to_string()
        } else if state.trying == Some(slot) && state.tries > 0 {
            format!("{}, an update being tried: {} tries left", version(slot), state.tries)
        } else if state.trying == Some(slot) {
            format!("{}, an update that did not prove itself", version(slot))
        } else if state.default == slot {
            format!("{}, the default", version(slot))
        } else if state.previous == Some(slot) {
            format!("{}, the previous version", version(slot))
        } else {
            format!("{}, not started", version(slot))
        };
        println!("Slot {}:   {what}", letter(slot));
    }
    let (next, fallback) = state.starts();
    let then = match fallback {
        Some(update) => format!(", as the update in slot {} has no tries left", letter(update)),
        None => String::new(),
    };
    println!("Next start: slot {}{then}", letter(next));
    if let Some(slot) = state.boot {
        println!(
            "Not seen through: the start of slot {}; the boot menu shows at the next start",
            letter(slot)
        );
    }
    if let Some(health) = &facts.health {
        let result = if health.passed { "passed" } else { "failed" };
        let when = health.time.map_or_default(|s| util::local_time(s, "%Y-%m-%d %H:%M"));
        println!("Last health check: {result}, {when}: {}", health.detail);
    }
    if let Some(update) = &facts.update {
        let say = |text: &Option<String>| text.clone().unwrap_or_else(|| "?".into());
        let restored =
            if update.restored { "; a fallback put the settings from before it back" } else { "" };
        println!(
            "Last update: {} to {} in slot {}{restored}",
            say(&update.from),
            say(&update.to),
            say(&update.slot).to_ascii_uppercase()
        );
    }
    let partitions: Vec<String> = facts
        .partitions
        .iter()
        .map(|part| match part.generation {
            Some(generation) => format!("{} (generation {generation})", part.name),
            None => format!("{} (no whole copy)", part.name),
        })
        .collect();
    println!("Slot state: on {}", partitions.join(", "));
    // What Rescue was last written from or found to hold (ADR 0543).
    match keep_rescue::held() {
        Some(version) => println!("Rescue: Dukovo {version}"),
        None => println!("Rescue: not written since the install"),
    }
    say_waiting(&facts.waiting);
}

/// What waits for the owner's signature, one line each, and how to sign.
fn say_waiting(waiting: &held::Waiting) {
    if waiting.is_empty() {
        return;
    }
    if let Some(update) = &waiting.update {
        println!(
            "Held for the owner's signature: an update, {}, not offered yet",
            update.describe()
        );
    }
    if let Some(version) = &waiting.boot_manager {
        println!("Held for the owner's signature: the boot manager of Dukovo {version}");
    }
    if let Some(version) = &waiting.rescue {
        println!("Held for the owner's signature: Rescue of Dukovo {version}");
    }
    println!("Run `secureboot sign` to sign what is held and finish it");
}

/// `sysupdate check` and `download`: what the update server offers this
/// system, and how much of it this system lacks; `download` then fetches
/// that, for the next `sysupdate stage`.
pub(crate) fn check(version: Option<&str>, download: bool) -> Result<i32, Fail> {
    check_offering(version, download).map(|(status, _)| status)
}

/// As [`check`], and the version of the update the channel offers when
/// this system takes it, which `update check` asks whether is put off.
///
/// # Errors
///
/// When the system cannot be checked.
pub(crate) fn check_offering(
    version: Option<&str>,
    download: bool,
) -> Result<(i32, Option<String>), Fail> {
    let root = place::root()?;
    let running = stage::running_version(&root)?;
    let settings = online::Settings::load()?;
    let mut client = online::Client::connect(settings)?;
    if let Some(said) = online::keep_signatures(&mut client) {
        println!("sysupdate: {said}");
    }
    let (release, offered) = match online::plan(&mut client, &running, version)? {
        online::Plan::Current { offered } => {
            let compared = slots::version::Version::parse(&offered)
                .zip(slots::version::Version::parse(&running))
                .map_or(std::cmp::Ordering::Equal, |(offered, running)| offered.cmp(&running));
            let then = if compared == std::cmp::Ordering::Less {
                format!(", older than this system's {running}: nothing to do until it passes it")
            } else {
                ", which this system runs: it is up to date".into()
            };
            println!("sysupdate: {}{then}", online::offers(&client.settings, version, &offered));
            return Ok((0, None));
        }
        online::Plan::Waiting { offered, day, held } => {
            let offers = online::offers(&client.settings, version, &offered);
            println!("sysupdate: {offers}; this system runs Dukovo {running}");
            for line in online::waiting(&offered, day, held.as_deref()) {
                println!("sysupdate: {line}");
            }
            return Ok((0, None));
        }
        online::Plan::Withdrawn { offered, reason } => {
            println!("sysupdate: Dukovo {offered} was withdrawn: {reason}; nothing to do");
            return Ok((0, None));
        }
        online::Plan::Held { offered, held } => {
            let offers = online::offers(&client.settings, version, &offered);
            println!(
                "sysupdate: {offers}; it is held back, as Dukovo {held} is: `update unhold system` \
                 lifts the hold"
            );
            // Why, only where the hold keeps a reason.
            if let Some(reason) = reasons::Reasons::read().standing("system", Some(&held)) {
                println!("  held: {}", reason.text);
            }
            return Ok((0, None));
        }
        online::Plan::Update { offered, from, release } => {
            println!(
                "sysupdate: {}; this system runs Dukovo {running}",
                online::offers(&client.settings, version, &offered)
            );
            if release.version != offered {
                println!(
                    "sysupdate: Dukovo {offered} updates only from {from} on: Dukovo {} comes first",
                    release.version
                );
            }
            (release, offered)
        }
    };
    let needed = online::needed(&root.slot(root.running), &release)?;
    if !download {
        println!(
            "sysupdate: Dukovo {} needs {} files this system lacks, {}; sysupdate stage fetches \
             and stages it",
            release.version,
            needed.fetch.len(),
            online::mib(needed.bytes)
        );
        return Ok((0, Some(offered)));
    }
    let fetched = online::fetch(&client, &needed)?;
    println!(
        "sysupdate: fetched {} files of Dukovo {}, {}, and copied {}; sysupdate stage stages it",
        fetched.fetched,
        release.version,
        online::mib(fetched.bytes),
        fetched.copied
    );
    Ok((0, Some(offered)))
}

/// `sysupdate channel [NAME]`: the channel this system follows, or, with
/// a name, follows from now on.
fn channel(name: Option<&str>) -> Result<i32, Fail> {
    let mut settings = online::Settings::load()?;
    let Some(name) = name else {
        println!("Channel: {}", settings.channel);
        println!("Server:  {}", settings.server);
        return Ok(0);
    };
    online::check_channel(name).map_err(util::usage)?;
    settings.channel = name.to_string();
    settings.save()?;
    println!(
        "sysupdate: this system follows the {name} channel from now on; it never goes back to an \
         older version: it waits until the channel passes the one it runs"
    );
    Ok(0)
}

/// `sysupdate unstage`: the staged update is not tried; it stays in its
/// slot until the next stage.
pub(crate) fn unstage() -> Result<i32, Fail> {
    let root = place::root()?;
    let _lock = place::lock()?;
    let (copies, state) = place::state(&root)?;
    let folder = Path::new(held::FOLDER);
    // An update held for the owner's signature is not offered yet, so the
    // slot state names no update; the note is what there is to remove.
    if let Some(waiting) = held::update(folder) {
        held::clear(folder, held::UPDATE).map_err(|err| util::failed(&folder.display(), err))?;
        println!(
            "sysupdate: {} will not be offered; {} goes on starting",
            waiting.describe(),
            place::named(&root, root.running)
        );
        if state.trying.is_none() {
            return Ok(0);
        }
    }
    let update = state.trying;
    let next = state.unstage(root.running).map_err(|why| fail(why.to_string()))?;
    place::write(&copies, next)?;
    if let Some(slot) = update {
        println!(
            "sysupdate: {} will not be tried; {} goes on starting",
            place::named(&root, slot),
            place::named(&root, root.running)
        );
    }
    Ok(0)
}

/// Which settings a rollback starts the previous version with (ADR
/// 0454).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    /// Today's, unless the previous version is older than the release
    /// before the running one: then the owner is asked to choose.
    Unsaid,
    /// Today's, whatever the previous version is (`--keep-settings`).
    Today,
    /// Those from before the update, put back at the next start as a
    /// fallback puts them back (`--settings-from-before`).
    FromBefore,
}

/// `sysupdate rollback`: the previous version starts from the next
/// restart on, with the settings as they are, or, `keep` says, with
/// those from before the update. The rule that a version reads what the
/// release after it writes covers one step (ADR 0454), so a rollback
/// past a release between the two asks which first.
pub(crate) fn rollback(keep: Keep) -> Result<i32, Fail> {
    let root = place::root()?;
    let _lock = place::lock()?;
    let (copies, state) = place::state(&root)?;
    let next = state.rollback().map_err(|why| fail(why.to_string()))?;
    if !root.slot(next.default).join("startup/radix").exists() {
        return Err(fail(format!(
            "slot {} has no kernel to start",
            next.default.letter().to_ascii_uppercase()
        )));
    }
    let version = |slot| root.about(slot).map(|about| about.version);
    let (previous, running) = (version(next.default), version(root.running));
    // The update's snapshot of the settings belongs to the previous
    // version when the update went from it into the slot that runs.
    let about = stage::about_update(&root).unwrap_or_default();
    let said = |key: &str| about.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    let before = previous.is_some()
        && said("from") == previous
        && said("slot").as_deref() == Some(root.running.letter())
        && root.path(restore::UPDATE).join(restore::BEFORE_SETTINGS).is_dir()
        && !stage::restored(&root);
    let asked = root.path(restore::UPDATE).join(restore::ASKED);
    match keep {
        Keep::FromBefore if !before => {
            return Err(fail(format!(
                "there are no settings from before the update to {} to put back",
                place::named(&root, next.default)
            )));
        }
        Keep::FromBefore => {
            std::fs::write(&asked, format!("{}\n", next.default.letter()))
                .map_err(|err| util::failed(&asked.display(), err))?;
        }
        Keep::Unsaid | Keep::Today => {
            let _ = std::fs::remove_file(&asked);
        }
    }
    if keep == Keep::Unsaid
        && let (Some(previous), Some(running)) = (&previous, &running)
    {
        let between = online::releases_between(previous, running);
        if !between.is_empty() {
            let since = said("staged").map_or_else(String::new, |at| {
                format!(" since {}", util::local_time(at.parse().unwrap_or(0), "%Y-%m-%d"))
            });
            let fix = if before {
                format!(
                    "`sysupdate rollback --settings-from-before` puts back the settings from \
                     before the update, and keeps those changed{since} aside; "
                )
            } else {
                String::new()
            };
            return Err(fail(format!(
                "Dukovo {previous} is older than the release before Dukovo {running} ({}), so it \
                 may not read the settings as Dukovo {running} wrote them: {fix}`sysupdate \
                 rollback --keep-settings` keeps them as they are",
                between.join(", ")
            )));
        }
    }
    if keep != Keep::FromBefore {
        older::take_back(&root, next.default, before)?;
    }
    place::write(&copies, next)?;
    println!(
        "sysupdate: {} starts from the next restart on; restart to go back to it",
        place::named(&root, next.default)
    );
    if keep == Keep::FromBefore {
        println!(
            "sysupdate: the settings from before the update come back at that start; today's are \
             kept in /{}/{}",
            restore::UPDATE,
            restore::FAILED_SETTINGS
        );
    } else if before {
        println!(
            "sysupdate: the settings stay as they are; `sysupdate rollback \
             --settings-from-before` puts back those from before the update instead"
        );
    }
    Ok(0)
}
