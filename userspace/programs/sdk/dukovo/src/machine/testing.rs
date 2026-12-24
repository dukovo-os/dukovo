// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of this module stand in for a machine with: a folder, an
//! SSH server with SFTP in this process, and a QEMU that is a script which
//! runs this test program again to speak QMP.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::keys::{PrivateKey, PublicKey};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::machine::ssh::{self, Ask, Client, HostKey, Login, Target};

/// A folder for one test, removed with it.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        // Short, for the sockets below it.
        let path = std::env::temp_dir().join(format!("dk-{name}-{}-{number}", std::process::id()));
        // What an earlier run left is in the way.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A temporary folder that stays does no harm.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A key made of `seed`, the same each time.
pub fn key(seed: u8) -> PrivateKey {
    let pair = KeypairData::Ed25519(Ed25519Keypair::from_seed(&[seed; 32]));
    PrivateKey::new(pair, "test").unwrap()
}

/// Writes a key to `path`, with a passphrase if one is given.
pub fn write_key(path: &Path, key: &PrivateKey, passphrase: Option<&str>) {
    let key = match passphrase {
        Some(passphrase) => key.encrypt(&mut rand_of(9), passphrase).unwrap(),
        None => key.clone(),
    };
    fs::write(path, key.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
}

/// Numbers for the salt of a passphrase, the same each time.
fn rand_of(seed: u64) -> impl russh::keys::ssh_key::rand_core::CryptoRng {
    Counting(seed)
}

struct Counting(u64);

impl russh::keys::ssh_key::rand_core::TryRng for Counting {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(u32::try_from(self.try_next_u64()? >> 32).unwrap_or(0))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        Ok(self.0)
    }

    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Self::Error> {
        for byte in bytes {
            *byte = self.try_next_u64()?.to_le_bytes()[7];
        }
        Ok(())
    }
}

impl russh::keys::ssh_key::rand_core::TryCryptoRng for Counting {}

/// What the test's server does besides serving.
#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// Ends the SFTP channel after this many writes.
    pub cut_after_writes: Option<usize>,
    /// Offers no `posix-rename`.
    pub plain_rename: bool,
    /// Refuses every write, and says the disk is full.
    pub full: bool,
    /// Answers a read with more than was asked, without end.
    pub endless_read: bool,
    /// Sends a packet of a length no client takes.
    pub huge_packet: bool,
    /// Its commands go on when their input ends.
    pub deaf: bool,
}

/// What a command the server is asked to run does.
#[derive(Clone, Debug)]
pub struct Script {
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    /// Its exit code. None for one that runs until it is told to end.
    pub code: Option<u32>,
}

impl Script {
    pub fn ok(out: &str) -> Script {
        Script { out: out.into(), err: Vec::new(), code: Some(0) }
    }
}

struct State {
    root: PathBuf,
    keys: Mutex<Vec<PublicKey>>,
    password: Mutex<Option<String>>,
    scripts: Mutex<HashMap<String, Script>>,
    faults: Mutex<Faults>,
    /// Each command, with what it was given on its input behind `<`.
    log: Mutex<Vec<String>>,
    /// Where each line of the log goes too.
    log_file: Option<PathBuf>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn note(&self, line: String) {
        if let Some(path) = &self.log_file {
            let mut file = File::options().create(true).append(true).open(path).unwrap();
            writeln!(file, "{}", line.replace('\n', "\\n")).unwrap();
        }
        locked(&self.log).push(line);
    }
}

/// An SSH server with SFTP below `root`, on a port of 127.0.0.1.
pub struct Server {
    pub port: u16,
    state: Arc<State>,
}

/// The key the server shows.
pub const HOST_SEED: u8 = 1;
/// The key its clients sign in with.
pub const CLIENT_SEED: u8 = 2;

impl Server {
    pub fn start(root: PathBuf) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Server::serve(listener, root, None, None)
    }

    /// One that asks its client `every` so often whether it is there, and
    /// ends the connection of one that does not answer three times, as
    /// sshd(8) does.
    pub fn that_asks(root: PathBuf, every: Duration) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Server::serve(listener, root, None, Some(every))
    }

    /// Serves on `listener`, writing what it is asked to run to `log_file`
    /// too, and asking its client `every` so often whether it is there.
    pub fn serve(
        listener: TcpListener,
        root: PathBuf,
        log_file: Option<PathBuf>,
        every: Option<Duration>,
    ) -> Server {
        fs::create_dir_all(&root).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(State {
            root,
            keys: Mutex::new(vec![key(CLIENT_SEED).public_key().clone()]),
            password: Mutex::default(),
            scripts: Mutex::default(),
            faults: Mutex::default(),
            log: Mutex::default(),
            log_file,
        });
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let config = Arc::new(server::Config {
                    keys: vec![key(HOST_SEED)],
                    auth_rejection_time: Duration::from_millis(1),
                    auth_rejection_time_initial: Some(Duration::from_millis(1)),
                    keepalive_interval: every,
                    keepalive_max: 3,
                    ..server::Config::default()
                });
                loop {
                    let Ok((stream, _)) = listener.accept().await else { return };
                    let connection = Connection {
                        state: Arc::clone(&shared),
                        channels: HashMap::new(),
                        waiting: HashMap::new(),
                        running: HashMap::new(),
                    };
                    let config = Arc::clone(&config);
                    tokio::spawn(async move {
                        if let Ok(session) = server::run_stream(config, stream, connection).await {
                            // It ends when the client goes.
                            let _ = session.await;
                        }
                    });
                }
            });
        });
        Server { port, state }
    }

    /// Takes `key` besides the usual one.
    #[cfg(unix)]
    pub fn accept(&self, key: &PublicKey) {
        locked(&self.state.keys).push(key.clone());
    }

    /// Takes no key, and `password`.
    pub fn password_only(&self, password: &str) {
        locked(&self.state.keys).clear();
        *locked(&self.state.password) = Some(password.to_string());
    }

    pub fn script(&self, command: &str, script: Script) {
        locked(&self.state.scripts).insert(command.to_string(), script);
    }

    pub fn faults(&self, faults: Faults) {
        *locked(&self.state.faults) = faults;
    }

    pub fn commands(&self) -> Vec<String> {
        locked(&self.state.log).clone()
    }

    /// A file below the root, as the server has it.
    pub fn path(&self, path: &str) -> PathBuf {
        self.state.root.join(path.trim_start_matches('/'))
    }

    pub fn put(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// Answers no question.
pub struct Silent;

impl Ask for Silent {
    fn trust(&self, _: &str, _: &str, _: &str) -> bool {
        false
    }

    fn passphrase(&self, _: &Path) -> Option<String> {
        None
    }

    fn password(&self, _: &str) -> Option<String> {
        None
    }
}

pub fn target(server: &Server) -> Target {
    Target { user: "alex".into(), host: "127.0.0.1".into(), port: server.port }
}

/// A client signed in to `server` with the usual key, kept in `folder`.
pub fn client_of(server: &Server, folder: &Folder) -> Client {
    let file = folder.path().join("key");
    write_key(&file, &key(CLIENT_SEED), None);
    let kept = HostKey::Kept(folder.path().join("host"));
    Client::connect(&target(server), &Login::key(file), &kept, &Silent, Duration::from_secs(10))
        .map_err(|unreached| unreached.error)
        .unwrap()
}

struct Connection {
    state: Arc<State>,
    channels: HashMap<ChannelId, Channel<Msg>>,
    /// Commands whose input is not all here yet.
    waiting: HashMap<ChannelId, (String, Vec<u8>)>,
    /// Commands that run until their input ends.
    running: HashMap<ChannelId, String>,
}

impl Connection {
    fn answer(&self, id: ChannelId, command: &str, session: &mut Session) {
        let script =
            locked(&self.state.scripts).get(command).cloned().unwrap_or_else(|| Script::ok(""));
        if !script.out.is_empty() {
            session.data(id, script.out).unwrap();
        }
        if !script.err.is_empty() {
            session.extended_data(id, 1, script.err).unwrap();
        }
        if let Some(code) = script.code {
            finish(id, code, session);
        }
    }
}

fn finish(id: ChannelId, code: u32, session: &mut Session) {
    session.exit_status_request(id, code).unwrap();
    session.eof(id).unwrap();
    session.close(id).unwrap();
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let known =
            locked(&self.state.keys).iter().any(|k| k.key_data() == key.public_key.key_data());
        Ok(if known { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
        let right = locked(&self.state.password).as_deref() == Some(password);
        // As OpenSSH does, another password may follow a wrong one.
        let again = Auth::Reject {
            proceed_with_methods: Some(russh::MethodSet::server_supported()),
            partial_success: false,
        };
        Ok(if right { Auth::Accept } else { again })
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let Some(channel) = self.channels.remove(&id).filter(|_| name == "sftp") else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        tokio::spawn(serve_sftp(channel.into_stream(), Arc::clone(&self.state)));
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)?;
        let command = String::from_utf8_lossy(command).into_owned();
        // The words around a command that Ctrl+C ends are the client's own.
        let around = format!("{} ", ssh::until_input_ends(&[]));
        let command = match command.strip_prefix(&around) {
            None => command,
            Some(inner) => {
                self.running.insert(id, inner.to_string());
                inner.to_string()
            }
        };
        // A command that reads its input is answered once that has ended.
        if command.contains("--add-key") {
            self.waiting.insert(id, (command, Vec::new()));
        } else {
            self.state.note(command.clone());
            self.answer(id, &command, session);
        }
        Ok(())
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some((_, input)) = self.waiting.get_mut(&id) {
            input.extend_from_slice(data);
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some((command, input)) = self.waiting.remove(&id) {
            self.state.note(format!("{command} <{}", String::from_utf8_lossy(&input)));
            self.answer(id, &command, session);
        }
        if let Some(command) = self.running.remove(&id) {
            self.state.note(format!("{command} input ended"));
            if !locked(&self.state.faults).deaf {
                finish(id, 143, session);
            }
        }
        Ok(())
    }
}

/// A request's fields, read in turn.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        taken
    }

    fn word(&mut self) -> u32 {
        u32::from_be_bytes(self.take(4).try_into().unwrap())
    }

    fn long(&mut self) -> u64 {
        u64::from_be_bytes(self.take(8).try_into().unwrap())
    }

    fn bytes(&mut self) -> &'a [u8] {
        let length = self.word() as usize;
        self.take(length)
    }

    fn text(&mut self) -> String {
        String::from_utf8(self.bytes().to_vec()).unwrap()
    }
}

fn text(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(&u32::try_from(value.len()).unwrap().to_be_bytes());
    out.extend_from_slice(value);
}

fn status(code: u32, said: &str) -> (u8, Vec<u8>) {
    let mut body = code.to_be_bytes().to_vec();
    text(&mut body, said.as_bytes());
    text(&mut body, b"");
    (101, body)
}

fn done(result: std::io::Result<()>) -> (u8, Vec<u8>) {
    match result {
        Ok(()) => status(0, ""),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => status(2, "No such file"),
        Err(err) => status(4, &err.to_string()),
    }
}

fn attributes(found: std::io::Result<fs::Metadata>) -> (u8, Vec<u8>) {
    let found = match found {
        Ok(found) => found,
        Err(err) => return done(Err(err)),
    };
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&found.permissions());
    #[cfg(not(unix))]
    let mode: u32 = if found.is_dir() { 0o040_755 } else { 0o100_644 };
    let mut body = 5u32.to_be_bytes().to_vec();
    body.extend_from_slice(&found.len().to_be_bytes());
    body.extend_from_slice(&mode.to_be_bytes());
    (105, body)
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        fs::metadata(path).map(|_| ())
    }
}

/// An SFTP server over `stream`, for the state's folder.
async fn serve_sftp<S>(mut stream: S, state: Arc<State>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let at = |path: &str| state.root.join(path.trim_start_matches('/'));
    let mut open: HashMap<u32, File> = HashMap::new();
    let mut next = 0u32;
    let mut writes = 0;
    loop {
        let Ok(length) = stream.read_u32().await else { return };
        let mut packet = vec![0; length as usize];
        if stream.read_exact(&mut packet).await.is_err() {
            return;
        }
        let kind = packet[0];
        let mut fields = Fields(&packet[1..]);
        let faults = locked(&state.faults).clone();
        if kind == 1 {
            let mut body = 3u32.to_be_bytes().to_vec();
            if !faults.plain_rename {
                text(&mut body, b"posix-rename@openssh.com");
                text(&mut body, b"1");
            }
            text(&mut body, b"statvfs@openssh.com");
            text(&mut body, b"2");
            if send(&mut stream, 2, &body).await.is_err() {
                return;
            }
            continue;
        }
        let id = fields.word();
        if faults.huge_packet {
            let _ = stream.write_u32(u32::MAX).await;
            return;
        }
        let (kind, body) = match kind {
            3 => {
                let path = at(&fields.text());
                let write = fields.word() & 2 != 0;
                let mut options = File::options();
                options.read(!write).write(write).create(write).truncate(write);
                match options.open(path) {
                    Ok(file) => {
                        next += 1;
                        open.insert(next, file);
                        let mut body = Vec::new();
                        text(&mut body, &next.to_be_bytes());
                        (102, body)
                    }
                    Err(err) => done(Err(err)),
                }
            }
            4 => {
                open.remove(&u32::from_be_bytes(fields.bytes().try_into().unwrap()));
                status(0, "")
            }
            5 => {
                let handle = u32::from_be_bytes(fields.bytes().try_into().unwrap());
                let (offset, want) = (fields.long(), fields.word());
                let file = open.get_mut(&handle).unwrap();
                let mut data = vec![0; want as usize];
                file.seek(SeekFrom::Start(offset)).unwrap();
                let count = file.read(&mut data).unwrap();
                data.truncate(count);
                if faults.endless_read {
                    data = vec![b'x'; want as usize];
                }
                if data.is_empty() {
                    status(1, "End of file")
                } else {
                    let mut body = Vec::new();
                    text(&mut body, &data);
                    (103, body)
                }
            }
            6 => {
                writes += 1;
                if faults.cut_after_writes.is_some_and(|most| writes > most) {
                    // The connection goes as a whole.
                    return;
                }
                let handle = u32::from_be_bytes(fields.bytes().try_into().unwrap());
                let offset = fields.long();
                let data = fields.bytes();
                if faults.full {
                    status(4, "Failure")
                } else {
                    let file = open.get_mut(&handle).unwrap();
                    file.seek(SeekFrom::Start(offset)).unwrap();
                    done(file.write_all(data))
                }
            }
            7 => attributes(fs::symlink_metadata(at(&fields.text()))),
            17 => attributes(fs::metadata(at(&fields.text()))),
            9 => {
                let path = at(&fields.text());
                assert_eq!(fields.word(), 4);
                done(set_mode(&path, fields.word()))
            }
            13 => done(fs::remove_file(at(&fields.text()))),
            14 => done(fs::create_dir(at(&fields.text()))),
            15 => done(fs::remove_dir(at(&fields.text()))),
            18 => {
                let (from, to) = (at(&fields.text()), at(&fields.text()));
                if to.exists() { status(4, "Failure") } else { done(fs::rename(from, to)) }
            }
            200 => match fields.text().as_str() {
                "posix-rename@openssh.com" => {
                    let (from, to) = (at(&fields.text()), at(&fields.text()));
                    done(fs::rename(from, to))
                }
                "statvfs@openssh.com" => {
                    let free: u64 = if faults.full { 0 } else { 1 << 30 };
                    let body = [4096, 4096, 1 << 30, free, free, 0, 0, 0, 0, 0, 255]
                        .iter()
                        .flat_map(|value: &u64| value.to_be_bytes())
                        .collect();
                    (201, body)
                }
                _ => status(8, "Unsupported"),
            },
            _ => status(8, "Unsupported"),
        };
        let mut answer = id.to_be_bytes().to_vec();
        answer.extend(body);
        if send(&mut stream, kind, &answer).await.is_err() {
            return;
        }
    }
}

async fn send<S: AsyncWrite + Unpin>(stream: &mut S, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let mut packet = u32::try_from(body.len() + 1).unwrap().to_be_bytes().to_vec();
    packet.push(kind);
    packet.extend_from_slice(body);
    stream.write_all(&packet).await?;
    stream.flush().await
}

/// Writes a shell script. Another process writes it, so that no test's
/// fork holds it open for writing while this one runs it.
#[cfg(unix)]
pub fn script(path: &Path, text: &str) {
    let mut shell = std::process::Command::new("sh")
        .args(["-c", "cat > \"$0\" && chmod +x \"$0\""])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let text = format!("#!/bin/sh\n{text}");
    shell.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(shell.wait().unwrap().success());
}

/// A QEMU, a `qemu-img` and a keeper for the tests, whose folder holds what
/// they were given and what they are to do:
///
/// | File | What the fake does |
/// |---|---|
/// | `port-taken` | Refuses the next forwarded port |
/// | `bad-snapshot` | Ends at the next start from a snapshot |
/// | `no-ready` | Has a guest whose `machine-ready` fails |
/// | `no-snapshot` | Keeps no snapshot, as with Windows' hypervisor |
/// | `status` | Says this run state until it is told to go on |
/// | `still-full` | Stays in that state when it is told to go on |
#[cfg(unix)]
pub struct FakeQemu(pub PathBuf);

#[cfg(unix)]
impl FakeQemu {
    pub fn new(folder: &Path) -> FakeQemu {
        let dir = folder.to_str().unwrap();
        let test = std::env::current_exe().unwrap();
        script(
            &folder.join("qemu-system-x86_64"),
            &format!(
                "if [ \"$1\" = --version ]; then echo 'QEMU emulator version 9.1.0'; exit 0; fi\n\
                 printf '%s\\n' \"$@\" > {dir}/args.$$\n\
                 echo args.$$ >> {dir}/starts\n\
                 FAKE_QEMU={dir} FAKE_ARGS={dir}/args.$$ exec {} --exact \
                 machine::testing::fake_qemu --ignored --nocapture\n",
                test.display()
            ),
        );
        script(
            &folder.join("qemu-img"),
            &format!("echo \"$@\" >> {dir}/images\nfor last; do :; done\n: > \"$last\"\n"),
        );
        script(&folder.join("keeper"), &format!("echo \"$@\" >> {dir}/kept\n"));
        for name in ["code", "vars", "image"] {
            fs::write(folder.join(name), name).unwrap();
        }
        FakeQemu(folder.to_path_buf())
    }

    pub fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    pub fn lines(&self, name: &str) -> Vec<String> {
        let text = fs::read_to_string(self.0.join(name)).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    /// The arguments of the `n`th start.
    pub fn args(&self, n: usize) -> Vec<String> {
        self.lines(&self.lines("starts")[n])
    }
}

/// The fake QEMU itself, which [`FakeQemu`]'s script runs.
#[cfg(unix)]
#[test]
#[ignore = "the fake QEMU of other tests, which they start themselves"]
fn fake_qemu() {
    use std::io::{BufRead, BufReader};

    use serde_json::{Value, json};

    let Ok(dir) = std::env::var("FAKE_QEMU").map(PathBuf::from) else { return };
    let args: Vec<String> = fs::read_to_string(std::env::var("FAKE_ARGS").unwrap())
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let after = |name: &str| {
        args.windows(2)
            .filter(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
            .collect::<Vec<_>>()
    };
    // A test that fails leaves it running.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        std::process::exit(3);
    });
    if !after("-loadvm").is_empty() && fs::remove_file(dir.join("bad-snapshot")).is_ok() {
        eprintln!("qemu: the snapshot does not load");
        std::process::exit(1);
    }
    let qmp = after("-qmp").remove(0);
    let socket = qmp.strip_prefix("unix:").unwrap().split(",server").next().unwrap();
    let setup = after("-drive").into_iter().find(|drive| drive.contains("id=setup")).unwrap();
    let setup = fs::read(setup.split("file=").nth(1).unwrap()).unwrap();
    let authorized = String::from_utf8_lossy(&setup);
    let authorized = PublicKey::from_openssh(authorized.lines().next().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let mut machines = Vec::new();
    for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        // The other end may go at any time.
        let _ = writeln!(stream, "{}", json!({"QMP": {}}));
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let request: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            let command = request["execute"].as_str().unwrap();
            let arguments = &request["arguments"];
            let mut said =
                fs::OpenOptions::new().create(true).append(true).open(dir.join("qmp.log")).unwrap();
            let monitor = arguments["command-line"].as_str().unwrap_or_default();
            writeln!(said, "{command} {monitor}").unwrap();
            let status = fs::read_to_string(dir.join("status")).ok();
            let answer = match command {
                "query-uuid" => json!({"UUID": after("-uuid")[0]}),
                "query-status" => json!({"status": status.as_deref().unwrap_or("running")}),
                "cont" => {
                    if !dir.join("still-full").exists() {
                        let _ = fs::remove_file(dir.join("status"));
                    }
                    json!({})
                }
                "human-monitor-command"
                    if monitor.starts_with("savevm") && dir.join("no-snapshot").exists() =>
                {
                    json!("Error: State blocked due to dirty memory tracking support\r\n")
                }
                "screendump" => {
                    fs::write(arguments["filename"].as_str().unwrap(), "\u{89}PNG").unwrap();
                    json!({})
                }
                "human-monitor-command" if monitor.starts_with("hostfwd_add") => {
                    let port = monitor.split("127.0.0.1:").nth(1).unwrap();
                    let port: u16 = port.split("-:").next().unwrap().parse().unwrap();
                    // Another program may have taken the port since `dukovo`
                    // found it free, which QEMU says in these words.
                    let taken = fs::remove_file(dir.join("port-taken")).is_ok();
                    match TcpListener::bind(("127.0.0.1", port)) {
                        Ok(listener) if !taken => {
                            let log = dir.join("guest.log");
                            let server =
                                Server::serve(listener, dir.join("guest"), Some(log), None);
                            server.accept(&authorized);
                            if dir.join("no-ready").exists() {
                                let (out, err) = (Vec::new(), b"no desktop".to_vec());
                                let script = Script { out, err, code: Some(1) };
                                server.script("machine-ready", script);
                            }
                            machines.push(server);
                            json!("")
                        }
                        _ => json!("Could not set up host forwarding rule\r\n"),
                    }
                }
                "quit" => {
                    let _ = writeln!(stream, "{}", json!({"return": {}}));
                    std::process::exit(0);
                }
                _ => json!(""),
            };
            let _ = writeln!(stream, "{}", json!({"event": "SOMETHING"}));
            let _ = writeln!(stream, "{}", json!({"return": answer}));
        }
    }
}
