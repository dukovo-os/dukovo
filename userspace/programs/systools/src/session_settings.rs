// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `session settings`: says, or sets, what the sign-in screen's file
//! session.toml(5) holds for the web console's Accounts page: whether the
//! screen shows the people, who may shut down from it, which account signs
//! in at start and the longest a session may idle before it locks. The
//! file's other keys (`screen-off`, `sign-in-screen-off` and the rest) are
//! the administrator's to write with an editor, and stay as they are, with
//! every comment, as [`settings_edit`] keeps them.
//!
//! sessiond(8) reads the file when it starts, and `auto-sign-in` at its
//! first start since the boot alone, so a change takes effect after the
//! next restart of the machine, or of sessiond, which locks every session;
//! `auto-sign-in` after the next restart of the machine. The command never
//! restarts it.
//!
//! When a value does not take, `session settings` says which and why;
//! `log sessiond` says what sessiond made of the file.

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
                     off|SECONDS]";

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
    /// Why the file does not read, null when it does.
    wrong: Option<String>,
}

/// The settings `text` gives, or why it does not read. A key of the wrong
/// kind is as built, as sessiond reads it.
fn report(text: &str) -> Report {
    let mut report = Report {
        format: 1,
        show_people: true,
        power_at_sign_in: Power::Anyone.word(),
        auto_sign_in: None,
        lock_after_most: None,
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
    report
}

/// The report as the list a person reads.
fn list(report: &Report) -> String {
    let mut shown = format!(
        "show-people          {}\npower-at-sign-in     {}\nauto-sign-in         {}\nlock-after-most      {}\n",
        report.show_people,
        report.power_at_sign_in,
        report.auto_sign_in.as_deref().unwrap_or("off"),
        report.lock_after_most.map_or_else(|| "off".to_string(), |seconds| seconds.to_string()),
    );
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
            other => return Err(args.unknown(&other)),
        }
    }
    Ok((asked, json))
}

/// Makes the session.toml at `path` say what `asked` asks, with its
/// comments and other keys kept; gives whether it wrote.
fn set(path: &Path, asked: &Asked) -> Result<bool, Fail> {
    let edit = |document: &mut DocumentMut| -> Result<(), String> {
        let root = document.as_table_mut();
        if let Some(show) = asked.show_people {
            settings_edit::set_bool(root, "show-people", show);
        }
        if let Some(power) = asked.power {
            settings_edit::set_string(root, "power-at-sign-in", power.word());
        }
        match &asked.auto_sign_in {
            Some(Wanted::Is(name)) => settings_edit::set_string(root, "auto-sign-in", name),
            Some(Wanted::Off) => {
                settings_edit::remove_key(root, "auto-sign-in");
            }
            None => {}
        }
        match asked.lock_after_most {
            Some(Wanted::Is(seconds)) => {
                settings_edit::set_integer(root, "lock-after-most", seconds);
            }
            Some(Wanted::Off) => {
                settings_edit::remove_key(root, "lock-after-most");
            }
            None => {}
        }
        Ok(())
    };
    match settings_edit::change(path, MODE, edit) {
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
        let report = report(&text);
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
    println!(
        "{PATH} is changed. The sign-in screen uses it after the next restart of the machine, \
         or of sessiond, which locks every session."
    );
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
        );
        assert!(!got.show_people);
        assert_eq!(got.power_at_sign_in, "administrators");
        assert_eq!(got.auto_sign_in.as_deref(), Some("ana"));
        assert_eq!(got.lock_after_most, Some(600));
        assert_eq!(got.wrong, None);
        let none = report("");
        assert!(none.show_people);
        assert_eq!(
            (none.power_at_sign_in, none.auto_sign_in, none.lock_after_most),
            ("anyone", None, None)
        );
        assert_eq!(report("lock-after-most = 0\n").lock_after_most, None);
        assert!(report("show-people = \n").wrong.is_some());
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
