// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The developer key, which signs the apps a developer packs, and
//! `dukovo key`.
//!
//! Its files are [`dkv::developer`]'s, in the folder of the developer's own
//! choices ([`Home::config`]). On Dukovo itself they are bundle(1)'s own, so
//! that an app packed with either is signed by one key. It is made the first
//! time something is signed and never replaced by itself.
//!
//! The key is never printed. Only its public half is shown, and the one way
//! out of its file is a copy locked with a password. The key itself has a
//! password if the developer gives it one (`dukovo key password`), which each
//! command that signs asks for once; on Dukovo the keyring may hold it, as
//! bundle(1) keeps it there.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use app_build::project::Project;
use app_build::{Error, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use dkv::developer::{self, Key, NotTaken};
use dkv::minisign::{PublicKey, SecretKey};
use serde_json::json;
use zeroize::Zeroizing;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::publish::moved;
use crate::say::{Tone, shown_path};
use crate::times;

/// The variables a CI job has the key in, as its file has it, and what it is
/// locked with.
pub const KEY_VARIABLE: &str = "DUKOVO_KEY";
pub const PASSWORD_VARIABLE: &str = "DUKOVO_KEY_PASSWORD";
/// How many characters of a key a person is shown to compare.
const SHOWN: usize = 12;
/// The name of a copy that goes in a folder.
const COPY: &str = "dukovo-key";
/// The longest password typed, far longer than any passphrase.
const PASSWORD_MAX: usize = 1024;
/// How often a password is typed before it is given up.
const PASSWORD_TRIES: usize = 3;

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
        Command {
            name: "password",
            group: None,
            operands: "",
            brief: "lock the key with a password",
            help: "Locks your key with a password you type, in place of the one it has, or with\n\
                   --remove has it without one. Each command that signs then asks for it. Copies\n\
                   of the key keep the password they were written with.",
            flags: &[flag("remove", None, "have the key without a password")],
            words: &[],
            run: Some(password),
        },
        Command {
            name: "move",
            group: None,
            operands: "",
            brief: "give a published app another key",
            help: "Moves the app at hand from the key it is published with to your developer key,\n\
                   or to a new one if that is it. The old key signs a link to the new one, in the\n\
                   file `rollover` beside bundle.toml, and computers that have the app follow it.\n\
                   Nothing helps once the old key is lost.",
            flags: &[],
            words: &[],
            run: Some(moved::move_key),
        },
        Command {
            name: "github",
            group: None,
            operands: "",
            brief: "let the repository's release job sign with it",
            help: "Gives the key the app is published with to its repository on GitHub, as a secret\n\
                   that only the jobs of version tags and of the main branch get. The workflow of\n\
                   `dukovo new --github` publishes with it.",
            flags: &[],
            words: &[],
            run: Some(moved::to_github),
        },
    ],
    run: Some(show),
};

/// The developer key, if this computer has one.
///
/// # Errors
///
/// If there is a key file that cannot be read.
pub fn on_this_computer(env: &Env) -> Result<Option<Key>> {
    Key::read(&folder(env)).map_err(Error::new)
}

/// The developer key, made if there is none, which is said once.
///
/// # Errors
///
/// If the key cannot be read, or made.
pub fn get(env: &Env) -> Result<Key> {
    let folder = folder(env);
    if let Some(key) = Key::read(&folder).map_err(Error::new)? {
        return Ok(key);
    }
    let key = Key::make(&folder, &*random()?, &*random()?).map_err(Error::new)?;
    let path = shown_path(&key.path, std::env::home_dir().as_deref());
    env.say.news(
        Tone::Good,
        "made",
        &format!(
            "your developer key, which signs your apps: {path}\n  Keep a copy: dukovo key copy FILE"
        ),
        &fields(&key),
    );
    Ok(key)
}

/// The developer key to sign with: as [`get`], with its password asked for
/// if it has one.
///
/// # Errors
///
/// As for [`get`], or if the password is not given.
pub fn signing(env: &Env) -> Result<SecretKey> {
    secret_of(&get(env)?)
}

/// The secret half of `key`, with the password from the keyring, or asked
/// for.
fn secret_of(key: &Key) -> Result<SecretKey> {
    if !key.is_locked() {
        return key.secret(&[]).map_err(Error::new);
    }
    if let Some(kept) = in_the_keyring(&key.public)
        && let Ok(secret) = key.secret(&kept)
    {
        return Ok(secret);
    }
    asked_for("your developer key", |password| key.secret(password))
}

/// The password of the key `public` in the keyring, where bundle(1) keeps
/// it: none elsewhere than on Dukovo, or while it is locked.
fn in_the_keyring(public: &PublicKey) -> Option<Zeroizing<Vec<u8>>> {
    if std::env::consts::OS != "radix" {
        return None;
    }
    let mut keyring = std::process::Command::new("/system/commands/keyring");
    keyring.args(["get", &format!("minisign {}", public.id)]);
    let got = keyring.stdin(std::process::Stdio::null()).output().ok()?;
    let password = Zeroizing::new(got.stdout);
    got.status.success().then_some(password)
}

/// What `open` gives with the password of `what`, which is typed until it is
/// right, or wrong too often.
fn asked_for<T>(what: &str, open: impl Fn(&[u8]) -> std::result::Result<T, String>) -> Result<T> {
    let mut left = PASSWORD_TRIES;
    loop {
        let typed = ask_password(&format!("Password of {what}:"))?;
        left -= 1;
        match open(typed.as_bytes()) {
            Ok(opened) => return Ok(opened),
            Err(why) if left == 0 => return Err(Error::new(format!("{what}: {why}"))),
            Err(why) => eprintln!("{why}"),
        }
    }
}

/// The key that signs the packages of `project`: the one its `[publish]`
/// names, if this computer has it, or else the developer key. What is signed
/// with that is to be tried, and `dukovo publish` signs it with the other.
///
/// # Errors
///
/// If a key cannot be read or made.
pub fn of_app(env: &Env, project: &Project) -> Result<SecretKey> {
    let Some(publish) = &project.bundle.publish else { return signing(env) };
    let wanted = PublicKey::decode(&publish.key).map_err(Error::new)?;
    if let Some(secret) = find(env, |public| *public == wanted)? {
        return Ok(secret);
    }
    let secret = signing(env)?;
    let text = "the key this app is published with is not on this computer, so yours signs the \
                package, and an update of the app it is not";
    env.say.news(Tone::Notice, "note", text, &[]);
    Ok(secret)
}

/// The key whose public half is `wanted`, which `[publish]` names: from the
/// file `given`, or else from the environment, as a CI job has it, or from
/// this computer.
///
/// # Errors
///
/// If there is none, or the one given is another.
pub fn to_publish(env: &Env, given: Option<&str>, wanted: &PublicKey) -> Result<SecretKey> {
    let (named, secret) = if let Some(file) = given {
        let path = env.here.join(file);
        let text = developer::text_of(&path).map_err(Error::new)?;
        let text = text.ok_or_else(|| Error::new(format!("{} is not there", path.display())))?;
        (path.display().to_string(), opened(&path.display().to_string(), &text, None)?)
    } else if let Some(text) = variable(KEY_VARIABLE) {
        let password = variable(PASSWORD_VARIABLE);
        (KEY_VARIABLE.into(), opened(KEY_VARIABLE, &text, password.as_deref().map(String::as_str))?)
    } else {
        return find(env, |public| public == wanted)?.ok_or_else(|| {
            Error::new(format!(
                "the key bundle.toml names, {}, is not on this computer",
                wanted.encoded()
            ))
            .hint(
                "`dukovo key use FILE` takes it from a copy, and `--key FILE` signs with it once.",
            )
        });
    };
    if secret.public() != *wanted {
        return Err(Error::new(format!(
            "{named} holds the key {}, and bundle.toml names {}",
            secret.public().encoded(),
            wanted.encoded()
        ))
        .hint("Computers that have the app take updates signed with the key it came with alone."));
    }
    Ok(secret)
}

/// The key of this computer that `is_wanted` picks: the developer key, or one
/// that another took the place of.
///
/// # Errors
///
/// If the folder of keys cannot be read, or a password is not given.
pub fn find(env: &Env, is_wanted: impl Fn(&PublicKey) -> bool) -> Result<Option<SecretKey>> {
    kept(env, is_wanted)?.as_ref().map(secret_of).transpose()
}

/// The same with where it is and what is known of it.
///
/// # Errors
///
/// If the folder of keys cannot be read.
pub fn kept(env: &Env, is_wanted: impl Fn(&PublicKey) -> bool) -> Result<Option<Key>> {
    Key::find(&folder(env), is_wanted).map_err(Error::new)
}

/// The value of the environment's `name`, if it is not empty.
fn variable(name: &str) -> Option<Zeroizing<String>> {
    std::env::var(name).ok().filter(|value| !value.trim().is_empty()).map(Zeroizing::new)
}

/// Whether the environment holds a key, which a program of the app's own
/// must not be able to read.
#[must_use]
pub fn is_in_the_environment() -> bool {
    variable(KEY_VARIABLE).is_some()
}

/// The secret key in `text`, which `named` says the place of. A locked one
/// is opened with `password`, or with one that is asked for.
fn opened(named: &str, text: &str, password: Option<&str>) -> Result<SecretKey> {
    let secret = match password {
        _ if !SecretKey::is_locked(text) => SecretKey::read(text),
        Some(password) => SecretKey::read_locked(text, password.as_bytes()),
        None => return asked_for(named, |password| SecretKey::read_locked(text, password)),
    };
    secret.map_err(|why| Error::new(format!("{named}: {why}")))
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

/// `count` bytes nobody can guess.
fn random<const COUNT: usize>() -> Result<Zeroizing<[u8; COUNT]>> {
    let mut bytes = Zeroizing::new([0; COUNT]);
    getrandom::fill(&mut *bytes)
        .map_err(|why| Error::new(format!("the system gives no random bytes: {why}")))?;
    Ok(bytes)
}

/// The news' fields about `key`: nothing of its secret half.
fn fields(key: &Key) -> [(&'static str, serde_json::Value); 5] {
    [
        ("public", json!(key.public.encoded())),
        ("path", json!(key.path.display().to_string())),
        ("made", json!(key.made.map(|made| times::date(times::seconds(made))))),
        ("copied", json!(key.copied)),
        ("locked", json!(key.is_locked())),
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
        env.say.lines(&format!("made     {}", times::date(times::seconds(made))));
    }
    env.say.lines(&format!("in       {}", key.path.display()));
    if key.is_locked() {
        env.say.lines("locked   with a password");
    }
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
    write_copy(env, &had(env)?, &file)
}

/// The developer key, which there must be.
fn had(env: &Env) -> Result<Key> {
    on_this_computer(env)?
        .ok_or_else(|| Error::new("you have no developer key yet").hint("`dukovo pack` makes one."))
}

/// `dukovo key password`.
fn password(env: &Env, given: &Given) -> Result<()> {
    let key = had(env)?;
    let remove = given.has("remove");
    if remove && !key.is_locked() {
        env.say.news(Tone::Notice, "left", "your key has no password", &fields(&key));
        return Ok(());
    }
    let secret = secret_of(&key)?;
    let password = if remove { None } else { Some(new_password("New password of your key:")?) };
    let locked = password.as_ref().map(|password| password.as_bytes());
    key.lock(&secret, locked, &*random()?).map_err(Error::new)?;
    let (word, text) = if remove {
        ("unlocked", "your key has no password any more")
    } else {
        ("locked", "the password locks your key; copies of it keep the one they have")
    };
    let key = had(env)?;
    env.say.news(Tone::Good, word, text, &fields(&key));
    Ok(())
}

/// The first characters of a key's public half, as a person compares them:
/// `RWS4 kT9e 2Fqa`.
#[must_use]
pub fn short(public: &PublicKey) -> String {
    in_groups(&public.encoded(), SHOWN)
}

/// The first `most` characters of `encoded` in groups of four.
#[must_use]
pub fn in_groups(encoded: &str, most: usize) -> String {
    let letters: Vec<char> = encoded.chars().take(most).collect();
    letters.chunks(4).map(String::from_iter).collect::<Vec<_>>().join(" ")
}

/// Offers to write a copy of `key`, of which there is none, before the first
/// app is published with it.
///
/// # Errors
///
/// If the copy cannot be written, or nobody is there to answer.
pub fn offer_copy(env: &Env, key: &Key) -> Result<()> {
    if key.copied {
        return Ok(());
    }
    let short = short(&key.public);
    let lost = "If this computer\nis lost, nobody gets your updates any more.";
    if env.say.is_agreed() || env.say.is_json() {
        let text = format!("your key {short} has no copy: `dukovo key copy FILE` writes one");
        env.say.news(Tone::Notice, "note", &text, &[]);
        return Ok(());
    }
    env.say.lines(&format!("Your key {short} has no copy. {lost}"));
    if !env.say.agree("  Write a copy now, with a password?")? {
        return Ok(());
    }
    let Some(file) = env.say.ask("  Where to? A folder on a stick, or a file.") else {
        return Ok(());
    };
    let mut file = env.here.join(file);
    if file.is_dir() {
        file.push(COPY);
    }
    write_copy(env, key, &file)?;
    env.say.lines("Keep it somewhere that is not this computer.\n");
    Ok(())
}

/// Writes a copy of `key` to `file`, locked with a password that is typed.
fn write_copy(env: &Env, key: &Key, file: &Path) -> Result<()> {
    if file.exists() {
        return Err(Error::new(format!("{} is there already", file.display()))
            .hint("Name a file that does not exist."));
    }
    let secret = secret_of(key)?;
    let password = new_password("Password for the copy:")?;
    key.copy(&secret, file, password.as_bytes(), &*random()?).map_err(Error::new)?;
    env.say.news(
        Tone::Good,
        "copied",
        &format!("your key to {}, locked with the password", file.display()),
        &[("file", json!(file.display().to_string()))],
    );
    Ok(())
}

/// `dukovo key use FILE`.
fn take(env: &Env, given: &Given) -> Result<()> {
    let file = env.here.join(given.only_operand("the file with the key")?);
    let text = developer::text_of(&file).map_err(Error::new)?;
    let text = text.ok_or_else(|| Error::new(format!("{} is not there", file.display())))?;
    let secret = opened(&file.display().to_string(), &text, None)?;
    let public = secret.public();
    let kept = use_in(&folder(env), &secret, given.has("replace"))?;
    let mut text = format!("this key signs your apps: {}", public.encoded());
    if let Some(kept) = &kept {
        text.push_str(&format!("\nThe key that was there is in {}", kept.display()));
    }
    env.say.news(Tone::Good, "using", &text, &[("public", json!(public.encoded()))]);
    Ok(())
}

/// Makes a new developer key, and keeps the one there was beside it.
///
/// # Errors
///
/// If it cannot be made or written.
pub fn make_another(env: &Env) -> Result<Key> {
    let folder = folder(env);
    let secret = SecretKey::generate(&Zeroizing::new(random::<40>()?)).map_err(Error::new)?;
    use_in(&folder, &secret, true)?;
    let made = Key::read(&folder).map_err(Error::new)?;
    made.ok_or_else(|| Error::new("the new key was not made"))
}

/// Makes `secret` the key in `folder`, and gives where the one it replaced
/// is kept. Another key is replaced only when `replace` says so.
fn use_in(folder: &Path, secret: &SecretKey, replace: bool) -> Result<Option<PathBuf>> {
    developer::take(folder, secret, &*random()?, replace).map_err(|why| {
        let said = Error::new(why.to_string());
        match why {
            NotTaken::Another(_) => said.hint(
                "Apps you published are updated only with the key that signed them.\n\
                 `dukovo key use FILE --replace` takes this one and keeps the other beside it.",
            ),
            NotTaken::Failed(_) => said,
        }
    })
}

/// A password that is to lock a key, typed twice.
fn new_password(question: &str) -> Result<Zeroizing<String>> {
    let password = ask_password(question)?;
    if password.is_empty() {
        return Err(Error::new("the password is empty: nothing was written"));
    }
    if *ask_password("The same again:")? != *password {
        return Err(Error::new("the two passwords differ: nothing was written"));
    }
    Ok(password)
}

/// A password typed at the terminal, which is not shown.
fn ask_password(question: &str) -> Result<Zeroizing<String>> {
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
fn typed_password() -> Result<Zeroizing<String>> {
    // Room for the longest, so that no part stays where it grew from.
    let mut password = Zeroizing::new(String::with_capacity(PASSWORD_MAX + char::MAX_LEN_UTF8));
    loop {
        let event = event::read().map_err(|why| Error::new(format!("reading keys: {why}")))?;
        let Event::Key(key) = event else { continue };
        match press(&mut password, key) {
            Typing::On => {}
            Typing::Done => return Ok(password),
            Typing::Canceled => return Err(Error::new("canceled")),
        }
    }
}

/// How the typing of a password goes on after a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typing {
    On,
    Done,
    Canceled,
}

/// Takes `key` into `password`. It is not shown, so a key that types nothing
/// adds nothing: Ctrl+A is not an "a".
fn press(password: &mut String, key: KeyEvent) -> Typing {
    if key.kind != KeyEventKind::Press {
        return Typing::On;
    }
    // AltGr, which types letters, is Ctrl with Alt on Windows.
    let command =
        key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Enter => return Typing::Done,
        KeyCode::Esc => return Typing::Canceled,
        KeyCode::Char('c' | 'd') if command => return Typing::Canceled,
        // Some terminals send this for Backspace.
        KeyCode::Char('h') if command => drop(password.pop()),
        KeyCode::Char(_) if command => {}
        KeyCode::Backspace => drop(password.pop()),
        KeyCode::Char(c) if password.len() < PASSWORD_MAX => password.push(c),
        _ => {}
    }
    Typing::On
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_key_is_refused_with_how_to_take_it() {
        let folder = std::env::temp_dir().join(format!("dukovo-key-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let [first, second] = [[1; 40], [2; 40]].map(|it| SecretKey::generate(&it).unwrap());
        assert_eq!(use_in(&folder, &first, false).unwrap(), None);
        let said = use_in(&folder, &second, false).unwrap_err();
        assert!(said.message.contains(&first.public().encoded()), "{said}");
        assert!(said.hint.is_some_and(|hint| hint.contains("--replace")));
        assert!(use_in(&folder, &second, true).unwrap().is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_password_has_the_letters_typed_and_none_of_a_command() {
        let mut password = String::new();
        let mut typed = |code, modifiers| press(&mut password, KeyEvent::new(code, modifiers));
        let none = KeyModifiers::NONE;
        assert_eq!(typed(KeyCode::Char('ä'), none), Typing::On);
        assert_eq!(typed(KeyCode::Char('B'), KeyModifiers::SHIFT), Typing::On);
        assert_eq!(typed(KeyCode::Char('a'), KeyModifiers::CONTROL), Typing::On);
        let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        assert_eq!(typed(KeyCode::Char('@'), alt_gr), Typing::On);
        assert_eq!(typed(KeyCode::Char('x'), none), Typing::On);
        assert_eq!(typed(KeyCode::Backspace, none), Typing::On);
        assert_eq!(typed(KeyCode::Enter, none), Typing::Done);
        assert_eq!(typed(KeyCode::Esc, none), Typing::Canceled);
        assert_eq!(typed(KeyCode::Char('c'), KeyModifiers::CONTROL), Typing::Canceled);
        assert_eq!(password, "äB@");
        for _ in 0..2 * PASSWORD_MAX {
            press(&mut password, KeyEvent::new(KeyCode::Char('a'), none));
        }
        assert_eq!(password.len(), PASSWORD_MAX);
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
}
