// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! notifyd(8): the notifications service (ADR 1205).
//!
//! A program sends a notification to notifyd's socket as a line of JSON
//! (the crate `notifications`). notifyd puts on it who sent it, as the
//! kernel and bundled(8) say, keeps it for each account it is for, says by
//! that account's settings whether it shows as a banner, and gives it to
//! the desktops and to the programs that follow. What a person answers goes
//! back to the program that sent it.
//!
//! A notification may hold private text, so a program is sent its own
//! account's and the system's alone, and root's programs every one
//! (ADR 1210). One that root addresses to some accounts goes to them and
//! to root, as authd(8) does with what tells that an account is managed
//! (ADR 1110). An app in a sandbox reaches a socket of its own, which
//! takes notifications and answers, and gives none to read.
//!
//! [`serve`] has the connections and the loop, and [`cli`] the two
//! commands. All else is plain data that is given the time: [`accounts`]
//! what happens to a notification for all it is for, [`store`] what one
//! account has, with its files, [`quiet`] do not disturb, [`times`] those
//! that wait for a time, and [`senders`] who sends.

mod accounts;
mod cli;
mod quiet;
mod senders;
mod serve;
mod store;
mod times;

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ::notifications::{APPS_SOCKET, ROOT, Request, SOCKET, Send, Told};
use jiff::tz::TimeZone;
use sysapi::signal::{self, Caught};

#[cfg_attr(not(target_os = "radix"), allow(unused_imports))]
pub use ::notifications::APPS_FOLDER;
pub use ::notifications::{BURST, Urgency, WINDOW, clean};
pub use cli::{notifications, notify_send};

use self::accounts::Accounts;
use self::serve::{Door, Notifyd};
use crate::args::Args;
use crate::logd;
use crate::timerd::next::load_zone;
use crate::util::{self, Fail, fail};

/// Where a sandbox has [`APPS_FOLDER`]: a path in the view, which only
/// Dukovo's sandbox builds.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const APPS_AT: &str = "system/live/notify";

/// The folder of what each account keeps, by its number.
const STATE: &str = "/system/state/notifyd";

/// The folder of the pictures of accounts that keep nothing on the disk.
const PICTURES: &str = "/system/live/notify/pictures";

/// How long after an account's last desktop went its session counts as
/// over: a desktop that ended by a fault is there again by then.
const SESSION_OVER: Duration = Duration::from_secs(60);

/// How long a program waits for notifyd's answer to a request.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// Set by SIGTERM: notifyd ends.
static STOP: Caught = Caught::new();

/// The time, by both clocks.
#[derive(Clone, Copy, Debug)]
struct Clock {
    /// By the one that nobody sets.
    now: Instant,
    /// Since 1970.
    since_1970: Duration,
}

impl Clock {
    /// The time now.
    fn read() -> Clock {
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Clock { now: Instant::now(), since_1970 }
    }

    /// The seconds since 1970, UTC.
    fn seconds(&self) -> i64 {
        i64::try_from(self.since_1970.as_secs()).unwrap_or(i64::MAX)
    }

    /// It as RFC 3339 in UTC.
    fn rfc3339(&self) -> String {
        logd::rfc3339(u64::try_from(self.since_1970.as_nanos()).unwrap_or(u64::MAX))
    }
}

/// `seconds` since 1970 as RFC 3339 in UTC.
fn rfc3339(seconds: i64) -> String {
    logd::rfc3339(u64::try_from(seconds).unwrap_or(0).saturating_mul(1_000_000_000))
}

/// Listens at `socket`, which every program may connect to, whoever runs
/// it: the limiter keeps any one from flooding.
fn listen(socket: &str) -> Result<UnixListener, Fail> {
    let path = Path::new(socket);
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder).map_err(|e| util::failed(&folder.display(), e))?;
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(|e| util::failed(&socket, e))?;
    for (path, mode) in [(folder, 0o755), (path, 0o666)] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|e| util::failed(&path.display(), e))?;
    }
    listener.set_nonblocking(true).map_err(|e| util::failed(&socket, e))?;
    Ok(listener)
}

/// Whether there is an account `number`, as far as anyone can tell: where
/// not even root's is found, the list of the accounts did not read.
fn exists(number: u32) -> bool {
    let is_none = |number| matches!(sysapi::users::user_by_id(number), Ok(None));
    !is_none(number) || is_none(ROOT)
}

/// notifyd(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    // A reader that goes away must not end notifyd: the write to it fails
    // instead.
    let _ = signal::ignore(libc::SIGPIPE);
    let _ = signal::catch(libc::SIGTERM, &STOP, 0);
    let clock = Clock::read();
    let zone = load_zone(None).unwrap_or_else(|why| {
        eprintln!("<4>notifyd: times are UTC for now: {why}");
        TimeZone::UTC
    });
    let accounts = Accounts::open(Path::new(STATE), Path::new(PICTURES), exists, clock, zone)
        .map_err(|e| util::failed(&STATE, e))?;
    let doors = vec![
        Door { listener: listen(SOCKET)?, apps: false },
        Door { listener: listen(APPS_SOCKET)?, apps: true },
    ];
    // What tells an app in a sandbox, and the window server of an account's
    // desktop, from a program that only has its name.
    for Door { listener, .. } in &doors {
        if let Err(why) = sysapi::lineage::keep(listener) {
            eprintln!("<4>notifyd: apps and desktops go by their processes' names: {why}");
        }
    }
    eprintln!("notifyd: taking notifications at {SOCKET}");
    Notifyd::new(doors, accounts, clock).run().map_err(|e| util::failed(&"notifyd", e))?;
    for socket in [SOCKET, APPS_SOCKET] {
        let _ = std::fs::remove_file(socket);
    }
    Ok(0)
}

/// Sends a notification from `app`, with `title` and `body`, as
/// notify-send(1) does.
///
/// # Errors
///
/// If notifyd is not running, or does not take it.
pub fn send(app: &str, title: &str, body: &str, urgency: Urgency) -> Result<(), Fail> {
    send_to(app, title, body, urgency, &[])
}

/// As [`send`], to the accounts numbered `to` and root alone when there
/// are some, which is root's to ask.
pub fn send_to(
    app: &str,
    title: &str,
    body: &str,
    urgency: Urgency,
    to: &[u32],
) -> Result<(), Fail> {
    let send = Send {
        to: to.to_vec(),
        title: title.into(),
        body: body.into(),
        app: Some(app.into()),
        urgency: Some(urgency),
        ..Send::default()
    };
    send_notice(send)
}

/// Sends the notification `send`, with what [`send_to`] has no words for:
/// a key, buttons.
///
/// # Errors
///
/// If notifyd is not running, or does not take it.
pub fn send_notice(send: Send) -> Result<(), Fail> {
    match ask(&Request::Send(Box::new(send)))? {
        Told::Id(_) => Ok(()),
        _ => Err(fail("notifyd did not take the notification".into())),
    }
}

/// Takes back this program's notification of `key`, if one stands.
///
/// # Errors
///
/// If notifyd is not running, or does not take it.
pub fn withdraw(key: &str) -> Result<(), Fail> {
    ask(&Request::Withdraw { key: key.into() }).map(drop)
}

/// Has notifyd forget all it keeps for `account`, which is no more, or
/// whose guest left.
///
/// # Errors
///
/// If notifyd is not running, or could not.
pub fn forget(account: u32) -> Result<(), Fail> {
    ask(&Request::Forget { account }).map(drop)
}

/// notifyd's answer to `request`, on a connection of its own.
fn ask(request: &Request) -> Result<Told, Fail> {
    let mut client = connect()?;
    client.ask(request, &[]).map_err(|e| util::failed(&SOCKET, e))?;
    match client.read(Some(ANSWER_TIME)).map_err(|e| util::failed(&SOCKET, e))? {
        Some(heard) => match heard.told {
            Told::Error(why) => Err(fail(why)),
            told => Ok(told),
        },
        None => Err(fail("notifyd does not answer".into())),
    }
}

/// A connection to notifyd.
fn connect() -> Result<::notifications::Client, Fail> {
    ::notifications::Client::connect().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            fail(format!("notifyd is not running ({SOCKET}: {})", util::strip_os_error(&e)))
        }
        _ => util::failed(&SOCKET, e),
    })
}

/// What the tests of the modules have in common.
#[cfg(test)]
mod testing {
    use std::path::PathBuf;
    use std::sync::LazyLock;

    use super::times::tests::utc;
    use super::*;

    /// The time `text` in UTC, by both clocks.
    pub fn clock(text: &str) -> Clock {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        let since = |text| Duration::from_secs(u64::try_from(utc(text)).unwrap());
        let since_1970 = since(text);
        Clock { now: *START + (since_1970 - since("2026-01-01T00:00")), since_1970 }
    }

    /// `seconds` after `clock`.
    pub fn after(clock: Clock, seconds: u64) -> Clock {
        let time = Duration::from_secs(seconds);
        Clock { now: clock.now + time, since_1970: clock.since_1970 + time }
    }

    /// A folder of a test's own, which goes with it.
    pub struct Scratch(pub PathBuf);

    impl Scratch {
        /// An empty one for the test `name`.
        pub fn new(name: &str) -> Scratch {
            let name = format!("notifyd-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            store::remove_folder(&folder);
            store::make_private(&folder).unwrap();
            Scratch(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            store::remove_folder(&self.0);
        }
    }

    /// The bytes of a picture, `size` of them.
    pub fn png(size: usize) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(size, 7);
        bytes
    }
}
