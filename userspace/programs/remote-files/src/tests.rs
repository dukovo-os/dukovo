// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's programs ask, against servers in the tests' process:
//! smbd, nfsd, and an SSH server that signs in as it is told.

use std::collections::BTreeMap;
use std::fs;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use file_work::network::{
    Address, Ask, Connect, Kept, KeptList, Place, Say, Secret, SignIn, State, Typed, Why,
};
use folder_server::{Files, KEEPS, ROOT, Tree};
use russh::keys::ssh_key::{HashAlg, PrivateKey};
use russh::server::{Auth, ChannelOpenHandle, Msg, Response, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodKind, MethodSet};

use crate::connect::{Connector, Found, Given};
use crate::keys::tests::{Folder, file, key, public};
use crate::keys::{Connection, Keys, Reader, bare, serve};
use crate::places::Places;
use crate::secrets::{Authd, Secrets};
use crate::server::{Server, owner};

/// authd with a keyring that is a map, and a person with a `~/.ssh`.
struct Person {
    keyring: Mutex<BTreeMap<String, Secret>>,
    ssh: PathBuf,
}

impl Authd for Person {
    fn secret(&self, name: &str) -> Option<Secret> {
        self.keyring.lock().unwrap().get(name).cloned()
    }

    fn keep(&self, name: &str, secret: &Secret) -> Result<(), String> {
        self.keyring.lock().unwrap().insert(name.into(), secret.clone());
        Ok(())
    }

    fn forget(&self, name: &str) {
        self.keyring.lock().unwrap().remove(name);
    }

    fn keys(&self, until: Instant) -> Result<Box<dyn Keys + Send>, String> {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let reader = Reader::new(self.ssh.clone());
        thread::spawn(move || serve(&reader, &theirs));
        Ok(Box::new(Connection::new(ours, until)))
    }
}

/// A person's `/network`, but for the kernel's part.
struct Network {
    folder: Folder,
    person: Arc<Person>,
    connector: Connector,
    places: Places,
    server: Server,
}

impl Network {
    fn new(name: &str) -> Network {
        let folder = Folder::new(name);
        fs::create_dir(folder.0.join("state")).unwrap();
        fs::create_dir(folder.0.join("home")).unwrap();
        let person = Person { keyring: Mutex::default(), ssh: folder.0.join("ssh") };
        Network::of(folder, Arc::new(person))
    }

    fn of(folder: Folder, person: Arc<Person>) -> Network {
        let connector = Connector {
            owner: owner(),
            secrets: Secrets::new(person.clone()),
            found: Found::default(),
        };
        let tree = Tree::new(owner(), 1 << 40);
        let places = Places::new(tree.clone(), connector.clone(), &folder.0.join("state"));
        let server = Server::new(tree, places.clone(), connector.clone(), "dana");
        Network { folder, person, connector, places, server }
    }

    /// The same person's after they signed in anew.
    fn again(self) -> Network {
        let Network { folder, person, .. } = self;
        Network::of(folder, person)
    }

    fn home(&self) -> PathBuf {
        self.folder.0.join("home")
    }

    fn ask(&self, ask: &Ask) -> Say {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let server = self.server.clone();
        let served = thread::spawn(move || server.converse(&theirs));
        file_work::lines::write(&mut &ours, ask).unwrap();
        let said = file_work::lines::read(&mut std::io::BufReader::new(&ours)).unwrap().unwrap();
        drop(ours);
        let _ = served.join().unwrap();
        said
    }

    fn connect(&self, to: &str, sign_in: Option<SignIn>) -> Say {
        self.ask(&Ask::Connect(Connect { sign_in, ..to_address(to) }))
    }

    fn only(&self) -> Place {
        let all = self.places.all();
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }

    /// Whether the password of the only place that is kept is written down as
    /// kept with it.
    fn has_password(&self) -> Option<bool> {
        let text = fs::read(self.folder.0.join("state/places.json")).unwrap();
        let list: KeptList = serde_json::from_slice(&text).unwrap();
        let [Kept { has_password, .. }] = <[Kept; 1]>::try_from(list.places).unwrap();
        has_password
    }

    /// The names in the place that `to` leads to, as a program that looks
    /// into it finds them.
    fn names(&self, to: &str) -> Result<Vec<String>, crate::trouble::Trouble> {
        let way = self.places.way(&to_address(to).to);
        let mut opened = self.connector.open(&way, &Given::default())?;
        Ok(names(&mut *opened.files))
    }
}

fn names(files: &mut dyn Files) -> Vec<String> {
    let listed = files.list(owner(), ROOT).unwrap();
    let mut names: Vec<String> =
        listed.into_iter().map(|listed| listed.name.into_string().unwrap()).collect();
    names.sort();
    names
}

fn to_address(text: &str) -> Connect {
    let Typed::Folder(to) = Typed::read(text) else { panic!("{text}") };
    Connect { to, at: None, sign_in: None, host_key: None, keep: false }
}

fn password(name: &str, password: &str, keep: bool) -> Option<SignIn> {
    Some(SignIn::Name { name: name.into(), password: Secret(password.into()), keep })
}

fn asks_who(name: &str, is_wrong: bool) -> Say {
    Say::SignIn { name: name.into(), is_wrong, guests: false }
}

#[test]
fn a_windows_share_is_connected_to_with_a_password_that_is_kept() {
    let network = Network::new("smb");
    fs::create_dir(network.home().join("films")).unwrap();
    let at = smbd::testing::serve(&network.home()).unwrap();
    let share = format!("smb://{at}/Docs");
    assert_eq!(network.connect(&share, None), asks_who("dana", false));
    assert_eq!(network.connect(&share, password("alice", "no", true)), asks_who("alice", true));
    assert!(network.places.all().is_empty());
    assert!(network.person.keyring.lock().unwrap().is_empty());

    let right = password("alice", smbd::testing::PASSWORD, true);
    let folder = format!("/network/{at}/Docs");
    let films = network.connect(&format!("{share}/films"), right);
    assert_eq!(films, Say::Connected(format!("{folder}/films")));
    let kept: Vec<String> = network.person.keyring.lock().unwrap().keys().cloned().collect();
    assert_eq!(kept, [format!("network smb://alice@{at}")]);
    let place = network.only();
    assert_eq!((place.path, place.state, place.is_kept), (folder.clone(), State::Connected, false));
    assert_eq!(place.protocol.as_deref(), Some("SMB 3.1.1"));

    // The password goes for all of the computer, and a share's name is the
    // same in small letters.
    assert_eq!(network.connect(&share.to_lowercase(), None), Say::Connected(folder.clone()));
    let mut shares = to_address(&format!("smb://{at}"));
    let Say::Shares(found) = network.ask(&Ask::Shares(shares.clone())) else { panic!() };
    assert_eq!(found[0].address, to_address(&share.replace("//", "//alice@")).to);
    shares.sign_in = password("alice", "no", false);
    assert_eq!(network.ask(&Ask::Shares(shares)), asks_who("alice", true));
    let nothing = network.connect(&format!("smb://{at}/None"), None);
    assert_eq!(nothing, Say::Failed(Why::NoFolder));
    let nothing = network.connect(&format!("{share}/none"), password("alice", "no", false));
    assert_eq!(nothing, asks_who("alice", true));
}

#[test]
fn a_computer_that_shares_without_end_leaves_room_for_others() {
    let network = Network::new("many");
    let many = to_address("smb://many").to;
    let share = |number| Address { folder: vec![format!("{number}")], ..many.clone() };
    network.places.offer(&many, &(0..300).map(share).collect::<Vec<_>>());
    assert_eq!(network.places.offered().len(), 256);
    let films = nfsd::testing::serve(&[("Films", network.home())]).unwrap();
    let films = network.connect(&format!("nfs://{films}/Films"), None);
    assert!(matches!(films, Say::Connected(_)), "{films:?}");
    assert_eq!(network.only().state, State::Connected);
}

#[test]
fn what_a_computer_shares_is_in_its_folder_and_no_place_before_it_is_opened() {
    let network = Network::new("offered");
    fs::write(network.home().join("a"), "").unwrap();
    let at = smbd::testing::serve(&network.home()).unwrap();
    let ask = Connect {
        sign_in: password("alice", smbd::testing::PASSWORD, false),
        ..to_address(&format!("smb://{at}"))
    };
    let Say::Shares(found) = network.ask(&Ask::Shares(ask.clone())) else { panic!() };
    let folder = file_work::join(&ask.to.computer().unwrap(), &found[0].name);
    assert_eq!(network.places.offered(), [&*folder]);
    assert_eq!(network.places.all(), []);
    assert!(!network.places.has_passing());
    // The way that the person signed in is known by now.
    assert_eq!(
        network.connect(&format!("smb://{at}/{}", found[0].name), None),
        Say::Connected(folder)
    );
    assert_eq!(network.places.offered(), [""; 0]);
    assert_eq!(network.only().state, State::Connected);
    // It says so again, and the open one stays.
    network.ask(&Ask::Shares(ask));
    assert_eq!(network.only().state, State::Connected);
    assert!(network.places.has_passing());
}

#[test]
fn a_kept_place_is_there_after_the_next_sign_in_until_it_is_forgotten() {
    let network = Network::new("kept");
    fs::write(network.home().join("a"), "").unwrap();
    let at = smbd::testing::serve(&network.home()).unwrap();
    let share = format!("smb://{at}/Docs");
    let right = password("alice", smbd::testing::PASSWORD, true);
    let connect = Connect { sign_in: right, keep: true, ..to_address(&share) };
    let Say::Connected(path) = network.ask(&Ask::Connect(connect)) else { panic!() };
    let name = Some(" Papers ".to_owned());
    assert_eq!(network.ask(&Ask::Keep { path: path.clone(), name }), Say::Done);

    let network = network.again();
    let place = network.only();
    assert_eq!((place.state, place.name.as_deref()), (State::Waiting, Some("Papers")));
    assert_eq!(network.names(&share).unwrap(), ["a"]);
    let text = fs::read_to_string(network.folder.0.join("state/places.json")).unwrap();
    assert!(!text.contains(smbd::testing::PASSWORD));
    assert_eq!(network.has_password(), Some(true));

    // A place that is left is there still, and connecting to it does not
    // change its name.
    let connected = network.connect(&share, None);
    assert_eq!(connected, Say::Connected(path.clone()));
    assert_eq!(network.only().state, State::Connected);
    assert_eq!(network.ask(&Ask::Disconnect(path.clone())), Say::Done);
    let place = network.only();
    assert_eq!((place.state, place.name.as_deref()), (State::Waiting, Some("Papers")));

    assert_eq!(network.ask(&Ask::Forget(path.clone())), Say::Done);
    assert_eq!(network.ask(&Ask::Forget(path)), Say::Failed(Why::NoPlace));
    assert!(network.person.keyring.lock().unwrap().is_empty());
    assert!(network.again().places.all().is_empty());
}

#[test]
fn a_password_that_is_not_kept_is_known_until_the_person_signs_out() {
    let network = Network::new("typed");
    let at = smbd::testing::serve(&network.home()).unwrap();
    let share = format!("smb://{at}/Docs");
    let right = password("alice", smbd::testing::PASSWORD, false);
    let Say::Connected(path) = network.connect(&share, right) else { panic!() };
    assert!(network.connector.secrets.has_typed() && network.places.has_passing());
    assert_eq!(network.ask(&Ask::Disconnect(path)), Say::Done);
    assert!(network.places.all().is_empty());
    assert!(matches!(network.connect(&share, None), Say::Connected(_)));
    let network = network.again();
    assert_eq!(network.connect(&share, None), asks_who("dana", false));

    let right = password("alice", smbd::testing::PASSWORD, false);
    let connect = Connect { sign_in: right, keep: true, ..to_address(&share) };
    assert!(matches!(network.ask(&Ask::Connect(connect)), Say::Connected(_)));
    assert_eq!(network.has_password(), Some(false));
}

#[test]
fn a_unix_computers_shares_are_one_place() {
    let network = Network::new("nfs");
    fs::create_dir(network.home().join("films")).unwrap();
    let at = nfsd::testing::serve(&[("Music", network.home())]).unwrap();
    let films = network.connect(&format!("nfs://{at}/Music/films"), None);
    assert_eq!(films, Say::Connected(format!("/network/{at}:/Music/films")));
    assert_eq!(network.only().protocol.as_deref(), Some("NFS 4.2"));
    assert!(!network.only().is_encrypted);
    let all = network.connect(&format!("nfs://{at}"), None);
    assert_eq!(all, Say::Connected(format!("/network/{at}:")));
    let network = network.again();
    let nothing = network.connect(&format!("nfs://{at}/None"), None);
    assert_eq!(nothing, Say::Failed(Why::NoFolder));
    assert_eq!(network.names(&format!("nfs://{at}")).unwrap(), ["Music"]);
}

#[test]
fn a_computer_that_is_not_there_is_told_from_one_that_does_not_share() {
    let network = Network::new("away");
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    for to in [format!("smb://{closed}/x"), format!("nfs://{closed}"), format!("dana@{closed}:")] {
        let to = to.replace(&format!("dana@{closed}:"), &format!("sftp://dana@{closed}"));
        assert_eq!(network.connect(&to, None), Say::Failed(Why::NotOffered), "{to}");
    }
    let nobody = network.connect("smb://no-such-computer.invalid/x", None);
    assert_eq!(nobody, Say::Failed(Why::NoComputer));
    assert_eq!(network.connect("smb://nas", None), Say::Failed(Why::NoFolder));
}

/// How an SSH server signs people in.
#[derive(Clone)]
struct Ssh {
    host_key: PrivateKey,
    /// Its people's keys.
    keys: Vec<String>,
    password: Option<&'static str>,
    /// Whether it asks for the password in a conversation.
    converses: bool,
    /// Whether it lets everybody in who says a name.
    is_open: bool,
    /// The home folder that its SFTP serves, if it does.
    home: Option<PathBuf>,
    channels: Arc<Mutex<BTreeMap<ChannelId, Channel<Msg>>>>,
}

impl Ssh {
    fn new(home: PathBuf) -> Ssh {
        Ssh {
            host_key: key(9),
            keys: Vec::new(),
            password: None,
            converses: false,
            is_open: false,
            home: Some(home),
            channels: Arc::default(),
        }
    }

    /// Serves on the loopback for as long as the tests run.
    fn serve(self) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        self.serve_on(listener);
        at
    }

    fn serve_on(self, listener: TcpListener) {
        listener.set_nonblocking(true).unwrap();
        thread::spawn(move || {
            let runtime =
                tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let mut methods = vec![MethodKind::PublicKey];
            methods.extend(self.password.map(|_| {
                if self.converses { MethodKind::KeyboardInteractive } else { MethodKind::Password }
            }));
            let config = Arc::new(russh::server::Config {
                keys: vec![self.host_key.clone()],
                methods: MethodSet::from(&methods[..]),
                auth_rejection_time: std::time::Duration::ZERO,
                ..russh::server::Config::default()
            });
            runtime.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                while let Ok((stream, _)) = listener.accept().await {
                    let (config, ssh) = (config.clone(), self.clone());
                    tokio::spawn(async move {
                        if let Ok(session) = russh::server::run_stream(config, stream, ssh).await {
                            let _ = session.await;
                        }
                    });
                }
            });
        });
    }

    fn fingerprint(&self) -> String {
        self.host_key.public_key().fingerprint(HashAlg::Sha256).to_string()
    }
}

fn accepts(is_right: bool) -> Result<Auth, russh::Error> {
    Ok(if is_right { Auth::Accept } else { Auth::reject() })
}

impl russh::server::Handler for Ssh {
    type Error = russh::Error;

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        offer: russh::server::PublicKeyOffer<'_>,
    ) -> Result<Auth, russh::Error> {
        accepts(self.keys.contains(&bare(offer.public_key).unwrap()))
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, russh::Error> {
        accepts(user == "dana" && self.keys.contains(&bare(key.public_key).unwrap()))
    }

    async fn auth_none(&mut self, _: &str) -> Result<Auth, russh::Error> {
        accepts(self.is_open)
    }

    async fn auth_password(&mut self, user: &str, word: &str) -> Result<Auth, russh::Error> {
        accepts(user == "dana" && Some(word) == self.password)
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, russh::Error> {
        let Some(mut response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        };
        let word = response.next().unwrap();
        accepts(self.password.map(str::as_bytes) == Some(&word[..]))
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        self.channels.lock().unwrap().insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let Some(home) = self.home.clone().filter(|_| name == "sftp") else {
            return session.channel_failure(channel);
        };
        session.channel_success(channel)?;
        let mut stream = self.channels.lock().unwrap().remove(&channel).unwrap().into_stream();
        let (ours, theirs) = UnixStream::pair().unwrap();
        thread::spawn(move || sftp::testing::serve(&home, theirs));
        ours.set_nonblocking(true).unwrap();
        let mut ours = tokio::net::UnixStream::from_std(ours).unwrap();
        tokio::spawn(async move {
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut ours).await;
        });
        Ok(())
    }
}

/// An address that leads to one server and then to another, as a computer's
/// does which was set up anew.
struct Door {
    at: SocketAddr,
    to: Arc<Mutex<SocketAddr>>,
    streams: Arc<Mutex<Vec<TcpStream>>>,
}

impl Door {
    fn to(server: SocketAddr) -> Door {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let door = Door { at, to: Arc::new(Mutex::new(server)), streams: Arc::default() };
        let (to, streams) = (door.to.clone(), door.streams.clone());
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let server = TcpStream::connect(*to.lock().unwrap()).unwrap();
                for (from, to) in [(&client, &server), (&server, &client)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    // The end of one is the other's.
                    thread::spawn(move || std::io::copy(&mut from, &mut to));
                }
                streams.lock().unwrap().extend([client, server]);
            }
        });
        door
    }

    /// Ends every connection, and leads to `server` from here on.
    fn leads_to(&self, server: SocketAddr) {
        *self.to.lock().unwrap() = server;
        for stream in self.streams.lock().unwrap().drain(..) {
            // The other end may have gone first.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// Connects to `at` as the person would who says that its key is right.
fn meet(network: &Network, at: SocketAddr, sign_in: Option<SignIn>) -> Say {
    let connect = Connect { sign_in, ..to_address(&format!("sftp://{at}")) };
    match network.ask(&Ask::Connect(connect.clone())) {
        Say::HostKey { fingerprint, .. } => {
            network.ask(&Ask::Connect(Connect { host_key: Some(fingerprint), ..connect }))
        }
        said => said,
    }
}

#[test]
fn a_new_ssh_computer_waits_for_the_persons_word_and_is_known_from_then_on() {
    let network = Network::new("ssh");
    fs::create_dir(network.folder.0.join("ssh")).unwrap();
    network.folder.put("ssh/id_ed25519", &file(&key(1), ""));
    fs::write(network.home().join("a"), "").unwrap();
    let mut ssh = Ssh::new(network.home());
    ssh.keys.push(public(&key(1)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    ssh.clone().serve_on(listener);

    let to = to_address(&format!("sftp://{at}"));
    let fingerprint = ssh.fingerprint();
    let new = Say::HostKey {
        fingerprint: fingerprint.clone(),
        kind: "ED25519".into(),
        has_another: false,
    };
    assert_eq!(network.ask(&Ask::Connect(to.clone())), new);
    let other = Some(format!("{fingerprint}x"));
    assert_eq!(network.ask(&Ask::Connect(Connect { host_key: other, ..to.clone() })), new);
    let connect = Connect { host_key: Some(fingerprint), ..to.clone() };
    let home = fs::canonicalize(network.home()).unwrap();
    let seen = format!("/network/dana@{at}:{}", home.display());
    assert_eq!(network.ask(&Ask::Connect(connect)), Say::Connected(seen.clone()));
    let met = fs::read_to_string(network.folder.0.join("ssh/known_hosts")).unwrap();
    let name = format!("[{}]:{}", at.ip(), at.port());
    assert_eq!(met, format!("{name} {}\n", public(&ssh.host_key)));

    let network = network.again();
    assert_eq!(network.ask(&Ask::Connect(to.clone())), Say::Connected(seen));
    let place = network.only();
    assert!(place.is_encrypted);
    assert_eq!(
        place.address,
        Address { user: Some("dana".into()), from_top: true, ..to.clone().to }
    );

    // Another computer at its address, or the same one with a new key.
    network.folder.put("ssh/known_hosts", &format!("# mine\n{name} {}\n", public(&key(3))));
    let network = network.again();
    let file = network.folder.0.join("ssh/known_hosts").to_string_lossy().into_owned();
    let changed = Why::OtherHostKey { fingerprint: ssh.fingerprint(), file, line: 2 };
    assert_eq!(network.ask(&Ask::Connect(to.clone())), Say::Failed(changed.clone()));
    let trusted = Connect { host_key: Some(ssh.fingerprint()), ..to };
    assert_eq!(network.ask(&Ask::Connect(trusted)), Say::Failed(changed));
}

/// A connection that was lost is let go of on the thread of its place, which
/// is not the one that the runtime's tasks run on.
#[test]
fn an_ssh_connection_ends_on_whatever_thread_lets_go_of_it() {
    let network = Network::new("ends");
    let at = Ssh { is_open: true, ..Ssh::new(network.home()) }.serve();
    assert!(matches!(meet(&network, at, None), Say::Connected(_)));
    let way = network.places.way(&to_address(&format!("sftp://dana@{at}")).to);
    let mut opened = network.connector.open(&way, &Given::default()).unwrap();
    assert!(opened.files.list(owner(), ROOT).is_ok());
    drop(opened);
}

#[test]
fn a_sealed_ssh_key_asks_for_its_passphrase() {
    let network = Network::new("sealed");
    fs::create_dir(network.folder.0.join("ssh")).unwrap();
    network.folder.put("ssh/id_ed25519", &file(&key(2), "horse"));
    let mut ssh = Ssh::new(network.home());
    ssh.keys.push(public(&key(2)));
    let at = ssh.serve();
    let key = network.folder.0.join("ssh/id_ed25519").to_string_lossy().into_owned();
    let asks = |is_wrong| Say::Passphrase { key: key.clone(), is_wrong };
    let says = |passphrase: &str| {
        let passphrase = Secret(passphrase.into());
        Some(SignIn::Key { key: key.clone(), passphrase, keep: true })
    };
    assert_eq!(meet(&network, at, None), asks(false));
    assert_eq!(meet(&network, at, says("mule")), asks(true));
    assert!(matches!(meet(&network, at, says("horse")), Say::Connected(_)));
    // Under the name that ssh(1) looks for it by.
    let kept = network.person.secret(&format!("ssh {key}"));
    assert_eq!(kept, Some(Secret("horse".into())));
    assert!(matches!(meet(&network.again(), at, None), Say::Connected(_)));
}

/// A word that was typed and that the computer did not ask for may be wrong,
/// and would then stand in the keyring as right.
#[test]
fn what_did_not_let_the_person_in_is_not_kept() {
    let network = Network::new("open");
    let ssh = Ssh { is_open: true, ..Ssh::new(network.home()) };
    let at = ssh.serve();
    let connected = meet(&network, at, password("dana", "anything", true));
    assert!(matches!(connected, Say::Connected(_)), "{connected:?}");
    fs::create_dir_all(network.folder.0.join("ssh")).unwrap();
    network.folder.put("ssh/id_ed25519", &file(&key(3), ""));
    let mut ssh = Ssh::new(network.home());
    ssh.keys.push(public(&key(3)));
    let key = network.folder.0.join("ssh/id_ed25519").to_string_lossy().into_owned();
    let sign_in = SignIn::Key { key, passphrase: Secret("anything".into()), keep: true };
    let connected = meet(&network, ssh.serve(), Some(sign_in));
    assert!(matches!(connected, Say::Connected(_)), "{connected:?}");
    assert!(network.person.keyring.lock().unwrap().is_empty());
    assert!(!network.connector.secrets.has_typed());
}

#[test]
fn an_ssh_computer_takes_a_password_in_either_way() {
    for converses in [false, true] {
        let network = Network::new(if converses { "converses" } else { "password" });
        let ssh = Ssh { password: Some("horse"), converses, ..Ssh::new(network.home()) };
        let at = ssh.serve();
        assert_eq!(meet(&network, at, None), asks_who("dana", false));
        assert_eq!(meet(&network, at, password("dana", "mule", true)), asks_who("dana", true));
        let right = meet(&network, at, password("dana", "horse", true));
        assert!(matches!(right, Say::Connected(_)), "{right:?}");
        assert!(matches!(meet(&network.again(), at, None), Say::Connected(_)));
    }
}

#[test]
fn an_ssh_computer_that_lets_nobody_in_or_has_no_files_says_so() {
    let network = Network::new("refused");
    let at = Ssh::new(network.home()).serve();
    assert_eq!(meet(&network, at, None), Say::Failed(Why::Refused));
    let ssh = Ssh { password: Some("horse"), home: None, ..Ssh::new(network.home()) };
    let at = ssh.serve();
    let said = meet(&network, at, password("dana", "horse", true));
    assert_eq!(said, Say::Failed(Why::NotOffered));
    assert!(network.person.keyring.lock().unwrap().is_empty());
}

#[test]
fn a_place_is_connected_to_at_the_first_look_and_not_tried_at_each() {
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::later::{Later, Standing};
    use crate::trouble::Trouble;

    let network = Network::new("later");
    fs::write(network.home().join("a"), "").unwrap();
    let at = nfsd::testing::serve(&[("Music", network.home())]).unwrap();
    let way = network.places.way(&to_address(&format!("nfs://{at}")).to);
    let standing = Standing::new(network.places.followers().clone());
    let tries = Arc::new(AtomicU32::new(0));
    let tried = tries.clone();
    let connect = Box::new(move || {
        tried.fetch_add(1, Ordering::SeqCst);
        Err(Trouble::Failed(Why::NoAnswer))
    });
    let mut later = Later::new(owner(), standing.clone(), connect);
    assert_eq!(later.keeps(), KEEPS);
    assert_eq!(later.attributes(owner(), ROOT).unwrap().perm, 0o700);
    assert_eq!((standing.stands().state, tries.load(Ordering::SeqCst)), (State::Waiting, 0));
    for _ in 0..3 {
        assert_eq!(later.list(owner(), ROOT), Err(libc::EHOSTUNREACH));
    }
    assert_eq!((standing.stands().state, tries.load(Ordering::SeqCst)), (State::Unreachable, 1));
    // The person connects to it, and it goes on with that at once.
    let opened = || network.connector.open(&way, &Given::default()).unwrap();
    assert!(standing.hand(opened()).is_ok());
    assert_eq!(names(&mut later), ["Music"]);
    assert_eq!(standing.stands().state, State::Connected);
    assert!(standing.hand(opened()).is_err(), "it has its own");
    later.end();
}

#[test]
fn a_place_that_does_not_let_the_person_in_again_says_so_and_is_not_called_connected() {
    use crate::later::{Later, Standing};
    use crate::trouble::Trouble;

    let network = Network::new("asks-again");
    fs::write(network.home().join("a"), "").unwrap();
    let ssh = |word, host_key| {
        Ssh { password: Some(word), host_key: key(host_key), ..Ssh::new(network.home()) }.serve()
    };
    let first = ssh("horse", 9);
    let door = Door::to(first);
    let said = meet(&network, door.at, password("dana", "horse", true));
    assert!(matches!(said, Say::Connected(_)), "{said:?}");

    let way = network.places.way(&to_address(&format!("sftp://dana@{}", door.at)).to);
    let opened = network.connector.open(&way, &Given::default()).unwrap();
    let standing = Standing::new(network.places.followers().clone());
    assert!(standing.hand(opened).is_ok());
    let mut later = Later::new(owner(), standing.clone(), Box::new(|| unreachable!()));
    let mut looks = || (later.list(owner(), ROOT).map(drop), standing.stands().state);
    assert_eq!(looks(), (Ok(()), State::Connected));
    // Its password is another by now.
    door.leads_to(ssh("mule", 9));
    assert_eq!(looks(), (Err(libc::EACCES), State::AsksWho));
    // It is let in again as before, and nobody has to do anything.
    door.leads_to(first);
    assert_eq!(looks(), (Ok(()), State::Connected));
    // Its key is another one. Asking to connect tells the person.
    door.leads_to(ssh("horse", 3));
    assert_eq!(looks(), (Err(libc::EACCES), State::Unreachable));
    let said = network.connector.open(&way, &Given::default()).err();
    assert!(matches!(said, Some(Trouble::Failed(Why::OtherHostKey { .. }))), "{said:?}");
}
