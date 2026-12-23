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
//! out of its file is a copy locked with a password. A file of a key is whole
//! under its name or not there, and none is ever written over: the key there
//! was is moved to a name of its own first.

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use app_build::{Context, Error, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use dkv::minisign::{PublicKey, SecretKey};
use serde_json::json;
use zeroize::Zeroizing;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::outside;
use crate::say::Tone;
use crate::times;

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
    /// When a copy of the key was last written, if one was.
    #[must_use]
    pub fn copied_on(&self) -> Option<SystemTime> {
        let note = self.path.with_file_name(COPIED);
        self.copied.then(|| std::fs::metadata(note).and_then(|found| found.modified()).ok())?
    }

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
fn text_of(path: &Path) -> Result<Option<Zeroizing<String>>> {
    Ok(outside::read_if_there(path, FILE_MAX)?.map(Zeroizing::new))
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
    let secret = SecretKey::generate(&Zeroizing::new(random::<40>()?)).map_err(Error::new)?;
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
/// its owner may read. It is there with all of `text` or not at all, so that
/// neither a full disk nor another `dukovo` that reads it finds half a key.
fn write_secret(path: &Path, text: &str) -> std::io::Result<()> {
    let beside = outside::beside(path);
    match std::fs::remove_file(&beside) {
        // Left by a process of the same number that was stopped.
        Ok(()) => {}
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
        Err(why) => return Err(why),
    }
    let made = write_new(&beside, text).and_then(|()| {
        // A link takes the place of no file, which moving one would.
        match std::fs::hard_link(&beside, path) {
            // A USB stick's file system has no links.
            Err(why) if why.kind() != std::io::ErrorKind::AlreadyExists => write_new(path, text),
            done => done,
        }
    });
    // What cannot be removed only its owner may read, as the key.
    let _ = std::fs::remove_file(&beside);
    made
}

/// Writes `text` to the file `path`, which must not be there, and takes it
/// away again if it cannot be written whole.
fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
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
        kept = Some(keep(folder, &old)?);
    }
    make_folder(folder)?;
    // Written beside the old one and moved over it, so that there is a
    // whole key at every moment.
    let path = folder.join(SECRET);
    let fresh = folder.join(format!("{SECRET}.{}.next", std::process::id()));
    let _ = std::fs::remove_file(&fresh);
    write_secret(&fresh, &secret.file(COMMENT, &random::<32>()?))
        .and_then(|()| std::fs::rename(&fresh, &path))
        .map_err(|why| {
            let _ = std::fs::remove_file(&fresh);
            Error::new(format!("writing {}: {why}", path.display()))
        })?;
    write_public(folder, &secret.public())?;
    Ok(kept)
}

/// Keeps `old`, the key in `folder`, in a file of its own there, which it
/// gives. One kept before is that file only if this key is in it.
fn keep(folder: &Path, old: &Key) -> Result<PathBuf> {
    let beside = folder.join(format!("developer-{}.key", old.public.id));
    let text = text_of(&old.path)?.unwrap_or_default();
    match write_secret(&beside, &text) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let found = text_of(&beside)?.and_then(|text| SecretKey::read(&text).ok());
            if found.is_none_or(|found| found.public() != old.public) {
                let what = "is there and does not hold the key you have, which would be lost";
                return Err(Error::new(format!("{} {what}", beside.display()))
                    .hint("Move that file elsewhere, and run the command again."));
            }
        }
        Err(err) => return Err(Error::new(format!("writing {}: {err}", beside.display()))),
    }
    Ok(beside)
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
    fn a_key_is_never_lost_to_the_one_that_takes_its_place() {
        let folder = scratch("lost");
        let old = make_in(&folder.0).unwrap();
        let other = SecretKey::generate(&[7; 40]).unwrap();
        let beside = folder.0.join(format!("developer-{}.key", old.public.id));
        // Half a key, as a full disk leaves one, and another whole one.
        let whole = other.file(COMMENT, &[1; 32]);
        for text in ["", &whole[..200], &whole] {
            std::fs::write(&beside, text).unwrap();
            let said = use_in(&folder.0, &other, true).unwrap_err();
            assert!(said.message.contains(&beside.display().to_string()), "{said}");
            assert_eq!(read_in(&folder.0).unwrap().unwrap().public, old.public);
        }
        // The key itself, kept before, is as good as kept now.
        std::fs::copy(folder.0.join(SECRET), &beside).unwrap();
        assert_eq!(use_in(&folder.0, &other, true).unwrap(), Some(beside));
        assert_eq!(read_in(&folder.0).unwrap().unwrap().public, other.public());
        let mut names: Vec<_> = std::fs::read_dir(&folder.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let kept = format!("developer-{}.key", old.public.id);
        assert_eq!(names, [&kept, SECRET, PUBLIC], "nothing else is left of the writing");
    }

    #[test]
    fn a_key_file_is_written_whole_and_takes_the_place_of_none() {
        let folder = scratch("whole");
        make_folder(&folder.0).unwrap();
        let path = folder.0.join("a.key");
        // What a stopped process left is no obstacle.
        std::fs::write(outside::beside(&path), "half").unwrap();
        write_secret(&path, "one").unwrap();
        let again = write_secret(&path, "two").unwrap_err();
        assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
        assert!(!outside::beside(&path).exists());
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
