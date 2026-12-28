// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `sysupdate health`: the health check, a service Spark starts at every
//! boot (ADR 0453). It removes a slot a stage left half built, then
//! watches the essential services through Spark's control socket. An
//! update being tried proves itself when they have run for two minutes
//! without a restart, the required checks of health.toml(5) pass, the
//! firmware set it names loaded, and every device the last good start
//! had is there (ADR 0468); any other start is seen through once each of
//! its services has run for a few seconds since it last started, which
//! one that ends at once and is started again never has, and what is
//! wrong with its firmware or devices is only logged. Each start seen through keeps its devices as the record the
//! next try is held to ([`super::devices`]). Each start has a record,
//! begun as the check begins and finished with its outcome
//! ([`super::starts`], ADR 0500), and each failure names its error ID.
//! The result goes into
//! the slot state on every EFI system partition: a proved update becomes
//! the default, and one that failed gives up its tries, and the machine
//! restarts into the version before it. The start after a fallback holds
//! the release it fell back from (UPD-105), so that a machine that
//! updates by itself does not stage it again; and a wanted check that
//! fails while an update is tried is told to alertd as an event (UPD-104).

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slots::state::Checked;
use slots::version::Version;
use spark_api::show::{self, HealthState::Failing, State};
use toml_edit::DocumentMut;

use super::place::{self, BUILDING, Root};
use super::starts::{self, Item, Outcome};
use super::{bisect, devices, firmware, online};
use crate::alerts::client::{self as alerts, Screen};
use crate::alerts::protocol::{About, Alert, Severity};
use crate::power;
use crate::settings_edit;
use crate::subvolume;
use crate::troubleshoot::Hit;
use crate::util::Fail;

/// health.toml(5), in the settings.
pub(crate) const CONFIG: &str = "/system/settings/sysupdate/health.toml";

/// What became of the CPU microcode GRUB handed the kernel
/// (radix-sysfs(5)).
const MICROCODE: &str = "/kernel/firmware/microcode";

/// Where the last result is kept, for `sysupdate status`.
pub const LAST: &str = "/system/state/sysupdate/health";

/// What the sign-in screens show of a failed start until the next start
/// (ADR 0501), which consoled(8) reads.
pub const NOTICE: &str = "/system/live/sysupdate/failure";

/// The record that the hold of a release came from its fallback, which
/// `update check --json` and `update settings --json` read for
/// `held_because` (update(8)), and `update unhold system` removes.
pub const HELD: &str = "/system/state/sysupdate/held.json";

/// How often Spark is asked.
const EVERY: Duration = Duration::from_secs(2);

/// How many restarts of an essential service fail the check at once.
const RESTARTS: u64 = 3;

/// The most seconds each essential service of a start that is not an
/// update being tried must have run, since Spark last started it, before
/// the start is seen through: `stable` if that is less. Seeing them run
/// once is not enough, since a service that ends at once runs for a
/// moment each time Spark starts it again; while the check waits, it
/// restarts enough to fail it.
const SEEN_STEADY: u64 = 10;

/// How long the health check waits for a stage that holds the slot
/// state's lock, in seconds.
const STAGE_WAIT: u64 = 30 * 60;

/// How long the check waits for alertd, which may start after it, to tell
/// it of a failed start.
const ALERTD_WAIT: Duration = Duration::from_secs(60);

/// The longest a start seen through waits for its services to settle
/// before its times are kept: a service that is not ready by then is
/// kept as not ready.
const SETTLE_WAIT: Duration = Duration::from_secs(120);

/// health.toml(5).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// The services the system needs, by name: each that is turned on
    /// must be running.
    essential: Option<Vec<String>>,
    /// Seconds the essential services must run without a restart before
    /// an update counts as proved.
    stable: Option<u64>,
    /// The most seconds an update has to get there.
    deadline: Option<u64>,
    #[serde(default)]
    check: Vec<CheckFile>,
}

/// One `[[check]]`: a command that passes by exiting with 0.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckFile {
    name: String,
    command: Vec<String>,
    /// Whether an update fails when it fails; a wanted check is only
    /// logged.
    #[serde(default)]
    required: bool,
    /// Seconds it may take.
    timeout: Option<u64>,
}

/// What the health check goes by.
#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub essential: Vec<String>,
    pub stable: u64,
    pub deadline: u64,
    pub checks: Vec<Check>,
}

/// A check of health.toml(5).
#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub command: Vec<String>,
    pub required: bool,
    pub timeout: u64,
}

impl Default for Config {
    /// What the check goes by without health.toml: the services an
    /// administrator needs to reach the machine and read its log.
    fn default() -> Config {
        Config {
            essential: ["logd", "authd", "consoled", "netd", "sshd"].map(String::from).to_vec(),
            stable: 120,
            deadline: 600,
            checks: Vec::new(),
        }
    }
}

impl Config {
    /// health.toml's text, read.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn parse(text: &str) -> Result<Config, String> {
        let file: File = toml::from_str(text).map_err(|err| err.to_string())?;
        let default = Config::default();
        let mut checks = Vec::new();
        for check in file.check {
            if check.command.is_empty() {
                return Err(format!("the check {} has no command", check.name));
            }
            checks.push(Check {
                name: check.name,
                command: check.command,
                required: check.required,
                timeout: check.timeout.unwrap_or(60),
            });
        }
        Ok(Config {
            essential: file.essential.unwrap_or(default.essential),
            stable: file.stable.unwrap_or(default.stable),
            deadline: file.deadline.unwrap_or(default.deadline),
            checks,
        })
    }

    /// The settings' health.toml, or the defaults, with a word why.
    pub fn load() -> Config {
        let (config, why) = Config::read();
        if let Some(why) = why {
            println!("sysupdate: {why}");
        }
        config
    }

    /// The settings' health.toml, or the defaults and why, which a caller
    /// with output of its own, `troubleshoot --json` say, reports as it
    /// reports the rest. A file that is not there is no fault: the
    /// defaults are the settings then.
    #[must_use]
    pub fn read() -> (Config, Option<String>) {
        match std::fs::read_to_string(CONFIG) {
            Ok(text) => match Config::parse(&text) {
                Ok(config) => (config, None),
                Err(why) => {
                    (Config::default(), Some(format!("{CONFIG}: {why}; going by the defaults")))
                }
            },
            Err(_) => (Config::default(), None),
        }
    }
}

/// How the essential services are, at one look.
#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    /// All that are turned on run, with these restarts.
    Running(Vec<u64>),
    /// These do not run yet, or fail their health checks and may recover.
    Waiting(Vec<String>),
    /// One keeps failing, or ended for good in failure: which, and why.
    Failing(String, String),
}

/// Why a start failed its health check: in words, ending with the error
/// ID, and the essential service, or `check NAME` for a required check,
/// that failed it, where one did.
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub why: String,
    pub failing: Option<String>,
}

impl Failure {
    /// A failure no one service or check is named for.
    fn of(why: String) -> Failure {
        Failure { why, failing: None }
    }
}

/// The essential services of `essential` among `services`, as Spark's
/// `show` describes them: those it has no file for, are turned off, are
/// off as meant (a driver the kernel left no cards), or ended well for
/// good (a setup step, or a service whose `restart` lets it end) do not
/// count. One that runs but fails its health check
/// (ADR 0470) does not run yet, and fails the check once it has
/// restarted RESTARTS times; one Spark gave up on fails it at once.
pub fn look(essential: &[String], services: &[show::Service]) -> Look {
    let ended_well = |s: &show::Service| match s.state {
        // One that waits for a connection, which starts it, is as it is
        // meant to be (ADR 0477).
        State::Disabled | State::Done | State::Listening => true,
        State::Stopped if s.off_as_meant => true,
        State::Stopped => s.why.is_none() && s.last_status.is_none_or(|status| status == 0),
        _ => false,
    };
    let counted: Vec<&show::Service> = essential
        .iter()
        .filter_map(|name| services.iter().find(|s| &s.name == name))
        .filter(|service| !ended_well(service))
        .collect();
    let unhealthy = |s: &show::Service| s.health.as_ref().is_some_and(|h| h.state == Failing);
    if let Some(service) = counted.iter().find(|s| s.state == State::Failed) {
        let why = service.why.as_deref().unwrap_or("it failed to start");
        let name = service.name.clone();
        return Look::Failing(name, format!("Spark gave up on {}: {why}", service.name));
    }
    if let Some(service) = counted.iter().find(|s| u64::from(s.restarts) >= RESTARTS) {
        let name = &service.name;
        return Look::Failing(
            name.clone(),
            match service.health.as_ref().filter(|_| unhealthy(service)) {
                Some(health) => {
                    let last = health.last_failure.as_deref().unwrap_or("no reason given");
                    format!("{name} fails its health check: {last}")
                }
                None => format!("{name} has restarted {} times", service.restarts),
            },
        );
    }
    if let Some(service) = counted.iter().find(|s| s.state == State::Stopped) {
        let name = &service.name;
        return Look::Failing(
            name.clone(),
            match (&service.why, service.last_status) {
                (Some(why), _) => format!("{name} does not run: {why}"),
                (None, Some(status)) => format!("{name} ended, with status {status:#x}"),
                (None, None) => format!("{name} ended"),
            },
        );
    }
    let waiting: Vec<String> = counted
        .iter()
        .filter(|s| s.state != State::Running || unhealthy(s))
        .map(|s| s.name.clone())
        .collect();
    if waiting.is_empty() {
        Look::Running(counted.iter().map(|s| u64::from(s.restarts)).collect())
    } else {
        Look::Waiting(waiting)
    }
}

/// The health check: the service's program.
///
/// # Errors
///
/// If the slot state cannot be read or written.
pub fn run() -> Result<i32, Fail> {
    let root = match place::root() {
        Ok(root) => root,
        Err(why) => {
            println!("sysupdate: {}; no health check", why.message);
            return Ok(0);
        }
    };
    remove_half_built(&root);
    let line = std::fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    let trial = slots::cmdline::parse(&line).trial;
    let begun = starts::begin_in(
        Path::new(starts::DIR),
        Path::new(starts::LIVE),
        root.running.letter(),
        trial,
        start_items(&root),
        i64::try_from(crate::util::now_ns() / 1_000_000_000).unwrap_or(0),
    );
    if let Err(err) = &begun {
        println!("sysupdate: cannot keep the record of this start: {err}");
    }
    let (_, state) = place::state(&root)?;
    let trying = state.trying == Some(root.running);
    let config = Config::load();
    let named = place::named(&root, root.running);
    if trying {
        println!(
            "sysupdate: {named} is an update being tried: it proves itself when its essential \
             services run for {} seconds",
            config.stable
        );
    }
    // What the update made of edited settings is there to read at the first
    // sign-in, which may come before the verdict.
    let edited = settings_told();
    crate::sign_in_notices::put("settings", &edited);
    let mut wanted = Vec::new();
    let result = watch(&config, trying)
        .and_then(|()| sign_in(&config))
        .and_then(|()| checks(&config, &mut wanted))
        .and_then(|()| hardware(&root, trying));
    let passed = result.is_ok();
    if passed {
        devices::record(&devices::present(&root));
    }
    if let Err(failure) = &result {
        println!("sysupdate: {named} failed its health check: {}", failure.why);
    }
    record(&named, &result);
    // The verdict is kept at once, with the times so far: the notice of a
    // failed start, the slot state and Rescue's count follow from it, and
    // a restart soon after must not find the start unfinished.
    let this = begun.ok().and_then(|start| {
        let outcome = if passed { Outcome::Good } else { Outcome::Failed };
        let failure = result.as_ref().err();
        let why = failure.map(|failure| failure.why.as_str());
        let failing = failure.and_then(|failure| failure.failing.as_deref());
        finish(start, outcome, why, failing, starts::Times::now(starts::signed_in()))
    });
    verdict(&root, &named, passed, trial, this.as_ref())?;
    // An update that stays is told of the wanted checks it failed, after
    // the verdict, which waiting for alertd must not hold up. A start
    // that is no try only logged them.
    if trying && passed {
        let version = root.about(root.running).map_or_else(|| named.clone(), |about| about.version);
        for (name, why) in &wanted {
            tell_alertd(&wanted_alert(&version, name, why), Screen::Tell);
        }
    }
    // The settings are told of once, by a start that stays: a fallback puts
    // back those from before the update, and this file with them.
    if passed && !edited.is_empty() {
        tell_alertd(&settings_alert(&edited), Screen::Shown);
        if let Err(err) = std::fs::remove_file(told_path()) {
            println!("sysupdate: cannot remove {}: {err}", told_path().display());
        }
    }
    // A start seen through is timed again once its services settle, which
    // can take two minutes: after the verdict, with the slot state's lock
    // let go, so that neither the verdict nor a stage waits for it.
    if let Some(this) = this.filter(|_| passed)
        && let Some(this) =
            finish(this, Outcome::Good, None, None, starts::Times::settled(SETTLE_WAIT))
    {
        println!("sysupdate: kept the times of start {}, which startup shows", this.number);
        // A start that settled later than starting usually does, is told.
        if let Some(text) = crate::startup::slow_notice(&starts::all(), &this) {
            println!("sysupdate: {text}");
            let more = "startup says more";
            if let Err(why) =
                crate::notifyd::send("sysupdate", &text, more, crate::notifyd::Urgency::Normal)
            {
                println!("sysupdate: cannot tell the consoles: {}", why.message);
            }
        }
    }
    Ok(0)
}

/// Keeps `start`'s record finished with `outcome`, why it failed and the
/// service `failing`, and `times`, saying what went wrong.
fn finish(
    start: starts::Start,
    outcome: Outcome,
    why: Option<&str>,
    failing: Option<&str>,
    times: Result<starts::Times, String>,
) -> Option<starts::Start> {
    let times = times
        .inspect_err(|why| println!("sysupdate: cannot take the times of this start: {why}"))
        .ok();
    starts::finish_in(Path::new(starts::DIR), start, outcome, why, failing, times)
        .inspect_err(|err| println!("sysupdate: cannot keep the record of this start: {err}"))
        .ok()
}

/// Follows the health check's result, `passed`, for the slot that runs,
/// `named`, whose start's record is `this`: tells of a failed start,
/// writes the slot state, sets Rescue's count back, restarts into the
/// other slot when an update gives up its tries, and takes changes
/// bisect's next step when this start is its try `trial`.
///
/// # Errors
///
/// If the slot state cannot be read or written.
fn verdict(
    root: &Root,
    named: &str,
    passed: bool,
    trial: Option<u8>,
    this: Option<&starts::Start>,
) -> Result<(), Fail> {
    // Naming a failed start's likely cause reads its log and can take
    // seconds, so it is done before the lock, which a stage waits on, for
    // the start the notice would be of as the slot state is now.
    let records = starts::all();
    let (_, now) = place::state(root)?;
    let (_, would) = now.checked(root.running, passed);
    let cause = noticed(&records, this, would)
        .filter(|_| trial.is_none())
        .map(|failed| (failed.number, crate::troubleshoot::likely_cause(&records, failed)));
    // A stage takes minutes at most.
    let lock = place::lock_within(Duration::from_secs(STAGE_WAIT))?;
    let (copies, state) = place::state(root)?;
    let (next, checked) = state.checked(root.running, passed);
    let likely = |failed: &starts::Start| {
        cause
            .as_ref()
            .filter(|(number, _)| *number == failed.number)
            .and_then(|(_, hit)| hit.clone())
    };
    // The release this start fell back from is held, whatever else is
    // told: the fallback has happened, and a hold that cannot be written
    // is only said.
    let held = match checked {
        Checked::FellBack(slot) => fallen(root, slot).map(|version| {
            let start = noticed(&records, this, checked).map_or(0, |failed| failed.number);
            let at_ms = crate::util::now_ns() / 1_000_000;
            hold_fallen(Path::new(online::SETTINGS), Path::new(HELD), &version, start, at_ms)
        }),
        _ => None,
    };
    // A try of changes bisect is judged by the search, which says what
    // it found once it ends.
    if trial.is_none() {
        // The search is offered for a start that failed and goes on: an
        // update that fell back cannot be tried again, so it has none.
        let planned = this
            .filter(|start| start.outcome == Outcome::Failed)
            .and_then(|_| bisect::plan_now().ok());
        // The Updates page offers it from this plan, which it reads as the
        // person, who cannot read the slot state that planning takes.
        if let Some(search) = &planned
            && let Err(err) = bisect::keep_planned(search)
        {
            println!("changes bisect: cannot keep the search's plan: {err}");
        }
        let restarts = planned.map(|search| search.restarts_left());
        let held = held.as_deref();
        if let Some(text) = failure_notice(&records, this, checked, named, &likely, restarts, held)
        {
            tell(&text);
            tell_alertd(&failure_alert(checked, named, &text), Screen::Shown);
        }
    }
    if let Some(next) = next {
        place::write(&copies, next)?;
    }
    // A start seen through: Rescue counts its starts afresh (ADR 0460).
    if !matches!(checked, Checked::Failed(_)) {
        for why in place::reset_rescue(copies.iter().map(|c| c.partition.as_str())) {
            println!("sysupdate: cannot set Rescue's count of starts back: {why}");
        }
    }
    // The next step of changes bisect, while it waits on a try.
    let bisected = this.map(|this| bisect::health_step(root, this, &starts::all()));
    if let Some(this) = this {
        crate::hardware::memtest::after_start(root, this);
    }
    drop(lock);
    match checked {
        Checked::Proved(slot) => {
            let before = place::named(root, slot.other());
            println!(
                "sysupdate: {named} proved itself: it is now the default, and {before} the \
                 previous version"
            );
        }
        Checked::Failed(slot) => {
            let before = place::named(root, slot.other());
            println!(
                "sysupdate: the update gives up its tries; restarting into {before} (UPD-101)"
            );
            if let Err(why) = power::request("reboot") {
                println!("sysupdate: cannot ask Spark to restart: {}", why.message);
                tell_alertd(&restart_failed_alert(&before, &why.message), Screen::Tell);
            }
        }
        Checked::FellBack(slot) => {
            let update = place::named(root, slot);
            println!(
                "sysupdate: the update in {update} did not prove itself; {named} runs, with the \
                 settings from before the update (UPD-101)"
            );
        }
        Checked::Start => println!("sysupdate: this start of {named} is seen through"),
    }
    // Rescue follows the release once a start of it is seen through
    // (ADR 0543), but not on a try of changes bisect, nor before a restart.
    let restarts = matches!(bisected, Some((Some(_), _)));
    if trial.is_none() && !restarts && matches!(checked, Checked::Proved(_) | Checked::Start) {
        super::keep_boot::follow(root);
        super::keep_rescue::ask_when_due(root);
    }
    match bisected {
        Some((Some(number), _)) => restart_for(number),
        Some((None, Some(search))) => keep_result(&search),
        _ => {}
    }
    Ok(())
}

/// Says what a search that has ended found, and keeps it for the next
/// sign-in (ADR 0504), where the owner who was not at the machine finds
/// it. A search that has not ended says nothing.
fn keep_result(search: &bisect::Search) {
    let lines: Vec<String> = crate::changes::bisect_result(search)
        .into_iter()
        .map(|line| format!("changes bisect: {line}"))
        .collect();
    if lines.is_empty() {
        return;
    }
    for line in &lines {
        println!("{line}");
    }
    if crate::sign_in_notices::put("bisect", &lines) {
        let body = format!("{}\nchanges bisect --status shows every try", lines.join("\n"));
        let sent = crate::notifyd::send(
            "changes bisect",
            "changes bisect has ended",
            &body,
            crate::notifyd::Urgency::Normal,
        );
        if let Err(why) = sent {
            println!("changes bisect: cannot tell the consoles: {}", why.message);
        }
    }
}

/// How long the health check waits before it restarts into the next try
/// of changes bisect, for whoever is at the machine to stop it.
const TRY_AFTER: Duration = Duration::from_mins(1);

/// Restarts into try `number` of changes bisect once [`TRY_AFTER`] has
/// passed, unless the search was stopped meanwhile.
fn restart_for(number: u8) {
    let said = format!(
        "restarting in {} seconds for try {number}; `elevate changes bisect --stop` stops it",
        TRY_AFTER.as_secs()
    );
    println!("changes bisect: {said}");
    if let Err(why) =
        crate::notifyd::send("changes bisect", &said, "", crate::notifyd::Urgency::Normal)
    {
        println!("changes bisect: cannot tell the consoles: {}", why.message);
    }
    std::thread::sleep(TRY_AFTER);
    if !bisect::still_waiting_on(number) {
        println!("changes bisect: the search was stopped, so the machine does not restart");
        return;
    }
    if let Err(why) = power::request("reboot") {
        println!("changes bisect: cannot ask Spark to restart: {}", why.message);
    }
}

/// Removes a slot a stage left half built, as a power cut can (ADR
/// 0451). A stage running now holds the lock, and cleans up for itself;
/// while a write of Rescue holds it, the next start removes the slot.
fn remove_half_built(root: &Root) {
    let building = root.path(BUILDING);
    if !building.exists() {
        return;
    }
    let Ok(_lock) = place::lock_now() else { return };
    match subvolume::remove(&building) {
        Ok(()) => println!(
            "sysupdate: removed {BUILDING}, a slot left half built by a stage that did not finish"
        ),
        Err(why) => println!("sysupdate: cannot remove {BUILDING}: {}", why.message),
    }
}

/// Whether each essential service that runs has run for `for_ms` since
/// Spark last started it, as `show` says.
pub fn settled(essential: &[String], show: &show::Show, for_ms: u64) -> bool {
    essential
        .iter()
        .filter_map(|name| show.services.iter().find(|s| &s.name == name))
        .filter(|service| service.state == State::Running)
        .all(|service| {
            service.started_ms.is_none_or(|started| show.now_ms.saturating_sub(started) >= for_ms)
        })
}

/// Waits until the essential services run: for `config.stable` seconds
/// with no restart when `trying`, and otherwise until each has run for
/// [`SEEN_STEADY`] seconds, or `stable` if less, since it last started.
fn watch(config: &Config, trying: bool) -> Result<(), Failure> {
    let seen_ms = config.stable.min(SEEN_STEADY).saturating_mul(1000);
    let start = Instant::now();
    let mut steady: Option<(Instant, Vec<u64>)> = None;
    loop {
        let answer =
            power::request("show").map_err(|why| Failure::of(format!("Spark: {}", why.message)))?;
        let document = show::parse(&answer).map_err(|why| Failure::of(format!("Spark: {why}")))?;
        match look(&config.essential, &document.services) {
            Look::Failing(name, why) => {
                return Err(Failure { why: format!("{why} (BOOT-102)"), failing: Some(name) });
            }
            Look::Running(_) if !trying => {
                if settled(&config.essential, &document, seen_ms) {
                    return Ok(());
                }
            }
            Look::Running(restarts) => match &steady {
                Some((since, before)) if *before == restarts => {
                    if since.elapsed() >= Duration::from_secs(config.stable) {
                        return Ok(());
                    }
                }
                _ => steady = Some((Instant::now(), restarts)),
            },
            Look::Waiting(names) => {
                steady = None;
                if start.elapsed() >= Duration::from_secs(config.deadline) {
                    let why = format!(
                        "{} did not run within {} seconds (BOOT-102)",
                        names.join(", "),
                        config.deadline
                    );
                    // The first that did not, which names the failure.
                    return Err(Failure { why, failing: names.into_iter().next() });
                }
            }
        }
        if start.elapsed() >= Duration::from_secs(config.deadline + config.stable) {
            return Err(Failure::of(format!(
                "its services did not settle within {} seconds (BOOT-102)",
                config.deadline
            )));
        }
        std::thread::sleep(EVERY);
    }
}

/// How long a check of a sign-in that failed may still turn out well:
/// authd tries again every few seconds, and what it needs may be late.
const SIGN_IN_PATIENCE: Duration = Duration::from_secs(60);

/// Whether a person could sign in, which authd finds out as it starts by
/// starting a session for nobody (ADR 1363). The services being up does
/// not say so: authd runs just as well when it cannot start a session. A
/// machine with no screen passes like any other, and a slow one has until
/// `config.deadline`. One that runs no authd has no sign-in to check.
fn sign_in(config: &Config) -> Result<(), Failure> {
    let answer =
        power::request("show").map_err(|why| Failure::of(format!("Spark: {}", why.message)))?;
    let document = show::parse(&answer).map_err(|why| Failure::of(format!("Spark: {why}")))?;
    if !document.services.iter().any(|s| s.name == "authd" && s.state == State::Running) {
        return Ok(());
    }
    let start = Instant::now();
    let mut failing: Option<Instant> = None;
    loop {
        let said = std::fs::read_to_string(accounts::SIGN_IN_CHECK).ok();
        if said.as_ref().is_some_and(|_| failing.is_none()) {
            failing = Some(Instant::now());
        }
        let waited = [start.elapsed(), failing.map_or(Duration::ZERO, |since| since.elapsed())];
        if let Some(checked) = judge(said.as_deref(), waited, config.deadline) {
            return checked.map_err(|why| Failure { why, failing: Some("authd".into()) });
        }
        std::thread::sleep(EVERY);
    }
}

/// What `said`, authd's word on its check, means after the check was
/// waited for and has been failing for `waited`; None to go on waiting.
fn judge(said: Option<&str>, waited: [Duration; 2], deadline: u64) -> Option<Result<(), String>> {
    let [waited, failing] = waited;
    match said {
        Some(accounts::SIGN_IN_WORKS) => Some(Ok(())),
        Some(why) if failing >= SIGN_IN_PATIENCE => {
            Some(Err(format!("nobody can sign in: {} (BOOT-109)", why.trim_end())))
        }
        None if waited >= Duration::from_secs(deadline) => Some(Err(format!(
            "authd did not say within {deadline} seconds whether a person can sign in (BOOT-109)"
        ))),
        _ => None,
    }
}

/// Where Spark says what a new release made of the settings the
/// administrator edited (ADR 1362).
fn told_path() -> std::path::PathBuf {
    Path::new("/").join(manifest::update::TOLD)
}

/// What the sign-in screens and an alert say of that: a line for each
/// setting; none when there is nothing to tell.
fn settings_told() -> Vec<String> {
    let text = std::fs::read_to_string(told_path()).unwrap_or_default();
    settings_lines(&text)
}

/// The lines of [`settings_told`] from what Spark wrote.
fn settings_lines(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut lines =
        vec![String::from("The update met settings that were edited on this computer:")];
    lines.extend(text.lines().map(String::from));
    lines.push(
        "The release's own is beside each as NAME.default, and what it was before as NAME.before \
         if it changed."
            .into(),
    );
    lines
}

/// Runs health.toml's checks: a required one that fails fails the
/// health check, a wanted one is logged and put in `wanted`, by its name
/// and why.
fn checks(config: &Config, wanted: &mut Vec<(String, String)>) -> Result<(), Failure> {
    for check in &config.checks {
        let passed = run_check(check);
        let kind = if check.required { "required" } else { "wanted" };
        match (&passed, check.required) {
            (Ok(()), _) => println!("sysupdate: the {kind} check {} passed", check.name),
            (Err(why), true) => {
                return Err(Failure {
                    why: format!("the required check {} failed: {why} (BOOT-103)", check.name),
                    failing: Some(format!("check {}", check.name)),
                });
            }
            (Err(why), false) => {
                println!("sysupdate: the wanted check {} failed: {why}", check.name);
                wanted.push((check.name.clone(), why.clone()));
            }
        }
    }
    Ok(())
}

/// The per-device checks (ADR 0468): the firmware set the running slot
/// names loaded, and every device the last good start had is here. While
/// `trying`, the first problem fails the health check; otherwise each is
/// only logged, as a machine that lost a card has to start all the same.
fn hardware(root: &Root, trying: bool) -> Result<(), Failure> {
    let mut problems: Vec<String> = firmware_problem(root).into_iter().collect();
    if let Some(before) = devices::recorded() {
        problems.extend(devices::missing(&before, &devices::present(root)).into_iter().map(
            |device| {
                format!(
                    "{}, there at the last good start, is missing (BOOT-101)",
                    device.described()
                )
            },
        ));
    }
    if trying {
        return problems.into_iter().next().map_or(Ok(()), |why| Err(Failure::of(why)));
    }
    for problem in problems {
        println!("sysupdate: {problem}; as this start is no update's try, it goes on");
    }
    Ok(())
}

/// What `/kernel/firmware/microcode` says went wrong with the CPU
/// microcode of the firmware set the running slot names, if it names one
/// with microcode.
fn firmware_problem(root: &Root) -> Option<String> {
    let named = firmware::named(&root.slot(root.running))?;
    named.microcode.as_ref()?;
    let set = &named.set;
    let Ok(report) = std::fs::read_to_string(MICROCODE) else {
        return Some(format!(
            "the CPU microcode of firmware {set} did not reach the kernel (FW-103)"
        ));
    };
    microcode_problem(&report).map(|why| format!("the CPU microcode of firmware {set} {why}"))
}

/// What went wrong, as the kernel's report of the microcode says: data
/// that failed its checks, or an update the processor refused.
fn microcode_problem(report: &str) -> Option<String> {
    let field = |key: &str| {
        report.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(' ')).map(str::trim)
    };
    match field("result")? {
        "damaged" => {
            Some("has data that failed its checks, so none of it was used (FW-101)".into())
        }
        "refused" => Some(format!(
            "was refused by the processor: it asked for revision {} and runs {} (FW-102)",
            field("refused").unwrap_or("?"),
            field("revision").unwrap_or("?")
        )),
        _ => None,
    }
}

/// Runs one check, within its time.
fn run_check(check: &Check) -> Result<(), String> {
    let mut child = Command::new(&check.command[0])
        .args(&check.command[1..])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|err| format!("{}: {err}", check.command[0]))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
            return if status.success() { Ok(()) } else { Err(format!("it ended with {status}")) };
        }
        if start.elapsed() >= Duration::from_secs(check.timeout) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it took more than {} seconds", check.timeout));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// When the file at `path` was last written, in seconds since 1970: when
/// what it holds was installed.
fn installed(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}

/// What a start of `slot` runs of it, as a start's record holds it: the
/// system and its kernel, the firmware set and its microcode. changes
/// bisect compares the slot as it is now with what a start ran.
pub fn slot_items(root: &Root, slot: slots::Slot) -> Vec<Item> {
    let path = root.slot(slot);
    let about = path.join(slots::about::PATH);
    let mut items = Vec::new();
    if let Some(running) = root.about(slot) {
        items.push(Item::new("system", "Dukovo", &running.version, installed(&about)));
    }
    let kernel = path.join("startup/radix");
    if let Ok(bytes) = std::fs::read(&kernel) {
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let hex = digest.as_ref()[..8].iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        items.push(Item::new("kernel", "Radix", &hex, installed(&kernel)));
    }
    if let Some(named) = firmware::named(&path) {
        let list =
            root.path(slots::firmware::STORE).join("sets").join(format!("{}.json", named.set));
        items.push(Item::new("firmware", "firmware set", &named.set, installed(&list)));
        if let Some(hash) = &named.microcode {
            items.push(Item::new("microcode", "CPU microcode", &hash[..hash.len().min(16)], None));
        }
    }
    items
}

/// The words of the kernel's command line `line` that a start's record
/// keeps: all but those a menu entry writes for one start, and those the
/// boot manager's stub adds to every start (`loader=` and the image's
/// version, `image=`), which change with every update and with the move
/// from GRUB without changing what starts.
fn recorded_options(line: &str) -> String {
    let words: Vec<&str> = line
        .split_whitespace()
        .filter(|word| {
            !["slot=", "fallback=", "trial=", "memtest=", "loader=", "image="]
                .iter()
                .any(|menu| word.starts_with(menu))
        })
        .collect();
    words.join(" ")
}

/// What this start runs, for its record: the system and its kernel, the
/// firmware set and its microcode, the boot options, the devices and the
/// apps installed for everyone.
fn start_items(root: &Root) -> Vec<Item> {
    let mut items = slot_items(root, root.running);
    // Less the slot the menu named, which changes with every update, the try of
    // changes bisect this start may be, which its record keeps, and the
    // memory test it may have run, so that the start after a test has no
    // options changed and a later try never carries the test on.
    let line = std::fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    items.push(Item::new("options", "boot options", &recorded_options(&line), None));
    for device in devices::present(root) {
        items.push(Item::new(&device.kind, &device.key, &device.about, None));
    }
    let registry =
        Path::new(crate::bundles::registry::STATE).join(crate::bundles::registry::INSTALLED);
    let text = std::fs::read_to_string(registry).unwrap_or_default();
    for app in crate::bundles::registry::installed(&text).unwrap_or_default() {
        if app.place == crate::bundles::registry::Place::Everyone {
            let when = i64::try_from(app.when).ok();
            items.push(Item::new("app", &app.id, &app.version, when));
        }
    }
    items
}

/// What the sign-in screen says of a failed start (ADR 0501), if this
/// start is one or follows one: the update that fell back, of `records`,
/// or `this` start, which failed its check and goes on; what Dukovo did;
/// what changed since the last good start; the likely cause of the
/// failed start, if the signatures name one (troubleshoot(8), ADR 0474),
/// which `likely` gives; when a search for the change could begin now,
/// how many restarts it takes at most (`restarts`); and where to read
/// more. A fallback says, after what Dukovo did, the line `held` of the
/// release it holds. A failed try says nothing: the start after it does.
fn failure_notice(
    records: &[starts::Start],
    this: Option<&starts::Start>,
    checked: Checked,
    named: &str,
    likely: &dyn Fn(&starts::Start) -> Option<Hit>,
    restarts: Option<u32>,
    held: Option<&str>,
) -> Option<String> {
    let this_failed = this.filter(|start| start.outcome == Outcome::Failed);
    let failed = noticed(records, this, checked)?;
    let did = if matches!(checked, Checked::FellBack(_)) {
        format!("Dukovo went back to {named}, with the settings from before the update.")
    } else {
        "As this start is no update's try, it goes on.".to_string()
    };
    let mut text = format!(
        "Start {} failed its health check: {}\n{did}\n",
        failed.number,
        failed.why.as_deref().unwrap_or("a check failed")
    );
    if let Some(held) = held {
        let _ = writeln!(text, "{held}");
    }
    if let Some(this) = this_failed.filter(|this| this.number != failed.number) {
        let _ = writeln!(
            text,
            "This start failed its health check too: {}",
            this.why.as_deref().unwrap_or("a check failed")
        );
    }
    for line in crate::changes::report(records, None, failed) {
        let _ = writeln!(text, "{line}");
    }
    if let Some(hit) = likely(failed) {
        let _ = writeln!(text, "{}", hit.line());
    }
    if let Some(restarts) = restarts {
        let _ = writeln!(
            text,
            "To find which change did it: `elevate changes bisect`, up to {restarts} restart{}.",
            if restarts == 1 { "" } else { "s" }
        );
    }
    text.push_str("More: changes --failed, and log -b -1 for the failed start's log.\n");
    if let Some(id) = &failed.error {
        let _ = writeln!(text, "Help: {}", crate::troubleshoot::help_url(id));
    }
    Some(text)
}

/// The alert that tells the owner of a failed start, as `text`, the
/// sign-in notice, does (ADR 0501): an update that fell back is critical,
/// and a start that failed its check and goes on a warning.
fn failure_alert(checked: Checked, named: &str, text: &str) -> Alert {
    let (key, severity, title) = match checked {
        Checked::FellBack(_) => (
            "update-fell-back",
            Severity::Critical,
            format!("An update failed its health check, and Dukovo went back to {named}"),
        ),
        _ => (
            "start-failed",
            Severity::Warning,
            format!("This start of {named} failed its health check, and goes on"),
        ),
    };
    Alert::new(key.into(), severity, &title, text).about(About::Stopped)
}

/// The version of the release in `slot`, which this start fell back
/// from, when it is newer than the one that runs: a fallback of the
/// firmware set alone holds no release.
fn fallen(root: &Root, slot: slots::Slot) -> Option<String> {
    let fallen = root.about(slot)?.version;
    let running = root.about(root.running)?.version;
    let newer = Version::parse(&fallen)
        .zip(Version::parse(&running))
        .is_some_and(|(fallen, running)| fallen > running);
    newer.then_some(fallen)
}

/// What [`HELD`] holds.
#[derive(Debug, Serialize)]
struct HeldRecord<'a> {
    version: &'a str,
    why: &'static str,
    at_ms: u64,
    start: u64,
}

/// Holds `version`, the release this start fell back from, so that a
/// machine that updates by itself does not stage it at its next check
/// and fall back again (UPD-105): `system` under `[hold]` in `settings`,
/// updates.toml(5), with its comments kept, unless a hold there names
/// that version or a newer one; and the record `held` that the hold came
/// from the fallback of start `start`, at `at_ms`. Both are written whole
/// and made durable. A failure is logged and said, and stops nothing: the
/// fallback has happened. Gives the line the notice and the alert gain.
fn hold_fallen(settings: &Path, held: &Path, version: &str, start: u64, at_ms: u64) -> String {
    let record = HeldRecord { version, why: "fell-back", at_ms, start };
    let kept = settings_edit::change(settings, 0o644, |document| hold_in(document, version))
        .map_err(|why| why.to_string())
        .and_then(|_| serde_json::to_string(&record).map_err(|err| err.to_string()))
        .and_then(|text| {
            settings_edit::write(held, format!("{text}\n").as_bytes(), 0o644)
                .map_err(|err| format!("{}: {err}", held.display()))
        });
    match kept {
        Ok(_) => {
            println!(
                "sysupdate: held Dukovo {version}, which fell back, in {} (UPD-105)",
                settings.display()
            );
            format!(
                "Dukovo {version} is held: it is not staged again until you release it with \
                 `elevate update unhold system` (UPD-105)."
            )
        }
        Err(why) => {
            println!("sysupdate: cannot hold Dukovo {version}, which fell back: {why}");
            format!(
                "Dukovo {version} could not be held, so a later check may stage it again: {why}. \
                 `elevate update hold system` holds it."
            )
        }
    }
}

/// Puts `version` under `[hold]` as `system`, unless a hold there names
/// it or a newer version.
fn hold_in(document: &mut DocumentMut, version: &str) -> Result<(), String> {
    let named =
        document.get("hold").and_then(|hold| hold.get("system")).and_then(|item| item.as_str());
    let covered = named
        .and_then(Version::parse)
        .zip(Version::parse(version))
        .is_some_and(|(named, version)| named >= version);
    if covered {
        return Ok(());
    }
    let table = settings_edit::table(document, "hold")
        .ok_or_else(|| "its `hold` is not a table".to_string())?;
    settings_edit::set_string(table, "system", version);
    Ok(())
}

/// The event that tells the owner that Spark did not restart the machine
/// into `before`, the version before, after an update gave up its tries,
/// for `why`.
fn restart_failed_alert(before: &str, why: &str) -> Alert {
    let title = format!("An update failed its health check, and {before} could not be started");
    let detail =
        format!("Spark did not restart the machine: {why}\n`elevate reboot` starts {before}.");
    Alert::new("update-failed".into(), Severity::Critical, &title, &detail).about(About::Stopped)
}

/// The event that tells the owner that the wanted check `name` failed,
/// for `why`, while the update to `version` was tried; the update stays.
fn wanted_alert(version: &str, name: &str, why: &str) -> Alert {
    let title = format!("After the update to {version}, the wanted check {name} failed");
    let detail = format!(
        "{why} (UPD-104)\nThe update stays: a wanted check that fails is only told. `update \
         checks` lists its command."
    );
    Alert::new("update-check-wanted".into(), Severity::Warning, &title, &detail)
        .about(About::Stopped)
}

/// The event that tells the owner what the update made of the settings they
/// edited, as `lines` say (ADR 1362).
fn settings_alert(lines: &[String]) -> Alert {
    let title = "The update met settings that were edited";
    Alert::new("update-settings".into(), Severity::Warning, title, &lines[1..].join("\n"))
        .about(About::Stopped)
}

/// Tells alertd of `alert` as an event, waiting for it to start;
/// `screen` says whether [`tell`] showed it on the consoles already.
fn tell_alertd(alert: &Alert, screen: Screen) {
    if let Err(why) = alerts::event_at_start(alert, screen, ALERTD_WAIT) {
        println!("sysupdate: cannot tell alertd of it: {why}");
    }
}

/// The failed start a notice is of, when the health check decided
/// `checked` for `this` start, of `records`: the update's try it went
/// back from, or this start; none when the machine restarts into the
/// version before, whose start tells.
fn noticed<'a>(
    records: &'a [starts::Start],
    this: Option<&'a starts::Start>,
    checked: Checked,
) -> Option<&'a starts::Start> {
    match checked {
        Checked::Failed(_) => None,
        Checked::FellBack(_) => {
            let before = this.map_or(u64::MAX, |start| start.number);
            records
                .iter()
                .rev()
                .find(|start| start.number < before && start.outcome == Outcome::Failed)
        }
        _ => this.filter(|start| start.outcome == Outcome::Failed),
    }
}

/// Shows `text` on the sign-in screens until the next start, in
/// [`NOTICE`], and tells whoever is signed in, in a notification shown
/// until a key is pressed.
fn tell(text: &str) {
    let path = Path::new(NOTICE);
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(path, text));
    if let Err(err) = written {
        println!("sysupdate: cannot write {NOTICE}: {err}");
    }
    let first = text.lines().next().unwrap_or_default();
    if let Err(why) = crate::notifyd::send(
        "sysupdate",
        first,
        "changes --failed says what changed",
        crate::notifyd::Urgency::Critical,
    ) {
        println!("sysupdate: cannot tell the consoles: {}", why.message);
    }
}

/// Keeps the result for `sysupdate status`.
fn record(named: &str, result: &Result<(), Failure>) {
    let when = crate::util::now_ns() / 1_000_000_000;
    let text = match result {
        Ok(()) => format!("{when} passed {named}\n"),
        Err(failure) => format!("{when} failed {named}: {}\n", failure.why),
    };
    let path = Path::new(LAST);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_is_good_only_once_a_session_could_be_started() {
        let secs = Duration::from_secs;
        let works = Some(accounts::SIGN_IN_WORKS);
        assert_eq!(judge(works, [secs(1), secs(0)], 600), Some(Ok(())));
        // A slow machine is waited for, until the deadline.
        assert_eq!(judge(None, [secs(599), secs(0)], 600), None);
        assert!(judge(None, [secs(600), secs(0)], 600).unwrap().unwrap_err().contains("BOOT-109"));
        // A failure may still turn out well; one that stays does not.
        let fails = Some("a session cannot be started: missing_rights\n");
        assert_eq!(judge(fails, [secs(80), secs(59)], 600), None);
        assert_eq!(
            judge(fails, [secs(80), secs(60)], 600),
            Some(Err(
                "nobody can sign in: a session cannot be started: missing_rights (BOOT-109)".into()
            ))
        );
    }

    #[test]
    fn edited_settings_are_told_of_only_when_the_update_met_some() {
        assert_eq!(settings_lines(""), Vec::<String>::new());
        let lines = settings_lines("/system/settings/snap.toml: it was edited\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1], "/system/settings/snap.toml: it was edited");
    }

    #[test]
    fn reads_health_toml_and_its_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        let shipped = include_str!("../../../../defaults/sysupdate/health.toml");
        assert_eq!(Config::parse(shipped).unwrap(), Config::default());
        let config = Config::parse(
            "essential = [\"logd\"]\nstable = 10\n\n[[check]]\nname = \"web\"\n\
             command = [\"curl\", \"-f\", \"http://localhost/\"]\nrequired = true\n",
        )
        .unwrap();
        assert_eq!(config.essential, ["logd"]);
        assert_eq!((config.stable, config.deadline), (10, 600));
        assert_eq!(config.checks[0].command, ["curl", "-f", "http://localhost/"]);
        assert!(config.checks[0].required && config.checks[0].timeout == 60);
        assert!(Config::parse("essentials = []").is_err());
        assert!(Config::parse("[[check]]\nname = \"x\"\ncommand = []\n").is_err());
    }

    /// Service `name` doing `state`, with `restarts`.
    fn service(name: &str, state: State, restarts: u32) -> show::Service {
        show::Service { name: name.into(), state, restarts, ..show::Service::default() }
    }

    #[test]
    fn counts_the_essential_services_that_are_turned_on() {
        let services = [
            service("logd", State::Running, 0),
            service("sshd", State::Disabled, 0),
            service("netd", State::Waiting, 1),
        ];
        let essential = ["logd", "sshd", "netd", "authd"].map(String::from);
        assert_eq!(look(&essential, &services), Look::Waiting(vec!["netd".into()]));
        assert_eq!(look(&essential[..2], &services), Look::Running(vec![0]));
        // Pending and starting do not run yet either.
        for state in [State::Pending, State::Starting, State::Stopping] {
            let services = [service("netd", state, 0)];
            assert_eq!(look(&essential[2..3], &services), Look::Waiting(vec!["netd".into()]));
        }
        let failing = [service("logd", State::Waiting, 3)];
        assert_eq!(
            look(&essential, &failing),
            Look::Failing("logd".into(), "logd has restarted 3 times".into())
        );
    }

    #[test]
    fn a_service_that_ended_counts_as_its_end_says() {
        let essential = ["netd".to_string()];
        // Ended well for good, or done, it is not watched.
        let ended = show::Service { last_status: Some(0), ..service("netd", State::Stopped, 0) };
        assert_eq!(look(&essential, &[ended]), Look::Running(vec![]));
        assert_eq!(look(&essential, &[service("netd", State::Done, 0)]), Look::Running(vec![]));
        // On-connection, and waiting for one: as it is meant to be.
        assert_eq!(
            look(&essential, &[service("netd", State::Listening, 0)]),
            Look::Running(vec![])
        );
        // Off as meant, as a driver the kernel left no cards is, the same.
        let idle = show::Service {
            why: Some("the kernel left it none of the cards it drives".into()),
            off_as_meant: true,
            ..service("netd", State::Stopped, 0)
        };
        assert_eq!(look(&essential, &[idle]), Look::Running(vec![]));
        // Ended in failure, or refused, it fails the check.
        let ended =
            show::Service { last_status: Some(0x200), ..service("netd", State::Stopped, 0) };
        assert_eq!(
            look(&essential, &[ended]),
            Look::Failing("netd".into(), "netd ended, with status 0x200".into())
        );
        let refused = show::Service {
            why: Some("it requires resolved, which is stopped".into()),
            ..service("netd", State::Stopped, 0)
        };
        assert_eq!(
            look(&essential, &[refused]),
            Look::Failing(
                "netd".into(),
                "netd does not run: it requires resolved, which is stopped".into()
            )
        );
        let given_up = show::Service {
            why: Some("it failed to start 5 times in a row".into()),
            ..service("netd", State::Failed, 4)
        };
        assert_eq!(
            look(&essential, &[given_up]),
            Look::Failing(
                "netd".into(),
                "Spark gave up on netd: it failed to start 5 times in a row".into()
            )
        );
    }

    #[test]
    fn a_start_is_seen_through_once_each_service_has_run_a_while_since_it_last_started() {
        let essential: Vec<String> = ["logd", "valkey", "netd"].map(String::from).to_vec();
        let started = |name: &str, state: State, started_ms: u64| show::Service {
            started_ms: Some(started_ms),
            ..service(name, state, 0)
        };
        let mut show = show::Show {
            now_ms: 12_000,
            services: vec![
                started("logd", State::Running, 1_000),
                // Started again a moment ago, as one that ends at once is.
                started("valkey", State::Running, 9_500),
                // Done, as a setup step is: it does not count.
                started("netd", State::Done, 11_900),
            ],
            ..show::Show::default()
        };
        assert!(!settled(&essential, &show, 10_000));
        assert!(settled(&essential, &show, 2_500));
        show.now_ms = 19_500;
        assert!(settled(&essential, &show, 10_000));
        // One Spark has no start time for counts as settled.
        show.services[1].started_ms = None;
        show.now_ms = 12_000;
        assert!(settled(&essential, &show, 10_000));
    }

    #[test]
    fn a_running_service_that_fails_its_health_check_does_not_count_as_running() {
        let essential = ["web".to_string()];
        let health = |state| show::Health {
            state,
            failures: 2,
            restart_after: 3,
            last_failure: Some("exited with code 0x1: no answer on 8080".into()),
            checked_ms: Some(1_000),
        };
        let unhealthy = |restarts| show::Service {
            health: Some(health(Failing)),
            ..service("web", State::Running, restarts)
        };
        assert_eq!(look(&essential, &[unhealthy(1)]), Look::Waiting(vec!["web".into()]));
        assert_eq!(
            look(&essential, &[unhealthy(3)]),
            Look::Failing(
                "web".into(),
                "web fails its health check: exited with code 0x1: no answer on 8080".into()
            )
        );
        let healthy = show::Service {
            health: Some(health(show::HealthState::Passing)),
            ..service("web", State::Running, 1)
        };
        assert_eq!(look(&essential, &[healthy]), Look::Running(vec![1]));
    }

    #[test]
    fn a_starts_options_leave_out_the_slot_the_try_and_the_memory_test() {
        let line = "trial=99 slot=a root=UUID=1 panic=10 fallback=b quiet memtest=once \
                    console=ttyS0,115200n8";
        assert_eq!(recorded_options(line), "root=UUID=1 panic=10 quiet console=ttyS0,115200n8");
        // The boot manager's own words: the same start as GRUB's, whatever
        // the image's version.
        assert_eq!(
            recorded_options("slot=a root=UUID=1 loader=dukovo image=1.2.0 panic=10 quiet"),
            recorded_options("slot=b root=UUID=1 panic=10 quiet")
        );
        // The start after the test has the options it had before.
        assert_eq!(
            recorded_options("slot=a root=UUID=1 panic=10 quiet"),
            recorded_options("slot=a root=UUID=1 panic=10 quiet memtest=fault")
        );
        assert_eq!(recorded_options(""), "");
    }

    #[test]
    fn reads_what_became_of_the_microcode() {
        let applied = "size 9216\nupdates 2\nresult applied\nrevision 0xf0\n";
        assert_eq!(microcode_problem(applied), None);
        assert_eq!(microcode_problem("size 1\nupdates 1\nresult hypervisor\nrevision 0x0\n"), None);
        assert_eq!(microcode_problem("result unsupported\n"), None);
        assert_eq!(
            microcode_problem("size 9\nupdates 0\nresult damaged\n").unwrap(),
            "has data that failed its checks, so none of it was used (FW-101)"
        );
        let refused = "result refused\nrevision 0xe2\nrefused 0xf0\n";
        assert_eq!(
            microcode_problem(refused).unwrap(),
            "was refused by the processor: it asked for revision 0xf0 and runs 0xe2 (FW-102)"
        );
    }

    #[test]
    fn a_failed_start_is_told_with_what_changed() {
        let dir = std::env::temp_dir().join(format!("notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let set = |value: &str| vec![Item::new("firmware", "set", value, Some(200))];
        let good =
            starts::begin_in(&dir, &dir.join("live"), "b", None, set("2026.1.1"), 1000).unwrap();
        starts::finish_in(&dir, good, Outcome::Good, None, None, None).unwrap();
        let tried =
            starts::begin_in(&dir, &dir.join("live"), "a", None, set("2026.2.1"), 2000).unwrap();
        let why = "the network card vio0 (52:54:00:15:0c:01), there at the last good start, \
                   is missing (BOOT-101)";
        starts::finish_in(&dir, tried, Outcome::Failed, Some(why), None, None).unwrap();
        let this =
            starts::begin_in(&dir, &dir.join("live"), "b", None, set("2026.1.1"), 3000).unwrap();
        let this = starts::finish_in(&dir, this, Outcome::Good, None, None, None).unwrap();
        let records = starts::all_in(&dir);
        let named = "slot B (Dukovo 0.15.0, firmware 2026.1.1)";
        // A failed try says nothing; the start after it does.
        let unknown = |_: &starts::Start| None;
        let failed = Checked::Failed(slots::Slot::A);
        assert_eq!(failure_notice(&records, None, failed, named, &unknown, None, None), None);
        let fell_back = Checked::FellBack(slots::Slot::A);
        let text =
            failure_notice(&records, Some(&this), fell_back, named, &unknown, None, None).unwrap();
        assert!(!text.contains("Likely cause"), "{text}");
        assert!(text.starts_with(&format!("Start 2 failed its health check: {why}\n")), "{text}");
        assert!(text.contains(&format!("Dukovo went back to {named}")), "{text}");
        assert!(text.contains("  firmware set: 2026.1.1 to 2026.2.1;"), "{text}");
        assert!(text.contains("/errors/BOOT-101.html"), "{text}");
        // A good start that follows no failure says nothing.
        assert_eq!(
            failure_notice(&records, Some(&this), Checked::Start, named, &unknown, None, None),
            None
        );
        // The likely cause is a line after what changed, for the failed start.
        let hit = |failed: &starts::Start| {
            assert_eq!(failed.number, 2);
            Some(Hit {
                id: "BOOT-101".into(),
                cause: "A card is gone.".into(),
                fix: "Plug it in.".into(),
            })
        };
        let text =
            failure_notice(&records, Some(&this), fell_back, named, &hit, None, None).unwrap();
        let line = "Likely cause: A card is gone (BOOT-101). Fix: Plug it in.\n";
        assert!(text.contains(&format!("{line}More: changes --failed")), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_start_is_told_to_alertd_as_its_notice_says() {
        let text = "Start 7 failed its health check: netd did not start\n";
        let fell = failure_alert(Checked::FellBack(slots::Slot::B), "Dukovo 0.16.0 (slot A)", text);
        assert_eq!((fell.key.as_str(), fell.severity), ("update-fell-back", Severity::Critical));
        assert_eq!(fell.kind(), Some(About::Stopped));
        assert_eq!(
            fell.title,
            "An update failed its health check, and Dukovo went back to Dukovo 0.16.0 (slot A)"
        );
        assert_eq!(fell.detail, text.trim_end());
        assert_eq!(fell.invalid(), None);
        let goes_on = failure_alert(Checked::Start, "Dukovo 0.16.0 (slot A)", text);
        assert_eq!((goes_on.key.as_str(), goes_on.severity), ("start-failed", Severity::Warning));
        assert_eq!(goes_on.kind(), Some(About::Stopped));
    }

    #[test]
    fn an_update_that_could_not_go_back_is_critical_and_about_something_stopped() {
        let alert = restart_failed_alert("Dukovo 0.16.0 (slot A)", "no Spark");
        assert_eq!((alert.key.as_str(), alert.severity), ("update-failed", Severity::Critical));
        assert_eq!(alert.kind(), Some(About::Stopped));
        assert_eq!(
            alert.detail,
            "Spark did not restart the machine: no Spark\n`elevate reboot` starts Dukovo 0.16.0 (slot A)."
        );
        assert_eq!(alert.invalid(), None);
    }

    #[test]
    fn the_release_that_fell_back_is_held_with_the_record_of_why() {
        let dir = std::env::temp_dir().join(format!("held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (settings, held) = (dir.join("updates.toml"), dir.join("held.json"));
        let mine = "# Mine: the beta channel.\nchannel = \"beta\" # asked for\n";
        std::fs::write(&settings, mine).unwrap();
        let line = hold_fallen(&settings, &held, "1.0.0-alpha.2", 14, 1_794_000_000_000);
        assert_eq!(
            line,
            "Dukovo 1.0.0-alpha.2 is held: it is not staged again until you release it with \
             `elevate update unhold system` (UPD-105)."
        );
        let text = std::fs::read_to_string(&settings).unwrap();
        assert!(text.starts_with(mine), "{text}");
        assert!(text.ends_with("[hold]\nsystem = \"1.0.0-alpha.2\"\n"), "{text}");
        let read = online::Settings::load_from(&settings).unwrap();
        assert_eq!(read.hold.system.as_deref(), Some("1.0.0-alpha.2"));
        let record: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&held).unwrap()).unwrap();
        assert_eq!(
            record,
            serde_json::json!({
                "version": "1.0.0-alpha.2", "why": "fell-back", "at_ms": 1_794_000_000_000_u64,
                "start": 14
            })
        );
        // The same release again changes nothing in the settings.
        let _ = hold_fallen(&settings, &held, "1.0.0-alpha.2", 15, 1_794_000_100_000);
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), text);
        // A hold of a newer release already covers an older one; an older
        // hold gives way to the newer release.
        let newer = "[hold]\nsystem = \"1.0.0-alpha.3\"\nfirmware = \"2026.2.1\"\n";
        std::fs::write(&settings, newer).unwrap();
        let _ = hold_fallen(&settings, &held, "1.0.0-alpha.2", 16, 1_794_000_200_000);
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), newer);
        std::fs::write(&settings, newer.replace("alpha.3", "alpha.1")).unwrap();
        let _ = hold_fallen(&settings, &held, "1.0.0-alpha.2", 17, 1_794_000_300_000);
        let read = online::Settings::load_from(&settings).unwrap();
        assert_eq!(read.hold.system.as_deref(), Some("1.0.0-alpha.2"));
        assert_eq!(read.hold.firmware.as_deref(), Some("2026.2.1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hold_that_cannot_be_written_is_said_and_keeps_no_record() {
        let dir = std::env::temp_dir().join(format!("unheld-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (settings, held) = (dir.join("updates.toml"), dir.join("held.json"));
        std::fs::write(&settings, "channel = \n").unwrap();
        let line = hold_fallen(&settings, &held, "1.0.0-alpha.2", 14, 1_794_000_000_000);
        assert!(
            line.starts_with("Dukovo 1.0.0-alpha.2 could not be held, so a later check"),
            "{line}"
        );
        assert!(line.ends_with(". `elevate update hold system` holds it."), "{line}");
        assert!(!held.exists());
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "channel = \n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_notice_of_a_fallback_says_the_release_is_held() {
        let dir = std::env::temp_dir().join(format!("held-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let set = |value: &str| vec![Item::new("firmware", "set", value, Some(200))];
        let tried =
            starts::begin_in(&dir, &dir.join("live"), "a", None, set("2026.2.1"), 2000).unwrap();
        let why = "Spark gave up on sshd: it failed to start (BOOT-102)";
        starts::finish_in(&dir, tried, Outcome::Failed, Some(why), Some("sshd"), None).unwrap();
        let this =
            starts::begin_in(&dir, &dir.join("live"), "b", None, set("2026.1.1"), 3000).unwrap();
        let this = starts::finish_in(&dir, this, Outcome::Good, None, None, None).unwrap();
        let records = starts::all_in(&dir);
        let named = "slot B (Dukovo 0.15.0)";
        let held = "Dukovo 0.16.0 is held: it is not staged again until you release it.";
        let unknown = |_: &starts::Start| None;
        let fell_back = Checked::FellBack(slots::Slot::A);
        let text =
            failure_notice(&records, Some(&this), fell_back, named, &unknown, None, Some(held));
        let text = text.unwrap();
        let went =
            format!("Dukovo went back to {named}, with the settings from before the update.\n");
        assert!(text.contains(&format!("{went}{held}\n")), "{text}");
        let alert = failure_alert(fell_back, named, &text);
        assert!(alert.detail.contains(held), "{}", alert.detail);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wanted_check_that_fails_is_told_as_a_warning_that_names_the_update() {
        let alert = wanted_alert("1.0.0-alpha.2", "web answers", "it ended with exit status: 7");
        assert_eq!(
            (alert.key.as_str(), alert.severity),
            ("update-check-wanted", Severity::Warning)
        );
        assert_eq!(alert.kind(), Some(About::Stopped));
        assert_eq!(
            alert.title,
            "After the update to 1.0.0-alpha.2, the wanted check web answers failed"
        );
        assert!(
            alert.detail.starts_with("it ended with exit status: 7 (UPD-104)\n"),
            "{}",
            alert.detail
        );
        assert_eq!(alert.invalid(), None);
    }

    #[test]
    fn a_wanted_check_that_fails_is_kept_and_a_required_one_fails_the_check() {
        let check = |name: &str, command: &str, required: bool| Check {
            name: name.into(),
            command: vec![command.into()],
            required,
            timeout: 10,
        };
        let mut config = Config {
            checks: vec![check("passes", "/bin/true", false), check("wanted", "/bin/false", false)],
            ..Config::default()
        };
        let mut wanted = Vec::new();
        assert_eq!(checks(&config, &mut wanted), Ok(()));
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].0, "wanted");
        config.checks.push(check("required", "/bin/false", true));
        let failed = checks(&config, &mut Vec::new()).unwrap_err();
        assert_eq!(failed.failing.as_deref(), Some("check required"));
    }

    #[test]
    fn a_failed_start_that_goes_on_offers_the_search_when_one_could_begin() {
        let dir = std::env::temp_dir().join(format!("offer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let set = |value: &str| vec![Item::new("firmware", "set", value, Some(200))];
        let good =
            starts::begin_in(&dir, &dir.join("live"), "a", None, set("2026.1.1"), 1000).unwrap();
        starts::finish_in(&dir, good, Outcome::Good, None, None, None).unwrap();
        let this =
            starts::begin_in(&dir, &dir.join("live"), "a", None, set("2026.2.1"), 2000).unwrap();
        let why = "Spark gave up on sshd: it failed to start (BOOT-102)";
        let this = starts::finish_in(&dir, this, Outcome::Failed, Some(why), Some("sshd"), None);
        let this = this.unwrap();
        let records = starts::all_in(&dir);
        let named = "slot A (Dukovo 0.15.0, firmware 2026.2.1)";
        let unknown = |_: &starts::Start| None;
        let notice = |restarts| {
            failure_notice(&records, Some(&this), Checked::Start, named, &unknown, restarts, None)
        };
        let offer = "To find which change did it: `elevate changes bisect`, up to";
        let text = notice(Some(2)).unwrap();
        assert!(text.contains(&format!("{offer} 2 restarts.\n")), "{text}");
        // After what changed, before where to read more.
        let at = |needle: &str| text.find(needle).unwrap();
        assert!(at("  firmware set: ") < at(offer) && at(offer) < at("More: changes --failed"));
        assert!(notice(Some(1)).unwrap().contains(&format!("{offer} 1 restart.\n")));
        // No search could begin: no line.
        assert!(!notice(None).unwrap().contains("changes bisect"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
