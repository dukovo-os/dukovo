// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! encrypt(8)'s key servers (ADR 0984): binds the system's disks, or
//! another LUKS2 volume, to a key server; says how the start reaches it; and
//! has the service `encryption` move the binding on to a server's newer
//! keys. The protocol and the token are the `key-server` crate's; asking at
//! the start is unlock-root(8)'s.
//!
//! When a disk does not open by itself, `encrypt status system` says when
//! each server last answered, and `journal encryption` why not since.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs as _, UdpSocket};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use key_server::{Advertisement, Binding, Error, Place, Request};
use luks::{Secret, Volume};
use netproto::dns;
use root_encryption::members::{self, Member};
use root_encryption::tokens::{Network, Token};
use serde::Serialize;
use zeroize::Zeroizing;

use super::disks::{self, Disks};
use super::system::{self, SYSTEM};
use super::{Options, header, name_of, open, opened_by, refuse_in_use};
use crate::ip::{self, Interface, Kind};
use crate::netd::{self, Setup};
use crate::prompt::{self, Answer};
use crate::sysupdate::place::{self, Root};
use crate::unlock;
use crate::util::{self, Fail, fail};

/// How long a key server has to answer, and a DNS server.
const ASKED: Duration = Duration::from_secs(5);
const LOOKED_UP: Duration = Duration::from_secs(2);

/// When each server last answered, by its address.
const ANSWERED: &str = "/system/state/encryption/key-servers.json";

/// How long a server may be silent before `encrypt status` warns: longer
/// than it is off over a weekend or a holiday's few days.
const SILENT: u64 = 7 * 24 * 60 * 60;

/// The most DNS servers the disks' header holds.
const MOST_DNS: usize = 4;

/// `encrypt key-server add|remove [DEVICE] URL`.
pub(super) fn run(what: &str, device: &str, url: &str, options: &Options) -> Result<i32, Fail> {
    let place = Place::of(url).map_err(fail)?;
    match (what, device) {
        ("add", SYSTEM) => add_system(&place, options),
        ("remove", SYSTEM) => remove_system(&place),
        (_, device) if system::is_the_systems(device) => Err(fail(format!(
            "{device} is the system's disk: leave the device out, which changes all of its disks"
        ))),
        ("add", device) => add_device(device, &place, options),
        (_, device) => remove_device(device, &place, options),
    }
}

/// Whether `binding` is to the server at `place`, however it wrote it.
fn is_to(binding: &Binding, place: &Place) -> bool {
    Place::of(&binding.url).is_ok_and(|other| other == *place)
}

/// The bindings in the header of `volume`.
pub(crate) fn bindings(volume: &Volume) -> Vec<Binding> {
    let tokens = volume.tokens();
    tokens.iter().filter_map(|(_, token)| Binding::read(token).ok().flatten()).collect()
}

/// Those of all of `members`, each once.
fn of_members(members: &[Member]) -> Vec<Binding> {
    let mut all: Vec<Binding> = Vec::new();
    for binding in members.iter().flat_map(|member| bindings(&member.volume)) {
        if !all.contains(&binding) {
            all.push(binding);
        }
    }
    all
}

/// Asks the server at `place` as the running system reaches it.
fn asks(place: &Place) -> impl Fn(&Request) -> Result<Vec<u8>, Error> + '_ {
    |request| {
        let addresses = (place.host.as_str(), place.port)
            .to_socket_addrs()
            .map_err(|err| Error::Unreached(err.to_string()))?;
        let mut why = Error::Unreached("its name has no address".into());
        for address in addresses {
            match place.ask(address.ip(), request, ASKED) {
                Err(err @ Error::Unreached(_)) => why = err,
                answered => return answered,
            }
        }
        Err(why)
    }
}

/// The secret `binding` holds, had with its server's help.
///
/// # Errors
///
/// A sentence that names the server.
pub(crate) fn recover(binding: &Binding) -> Result<Zeroizing<Vec<u8>>, String> {
    let said = |why: &dyn std::fmt::Display| format!("the key server {}: {why}", binding.url);
    let place = Place::of(&binding.url).map_err(|why| said(&why))?;
    binding.recover(asks(&place)).map_err(|err| said(&err))
}

/// A secret for a new binding: 32 random bytes as text, as Clevis keeps
/// what it reads in a shell's variable.
fn new_secret() -> Result<Zeroizing<String>, Fail> {
    let bytes: [u8; 32] =
        sysapi::random::bytes().map_err(|err| fail(format!("no random number: {err}")))?;
    let bytes = Zeroizing::new(bytes);
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(&bytes[..])))
}

/// Gets the server's keys, has the person accept them, and binds a new
/// secret to them that the server is seen to give back.
fn made(
    place: &Place,
    ask: impl Fn(&Request) -> Result<Vec<u8>, Error>,
    options: &Options,
) -> Result<(Binding, Zeroizing<String>), Fail> {
    let url = place.url();
    let wrong = |err: Error| fail(format!("{url}: {err}; is `key-server on` done there?"));
    let answer = ask(&Advertisement::request(None)).map_err(wrong)?;
    let advertisement = Advertisement::read(&answer).map_err(wrong)?;
    accept(&advertisement, &url, options)?;
    let secret = new_secret()?;
    let binding = advertisement.bind(&url, secret.as_bytes()).map_err(wrong)?;
    let again = binding.recover(&ask).map_err(wrong)?;
    if again[..] != *secret.as_bytes() {
        return Err(fail(format!("{url} does not give the secret back: it is not added")));
    }
    Ok((binding, secret))
}

/// Has the keys of the server at `url` compared, unless `--thumbprint` or
/// `--yes` says they were.
fn accept(advertisement: &Advertisement, url: &str, options: &Options) -> Result<(), Fail> {
    if let Some(thumbprint) = &options.thumbprint {
        return if advertisement.has(thumbprint) {
            Ok(())
        } else {
            Err(fail(format!(
                "{url} has no key with the thumbprint {thumbprint}: look at `key-server status` \
                 on that computer"
            )))
        };
    }
    let mut out = io::stdout().lock();
    writeln!(out, "The keys of {url} have these thumbprints:")?;
    for thumbprint in advertisement.thumbprints() {
        writeln!(out, "    {thumbprint}")?;
    }
    writeln!(out, "Compare this with `key-server status` on that computer.")?;
    drop(out);
    if options.yes {
        return Ok(());
    }
    match prompt::ask("Is it the same? [y/N] ", true)? {
        Answer::Line(line) if line.trim_ascii().eq_ignore_ascii_case(b"y") => Ok(()),
        _ => Err(fail("nothing was changed".into())),
    }
}

/// The DNS servers that `resolv`, a resolv.conf, names, but for those of
/// this computer itself, which do not run at the start.
fn dns_servers(resolv: &str) -> Vec<IpAddr> {
    let named = resolv.lines().filter_map(|line| line.strip_prefix("nameserver "));
    let all = named.filter_map(|address| address.trim().parse::<IpAddr>().ok());
    all.filter(|address| !address.is_loopback()).take(MOST_DNS).collect()
}

/// The address of `host` as the start will find it: written out, or from a
/// DNS server. Only IPv4, which is what the start sets up.
fn start_address(host: &str, servers: &[IpAddr]) -> Result<Ipv4Addr, String> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return match address {
            IpAddr::V4(address) => Ok(address),
            IpAddr::V6(_) => {
                Err("the start reaches a key server over IPv4: give its IPv4 address".into())
            }
        };
    }
    if host
        .trim_end_matches('.')
        .rsplit_once('.')
        .is_some_and(|(_, last)| last.eq_ignore_ascii_case("local"))
    {
        return Err(format!(
            "{host} is a name of the local network that the start cannot ask for: give the \
             server's address"
        ));
    }
    for &server in servers {
        let Ok(id) = sysapi::random::bytes() else { break };
        let found = dns::ask(server, 53, host, dns::A, u16::from_le_bytes(id), LOOKED_UP)
            .unwrap_or_default();
        if let Some(IpAddr::V4(address)) = found.first() {
            return Ok(*address);
        }
    }
    Err(format!(
        "no DNS server knows {host}, and the start asks DNS servers alone: give the server's \
         address"
    ))
}

/// How the start is to reach `server`, which the running system reaches
/// from `local`.
///
/// # Errors
///
/// Why the start cannot.
fn way(
    interfaces: &[Interface],
    settings: &[(String, Setup)],
    local: IpAddr,
    server: Ipv4Addr,
    dns: Vec<IpAddr>,
) -> Result<Network, String> {
    let own = |at: IpAddr| {
        let mut all = interfaces.iter().flat_map(|interface| &interface.addresses);
        all.find(|cidr| IpAddr::V4(cidr.ip) == at)
    };
    if server.is_loopback() || own(server.into()).is_some() {
        return Err("that is this computer, whose key server cannot answer while its disk is \
                    locked: use one on another computer"
            .into());
    }
    let on = interfaces
        .iter()
        .find(|interface| interface.addresses.iter().any(|cidr| IpAddr::V4(cidr.ip) == local));
    let on = on.ok_or("no network card leads to the server")?;
    let card = match &on.kind {
        Kind::Card => on,
        Kind::Tunnel | Kind::Loopback => {
            return Err("the way to the server goes through a tunnel, which the start does not \
                        have: use a server on the wired network"
                .into());
        }
        Kind::Vlan { .. } => {
            return Err("the way to the server goes over a VLAN, which the start does not set \
                        up: use a server that a card reaches by itself"
                .into());
        }
        Kind::Bond { ports } | Kind::Bridge { ports } => {
            if on.bonding.iter().any(|(file, value)| *file == "mode" && value == "802.3ad") {
                return Err(format!(
                    "{} is a bond with LACP, whose switch passes nothing to a card on its own: \
                     the start cannot reach the server",
                    on.name
                ));
            }
            let mut ports = ports.iter().filter_map(|name| {
                interfaces.iter().find(|port| port.name == *name && port.kind == Kind::Card)
            });
            ports
                .find(|port| port.carrier)
                .ok_or_else(|| format!("no card of {} has a link", on.name))?
        }
    };
    let setup = netd::setup_of(settings, &on.name, &netd::settings_mac(on));
    let fixed = own(local).filter(|_| !setup.dhcp());
    let address = fixed.map(|cidr| (*cidr, on.router));
    Ok(Network { card: card.own_mac(), address, dns })
}

/// How the start reaches the server at `place`, from the settings and what
/// the cards have now, and the server's address.
fn way_to(place: &Place) -> Result<(Network, IpAddr), String> {
    let resolv = fs::read_to_string(netd::RESOLV).unwrap_or_default();
    let servers = dns_servers(&resolv);
    let server = start_address(&place.host, &servers)?;
    // Connecting a datagram socket sends nothing, and gives the address the
    // kernel's routes would send from.
    let local = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect(SocketAddr::from((server, place.port)))?;
            socket.local_addr()
        })
        .map_err(|err| format!("no way leads to {server}: {}", util::strip_os_error(&err)))?
        .ip();
    let interfaces = ip::read_interfaces(Path::new(ip::INTERFACES), Path::new(ip::ROUTES))
        .map_err(|err| format!("the network cards: {}", util::strip_os_error(&err)))?;
    let text = fs::read_to_string(netd::SETTINGS).unwrap_or_default();
    let settings = netd::parse_settings(&text).0;
    let network = way(&interfaces, &settings, local, server, servers)?;
    Ok((network, server.into()))
}

/// What the header is to say of the network, with the disks `members`:
/// `None` to leave what it says, as while a cable is out.
pub(super) fn network(members: &[Member]) -> Option<Option<Network>> {
    let Some(binding) = of_members(members).into_iter().next() else { return Some(None) };
    let way = Place::of(&binding.url).and_then(|place| way_to(&place));
    match way {
        Ok((network, _)) => Some(Some(network)),
        Err(why) => {
            println!("encrypt: how the start reaches {} stays as it was: {why}", binding.url);
            None
        }
    }
}

fn keep_network(members: &mut [Member], network: &Option<Network>) -> Result<(), Fail> {
    for member in members {
        let mut root = member.root.clone();
        root.network.clone_from(network);
        member.keep_root(root).map_err(|err| fail(format!("the system's disk: {err}")))?;
    }
    Ok(())
}

/// Removes every binding that `which` picks.
fn unbind(member: &mut Member, which: impl Fn(&Binding) -> bool) -> Result<(), Fail> {
    member
        .remove(|token| matches!(token, Token::KeyServer(_, binding) if which(binding)))
        .map_err(|err| fail(format!("{}: {err}", member.name)))
}

/// Binds each of `members` to `binding`, whose secret is `secret`; on a
/// failure none keeps it.
fn bind_all(members: &mut [Member], binding: &Binding, secret: &[u8]) -> Result<(), Fail> {
    for at in 0..members.len() {
        let token = |keyslot| Token::KeyServer(keyslot, Box::new(binding.clone()));
        if let Err(err) = members[at].add(secret, token) {
            for member in &mut members[..at] {
                unbind(member, |other| other == binding)?;
            }
            return Err(fail(format!("{}: {err}", members[at].name)));
        }
    }
    Ok(())
}

fn add_system(place: &Place, options: &Options) -> Result<i32, Fail> {
    let root = place::root()?;
    if !disks::is_encrypted(&root) {
        return Err(fail(
            "the system's disk is not encrypted: `encrypt system` encrypts it first".into(),
        ));
    }
    let bound = of_members(&Disks::of(&root).map_err(fail)?.members);
    if bound.iter().any(|binding| is_to(binding, place)) {
        return Err(fail(format!("the system's disk is bound to {} already", place.url())));
    }
    let (network, address) = way_to(place).map_err(fail)?;
    let ask = |request: &Request| place.ask(address, request, ASKED);
    let (binding, secret) = made(place, ask, options)?;
    let (_, mut disks) = system::open_disks(options)?;
    bind_all(&mut disks.members, &binding, secret.as_bytes())?;
    keep_network(&mut disks.members, &Some(network))?;
    note_answered(&binding.url);
    writeln!(
        io::stdout(),
        "The system's disk opens by itself while {} answers. The passphrase and the recovery key \
         still open it.",
        binding.url
    )?;
    Ok(0)
}

fn not_bound(what: &str, place: &Place, bound: &[Binding]) -> Fail {
    let urls: Vec<&str> = bound.iter().map(|binding| binding.url.as_str()).collect();
    let to = if urls.is_empty() {
        "no key server".to_owned()
    } else {
        format!("{} only", urls.join(" and "))
    };
    fail(format!("{what} is not bound to {}, but to {to}", place.url()))
}

fn remove_system(place: &Place) -> Result<i32, Fail> {
    let root = place::root()?;
    if !disks::is_encrypted(&root) {
        return Err(fail("the system's disk is not encrypted".into()));
    }
    let mut disks = Disks::of(&root).map_err(fail)?;
    let bound = of_members(&disks.members);
    if !bound.iter().any(|binding| is_to(binding, place)) {
        return Err(not_bound("the system's disk", place, &bound));
    }
    for member in &mut disks.members {
        unbind(member, |binding| is_to(binding, place))?;
    }
    if let Some(network) = network(&disks.members) {
        keep_network(&mut disks.members, &network)?;
    }
    writeln!(io::stdout(), "The system's disk is not opened by {} any more.", place.url())?;
    Ok(0)
}

fn add_device(device: &str, place: &Place, options: &Options) -> Result<i32, Fail> {
    let opened = open(device, true)?;
    refuse_in_use(&opened, true)?;
    let mut volume = header(&opened)?;
    let name = name_of(&opened);
    if bindings(&volume).iter().any(|binding| is_to(binding, place)) {
        return Err(fail(format!("{name} is bound to {} already", place.url())));
    }
    let (binding, secret) = made(place, asks(place), options)?;
    let file = options.passphrase_file.as_deref();
    let question = format!("Passphrase that opens {name}: ");
    let (key, _) = opened_by(&opened, &volume, file, &question)?;
    let token = |keyslot| Token::KeyServer(keyslot, Box::new(binding.clone()));
    members::add_with(&mut volume, &opened.file, &key, secret.as_bytes(), token)
        .map_err(|err| fail(format!("{name}: {err}")))?;
    writeln!(
        io::stdout(),
        "`unlock {name}` opens it without a passphrase while {} answers.",
        binding.url
    )?;
    Ok(0)
}

fn remove_device(device: &str, place: &Place, options: &Options) -> Result<i32, Fail> {
    let opened = open(device, true)?;
    refuse_in_use(&opened, true)?;
    let mut volume = header(&opened)?;
    let name = name_of(&opened);
    let bound = bindings(&volume);
    if !bound.iter().any(|binding| is_to(binding, place)) {
        return Err(not_bound(name, place, &bound));
    }
    let file = options.passphrase_file.as_deref();
    let question = format!("Passphrase that opens {name}: ");
    // Only somebody who can open it takes a way to open it away.
    opened_by(&opened, &volume, file, &question)?;
    members::remove_with(
        &mut volume,
        &opened.file,
        |token| matches!(token, Token::KeyServer(_, binding) if is_to(binding, place)),
    )
    .map_err(|err| fail(format!("{name}: {err}")))?;
    writeln!(io::stdout(), "{name} is not opened by {} any more.", place.url())?;
    Ok(0)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn answered() -> BTreeMap<String, u64> {
    let text = fs::read(ANSWERED).ok();
    text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Keeps that the server at `url` answered now; a failure is only said.
fn note_answered(url: &str) {
    let mut all = answered();
    all.insert(url.to_owned(), now());
    let path = Path::new(ANSWERED);
    let written = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| serde_json::to_string(&all).map_err(io::Error::other))
        .and_then(|text| util::replace_whole(path, &text, 0o600));
    if let Err(err) = written {
        println!("encrypt: {ANSWERED}: {err}");
    }
}

/// A key server as `encrypt status system` lists it.
#[derive(Serialize)]
pub(super) struct Server {
    pub url: String,
    /// How many seconds ago it last answered, if that is known.
    pub answered_seconds_ago: Option<u64>,
    /// Whether that is a week or longer.
    pub silent: bool,
}

fn server(url: String, answered: Option<u64>, now: u64) -> Server {
    let ago = answered.map(|at| now.saturating_sub(at));
    Server { url, answered_seconds_ago: ago, silent: ago.is_some_and(|ago| ago >= SILENT) }
}

/// The servers `members` are bound to.
pub(super) fn servers(members: &[Member]) -> Vec<Server> {
    let answered = answered();
    let now = now();
    let urls = of_members(members).into_iter().map(|binding| binding.url);
    urls.map(|url| {
        let at = answered.get(&url).copied();
        server(url, at, now)
    })
    .collect()
}

/// Binds the disks of `root` to the newer keys of `old`'s server, with the
/// secret `old` holds: the new keyslot is there before the old one goes.
fn move_on(root: &Root, old: &Binding, newer: &Advertisement, place: &Place) -> Result<(), String> {
    let said = |err: &dyn std::fmt::Display| err.to_string();
    let secret = old.recover(asks(place)).map_err(|err| said(&err))?;
    let new = newer.bind(&old.url, &secret).map_err(|err| said(&err))?;
    if new.recover(asks(place)).map_err(|err| said(&err))? != secret {
        return Err("its new keys do not give the secret back".into());
    }
    let mut disks = Disks::of(root)?;
    if !disks.is_open() {
        return Err("the machine's own key does not open the disk: restart first".into());
    }
    bind_all(&mut disks.members, &new, &secret).map_err(|err| err.message)?;
    // Every older one of this server, also what a power cut left.
    for member in &mut disks.members {
        unbind(member, |other| other != &new && is_to(other, place)).map_err(|err| err.message)?;
    }
    Ok(())
}

/// Asks each server of the disks of `root` for newer keys, and binds to
/// them. Whether every server answered.
pub(super) fn check(root: &Root) -> bool {
    let bound = match Disks::of(root) {
        Ok(disks) => of_members(&disks.members),
        Err(why) => {
            println!("encrypt: {why}");
            return false;
        }
    };
    let mut all = true;
    for binding in bound {
        let url = &binding.url;
        let Ok(place) = Place::of(url) else { continue };
        match binding.newer(asks(&place)) {
            Ok(newer) => {
                note_answered(url);
                let Some(newer) = newer else { continue };
                match move_on(root, &binding, &newer, &place) {
                    Ok(()) => println!("encrypt: the disks are bound to the new keys of {url}"),
                    Err(why) => println!("encrypt: the new keys of {url} are not used: {why}"),
                }
            }
            Err(err) => {
                println!("encrypt: the key server {url}: {err}");
                all = false;
            }
        }
    }
    all
}

/// Opens `volume` on `device` with the help of a key server it is bound to:
/// the volume key, if one of them gives its secret.
pub(crate) fn open_by_server(volume: &Volume, device: &fs::File) -> Option<luks::VolumeKey> {
    for binding in bindings(volume) {
        let secret = match recover(&binding) {
            Ok(secret) => secret,
            Err(why) => {
                eprintln!("unlock: {why}");
                continue;
            }
        };
        match volume.open(device, Secret::Passphrase(&secret), unlock::memory_kib()) {
            Ok((key, _)) => return Some(key),
            Err(err) => eprintln!("unlock: the key server {}: {err}", binding.url),
        }
    }
    None
}

#[cfg(test)]
mod tests;
