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
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use app_build::project::Project;
use app_build::{Context, Error, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use dkv::minisign::{PublicKey, SecretKey};
use dkv::secret_file;
use serde_json::json;
use zeroize::Zeroizing;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::outside;
use crate::publish::moved;
use crate::say::{Tone, shown_path};
use crate::times;

/// The key's files in the folder of keys.
const SECRET: &str = "developer.key";
const PUBLIC: &str = "developer.pub";
/// Holds the public key once a copy of the secret one was written.
const COPIED: &str = "developer.copied";
/// How the name of a key begins and ends that another took the place of; its
/// ID stands between.
const KEPT_BEGINS: &str = "developer-";
const KEPT_ENDS: &str = ".key";
/// The variables a CI job has the key in, as its file has it, and what it is
/// locked with.
pub const KEY_VARIABLE: &str = "DUKOVO_KEY";
pub const PASSWORD_VARIABLE: &str = "DUKOVO_KEY_PASSWORD";
/// How many characters of a key a person is shown to compare.
const SHOWN: usize = 12;
/// The name of a copy that goes in a folder.
const COPY: &str = "dukovo-key";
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

/// The key that signs the packages of `project`: the one its `[publish]`
/// names, if this computer has it, or else the developer key. What is signed
/// with that is to be tried, and `dukovo publish` signs it with the other.
///
/// # Errors
///
/// If a key cannot be read or made.
pub fn of_app(env: &Env, project: &Project) -> Result<Key> {
    let Some(publish) = &project.bundle.publish else { return get(env) };
    if let Some(key) =
        named_in(&folder(env), &PublicKey::decode(&publish.key).map_err(Error::new)?)?
    {
        return Ok(key);
    }
    let key = get(env)?;
    let text = "the key this app is published with is not on this computer, so yours signs the \
                package, and an update of the app it is not";
    env.say.news(Tone::Notice, "note", text, &[]);
    Ok(key)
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
        let text = text_of(&path)?
            .ok_or_else(|| Error::new(format!("{} is not there", path.display())))?;
        (path.display().to_string(), opened(&path.display().to_string(), &text, None)?)
    } else if let Some(text) = variable(KEY_VARIABLE) {
        let password = variable(PASSWORD_VARIABLE);
        (KEY_VARIABLE.into(), opened(KEY_VARIABLE, &text, password.as_deref().map(String::as_str))?)
    } else {
        return named_in(&folder(env), wanted)?.map(|key| key.secret).ok_or_else(|| {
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

/// The keys of this computer that `is_wanted` picks: the developer key, and
/// those that others have taken the place of.
///
/// # Errors
///
/// If the folder of keys cannot be read.
pub fn find(env: &Env, is_wanted: impl Fn(&PublicKey) -> bool) -> Result<Option<SecretKey>> {
    Ok(find_in(&folder(env), is_wanted)?.map(|key| key.secret))
}

/// The key in `folder` whose public half is `wanted`.
fn named_in(folder: &Path, wanted: &PublicKey) -> Result<Option<Key>> {
    find_in(folder, |public| public == wanted)
}

fn find_in(folder: &Path, is_wanted: impl Fn(&PublicKey) -> bool) -> Result<Option<Key>> {
    if let Some(key) = read_in(folder)?.filter(|key| is_wanted(&key.public)) {
        return Ok(Some(key));
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return Ok(None) };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let is_kept = name
            .to_str()
            .is_some_and(|name| name.starts_with(KEPT_BEGINS) && name.ends_with(KEPT_ENDS));
        // One that does not read is not the one looked for.
        let Some(secret) = is_kept
            .then(|| text_of(&entry.path()).ok().flatten())
            .flatten()
            .and_then(|text| SecretKey::read(&text).ok())
        else {
            continue;
        };
        if is_wanted(&secret.public()) {
            let public = secret.public();
            return Ok(Some(Key { public, path: entry.path(), copied: false, made: None, secret }));
        }
    }
    Ok(None)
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
    let secret = if SecretKey::is_locked(text) {
        let asked = match password {
            Some(password) => Zeroizing::new(password.to_string()),
            None => ask_password(&format!("Password of {named}:"))?,
        };
        SecretKey::read_locked(text, asked.as_bytes())
    } else {
        SecretKey::read(text)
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
    match secret_file::write(&path, &text) {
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
    write_copy(env, &key, &file)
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
    copy_to(key, file, &locked)?;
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
    secret_file::write(file, locked).context(|| format!("writing {}", file.display()))?;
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
    read_in(&folder)?.ok_or_else(|| Error::new("the new key was not made"))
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
    secret_file::write(&fresh, &secret.file(COMMENT, &random::<32>()?))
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
    let beside = folder.join(format!("{KEPT_BEGINS}{}{KEPT_ENDS}", old.public.id));
    let text = text_of(&old.path)?.unwrap_or_default();
    match secret_file::write(&beside, &text) {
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
