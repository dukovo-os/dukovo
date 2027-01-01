// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! login(1): signing in at a console (ADR 0250).
//!
//! consoled(8) runs `login` as root on each console's terminal. It asks
//! for a name and a password and sends them to authd(8) with the
//! terminal; authd checks them and starts the person's session there,
//! acting for them, and tells login when it ends. login then ends too,
//! and consoled shows the sign-in again. On a machine no account can be
//! signed in to yet, login first makes its owner's, an administrator's.
//!
//! In a session, authd runs `login --session` first, as the person: it
//! makes the terminal the session's controlling terminal, goes to their
//! home and runs their shell as a login shell, as login(1) does on Linux
//! after its checks. An SSH session (ADR 0347) may run on pipes rather
//! than a terminal, and with `--command` runs that command with the
//! shell's `-c`, as Linux's sshd runs one, instead of a login shell.
//!
//! A graphical session has no terminal (ADR 1121): once its windowd is up,
//! authd runs `login --screen` as the person, on the null device and in
//! the session's login session. It starts the command `at_sign_in` names in
//! the person's windowd.json(5), `terminal` if they set none, or the
//! command after `--` when root's `session start` named one, in a process
//! group of its own, and waits for SIGHUP or SIGTERM, which end the
//! session: it hangs the command up and exits. With `--no-command` it
//! only waits: the session starts with the system's terminal, which authd
//! starts itself (ADR 1098). A command that cannot start
//! is said on standard error, which the null device takes; look for it
//! with `ps` and the session's `login:` line when no window comes up.
//!
//! For a command of the person's own that they chose on the desktop
//! (launchers(5)), authd runs `login --run FOLDER -- COMMAND...` as them, in
//! the same way: it goes to the folder, or to their home where FOLDER is
//! empty, finds the program as a shell finds it, and becomes it, or the
//! system's terminal that runs it (`--terminal`), through elevate(8)
//! (`--administrator`). It says on descriptor 3 why it cannot.
//!
//! When the account's password is to be changed at this sign-in (ADR
//! 1115), authd adds `--change-password`: before anything else runs,
//! login asks for the current password and a new one, twice, and has
//! authd change it as the person's own change, which takes the mark away,
//! as Linux's login does for a password that expired. Three refusals, or
//! the input's end, end the session with nothing run.
//!
//! While the failure notice of a start that failed its health check is
//! shown (ADR 0501), login offers three keys after it, read one at a time
//! (ADR 0532): `Q` draws the QR code of the notice's support page, for a
//! phone to read; `R` asks for an administrator's name and password and
//! signs them in with the command `report failure`, so that their session
//! is the report and ends with it; Enter signs in as usual, and any other
//! printable key starts the name. A terminal too narrow or too low for the
//! code gets the address alone.
//!
//! A computer started from its boot menu's startup-trouble entry, with
//! the kernel flag `startup-trouble`, shows the startup-trouble menu
//! before the sign-in (ADR 0253): it resets an administrator's password
//! through authd, which tells every administrator at their next sign-in,
//! or restarts or powers off the computer.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::net::Shutdown;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use accounts::request::{Answer, Request};
use accounts::security_keys::{KeyUse, words as key_proof};
use accounts::wipe;
use sysapi::fd::Standard;
use sysapi::signal::{self, Caught};
use sysapi::terminal;

use crate::account::Input;
use crate::args::{Arg, Args};
use crate::reports::qr;
use crate::util::{self, Fail, fail};
use crate::wake::Wake;
use crate::{authd, elevate, prompt, signin, which};

/// How long login waits for authd to answer at all, as at boot, when
/// the consoles may come up before it.
const AUTHD_WAIT: Duration = Duration::from_secs(30);

/// How many times a session that must change its password asks for a new
/// one before it ends.
const CHANGE_TRIES: u32 = 3;

/// Connects to authd, waiting for it for up to [`AUTHD_WAIT`].
fn connect() -> Result<UnixStream, Fail> {
    let start = Instant::now();
    let mut told = false;
    loop {
        match UnixStream::connect(accounts::SOCKET) {
            Ok(stream) => return Ok(stream),
            Err(err) if start.elapsed() >= AUTHD_WAIT => {
                return Err(fail(format!(
                    "cannot reach authd at {}: {}",
                    accounts::SOCKET,
                    util::strip_os_error(&err)
                )));
            }
            Err(_) => {
                if !told {
                    eprintln!("Waiting for authd...");
                    told = true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// Asks authd `request`, sending the terminal in descriptor 0 with it if
/// `terminal`; the connection, its request sent, to read the answer from.
fn send(request: &Request, terminal: bool) -> Result<UnixStream, Fail> {
    let stream = connect()?;
    let mut bytes = request.encode();
    let sent = if terminal {
        sysapi::net::send_with_fds(&stream, &bytes, &[Standard::Input.fd()])
    } else {
        (&stream).write_all(&bytes)
    };
    wipe(&mut bytes);
    sent.and_then(|()| stream.shutdown(Shutdown::Write))
        .map_err(|err| fail(format!("cannot ask authd: {}", util::strip_os_error(&err))))?;
    Ok(stream)
}

/// Reads authd's first line on `stream`.
fn answer(reader: &mut BufReader<UnixStream>) -> Result<Answer, Fail> {
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| fail(format!("authd did not answer: {}", util::strip_os_error(&err))))?;
    Ok(Answer::decode(&line))
}

/// Asks authd `request` and reads its answer.
fn ask(request: &Request) -> Result<Answer, Fail> {
    answer(&mut BufReader::new(send(request, false)?))
}

/// A line typed at the terminal after `prompt`, shown as typed; none if
/// the input ended or a signal stopped it.
fn line(prompt_text: &str) -> Result<Option<String>, Fail> {
    line_after(prompt_text, None)
}

/// A line typed after `prompt_text`, as [`line`] gives it, that starts
/// with `first`, a key already pressed.
fn line_after(prompt_text: &str, first: Option<char>) -> Result<Option<String>, Fail> {
    let start = first.map_or_default(String::from);
    match prompt::ask(&format!("{prompt_text}{start}"), true) {
        Ok(prompt::Answer::Line(line)) => {
            let rest = String::from_utf8_lossy(&line);
            Ok(Some(format!("{start}{rest}").trim().to_string()))
        }
        Ok(prompt::Answer::Stopped) => Ok(None),
        Err(err) => Err(util::failed(&"the terminal", err)),
    }
}

/// Makes the owner's account at first boot; its name and password, to
/// sign in with, or none if the input ended.
fn make_owner() -> Result<Option<(String, Vec<u8>)>, Fail> {
    println!(
        "Welcome to Dukovo. This computer has no account yet: make yours, the owner's,\n\
         which administers it. Nothing but a name and a password is needed, and the\n\
         password may be empty.\n"
    );
    loop {
        let Some(name) = line("Name: ")? else { return Ok(None) };
        if name.is_empty() {
            continue;
        }
        if let Err(why) = accounts::check_name(&name) {
            println!("{why}\n");
            continue;
        }
        let Some(full_name) = line("Full name (may be empty): ")? else { return Ok(None) };
        if let Err(why) = accounts::check_full_name(&full_name) {
            println!("{why}\n");
            continue;
        }
        let password = match Input::Terminal.new_password(&name) {
            Ok(password) => password,
            Err(why) => {
                println!("{}\n", why.message);
                continue;
            }
        };
        let request = Request::Owner { name: name.clone(), full_name, password: password.clone() };
        match ask(&request)? {
            Answer::Done(text) => {
                println!("{}\n", capitalized(&text));
                return Ok(Some((name, password)));
            }
            Answer::Refused(why) => {
                let mut password = password;
                wipe(&mut password);
                println!("{why}\n");
                // Someone made an account on another console meanwhile.
                if needs_owner()? {
                    continue;
                }
                return Ok(None);
            }
        }
    }
}

/// `text` with a capital first letter.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Whether authd says no account can be signed in to yet.
fn needs_owner() -> Result<bool, Fail> {
    match ask(&Request::NeedsOwner)? {
        Answer::Done(text) => Ok(text == "yes"),
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// Has authd start `name`'s session on this terminal, if `password` is
/// theirs, and waits for it to end: a shell, or `command` if there is one.
/// Whether it started; why not if not.
fn sign_in(
    name: String,
    password: Vec<u8>,
    command: Option<&str>,
) -> Result<Result<(), String>, Fail> {
    let term = std::env::var("TERM").unwrap_or_else(|_| "dumb".into());
    let command = command.map(String::from);
    // consoled names its console to the sign-in it starts there, and
    // the session is told the same.
    let console = std::env::var(signin::CONSOLE).ok().and_then(|number| number.parse().ok());
    let stream = send(&Request::Session { name, password, term, command, console }, true)?;
    let mut reader = BufReader::new(stream);
    match answer(&mut reader)? {
        Answer::Done(_) => {}
        Answer::Refused(why) => return Ok(Err(why)),
    }
    // The terminal is the session's now: login keeps none of it open, so
    // that it hangs up once the session's programs are done with it.
    if let Ok(null) = File::options().read(true).write(true).open("/devices/null") {
        for which in [Standard::Input, Standard::Output, Standard::Error] {
            let _ = sysapi::fd::redirect(which, &null);
        }
    }
    // Then it waits for authd's word that the session ended, or for authd
    // to go, which ends it as far as this console is concerned.
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    Ok(Ok(()))
}

/// The administrators' names, as the account files list them, each
/// disabled one marked so: resetting its password enables it too (ADR
/// 0220).
fn administrators() -> Vec<String> {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let users = accounts::users(&read(accounts::PASSWD));
    let groups = accounts::groups(&read(accounts::GROUP));
    let passwords = accounts::passwords(&read(accounts::PASSWORDS));
    let disabled = |name: &str| passwords.entries().any(|p| p.name == name && p.is_disabled());
    users
        .entries()
        .filter(|u| u.is_person() && accounts::is_admin(u, &groups))
        .map(|u| if disabled(&u.name) { format!("{} (disabled)", u.name) } else { u.name.clone() })
        .collect()
}

/// The startup-trouble menu (ADR 0253): whether to go on to the sign-in;
/// not if the input ended.
fn trouble() -> Result<bool, Fail> {
    loop {
        println!(
            "Startup trouble: this computer was started from its boot menu's\n\
             startup-trouble entry.\n\n  \
             1  Reset an administrator's password\n  \
             2  Sign in\n  \
             3  Restart\n  \
             4  Power off\n"
        );
        let Some(choice) = line("Choose 1 to 4: ")? else { return Ok(false) };
        println!();
        match choice.as_str() {
            "1" => reset()?,
            "2" | "" => return Ok(true),
            "3" => power("reboot"),
            "4" => power("poweroff"),
            _ => println!("Type 1, 2, 3 or 4.\n"),
        }
    }
}

/// Resets an administrator's password, as authd allows only while the
/// computer runs for startup trouble.
fn reset() -> Result<(), Fail> {
    let admins = administrators();
    if admins.is_empty() {
        println!("No administrator's account yet: signing in makes the owner's.\n");
        return Ok(());
    }
    println!("Administrators: {}", admins.join(", "));
    let Some(name) = line("Whose password? ")? else { return Ok(()) };
    if name.is_empty() {
        println!();
        return Ok(());
    }
    let password = match Input::Terminal.new_password(&name) {
        Ok(password) => password,
        Err(why) => {
            println!("{}\n", capitalized(&why.message));
            return Ok(());
        }
    };
    match ask(&Request::Reset { name: name.clone(), password })? {
        Answer::Done(_) => println!(
            "The password of {name} is reset. Every administrator is told at their\n\
             next sign-in, and the audit log keeps it.\n"
        ),
        Answer::Refused(why) => println!("{}.\n", capitalized(&why)),
    }
    Ok(())
}

/// Restarts or powers off the computer with `command`, reboot(8) or
/// poweroff(8), which ask Spark; the menu comes back only if it refused.
fn power(command: &str) {
    let path = format!("/system/commands/{command}");
    match std::process::Command::new(&path).status() {
        // Spark ends the sign-in with the rest.
        Ok(status) if status.success() => loop {
            std::thread::sleep(Duration::from_secs(60));
        },
        Ok(_) => println!(),
        Err(err) => println!("{path}: {}\n", util::strip_os_error(&err)),
    }
}

/// The command the failure notice's `R` signs in with: the report of the
/// failed start, which only an administrator may make.
const REPORT_COMMAND: &str = "report failure";

/// The start of the support pages' addresses, as the failure notice
/// gives one.
const SUPPORT: &str = "https://dukovo.org/support/";

/// What the failure notice offers.
#[derive(Debug, PartialEq, Eq)]
struct Failure {
    /// The address of the notice's support page, if it names one.
    page: Option<String>,
}

impl Failure {
    /// The failure notice of this start, if there is one.
    fn read() -> Option<Failure> {
        let notice = std::fs::read_to_string(crate::sysupdate::health::NOTICE).ok()?;
        Some(Failure { page: support_page(&notice) })
    }
}

/// The address of the support page in the failure notice `notice`: its
/// first word that starts as a support address does.
fn support_page(notice: &str) -> Option<String> {
    notice.split_whitespace().find(|word| word.starts_with(SUPPORT)).map(String::from)
}

/// What a key pressed at the failure notice's choices does.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    /// `Q`: show the support page's QR code.
    Support,
    /// `R`: sign in as an administrator to report the failure.
    Report,
    /// Enter: sign in as usual.
    SignIn,
    /// Another printable key: sign in as usual, with it the name's first
    /// letter.
    Name(char),
    /// Nothing: not a key a name starts with.
    Ignore,
}

/// What `key` does when the notice has a support page, `page`, or not.
/// A name may start with any visible ASCII character; `Q` starts one when
/// there is no page to show.
fn choose(key: u8, page: bool) -> Choice {
    match key {
        b'\n' | b'\r' => Choice::SignIn,
        b'r' | b'R' => Choice::Report,
        b'q' | b'Q' if page => Choice::Support,
        0x21..=0x7e => Choice::Name(char::from(key)),
        _ => Choice::Ignore,
    }
}

/// The line that says which keys do what.
fn choices_line(page: bool) -> &'static str {
    if page {
        "Press R to report this failure, Q for its support page as a QR code, or Enter to sign in."
    } else {
        "Press R to report this failure, or Enter to sign in."
    }
}

/// The lines that show the support page at `address` on a terminal of
/// `columns` and `rows`: its QR code, when it fits with the lines under
/// it, and the address.
fn page_lines(address: &str, columns: usize, rows: usize) -> Vec<String> {
    // Under the code: a blank line, the address, a blank line and the
    // line that says how to go back.
    let code =
        qr::encode(address).and_then(|code| qr::lines(&code, columns, rows.saturating_sub(4)));
    let mut lines = code.unwrap_or_default();
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.push(address.to_string());
    lines
}

/// Shows the support page's QR code and address, and waits for a key.
fn show_page(address: &str) {
    let (columns, rows) = util::terminal_size(std::io::stdout()).unwrap_or((80, 24));
    println!();
    for line in page_lines(address, columns, rows) {
        println!("{line}");
    }
    println!();
    // Any key, or none: the input ending or Ctrl+C goes back as well.
    let _ = prompt::key("Press a key to go back.");
    println!();
}

/// Where the failure notice's choices lead.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// The usual sign-in, with the name's first letter if a key began it.
    SignIn(Option<char>),
    /// An administrator's sign-in that reports the failure.
    Report,
}

/// Shows the failure notice's choices and reads keys until one leads
/// somewhere; none if the input ended.
fn offer(failure: &Failure) -> Result<Option<Next>, Fail> {
    println!("{}", choices_line(failure.page.is_some()));
    loop {
        let key = match prompt::key("") {
            Ok(prompt::Pressed::Key(key)) => key,
            Ok(prompt::Pressed::Stopped) => return Ok(None),
            Err(err) => return Err(util::failed(&"the terminal", err)),
        };
        match (choose(key, failure.page.is_some()), &failure.page) {
            (Choice::Support, Some(address)) => {
                show_page(address);
                println!("{}", choices_line(true));
            }
            (Choice::Report, _) => return Ok(Some(Next::Report)),
            (Choice::SignIn, _) => return Ok(Some(Next::SignIn(None))),
            (Choice::Name(letter), _) => return Ok(Some(Next::SignIn(Some(letter)))),
            _ => {}
        }
    }
}

/// Whether somebody signs in to this computer with a security key or card.
/// It is asked about everyone, not `name`'s account: a sign-in does not show
/// whether there is such an account, or how its person signs in.
fn keys_sign_in() -> bool {
    matches!(ask(&Request::SecurityKeys { name: String::new() }), Ok(Answer::Done(text)) if text == "yes")
}

/// Whether `name`'s password is empty, so that Enter alone is right.
fn has_empty_password(name: &str) -> bool {
    let read = std::fs::read_to_string(accounts::PASSWORDS).unwrap_or_default();
    accounts::passwords(&read).entries().any(|p| p.name == name && p.hash.is_empty())
}

/// What signs `name` in, asked on the terminal: their password, or the ticket
/// for a proof by their security key or card. None when the question was
/// stopped, and the reason when the key's proof was refused.
fn password_or_ticket(name: &str) -> Result<Result<Option<Vec<u8>>, String>, Fail> {
    let keys = keys_sign_in();
    let prompt = if keys { "Password, or Enter to use your security key: " } else { "Password: " };
    let Ok(password) = Input::Terminal.password(prompt) else { return Ok(Ok(None)) };
    if !keys || !password.is_empty() || has_empty_password(name) {
        return Ok(Ok(Some(password)));
    }
    let Ok(pin) = Input::Terminal.password(key_proof::PIN) else { return Ok(Ok(None)) };
    println!("{}", key_proof::TOUCH);
    let mut request = Request::KeyProof { name: name.into(), purpose: KeyUse::SignIn, pin };
    let answer = ask(&request);
    request.wipe();
    Ok(match answer? {
        Answer::Done(ticket) => Ok(Some(ticket.into_bytes())),
        Answer::Refused(why) => Err(why),
    })
}

/// The sign-in at a console: name and password until a session starts
/// and ends.
fn console() -> Result<i32, Fail> {
    if util::own_user() != 0 {
        return Err(fail("only root signs people in: consoled(8) runs login".into()));
    }
    if util::kernel_flag(authd::STARTUP_TROUBLE) && !trouble()? {
        return Ok(1);
    }
    let failure = Failure::read();
    // Whether the failure notice's choices come next: first, and again
    // after a report that did not start.
    let mut offered = failure.is_some();
    loop {
        if needs_owner()? {
            match make_owner()? {
                Some((name, password)) => match sign_in(name, password, None)? {
                    Ok(()) => return Ok(0),
                    Err(why) => println!("{why}\n"),
                },
                None => return Ok(1),
            }
            continue;
        }
        let (mut first, mut command) = (None, None);
        if let Some(failure) = failure.as_ref().filter(|_| offered) {
            match offer(failure)? {
                None => return Ok(1),
                Some(Next::SignIn(letter)) => first = letter,
                Some(Next::Report) => {
                    println!("Sign in as an administrator to report it.\n");
                    command = Some(REPORT_COMMAND);
                }
            }
        }
        let Some(name) = line_after("Name: ", first)? else { return Ok(1) };
        if name.is_empty() {
            offered = command.is_some();
            continue;
        }
        let password = match password_or_ticket(&name)? {
            Ok(Some(password)) => password,
            Ok(None) => return Ok(1),
            Err(why) => {
                println!("{}.\n", capitalized(&why));
                offered = command.is_some();
                continue;
            }
        };
        match sign_in(name, password, command)? {
            Ok(()) => return Ok(0),
            Err(why) => {
                println!("{}.\n", capitalized(&why));
                offered = command.is_some();
            }
        }
    }
}

/// Has the person choose a new password, which their account asks for
/// at this sign-in (ADR 1115): their current one, then a new one twice,
/// which authd sets as their own change. Whether it changed: not after
/// [`CHANGE_TRIES`] refusals.
fn change_password() -> Result<bool, Fail> {
    let name = crate::account::own_name()?;
    println!("The password of {name} must be changed now, before this session starts.");
    for _ in 0..CHANGE_TRIES {
        let mut input = Input::Terminal;
        let changed = input.password("Current password: ").and_then(|current| {
            let new = input.new_password(&name)?;
            ask(&Request::Passwd { name: name.clone(), current, new })
        });
        match changed {
            Ok(Answer::Done(said)) => {
                println!("The password of {name} is changed.");
                // What became of their keyring (ADR 0393).
                if !said.is_empty() {
                    println!("{said}");
                }
                println!();
                return Ok(true);
            }
            Ok(Answer::Refused(why)) => println!("{}.\n", capitalized(&why)),
            Err(why) => println!("{}.\n", capitalized(&why.message)),
        }
    }
    println!("The password of {name} is not changed, and the session ends.");
    Ok(false)
}

/// The first program of a session, as its user: the terminal, if it
/// has one, becomes the session's; with `change_password`, the person
/// chooses a new password; then the shell runs as a login shell in the
/// home, or runs `command` if there is one.
fn session(command: Option<OsString>, change_password: bool) -> Result<i32, Fail> {
    // authd made the process in a group of its own, so it can start a
    // session.
    sysapi::process::new_session().map_err(|e| util::failed(&"setsid", e))?;
    let input = Standard::Input.fd();
    if input.is_terminal() {
        terminal::take_control(input).map_err(|e| util::failed(&"the terminal", e))?;
    }
    // Only on a terminal, where authd asks for it: nothing runs first.
    if change_password && (!input.is_terminal() || !self::change_password()?) {
        return Ok(1);
    }
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty());
    let shell = shell.unwrap_or_else(|| accounts::SHELL.into());
    let base = shell.rsplit('/').next().unwrap_or("sh");
    let command = command.map(OsString::into_vec);
    if shell.contains('\0') || command.as_ref().is_some_and(|c| c.contains(&0)) {
        return Err(fail("a shell path or command with a NUL".into()));
    }
    let login_name = format!("-{base}");
    let argv: Vec<&[u8]> = match &command {
        // A command runs with the shell's -c, the shell named as it is,
        // so that it reads no login files, as with Linux's sshd.
        Some(command) => vec![base.as_bytes(), b"-c", command],
        // A login shell's name starts with a dash (sh(1)).
        None => vec![login_name.as_bytes()],
    };
    let mut program = util::program(shell.as_bytes(), argv.into_iter());
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    if std::env::set_current_dir(&home).is_err() {
        println!("No home {home}: starting in /.");
        let _ = std::env::set_current_dir("/");
        program.env("HOME", "/");
    }
    Err(util::failed(&shell, program.exec()))
}

/// The key of the person's windowd.json(5) that names the command a screen
/// session starts.
const AT_SIGN_IN: &str = "at_sign_in";

/// The person's settings file, below their home folder.
const PERSONAL_SETTINGS: &str = ".config/windowd.json";

/// The command a screen session starts when the person names none.
const DEFAULT_COMMAND: &str = "terminal";

/// The end of the session: SIGHUP or SIGTERM.
static END: Caught = Caught::new();

/// A child ended.
static CHILD: Caught = Caught::new();

/// The words of the command a screen session starts, given the text of
/// the person's windowd.json, or none if they have no file. Without the
/// key it is [`DEFAULT_COMMAND`]; an empty list is the person's wish to
/// start nothing. The key's words are read by the rules, and mistakes
/// said in the words, of windowd's `settings::at_sign_in::words`, which
/// reads the same key for a console's desktop.
fn screen_command(text: Option<&str>) -> Result<Vec<String>, String> {
    let default = vec![DEFAULT_COMMAND.to_string()];
    let Some(text) = text else { return Ok(default) };
    let root = serde_json::from_str::<serde_json::Value>(text)
        .map_err(|err| format!("not JSON: {err}"))?;
    let root = root.as_object().ok_or("not a JSON object")?;
    let Some(value) = root.get(AT_SIGN_IN) else { return Ok(default) };
    let list = value.as_array().ok_or("`at_sign_in` is not a list of a command's words")?;
    let words = list
        .iter()
        .map(|word| {
            word.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("`at_sign_in` has {word}, which is not a word of a command"))
        })
        .collect::<Result<Vec<String>, String>>()?;
    match words.first() {
        Some(program) if program.is_empty() => {
            Err("`at_sign_in` names no program: its first word is empty".to_string())
        }
        _ => Ok(words),
    }
}

/// The command the person's own windowd.json asks for, as windowd finds
/// the file; a mistake in it is said and the default stands.
fn personal_command() -> Vec<String> {
    let default = vec![DEFAULT_COMMAND.to_string()];
    let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
        return default;
    };
    let file = std::path::Path::new(&home).join(PERSONAL_SETTINGS);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            eprintln!("login: {}: {}; starting {DEFAULT_COMMAND}", file.display(), err);
            return default;
        }
    };
    screen_command(text.as_deref()).unwrap_or_else(|why| {
        eprintln!("login: {}: {why}; starting {DEFAULT_COMMAND}", file.display());
        default
    })
}

/// Starts `words` as a command in a process group of its own, so that a
/// hang-up reaches what it started too.
fn start_command(words: &[String]) -> Result<Option<Child>, String> {
    let [program, arguments @ ..] = words else { return Ok(None) };
    Command::new(program)
        .args(arguments)
        .process_group(0)
        .spawn()
        .map(Some)
        .map_err(|err| format!("{program}: {}", util::strip_os_error(&err)))
}

/// Hangs up the process group of each of `children` that still runs.
fn hang_up(children: &mut [Child]) {
    for child in children {
        if !matches!(child.try_wait(), Ok(None)) {
            continue;
        }
        // The group is the child's number, as `process_group(0)` made it.
        if let Ok(group) = sysapi::Pid::try_from(child.id()) {
            let _ = sysapi::process::kill(-group, libc::SIGHUP);
        }
    }
}

/// A command of the person's own to become, as `login --run` was asked.
struct Run {
    /// The folder it starts in, or empty for the person's home.
    folder: OsString,
    /// Whether it runs in the system's terminal.
    terminal: bool,
    /// Whether it runs through elevate(8).
    administrator: bool,
    /// The program and its arguments.
    words: Vec<String>,
}

impl Run {
    /// Goes to its folder and finds its program in `path`, a `PATH`, both as
    /// the account this process acts for: what to start, a whole path or a
    /// name of the system's first, and the name it is started by.
    ///
    /// # Errors
    ///
    /// Why it cannot, in words for the person.
    fn prepare(&self, home: &OsStr, path: &OsStr) -> Result<(PathBuf, Vec<OsString>), String> {
        let name = self.words.first().ok_or("The command names no program.")?;
        let folder = if self.folder.is_empty() { home } else { &self.folder };
        std::env::set_current_dir(folder).map_err(|err| {
            let folder = accounts::shown(&folder.to_string_lossy());
            format!("The folder {folder} cannot be opened: {}.", util::strip_os_error(&err))
        })?;
        let none = || format!("There is no program {}.", accounts::shown(name));
        let program = which::find(OsStr::new(name), path, false).into_iter().next();
        // Whole, since elevate and the terminal have folders of their own.
        let program = std::path::absolute(program.ok_or_else(none)?).map_err(|_| none())?;
        let arguments = self.words[1..].iter().map(OsString::from);
        if !self.terminal && !self.administrator {
            return Ok((program, std::iter::once(name.into()).chain(arguments).collect()));
        }
        // elevate asks on the secure screen and shows its answer where it
        // was typed, so it has a terminal too.
        let elevate = self.administrator.then(|| elevate::HELPER.into());
        let words = ["terminal", "--stay", "--"].map(OsString::from).into_iter();
        let words = words.chain(elevate).chain([program.into_os_string()]).chain(arguments);
        Ok((signin::TERMINAL.into(), words.collect()))
    }

    /// Becomes the command; why it cannot, in words for the person.
    fn start(&self) -> String {
        let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/system/commands".into());
        let (program, words) = match self.prepare(&home, &path) {
            Ok(command) => command,
            Err(why) => return why,
        };
        // It leads a session of its own, as what a shell of its own starts.
        if let Err(err) = sysapi::process::new_session() {
            return format!("The program cannot start: {}.", util::strip_os_error(&err));
        }
        let words = words.iter().map(|word| word.as_bytes());
        let err = util::program(program.as_os_str().as_bytes(), words).exec();
        let name = accounts::shown(&self.words[0]);
        format!("{name} cannot start: {}.", util::strip_os_error(&err))
    }
}

/// `login --run`: becomes the command `run`, or says why not on the pipe
/// authd gave it, which closes as the command starts.
fn run(run: &Run) -> Fail {
    // Claimed first: a descriptor claimed closes on exec.
    let says = sysapi::fd::handed_down(signin::RUN_SAYS.cast_signed());
    let why = run.start();
    if let Ok(says) = says {
        let _ = File::from(says).write_all(why.as_bytes());
    }
    fail(why)
}

/// A screen session's first process after its keeper (ADR 1121): starts
/// a POSIX session of its own, as every first program of a sign-in does,
/// starts `command`, or the person's own with none, waits for the
/// session's end and hangs it up.
fn screen(command: Option<Vec<String>>) -> Result<i32, Fail> {
    sysapi::process::new_session().map_err(|e| util::failed(&"setsid", e))?;
    let wake = Wake::on_each(&[&END, &CHILD]).map_err(|e| util::failed(&"a pipe", e))?;
    for (number, caught) in [(libc::SIGHUP, &END), (libc::SIGTERM, &END), (libc::SIGCHLD, &CHILD)] {
        signal::catch(number, caught, 0).map_err(|e| util::failed(&"a signal", e))?;
    }
    let mut children = Vec::new();
    match start_command(&command.unwrap_or_else(personal_command)) {
        Ok(child) => children.extend(child),
        Err(why) => eprintln!("login: cannot start {why}"),
    }
    while !END.is_set() {
        wake.wait(None);
        if CHILD.take() {
            // Reaps the ones that ended, so that none stays a zombie for
            // the whole session.
            children.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
        }
    }
    hang_up(&mut children);
    Ok(0)
}

/// login(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut in_session = false;
    let mut command = None;
    let mut change = false;
    let mut on_screen = false;
    let mut none = false;
    let mut given = Vec::new();
    let mut run_in = None;
    let (mut terminal, mut administrator) = (false, false);
    while let Some(arg) = args.next()? {
        match arg {
            // A screen session's command, or the one to become, which comes
            // after `--`.
            Arg::Operand(word) if on_screen || run_in.is_some() => {
                for word in std::iter::once(word).chain(args.rest()) {
                    let word = word.into_string();
                    given.push(word.map_err(|_| fail("the command's words are UTF-8".into()))?);
                }
            }
            Arg::Long(name) if name == "screen" => on_screen = true,
            Arg::Long(name) if name == "no-command" => none = true,
            Arg::Long(name) if name == "run" => run_in = Some(args.value()?),
            Arg::Long(name) if name == "terminal" => terminal = true,
            Arg::Long(name) if name == "administrator" => administrator = true,
            Arg::Long(name) if name == "session" => in_session = true,
            Arg::Long(name) if name == "command" => command = Some(args.value()?),
            Arg::Long(name) if name == "change-password" => change = true,
            other => return Err(args.unknown(&other)),
        }
    }
    if (terminal || administrator) && run_in.is_none() {
        return Err(fail("--terminal and --administrator go with --run".into()));
    }
    if let Some(folder) = run_in {
        if on_screen || in_session || command.is_some() || change || none {
            return Err(fail("--run takes no option but --terminal and --administrator".into()));
        }
        return Err(run(&Run { folder, terminal, administrator, words: given }));
    }
    if on_screen && (in_session || command.is_some() || change) {
        return Err(fail("--screen takes no other option than --no-command".into()));
    }
    if (command.is_some() || change) && !in_session {
        let what = if change { "--change-password" } else { "--command" };
        return Err(fail(format!("{what} runs only in a session (--session)")));
    }
    if none && (!on_screen || !given.is_empty()) {
        return Err(fail("--no-command goes with --screen, and no command".into()));
    }
    if on_screen {
        return screen((none || !given.is_empty()).then_some(given));
    }
    let _ = io::stdout().flush();
    if in_session { session(command, change) } else { console() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command to become, of `words` in `folder`.
    fn run(folder: &str, words: &[&str]) -> Run {
        let words = words.iter().map(|&word| word.into()).collect();
        Run { folder: folder.into(), terminal: false, administrator: false, words }
    }

    #[test]
    fn a_command_of_the_person_s_is_found_as_a_shell_finds_it_and_else_refused_in_words() {
        use std::os::unix::fs::PermissionsExt;
        // One test holds every step, since the working folder is the
        // process's.
        let place = std::env::temp_dir().join(format!("login-run-{}", std::process::id()));
        let place = place.to_str().unwrap();
        let bin = format!("{place}/bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (file, mode) in [("bin/count", 0o755), ("bin/notes", 0o644), ("here.sh", 0o755)] {
            let file = format!("{place}/{file}");
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let path = OsString::from(format!("/nowhere:{bin}"));
        let prepare = |run: &Run| {
            let (program, words) = run.prepare(OsStr::new(place), &path)?;
            let words: Vec<_> = words.iter().map(|word| word.to_str().unwrap()).collect();
            Ok::<_, String>(format!("{}: {}", program.display(), words.join("|")))
        };
        assert_eq!(
            prepare(&run("", &["count", "a b"])).unwrap(),
            format!("{bin}/count: count|a b")
        );
        let here = run(place, &["./here.sh"]);
        assert_eq!(prepare(&here).unwrap(), format!("{place}/here.sh: ./here.sh"));
        let missing = "There is no program notes.";
        assert_eq!(prepare(&run("", &["notes"])).unwrap_err(), missing);
        let folder = prepare(&run(&format!("{place}/none"), &["count"])).unwrap_err();
        let start = format!("The folder {place}/none cannot be opened: ");
        assert!(folder.starts_with(&start), "{folder}");
        // In the terminal the program is a whole path, so that no word of
        // the command is read as an option of what starts it.
        let kept = Run { terminal: true, ..run("", &["count", "--stay"]) };
        let terminal = "/system/commands/terminal: terminal|--stay|--";
        assert_eq!(prepare(&kept).unwrap(), format!("{terminal}|{bin}/count|--stay"));
        let elevated = Run { administrator: true, ..run("", &["count"]) };
        let elevate = "/system/commands/elevate";
        assert_eq!(prepare(&elevated).unwrap(), format!("{terminal}|{elevate}|{bin}/count"));
        std::env::set_current_dir("/").unwrap();
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn enter_signs_in_and_r_reports() {
        for page in [true, false] {
            assert_eq!(choose(b'\n', page), Choice::SignIn);
            assert_eq!(choose(b'\r', page), Choice::SignIn);
            assert_eq!(choose(b'r', page), Choice::Report);
            assert_eq!(choose(b'R', page), Choice::Report);
        }
    }

    #[test]
    fn q_shows_the_page_only_when_the_notice_has_one() {
        assert_eq!(choose(b'q', true), Choice::Support);
        assert_eq!(choose(b'Q', true), Choice::Support);
        // Without a page, Q is a name's first letter, as for quincy.
        assert_eq!(choose(b'q', false), Choice::Name('q'));
        assert_eq!(choose(b'Q', false), Choice::Name('Q'));
    }

    #[test]
    fn any_other_visible_key_starts_the_name() {
        for &key in b"aZ0_.~!" {
            assert_eq!(choose(key, true), Choice::Name(char::from(key)));
        }
    }

    #[test]
    fn keys_that_no_name_starts_with_are_ignored() {
        // A space, Escape and the arrow keys' first byte, Backspace, Tab,
        // Ctrl+D, a delete and a byte of a longer character.
        for key in [b' ', 0x1b, 0x08, b'\t', 0x04, 0x7f, 0xc3, 0x00] {
            assert_eq!(choose(key, true), Choice::Ignore, "{key:#x}");
        }
    }

    #[test]
    fn the_choices_name_the_keys_that_work() {
        assert_eq!(
            choices_line(true),
            "Press R to report this failure, Q for its support page as a QR code, or Enter to sign in."
        );
        assert_eq!(choices_line(false), "Press R to report this failure, or Enter to sign in.");
    }

    #[test]
    fn a_screen_starts_the_terminal_unless_the_person_says_otherwise() {
        let terminal = vec!["terminal".to_string()];
        assert_eq!(screen_command(None), Ok(terminal.clone()));
        assert_eq!(screen_command(Some("{}")), Ok(terminal.clone()));
        assert_eq!(screen_command(Some(r#"{"look":{}}"#)), Ok(terminal));
        let editor = r#"{"at_sign_in": ["/users/ada/apps/editor", "notes.txt"]}"#;
        assert_eq!(
            screen_command(Some(editor)),
            Ok(vec!["/users/ada/apps/editor".to_string(), "notes.txt".to_string()])
        );
        assert_eq!(screen_command(Some(r#"{"at_sign_in": []}"#)), Ok(Vec::new()));
    }

    #[test]
    fn a_mistake_in_the_settings_is_told() {
        for text in ["{", "[]", r#"{"at_sign_in": "terminal"}"#, r#"{"at_sign_in": [1]}"#] {
            assert!(screen_command(Some(text)).is_err(), "{text}");
        }
        let empty = screen_command(Some(r#"{"at_sign_in": [""]}"#)).unwrap_err();
        assert!(empty.contains("first word is empty"), "{empty}");
    }

    #[test]
    fn an_empty_command_starts_nothing() {
        assert!(start_command(&[]).unwrap().is_none());
        let why = start_command(&["/no/such/program".to_string()]).unwrap_err();
        assert!(why.starts_with("/no/such/program: "), "{why}");
    }

    const NOTICE: &str = "This start of Dukovo 0.16.0 failed its health check, and goes on.\n\
        The service web did not become healthy.\n\
        More: changes --failed, and log -b -1 for the failed start's log.\n\
        Help: https://dukovo.org/support/0.16.0/errors/NET-132.html\n";

    #[test]
    fn the_support_page_is_the_address_in_the_notice() {
        assert_eq!(
            support_page(NOTICE).as_deref(),
            Some("https://dukovo.org/support/0.16.0/errors/NET-132.html")
        );
        assert_eq!(support_page("The start failed.\nMore: changes --failed\n"), None);
        assert_eq!(support_page("See https://example.org/support/x"), None);
        assert_eq!(support_page(""), None);
    }

    #[test]
    fn the_page_is_a_code_over_its_address_where_there_is_room() {
        let address = "https://dukovo.org/support/0.16.0/errors/NET-132.html";
        let lines = page_lines(address, 80, 25);
        assert_eq!(lines.last().map(String::as_str), Some(address));
        let code = &lines[..lines.len() - 2];
        // A code of 33 modules with a quiet zone of four: 41 columns, and
        // 21 lines of two modules.
        assert_eq!((code.len(), code[0].chars().count()), (21, 41));
        assert_eq!(lines[lines.len() - 2], "");
        assert!(code.iter().all(|line| line.chars().all(|c| " ▀▄█".contains(c))));
    }

    #[test]
    fn a_narrow_or_low_terminal_gets_the_address_only() {
        let address = "https://dukovo.org/support/0.16.0/errors/NET-132.html";
        assert_eq!(page_lines(address, 36, 40), [address]);
        // Rows enough for the code with its narrow quiet zone, 19, and the
        // four lines under it: 23.
        assert_eq!(page_lines(address, 80, 22), [address]);
        let narrow_quiet = page_lines(address, 80, 23);
        assert_eq!((narrow_quiet.len(), narrow_quiet[0].chars().count()), (19 + 2, 37));
    }
}
