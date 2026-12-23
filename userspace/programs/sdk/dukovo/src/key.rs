// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The developer key, which signs the apps a developer packs, and
//! `dukovo key`.
//!
//! It is a minisign key in the file format bundle(1)'s is in, `developer.key`
//! with the public half in `developer.pub`, in the folder of the developer's
//! own choices ([`Home::config`]). On Dukovo itself it is bundle(1)'s own
//! file, so that an app packed with either is signed by one key. It is made
//! the first time something is signed and never replaced by itself: who has
//! it can publish updates of the developer's apps, and who loses it cannot.
//!
//! The key is never printed. Only its public half is shown, and the one way
//! out of its file is a copy locked with a password.

use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use app_build::{Context, Error, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use dkv::minisign::{PublicKey, SecretKey};
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::say::Tone;

/// The key's files in the folder of keys.
const SECRET: &str = "developer.key";
const PUBLIC: &str = "developer.pub";
/// Holds the public key once a copy of the secret one was written.
const COPIED: &str = "developer.copied";
/// The comment of the key file, the same as bundle(1) writes.
const COMMENT: &str = "Dukovo developer key: it signs your own builds; keep it to yourself";
/// The most of a key file that is read: minisign's are under 300 bytes.
const FILE_MAX: u64 = 4096;
/// The longest password typed, far longer than any passphrase.
const PASSWORD_MAX: usize = 1024;

/// `dukovo key`.
pub const KEY: Command = Command {
    name: "key",
    group: None,
    operands: "",
    brief: "your developer key",
    help: "Shows the public half of the key that signs your apps, and whether it has been\n\
           copied. The key is made the first time something is signed. Whoever has it can\n\
           publish updates of your apps, and if it is lost nobody can, so keep a copy:\n\
           `dukovo key copy FILE`. The key is never printed.",
    flags: &[],
    words: &[
        Command {
            name: "copy",
            group: None,
            operands: "FILE",
            brief: "write a copy locked with a password",
            help: "Writes a copy of the key to FILE, locked with a password you type, in the\n\
                   form minisign reads. FILE must not exist.",
            flags: &[],
            words: &[],
            run: Some(copy),
        },
        Command {
            name: "use",
            group: None,
            operands: "FILE",
            brief: "take the key in a file as yours",
            help: "Takes the minisign secret key in FILE as your developer key, asking for its\n\
                   password if it has one. It does not take another's place unless --replace\n\
                   says so, and then the key that was there is kept beside it.",
            flags: &[flag("replace", None, "take the place of the key there is")],
            words: &[],
            run: Some(take),
        },
    ],
    run: Some(show),
};

/// The developer key of this computer.
#[derive(Debug)]
pub struct Key {
    /// Its public half.
    pub public: PublicKey,
    /// The file it is in.
    pub path: PathBuf,
    /// Whether a copy of it has been written.
    pub copied: bool,
    /// When its file was made, as the file system says.
    pub made: Option<SystemTime>,
    secret: SecretKey,
}

impl Key {
    /// The secret half, to sign with.
    #[must_use]
    pub fn secret(&self) -> &SecretKey {
        &self.secret
    }
}

/// The developer key, if this computer has one.
///
/// # Errors
///
/// If there is a key file that cannot be read.
pub fn on_this_computer(env: &Env) -> Result<Option<Key>> {
    read_in(&folder(env))
}

/// The developer key, made if there is none, which is said once.
///
/// # Errors
///
/// If the key cannot be read, or made.
pub fn get(env: &Env) -> Result<Key> {
    let folder = folder(env);
    if let Some(key) = read_in(&folder)? {
        return Ok(key);
    }
    let key = make_in(&folder)?;
    env.say.news(
        Tone::Good,
        "made",
        &format!(
            "your developer key, which signs your apps: {}\nKeep a copy: dukovo key copy FILE",
            key.path.display()
        ),
        &fields(&key),
    );
    Ok(key)
}

/// The folder the key is in.
fn folder(env: &Env) -> PathBuf {
    folder_of(std::env::consts::OS, env.home.config(), &|name| {
        std::env::var_os(name).filter(|value| !value.is_empty())
    })
}

/// bundle(1)'s folder on Dukovo, unless `DUKOVO_HOME` moves everything, and
/// the developer's own choices' folder everywhere else.
fn folder_of(system: &str, config: &Path, variable: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if system != "radix" || variable("DUKOVO_HOME").is_some() {
        return config.to_path_buf();
    }
    variable("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|data| data.is_absolute())
        .or_else(|| variable("HOME").map(|home| Path::new(&home).join(".local/share")))
        .map_or_else(|| config.to_path_buf(), |data| data.join("bundle"))
}

/// The text of the key file `path`, if there is one.
fn text_of(path: &Path) -> Result<Option<String>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Error::new(format!("{}: {err}", path.display()))),
    };
    let mut text = String::new();
    file.take(FILE_MAX + 1)
        .read_to_string(&mut text)
        .context(|| format!("reading {}", path.display()))?;
    if text.len() as u64 > FILE_MAX {
        return Err(Error::new(format!("{} is too big to be a key", path.display())));
    }
    Ok(Some(text))
}

fn read_in(folder: &Path) -> Result<Option<Key>> {
    let path = folder.join(SECRET);
    let Some(text) = text_of(&path)? else { return Ok(None) };
    let secret =
        SecretKey::read(&text).map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    let public = secret.public();
    let copied = text_of(&folder.join(COPIED))?.is_some_and(|text| text.trim() == public.encoded());
    let made = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok();
    Ok(Some(Key { public, path, copied, made, secret }))
}

/// `count` bytes nobody can guess.
fn random<const COUNT: usize>() -> Result<[u8; COUNT]> {
    let mut bytes = [0; COUNT];
    getrandom::fill(&mut bytes)
        .map_err(|why| Error::new(format!("the system gives no random bytes: {why}")))?;
    Ok(bytes)
}

/// Makes a key in `folder`. A key another made first is taken instead.
fn make_in(folder: &Path) -> Result<Key> {
    let secret = SecretKey::generate(&random::<40>()?).map_err(Error::new)?;
    make_folder(folder)?;
    let path = folder.join(SECRET);
    let text = secret.file(COMMENT, &random::<32>()?);
    match write_secret(&path, &text) {
        Ok(()) => write_public(folder, &secret.public())?,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(Error::new(format!("writing {}: {err}", path.display()))),
    }
    read_in(folder)?.ok_or_else(|| Error::new(format!("{} was not made", path.display())))
}

fn write_public(folder: &Path, public: &PublicKey) -> Result<()> {
    let path = folder.join(PUBLIC);
    std::fs::write(&path, public.file()).context(|| format!("writing {}", path.display()))
}

/// Makes the folder of keys, which on Unix only its owner may open.
fn make_folder(folder: &Path) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder).context(|| format!("making {}", folder.display()))
}

/// Makes the file `path`, which must not be there, and which on Unix only
/// its owner may read.
fn write_secret(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// The news' fields about `key`: nothing of its secret half.
fn fields(key: &Key) -> [(&'static str, serde_json::Value); 4] {
    [
        ("public", json!(key.public.encoded())),
        ("path", json!(key.path.display().to_string())),
        ("made", json!(key.made.map(|made| date(seconds(made))))),
        ("copied", json!(key.copied)),
    ]
}

/// `dukovo key`.
fn show(env: &Env, _: &Given) -> Result<()> {
    let Some(key) = on_this_computer(env)? else {
        env.say.news(
            Tone::Notice,
            "none",
            "you have no developer key yet: `dukovo pack` makes one",
            &[],
        );
        return Ok(());
    };
    env.say.news(Tone::Good, "key", &key.public.encoded(), &fields(&key));
    if let Some(made) = key.made {
        env.say.lines(&format!("made     {}", date(seconds(made))));
    }
    env.say.lines(&format!("in       {}", key.path.display()));
    env.say.lines(if key.copied {
        "copied   yes"
    } else {
        "copied   no: `dukovo key copy FILE` writes a copy"
    });
    Ok(())
}

/// `dukovo key copy FILE`.
fn copy(env: &Env, given: &Given) -> Result<()> {
    let file = env.here.join(given.only_operand("the file to write the copy to")?);
    let key = on_this_computer(env)?.ok_or_else(|| {
        Error::new("you have no developer key yet").hint("`dukovo pack` makes one.")
    })?;
    if file.exists() {
        return Err(Error::new(format!("{} is there already", file.display()))
            .hint("Name a file that does not exist."));
    }
    let password = ask_password("Password for the copy:")?;
    if password.is_empty() {
        return Err(Error::new("a copy needs a password"));
    }
    if ask_password("The same again:")? != password {
        return Err(Error::new("the two passwords differ"));
    }
    let locked = key
        .secret
        .locked_file(COMMENT, &random::<32>()?, password.as_bytes())
        .map_err(Error::new)?;
    copy_to(&key, &file, &locked)?;
    env.say.news(
        Tone::Good,
        "copied",
        &format!("your key to {}, locked with the password", file.display()),
        &[("file", json!(file.display().to_string()))],
    );
    Ok(())
}

/// Writes `locked`, the locked copy of `key`, to `file`, and notes that there
/// is a copy of it.
fn copy_to(key: &Key, file: &Path, locked: &str) -> Result<()> {
    write_secret(file, locked).context(|| format!("writing {}", file.display()))?;
    let folder = key.path.parent().unwrap_or(Path::new("."));
    let note = folder.join(COPIED);
    std::fs::write(&note, format!("{}\n", key.public.encoded()))
        .context(|| format!("writing {}", note.display()))
}

/// `dukovo key use FILE`.
fn take(env: &Env, given: &Given) -> Result<()> {
    let file = env.here.join(given.only_operand("the file with the key")?);
    let text =
        text_of(&file)?.ok_or_else(|| Error::new(format!("{} is not there", file.display())))?;
    let secret = if SecretKey::is_locked(&text) {
        let password = ask_password("Password of the key:")?;
        SecretKey::read_locked(&text, password.as_bytes())
    } else {
        SecretKey::read(&text)
    }
    .map_err(|why| Error::new(format!("{}: {why}", file.display())))?;
    let public = secret.public();
    let kept = use_in(&folder(env), &secret, given.has("replace"))?;
    let mut text = format!("this key signs your apps: {}", public.encoded());
    if let Some(kept) = &kept {
        text.push_str(&format!("\nThe key that was there is in {}", kept.display()));
    }
    env.say.news(Tone::Good, "using", &text, &[("public", json!(public.encoded()))]);
    Ok(())
}

/// Makes `secret` the key in `folder`, and gives where the one it replaced
/// is kept. Another key is replaced only when `replace` says so.
fn use_in(folder: &Path, secret: &SecretKey, replace: bool) -> Result<Option<PathBuf>> {
    let old = read_in(folder)?;
    let mut kept = None;
    if let Some(old) = old {
        if old.public == secret.public() {
            return Ok(None);
        }
        if !replace {
            return Err(Error::new(format!(
                "you have a developer key already, {}",
                old.public.encoded()
            ))
            .hint(
                "Apps you published are updated only with the key that signed them.\n\
                 `dukovo key use FILE --replace` takes this one and keeps the other beside it.",
            ));
        }
        let beside = folder.join(format!("developer-{}.key", old.public.id));
        let text = text_of(&old.path)?.unwrap_or_default();
        match write_secret(&beside, &text) {
            Ok(()) => {}
            // It was kept before.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(Error::new(format!("writing {}: {err}", beside.display()))),
        }
        kept = Some(beside);
    }
    make_folder(folder)?;
    // Written beside the old one and moved over it, so that there is a
    // whole key at every moment.
    let fresh = folder.join(format!("{SECRET}.new"));
    if fresh.exists() {
        std::fs::remove_file(&fresh).context(|| format!("removing {}", fresh.display()))?;
    }
    write_secret(&fresh, &secret.file(COMMENT, &random::<32>()?))
        .context(|| format!("writing {}", fresh.display()))?;
    let path = folder.join(SECRET);
    std::fs::rename(&fresh, &path).context(|| format!("writing {}", path.display()))?;
    write_public(folder, &secret.public())?;
    Ok(kept)
}

/// A password typed at the terminal, which is not shown.
fn ask_password(question: &str) -> Result<String> {
    if !std::io::stdin().is_terminal() {
        return Err(Error::new("a password can only be typed at a terminal")
            .hint("Run the command in a terminal."));
    }
    let failed = |why: std::io::Error| Error::new(format!("reading the password: {why}"));
    eprint!("{question} ");
    terminal::enable_raw_mode().map_err(failed)?;
    let typed = typed_password();
    // The terminal goes back to lines whatever became of the typing.
    let restored = terminal::disable_raw_mode();
    eprintln!();
    restored.map_err(failed)?;
    typed
}

/// The keys typed up to Return, with the terminal giving them one by one.
fn typed_password() -> Result<String> {
    let mut password = String::new();
    loop {
        let event = event::read().map_err(|why| Error::new(format!("reading keys: {why}")))?;
        let Event::Key(key) = event else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match key.code {
            KeyCode::Enter => return Ok(password),
            KeyCode::Esc => return Err(Error::new("canceled")),
            KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Err(Error::new("canceled"));
            }
            KeyCode::Backspace => {
                password.pop();
            }
            KeyCode::Char(c) if password.len() < PASSWORD_MAX => password.push(c),
            _ => {}
        }
    }
}

/// The seconds from the start of 1970 to `time`.
fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The year, month and day of `seconds` after the start of 1970, in UTC.
fn civil(seconds: u64) -> (u64, u64, u64) {
    // Howard Hinnant's days_from_civil, backwards: an era is 400 years, and
    // the year begins in March, so that a leap day is its last.
    let days = seconds / 86_400 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_of_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_of_march + 2) / 5 + 1;
    let month = if month_of_march < 10 { month_of_march + 3 } else { month_of_march - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// The day of `seconds` after 1970, `2026-12-23`.
fn date(seconds: u64) -> String {
    let (year, month, day) = civil(seconds);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The moment `seconds` after 1970 as RFC 3339 writes it, in UTC.
#[must_use]
pub fn rfc3339(seconds: u64) -> String {
    let of_day = seconds % 86_400;
    format!("{}T{:02}:{:02}:{:02}Z", date(seconds), of_day / 3600, of_day / 60 % 60, of_day % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("dukovo-key-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Scratch(folder)
    }

    #[test]
    fn a_key_is_made_once_and_never_replaced() {
        let folder = scratch("made");
        assert!(read_in(&folder.0).unwrap().is_none());
        let key = make_in(&folder.0).unwrap();
        let text = std::fs::read_to_string(&key.path).unwrap();
        assert!(SecretKey::read(&text).is_ok());
        assert_eq!(
            PublicKey::read(&std::fs::read_to_string(folder.0.join(PUBLIC)).unwrap()).unwrap(),
            key.public
        );
        let again = make_in(&folder.0).unwrap();
        assert_eq!(again.public, key.public);
        assert_eq!(std::fs::read_to_string(&key.path).unwrap(), text);
        assert!(!key.copied && key.made.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_may_read_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let folder = scratch("mode");
        let key = make_in(&folder.0).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&key.path), 0o600);
        assert_eq!(mode(&folder.0), 0o700);
    }

    #[test]
    fn a_copy_is_noted_and_takes_the_place_of_a_key_only_when_asked() {
        let folder = scratch("copy");
        let key = make_in(&folder.0.join("here")).unwrap();
        let file = folder.0.join("copy.key");
        // Locking and opening a key are the dkv crate's to test: it is slow
        // on purpose.
        let text = key.secret.file(COMMENT, &[1; 32]);
        copy_to(&key, &file, &text).unwrap();
        assert!(read_in(&folder.0.join("here")).unwrap().unwrap().copied);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(copy_to(&key, &file, "another").is_err(), "a file there is not overwritten");
        let read = SecretKey::read(&text).unwrap();
        assert_eq!(read.public(), key.public);
        let there = folder.0.join("there");
        assert_eq!(use_in(&there, &read, false).unwrap(), None);
        assert_eq!(read_in(&there).unwrap().unwrap().public, key.public);
        assert_eq!(use_in(&there, &read, false).unwrap(), None, "the same key is no other");
        let other = SecretKey::generate(&[7; 40]).unwrap();
        let said = use_in(&there, &other, false).unwrap_err();
        assert!(said.message.contains(&key.public.encoded()), "{said}");
        assert_eq!(read_in(&there).unwrap().unwrap().public, key.public);
        let kept = use_in(&there, &other, true).unwrap().unwrap();
        assert_eq!(read_in(&there).unwrap().unwrap().public, other.public());
        let kept = SecretKey::read(&std::fs::read_to_string(kept).unwrap()).unwrap();
        assert_eq!(kept.public(), key.public);
    }

    #[test]
    fn on_dukovo_the_key_is_bundles_and_elsewhere_with_the_choices() {
        let config = Path::new("/c/dukovo");
        let set = |name: &str| (name == "HOME").then(|| OsString::from("/home/alex"));
        let at = folder_of("radix", config, &set);
        assert_eq!(at, Path::new("/home/alex").join(".local/share").join("bundle"));
        assert_eq!(folder_of("linux", config, &set), config);
        let moved = |name: &str| (name == "DUKOVO_HOME").then(|| OsString::from("/one"));
        assert_eq!(folder_of("radix", config, &moved), config);
    }

    #[test]
    fn a_moment_is_written_as_its_day_and_time() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(315_532_800), "1980-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_798_000_000), "2026-12-23");
    }
}
