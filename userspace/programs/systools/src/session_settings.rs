// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `session settings`: says, or sets, what the sign-in screen's file
//! session.toml(5) holds for the web console's Accounts page: whether the
//! screen shows the people, who may shut down from it, which account signs
//! in at start and the longest a session may idle before it locks; and for
//! its Hardware page and Settings, when the screens turn off and the
//! machine sleeps and what the lid, the power button and an almost empty
//! battery do ([`KEYS`]). The file's other keys (`sign-in-screen-off` and
//! the rest) are the administrator's to write with an editor, and stay as
//! they are, with every comment, as [`settings_edit`] keeps them.
//!
//! sessiond(8) reads the file when it starts, and again when this command
//! changed it: `show-people` counts from its next start on, `auto-sign-in`
//! from the next restart of the machine, and the rest at once. The command
//! never restarts sessiond, as that locks every session.
//!
//! When a value does not take, `session settings` says which and why;
//! `log sessiond` says what sessiond made of the file.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

use serde::Serialize;
use toml_edit::DocumentMut;

use crate::args::{Arg, Args};
use crate::settings_edit::{self, Changed};
use crate::util::{self, Fail, fail, usage};

/// The file, which sessiond's own reader names as well.
const PATH: &str = "/system/settings/session.toml";

/// The mode of the file when it is made: every account reads it, and root
/// writes it.
const MODE: u32 = 0o644;

/// The longest a time may be, in seconds: a day, as sessiond reads it.
const SECONDS_MOST: i64 = 86_400;

/// What the usage line says.
const USAGE: &str = "usage: session settings [--json] [--show-people on|off] [--power-at-sign-in \
                     anyone|administrators] [--auto-sign-in off|NAME] [--lock-after-most \
                     off|SECONDS] [--screen-off off|SECONDS] [--screen-off-on-battery \
                     off|SECONDS] [--sleep off|SECONDS] [--sleep-on-battery off|SECONDS] \
                     [--lid-close sleep|lock|nothing] [--lid-close-on-battery \
                     sleep|lock|nothing] [--power-button shut-down|sleep|nothing] \
                     [--battery-critical off|PERCENT] [--battery-critical-does \
                     shut-down|sleep]";

/// The most `battery-critical` may be, in percent, as sessiond reads it.
const CRITICAL_MOST: i64 = 20;

/// A value of one of [`KEYS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Value {
    /// Seconds or percent; 0 is off.
    Number(i64),
    Word(&'static str),
}

/// What one of [`KEYS`] takes.
#[derive(Clone, Copy, Debug)]
enum Takes {
    /// 0 to this many, and `off` for 0.
    Number(i64, &'static str),
    Words(&'static [&'static str]),
}

/// A key of the machine's sleep and power: its name, which is the option's
/// too, what it takes, and what sessiond has without it.
struct Key {
    name: &'static str,
    takes: Takes,
    built_in: Value,
}

const LID: Takes = Takes::Words(&["sleep", "lock", "nothing"]);
const SECONDS: Takes = Takes::Number(SECONDS_MOST, "seconds");

/// The keys of the screens, sleep and power (ADR 1183).
const KEYS: [Key; 9] = [
    Key { name: "screen-off", takes: SECONDS, built_in: Value::Number(600) },
    Key { name: "screen-off-on-battery", takes: SECONDS, built_in: Value::Number(300) },
    Key { name: "sleep", takes: SECONDS, built_in: Value::Number(0) },
    Key { name: "sleep-on-battery", takes: SECONDS, built_in: Value::Number(900) },
    Key { name: "lid-close", takes: LID, built_in: Value::Word("sleep") },
    Key { name: "lid-close-on-battery", takes: LID, built_in: Value::Word("sleep") },
    Key {
        name: "power-button",
        takes: Takes::Words(&["shut-down", "sleep", "nothing"]),
        built_in: Value::Word("shut-down"),
    },
    Key {
        name: "battery-critical",
        takes: Takes::Number(CRITICAL_MOST, "percent"),
        built_in: Value::Number(3),
    },
    Key {
        name: "battery-critical-does",
        takes: Takes::Words(&["shut-down", "sleep"]),
        built_in: Value::Word("shut-down"),
    },
];

impl Key {
    /// The value the option was given as `text`, or what it takes.
    fn asked(&self, text: &str) -> Result<Value, String> {
        let value = match self.takes {
            Takes::Number(_, _) if text == "off" => Some(Value::Number(0)),
            Takes::Number(most, _) => {
                let number = text.parse().ok().filter(|number| (0..=most).contains(number));
                number.map(Value::Number)
            }
            Takes::Words(words) => {
                words.iter().find(|word| **word == text).map(|word| Value::Word(word))
            }
        };
        value.ok_or_else(|| match self.takes {
            Takes::Number(most, unit) => format!("{} is off, or 1 to {most} {unit}", self.name),
            Takes::Words(words) => format!("{} is {}", self.name, words.join(" or ")),
        })
    }

    /// What the file's `table` says, as sessiond reads it: a value that is
    /// none of the key's is as built.
    fn read(&self, table: &toml::Table) -> Value {
        let text = match table.get(self.name) {
            Some(toml::Value::Integer(number)) => number.to_string(),
            Some(toml::Value::String(word)) if word != "off" => word.clone(),
            _ => return self.built_in,
        };
        self.asked(&text).unwrap_or(self.built_in)
    }
}

/// Who may shut down or restart from the sign-in screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Power {
    Anyone,
    Administrators,
}

impl Power {
    fn word(self) -> &'static str {
        match self {
            Power::Anyone => "anyone",
            Power::Administrators => "administrators",
        }
    }
}

/// A key that is given a value or taken away: `off` on the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Wanted<T> {
    Off,
    Is(T),
}

/// What a person asked to set; each is left as it is when none.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    show_people: Option<bool>,
    power: Option<Power>,
    auto_sign_in: Option<Wanted<String>>,
    lock_after_most: Option<Wanted<i64>>,
    /// Those of [`KEYS`] to set, by their names.
    keys: BTreeMap<&'static str, Value>,
}

/// What the file says, as `--json` prints it.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Report {
    /// The shape of this object: 1.
    format: u8,
    show_people: bool,
    power_at_sign_in: &'static str,
    /// The account that signs in at start, null for none.
    auto_sign_in: Option<String>,
    /// The longest idle time in seconds, null for the person's own.
    lock_after_most: Option<i64>,
    /// Each of [`KEYS`], its name written with `_`: seconds and percent, 0
    /// for never, and words.
    #[serde(flatten)]
    keys: BTreeMap<String, Value>,
    /// Whether the graphical sign-in is on, which alone heeds the file.
    graphical_sign_in: bool,
    /// Why the file does not read, null when it does.
    wrong: Option<String>,
}

/// The settings `text` gives, or why it does not read. A key of the wrong
/// kind is as built, as sessiond reads it. `graphical` is whether the
/// graphical sign-in is on.
fn report(text: &str, graphical: bool) -> Report {
    let of = |table: &toml::Table| {
        KEYS.iter().map(|key| (key.name.replace('-', "_"), key.read(table))).collect()
    };
    let mut report = Report {
        format: 1,
        show_people: true,
        power_at_sign_in: Power::Anyone.word(),
        auto_sign_in: None,
        lock_after_most: None,
        keys: of(&toml::Table::new()),
        graphical_sign_in: graphical,
        wrong: None,
    };
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(err) => {
            report.wrong = Some(format!("{PATH}: {}", err.message()));
            return report;
        }
    };
    if let Some(show) = table.get("show-people").and_then(toml::Value::as_bool) {
        report.show_people = show;
    }
    if table.get("power-at-sign-in").and_then(toml::Value::as_str) == Some("administrators") {
        report.power_at_sign_in = Power::Administrators.word();
    }
    report.auto_sign_in = table.get("auto-sign-in").and_then(toml::Value::as_str).map(String::from);
    report.lock_after_most = table
        .get("lock-after-most")
        .and_then(toml::Value::as_integer)
        .filter(|seconds| (1..=SECONDS_MOST).contains(seconds));
    report.keys = of(&table);
    report
}

/// What the file says for `key`, one of [`KEYS`], as its option takes it; none
/// for another key and for a file that does not read.
pub(crate) fn power(key: &str) -> Option<String> {
    let key = KEYS.iter().find(|its| its.name == key)?;
    let text = settings_file::read(Path::new(PATH)).ok()?.unwrap_or_default();
    Some(match key.read(&text.parse().ok()?) {
        Value::Number(0) => "off".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::Word(word) => word.to_owned(),
    })
}

/// The report as the list a person reads.
fn list(report: &Report) -> String {
    let mut shown = format!(
        "show-people            {}\npower-at-sign-in       {}\nauto-sign-in           {}\nlock-after-most        {}\n",
        report.show_people,
        report.power_at_sign_in,
        report.auto_sign_in.as_deref().unwrap_or("off"),
        report.lock_after_most.map_or_else(|| "off".to_string(), |seconds| seconds.to_string()),
    );
    for key in &KEYS {
        let value = match report.keys.get(&key.name.replace('-', "_")) {
            None | Some(Value::Number(0)) => "off".to_string(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::Word(word)) => (*word).to_string(),
        };
        shown += &format!("{:<22} {value}\n", key.name);
    }
    if !report.graphical_sign_in {
        shown += "The graphical sign-in is off, and nothing else heeds these.\n";
    }
    if let Some(wrong) = &report.wrong {
        shown += &format!("{wrong}\nThe file does not read, so the defaults are shown.\n");
    }
    shown
}

/// Puts `value` in `slot`, which `option` has not filled before.
fn once<T>(slot: &mut Option<T>, option: &str, value: T) -> Result<(), Fail> {
    if slot.replace(value).is_some() {
        return Err(usage(format!("{option} is given twice")));
    }
    Ok(())
}

/// The options of `session settings` after its name: what is asked to be
/// set, and whether `--json` was given.
fn asked(args: &mut Args) -> Result<(Asked, bool), Fail> {
    let mut asked = Asked::default();
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(option) if option == "json" => json = true,
            Arg::Long(option) if option == "show-people" => {
                let show = match args.text()?.as_str() {
                    "on" => true,
                    "off" => false,
                    word => return Err(usage(format!("{word} is not on or off"))),
                };
                once(&mut asked.show_people, "--show-people", show)?;
            }
            Arg::Long(option) if option == "power-at-sign-in" => {
                let power = match args.text()?.as_str() {
                    "anyone" => Power::Anyone,
                    "administrators" => Power::Administrators,
                    word => {
                        return Err(usage(format!("{word} is not anyone or administrators")));
                    }
                };
                once(&mut asked.power, "--power-at-sign-in", power)?;
            }
            Arg::Long(option) if option == "auto-sign-in" => {
                let word = args.text()?;
                let wanted = if word == "off" {
                    Wanted::Off
                } else {
                    accounts::check_name(&word)
                        .map_err(|why| usage(format!("{word} is not an account's name: {why}")))?;
                    Wanted::Is(word)
                };
                once(&mut asked.auto_sign_in, "--auto-sign-in", wanted)?;
            }
            Arg::Long(option) if option == "lock-after-most" => {
                let word = args.text()?;
                let wanted = if word == "off" {
                    Wanted::Off
                } else {
                    let seconds = word
                        .parse::<i64>()
                        .ok()
                        .filter(|seconds| (1..=SECONDS_MOST).contains(seconds))
                        .ok_or_else(|| {
                            usage(format!("lock-after-most is off, or 1 to {SECONDS_MOST} seconds"))
                        })?;
                    Wanted::Is(seconds)
                };
                once(&mut asked.lock_after_most, "--lock-after-most", wanted)?;
            }
            Arg::Long(option) if KEYS.iter().any(|key| key.name == option) => {
                for key in KEYS.iter().filter(|key| key.name == option) {
                    let value = key.asked(&args.text()?).map_err(usage)?;
                    if asked.keys.insert(key.name, value).is_some() {
                        return Err(usage(format!("--{option} is given twice")));
                    }
                }
            }
            other => return Err(args.unknown(&other)),
        }
    }
    Ok((asked, json))
}

/// Whether `session settings` with `options`, the words after its name,
/// leaves a session.toml that says `text` as it is: what the web console's
/// check mode tells. None when the command would fail on either.
pub(crate) fn keeps(options: &[String], text: &str) -> Option<bool> {
    let options = options.iter().map(OsString::from).collect();
    let (asked, _) = asked(&mut Args::new("session", options)).ok()?;
    let new = settings_edit::edited(text, |document| asked.put(document)).ok()?;
    Some(new.is_none())
}

impl Asked {
    /// Makes `document`, a session.toml, say what is asked, with its
    /// comments and other keys kept.
    fn put(&self, document: &mut DocumentMut) -> Result<(), String> {
        let root = document.as_table_mut();
        if let Some(show) = self.show_people {
            settings_edit::set_bool(root, "show-people", show);
        }
        if let Some(power) = self.power {
            settings_edit::set_string(root, "power-at-sign-in", power.word());
        }
        match &self.auto_sign_in {
            Some(Wanted::Is(name)) => settings_edit::set_string(root, "auto-sign-in", name),
            Some(Wanted::Off) => {
                settings_edit::remove_key(root, "auto-sign-in");
            }
            None => {}
        }
        match self.lock_after_most {
            Some(Wanted::Is(seconds)) => {
                settings_edit::set_integer(root, "lock-after-most", seconds);
            }
            Some(Wanted::Off) => {
                settings_edit::remove_key(root, "lock-after-most");
            }
            None => {}
        }
        for (key, value) in &self.keys {
            match value {
                Value::Number(number) => settings_edit::set_integer(root, key, *number),
                Value::Word(word) => settings_edit::set_string(root, key, word),
            }
        }
        Ok(())
    }
}

/// Makes the session.toml at `path` say what `asked` asks; gives whether it
/// wrote.
fn set(path: &Path, asked: &Asked) -> Result<bool, Fail> {
    match settings_edit::change(path, MODE, |document| asked.put(document)) {
        Ok(changed) => Ok(changed),
        Err(Changed::Edit { error, .. }) => Err(fail(error)),
        Err(other) => Err(fail(other.to_string())),
    }
}

/// `session settings ...`: `args` follows the word `settings`.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (asked, json) = asked(args).map_err(|why| usage(format!("{}\n{USAGE}", why.message)))?;
    let path = Path::new(PATH);
    if asked == Asked::default() {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(util::failed(&PATH, err)),
        };
        let report = report(&text, crate::session::graphical_sign_in_on());
        if json {
            let line = serde_json::to_string(&report).map_err(|err| fail(err.to_string()))?;
            println!("{line}");
        } else {
            print!("{}", list(&report));
        }
        return Ok(0);
    }
    if json {
        return Err(usage(format!("--json only says the settings\n{USAGE}")));
    }
    if util::own_user() != 0 {
        return Err(fail(
            "only root may change the sign-in screen's settings: run it with elevate, as \
             `elevate session settings ...`"
                .into(),
        ));
    }
    if let Some(Wanted::Is(name)) = &asked.auto_sign_in {
        let text =
            |path: &str| std::fs::read_to_string(path).map_err(|err| util::failed(&path, err));
        if let Some(why) = auto_refusal(name, &text(accounts::PASSWD)?, &text(accounts::GROUP)?) {
            return Err(fail(why));
        }
    }
    if !set(path, &asked)? {
        println!("{PATH} says so already.");
        return Ok(0);
    }
    // A machine whose graphical sign-in is off has nobody to tell.
    let told = crate::session::tell("settings")?;
    if told && asked.show_people.is_none() && asked.auto_sign_in.is_none() {
        println!("{PATH} is changed, and counts from now on.");
    } else if told {
        println!(
            "{PATH} is changed. What the sign-in screen shows changes after the next restart of \
             the machine, or of sessiond, which locks every session."
        );
    } else {
        println!(
            "{PATH} is changed. The graphical sign-in is not running, and heeds it once it is."
        );
    }
    if let Some(Wanted::Is(name)) = &asked.auto_sign_in {
        println!("{name}'s session opens by itself from the next start of the machine.");
    }
    Ok(0)
}

/// Why the account `name` may not sign in by itself at the boot, if it may
/// not, by the passwd file `passwd` and the group file `group`: it is no
/// person's, it is the guest's, or it is an administrator's (SES-104).
/// authd checks again at each boot, as an account may become an
/// administrator after.
fn auto_refusal(name: &str, passwd: &str, group: &str) -> Option<String> {
    let users = accounts::users(passwd);
    let Some(user) = users.entries().find(|user| user.name == name) else {
        return Some(format!("there is no account {name}"));
    };
    if !user.is_person()
        || accounts::guest::BLOCK.contains(&user.uid)
        || name == accounts::guest::NAME
    {
        return Some(format!("{name} is not a person's account that signs in at the screen"));
    }
    if accounts::is_admin(user, &accounts::groups(group)) {
        return Some(format!(
            "{name} is an administrator, whose session never opens by itself: an unattended \
             machine would be root's to anyone who walks up (SES-104)"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_administrator_or_the_guest_never_signs_in_by_itself() {
        let passwd = "root:x:0:0:root:/root:/system/commands/nukesh\n\
                      ana:x:1000:1000:Ana Lima:/users/ana:/system/commands/nukesh\n\
                      bo:x:1001:1001:Bo:/users/bo:/system/commands/nukesh\n\
                      guest:x:59000:59000:Guest:/users/guest:/system/commands/nukesh\n";
        let group = "ana:x:1000:\nbo:x:1001:\nadmins:x:10:bo\n";
        assert_eq!(super::auto_refusal("ana", passwd, group), None);
        let refused = |name: &str| super::auto_refusal(name, passwd, group).unwrap_or_default();
        assert!(refused("bo").contains("SES-104"));
        assert!(refused("root").contains("not a person's"));
        assert!(refused("guest").contains("not a person's"));
        assert!(refused("cy").contains("no account cy"));
    }

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn edited(text: &str, asked: &Asked) -> Option<String> {
        let dir = std::env::temp_dir().join(format!("session-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let path = dir.join(format!("{}.toml", MADE.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&path, text).unwrap();
        let changed = set(&path, asked).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        changed.then_some(after)
    }

    #[test]
    fn the_file_is_read_as_sessiond_reads_it() {
        let got = report(
            "show-people = false\npower-at-sign-in = \"administrators\"\nauto-sign-in = \"ana\"\nlock-after-most = 600\n",
            true,
        );
        assert!(!got.show_people);
        assert_eq!(got.power_at_sign_in, "administrators");
        assert_eq!(got.auto_sign_in.as_deref(), Some("ana"));
        assert_eq!(got.lock_after_most, Some(600));
        assert_eq!(got.wrong, None);
        let none = report("", true);
        assert!(none.show_people);
        assert_eq!(
            (none.power_at_sign_in, none.auto_sign_in, none.lock_after_most),
            ("anyone", None, None)
        );
        assert_eq!(report("lock-after-most = 0\n", true).lock_after_most, None);
        assert!(report("show-people = \n", true).wrong.is_some());
    }

    #[test]
    fn the_keys_of_sleep_are_read_as_built_or_as_set_and_written_out() {
        let built = report("", true);
        assert_eq!(built.keys["sleep_on_battery"], Value::Number(900));
        assert_eq!(built.keys["lid_close"], Value::Word("sleep"));
        let text = "screen-off = 120\nsleep = 3600\nlid-close = \"lock\"\npower-button = \"off\"\n\
                    battery-critical = 50\nbattery-critical-does = \"sleep\"\n";
        let set = report(text, false);
        assert_eq!(set.keys["sleep"], Value::Number(3600));
        assert_eq!(set.keys["screen_off"], Value::Number(120));
        assert_eq!(built.keys["screen_off_on_battery"], Value::Number(300));
        assert_eq!(set.keys["lid_close"], Value::Word("lock"));
        assert_eq!(set.keys["battery_critical_does"], Value::Word("sleep"));
        // What sessiond does not take is as built.
        assert_eq!(set.keys["power_button"], Value::Word("shut-down"));
        assert_eq!(set.keys["battery_critical"], Value::Number(3));
        let json = serde_json::to_value(&set).unwrap();
        assert_eq!((&json["sleep"], &json["lid_close"]), (&3600.into(), &"lock".into()));
        let list = list(&set);
        assert!(list.contains("sleep                  3600\n"), "{list}");
        assert!(list.contains("The graphical sign-in is off"), "{list}");
        assert!(super::list(&built).contains("\nsleep                  off\n"));
    }

    #[test]
    fn the_keys_of_sleep_are_asked_for_by_their_names_and_written() {
        let asked = |words: &[&str]| {
            let words = words.iter().map(std::ffi::OsString::from).collect();
            super::asked(&mut Args::new("session", words)).map(|(asked, _)| asked)
        };
        let wanted = ["--sleep", "off", "--lid-close", "nothing", "--screen-off-on-battery", "60"];
        let asks = asked(&wanted).unwrap_or_default();
        assert_eq!(
            edited("sleep = 60\n", &asks).unwrap(),
            "sleep = 0\nlid-close = \"nothing\"\nscreen-off-on-battery = 60\n"
        );
        for wrong in [
            &["--sleep", "soon"][..],
            &["--sleep", "-1"],
            &["--sleep", "86401"],
            &["--lid-close", "shut-down"],
            &["--power-button", "restart"],
            &["--battery-critical", "21"],
            &["--sleep", "1", "--sleep", "2"],
            &["--screen-off", "86401"],
        ] {
            assert!(asked(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_set_keeps_the_comments_and_the_keys_it_does_not_know() {
        let text = "# the screen\nscreen-off = 300 # five minutes\nshow-people = true\n";
        let asked = Asked { show_people: Some(false), ..Asked::default() };
        assert_eq!(
            edited(text, &asked).unwrap(),
            "# the screen\nscreen-off = 300 # five minutes\nshow-people = false\n"
        );
    }

    #[test]
    fn off_takes_a_key_away_and_the_same_value_writes_nothing() {
        let asked = Asked { lock_after_most: Some(Wanted::Off), ..Asked::default() };
        assert_eq!(edited("lock-after-most = 600\n", &asked).unwrap(), "");
        assert_eq!(edited("screen-off = 1\n", &asked), None);
        let same = Asked { power: Some(Power::Anyone), ..Asked::default() };
        assert_eq!(edited("power-at-sign-in = \"anyone\"\n", &same), None);
    }
}
