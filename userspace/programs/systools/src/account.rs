// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! user(8) and passwd(1): accounts and their passwords, through authd(8)
//! (ADR 0218), which alone changes the account files. user(8) also
//! disables, enables, removes, renames and changes accounts (ADR 0220),
//! and keeps, archives or deletes a removed account's home itself.
//!
//! A password is typed at the terminal, unseen, and again to be sure. No
//! rules are forced on it unless an administrator turned the password
//! policy on (ADR 1116): an empty, short or common one gets a plain
//! warning and a question, and the person who answers decides. With no
//! terminal, as in a script, each comes as a line of the standard input,
//! with neither the second time nor the question. With the policy on, a
//! password it refuses is refused here first, as authd would.

use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use accounts::managed::Preset;
use accounts::policy::{self, Common, Policy};
use accounts::request::{Answer, Kind, Request};
use accounts::{User, wipe};
use file_work::places::SHARED;

use crate::account_errors;
use crate::args::{Arg, Args};
use crate::authd;
use crate::util::{self, Fail, fail, usage};
use crate::{proc, prompt};

mod ends;
pub(crate) mod keys;
mod password_policy;
mod picture;
mod read;
mod rules;
mod second;
mod security_keys;
pub(crate) mod session;
mod steps_json;

/// How long `user remove` waits for what ran for the account to end before
/// it goes on to the account's home.
const ENDS_WITHIN: Duration = Duration::from_secs(10);

/// Asks authd `request`; its answer.
pub fn ask(request: &Request) -> Result<Answer, Fail> {
    let unreachable = |err: io::Error| {
        fail(format!("cannot reach authd at {}: {}", accounts::SOCKET, util::strip_os_error(&err)))
    };
    let mut stream = UnixStream::connect(accounts::SOCKET).map_err(unreachable)?;
    let mut bytes = request.encode();
    let sent = stream.write_all(&bytes).and_then(|()| stream.shutdown(Shutdown::Write));
    wipe(&mut bytes);
    sent.map_err(unreachable)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).map_err(unreachable)?;
    Ok(Answer::decode(&answer))
}

/// The account `name`, from the passwd file.
fn account(name: &str) -> Result<User, Fail> {
    let text = std::fs::read_to_string(accounts::PASSWD)
        .map_err(|e| util::failed(&accounts::PASSWD, e))?;
    accounts::users(&text)
        .entries()
        .find(|u| u.name == name)
        .cloned()
        .ok_or_else(|| account_errors::no_such_account(name))
}

/// The name of the account the program runs for.
pub(crate) fn own_name() -> Result<String, Fail> {
    let uid = util::own_user();
    let text = std::fs::read_to_string(accounts::PASSWD)
        .map_err(|e| util::failed(&accounts::PASSWD, e))?;
    accounts::users(&text)
        .entries()
        .find(|u| u.uid == uid)
        .map(|u| u.name.clone())
        .ok_or_else(|| fail(format!("user {uid} has no account")))
}

/// Where passwords come from: the terminal, or lines of the standard
/// input.
pub(crate) enum Input {
    Terminal,
    Lines(io::StdinLock<'static>),
}

impl Input {
    pub(crate) fn new() -> Input {
        if prompt::interactive() { Input::Terminal } else { Input::Lines(io::stdin().lock()) }
    }

    /// A password, asked with `prompt`.
    pub(crate) fn password(&mut self, prompt: &str) -> Result<Vec<u8>, Fail> {
        match self {
            Input::Terminal => match prompt::ask(prompt, false) {
                Ok(prompt::Answer::Line(line)) => Ok(line),
                Ok(prompt::Answer::Stopped) => Err(fail("stopped; nothing changed".into())),
                Err(err) => Err(util::failed(&"the terminal", err)),
            },
            Input::Lines(lines) => {
                let mut line = Vec::new();
                match lines.read_until(b'\n', &mut line) {
                    Ok(0) => Err(fail("the standard input ended before a password".into())),
                    Ok(_) => {
                        if line.ends_with(b"\n") {
                            line.pop();
                        }
                        Ok(line)
                    }
                    Err(err) => Err(util::failed(&"standard input", err)),
                }
            }
        }
    }

    /// A new password for `name`: asked twice at a terminal, which must
    /// agree, then refused if the password policy refuses it, or with no
    /// policy warned about if it is empty, short or common, and kept only
    /// if the person says so.
    pub(crate) fn new_password(&mut self, name: &str) -> Result<Vec<u8>, Fail> {
        let mut password = self.password("New password: ")?;
        if let Input::Terminal = self {
            let mut again = self.password("The same again: ")?;
            let same = again == password;
            wipe(&mut again);
            if !same {
                wipe(&mut password);
                return Err(fail("the two were not the same; nothing changed".into()));
            }
        }
        let warning = match policy_says(name, &password) {
            Ok(warning) => warning,
            Err(why) => {
                wipe(&mut password);
                return Err(fail(why));
            }
        };
        if let Some(warning) = warning {
            eprintln!("{warning}");
            if let Input::Terminal = self
                && !prompt::confirm("Use it anyway?")
            {
                wipe(&mut password);
                return Err(fail("nothing changed".into()));
            }
        }
        Ok(password)
    }
}

/// What the password policy says of `password` as `name`'s new one (ADR
/// 1116), as authd will: its refusal while it is on, and while it is off
/// the warning an empty, short or common password gets. authd alone
/// decides: a policy this cannot read is left to it.
fn policy_says(name: &str, password: &[u8]) -> Result<Option<String>, String> {
    let read = |path: &str| std::fs::read_to_string(path);
    let common = read(policy::COMMON).unwrap_or_default();
    match read(policy::POLICY) {
        Ok(text) => match Policy::parse(&text).0.refusal(name, password, &Common(&common)) {
            Some(why) => Err(why),
            None => Ok(None),
        },
        Err(_) => Ok(policy::warning(name, password, &Common(&common))),
    }
}

/// What authd's answer comes to: done, saying what it said, or failed.
pub(crate) fn done(answer: Answer, say: impl FnOnce(&str)) -> Result<i32, Fail> {
    match answer {
        Answer::Done(text) => {
            say(&text);
            Ok(0)
        }
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// passwd(1): changes your password, or as root, anyone's.
pub fn passwd(args: &mut Args) -> Result<i32, Fail> {
    let mut name = None;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) if name.is_none() => {
                name = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let name = match name {
        Some(name) => name,
        None => own_name()?,
    };
    account(&name)?;
    let mut input = Input::new();
    if let Input::Terminal = input {
        eprintln!("Changing the password of {name}.");
    }
    // Root changes anyone's without theirs (from 13b.6, an
    // administrator inside elevate).
    let current =
        if util::own_user() == 0 { Vec::new() } else { input.password("Current password: ")? };
    let new = input.new_password(&name)?;
    let answer = ask(&Request::Passwd { name: name.clone(), current, new })?;
    done(answer, |said| {
        eprintln!("The password of {name} is changed.");
        // What became of their keyring, when it was not simply sealed
        // under the new password (ADR 0393).
        if !said.is_empty() {
            eprintln!("{said}");
        }
    })
}

/// user(8): makes, lists, disables, enables, removes, renames and
/// changes accounts.
pub fn user(args: &mut Args) -> Result<i32, Fail> {
    let help = "Usage: user add [--admin | --managed [--manager NAME]... [--preset PRESET]]\n                \
                [--full-name NAME] [--expires DATE] [--change-password] name\n       \
                user list [--json]\n       \
                user show [--json] [name]\n       \
                user disable [--yes] name\n       \
                user enable name\n       \
                user remove [--keep-home | --archive-home | --delete-home] [--yes] name\n       \
                user rename name new-name\n       \
                user set [--full-name NAME] [--admin | --no-admin]\n                \
                         [--elevate-without-password | --elevate-with-password]\n                \
                         [--console | --no-console] [--jobs-signed-out never | allowed]\n                \
                         [--managers NAME,... [--preset PRESET] | --not-managed]\n                \
                         [--expires DATE | --expires never]\n                \
                         [--change-password | --no-change-password] [--yes] name\n       \
                user set --full-name NAME\n       \
                user policy [--json]\n       \
                user policy on [--least N] [--allow-common] [--allow-name]\n       \
                user policy off\n       \
                user rules [--json] [name]\n       \
                user rules [--preset strict | balanced | light] [--installs allowed | ask | never]\n                \
                           [--ai-actions allowed | ask | never] [--places screen,ssh,shares]\n                \
                           [--connecting allowed | never] [--sharing allowed | never]\n                \
                           [--hours WINDOW]... [--no-hours] [--more MINUTES] name\n       \
                user rules name ai-actions allowed | ask | never\n       \
                user rules name connecting | sharing allowed | never\n       \
                user picture name file\n       \
                user picture name --remove\n       \
                user ask time MINUTES\n       \
                user asks [--json]\n       \
                user answer ask yes | no\n       \
                user key add [name] line\n       \
                user key add --security-key | --card [--label LABEL] [--for sign-in,elevate]\n                    \
                         [--json] [name]\n       \
                user key list [--json] [name]\n       \
                user key remove [name] fingerprint | number\n       \
                user end name session\n       \
                user steps reset name\n       \
                user token remove name token";
    let Some(subcommand) = args.subcommand() else {
        return match args.next()? {
            Some(Arg::Long(l)) if l == "help" => {
                println!("{help}");
                Ok(0)
            }
            Some(other) => Err(args.unknown(&other)),
            None => Err(usage(format!(
                "which? add, list, show, disable, enable, remove, rename, set, policy, rules, picture, \
                 ask, asks, answer, key, end, steps or token\n{help}"
            ))),
        };
    };
    match subcommand.to_str() {
        Some("add") => add(args),
        Some("list") => list(args),
        Some("show") => read::show(args),
        Some("disable") => disable(args),
        Some("enable") => enable(args),
        Some("remove") => remove(args),
        Some("rename") => rename(args),
        Some("set") => set(args),
        Some("policy") => password_policy::policy(args),
        Some("rules") => rules::rules(args),
        Some("picture") => picture::picture(args),
        Some("ask") => rules::ask_for(args),
        Some("asks") => rules::asks(args),
        Some("answer") => rules::answer(args),
        Some("key") => keys::key(args),
        Some("end") => session::end(args),
        Some("steps") => second::steps(args),
        Some("token") => second::token(args),
        _ => Err(usage(format!("no such command: {}\n{help}", subcommand.to_string_lossy()))),
    }
}

/// The names given after a subcommand's options, `count` of them, and
/// whether `--yes` was: the options a subcommand takes besides are
/// `take`n first.
fn operands(
    args: &mut Args,
    what: &str,
    count: usize,
    take: impl FnMut(&mut Args, &Arg) -> Result<bool, Fail>,
) -> Result<(Vec<String>, bool), Fail> {
    operands_between(args, what, count, count, take)
}

/// [`operands`] for a subcommand that takes from `least` to `most` names.
fn operands_between(
    args: &mut Args,
    what: &str,
    least: usize,
    most: usize,
    mut take: impl FnMut(&mut Args, &Arg) -> Result<bool, Fail>,
) -> Result<(Vec<String>, bool), Fail> {
    let (mut names, mut yes) = (Vec::new(), false);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(ref l) if l == "yes" => yes = true,
            Arg::Short('y') => yes = true,
            Arg::Operand(ref operand) if names.len() < most => {
                let name =
                    operand.to_str().ok_or_else(|| fail("a name is letters and digits".into()))?;
                names.push(name.to_string());
            }
            other => {
                if !take(args, &other)? {
                    return Err(args.unknown(&other));
                }
            }
        }
    }
    if names.len() < least {
        return Err(usage(what.to_string()));
    }
    Ok((names, yes))
}

/// The account files as they are, and whether each person's account is
/// disabled, as only root reads it: `None` for the others.
struct Accounts {
    users: accounts::Table<User>,
    groups: accounts::Table<accounts::Group>,
    disabled: Option<Vec<String>>,
}

impl Accounts {
    fn read() -> Result<Accounts, Fail> {
        let read = |path: &str| std::fs::read_to_string(path).map_err(|e| util::failed(&path, e));
        let disabled = std::fs::read_to_string(accounts::PASSWORDS).ok().map(|text| {
            accounts::passwords(&text)
                .entries()
                .filter(|p| p.is_disabled())
                .map(|p| p.name.clone())
                .collect()
        });
        Ok(Accounts {
            users: accounts::users(&read(accounts::PASSWD)?),
            groups: accounts::groups(&read(accounts::GROUP)?),
            disabled,
        })
    }

    fn user(&self, name: &str) -> Result<&User, Fail> {
        self.users
            .entries()
            .find(|u| u.name == name)
            .ok_or_else(|| account_errors::no_such_account(name))
    }

    fn is_disabled(&self, name: &str) -> bool {
        self.disabled.as_ref().is_some_and(|names| names.iter().any(|n| n == name))
    }
}

/// Refuses to act on the account of the administrator who runs this,
/// which elevate names (`SUDO_USER`): the session it runs in would end
/// under it. Another administrator does it, as on other systems.
fn not_own(name: &str, what: &str) -> Result<(), Fail> {
    if std::env::var("SUDO_USER").is_ok_and(|asker| asker == name) {
        return Err(fail(format!(
            "{name} is the account you are signed in with: another administrator {what} it"
        )));
    }
    Ok(())
}

/// `user disable`: nothing signs in to the account, and everything it
/// runs ends at once.
fn disable(args: &mut Args) -> Result<i32, Fail> {
    // `--yes` is taken, and asks nothing: authd refuses what would leave
    // no administrator (ACC-102).
    let (names, _) = operands(args, "user disable needs a name", 1, |_, _| Ok(false))?;
    let name = &names[0];
    Accounts::read()?.user(name)?;
    not_own(name, "disables")?;
    let answer = ask(&Request::Disable { name: name.clone() })?;
    done(answer, |ended| {
        let ended = match ended {
            "0" => "nothing of it was running".to_string(),
            "1" => "1 of its processes ended".to_string(),
            n => format!("{n} of its processes ended"),
        };
        println!("{name} is disabled: {ended}. user enable {name} enables it again.");
    })
}

/// `user enable`: the account signs in again, with the password it had.
fn enable(args: &mut Args) -> Result<i32, Fail> {
    let (names, _) = operands(args, "user enable needs a name", 1, |_, _| Ok(false))?;
    let name = &names[0];
    Accounts::read()?.user(name)?;
    let answer = ask(&Request::Enable { name: name.clone() })?;
    done(answer, |said| {
        if said.is_empty() {
            println!("{name} is enabled again.");
        } else {
            println!("{said}.");
        }
    })
}

/// What becomes of a removed account's home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Home {
    /// It stays where it is, its files still the removed account's
    /// number, which no account gets again, and what its apps kept beside
    /// it (ADR 1099).
    Keep,
    /// It goes into one compressed file in `/users/.removed`, for
    /// administrators only, with what its apps kept.
    Archive,
    /// It goes, with what its apps kept.
    Delete,
}

/// The answer to which [`Home`] at the terminal.
fn ask_home(home: &str) -> Result<Home, Fail> {
    loop {
        let question = format!("Keep, archive or delete its home, {home}? [keep] ");
        match prompt::ask(&question, true) {
            Ok(prompt::Answer::Line(line)) => match line.trim_ascii() {
                b"" | b"k" | b"keep" => return Ok(Home::Keep),
                b"a" | b"archive" => return Ok(Home::Archive),
                b"d" | b"delete" => return Ok(Home::Delete),
                _ => eprintln!("Type keep, archive or delete."),
            },
            Ok(prompt::Answer::Stopped) => return Err(fail("stopped; nothing changed".into())),
            Err(err) => return Err(util::failed(&"the terminal", err)),
        }
    }
}

/// `user remove`: the account goes, everything it runs ends, and its
/// home is kept, archived or deleted, as the person says.
fn remove(args: &mut Args) -> Result<i32, Fail> {
    let mut home: Option<Home> = None;
    let (names, yes) = operands(args, "user remove needs a name", 1, |_, arg| {
        let chosen = match arg {
            Arg::Long(l) if l == "keep-home" => Home::Keep,
            Arg::Long(l) if l == "archive-home" => Home::Archive,
            Arg::Long(l) if l == "delete-home" => Home::Delete,
            _ => return Ok(false),
        };
        if home.is_some_and(|h| h != chosen) {
            return Err(usage("say one of --keep-home, --archive-home and --delete-home".into()));
        }
        home = Some(chosen);
        Ok(true)
    })?;
    let name = &names[0];
    let accounts = Accounts::read()?;
    let user = accounts.user(name)?.clone();
    not_own(name, "removes")?;
    if !user.is_person() {
        return Err(fail(format!("{name} is not a person's account")));
    }
    // Only a home of its own in /users is archived or deleted.
    let own_home = user.home == format!("{}/{name}", accounts::USERS);
    let home = match home {
        Some(home) => home,
        None if !own_home => Home::Keep,
        None if prompt::interactive() => ask_home(&user.home)?,
        None => {
            return Err(usage(
                "say what becomes of its home: --keep-home, --archive-home or --delete-home".into(),
            ));
        }
    };
    if home != Home::Keep && !own_home {
        return Err(fail(format!(
            "{name}'s home is {}, not {}/{name}: it is kept, for you to see to",
            user.home,
            accounts::USERS
        )));
    }
    if home == Home::Delete && !yes && prompt::interactive() {
        let question = format!("Delete {} and every file in it, for good?", user.home);
        if !prompt::confirm(&question) {
            return Err(fail("nothing changed".into()));
        }
    }
    // The terminal may close under it: what is left to do is done all
    // the same.
    let _ = sysapi::signal::ignore(libc::SIGHUP);
    let _ = sysapi::signal::ignore(libc::SIGPIPE);
    let answer = ask(&Request::Remove { name: name.clone() })?;
    let Answer::Done(home_path) = answer else {
        return done(answer, |_| {});
    };
    let app_data = app_data(accounts::USERS, user.uid);
    let said = match home {
        Home::Keep => format!(
            "its home, {home_path}, is kept{}, its files still number {}'s, which no account \
             gets again",
            app_data.map_or_default(|at| format!(", and its apps' data, {}/{at}", accounts::USERS)),
            user.uid
        ),
        Home::Archive => {
            wait_for_end(user.uid);
            let archive = archive_home(&user)?;
            delete_home(&user)?;
            format!("its home is archived in {archive}, for administrators only")
        }
        Home::Delete => {
            wait_for_end(user.uid);
            delete_home(&user)?;
            format!("its home, {home_path}, is deleted")
        }
    };
    let _ = writeln!(io::stdout(), "{name} is removed: {said}.");
    Ok(0)
}

/// Waits until nothing runs for the user `uid` any more, for
/// [`ENDS_WITHIN`] at most. authd has the kernel end the processes of an
/// account it removes, and answers while they still end; one that does has
/// files of the home open, which keeps a subvolume there, such as a layer of
/// a container's image, from being deleted.
fn wait_for_end(uid: u32) {
    let start = Instant::now();
    while start.elapsed() < ENDS_WITHIN
        && proc::processes().is_ok_and(|all| all.iter().any(|process| runs_for(process, uid)))
    {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether `process` acts for the user `uid` and has not ended: what has
/// holds nothing, and is only there for its parent to ask for.
fn runs_for(process: &proc::Process, uid: u32) -> bool {
    process.user == uid && process.state != "exited"
}

/// The folder of what the apps of the account `uid` kept (ADR 1099), from
/// `users`, the folder of the homes, if it is there: [`accounts::USERS`],
/// but in the tests.
fn app_data(users: &str, uid: u32) -> Option<String> {
    let place = accounts::APP_DATA.strip_prefix(accounts::USERS)?.trim_matches('/');
    let at = format!("{place}/{uid}");
    let there = std::fs::symlink_metadata(format!("{users}/{at}")).is_ok_and(|st| st.is_dir());
    there.then_some(at)
}

/// The Trash of the account `uid` among the shared files (ADR 1234), in
/// `shared`, if it is there.
fn shared_trash(shared: &str, uid: u32) -> Option<String> {
    let name = file_work::trash::on_drive(uid);
    let there = std::fs::symlink_metadata(format!("{shared}/{name}")).is_ok_and(|st| st.is_dir());
    there.then_some(name)
}

/// Packs `user`'s home, what their apps kept and their Trash among the
/// shared files into a new file in [`accounts::REMOVED`], with tar(1) and
/// zstd; the file's path.
fn archive_home(user: &User) -> Result<String, Fail> {
    let removed = std::path::Path::new(accounts::REMOVED);
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(removed)
        .or_else(|err| if removed.is_dir() { Ok(()) } else { Err(err) })
        .map_err(|e| util::failed(&accounts::REMOVED, e))?;
    let day = util::local_time(util::now_ns() as i64 / 1_000_000_000, "%Y-%m-%d");
    let path = (1..)
        .map(|n| {
            let tail = if n == 1 { String::new() } else { format!("-{n}") };
            format!("{}/{}-{day}{tail}.tar.zst", accounts::REMOVED, user.name)
        })
        .find(|path| !std::path::Path::new(path).exists())
        .unwrap_or_default();
    let trash = shared_trash(SHARED, user.uid);
    let status = std::process::Command::new("/system/commands/tar")
        .args(["--zstd", "-cf", &path, "-C", accounts::USERS, &user.name])
        .args(app_data(accounts::USERS, user.uid))
        .args(trash.iter().flat_map(|trash| ["-C", SHARED, trash]))
        .status()
        .map_err(|e| util::failed(&"/system/commands/tar", e))?;
    if !status.success() {
        let _ = std::fs::remove_file(&path);
        return Err(fail(format!("tar could not archive {}: its home is kept", user.home)));
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| util::failed(&path, e))?;
    Ok(path)
}

/// Deletes `user`'s home, its own in /users, what their apps kept and their
/// Trash among the shared files.
fn delete_home(user: &User) -> Result<(), Fail> {
    let app_data = format!("{}/{}", accounts::APP_DATA, user.uid);
    let trash = format!("{SHARED}/{}", file_work::trash::on_drive(user.uid));
    for folder in [user.home.clone(), app_data, trash] {
        match std::fs::remove_dir_all(&folder) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                return Err(util::failed(&folder, err));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `user rename`: the account gets a new name, with its own group and
/// its home, once it runs nothing.
fn rename(args: &mut Args) -> Result<i32, Fail> {
    let (names, _) =
        operands(args, "user rename needs the name and the new name", 2, |_, _| Ok(false))?;
    let (name, new) = (&names[0], &names[1]);
    accounts::check_name(new).map_err(fail)?;
    let accounts = Accounts::read()?;
    accounts.user(name)?;
    if accounts.users.entries().any(|u| u.name == *new) {
        return Err(account_errors::name_taken(new));
    }
    not_own(name, "renames")?;
    let answer = ask(&Request::Rename { name: name.clone(), new: new.clone() })?;
    done(answer, |text| println!("{}.", capitalized(text)))
}

/// `user set`: changes an account's full name, whether it is an
/// administrator's, whether it elevates without a password (ADR 0328),
/// whether it signs in to the web console without being an administrator
/// (ADR 0514), or whether its jobs may run while it is signed out (ADR
/// 0478). With no name and `--full-name` alone, it changes one's own full
/// name.
fn set(args: &mut Args) -> Result<i32, Fail> {
    let (mut full_name, mut admin, mut without_password) = (None, None, None);
    let (mut console, mut jobs_signed_out) = (None, None);
    let (mut managers, mut preset) = (None::<Vec<String>>, None);
    let mut wanted = ends::Wanted::default();
    let (names, yes) = operands_between(args, "user set needs a name", 0, 1, |args, arg| {
        if wanted.take(args, arg, true)? {
            return Ok(true);
        }
        match arg {
            Arg::Long(l) if l == "managers" => managers = Some(manager_names(&args.text()?)?),
            Arg::Long(l) if l == "not-managed" => managers = Some(Vec::new()),
            Arg::Long(l) if l == "preset" => preset = Some(preset_of(&args.text()?)?),
            Arg::Long(l) if l == "full-name" => full_name = Some(args.text()?),
            Arg::Long(l) if l == "admin" => admin = Some(true),
            Arg::Long(l) if l == "no-admin" => admin = Some(false),
            Arg::Long(l) if l == "elevate-without-password" => without_password = Some(true),
            Arg::Long(l) if l == "elevate-with-password" => without_password = Some(false),
            Arg::Long(l) if l == "console" => console = Some(true),
            Arg::Long(l) if l == "no-console" => console = Some(false),
            Arg::Long(l) if l == "jobs-signed-out" => {
                jobs_signed_out = match args.text()?.as_str() {
                    "never" => Some(false),
                    "allowed" => Some(true),
                    other => {
                        return Err(usage(format!(
                            "--jobs-signed-out is never or allowed, not `{other}`"
                        )));
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    if full_name.is_none()
        && admin.is_none()
        && without_password.is_none()
        && console.is_none()
        && jobs_signed_out.is_none()
        && managers.is_none()
        && wanted.is_empty()
    {
        return Err(usage(
            "say what to change: --full-name, --admin, --no-admin, --elevate-without-password, \
             --elevate-with-password, --console, --no-console, --jobs-signed-out, --managers, \
             --not-managed, --expires, --change-password or --no-change-password"
                .into(),
        ));
    }
    if preset.is_some() && managers.as_ref().is_none_or(Vec::is_empty) {
        return Err(usage("--preset goes with --managers, as an account becomes managed".into()));
    }
    if let Some(full_name) = &full_name {
        accounts::check_full_name(full_name).map_err(fail)?;
    }
    // With no name, one's own full name: authd lets anyone change that, and
    // the other options are an administrator's.
    let name = match names.into_iter().next() {
        Some(name) => name,
        None if admin.is_some()
            || without_password.is_some()
            || console.is_some()
            || jobs_signed_out.is_some()
            || managers.is_some()
            || !wanted.is_empty() =>
        {
            return Err(usage(
                "user set needs a name for all but --full-name, which changes your own".into(),
            ));
        }
        None => own_name()?,
    };
    Accounts::read()?.user(&name)?;
    // A last day that is past ends the account at once: what the person
    // asked for is made sure of.
    if let Some(day) = wanted.day().filter(|&day| ends::is_past(day, ends::today())) {
        if !yes && !prompt::interactive() {
            return Err(usage(format!(
                "{name}'s account would end at once, as its last day, {day}, is past: say --yes \
                 to end it"
            )));
        }
        let question =
            format!("{name}'s account ends at once: its last day, {day}, is past. End it?");
        if !yes && !prompt::confirm(&question) {
            return Err(fail("nothing changed".into()));
        }
    }
    let set = Request::Set {
        name: name.clone(),
        full_name,
        admin,
        without_password,
        console,
        jobs_signed_out,
        managers,
        lifecycle: wanted.change(),
    };
    let answer = ask(&set)?;
    if let (Answer::Done(_), Some(preset)) = (&answer, preset) {
        rules::apply_preset(&name, preset)?;
    }
    done(answer, |changed| println!("{name} is changed: {changed}."))
}

/// The managers' names `text` lists, with commas between them.
fn manager_names(text: &str) -> Result<Vec<String>, Fail> {
    let names: Vec<String> =
        text.split(',').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect();
    if names.is_empty() {
        return Err(usage(
            "--managers names one manager at least; --not-managed makes an account Standard".into(),
        ));
    }
    Ok(names)
}

/// The preset `word` names.
fn preset_of(word: &str) -> Result<Preset, Fail> {
    Preset::parse(word)
        .ok_or_else(|| usage(format!("--preset is strict, balanced or light, not `{word}`")))
}

/// `user add`: makes an account, with its group, its password and its
/// home.
fn add(args: &mut Args) -> Result<i32, Fail> {
    let (mut admin, mut full_name, mut name) = (false, String::new(), None::<OsString>);
    let (mut managed, mut managers, mut preset) = (false, Vec::new(), None);
    let mut wanted = ends::Wanted::default();
    while let Some(arg) = args.next()? {
        if wanted.take(args, &arg, false)? {
            continue;
        }
        match arg {
            Arg::Long(l) if l == "admin" => admin = true,
            Arg::Long(l) if l == "managed" => managed = true,
            Arg::Long(l) if l == "manager" => managers.extend(manager_names(&args.text()?)?),
            Arg::Long(l) if l == "preset" => preset = Some(preset_of(&args.text()?)?),
            Arg::Long(l) if l == "full-name" => full_name = args.text()?,
            Arg::Operand(operand) if name.is_none() => name = Some(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    let name = name.ok_or_else(|| usage("user add needs a name".into()))?;
    let name = name.into_string().map_err(|_| fail("a name is letters and digits".into()))?;
    if admin && (managed || !managers.is_empty()) {
        return Err(account_errors::managed_admin(&name));
    }
    if (!managers.is_empty() || preset.is_some()) && !managed {
        return Err(usage("--manager and --preset go with --managed".into()));
    }
    // An administrator who makes a managed account names no one else:
    // they manage it.
    if managed && managers.is_empty() {
        match std::env::var("SUDO_USER") {
            Ok(own) if !own.is_empty() => managers.push(own),
            _ => return Err(account_errors::no_manager()),
        }
    }
    if wanted.day().is_some_and(|day| ends::is_past(day, ends::today())) {
        return Err(usage(
            "--expires names a day that is past: an account made now would have ended".into(),
        ));
    }
    accounts::check_name(&name).map_err(fail)?;
    accounts::check_full_name(&full_name).map_err(fail)?;
    if Accounts::read()?.users.entries().any(|u| u.name == name) {
        return Err(account_errors::name_taken(&name));
    }
    let mut input = Input::new();
    if let Input::Terminal = input {
        let kind = match (admin, managed) {
            (true, _) => "an administrator's account".to_string(),
            (false, true) => format!("a managed account, managed by {},", managers.join(", ")),
            (false, false) => "an account".to_string(),
        };
        eprintln!("Making {kind} for {name}.");
    }
    let password = input.new_password(&name)?;
    let kind = match (admin, managed) {
        (true, _) => Kind::Administrator,
        (false, true) => Kind::Managed(managers),
        (false, false) => Kind::Standard,
    };
    let lifecycle = wanted.change();
    let answer = ask(&Request::Add { name: name.clone(), full_name, kind, password, lifecycle })?;
    let made = matches!(answer, Answer::Done(_));
    let status = done(answer, |text| println!("{}", capitalized(text)))?;
    if made && let Some(preset) = preset {
        rules::apply_preset(&name, preset)?;
        println!("{name} has the {} rules.", preset.word());
    }
    Ok(status)
}

/// `text` with a capital first letter, as a sentence starts.
pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// `user list`: the people's accounts, as the passwd and group files
/// have them, or with `--json` as the console reads them.
fn list(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let accounts = Accounts::read()?;
    if json {
        read::list(&accounts)?;
        return Ok(0);
    }
    let ended = ended_names(&accounts);
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{:<16} {:>6}  {:<13}  {:<8}  {:<20} FULL NAME",
        "NAME", "NUMBER", "KIND", "STATE", "HOME"
    )?;
    for user in accounts.users.entries().filter(|u| u.is_person()) {
        // Whether it is managed is root's to read here, as whether it is
        // disabled is.
        let managed = accounts.disabled.is_some()
            && matches!(read::managing(&user.name), read::Managing::Managed(_));
        let kind = if managed {
            "managed"
        } else if accounts::is_admin(user, &accounts.groups) {
            "administrator"
        } else {
            "user"
        };
        // Whether it is disabled, and whether it has ended, are root's to
        // read.
        let state = state(
            accounts.disabled.as_ref().map(|_| accounts.is_disabled(&user.name)),
            ended.contains(&user.name),
        );
        let line = format!(
            "{:<16} {:>6}  {kind:<13}  {state:<8}  {:<20} {}",
            user.name, user.uid, user.home, user.full_name
        );
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(0)
}

/// The state `user list` shows for an account: `-` where whether it is
/// disabled is not the caller's to read, `disabled` for a disabled one,
/// which an account that has also ended is, `ended`, or `enabled`.
fn state(disabled: Option<bool>, ended: bool) -> &'static str {
    match disabled {
        None => "-",
        Some(true) => "disabled",
        Some(false) if ended => "ended",
        Some(false) => "enabled",
    }
}

/// The names of the people's accounts that have ended (ADR 1115), as
/// root asks authd for each one's end date: none for anyone else, who
/// is told nothing of the others, and none for an account whose end
/// authd does not answer.
fn ended_names(accounts: &Accounts) -> Vec<String> {
    if accounts.disabled.is_none() {
        return Vec::new();
    }
    let (now, zone) = (authd::lifecycle::wall_now(), authd::lifecycle::zone());
    accounts
        .users
        .entries()
        .filter(|user| user.is_person())
        .filter(|user| {
            let Ok(Answer::Done(text)) = ask(&Request::Lifecycle { name: user.name.clone() })
            else {
                return false;
            };
            let lifecycle = accounts::lifecycle::Lifecycle::parse(&text);
            authd::lifecycle::ended(lifecycle.and_then(|l| l.expires), now, &zone).is_some()
        })
        .map(|user| user.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_shows_the_state_root_reads() {
        assert_eq!(state(None, false), "-");
        assert_eq!(state(None, true), "-");
        assert_eq!(state(Some(false), false), "enabled");
        assert_eq!(state(Some(false), true), "ended");
        assert_eq!(state(Some(true), false), "disabled");
        // Disabled shows first.
        assert_eq!(state(Some(true), true), "disabled");
    }

    #[test]
    fn a_process_that_has_ended_runs_for_no_one() {
        let process = |user, state: &str| proc::Process {
            user,
            state: state.into(),
            ..proc::Process::default()
        };
        assert!(runs_for(&process(1001, "running"), 1001));
        assert!(!runs_for(&process(1001, "exited"), 1001));
        assert!(!runs_for(&process(1002, "running"), 1001));
    }

    #[test]
    fn what_an_accounts_apps_kept_is_found_by_its_number_and_is_a_folder() {
        let users = std::env::temp_dir().join(format!("account-users-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&users);
        std::fs::create_dir_all(users.join(".app-data/1000/notes")).unwrap();
        std::os::unix::fs::symlink("1000", users.join(".app-data/1001")).unwrap();
        let of = |uid| app_data(users.to_str().unwrap(), uid);
        assert_eq!(of(1000).as_deref(), Some(".app-data/1000"));
        assert_eq!((of(1001), of(1002)), (None, None));
        std::fs::remove_dir_all(&users).unwrap();
    }

    #[test]
    fn an_accounts_trash_among_the_shared_files_is_found_by_its_number_and_is_a_folder() {
        let shared = std::env::temp_dir().join(format!("account-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&shared);
        std::fs::create_dir_all(shared.join(".Trash-1000/files")).unwrap();
        std::fs::write(shared.join(".Trash-1001"), "").unwrap();
        let of = |uid| shared_trash(shared.to_str().unwrap(), uid);
        assert_eq!(of(1000).as_deref(), Some(".Trash-1000"));
        assert_eq!((of(1001), of(1002)), (None, None));
        std::fs::remove_dir_all(&shared).unwrap();
    }
}
