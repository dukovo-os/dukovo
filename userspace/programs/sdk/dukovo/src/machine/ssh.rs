// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SSH to a machine, on a small runtime of its own, so that what calls it
//! waits as for any other work.
//!
//! A person's computer is signed in to as they do it with `ssh`: their
//! agent, then the keys of `~/.ssh`, then a password, and the host's key
//! checked against `~/.ssh/known_hosts`. A test machine is signed in to
//! with a key of its own, and keeps the host key it had first.

use std::borrow::Cow;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use app_build::{Context, Error, Result};
use russh::client::{self, AuthResult, Handle};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::ssh_key::{Algorithm, HashAlg, PublicKey};
use russh::keys::{Error as KeyError, PrivateKey, PrivateKeyWithHashAlg, load_secret_key};
use russh::{ChannelMsg, ChannelStream, Sig};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::machine::sftp::Sftp;
use crate::machine::{Stop, Stream, quoted};

/// How long a server may take to answer a connection.
pub const ANSWER_TIME: Duration = Duration::from_secs(15);
/// How long a command that is told to end may take before its channel is
/// closed: `bundle develop` gives an app six seconds, and says after them
/// how it ended and what it was refused.
const STOP_TIME: Duration = Duration::from_secs(10);
/// What the shell of a machine runs a command by that Ctrl+C here is to end.
/// Dukovo's sshd(8) hands on no signal, and few programs end with their
/// input. So the command gets the null device to read, and TERM once the
/// channel's input ends, as it also does when the connection is lost.
const UNTIL_INPUT_ENDS: &str = "\
exec 3<&0
\"$@\" </dev/null 3<&- &
command=$!
{ read -r _ <&3; kill $command; } >/dev/null 2>&1 &
watch=$!
wait $command
code=$?
kill $watch 2>/dev/null
exit $code";
/// The most a command that `dukovo` runs for itself may write.
const OUTPUT_MAX: usize = 64 * 1024;
/// The most keys of an agent that are offered: servers give up after six
/// refusals as a rule.
const AGENT_KEYS_MAX: usize = 16;
/// How often a passphrase or password is asked before giving up, as `ssh`
/// does.
const TRIES: usize = 3;
/// Windows' own agent's pipe.
#[cfg(windows)]
const AGENT_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

/// Who to sign in as, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The account there.
    pub user: String,
    /// The computer's name or address.
    pub host: String,
    /// SSH's port there.
    pub port: u16,
}

impl Target {
    /// What `text` names: `USER@HOST`, `USER@HOST:PORT` or
    /// `USER@[IPV6]:PORT`.
    ///
    /// # Errors
    ///
    /// If it is none of them.
    pub fn parse(text: &str) -> Result<Target> {
        let wrong = || {
            Error::new(format!("`{text}` is no address of a computer"))
                .hint("An address is USER@HOST or USER@HOST:PORT, as for `ssh`.")
        };
        let (user, rest) = text.rsplit_once('@').ok_or_else(wrong)?;
        let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
            let (host, after) = inner.split_once(']').ok_or_else(wrong)?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(wrong()),
            };
            (host, port)
        } else {
            match rest.split_once(':') {
                Some((host, port)) if !port.contains(':') => (host, Some(port)),
                // An IPv6 address without brackets.
                Some(_) => (rest, None),
                None => (rest, None),
            }
        };
        let port = match port {
            Some(port) => port.parse().ok().filter(|port| *port > 0).ok_or_else(wrong)?,
            None => 22,
        };
        let odd = |c: char| c.is_control() || c.is_whitespace();
        let (user_is_odd, host_is_odd) =
            (user.chars().any(odd), host.chars().any(|c| odd(c) || c == '@' || c == '/'));
        if user.is_empty() || host.is_empty() || user.len() > 64 || host.len() > 253 {
            return Err(wrong());
        }
        if user_is_odd || host_is_odd || user.starts_with('-') || host.starts_with('-') {
            return Err(wrong());
        }
        Ok(Target { user: user.to_string(), host: host.to_string(), port })
    }

    /// `USER@HOST`, with the port where it is not SSH's own.
    #[must_use]
    pub fn address(&self) -> String {
        let host =
            if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match self.port {
            22 => format!("{}@{host}", self.user),
            port => format!("{}@{host}:{port}", self.user),
        }
    }
}

/// What a person signs in with, in the order it is tried.
#[derive(Clone, Debug, Default)]
pub struct Login {
    /// Where the agent listens: a socket, on Windows a pipe.
    pub agent: Option<OsString>,
    /// Files of private keys.
    pub keys: Vec<PathBuf>,
    /// Ask for a password at last.
    pub password: bool,
}

impl Login {
    /// The person's own, as `ssh` has it.
    #[must_use]
    pub fn own() -> Login {
        let agent = std::env::var_os("SSH_AUTH_SOCK").filter(|value| !value.is_empty());
        #[cfg(windows)]
        let agent = agent.or_else(|| Some(AGENT_PIPE.into()));
        let keys = std::env::home_dir().map_or_else(Vec::new, |home| {
            let folder = home.join(".ssh");
            ["id_ed25519", "id_ecdsa", "id_rsa"].iter().map(|name| folder.join(name)).collect()
        });
        Login { agent, keys, password: true }
    }

    /// The key in the file `path` alone.
    #[must_use]
    pub fn key(path: PathBuf) -> Login {
        Login { agent: None, keys: vec![path], password: false }
    }
}

/// How the key a server shows is known to be its own.
#[derive(Clone, Debug)]
pub enum HostKey {
    /// As `ssh` knows it: by the file of known hosts, and a person is asked
    /// about a host that is not in it.
    Known(PathBuf),
    /// A test machine's: the one it showed first is kept in the file.
    Kept(PathBuf),
}

/// What a person is asked while signing in.
pub trait Ask {
    /// Whether the host `who`, not met before, is to be trusted with the key
    /// of `fingerprint`.
    fn trust(&self, who: &str, algorithm: &str, fingerprint: &str) -> bool;

    /// The passphrase of the key in `file`, or none to leave it.
    fn passphrase(&self, file: &Path) -> Option<String>;

    /// The password of `who`, or none to give up.
    fn password(&self, who: &str) -> Option<String>;
}

/// Why no connection was made.
#[derive(Debug)]
pub struct Unreached {
    /// What to say.
    pub error: Error,
    /// Nothing answered as an SSH server: it may not have started yet.
    pub silent: bool,
}

impl From<Unreached> for Error {
    fn from(unreached: Unreached) -> Self {
        unreached.error
    }
}

impl From<Error> for Unreached {
    fn from(error: Error) -> Self {
        Unreached { error, silent: false }
    }
}

/// Keeps the key the server shows, which is checked before anything is
/// sent that a stranger must not have.
struct Offered(Arc<Mutex<Option<PublicKey>>>);

impl client::Handler for Offered {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(key.public_key());
        Ok(true)
    }
}

/// What a command that ran to its end wrote.
#[derive(Debug, Default)]
pub struct Output {
    /// Its exit code.
    pub code: i32,
    /// Its standard output.
    pub out: Vec<u8>,
    /// Its standard error.
    pub err: Vec<u8>,
}

/// SFTP over a channel of a connection.
pub type Files = Sftp<ChannelStream<client::Msg>>;

/// A connection to a machine, signed in.
pub struct Client {
    /// Its thread answers the server's questions whether the connection
    /// still stands, also while nothing is asked of it, as during a long
    /// build.
    runtime: Runtime,
    handle: Handle<Offered>,
    /// What the machine is called in errors.
    name: String,
    /// Whether the last command was told to end.
    stopped: AtomicBool,
}

impl Client {
    /// Connects to `target`, checks its key and signs in.
    ///
    /// # Errors
    ///
    /// If it cannot be reached, its key is not the one it is known by, or it
    /// does not let the person in.
    pub fn connect(
        target: &Target,
        login: &Login,
        host_key: &HostKey,
        ask: &dyn Ask,
        answer_time: Duration,
    ) -> Result<Client, Unreached> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .context(|| "starting the SSH connection".to_string())?;
        let offered = Arc::new(Mutex::new(None));
        let handler = Offered(Arc::clone(&offered));
        let config = Arc::new(client::Config {
            keepalive_interval: Some(Duration::from_secs(15)),
            keepalive_max: 3,
            preferred: preferred(target, host_key),
            ..client::Config::default()
        });
        let handle = runtime.block_on(async {
            let connecting = client::connect(config, (target.host.as_str(), target.port), handler);
            tokio::time::timeout(answer_time, connecting).await
        });
        let mut handle = match handle {
            Ok(Ok(handle)) => handle,
            Ok(Err(why)) => return Err(unreached(target, &why)),
            Err(_) => {
                let error = Error::new(format!("cannot reach {}: nothing answers", target.host));
                return Err(Unreached { error, silent: true });
            }
        };
        let key = offered.lock().unwrap_or_else(PoisonError::into_inner).take();
        let key = key.ok_or_else(|| Error::new("the server showed no key"))?;
        check_host_key(target, host_key, &key, ask)?;
        runtime.block_on(sign_in(&mut handle, target, login, ask))?;
        // The port a test machine is behind says nothing to a person.
        let name = match host_key {
            HostKey::Known(_) => target.address(),
            HostKey::Kept(_) => "the test machine".to_string(),
        };
        Ok(Client { runtime, handle, name, stopped: AtomicBool::new(false) })
    }

    /// Runs `future` on the connection's runtime.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// A channel of its own, for a command or a subsystem.
    ///
    /// # Errors
    ///
    /// If the connection is gone.
    pub async fn channel(&self) -> Result<russh::Channel<client::Msg>> {
        self.handle.channel_open_session().await.context(|| self.lost())
    }

    /// What is said when the connection is gone.
    #[must_use]
    pub fn lost(&self) -> String {
        format!("the connection to {} was lost", self.name)
    }

    /// Does `work` with the server's SFTP, on a channel of its own.
    ///
    /// # Errors
    ///
    /// If the server has no SFTP, the connection is gone, or `work` fails.
    pub fn with_sftp<T>(&self, work: impl AsyncFnOnce(&mut Files) -> Result<T>) -> Result<T> {
        // The channel is closed as it is dropped, which takes the runtime.
        self.block_on(async {
            let channel = self.channel().await?;
            channel.request_subsystem(true, "sftp").await.context(|| self.lost())?;
            let mut sftp = Sftp::start(channel.into_stream())
                .await
                .context(|| format!("starting SFTP on {}", self.name))?;
            work(&mut sftp).await
        })
    }

    /// Runs `words` there, gives it `input` and waits at most `limit` for it
    /// to end.
    ///
    /// # Errors
    ///
    /// If it cannot be run, does not end, or writes more than a command of
    /// `dukovo`'s own does.
    pub fn capture(&self, words: &[String], input: &[u8], limit: Duration) -> Result<Output> {
        let what = || format!("running `{}` on {}", words.join(" "), self.name);
        let ran = async {
            let mut channel = self.channel().await?;
            channel.exec(true, quoted(words)).await.context(what)?;
            if !input.is_empty() {
                channel.data_bytes(input.to_vec()).await.context(what)?;
            }
            channel.eof().await.context(what)?;
            let mut output = Output::default();
            let mut code = None;
            while let Some(message) = channel.wait().await {
                match message {
                    ChannelMsg::Data { data } => output.out.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, ext: 1 } => {
                        output.err.extend_from_slice(&data);
                    }
                    ChannelMsg::ExitStatus { exit_status } => code = Some(status(exit_status)),
                    ChannelMsg::ExitSignal { signal_name, .. } => code = Some(killed(&signal_name)),
                    ChannelMsg::Failure => {
                        return Err(Error::new(format!("{}: it was refused", what())));
                    }
                    ChannelMsg::Close => break,
                    _ => {}
                }
                if output.out.len() > OUTPUT_MAX || output.err.len() > OUTPUT_MAX {
                    return Err(Error::new(format!("{}: it writes too much", what())));
                }
            }
            output.code = code.ok_or_else(|| Error::new(self.lost()))?;
            Ok(output)
        };
        self.block_on(async {
            tokio::time::timeout(limit, ran).await.unwrap_or_else(|_| {
                Err(Error::new(format!("{}: no end after {} s", what(), limit.as_secs())))
            })
        })
    }

    /// Runs `words` there and gives its exit code, with `hear` given what it
    /// writes. Each `()` that `stop` receives asks for its end: the first
    /// ends the channel's input, which sends the command TERM there, the
    /// second, or [`STOP_TIME`], closes the channel.
    ///
    /// # Errors
    ///
    /// If it cannot be started, or the connection is lost.
    pub fn run_until(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        self.stopped.store(false, Ordering::Relaxed);
        self.block_on(async {
            let mut channel = self.channel().await?;
            channel.exec(true, until_input_ends(words)).await.context(|| self.lost())?;
            let mut code = None;
            let mut told = None;
            loop {
                let by = told.unwrap_or_else(tokio::time::Instant::now) + STOP_TIME;
                tokio::select! {
                    message = channel.wait() => match message {
                        None | Some(ChannelMsg::Close) => break,
                        Some(ChannelMsg::Data { data }) => hear(Stream::Out, &data),
                        Some(ChannelMsg::ExtendedData { data, ext: 1 }) => hear(Stream::Err, &data),
                        Some(ChannelMsg::ExitStatus { exit_status }) => {
                            code = Some(status(exit_status));
                        }
                        Some(ChannelMsg::ExitSignal { signal_name, .. }) => {
                            code = Some(killed(&signal_name));
                        }
                        Some(ChannelMsg::Failure) => {
                            return Err(Error::new(format!(
                                "{} does not run `{}`",
                                self.name,
                                words.join(" ")
                            )));
                        }
                        Some(_) => {}
                    },
                    Some(()) = stop.recv() => {
                        if told.is_some() {
                            break;
                        }
                        self.stopped.store(true, Ordering::Relaxed);
                        told = Some(tokio::time::Instant::now());
                        // A channel that is gone ends the loop by itself.
                        let _ = channel.eof().await;
                    }
                    () = tokio::time::sleep_until(by), if told.is_some() => break,
                }
            }
            if told.is_some() {
                // Whether the server still hears it does not matter.
                let _ = channel.close().await;
                // Nothing is sent once this returns, so the server's answer
                // to a ping is waited for, which follows what went before.
                let _ = tokio::time::timeout(STOP_TIME, self.handle.send_ping()).await;
                return Ok(code.unwrap_or_else(|| killed(&Sig::TERM)));
            }
            code.ok_or_else(|| Error::new(self.lost()))
        })
    }

    /// Whether the last [`Client::run_until`] was told to end.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// The line that runs `words` until its input ends ([`UNTIL_INPUT_ENDS`]).
pub(super) fn until_input_ends(words: &[String]) -> String {
    let shell = ["sh", "-c", UNTIL_INPUT_ENDS, "sh"].map(String::from);
    quoted(&[&shell, words].concat())
}

/// The receiver of the command that runs now, for Ctrl+C.
static STOPPING: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);
/// The thread that hears Ctrl+C, started once.
static HEARING: OnceLock<()> = OnceLock::new();

/// What asks `dukovo` to end: Ctrl+C, and where there are signals, SIGTERM
/// and SIGHUP, which comes as the terminal closes. Programs that it runs in
/// process groups of their own hear none of them.
struct AsksToEnd {
    #[cfg(unix)]
    signals: [(i32, tokio::signal::unix::Signal); 3],
}

impl AsksToEnd {
    #[cfg(unix)]
    fn hear() -> std::io::Result<AsksToEnd> {
        use tokio::signal::unix::{SignalKind, signal};
        let heard = |kind: SignalKind| signal(kind).map(|signal| (kind.as_raw_value(), signal));
        let signals = [
            heard(SignalKind::interrupt())?,
            heard(SignalKind::terminate())?,
            heard(SignalKind::hangup())?,
        ];
        Ok(AsksToEnd { signals })
    }

    #[cfg(not(unix))]
    fn hear() -> std::io::Result<AsksToEnd> {
        Ok(AsksToEnd {})
    }

    /// Waits for the next, and gives its signal's number. None when no more
    /// can come.
    #[cfg(unix)]
    async fn next(&mut self) -> Option<i32> {
        let [(first, interrupts), (second, terminates), (third, hangs_up)] = &mut self.signals;
        tokio::select! {
            heard = interrupts.recv() => heard.map(|()| *first),
            heard = terminates.recv() => heard.map(|()| *second),
            heard = hangs_up.recv() => heard.map(|()| *third),
        }
    }

    #[cfg(not(unix))]
    async fn next(&mut self) -> Option<i32> {
        tokio::signal::ctrl_c().await.ok().map(|()| 2)
    }
}

/// Hears Ctrl+C from here on, SIGTERM and SIGHUP: what it gives receives one
/// `()` for each while it is kept. Once it is dropped, each ends `dukovo`, as
/// it does before the first call.
pub fn ctrl_c() -> Stop {
    let (sender, receiver) = mpsc::channel(2);
    *STOPPING.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    HEARING.get_or_init(|| {
        std::thread::spawn(|| {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build()
            else {
                return;
            };
            runtime.block_on(async {
                let Ok(mut asks) = AsksToEnd::hear() else { return };
                while let Some(signal) = asks.next().await {
                    let running = STOPPING.lock().unwrap_or_else(PoisonError::into_inner);
                    let heard = running.as_ref().is_some_and(|sender| {
                        !matches!(sender.try_send(()), Err(mpsc::error::TrySendError::Closed(())))
                    });
                    if !heard {
                        // As a shell says it.
                        std::process::exit(128 + signal);
                    }
                }
            });
        });
    });
    receiver
}

/// The exit code a server sends.
pub(super) fn status(exit_status: u32) -> i32 {
    i32::try_from(exit_status).unwrap_or(255)
}

/// The exit code of a command that a signal ended, as a shell says it.
pub(super) fn killed(signal: &Sig) -> i32 {
    128 + match signal {
        Sig::HUP => 1,
        Sig::INT => 2,
        Sig::QUIT => 3,
        Sig::ABRT => 6,
        Sig::KILL => 9,
        Sig::SEGV => 11,
        Sig::PIPE => 13,
        Sig::TERM => 15,
        _ => 0,
    }
}

/// The algorithms offered for the host's key: those the host is known by
/// first, so that it shows a key that can be checked. RSA is left out, which
/// this build of russh cannot verify.
fn preferred(target: &Target, host_key: &HostKey) -> russh::Preferred {
    let mut preferred = russh::Preferred::default();
    let known = match host_key {
        HostKey::Known(file) => {
            known_host_keys_path(&target.host, target.port, file).unwrap_or_default()
        }
        HostKey::Kept(_) => Vec::new(),
    };
    let mut offered: Vec<Algorithm> = known.iter().map(|(_, key)| key.algorithm()).collect();
    offered.extend(preferred.key.iter().cloned());
    let mut seen = Vec::new();
    offered.retain(|algorithm| {
        let take = !matches!(algorithm, Algorithm::Rsa { .. }) && !seen.contains(algorithm);
        seen.push(algorithm.clone());
        take
    });
    preferred.key = Cow::Owned(offered);
    preferred
}

/// Why `target` did not give a connection.
fn unreached(target: &Target, why: &russh::Error) -> Unreached {
    use std::io::ErrorKind;
    let host = &target.host;
    if let russh::Error::IO(err) = why
        && err.kind() == ErrorKind::ConnectionRefused
    {
        let error = Error::new(format!("{host} does not listen for SSH on port {}", target.port))
            .hint("sshd is off there: an administrator types `sudo service sshd enable` there.");
        return Unreached { error, silent: true };
    }
    Unreached { error: Error::new(format!("cannot reach {host}: {why}")), silent: true }
}

/// Checks that the key the server shows is the one `target` is known by.
fn check_host_key(
    target: &Target,
    host_key: &HostKey,
    key: &PublicKey,
    ask: &dyn Ask,
) -> Result<()> {
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
    let file = match host_key {
        HostKey::Kept(file) => return check_kept(file, key),
        HostKey::Known(file) => file,
    };
    let known = known_host_keys_path(&target.host, target.port, file)
        .context(|| format!("reading {}", file.display()))?;
    if is_revoked(file, key) {
        return Err(Error::new(format!("the key of {} is revoked", target.host))
            .hint(format!("A line of {} that begins with @revoked says so.", file.display())));
    }
    // Any of its lines will do, as for `ssh`.
    if known.iter().any(|(_, kept)| kept.key_data() == key.key_data()) {
        return Ok(());
    }
    if !known.is_empty() {
        let who = match target.port {
            22 => target.host.clone(),
            port => format!("\"[{}]:{port}\"", target.host),
        };
        return Err(Error::new(format!(
            "the key of {} has changed: it is now {fingerprint}",
            target.host
        ))
        .hint(format!(
            "Somebody may be between you and it. If it was set up anew, `ssh-keygen -R {who}` \
             forgets its old key."
        )));
    }
    if !ask.trust(&target.host, key.algorithm().as_str(), &fingerprint) {
        return Err(Error::new(format!("{} is not trusted", target.host)).hint(format!(
            "Its key is {fingerprint}. `ssh {}` asks about it once.",
            target.address()
        )));
    }
    let writing = || format!("writing {}", file.display());
    make_private(file.parent().unwrap_or(Path::new("."))).context(writing)?;
    learn_known_hosts_path(&target.host, target.port, key, file).context(writing)
}

/// Whether a line `@revoked HOSTS ALGORITHM KEY` of `file` has `key`, of
/// whatever host: russh passes over such lines.
fn is_revoked(file: &Path, key: &PublicKey) -> bool {
    let Ok(shown) = key.to_openssh() else { return false };
    // A file that does not read has no lines, as for the keys it may hold.
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("@revoked") && words.nth(2) == shown.split(' ').nth(1)
    })
}

/// Makes `folder` if it is not there, for its owner alone, as `ssh` makes
/// `~/.ssh`.
fn make_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Checks `key` against the one kept in `file`, or keeps it there.
fn check_kept(file: &Path, key: &PublicKey) -> Result<()> {
    let writing = || format!("writing {}", file.display());
    let shown = key.to_openssh().context(writing)?;
    let shown = shown.split(' ').take(2).collect::<Vec<_>>().join(" ");
    match std::fs::read_to_string(file) {
        Ok(kept) if kept.trim() == shown => Ok(()),
        Ok(_) => Err(Error::new("the test machine's host key is not the one it had")
            .hint("`dukovo machine reset` makes it again.")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::fs::write(file, format!("{shown}\n")).context(writing)
        }
        Err(err) => Err(err).context(|| format!("reading {}", file.display())),
    }
}

/// Signs in as `target`'s user with what `login` has.
async fn sign_in(
    handle: &mut Handle<Offered>,
    target: &Target,
    login: &Login,
    ask: &dyn Ask,
) -> Result<()> {
    let user = target.user.as_str();
    let signing = || format!("signing in to {}", target.address());
    if let Some(agent) = &login.agent
        && let Some(mut agent) = agent_at(agent).await
        && with_agent(handle, user, &mut agent).await?
    {
        return Ok(());
    }
    // Key files that are there and cannot be used, said if nothing else
    // signs in.
    let mut unused = String::new();
    for file in login.keys.iter().filter(|file| file.is_file()) {
        let key = match load(file, ask) {
            Ok(Some(key)) if !matches!(key.algorithm(), Algorithm::Rsa { .. }) => key,
            Ok(Some(_)) => {
                unused.push_str(&format!(
                    "\n{} is an RSA key, which signs only through your agent: `ssh-add`.",
                    file.display()
                ));
                continue;
            }
            Ok(None) => continue,
            Err(why) => {
                unused.push_str(&format!("\n{why}"));
                continue;
            }
        };
        let key = PrivateKeyWithHashAlg::new(Arc::new(key), None);
        if handle.authenticate_publickey(user, key).await.context(signing)?.success() {
            return Ok(());
        }
    }
    if login.password {
        for _ in 0..TRIES {
            let Some(password) = ask.password(&target.address()) else { break };
            match handle.authenticate_password(user, password).await.context(signing)? {
                AuthResult::Success => return Ok(()),
                AuthResult::Failure { remaining_methods, .. }
                    if !remaining_methods.contains(&russh::MethodKind::Password) =>
                {
                    break;
                }
                AuthResult::Failure { .. } => {}
            }
        }
    }
    Err(Error::new(format!("{} does not let you in", target.address())).hint(format!(
        "Your key is not known there: put your public key into ~/.ssh/authorized_keys there, \
         as `ssh-copy-id` does.{unused}"
    )))
}

/// The hash an RSA key signs with: the server's best, else SHA-256.
async fn rsa_hash(handle: &Handle<Offered>) -> Result<Option<HashAlg>> {
    let best = handle.best_supported_rsa_hash().await;
    Ok(best.context(|| "signing in".to_string())?.unwrap_or(Some(HashAlg::Sha256)))
}

type Agent = AgentClient<Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>>;

/// The agent at `address`, if one is there.
#[cfg(unix)]
async fn agent_at(address: &std::ffi::OsStr) -> Option<Agent> {
    AgentClient::connect_uds(address).await.ok().map(AgentClient::dynamic)
}

/// The agent at `address`, if one is there.
#[cfg(windows)]
async fn agent_at(address: &std::ffi::OsStr) -> Option<Agent> {
    AgentClient::connect_named_pipe(address).await.ok().map(AgentClient::dynamic)
}

/// Whether one of the agent's keys signs `user` in.
async fn with_agent(handle: &mut Handle<Offered>, user: &str, agent: &mut Agent) -> Result<bool> {
    // An agent that cannot list its keys is as good as none.
    let Ok(identities) = agent.request_identities().await else { return Ok(false) };
    for identity in identities.into_iter().take(AGENT_KEYS_MAX) {
        let AgentIdentity::PublicKey { key, .. } = identity else { continue };
        let hash = match key.algorithm() {
            Algorithm::Rsa { .. } => rsa_hash(handle).await?,
            _ => None,
        };
        // A key the agent will not sign with is passed over.
        if let Ok(answer) = handle.authenticate_publickey_with(user, key, hash, agent).await
            && answer.success()
        {
            return Ok(true);
        }
        if handle.is_closed() {
            return Err(Error::new("the server ended the connection while signing in"));
        }
    }
    Ok(false)
}

/// The key in `file`, asking for its passphrase if it has one. None if the
/// person gives none.
fn load(file: &Path, ask: &dyn Ask) -> Result<Option<PrivateKey>> {
    let reading = || format!("reading the key {}", file.display());
    match load_secret_key(file, None) {
        Ok(key) => return Ok(Some(key)),
        Err(KeyError::KeyIsEncrypted) => {}
        Err(why) => return Err(why).context(reading),
    }
    for _ in 0..TRIES {
        let Some(passphrase) = ask.passphrase(file).filter(|p| !p.is_empty()) else { break };
        if let Ok(key) = load_secret_key(file, Some(&passphrase)) {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::machine::testing::{
        CLIENT_SEED, Faults, Folder, HOST_SEED, Script, Server, Silent, client_of, key, target,
        write_key,
    };

    /// A person who answers as told and counts the questions.
    #[derive(Default)]
    struct Person {
        trusts: bool,
        passphrase: Option<String>,
        password: Option<String>,
        asked: RefCell<Vec<String>>,
        asks: Cell<usize>,
    }

    impl Ask for Person {
        fn trust(&self, who: &str, algorithm: &str, fingerprint: &str) -> bool {
            self.asked.borrow_mut().push(format!("{who} {algorithm} {fingerprint}"));
            self.trusts
        }

        fn passphrase(&self, _: &Path) -> Option<String> {
            self.asks.set(self.asks.get() + 1);
            self.passphrase.clone()
        }

        fn password(&self, _: &str) -> Option<String> {
            self.asks.set(self.asks.get() + 1);
            self.password.clone()
        }
    }

    fn connect(
        server: &Server,
        login: &Login,
        host_key: &HostKey,
        ask: &dyn Ask,
    ) -> Result<Client> {
        let answer = Duration::from_secs(10);
        Ok(Client::connect(&target(server), login, host_key, ask, answer)?)
    }

    #[test]
    fn an_unknown_host_is_asked_about_once_and_a_changed_key_refused() {
        let folder = Folder::new("known");
        let server = Server::start(folder.path().join("guest"));
        let file = folder.path().join("key");
        write_key(&file, &key(CLIENT_SEED), None);
        let login = Login::key(file);
        let known = HostKey::Known(folder.path().join("ssh/known_hosts"));

        let refused = connect(&server, &login, &known, &Silent).err().unwrap();
        assert!(refused.message.ends_with("is not trusted"), "{refused}");
        assert!(refused.hint.unwrap().contains("SHA256:"));

        let person = Person { trusts: true, ..Person::default() };
        connect(&server, &login, &known, &person).unwrap();
        connect(&server, &login, &known, &person).unwrap();
        let asked = person.asked.borrow();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("ssh-ed25519 SHA256:"), "{asked:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.path().join("ssh")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "nobody else reads which hosts are known");
        }

        let line = format!("[127.0.0.1]:{} ", server.port);
        let other = key(7).public_key().to_openssh().unwrap();
        let hosts = folder.path().join("ssh/known_hosts");
        std::fs::write(&hosts, format!("{line}{other}\n")).unwrap();
        let changed = connect(&server, &login, &known, &person).err().unwrap();
        assert!(changed.message.contains("has changed"), "{changed}");
        let forget = format!("`ssh-keygen -R \"[127.0.0.1]:{}\"`", server.port);
        assert!(changed.hint.unwrap().contains(&forget));

        let own = key(HOST_SEED).public_key().to_openssh().unwrap();
        std::fs::write(&hosts, format!("{line}{other}\n{line}{own}\n")).unwrap();
        connect(&server, &login, &known, &person).expect("one of its two lines is right");
        std::fs::write(&hosts, format!("{line}{own}\n@revoked * {own}\n")).unwrap();
        let revoked = connect(&server, &login, &known, &person).err().unwrap();
        assert!(revoked.message.ends_with("is revoked"), "{revoked}");
        assert_eq!(person.asked.borrow().len(), 1);
    }

    #[test]
    fn a_test_machines_first_host_key_is_kept_and_another_is_refused() {
        let folder = Folder::new("kept");
        let server = Server::start(folder.path().join("guest"));
        let client = client_of(&server, &folder);
        drop(client);
        let kept = std::fs::read_to_string(folder.path().join("host")).unwrap();
        let shown = key(HOST_SEED).public_key().to_openssh().unwrap();
        assert!(shown.starts_with(kept.trim()), "{kept}");
        std::fs::write(folder.path().join("host"), "ssh-ed25519 AAAA\n").unwrap();
        let login = Login::key(folder.path().join("key"));
        let host_key = HostKey::Kept(folder.path().join("host"));
        let error = connect(&server, &login, &host_key, &Silent).err().unwrap();
        assert!(error.hint.unwrap().contains("machine reset"));
    }

    #[test]
    fn a_key_with_a_passphrase_asks_for_it_and_a_password_is_the_last_resort() {
        let folder = Folder::new("auth");
        let server = Server::start(folder.path().join("guest"));
        let file = folder.path().join("id_ed25519");
        write_key(&file, &key(CLIENT_SEED), Some("open sesame"));
        let host_key = HostKey::Kept(folder.path().join("host"));
        let mut login = Login::key(file);

        let person = Person { passphrase: Some("open sesame".into()), ..Person::default() };
        connect(&server, &login, &host_key, &person).unwrap();
        assert_eq!(person.asks.get(), 1);

        login.password = true;
        server.password_only("hunter2");
        let person = Person { password: Some("hunter2".into()), ..Person::default() };
        connect(&server, &login, &host_key, &person).unwrap();
        assert_eq!(person.asks.get(), 2, "the passphrase was passed over, then the password");

        let person = Person { password: Some("wrong".into()), ..Person::default() };
        let error = connect(&server, &login, &host_key, &person).err().unwrap();
        assert!(error.message.ends_with("does not let you in"), "{error}");
        assert_eq!(person.asks.get(), 1 + TRIES);
    }

    #[test]
    fn a_key_file_that_cannot_be_read_is_passed_over_and_named() {
        let folder = Folder::new("badkey");
        let server = Server::start(folder.path().join("guest"));
        let bad = folder.path().join("id_rsa");
        std::fs::write(&bad, "-----BEGIN RSA PRIVATE KEY-----\nnot one\n").unwrap();
        let host_key = HostKey::Kept(folder.path().join("host"));
        let error = connect(&server, &Login::key(bad.clone()), &host_key, &Silent).err().unwrap();
        assert!(error.hint.unwrap().contains("id_rsa"));
        let good = folder.path().join("good");
        write_key(&good, &key(CLIENT_SEED), None);
        let login = Login { keys: vec![bad, good], ..Login::default() };
        connect(&server, &login, &host_key, &Silent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_signs_before_any_file_is_read() {
        use russh::keys::agent::client::AgentClient;
        use russh::keys::agent::server::{Agent, serve};

        #[derive(Clone)]
        struct Yes;
        impl Agent for Yes {}

        let folder = Folder::new("agent");
        let server = Server::start(folder.path().join("guest"));
        server.accept(key(5).public_key());
        let socket = folder.path().join("agent");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async move {
                let listener = tokio::net::UnixListener::from_std(listener).unwrap();
                serve(Incoming(listener), Yes).await.unwrap();
            });
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        runtime.unwrap().block_on(async {
            let mut agent = AgentClient::connect_uds(&socket).await.unwrap();
            agent.add_identity(&key(5), &[]).await.unwrap();
        });
        let login = Login { agent: Some(socket.into()), ..Login::default() };
        let host_key = HostKey::Kept(folder.path().join("host"));
        connect(&server, &login, &host_key, &Silent).unwrap();
    }

    /// The connections of a listener as the agent's server takes them.
    #[cfg(unix)]
    struct Incoming(tokio::net::UnixListener);

    #[cfg(unix)]
    impl futures_core::Stream for Incoming {
        type Item = std::io::Result<tokio::net::UnixStream>;

        fn poll_next(
            self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Self::Item>> {
            self.0.poll_accept(cx).map(|accepted| Some(accepted.map(|(stream, _)| stream)))
        }
    }

    #[test]
    fn nothing_listening_is_said_to_be_sshd_off() {
        let port = {
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().port()
        };
        let target = Target { user: "a".into(), host: "127.0.0.1".into(), port };
        let host_key = HostKey::Known("/nowhere".into());
        let unreached =
            Client::connect(&target, &Login::default(), &host_key, &Silent, ANSWER_TIME)
                .err()
                .unwrap();
        assert!(unreached.silent);
        assert!(unreached.error.hint.unwrap().contains("service sshd enable"));
    }

    #[test]
    fn a_command_streams_both_outputs_and_gives_its_code() {
        let folder = Folder::new("run");
        let server = Server::start(folder.path().join("guest"));
        server.script(
            "notes 'a b'",
            Script { out: b"out".to_vec(), err: b"err".to_vec(), code: Some(3) },
        );
        let client = client_of(&server, &folder);
        let words = ["notes", "a b"].map(String::from);
        let mut heard = Vec::new();
        let (_keep, mut stop) = mpsc::channel(2);
        let code = client
            .run_until(&words, &mut |stream, bytes| heard.push((stream, bytes.to_vec())), &mut stop)
            .unwrap();
        assert_eq!(code, 3);
        assert_eq!(heard, [(Stream::Out, b"out".to_vec()), (Stream::Err, b"err".to_vec())]);
    }

    #[test]
    fn a_connection_that_is_not_used_for_a_while_still_stands() {
        let folder = Folder::new("quiet");
        let every = Duration::from_millis(500);
        let server = Server::that_asks(folder.path().join("guest"), every);
        let client = client_of(&server, &folder);
        // As a build does, this thread does nothing for the connection.
        std::thread::sleep(every * 7);
        client.capture(&["true".into()], &[], Duration::from_secs(10)).unwrap();
    }

    /// The line a machine is given does what it says in a shell: here with
    /// this computer's, there with Dukovo's.
    #[cfg(unix)]
    #[test]
    fn a_command_ends_with_its_input_and_gives_its_code() {
        use std::io::{BufRead as _, BufReader};
        use std::process::{Command, Stdio};

        let run = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(ToString::to_string).collect();
            let mut shell = Command::new("sh");
            shell.args(["-c", &until_input_ends(&words)]);
            shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap()
        };
        let shown = |line: &str| line.trim_end().to_string();
        let mut own = run(&["sh", "-c", "cat; echo \"$1\"; exit 7", "sh", "a  b"]);
        // Waiting for a child ends its input, which this one's stays open by.
        let input = own.stdin.take();
        let mut line = String::new();
        BufReader::new(own.stdout.take().unwrap()).read_line(&mut line).unwrap();
        assert_eq!((shown(&line).as_str(), own.wait().unwrap().code()), ("a  b", Some(7)));
        drop(input);

        let script = "trap 'echo ended; exit 5' TERM; echo on; while :; do sleep 0.05; done";
        let mut told = run(&["sh", "-c", script]);
        let mut out = BufReader::new(told.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(shown(&line), "on");
        drop(told.stdin.take());
        line.clear();
        out.read_line(&mut line).unwrap();
        assert_eq!((shown(&line).as_str(), told.wait().unwrap().code()), ("ended", Some(5)));
    }

    #[test]
    fn ctrl_c_ends_the_input_and_a_command_that_goes_on_is_left() {
        let folder = Folder::new("stop");
        let server = Server::start(folder.path().join("guest"));
        server.script("app", Script { out: b"on".to_vec(), err: Vec::new(), code: None });
        let client = client_of(&server, &folder);
        let words = vec!["app".to_string()];
        for (deaf, stops) in [(false, 1), (true, 2)] {
            server.faults(Faults { deaf, ..Faults::default() });
            let (sender, mut stop) = mpsc::channel(2);
            // The program is told to end once it has said it runs.
            let mut hear = |_: Stream, _: &[u8]| {
                for _ in 0..stops {
                    sender.try_send(()).unwrap();
                }
            };
            assert_eq!(client.run_until(&words, &mut hear, &mut stop).unwrap(), 143);
        }
        assert_eq!(server.commands(), ["app", "app input ended", "app", "app input ended"]);
    }

    #[test]
    fn a_command_that_writes_without_end_is_refused_by_capture() {
        let folder = Folder::new("much");
        let server = Server::start(folder.path().join("guest"));
        server.script(
            "yes",
            Script { out: vec![b'y'; OUTPUT_MAX + 1], err: Vec::new(), code: Some(0) },
        );
        let client = client_of(&server, &folder);
        let error = client.capture(&["yes".into()], &[], Duration::from_secs(10)).unwrap_err();
        assert!(error.message.ends_with("it writes too much"), "{error}");
        server.script("hang", Script { out: Vec::new(), err: Vec::new(), code: None });
        let error = client.capture(&["hang".into()], &[], Duration::from_millis(300)).unwrap_err();
        assert!(error.message.contains("no end after"), "{error}");
    }

    #[test]
    fn an_address_is_read_as_ssh_reads_it() {
        let target =
            |user: &str, host: &str, port| Target { user: user.into(), host: host.into(), port };
        for (text, read, written) in [
            ("alex@desk", target("alex", "desk", 22), "alex@desk"),
            ("alex@10.0.0.2:2222", target("alex", "10.0.0.2", 2222), "alex@10.0.0.2:2222"),
            ("a@b@desk", target("a@b", "desk", 22), "a@b@desk"),
            ("alex@[fe80::1]:23", target("alex", "fe80::1", 23), "alex@[fe80::1]:23"),
            ("alex@fe80::1", target("alex", "fe80::1", 22), "alex@[fe80::1]"),
        ] {
            assert_eq!(Target::parse(text).unwrap(), read, "{text}");
            assert_eq!(read.address(), written);
        }
        for text in [
            "desk",
            "@desk",
            "alex@",
            "alex@desk:0",
            "alex@desk:x",
            "a x@desk",
            "-o@desk",
            "alex@-desk",
            "alex@a/b",
            "alex@[::1]x",
        ] {
            assert!(Target::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_signal_is_told_as_a_shell_tells_it() {
        assert_eq!(killed(&Sig::TERM), 143);
        assert_eq!(killed(&Sig::INT), 130);
        assert_eq!(status(7), 7);
    }
}
