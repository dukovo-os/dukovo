// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Storage page's actions on RAID controllers (ADR 0670), in the area
//! `storage`: each runs one verb of `storage raid`, so the console and a
//! terminal reach the kernel by the same path (ADR 0157), and the command
//! and the driver say what is refused and why. `storage.raid`, which shows
//! the controllers, is with the other reads of [`super::storage`].
//!
//! `controller` is the controller's number and is always given. A `bay` is
//! a slot, as `4`, or a backplane and slot, as `0:4`; `bays` is a list of
//! them with commas between. A volume is its target number, which the
//! command is given as `raid0:vol1` so that no volume's name is taken for
//! it.
//!
//! `storage.raid-delete` and `storage.raid-clear` take `confirm`, what the
//! person typed: the volume's name (else its `sd` name, else its number),
//! or the word `clear`. The command reads it on its input and refuses any
//! other, as it does at a terminal.
//!
//! The action that deletes a volume takes its `size`, and those that change
//! one disk its `serial` number, as `storage.raid` showed them: a page may be
//! older than the disks it shows, and the change is made only of what the
//! person saw. Without them the change is of what is there.
//!
//! When an action fails, its words are the command's; `storage raid events`
//! says what the controller logged. The boot test `admin-actions` asks each
//! read on a machine with no controller.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::trial::refusal;
use super::{Action, Args, Bad, Examples, Field, Runs, Secret, Tests, Undo};
use crate::raid::change::{check_name, size_given};
use crate::raid::find::parse_bay;
use crate::raid::levels::Level;

/// The area of these actions: the scope a token needs, `storage`.
const AREA: &str = "storage";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::storage_raid::tests",
    route: "admin-storage",
    same_as_command: "admin-storage",
    browser: "web-console/storage",
    ansible: "web-console/ansible",
};

/// The highest controller number taken.
const CONTROLLER_MAX: i64 = 255;
/// The highest target number of a volume.
const VOLUME_MAX: i64 = 255;
/// The most spans the driver takes.
const SPANS_MAX: i64 = 8;
/// The most seconds `--every` and `--next` hold.
const SECONDS_MAX: i64 = 4_294_967_295;

/// A bay: a slot, or a backplane and slot.
const BAY_PATTERN: &str = "^[0-9]{1,9}(:[0-9]{1,9})?$";
/// Bays with commas between.
const BAYS_PATTERN: &str = "^[0-9]{1,9}(:[0-9]{1,9})?(,[0-9]{1,9}(:[0-9]{1,9})?)*$";
/// The most characters of a bay.
const BAY_LEN: usize = 19;
/// The most characters of a list of bays: the 64 disks one change names.
const BAYS_LEN: usize = 1279;
/// A level, as [`Level::parse`] takes it.
const LEVEL_PATTERN: &str = "^([Rr][Aa][Ii][Dd])?(0|1|5|6|10|50|60)$";
/// The most characters of a level.
const LEVEL_LEN: usize = 6;
/// A size, as [`size_given`] takes it.
const SIZE_PATTERN: &str = "^0*[1-9][0-9]*([KkMmGgTtPp]([Ii]?[Bb])?)?$";
/// The most characters of a size: 20 digits, a unit and `iB`.
const SIZE_LEN: usize = 23;
/// A volume's name, as [`check_name`] takes it.
const NAME_PATTERN: &str = "^([!-~]([ -~]*[!-~])?)?$";
/// The most characters of a volume's name.
const NAME_LEN: usize = 15;
/// A disk's serial number, as the kernel shows it.
const SERIAL_PATTERN: &str = "^[!-~]([ -~]*[!-~])?$";
/// The most characters of a serial number: the disk's page of it that the
/// controller keeps.
const SERIAL_LEN: usize = 64;
/// The most bytes of a volume's size: as many as a number of JSON counts
/// without loss.
const BYTES_MAX: i64 = 9_007_199_254_740_991;
/// The most bytes typed to confirm: a volume's name and a line end.
const CONFIRM_MAX: usize = 32;

const ON_OFF: [&str; 2] = ["on", "off"];
const WRITE: [&str; 2] = ["back", "through"];
const READ: [&str; 2] = ["ahead", "none"];
const START: [&str; 2] = ["fast", "full"];
const DISK_CACHE: [&str; 3] = ["on", "off", "default"];
const DISK_STATES: [&str; 5] = ["offline", "online", "rebuild", "without-raid", "with-raid"];
const PATROL_RUN: [&str; 2] = ["start", "stop"];
const PATROL_MODES: [&str; 3] = ["auto", "manual", "off"];
const TEST_KINDS: [&str; 3] = ["short", "extended", "stop"];

const CONTROLLER: Field = Field::number(
    "controller",
    "The controller's number, as storage raid shows it: 0 for the first.",
    0,
    CONTROLLER_MAX,
);
const VOLUME: Field =
    Field::number("volume", "The volume's number, as storage raid shows it.", 0, VOLUME_MAX);
const BAY: Field = Field::text(
    "bay",
    "The disk's bay: a slot, as 4, or a backplane and slot, as 0:4.",
    1,
    BAY_LEN,
    Some(BAY_PATTERN),
);
const BAYS: Field = Field::text(
    "bays",
    "The disks' bays with commas between: 4,5 or 0:4,0:5.",
    1,
    BAYS_LEN,
    Some(BAYS_PATTERN),
);
const SERIAL: Field = Field::text(
    "serial",
    "The serial number the disk is to have: another disk is not changed.",
    1,
    SERIAL_LEN,
    Some(SERIAL_PATTERN),
)
.optional();
const STRIPE: Field = Field::text(
    "stripe",
    "How much goes to one disk before the next, a power of two such as 256K.",
    1,
    SIZE_LEN,
    Some(SIZE_PATTERN),
)
.optional();
const NAME: Field = Field::text(
    "name",
    "The volume's name: at most 15 characters.",
    0,
    NAME_LEN,
    Some(NAME_PATTERN),
)
.optional();
const WRITE_CACHE: Field = Field::one_of(
    "write",
    "Whether writes are held in the controller's cache (back) or not (through).",
    &WRITE,
)
.optional();
const READ_CACHE: Field =
    Field::one_of("read", "Whether reads go ahead of what is asked for.", &READ).optional();

/// Refuses `field` with the words `why`.
fn refused(field: &'static str, why: &str) -> Bad {
    Bad { field, why: refusal(why) }
}

/// A number of `field`, from 0 to `most`.
fn number(field: &'static str, value: i64, most: i64) -> Result<(), Bad> {
    if (0..=most).contains(&value) {
        return Ok(());
    }
    Err(refused(field, &format!("{field} is a number from 0 to {most}")))
}

/// One of `words`, the value of `field`.
fn one_of(field: &'static str, value: &str, words: &[&str]) -> Result<(), Bad> {
    if words.contains(&value) {
        return Ok(());
    }
    Err(refused(field, &format!("{field} is {}, not {value}", words.join(" or "))))
}

/// One of `words`, where `field` is given.
fn may_be_one_of(field: &'static str, value: Option<&str>, words: &[&str]) -> Result<(), Bad> {
    value.map_or(Ok(()), |value| one_of(field, value, words))
}

fn bay(field: &'static str, value: &str) -> Result<(), Bad> {
    // The pattern's limit of 9 digits is the schema's, which the parser
    // alone would not hold.
    if value.split(':').any(|part| part.len() > 9) {
        return Err(refused(field, &format!("{value} is not a bay")));
    }
    parse_bay(value).map(drop).map_err(|why| refused(field, &why))
}

fn serial(value: Option<&str>) -> Result<(), Bad> {
    let Some(value) = value else { return Ok(()) };
    let printable = value.bytes().all(|b| (b' '..=b'~').contains(&b));
    let ends = value.starts_with(' ') || value.ends_with(' ');
    if value.is_empty() || value.len() > SERIAL_LEN || !printable || ends {
        return Err(refused("serial", "it is not a disk's serial number"));
    }
    Ok(())
}

fn bays(value: &str) -> Result<(), Bad> {
    if value.len() > BAYS_LEN {
        return Err(refused("bays", "a change names at most 64 disks"));
    }
    value.split(',').try_for_each(|one| bay("bays", one))
}

fn size(field: &'static str, value: Option<&str>) -> Result<(), Bad> {
    let Some(value) = value else { return Ok(()) };
    if value.len() > SIZE_LEN {
        return Err(refused(field, &format!("{field} is too long for a size")));
    }
    size_given(field, value).map(drop).map_err(|why| refused(field, &why))
}

fn name(value: Option<&str>) -> Result<(), Bad> {
    value.map_or(Ok(()), |value| check_name(value).map_err(|why| refused("name", why)))
}

/// `storage raid -c CONTROLLER WORDS...`.
fn raid(controller: i64, words: &[&str]) -> Vec<String> {
    let controller = controller.to_string();
    let head = ["storage", "raid", "-c", controller.as_str()];
    head.iter().chain(words).map(|word| (*word).to_string()).collect()
}

/// The word that names volume number `volume` of `controller` and no other.
fn volume_word(controller: i64, volume: i64) -> String {
    format!("raid{controller}:vol{volume}")
}

/// Adds `--option value` for each that is given.
fn options(argv: &mut Vec<String>, given: &[(&str, Option<String>)]) {
    for (option, value) in given {
        if let Some(value) = value {
            argv.extend([format!("--{option}"), value.clone()]);
        }
    }
}

/// Examples whose first good arguments a test puts back with `undo`.
fn examples<A>(good: Vec<A>, bad: Vec<Value>, undo: Option<(&'static str, Value)>) -> Examples<A> {
    Examples { good, bad, undo: undo.map(|(action, args)| Undo { action, args }) }
}

/// A controller alone.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Of {
    pub controller: i64,
}

impl Args for Of {
    const FIELDS: &'static [Field] = &[CONTROLLER];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)
    }
}

fn of_examples() -> Examples<Of> {
    let bad = vec![
        json!({}),
        json!({ "controller": -1 }),
        json!({ "controller": 256 }),
        json!({ "controller": 0, "all": true }),
    ];
    examples(vec![Of { controller: 0 }], bad, None)
}

/// Disks to say the levels of.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offered {
    pub controller: i64,
    pub bays: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stripe: Option<String>,
}

impl Args for Offered {
    const FIELDS: &'static [Field] = &[CONTROLLER, BAYS, STRIPE];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bays(&self.bays)?;
        size("stripe", self.stripe.as_deref())
    }
}

/// `storage raid levels`: what volumes the disks can make.
pub struct Levels;

impl Action for Levels {
    const ID: &'static str = "storage.raid-levels";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/levels";
    const RUNS: Runs = Runs::AsThePerson;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the RAID levels some disks can make";
    type Args = Offered;

    fn argv(args: &Offered) -> Vec<String> {
        let mut argv = raid(args.controller, &["levels", "--bays", &args.bays]);
        options(&mut argv, &[("stripe", args.stripe.clone())]);
        argv.push("--json".into());
        argv
    }

    fn subject(args: &Offered) -> Option<String> {
        Some(args.bays.clone())
    }

    fn examples() -> Examples<Offered> {
        let good = vec![
            Offered { controller: 0, bays: "0,1".into(), stripe: None },
            Offered { controller: 0, bays: "0:4,0:5,0:6".into(), stripe: Some("64K".into()) },
        ];
        let bad = vec![
            json!({ "controller": 0 }),
            json!({ "controller": 0, "bays": "" }),
            json!({ "controller": 0, "bays": "sda" }),
            json!({ "controller": 0, "bays": "0," }),
            json!({ "controller": 0, "bays": "0 1" }),
            json!({ "controller": 0, "bays": "0", "stripe": "big" }),
        ];
        examples(good, bad, None)
    }
}

/// `storage raid test --json`: every disk's self-tests.
pub struct Tested;

impl Action for Tested {
    const ID: &'static str = "storage.raid-tests";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/tests";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the self-tests of a RAID controller's disks";
    type Args = Of;

    fn argv(args: &Of) -> Vec<String> {
        raid(args.controller, &["test", "--json"])
    }

    fn subject(args: &Of) -> Option<String> {
        Some(args.controller.to_string())
    }

    fn examples() -> Examples<Of> {
        of_examples()
    }
}

/// Bays whose lights to blink, or to stop.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Lights {
    pub controller: i64,
    pub bays: String,
    pub to: String,
}

impl Args for Lights {
    const FIELDS: &'static [Field] =
        &[CONTROLLER, BAYS, Field::one_of("to", "Whether the bays' lights blink.", &ON_OFF)];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bays(&self.bays)?;
        one_of("to", &self.to, &ON_OFF)
    }
}

/// `storage raid blink`.
pub struct Blink;

impl Action for Blink {
    const ID: &'static str = "storage.raid-blink";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/blink";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Blink bays' lights";
    type Args = Lights;

    fn argv(args: &Lights) -> Vec<String> {
        let mut argv = raid(args.controller, &["blink"]);
        if args.to == "off" {
            argv.push("--off".into());
        }
        argv.extend(args.bays.split(',').map(String::from));
        argv
    }

    fn subject(args: &Lights) -> Option<String> {
        Some(args.bays.clone())
    }

    fn examples() -> Examples<Lights> {
        let good = vec![Lights { controller: 0, bays: "0,1".into(), to: "on".into() }];
        let bad = vec![
            json!({ "controller": 0, "bays": "0" }),
            json!({ "controller": 0, "bays": "0", "to": "maybe" }),
            json!({ "controller": 0, "bays": "--off", "to": "on" }),
        ];
        let off = json!({ "controller": 0, "bays": "0,1", "to": "off" });
        examples(good, bad, Some(("storage.raid-blink", off)))
    }
}

/// A volume to make.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewVolume {
    pub controller: i64,
    pub level: String,
    pub bays: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spans: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stripe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Args for NewVolume {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        Field::text(
            "level",
            "The RAID level: 0, 1, 5, 6, 10, 50 or 60, or raid5 and so on.",
            1,
            LEVEL_LEN,
            Some(LEVEL_PATTERN),
        ),
        BAYS,
        Field::number("spans", "How many spans a RAID 10, 50 or 60 has.", 1, SPANS_MAX).optional(),
        Field::text(
            "size",
            "The volume's size, such as 1T. Left out, as large as the disks allow.",
            1,
            SIZE_LEN,
            Some(SIZE_PATTERN),
        )
        .optional(),
        STRIPE,
        WRITE_CACHE,
        READ_CACHE,
        Field::one_of(
            "start",
            "fast to use it at once, or full to write every block first.",
            &START,
        )
        .optional(),
        NAME,
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        Level::named(&self.level).map_err(|why| refused("level", &why))?;
        bays(&self.bays)?;
        if self.spans.is_some_and(|spans| !(1..=SPANS_MAX).contains(&spans)) {
            return Err(refused("spans", "a volume has 1 to 8 spans"));
        }
        size("size", self.size.as_deref())?;
        size("stripe", self.stripe.as_deref())?;
        may_be_one_of("write", self.write.as_deref(), &WRITE)?;
        may_be_one_of("read", self.read.as_deref(), &READ)?;
        may_be_one_of("start", self.start.as_deref(), &START)?;
        name(self.name.as_deref())
    }
}

/// `storage raid create`.
pub struct Create;

impl Action for Create {
    const ID: &'static str = "storage.raid-create";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/volumes";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make a RAID volume";
    type Args = NewVolume;

    fn argv(args: &NewVolume) -> Vec<String> {
        let mut argv =
            raid(args.controller, &["create", "--level", &args.level, "--bays", &args.bays]);
        options(
            &mut argv,
            &[
                ("spans", args.spans.map(|spans| spans.to_string())),
                ("size", args.size.clone()),
                ("stripe", args.stripe.clone()),
                ("write", args.write.clone()),
                ("read", args.read.clone()),
                ("name", args.name.clone()),
            ],
        );
        if args.start.as_deref() == Some("full") {
            argv.push("--full".into());
        }
        argv
    }

    fn subject(args: &NewVolume) -> Option<String> {
        Some(args.bays.clone())
    }

    fn examples() -> Examples<NewVolume> {
        let good = vec![NewVolume {
            level: "1".into(),
            bays: "0,1".into(),
            name: Some("data".into()),
            ..NewVolume::default()
        }];
        let bad = vec![
            json!({ "controller": 0, "bays": "0,1" }),
            json!({ "controller": 0, "level": "2", "bays": "0,1" }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "spans": 9 }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "size": "-1" }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "write": "fast" }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "start": "slow" }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "name": " data" }),
            json!({ "controller": 0, "level": "1", "bays": "0,1", "name": "sixteen letters!" }),
        ];
        examples(good, bad, None)
    }
}

/// A volume to delete, and what was typed to confirm it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Deletion {
    pub controller: i64,
    pub volume: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    pub confirm: String,
}

impl Args for Deletion {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        VOLUME,
        Field::number(
            "size",
            "The bytes the volume is to hold: another volume is not deleted.",
            0,
            BYTES_MAX,
        )
        .optional(),
        Field::document(
            "confirm",
            "The volume's name, else its sd name, else its number, typed to confirm.",
            CONFIRM_MAX,
        ),
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        number("volume", self.volume, VOLUME_MAX)?;
        self.size.map_or(Ok(()), |size| number("size", size, BYTES_MAX))?;
        typed(&self.confirm)
    }
}

/// What was typed to confirm, which the command compares.
fn typed(confirm: &str) -> Result<(), Bad> {
    if confirm.is_empty() || confirm.len() > CONFIRM_MAX || confirm.contains('\0') {
        return Err(refused("confirm", "type the words the dialog asks for"));
    }
    Ok(())
}

/// `storage raid delete`, which asks for the volume to be typed.
pub struct Delete;

impl Action for Delete {
    const ID: &'static str = "storage.raid-delete";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/volumes/{volume}/delete";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Delete a RAID volume";
    type Args = Deletion;

    fn argv(args: &Deletion) -> Vec<String> {
        let volume = volume_word(args.controller, args.volume);
        let mut argv = raid(args.controller, &["delete", &volume]);
        options(&mut argv, &[("size", args.size.map(|size| size.to_string()))]);
        argv
    }

    fn input(args: &Deletion) -> Option<Secret> {
        Some(Secret::from(args.confirm.clone()))
    }

    fn subject(args: &Deletion) -> Option<String> {
        Some(args.volume.to_string())
    }

    fn examples() -> Examples<Deletion> {
        let good = vec![Deletion { controller: 0, volume: 0, size: None, confirm: "data".into() }];
        let bad = vec![
            json!({ "controller": 0, "volume": 0, "size": -1, "confirm": "data" }),
            json!({ "controller": 0, "volume": 0 }),
            json!({ "controller": 0, "volume": 0, "confirm": "" }),
            json!({ "controller": 0, "volume": -1, "confirm": "data" }),
        ];
        examples(good, bad, None)
    }
}

/// What to change of a volume: one at least.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub controller: i64,
    pub volume: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_cache: Option<String>,
}

impl Args for Settings {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        VOLUME,
        NAME,
        WRITE_CACHE,
        READ_CACHE,
        Field::one_of("disk_cache", "What the disks' own caches do.", &DISK_CACHE).optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        number("volume", self.volume, VOLUME_MAX)?;
        name(self.name.as_deref())?;
        may_be_one_of("write", self.write.as_deref(), &WRITE)?;
        may_be_one_of("read", self.read.as_deref(), &READ)?;
        may_be_one_of("disk_cache", self.disk_cache.as_deref(), &DISK_CACHE)?;
        let given = [&self.name, &self.write, &self.read, &self.disk_cache];
        if given.iter().all(|value| value.is_none()) {
            return Err(refused("name", "say at least one of name, write, read and disk_cache"));
        }
        Ok(())
    }
}

/// `storage raid rename`, or `storage raid cache` when the name stays.
pub struct Set;

impl Action for Set {
    const ID: &'static str = "storage.raid-set";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/volumes/{volume}";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change a RAID volume";
    type Args = Settings;

    fn argv(args: &Settings) -> Vec<String> {
        let verb = if args.name.is_some() { "rename" } else { "cache" };
        let mut argv = raid(args.controller, &[verb]);
        options(
            &mut argv,
            &[
                ("write", args.write.clone()),
                ("read", args.read.clone()),
                ("disk-cache", args.disk_cache.clone()),
            ],
        );
        // A name may start with a dash, which `--` keeps from being read as
        // an option.
        if args.name.as_deref().is_some_and(|name| name.starts_with('-')) {
            argv.push("--".into());
        }
        argv.push(volume_word(args.controller, args.volume));
        argv.extend(args.name.clone());
        argv
    }

    fn subject(args: &Settings) -> Option<String> {
        Some(args.volume.to_string())
    }

    fn examples() -> Examples<Settings> {
        let good = vec![Settings {
            name: Some("data".into()),
            write: Some("through".into()),
            ..Settings::default()
        }];
        let bad = vec![
            json!({ "controller": 0, "volume": 0 }),
            json!({ "controller": 0, "volume": 0, "name": "a\tb" }),
            json!({ "controller": 0, "volume": 0, "write": "on" }),
            json!({ "controller": 0, "volume": 0, "disk_cache": "back" }),
        ];
        let back = json!({ "controller": 0, "volume": 0, "name": "data", "write": "back" });
        examples(good, bad, Some(("storage.raid-set", back)))
    }
}

/// A free disk to make a spare, of every volume or of one.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewSpare {
    pub controller: i64,
    pub bay: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
}

impl Args for NewSpare {
    const FIELDS: &'static [Field] = &[CONTROLLER, BAY, SERIAL, VOLUME.optional()];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bay("bay", &self.bay)?;
        serial(self.serial.as_deref())?;
        self.volume.map_or(Ok(()), |volume| number("volume", volume, VOLUME_MAX))
    }
}

/// `storage raid spare`.
pub struct Spare;

impl Action for Spare {
    const ID: &'static str = "storage.raid-spare";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/spares";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make a disk a hot spare";
    type Args = NewSpare;

    fn argv(args: &NewSpare) -> Vec<String> {
        let mut argv = raid(args.controller, &["spare", &args.bay]);
        let volume = args.volume.map(|volume| volume_word(args.controller, volume));
        options(&mut argv, &[("serial", args.serial.clone()), ("for", volume)]);
        argv
    }

    fn subject(args: &NewSpare) -> Option<String> {
        Some(args.bay.clone())
    }

    fn examples() -> Examples<NewSpare> {
        let good = vec![NewSpare { controller: 0, bay: "3".into(), serial: None, volume: None }];
        let bad = vec![
            json!({ "controller": 0 }),
            json!({ "controller": 0, "bay": "x" }),
            json!({ "controller": 0, "bay": "3", "volume": -1 }),
        ];
        let undo = json!({ "controller": 0, "bay": "3" });
        examples(good, bad, Some(("storage.raid-unspare", undo)))
    }
}

/// A disk, by its bay and its serial number.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InBay {
    pub controller: i64,
    pub bay: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
}

impl Args for InBay {
    const FIELDS: &'static [Field] = &[CONTROLLER, BAY, SERIAL];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bay("bay", &self.bay)?;
        serial(self.serial.as_deref())
    }
}

/// The verb `verb` on the disk `args` names.
fn one_disk(args: &InBay, verb: &str) -> Vec<String> {
    let mut argv = raid(args.controller, &[verb, &args.bay]);
    options(&mut argv, &[("serial", args.serial.clone())]);
    argv
}

fn bay_examples(undo: Option<(&'static str, Value)>) -> Examples<InBay> {
    let bad = vec![
        json!({ "controller": 0 }),
        json!({ "controller": 0, "bay": "" }),
        json!({ "controller": 0, "bay": "raid0:bay3" }),
        json!({ "controller": 0, "bay": "--yes" }),
        json!({ "controller": 0, "bay": "3", "serial": "" }),
        json!({ "controller": 0, "bay": "3", "serial": "S1\tto=off" }),
    ];
    examples(vec![InBay { controller: 0, bay: "3".into(), serial: None }], bad, undo)
}

/// `storage raid unspare`.
pub struct Unspare;

impl Action for Unspare {
    const ID: &'static str = "storage.raid-unspare";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/spares/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Take a hot spare out of use";
    type Args = InBay;

    fn argv(args: &InBay) -> Vec<String> {
        one_disk(args, "unspare")
    }

    fn subject(args: &InBay) -> Option<String> {
        Some(args.bay.clone())
    }

    fn examples() -> Examples<InBay> {
        bay_examples(Some(("storage.raid-spare", json!({ "controller": 0, "bay": "3" }))))
    }
}

/// What a disk is to become.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiskTo {
    pub controller: i64,
    pub bay: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    pub to: String,
}

impl Args for DiskTo {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        BAY,
        SERIAL,
        Field::one_of("to", "What the disk is to become.", &DISK_STATES),
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bay("bay", &self.bay)?;
        serial(self.serial.as_deref())?;
        one_of("to", &self.to, &DISK_STATES)
    }
}

/// `storage raid offline`, `online`, `rebuild`, `without-raid` and
/// `with-raid`. The page asks before the two that lose protection or data,
/// so the command is given `--yes` for them.
pub struct DiskState;

impl Action for DiskState {
    const ID: &'static str = "storage.raid-disk";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/disks/state";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change a RAID disk's state";
    type Args = DiskTo;

    fn argv(args: &DiskTo) -> Vec<String> {
        let mut argv = raid(args.controller, &[&args.to, &args.bay]);
        options(&mut argv, &[("serial", args.serial.clone())]);
        if matches!(args.to.as_str(), "offline" | "with-raid") {
            argv.push("--yes".into());
        }
        argv
    }

    fn subject(args: &DiskTo) -> Option<String> {
        Some(args.bay.clone())
    }

    fn examples() -> Examples<DiskTo> {
        let good =
            vec![DiskTo { controller: 0, bay: "1".into(), serial: None, to: "offline".into() }];
        let bad = vec![
            json!({ "controller": 0, "bay": "1" }),
            json!({ "controller": 0, "bay": "1", "to": "remove" }),
        ];
        examples(good, bad, None)
    }
}

/// `storage raid remove`: spins a disk down and blinks its bay.
pub struct Remove;

impl Action for Remove {
    const ID: &'static str = "storage.raid-remove";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/disks/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Get a disk ready to take out";
    type Args = InBay;

    fn argv(args: &InBay) -> Vec<String> {
        one_disk(args, "remove")
    }

    fn subject(args: &InBay) -> Option<String> {
        Some(args.bay.clone())
    }

    fn examples() -> Examples<InBay> {
        bay_examples(None)
    }
}

/// A patrol read to start or stop, or its schedule.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PatrolChange {
    pub controller: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

impl Args for PatrolChange {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        Field::one_of("to", "Start or stop a patrol read now. Not with mode.", &PATROL_RUN)
            .optional(),
        Field::one_of(
            "mode",
            "Whether patrol reads run by themselves. Not with to.",
            &PATROL_MODES,
        )
        .optional(),
        Field::number(
            "every",
            "The seconds from one patrol read to the next, with mode auto.",
            0,
            SECONDS_MAX,
        )
        .optional(),
        Field::number(
            "next",
            "The seconds until the next patrol read, with mode auto.",
            0,
            SECONDS_MAX,
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        may_be_one_of("to", self.to.as_deref(), &PATROL_RUN)?;
        may_be_one_of("mode", self.mode.as_deref(), &PATROL_MODES)?;
        if self.to.is_some() == self.mode.is_some() {
            return Err(refused("to", "say either to or mode"));
        }
        for (field, seconds) in [("every", self.every), ("next", self.next)] {
            let Some(seconds) = seconds else { continue };
            number(field, seconds, SECONDS_MAX)?;
            if self.mode.as_deref() != Some("auto") {
                return Err(refused(field, "every and next go with mode auto"));
            }
        }
        Ok(())
    }
}

/// `storage raid patrol start|stop` and `patrol schedule`.
pub struct Patrol;

impl Action for Patrol {
    const ID: &'static str = "storage.raid-patrol";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/patrol";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Start, stop or schedule patrol reads";
    type Args = PatrolChange;

    fn argv(args: &PatrolChange) -> Vec<String> {
        if let Some(to) = &args.to {
            return raid(args.controller, &["patrol", to]);
        }
        let mode = args.mode.as_deref().unwrap_or_default();
        let mut argv = raid(args.controller, &["patrol", "schedule", mode]);
        options(
            &mut argv,
            &[
                ("every", args.every.map(|seconds| seconds.to_string())),
                ("next", args.next.map(|seconds| seconds.to_string())),
            ],
        );
        argv
    }

    fn subject(args: &PatrolChange) -> Option<String> {
        args.to.clone().or_else(|| args.mode.clone())
    }

    fn examples() -> Examples<PatrolChange> {
        let good = vec![
            PatrolChange { to: Some("start".into()), ..PatrolChange::default() },
            PatrolChange {
                mode: Some("auto".into()),
                every: Some(604_800),
                ..PatrolChange::default()
            },
        ];
        let bad = vec![
            json!({ "controller": 0 }),
            json!({ "controller": 0, "to": "start", "mode": "auto" }),
            json!({ "controller": 0, "to": "pause" }),
            json!({ "controller": 0, "mode": "off", "every": 60 }),
            json!({ "controller": 0, "mode": "auto", "next": -1 }),
        ];
        let stop = json!({ "controller": 0, "to": "stop" });
        examples(good, bad, Some(("storage.raid-patrol", stop)))
    }
}

/// `storage raid foreign import`.
pub struct Import;

impl Action for Import {
    const ID: &'static str = "storage.raid-import";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/foreign/import";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Import another controller's volumes";
    type Args = Of;

    fn argv(args: &Of) -> Vec<String> {
        raid(args.controller, &["foreign", "import"])
    }

    fn subject(args: &Of) -> Option<String> {
        Some(args.controller.to_string())
    }

    fn examples() -> Examples<Of> {
        of_examples()
    }
}

/// Setups to forget, and what was typed to confirm it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Clearing {
    pub controller: i64,
    pub confirm: String,
}

impl Args for Clearing {
    const FIELDS: &'static [Field] =
        &[CONTROLLER, Field::document("confirm", "The word clear, typed to confirm.", CONFIRM_MAX)];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        typed(&self.confirm)
    }
}

/// `storage raid foreign clear`, which asks for `clear` to be typed.
pub struct Clear;

impl Action for Clear {
    const ID: &'static str = "storage.raid-clear";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/foreign/clear";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Forget another controller's setups";
    type Args = Clearing;

    fn argv(args: &Clearing) -> Vec<String> {
        raid(args.controller, &["foreign", "clear"])
    }

    fn input(args: &Clearing) -> Option<Secret> {
        Some(Secret::from(args.confirm.clone()))
    }

    fn subject(args: &Clearing) -> Option<String> {
        Some(args.controller.to_string())
    }

    fn examples() -> Examples<Clearing> {
        let good = vec![Clearing { controller: 0, confirm: "clear".into() }];
        let bad = vec![json!({ "controller": 0 }), json!({ "controller": 0, "confirm": "" })];
        examples(good, bad, None)
    }
}

/// A self-test to start or stop.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelfTest {
    pub controller: i64,
    pub bay: String,
    pub kind: String,
}

impl Args for SelfTest {
    const FIELDS: &'static [Field] = &[
        CONTROLLER,
        BAY,
        Field::one_of("kind", "A short or an extended self-test, or stop to end one.", &TEST_KINDS),
    ];

    fn check(&self) -> Result<(), Bad> {
        number("controller", self.controller, CONTROLLER_MAX)?;
        bay("bay", &self.bay)?;
        one_of("kind", &self.kind, &TEST_KINDS)
    }
}

/// `storage raid test BAY short|extended|stop`.
pub struct Test;

impl Action for Test {
    const ID: &'static str = "storage.raid-test";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/storage/raid/{controller}/test";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Test a RAID disk";
    type Args = SelfTest;

    fn argv(args: &SelfTest) -> Vec<String> {
        raid(args.controller, &["test", &args.bay, &args.kind])
    }

    fn subject(args: &SelfTest) -> Option<String> {
        Some(args.bay.clone())
    }

    fn examples() -> Examples<SelfTest> {
        let good = vec![SelfTest { controller: 0, bay: "0".into(), kind: "short".into() }];
        let bad = vec![
            json!({ "controller": 0, "bay": "0" }),
            json!({ "controller": 0, "bay": "0", "kind": "long" }),
        ];
        let stop = json!({ "controller": 0, "bay": "0", "kind": "stop" });
        examples(good, bad, Some(("storage.raid-test", stop)))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::{REGISTRY, Registered};
    use super::*;
    use crate::admind::mcp::offer::{Never, Offer, offer};

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// The words after `storage raid -c 0` that `id` runs for `args`.
    fn words(id: &str, args: Value) -> Vec<String> {
        let argv = action(id).prepare(args).unwrap().argv;
        assert_eq!(argv[..4], ["storage", "raid", "-c", "0"], "{id}");
        argv[4..].to_vec()
    }

    #[test]
    fn each_action_runs_the_verb_of_storage_raid_that_does_it() {
        let c = 0;
        for (id, args, expected) in [
            (
                "storage.raid-levels",
                json!({ "controller": c, "bays": "4,5", "stripe": "64K" }),
                "levels --bays 4,5 --stripe 64K --json",
            ),
            ("storage.raid-tests", json!({ "controller": c }), "test --json"),
            (
                "storage.raid-blink",
                json!({ "controller": c, "bays": "0:4,0:5", "to": "off" }),
                "blink --off 0:4 0:5",
            ),
            (
                "storage.raid-create",
                json!({ "controller": c, "level": "raid10", "bays": "0,1,2,3", "spans": 2,
                    "size": "1T", "stripe": "128K", "write": "back", "read": "none",
                    "start": "full", "name": "data" }),
                "create --level raid10 --bays 0,1,2,3 --spans 2 --size 1T --stripe 128K \
                 --write back --read none --name data --full",
            ),
            (
                "storage.raid-delete",
                json!({ "controller": c, "volume": 1, "size": 1_000_000, "confirm": "data" }),
                "delete raid0:vol1 --size 1000000",
            ),
            (
                "storage.raid-set",
                json!({ "controller": c, "volume": 1, "name": "new", "disk_cache": "off" }),
                "rename --disk-cache off raid0:vol1 new",
            ),
            (
                "storage.raid-set",
                json!({ "controller": c, "volume": 1, "name": "-x" }),
                "rename -- raid0:vol1 -x",
            ),
            (
                "storage.raid-set",
                json!({ "controller": c, "volume": 1, "write": "through", "read": "ahead" }),
                "cache --write through --read ahead raid0:vol1",
            ),
            (
                "storage.raid-spare",
                json!({ "controller": c, "bay": "3", "serial": "S3", "volume": 0 }),
                "spare 3 --serial S3 --for raid0:vol0",
            ),
            ("storage.raid-unspare", json!({ "controller": c, "bay": "3" }), "unspare 3"),
            (
                "storage.raid-disk",
                json!({ "controller": c, "bay": "1", "serial": "S1", "to": "with-raid" }),
                "with-raid 1 --serial S1 --yes",
            ),
            (
                "storage.raid-disk",
                json!({ "controller": c, "bay": "1", "to": "rebuild" }),
                "rebuild 1",
            ),
            (
                "storage.raid-remove",
                json!({ "controller": c, "bay": "1", "serial": "S1" }),
                "remove 1 --serial S1",
            ),
            ("storage.raid-patrol", json!({ "controller": c, "to": "stop" }), "patrol stop"),
            (
                "storage.raid-patrol",
                json!({ "controller": c, "mode": "auto", "every": 3600, "next": 60 }),
                "patrol schedule auto --every 3600 --next 60",
            ),
            ("storage.raid-import", json!({ "controller": c }), "foreign import"),
            ("storage.raid-clear", json!({ "controller": c, "confirm": "clear" }), "foreign clear"),
            (
                "storage.raid-test",
                json!({ "controller": c, "bay": "4", "kind": "extended" }),
                "test 4 extended",
            ),
        ] {
            let expected: Vec<&str> = expected.split(' ').collect();
            assert_eq!(words(id, args), expected, "{id}");
        }
    }

    #[test]
    fn what_was_typed_to_confirm_goes_to_the_command_s_input() {
        for (id, args, typed) in [
            (
                "storage.raid-delete",
                json!({ "controller": 0, "volume": 0, "confirm": "sda" }),
                "sda",
            ),
            ("storage.raid-clear", json!({ "controller": 0, "confirm": "clear" }), "clear"),
        ] {
            let prepared = action(id).prepare(args).unwrap();
            assert_eq!(prepared.input.unwrap().bytes(), typed.as_bytes(), "{id}");
            assert!(!prepared.argv.iter().any(|word| word == "--yes"), "{id}");
            assert_eq!(offer(action(id)), Err(Never::Document), "{id}");
        }
        assert_eq!(offer(action("storage.raid-create")), Ok(Offer::Ask));
        assert_eq!(offer(action("storage.raid-levels")), Ok(Offer::Read));
    }

    #[test]
    fn a_refusal_is_in_the_command_s_words() {
        let why = |id: &str, args: Value| action(id).prepare(args).unwrap_err().detail;
        assert_eq!(
            why("storage.raid-create", json!({ "controller": 0, "level": "2", "bays": "0" })),
            "2 is not a level: raid0, 1, 5, 6, 10, 50 or 60. Nothing was done."
        );
        assert_eq!(
            why("storage.raid-remove", json!({ "controller": 0, "bay": "x" })),
            "X is not a bay: give a slot, as 4, or a backplane and slot, as 0:4. Nothing was done."
        );
    }
}
