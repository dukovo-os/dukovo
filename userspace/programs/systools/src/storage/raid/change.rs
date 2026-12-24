// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The verbs of `storage raid` that change a controller, and the two that
//! list what only they act on, `foreign` and `patrol`. Each names bays and
//! volumes as a person does ([`crate::raid::find`]), asks the driver through
//! the controller's `control` file ([`crate::raid::control`]) and says what
//! happened and what happens next. The driver checks what a change would
//! harm; this asks for the name or the bay to be typed before a change that
//! loses data.

use serde::Serialize;

use super::{Raid, list_foreign, patrol_text, place};
use crate::json;
use crate::raid::change::{Change, Create, Schedule, Settings, To, check_name, size_given};
use crate::raid::control::{self, Facts};
use crate::raid::find::{disk_at, volume_named, volume_word};
use crate::raid::levels::{self, Level};
use crate::raid::{Controller, Disk, ForeignVolume, Patrol, Volume};
use crate::util::{self, Fail, fail, usage};

/// What `create` and `without-raid` give in `--json`.
#[derive(Serialize)]
struct Made {
    volume: Option<u32>,
    os: Option<String>,
}

#[derive(Serialize)]
struct Imported {
    volumes: Option<u64>,
    os: Vec<String>,
}

#[derive(Serialize)]
struct ForeignList<'a> {
    foreign: &'a [ForeignVolume],
}

#[derive(Serialize)]
struct PatrolAnswer<'a> {
    patrol: Option<&'a Patrol>,
}

/// The word of a `--write`, `--read` or `--disk-cache` option.
fn word<T: Copy>(
    value: Option<String>,
    option: &str,
    words: &[(&str, T)],
) -> Result<Option<T>, Fail> {
    let Some(value) = value else { return Ok(None) };
    match words.iter().find(|(word, _)| *word == value) {
        Some(&(_, meant)) => Ok(Some(meant)),
        None => {
            let taken: Vec<&str> = words.iter().map(|(word, _)| *word).collect();
            Err(usage(format!("--{option} is {}, not {value}", taken.join(" or "))))
        }
    }
}

const WRITE: &[(&str, bool)] = &[("back", true), ("through", false)];
const READ: &[(&str, bool)] = &[("ahead", true), ("none", false)];
const DISK_CACHE: &[(&str, &str)] = &[("on", "on"), ("off", "off"), ("default", "default")];
const MODES: &[(&str, &str)] = &[("auto", "auto"), ("manual", "manual"), ("off", "off")];

/// The disks of `controller` in `bays`, a list with commas between, each
/// named once.
pub(super) fn named_disks<'a>(
    controller: &'a Controller,
    bays: &str,
) -> Result<Vec<&'a Disk>, Fail> {
    let mut disks: Vec<&Disk> = Vec::new();
    for bay in bays.split(',') {
        let disk = disk_at(controller, bay).map_err(fail)?;
        if disks.iter().any(|d| d.id == disk.id) {
            return Err(usage(format!("bay {bay} is named twice")));
        }
        disks.push(disk);
    }
    Ok(disks)
}

/// Seconds as `--every` and `--next` take them: a number with `s`, `m`, `h`,
/// `d` or `w`, or seconds alone.
fn seconds(text: &str, option: &str) -> Result<u32, Fail> {
    let digits = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let unit: Option<u32> = match unit {
        "" | "s" => Some(1),
        "m" => Some(60),
        "h" => Some(3600),
        "d" => Some(86_400),
        "w" => Some(7 * 86_400),
        _ => None,
    };
    number
        .parse::<u32>()
        .ok()
        .zip(unit)
        .and_then(|(number, unit)| number.checked_mul(unit))
        .ok_or_else(|| usage(format!("--{option} is a time such as 12h or 7d, not {text}")))
}

impl Raid<'_> {
    /// Asks controller `n` for `change`; a refusal says that `what` did not
    /// happen, and why.
    fn ask(&mut self, n: u32, change: &Change, what: &str) -> Result<Facts, Fail> {
        control::request(&*(self.control)(n), &change.line())
            .map_err(|refused| fail(format!("{what}: {refused}")))
    }

    /// Asks for `--yes` or for `expected` to be typed, after `warning`. An
    /// option the verb does not take is refused before the question.
    fn confirm(&mut self, expected: &str, warning: &str) -> Result<(), Fail> {
        let yes = self.options.flag("yes");
        self.options.finish()?;
        if yes {
            return Ok(());
        }
        write!(self.out, "{warning}\nType {expected} to go on: ")?;
        self.out.flush()?;
        let mut typed = String::new();
        self.input.read_line(&mut typed).map_err(|e| util::failed(&"the input", e))?;
        if typed.trim() != expected {
            return Err(fail("not confirmed: nothing was changed".into()));
        }
        Ok(())
    }

    /// The controller and the disk in `bay`, which has the serial number
    /// `--serial` says, if it is given.
    fn disk(&mut self, bay: &str) -> Result<(Controller, Disk), Fail> {
        let controller = self.controller(Some(bay))?;
        let disk = disk_at(&controller, bay).map_err(fail)?.clone();
        if let Some(serial) = self.options.take("serial")
            && disk.serial.as_deref() != Some(serial.as_str())
        {
            return Err(fail(format!(
                "{} was not changed: its disk does not have the serial number {serial}",
                place(&disk)
            )));
        }
        Ok((controller, disk))
    }

    fn volume(&mut self, word: &str) -> Result<(Controller, Volume), Fail> {
        let controller = self.controller(None)?;
        let volume = volume_named(&controller, word).map_err(fail)?.clone();
        Ok((controller, volume))
    }

    pub(super) fn blink(&mut self, targets: &[&str]) -> Result<(), Fail> {
        let on = !self.options.flag("off");
        self.options.finish()?;
        let first = targets.first().copied().unwrap_or_default();
        let controller = self.controller(Some(first))?;
        let disks: Vec<&Disk> = match targets {
            // One word that is no bay may be a volume, whose bays all blink.
            [word] if disk_at(&controller, word).is_err() => {
                match volume_named(&controller, word) {
                    Ok(volume) => {
                        controller.disks.iter().filter(|d| volume.disks.contains(&d.id)).collect()
                    }
                    Err(_) => vec![disk_at(&controller, word).map_err(fail)?],
                }
            }
            bays => bays
                .iter()
                .map(|bay| disk_at(&controller, bay).map_err(fail))
                .collect::<Result<_, _>>()?,
        };
        if disks.is_empty() {
            return Err(fail(format!("{first} has no disk here to blink")));
        }
        let ids = disks.iter().map(|disk| disk.id).collect();
        self.ask(controller.n, &Change::Blink { disks: ids, on }, "no light was changed")?;
        let bays: Vec<String> = disks.iter().map(|disk| place(disk)).collect();
        let bays = bays.join(", ");
        if on {
            let targets = targets.join(" ");
            writeln!(self.out, "Blinking: {bays}. `storage raid blink --off {targets}` stops it.")?;
        } else {
            writeln!(self.out, "Stopped blinking: {bays}.")?;
        }
        Ok(())
    }

    /// The volume `create` asks for, from its options.
    fn planned(&mut self, controller: &Controller) -> Result<(Create, u64), Fail> {
        let level = self.options.take("level");
        let level = level.ok_or_else(|| usage("create needs --level".into()))?;
        let level = Level::named(&level).map_err(usage)?;
        let bays = self.options.take("bays");
        let bays = bays.ok_or_else(|| usage("create needs --bays".into()))?;
        let disks = named_disks(controller, &bays)?;
        let size = |options: &mut super::Options, name: &str| {
            let given = options.take(name);
            given.map(|text| size_given(name, &text).map_err(usage)).transpose()
        };
        let bytes = size(&mut self.options, "size")?;
        let stripe = size(&mut self.options, "stripe")?;
        let name = self.options.take("name");
        if let Some(name) = &name {
            check_name(name).map_err(|why| usage(why.into()))?;
        }
        let asked: Option<usize> = match self.options.take("spans") {
            None => None,
            Some(text) => {
                Some(text.parse().map_err(|_| usage(format!("--spans is a number, not {text}")))?)
            }
        };

        let offers = levels::offers_for(
            &controller.controller,
            &disks,
            stripe.unwrap_or(levels::STRIPE_DEFAULT),
        );
        let offer = offers.into_iter().find(|offer| offer.level == level);
        let (shapes, why_not) =
            offer.map_or_else(Default::default, |offer| (offer.shapes, offer.why_not));
        let shape = match asked {
            None => shapes.first(),
            Some(spans) => shapes.iter().find(|shape| shape.spans == spans),
        };
        let Some(shape) = shape.copied() else {
            let why = why_not.unwrap_or_else(|| {
                let spans: Vec<String> = shapes.iter().map(|s| s.spans.to_string()).collect();
                format!("these disks take {} spans", spans.join(" or "))
            });
            return Err(fail(format!("{} cannot be made: {why}", level.name())));
        };
        if bytes.is_some_and(|bytes| bytes > shape.usable) {
            return Err(fail(format!(
                "these disks hold a {} volume of at most {}",
                level.name(),
                util::human(shape.usable, false)
            )));
        }
        let create = Create {
            level: level.word(),
            disks: disks.iter().map(|disk| disk.id).collect(),
            spans: shape.spans,
            size: bytes,
            stripe,
            write_back: word(self.options.take("write"), "write", WRITE)?,
            read_ahead: word(self.options.take("read"), "read", READ)?,
            full: self.options.flag("full"),
            name,
        };
        Ok((create, bytes.unwrap_or(shape.usable)))
    }

    pub(super) fn create(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        let (create, bytes) = self.planned(&controller)?;
        let (level, full) = (create.level, create.full);
        self.options.finish()?;
        let facts = self.ask(controller.n, &Change::Create(create), "no volume was made")?;
        let made = Made {
            volume: facts.get("volume").and_then(|v| v.parse().ok()),
            os: facts.get("os").filter(|os| *os != "-").cloned(),
        };
        if self.json {
            return self.print(&made);
        }
        let number = made.volume.map_or_else(String::new, |n| format!(" {n}"));
        let os = made.os.as_deref().map_or_else(String::new, |os| format!(" as {os}"));
        let level_name = Level::parse(level).map_or_else(|| level.to_string(), Level::name);
        writeln!(
            self.out,
            "Volume{number} is made{os}: {level_name}, {}.",
            util::human(bytes, false)
        )?;
        let next = if full {
            "Every block is being written, in the background: `storage raid` shows how far it is."
        } else if level == "raid0" {
            "It can be used now."
        } else {
            "It can be used now. The controller fills in its copies or parity in the background: \
             `storage raid` shows how far it is."
        };
        writeln!(self.out, "{next}")?;
        Ok(())
    }

    pub(super) fn delete(&mut self, name: &str) -> Result<(), Fail> {
        let (controller, volume) = self.volume(name)?;
        let called = volume_word(&volume);
        if let Some(text) = self.options.take("size") {
            let size = size_given("size", &text).map_err(usage)?;
            if volume.size != Some(size) {
                return Err(fail(format!(
                    "volume {called} was not deleted: it is not a volume of {size} bytes"
                )));
            }
        }
        let size = volume.size.map_or_else(String::new, |s| format!(", {}", util::human(s, false)));
        self.confirm(
            &called,
            &format!(
                "Deleting volume {called} ({}{size}) loses everything on it.",
                volume.level_words()
            ),
        )?;
        let change = Change::Delete { volume: (&volume).into() };
        self.ask(controller.n, &change, &format!("volume {called} was not deleted"))?;
        writeln!(self.out, "Volume {called} is deleted. Its disks are free for a new volume.")?;
        Ok(())
    }

    fn set(&mut self, name: &str, settings: Settings) -> Result<(), Fail> {
        let (controller, volume) = self.volume(name)?;
        let called = volume_word(&volume);
        let change = Change::Set { volume: volume.target, settings };
        self.ask(controller.n, &change, &format!("volume {called} was not changed"))?;
        writeln!(self.out, "Volume {called} is changed.")?;
        Ok(())
    }

    /// `--write`, `--read` and `--disk-cache`, as far as they are given.
    fn cache_settings(&mut self) -> Result<Settings, Fail> {
        Ok(Settings {
            write_back: word(self.options.take("write"), "write", WRITE)?,
            read_ahead: word(self.options.take("read"), "read", READ)?,
            disk_cache: word(self.options.take("disk-cache"), "disk-cache", DISK_CACHE)?,
            name: None,
        })
    }

    /// A rename takes the cache's options too, so that both change in one
    /// request.
    pub(super) fn rename(&mut self, volume: &str, name: &str) -> Result<(), Fail> {
        check_name(name).map_err(|why| usage(why.into()))?;
        let settings = Settings { name: Some(name.to_string()), ..self.cache_settings()? };
        self.options.finish()?;
        self.set(volume, settings)
    }

    pub(super) fn cache(&mut self, volume: &str) -> Result<(), Fail> {
        let settings = self.cache_settings()?;
        if settings == Settings::default() {
            return Err(usage("cache needs --write, --read or --disk-cache".into()));
        }
        self.options.finish()?;
        self.set(volume, settings)
    }

    pub(super) fn spare(&mut self, bay: &str) -> Result<(), Fail> {
        let (controller, disk) = self.disk(bay)?;
        let volume = match self.options.take("for") {
            None => None,
            Some(name) => Some(volume_named(&controller, &name).map_err(fail)?.clone()),
        };
        self.options.finish()?;
        let change =
            Change::Spare { disk: (&disk).into(), volume: volume.as_ref().map(|v| v.target) };
        let bay = place(&disk);
        self.ask(controller.n, &change, &format!("{bay} was not made a spare"))?;
        let whose = volume
            .map_or_else(|| "every volume".to_string(), |v| format!("volume {}", volume_word(&v)));
        writeln!(
            self.out,
            "{bay} is a hot spare for {whose}: the controller rebuilds onto it if a disk fails."
        )?;
        Ok(())
    }

    pub(super) fn unspare(&mut self, bay: &str) -> Result<(), Fail> {
        let (controller, disk) = self.disk(bay)?;
        self.options.finish()?;
        let place = place(&disk);
        let change = Change::Unspare { disk: (&disk).into() };
        self.ask(controller.n, &change, &format!("{place} is still a spare"))?;
        writeln!(self.out, "{place} is no longer a spare.")?;
        Ok(())
    }

    /// `offline`, `online`, `rebuild`, `with-raid` and `without-raid`.
    pub(super) fn state(&mut self, bay: &str, to: To) -> Result<(), Fail> {
        let (controller, disk) = self.disk(bay)?;
        let place = place(&disk);
        if to == To::Offline {
            self.confirm(
                bay,
                &format!(
                    "Taking {place} offline leaves its volume with less protection; another \
                     failure can lose its data."
                ),
            )?;
        }
        if to == To::Ready {
            self.confirm(
                bay,
                &format!(
                    "{place} goes back to being part of RAID: a volume made with it destroys \
                     what is on it."
                ),
            )?;
        }
        self.options.finish()?;
        let what = format!("{place} was not changed");
        let facts = self.ask(controller.n, &Change::Disk { disk: (&disk).into(), to }, &what)?;
        if to == To::Jbod {
            let made = Made { volume: None, os: facts.get("os").filter(|os| *os != "-").cloned() };
            if self.json {
                return self.print(&made);
            }
            let os = made.os.map_or_else(String::new, |os| format!(" as {os}"));
            writeln!(self.out, "{place} is used without RAID{os}, as a disk of the system.")?;
            return Ok(());
        }
        let said = match to {
            To::Offline => format!(
                "{place} is offline. `storage raid rebuild {bay}` writes it anew and brings it \
                 back."
            ),
            To::Online => format!("{place} is back in its volume as it is."),
            To::Rebuild => format!(
                "{place} is being rebuilt, in the background: `storage raid` shows how far it is."
            ),
            To::Ready | To::Jbod => format!("{place} is ready for a volume."),
        };
        writeln!(self.out, "{said}")?;
        Ok(())
    }

    /// Spins a disk down and blinks its bay, to take it out.
    pub(super) fn remove(&mut self, bay: &str) -> Result<(), Fail> {
        let (controller, disk) = self.disk(bay)?;
        self.options.finish()?;
        let place = place(&disk);
        let power = Change::Power { disk: (&disk).into(), on: false };
        self.ask(controller.n, &power, &format!("{place} was not spun down"))?;
        let blink = Change::Blink { disks: vec![disk.id], on: true };
        self.ask(controller.n, &blink, &format!("{place} is spun down, but does not blink"))?;
        writeln!(
            self.out,
            "{place} is spun down and blinks: take the disk out. `storage raid blink --off {bay}` \
             stops the light."
        )?;
        Ok(())
    }

    pub(super) fn patrol(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        self.options.finish()?;
        let patrol = controller.patrol.as_ref();
        if self.json {
            return self.print(&PatrolAnswer { patrol });
        }
        write!(self.out, "{}", patrol_text(patrol))?;
        Ok(())
    }

    pub(super) fn patrol_run(&mut self, on: bool) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        self.options.finish()?;
        let (what, said) = if on {
            (
                "no patrol read was started",
                "A patrol read has started: it reads every disk for errors in the background. \
                 `storage raid patrol` shows its state.",
            )
        } else {
            ("the patrol read was not stopped", "The patrol read is stopped.")
        };
        self.ask(controller.n, &Change::Patrol { on }, what)?;
        writeln!(self.out, "{said}")?;
        Ok(())
    }

    pub(super) fn patrol_schedule(&mut self, mode: &str) -> Result<(), Fail> {
        let mode = word(Some(mode.to_string()), "mode", MODES)?.unwrap_or("auto");
        let every = self.options.take("every").map(|t| seconds(&t, "every")).transpose()?;
        let next = self.options.take("next").map(|t| seconds(&t, "next")).transpose()?;
        if mode != "auto" && (every.is_some() || next.is_some()) {
            return Err(usage("--every and --next go with schedule auto".into()));
        }
        self.options.finish()?;
        let controller = self.controller(None)?;
        let change = Change::Schedule(Schedule { mode, every, next });
        self.ask(controller.n, &change, "the schedule was not changed")?;
        writeln!(self.out, "Patrol reads are {}.", super::mode_words(mode))?;
        Ok(())
    }

    pub(super) fn foreign(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        self.options.finish()?;
        if self.json {
            return self.print(&ForeignList { foreign: &controller.foreign });
        }
        write!(self.out, "{}", list_foreign(&controller))?;
        Ok(())
    }

    pub(super) fn foreign_import(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        self.options.finish()?;
        let facts = self.ask(controller.n, &Change::Import, "nothing was imported")?;
        let mut os = facts.get("os").map_or_else(Vec::new, |list| {
            let names = list.split(',').filter(|name| !name.is_empty() && *name != "-");
            names.map(str::to_string).collect()
        });
        os.sort();
        let imported = Imported { volumes: facts.get("volumes").and_then(|v| v.parse().ok()), os };
        if self.json {
            return self.print(&imported);
        }
        let count = match imported.volumes {
            Some(1) => "1 volume of the other controller's setup is here".to_string(),
            Some(n) => format!("{n} volumes of the other controller's setup are here"),
            None => "The volumes of the other controller's setup are here".to_string(),
        };
        let names = if imported.os.is_empty() {
            String::new()
        } else {
            format!(", as {}", imported.os.join(", "))
        };
        writeln!(self.out, "{count}{names}. `storage raid` shows how they are.")?;
        Ok(())
    }

    pub(super) fn foreign_clear(&mut self) -> Result<(), Fail> {
        let controller = self.controller(None)?;
        let warning = format!(
            "{}Clearing forgets these setups, and what is on their disks is lost.",
            list_foreign(&controller)
        );
        self.confirm("clear", &warning)?;
        self.ask(controller.n, &Change::ClearForeign, "nothing was cleared")?;
        writeln!(self.out, "The other controller's setups are cleared; their disks are free.")?;
        Ok(())
    }

    pub(super) fn print<Body: Serialize>(&mut self, body: &Body) -> Result<(), Fail> {
        writeln!(self.out, "{}", json::line(body)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_has_its_unit() {
        for (text, meant) in
            [("90", 90), ("90s", 90), ("2m", 120), ("12h", 43_200), ("1w", 604_800)]
        {
            assert_eq!(seconds(text, "every").unwrap(), meant, "{text}");
        }
        for bad in ["", "h", "1y", "-1", "99999999w"] {
            assert!(seconds(bad, "every").is_err(), "{bad}");
        }
    }
}
