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
//! out of its file is a copy locked with a password.

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use app_build::{Error, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use dkv::developer::{self, Key, NotTaken};
use dkv::minisign::SecretKey;
use serde_json::json;
use zeroize::Zeroizing;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::say::{Tone, shown_path};
use crate::times;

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
fn fields(key: &Key) -> [(&'static str, serde_json::Value); 4] {
    [
        ("public", json!(key.public.encoded())),
        ("path", json!(key.path.display().to_string())),
        ("made", json!(key.made.map(|made| times::date(times::seconds(made))))),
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
        env.say.lines(&format!("made     {}", times::date(times::seconds(made))));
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
    if *ask_password("The same again:")? != *password {
        return Err(Error::new("the two passwords differ"));
    }
    key.copy(&file, password.as_bytes(), &*random()?).map_err(Error::new)?;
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
