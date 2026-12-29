// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/system/settings/server.toml` (server.toml(5)): where the server is
//! (`rack`) and what its electricity costs (`rate` and `currency`), which
//! the Server page of the console shows and which `hardware server set`
//! changes.
//!
//! Anyone reads the file; only root writes it. A file that is not there,
//! or does not read, says nothing: `hardware server` shows no rack and no
//! rate, and `hardware server set` refuses to write over a file it cannot
//! read, so that a mistake of a person's is mended by the person.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::util::{self, Fail, fail};

/// Where the settings are.
pub(crate) const PATH: &str = "/system/settings/server.toml";

/// The file is the machine's to read, root's to write.
const MODE: u32 = 0o644;

/// The most characters a rack location has.
const RACK_LONGEST: usize = 64;

/// What the file holds. Each key is told as it is written, so that
/// setting one keeps the others.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub(crate) struct File {
    rack: Option<String>,
    rate: Option<f64>,
    currency: Option<String>,
}

/// What a kilowatt hour costs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Rate {
    pub(crate) per_kwh: f64,
    pub(crate) currency: String,
}

impl File {
    /// What `text` says.
    fn parse(text: &str) -> Result<File, String> {
        toml::from_str(text).map_err(|error| error.message().to_string())
    }

    /// The rack location, if the file gives one.
    pub(crate) fn rack(&self) -> Option<&str> {
        self.rack.as_deref().filter(|rack| !rack.is_empty())
    }

    /// The rate, if the file gives a price above 0 and a currency that is
    /// three capital letters.
    pub(crate) fn rate(&self) -> Option<Rate> {
        let currency = self.currency.as_deref().filter(|code| is_currency(code))?;
        let per_kwh = self.rate.filter(|price| *price > 0.0)?;
        Some(Rate { per_kwh, currency: currency.to_string() })
    }
}

/// What the file at `path` says, nothing when it is not there.
///
/// # Errors
///
/// The words of what is wrong when the file is there and does not read.
pub(crate) fn read_at(path: &Path) -> Result<File, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(File::default()),
        Err(error) => return Err(format!("{}: {}", path.display(), util::strip_os_error(&error))),
    };
    File::parse(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// Whether `text` is a currency code of ISO 4217: three capital letters.
fn is_currency(text: &str) -> bool {
    text.len() == 3 && text.bytes().all(|byte| byte.is_ascii_uppercase())
}

/// A rack location: 1 to 64 characters with no control character.
///
/// # Errors
///
/// The words of what a location is, when `text` is not one.
pub(crate) fn check_rack(text: &str) -> Result<&str, String> {
    let characters = text.chars().count();
    if characters == 0 || characters > RACK_LONGEST || text.chars().any(char::is_control) {
        return Err(format!(
            "a rack location is 1 to {RACK_LONGEST} characters with no control character"
        ));
    }
    Ok(text)
}

/// A price of a kilowatt hour: 0.001 to 100, written as up to 3 digits and
/// perhaps a point with 1 to 6 more.
///
/// # Errors
///
/// The words of what a price is, when `text` is not one.
pub(crate) fn check_rate(text: &str) -> Result<f64, String> {
    let (whole, fraction) = text.split_once('.').map_or((text, None), |(a, b)| (a, Some(b)));
    let digits = |part: &str, most: usize| {
        (1..=most).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let written = digits(whole, 3) && fraction.is_none_or(|part| digits(part, 6));
    match text.parse::<f64>() {
        Ok(price) if written && (0.001..=100.0).contains(&price) => Ok(price),
        _ => Err("a rate is a number from 0.001 to 100, written with up to 3 digits, and a point \
                  and 1 to 6 digits if it needs them"
            .to_string()),
    }
}

/// A currency: three capital letters.
///
/// # Errors
///
/// The words of what a currency is, when `text` is not one.
pub(crate) fn check_currency(text: &str) -> Result<&str, String> {
    if is_currency(text) {
        return Ok(text);
    }
    Err("a currency is three capital letters, as EUR or USD (ISO 4217)".to_string())
}

/// What `hardware server set` changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    /// The rack location, or `None` to take it away.
    Rack(Option<String>),
    /// The price and its currency, or `None` to take them away.
    Rate(Option<(f64, String)>),
}

impl File {
    /// Takes `change`, and keeps what else it says.
    fn take(&mut self, change: &Change) {
        match change {
            Change::Rack(rack) => self.rack.clone_from(rack),
            Change::Rate(Some((price, currency))) => {
                self.rate = Some(*price);
                self.currency = Some(currency.clone());
            }
            Change::Rate(None) => {
                self.rate = None;
                self.currency = None;
            }
        }
    }

    /// The text of the file: its keys, as TOML.
    fn text(&self) -> String {
        let mut text = String::new();
        if let Some(rack) = &self.rack {
            let escaped = rack.replace('\\', "\\\\").replace('"', "\\\"");
            let _ = writeln!(text, "rack = \"{escaped}\"");
        }
        if let Some(rate) = self.rate {
            // A whole price is still a float in the file.
            let point = if rate.fract() == 0.0 { ".0" } else { "" };
            let _ = writeln!(text, "rate = {rate}{point}");
        }
        if let Some(currency) = &self.currency {
            let _ = writeln!(text, "currency = \"{currency}\"");
        }
        text
    }
}

/// Whether a file that says `text` says `change` already, so that
/// [`apply`] leaves it as it is; None when it does not read.
pub(crate) fn says(text: &str, change: &Change) -> Option<bool> {
    let file = File::parse(text).ok()?;
    let mut changed = file.clone();
    changed.take(change);
    Some(changed == file)
}

/// Makes the file at `path` say `change`, and keeps what else it says. A
/// file that says it already is left as it is, and none is made to say
/// nothing.
///
/// # Errors
///
/// A file that is there and does not read is left as it is, and what is
/// wrong with it told; so is a file that cannot be written.
pub(crate) fn apply(path: &Path, change: &Change) -> Result<(), Fail> {
    let mut file = read_at(path)
        .map_err(|why| fail(format!("{why}; mend it or remove it, then set it again")))?;
    let before = file.clone();
    file.take(change);
    if file == before {
        return Ok(());
    }
    util::replace_whole(path, &file.text(), MODE)
        .map_err(|error| util::failed(&path.display(), error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn folder(call: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("hardware-server-settings-{}-{call}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rate(price: f64, code: &str) -> Change {
        Change::Rate(Some((price, code.to_string())))
    }

    #[test]
    fn a_file_that_is_not_there_says_nothing_and_one_that_is_says_its_keys() {
        let dir = folder("read");
        let path = dir.join("server.toml");
        assert_eq!(read_at(&path).unwrap(), File::default());
        fs::write(&path, "rack = \"Rack B4, U12\"\nrate = 0.25\ncurrency = \"EUR\"\n").unwrap();
        let file = read_at(&path).unwrap();
        assert_eq!(file.rack(), Some("Rack B4, U12"));
        assert_eq!(file.rate(), Some(Rate { per_kwh: 0.25, currency: "EUR".into() }));
        fs::write(&path, "rate = 2\ncurrency = \"USD\"\n").unwrap();
        assert_eq!(read_at(&path).unwrap().rate().unwrap().per_kwh, 2.0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rate_needs_a_price_above_nothing_and_a_currency() {
        let says = |text: &str| toml::from_str::<File>(text).unwrap().rate();
        assert_eq!(says("rate = 0.25\n"), None);
        assert_eq!(says("currency = \"EUR\"\n"), None);
        assert_eq!(says("rate = 0\ncurrency = \"EUR\"\n"), None);
        assert_eq!(says("rate = 0.25\ncurrency = \"eur\"\n"), None);
    }

    #[test]
    fn a_file_that_does_not_read_is_told_and_never_written_over() {
        let dir = folder("broken");
        let path = dir.join("server.toml");
        fs::write(&path, "rack = [1\n").unwrap();
        let why = read_at(&path).unwrap_err();
        assert!(why.starts_with(&format!("{}: ", path.display())), "{why}");
        let refused = apply(&path, &Change::Rack(Some("A1".into()))).unwrap_err();
        assert!(
            refused.message.ends_with("; mend it or remove it, then set it again"),
            "{}",
            refused.message
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "rack = [1\n");
        fs::write(&path, "rate = \"cheap\"\n").unwrap();
        assert!(read_at(&path).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rack_is_one_to_64_characters_with_no_control_character() {
        assert_eq!(check_rack("Rack B4, U12"), Ok("Rack B4, U12"));
        assert_eq!(check_rack("é".repeat(64).as_str()).map(str::len), Ok(128));
        for bad in ["", &"x".repeat(65), "two\nlines", "tab\there", "bell\u{7}", "del\u{7f}"] {
            assert_eq!(
                check_rack(bad),
                Err("a rack location is 1 to 64 characters with no control character".to_string()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_rate_is_0_001_to_100_with_up_to_3_digits_and_6_after_a_point() {
        for (text, price) in [
            ("0.001", 0.001),
            ("0.25", 0.25),
            ("1", 1.0),
            ("12.345678", 12.345_678),
            ("100", 100.0),
        ] {
            assert_eq!(check_rate(text), Ok(price), "{text}");
        }
        for bad in [
            "",
            "0",
            "0.0009",
            "0.000",
            "100.5",
            "101",
            "1000",
            "-1",
            "+1",
            "1e2",
            ".5",
            "1.",
            "0.1234567",
            "1,5",
            "0x10",
            "inf",
            "nan",
            " 1",
        ] {
            assert!(check_rate(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_currency_is_three_capital_letters() {
        assert_eq!(check_currency("EUR"), Ok("EUR"));
        for bad in ["", "EU", "EURO", "eur", "Eur", "E1R", "ÉUR"] {
            assert!(check_currency(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn setting_one_key_keeps_the_others_and_the_file_is_world_readable() {
        let dir = folder("keep");
        let path = dir.join("server.toml");
        apply(&path, &Change::Rack(Some("Rack B4, U12".into()))).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "rack = \"Rack B4, U12\"\n");
        apply(&path, &rate(0.25, "EUR")).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "rack = \"Rack B4, U12\"\nrate = 0.25\ncurrency = \"EUR\"\n"
        );
        apply(&path, &Change::Rack(Some("Room \"3\" \\ top".into()))).unwrap();
        assert_eq!(read_at(&path).unwrap().rack(), Some("Room \"3\" \\ top"));
        assert_eq!(read_at(&path).unwrap().rate().unwrap().per_kwh, 0.25);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o644);
        assert!(!dir.join("server.toml.partial").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn what_the_file_says_already_is_not_written_again() {
        let dir = folder("same");
        let path = dir.join("server.toml");
        apply(&path, &Change::Rack(None)).unwrap();
        assert!(!path.exists());
        let text = "# Second floor\nrack = \"B4\"\n";
        fs::write(&path, text).unwrap();
        apply(&path, &Change::Rack(Some("B4".into()))).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn none_takes_a_key_away_and_the_rate_takes_its_currency() {
        let dir = folder("none");
        let path = dir.join("server.toml");
        apply(&path, &Change::Rack(Some("A1".into()))).unwrap();
        apply(&path, &rate(100.0, "USD")).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "rack = \"A1\"\nrate = 100.0\ncurrency = \"USD\"\n"
        );
        apply(&path, &Change::Rate(None)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "rack = \"A1\"\n");
        apply(&path, &Change::Rack(None)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        assert_eq!(read_at(&path).unwrap(), File::default());
        let _ = fs::remove_dir_all(dir);
    }
}
