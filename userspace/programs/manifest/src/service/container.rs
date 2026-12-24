// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container as a service (ADR 0646): a service file's `[container]`
//! table, version 3 of the format, and the Podman command line Spark
//! runs for it.
//!
//! `service check` and Spark read the table through [`ContainerFile`], so
//! a file that reads here starts. [`arguments`] builds the command line in
//! one place for Spark, which runs it, and `service status`, which shows
//! it; what else Spark gives Podman is here too, so that it is tested on
//! the host: the places of the view ([`container_places`]), the folders
//! Spark makes ([`container_folders`]), Podman's environment
//! ([`container_environment`]) and the wait at a stop ([`stop_wait`]). A
//! mistake in the table is a [`Problem`] about the key, as in the rest of
//! the file; `service check` prints it with the line.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Deserialize;
use serde::de::Deserializer;

use super::image::{self, Fault};
use super::{Environment, Permissions, Place, Problem, Service, within};

/// The folder of the Podman bundle, installed for everyone (ADR 0641).
pub const PODMAN_BUNDLE: &str = "/applications/io.podman.podman";

/// The Podman bundle's program, which a container service runs in place
/// of a program: the program in the bundle's sealed folder, as bundled
/// names a bundle's service's program. `/applications/commands/podman`
/// leads to bundle(1), which asks bundled, whose socket no service's view
/// holds, and the person, whom no service has, before it runs Podman.
pub const PODMAN: &str = "/applications/io.podman.podman/bin/podman";

/// Why a container service does not start on a machine without the
/// Podman bundle installed for everyone: what Spark says once, and
/// `service status` after it.
pub const PODMAN_MISSING: &str =
    "install Podman for everyone (bundle install io.podman.podman --for-everyone)";

/// What a container service's view holds beyond [`super::ALWAYS`], as
/// that is: places, whether the service may change them, and what each
/// is for, which a refusal names (see [`Service::check_container_places`]).
///
/// - The Podman bundle's folder, read-only: `podman`, and the settings
///   in `share/containers` it reads beside itself, are in it.
/// - `/devices/fuse`: linuxd serves the `/proc` and `/sys` that Linux
///   programs in a container read through it, and Hull opens it for
///   linuxd.
///
/// What else Podman and Hull need is in [`super::ALWAYS`] already:
/// `/system/commands` holds hull, hull-monitor, hull-network, hull-dns and
/// linuxd, which Podman finds there (`helper_binaries_dir`,
/// `conmon_path`, the `hull` runtime); `/system/settings` holds
/// `/etc/containers`, Podman's settings and the networks that root made
/// with `podman network create`, which a service reads and does not
/// change; and `/devices/shm` is the containers' shared memory. A
/// container service has no terminal: its view holds neither
/// `/devices/pts` nor `/devices/ptmx`, and Hull mounts an empty folder at
/// the container's `/dev/pts` then, and leaves out of its `/dev` the
/// default devices the service has not (`full`, `tty`, `ptmx`). The
/// service's state folder, [`state_folder`], and live folder,
/// [`live_folder`], depend on its name, and a service without an account
/// adds [`CONTAINER_ROOT`] and Hull's state ([`hull_state`]);
/// [`container_places`] gives the places and [`container_folders`] the
/// folders Spark makes.
pub const CONTAINER_ALWAYS: &[(&str, bool, &str)] = &[
    (PODMAN_BUNDLE, false, "Podman's program and settings"),
    ("/devices/fuse", true, "the /proc and /sys that linuxd serves to the container"),
];

/// The folder of root's networks' run files, which Spark makes, as its
/// views make no folder that deep in `/system/live` (see
/// [`container_folders`]).
const ROOT_NETWORKS: &str = "/system/live/containers/networks";

/// Where Hull keeps root's state, and so where Podman's cleanup, which
/// passes Hull no `--root`, looks for a container.
pub const HULL_STATE: &str = "/system/state/hull";

/// What a container service without an account holds beside
/// [`CONTAINER_ALWAYS`]: the places Podman and Hull share between all of
/// root's containers, each read-write, since they keep one copy of
/// each for the machine. Hull's state, which would be the third, is not
/// shared: see [`hull_state`].
///
/// - `/system/live/containers/networks`: the run folder of root's
///   networks, with their address database, which every root Podman
///   shares so that no two containers are given one address. A person's
///   is beneath their run root, as the service's is with an account.
/// - `/system/live/lock`: `/run/lock`, where root's Podman takes the
///   networks' lock, `netavark.lock`, for the same reason. With an
///   account, the lock is in the service's own storage.
pub const CONTAINER_ROOT: &[(&str, bool, &str)] = &[
    (ROOT_NETWORKS, true, "the networks' address database, which all of root's Podmans share"),
    ("/system/live/lock", true, "the networks' lock, which all of root's Podmans share"),
];

/// How long Spark waits, beyond `stop.timeout`, for a container service
/// to end after its stop signal, in seconds.
///
/// Foreground `podman run` passes the stop signal to the container and
/// enforces no timeout: `--stop-timeout` applies to `podman stop`, which
/// Spark does not run. The margin helps a container that ends within
/// `stop.timeout`: Podman then runs hull-network to take it off its
/// network, has Hull remove it and removes its layer (`--rm`), each a
/// program of its own, and Spark's wait covers them, so that ending
/// Podman's domain does not leave the container's address taken in the
/// networks' database. A container that ignores its signal is ended with
/// the service's domain at `stop.timeout` plus this margin, and the next
/// start's `--replace` removes what remained; its address stays taken
/// until then.
pub const STOP_MARGIN: u32 = 10;

/// The folder of the states of the container services, each in a folder
/// of its name: root's, and open to search, so that a service with an
/// account reaches its own folder in it. Spark gives it [`STATES_MODE`] at
/// each start of a container service, as a root Podman that loads an image
/// into a service's storage before the service first starts makes it, with
/// Podman's 0700.
pub const STATES: &str = "/system/state/services";
/// The mode of [`STATES`].
pub const STATES_MODE: u16 = 0o755;

/// What `network` may not say: Podman's network modes, which are not a
/// network made by `podman network create`.
const NETWORK_MODES: &[&str] = &["host", "private", "bridge", "pasta", "slirp4netns"];

/// A container service's `[container]`, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    /// The image, a full reference: a registry, a path, a tag and a
    /// digest that pins it.
    pub image: String,
    /// The command it runs in place of the image's own, when not empty.
    pub command: Vec<String>,
    /// The ports it publishes on the machine.
    pub publish: Vec<Publish>,
    /// What it mounts.
    pub volumes: Vec<Volume>,
    /// More of the container's environment, by name.
    pub environment: Vec<(String, String)>,
    /// The network it is on: `none`, or a network made by `podman network
    /// create`; none for the default network, which a file may also say
    /// as `default`.
    pub network: Option<String>,
    /// When Podman pulls the image.
    pub pull: Pull,
    /// The person whose folders the machine's paths in `volumes` may be:
    /// no part of the way to one may belong to an account other than root
    /// and this one (ADR 1156). `service add` writes who asked for the
    /// service; none in a file that says nothing of it.
    pub asker: Option<String>,
}

impl Container {
    /// Whether the machine's folder or file at `path` is one it mounts.
    pub fn mounts(&self, path: &str) -> bool {
        self.volumes.iter().any(|volume| volume.source == path)
    }
}

/// A transport protocol of a published port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// TCP, which a port without a protocol is.
    Tcp,
    /// UDP.
    Udp,
}

/// A published port: `HOST:CONTAINER[/udp]` or `ADDRESS:HOST:CONTAINER[/udp]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Publish {
    /// The address it listens on, when not on every one.
    pub address: Option<IpAddr>,
    /// The machine's port, which `network.listen` names.
    pub host: u16,
    /// The container's port.
    pub container: u16,
    /// Its protocol.
    pub protocol: Protocol,
}

impl fmt::Display for Publish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.address {
            Some(IpAddr::V4(address)) => write!(f, "{address}:")?,
            Some(IpAddr::V6(address)) => write!(f, "[{address}]:")?,
            None => {}
        }
        write!(f, "{}:{}", self.host, self.container)?;
        match self.protocol {
            Protocol::Tcp => Ok(()),
            Protocol::Udp => f.write_str("/udp"),
        }
    }
}

/// A mount: `SOURCE:DESTINATION[:ro]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// An absolute path of the machine, or the name of a volume that
    /// lives in the service's storage.
    pub source: String,
    /// The absolute path in the container.
    pub destination: String,
    /// Whether the container may not change it.
    pub read_only: bool,
}

impl fmt::Display for Volume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.source, self.destination)?;
        if self.read_only { f.write_str(":ro") } else { Ok(()) }
    }
}

/// When Podman pulls the image: Podman's `--pull`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pull {
    /// When the machine does not have it.
    #[default]
    Missing,
    /// At each start.
    Always,
    /// Never: the image must be there.
    Never,
}

impl Pull {
    const WORDS: &[&str] = &["missing", "always", "never"];

    /// The word a file says it with, which Podman's `--pull` takes too.
    pub fn name(self) -> &'static str {
        Self::WORDS[self as usize]
    }
}

/// `[container]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ContainerFile {
    image: String,
    #[serde(default)]
    command: Vec<String>,
    #[serde(default)]
    publish: Vec<String>,
    #[serde(default)]
    volumes: Vec<String>,
    #[serde(default)]
    environment: Environment,
    network: Option<String>,
    #[serde(default, deserialize_with = "pull")]
    pull: Pull,
    asker: Option<String>,
}

fn pull<'de, D: Deserializer<'de>>(d: D) -> Result<Pull, D::Error> {
    Ok([Pull::Missing, Pull::Always, Pull::Never][super::word(d, "container.pull", Pull::WORDS)?])
}

impl ContainerFile {
    /// The container the table says, checked against the file's
    /// permissions: each published host port is one `network.listen`
    /// names, and each mount's source is a place the file names.
    pub(super) fn check(self, permissions: &Permissions) -> Result<Container, Problem> {
        check_image(&self.image)?;
        if let Some(bad) = self.command.iter().find(|word| word.contains('\0')) {
            return Err(Problem::about(
                "container.command",
                format!("the word `{}` of container.command holds a NUL", bad.escape_debug()),
            ));
        }
        if let Some(network) = &self.network {
            check_network(network)?;
        }
        if let Some(asker) = &self.asker {
            super::check_account(asker).map_err(|why| {
                Problem::about("container.asker", format!("container.asker: {why}"))
            })?;
        }
        let publish = self
            .publish
            .iter()
            .map(|text| check_publish(text, permissions))
            .collect::<Result<Vec<_>, _>>()?;
        if self.network.as_deref() == Some("none") && !publish.is_empty() {
            return Err(Problem::about(
                "container.publish",
                "container.publish needs a network, and container.network is \"none\"",
            )
            .with_fix("leave container.network out"));
        }
        if let Some(again) = publish.iter().enumerate().find_map(|(at, one)| {
            publish[..at].iter().any(|other| same_port(other, one)).then_some(one)
        }) {
            return Err(Problem::about(
                "container.publish",
                format!("container.publish names port {} twice", again.host),
            ));
        }
        let volumes = self
            .volumes
            .iter()
            .map(|text| check_volume(text, permissions))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Container {
            image: self.image,
            command: self.command,
            publish,
            volumes,
            environment: self.environment.0,
            network: self.network.filter(|network| network != "default"),
            pull: self.pull,
            asker: self.asker,
        })
    }
}

/// Checks that `image` is a reference in full.
fn check_image(image: &str) -> Result<(), Problem> {
    let shown = image.escape_debug();
    match image::check(image) {
        Ok(()) => Ok(()),
        Err(Fault::ShortName) => {
            let full = if image.contains('/') {
                format!("docker.io/{image}")
            } else {
                format!("docker.io/library/{image}")
            };
            Err(Problem::about(
                "container.image",
                format!(
                    "container.image `{shown}` is a short name, and a service names its image in \
                     full: a short name's resolution can ask a question, and Spark cannot \
                     answer one"
                ),
            )
            .with_fix(format!("write the registry too, such as `{}`", full.escape_debug())))
        }
        Err(Fault::NoTag) => Err(Problem::about(
            "container.image",
            format!("container.image `{shown}` names no tag"),
        )
        .with_fix("add :TAG, or @sha256:DIGEST to pin it")),
        Err(Fault::Malformed(why)) => Err(Problem::about(
            "container.image",
            format!("container.image `{shown}` is not an image reference: {why}"),
        )
        .with_fix("write it as REGISTRY/PATH:TAG, with @sha256:DIGEST to pin it")),
    }
}

/// Checks `network`: `"default"`, `"none"`, or the name of a network that
/// `podman network create` made.
fn check_network(network: &str) -> Result<(), Problem> {
    let shown = network.escape_debug();
    if NETWORK_MODES.contains(&network) {
        return Err(Problem::about(
            "container.network",
            format!(
                "container.network `{shown}` is one of Podman's network modes, which a service \
                 does not take"
            ),
        )
        .with_fix("name \"default\", \"none\" or a network made by `podman network create`"));
    }
    if matches!(network, "default" | "none") || is_name(network) {
        return Ok(());
    }
    Err(Problem::about(
        "container.network",
        format!("container.network `{shown}` is not \"default\", \"none\" or a network's name"),
    )
    .with_fix("a name is letters, digits, `_`, `.` and `-`, starting with a letter or digit"))
}

/// Whether two published ports are the same one on the machine.
fn same_port(a: &Publish, b: &Publish) -> bool {
    (a.address, a.host, a.protocol) == (b.address, b.host, b.protocol)
}

/// A name Podman gives a network or a volume.
fn is_name(name: &str) -> bool {
    name.bytes().next().is_some_and(|first| first.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// A port from 1 to 65535, written in digits.
fn port(text: &str) -> Option<u16> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok()).flatten().filter(|p| *p > 0)
}

/// The forms `publish` takes, for an error.
const PUBLISH_FORMS: &str =
    "write HOST:CONTAINER or ADDRESS:HOST:CONTAINER, each with /udp for UDP";

/// One item of `publish`, which must be a port `network.listen` names.
fn check_publish(text: &str, permissions: &Permissions) -> Result<Publish, Problem> {
    let wrong = |why: String| {
        Problem::about(
            "container.publish",
            format!("container.publish `{}` {why}", text.escape_debug()),
        )
        .with_fix(PUBLISH_FORMS)
    };
    let publish = Publish::parse(text).map_err(wrong)?;
    let listened = permissions
        .network
        .listen
        .iter()
        .any(|ports| ports.first <= publish.host && publish.host <= ports.last);
    if !listened {
        let host = publish.host;
        return Err(Problem::about(
            "container.publish",
            format!(
                "container.publish `{}` publishes port {host}, which network.listen does not \
                 name",
                text.escape_debug()
            ),
        )
        .with_fix(format!("add {host} to network.listen")));
    }
    Ok(publish)
}

impl Publish {
    /// Reads one item of `publish`: Podman's `HOST:CONTAINER[/tcp|/udp]`
    /// and `ADDRESS:HOST:CONTAINER[/tcp|/udp]`, whose address is IPv4 or
    /// IPv6 in brackets. A range of ports is not taken, and no part may
    /// be left empty for Podman to choose.
    fn parse(text: &str) -> Result<Publish, String> {
        let (ports, protocol) = match text.rsplit_once('/') {
            None => (text, Protocol::Tcp),
            Some((ports, "tcp")) => (ports, Protocol::Tcp),
            Some((ports, "udp")) => (ports, Protocol::Udp),
            Some((_, other)) => {
                return Err(format!(
                    "ends in /{}, and a protocol is /tcp or /udp",
                    other.escape_debug()
                ));
            }
        };
        let (address, ports) = if let Some(bracketed) = ports.strip_prefix('[') {
            let Some((inside, ports)) = bracketed.split_once("]:") else {
                return Err("opens a `[` that no `]:` closes".into());
            };
            let address = inside.parse::<Ipv6Addr>().map_err(|_| {
                format!("has `{}` in brackets, which is no IPv6 address", inside.escape_debug())
            })?;
            (Some(IpAddr::V6(address)), ports)
        } else if ports.matches(':').count() > 2 {
            return Err("has more colons than ADDRESS:HOST:CONTAINER".into());
        } else if ports.matches(':').count() == 2 {
            let Some((address, ports)) = ports.split_once(':') else {
                return Err("has no colon between the host's port and the container's".into());
            };
            let address = address.parse::<Ipv4Addr>().map_err(|_| {
                format!("has `{}` where an IPv4 address goes", address.escape_debug())
            })?;
            (Some(IpAddr::V4(address)), ports)
        } else {
            (None, ports)
        };
        let Some((host, container)) = ports.split_once(':') else {
            return Err("has no colon between the host's port and the container's".into());
        };
        if host.contains('-') || container.contains('-') {
            return Err("holds a range of ports, which is not taken: name each port".into());
        }
        let number = |what: &str, text: &str| {
            port(text).ok_or_else(|| {
                format!(
                    "has `{}` for {what} port, which is a number from 1 to 65535",
                    text.escape_debug()
                )
            })
        };
        Ok(Publish {
            address,
            host: number("the host's", host)?,
            container: number("the container's", container)?,
            protocol,
        })
    }
}

/// One item of `volumes`, whose source is exactly a place the file names
/// or a named volume. Hull follows links in a bind source, so a source
/// below a place, which the container's own mount can have replaced with
/// a link, could reach anything the view holds.
fn check_volume(text: &str, permissions: &Permissions) -> Result<Volume, Problem> {
    let shown = text.escape_debug();
    let wrong = |why: String| {
        Problem::about("container.volumes", format!("container.volumes `{shown}` {why}"))
            .with_fix("write SOURCE:DESTINATION or SOURCE:DESTINATION:ro")
    };
    let volume = Volume::parse(text).map_err(wrong)?;
    if !volume.source.starts_with('/') {
        return Ok(volume);
    }
    let source = &volume.source;
    let places = permissions.places();
    match places.iter().find(|place: &&Place| place.path == *source) {
        Some(place) if !place.write && !volume.read_only => Err(Problem::about(
            "container.volumes",
            format!(
                "container.volumes `{shown}` mounts {source}, which the service may only read \
                 (files.read), so the container may not change it"
            ),
        )
        .with_fix(format!("add :ro, or move {source} to files.read-write"))),
        Some(_) => Ok(volume),
        None => {
            let below = places.iter().find(|place| within(source, &place.path));
            let why = match below {
                Some(place) => format!(
                    "is below {}, a place the file names, but is not one itself: Hull follows \
                     links in a mount's source, so a folder below a place could be replaced \
                     with a link to anything the view holds",
                    place.path
                ),
                None => "is not a place the file names (files.read, files.read-write, \
                         files.mount or files.shared)"
                    .to_owned(),
            };
            Err(Problem::about(
                "container.volumes",
                format!("container.volumes `{shown}` mounts {source}, which {why}"),
            )
            .with_fix(format!(
                "name {source} itself in files.read, with :ro on the volume, or in \
                 files.read-write"
            )))
        }
    }
}

impl Volume {
    /// Reads one item of `volumes`: `SOURCE:DESTINATION`, with `:ro` to
    /// keep the container from changing it. The source is an absolute
    /// path, or a name Podman keeps a volume under in the service's
    /// storage; a relative path would be taken from a folder that no
    /// service has.
    fn parse(text: &str) -> Result<Volume, String> {
        let (source, destination, read_only) = match text.split(':').collect::<Vec<_>>()[..] {
            [source, destination] => (source, destination, false),
            [source, destination, "ro"] => (source, destination, true),
            [_, _, option] => {
                return Err(format!(
                    "has the option `{}`, and only `ro` is taken",
                    option.escape_debug()
                ));
            }
            _ => return Err("is not SOURCE:DESTINATION, with no other colon".into()),
        };
        let path_is_clean = |path: &str| {
            !path.contains('\0') && path.split('/').skip(1).all(|part| part != "." && part != "..")
        };
        if source.starts_with('/') {
            if !path_is_clean(source) {
                return Err("has a source with `.` or `..` in it, or a NUL".into());
            }
        } else if !is_name(source) {
            return Err(format!(
                "has `{}` for a source, which is neither an absolute path nor the name of a volume",
                source.escape_debug()
            ));
        }
        if !destination.starts_with('/') || !path_is_clean(destination) {
            return Err(format!(
                "has `{}` for a destination, which is an absolute path in the container",
                destination.escape_debug()
            ));
        }
        Ok(Volume { source: source.to_string(), destination: destination.to_string(), read_only })
    }
}

/// The folder of the state of the service `name`: where Podman keeps its
/// images, containers and volumes (`STATE/storage`), which Spark makes
/// as it does for `files.read-write`.
pub fn state_folder(name: &str) -> String {
    format!("{STATES}/{name}")
}

/// The live folder of an account's services, which bundled's services
/// name in `files.read-write` and Podman keeps a person's network address
/// database in (`XDG_RUNTIME_DIR`).
pub fn account_live_folder(account: &str) -> String {
    format!("/system/live/services/{account}")
}

/// The live folder of the container service `name`, which has an
/// `account` or not: where Podman keeps what goes at shutdown
/// (`LIVE/storage`, `LIVE/libpod`) and Hull the service's containers
/// (`LIVE/hull`, without an account). Each container service has a folder
/// of its own, so that no two share Podman's run root and temporary
/// folder: a root service's is below `/system/live/containers`, which no
/// other program uses, and an account's below the account's own live
/// folder, which every service of the account shares.
pub fn live_folder(name: &str, account: Option<&str>) -> String {
    match account {
        Some(account) => format!("{}/containers/{name}", account_live_folder(account)),
        None => format!("/system/live/containers/services/{name}"),
    }
}

/// The place of the view that holds the live folder of the container
/// service `name`: the account's live folder, which holds Podman's
/// network address database too, or the live folder itself.
fn live_place(name: &str, account: Option<&str>) -> String {
    account.map_or_else(|| live_folder(name, None), account_live_folder)
}

/// What is attached at [`HULL_STATE`] in the view of the container
/// service `name`, if anything: a folder of its own for the service
/// without an account, `LIVE/hull`. Hull keeps root's state in
/// [`HULL_STATE`], the folder of every root container on the machine,
/// with the sockets of their keepers, which accept `exec`; with only the
/// service's folder there, Hull keeps the service's containers in it, and
/// Podman's cleanup, which passes Hull no `--root`, finds them. A service
/// with an account runs Hull as the account, which keeps its state in its
/// home.
pub fn hull_state(name: &str, service: &Service) -> Option<String> {
    (service.container.is_some() && service.account.is_none())
        .then(|| format!("{}/hull", live_folder(name, None)))
}

/// A place of the view that is not the file's, with what it is for.
struct Reserved {
    path: String,
    why: &'static str,
    /// Whether a file may name the same path, which [`join_places`] joins
    /// to the container's, and not only a path beside it.
    joined: bool,
}

/// What the view of the container service `name` holds that its file does
/// not name, each with what it is for: [`container_places`], and what
/// Spark attaches at [`HULL_STATE`].
fn reserved(name: &str, service: &Service) -> Vec<Reserved> {
    let account = service.account.as_deref();
    let entry = |path: &str, why: &'static str| Reserved { path: path.into(), why, joined: true };
    let mut all: Vec<Reserved> =
        CONTAINER_ALWAYS.iter().map(|&(path, _, why)| entry(path, why)).collect();
    all.push(entry(
        &state_folder(name),
        "the service's state, where Podman keeps its images, containers and volumes",
    ));
    all.push(entry(
        &live_place(name, account),
        "the service's live folder, where Podman keeps what goes at shutdown",
    ));
    if account.is_none() {
        all.extend(CONTAINER_ROOT.iter().map(|&(path, _, why)| entry(path, why)));
        all.push(Reserved {
            joined: false,
            ..entry(HULL_STATE, "Hull's state for the service's containers")
        });
    }
    all
}

/// The places of the view of the container service `name`, which has an
/// `account` or not, beyond [`super::ALWAYS`] and its file's own:
/// [`CONTAINER_ALWAYS`], its state folder and its live folder (the
/// account's, with an account, which holds it), read-write, and, without
/// an account, [`CONTAINER_ROOT`]. Hull's state, which [`hull_state`]
/// attaches, is not among them. [`join_places`] adds them to the file's.
pub fn container_places(name: &str, account: Option<&str>) -> Vec<Place> {
    let place = |&(path, write, _): &(&str, bool, &str)| Place { path: path.into(), write };
    let own = [state_folder(name), live_place(name, account)];
    let root = if account.is_none() { CONTAINER_ROOT } else { &[] };
    CONTAINER_ALWAYS
        .iter()
        .map(place)
        .chain(own.into_iter().map(|path| Place { path, write: true }))
        .chain(root.iter().map(place))
        .collect()
}

/// The places of a service's view when its file names `file` and the
/// container needs `container`: each path once, in the file's order and
/// then the container's, changeable if either asks to change it. A path
/// named twice would make Spark's attach fail with `exists` at every
/// start. [`Service::check_container_places`] refuses a place of the file
/// within one of the container's or holding one, so equal paths are the
/// only overlap.
pub fn join_places(mut file: Vec<Place>, container: Vec<Place>) -> Vec<Place> {
    for place in container {
        match file.iter_mut().find(|own| own.path == place.path) {
            Some(own) => own.write |= place.write,
            None => file.push(place),
        }
    }
    file
}

impl Service {
    /// Checks a container service's file places against its own name,
    /// `name`: none may be within a place the container holds or hold one
    /// (the same path is joined, see [`join_places`]), as the view would
    /// hold two places in one.
    ///
    /// # Errors
    ///
    /// Both places and what the container's is for, in plain words.
    pub fn check_container_places(&self, name: &str) -> Result<(), String> {
        if self.container.is_none() {
            return Ok(());
        }
        let files = self.permissions.places();
        for Reserved { path: held, why, joined } in reserved(name, self) {
            for file in files.iter().map(|file| &file.path) {
                if *file == held {
                    if joined {
                        continue;
                    }
                    return Err(format!(
                        "files names {file}, which a container service holds for {why}: leave \
                         {file} out of files"
                    ));
                }
                if within(file, &held) {
                    return Err(format!(
                        "files names {file}, which is within {held}, and a container service \
                         holds {held} for {why}: leave {file} out of files"
                    ));
                }
                if within(&held, file) {
                    return Err(format!(
                        "files names {file}, which holds {held}, and a container service \
                         holds {held} for {why}: leave {file} out of files, or name a folder \
                         in it that does not hold {held}"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The folders Spark makes for the container service `name`, in order,
/// before it builds its view, each the account's if it has one (a folder
/// is made, and given, only when it is not there yet):
///
/// - its state folder, and the folder of Podman's large temporary files in
///   it ([`container_environment`]'s `TMPDIR`);
/// - with an account, the account's live folder, its `containers` folder
///   and the service's live folder in it;
/// - without one, the service's live folder, `LIVE/hull` ([`hull_state`])
///   and the run folder of root's networks, which is deeper in
///   `/system/live` than a view makes a place.
pub fn container_folders(name: &str, account: Option<&str>) -> Vec<String> {
    let state = state_folder(name);
    let tmp = format!("{state}/tmp");
    let live = live_folder(name, account);
    let mut folders = Vec::from([state, tmp]);
    match account {
        Some(account) => {
            let own = account_live_folder(account);
            folders.extend([own.clone(), format!("{own}/containers"), live]);
        }
        None => folders.extend([live.clone(), format!("{live}/hull"), ROOT_NETWORKS.into()]),
    }
    folders
}

/// What Spark adds to the environment of Podman for the container
/// service `name`, as `NAME=value`, where its file's `environment` does
/// not set the name already:
///
/// - `TMPDIR`, `STATE/tmp`: Podman writes an image it pulls or loads
///   there first, which is too large for the memory `/tmp` is in, and its
///   default, `/var/tmp`, is no place of the view.
/// - With an account, Podman runs rootless, and needs a home of its own:
///   `HOME`, the state folder, where it makes `.config` (its
///   `XDG_CONFIG_HOME`, which it must own, and which Spark's `HOME=/`
///   cannot be), and `XDG_RUNTIME_DIR`, the account's live folder, where
///   Podman keeps the networks' address database that all of the
///   account's Podmans share, as a person's `/run/user/UID` does. Podman
///   passes them on to the cleanup it has hull-monitor run at the
///   container's end.
pub fn container_environment(name: &str, service: &Service) -> Vec<String> {
    if service.container.is_none() {
        return Vec::new();
    }
    let state = state_folder(name);
    let mut variables = Vec::from([("TMPDIR", format!("{state}/tmp"))]);
    if let Some(account) = service.account.as_deref() {
        variables.push(("HOME", state));
        variables.push(("XDG_RUNTIME_DIR", account_live_folder(account)));
    }
    variables
        .into_iter()
        .filter(|(variable, _)| service.environment.iter().all(|(set, _)| set != variable))
        .map(|(variable, value)| format!("{variable}={value}"))
        .collect()
}

/// How long Spark waits for the service to end after its stop signal
/// before it ends its domain, in seconds: `stop.timeout`, and for a
/// container [`STOP_MARGIN`] more, for Podman to remove a container that
/// ended within `stop.timeout`.
pub fn stop_wait(service: &Service) -> u32 {
    let margin = if service.container.is_some() { STOP_MARGIN } else { 0 };
    service.stop.timeout + margin
}

/// The name Podman gives the container of the service `name`, so that
/// `podman ps` shows which service one is.
pub fn container_name(name: &str) -> String {
    format!("service-{name}")
}

/// The arguments Spark gives [`PODMAN`] to run the service `name`, and
/// `service status` shows: Podman's `run` in the foreground, in storage
/// of the service's own, its run root and the files it keeps until
/// shutdown (`--tmpdir`) in the live folder, so that the mark of its first
/// run since the machine started is its own and no other Podman's run
/// hides a restart from it. Spark's stop signal reaches the container
/// through Podman, and `--stop-timeout` gives `podman stop` the same time
/// as `[stop]`. `None` for a service that is no container.
pub fn arguments(name: &str, service: &Service) -> Option<Vec<String>> {
    let container = service.container.as_ref()?;
    let storage = |folder: String| format!("{folder}/storage");
    let live = live_folder(name, service.account.as_deref());
    let mut words: Vec<String> = [
        "--root",
        &storage(state_folder(name)),
        "--runroot",
        &storage(live.clone()),
        "--tmpdir",
        &format!("{live}/libpod"),
        "run",
        "--name",
        &container_name(name),
        "--replace",
        "--rm",
        &format!("--pull={}", container.pull.name()),
        "--sdnotify=ignore",
        "--log-driver=passthrough",
        &format!("--stop-timeout={}", service.stop.timeout),
    ]
    .map(str::to_owned)
    .into();
    for publish in &container.publish {
        words.extend(["-p".to_owned(), publish.to_string()]);
    }
    for volume in &container.volumes {
        words.extend(["-v".to_owned(), volume.to_string()]);
    }
    for (variable, value) in &container.environment {
        words.extend(["-e".to_owned(), format!("{variable}={value}")]);
    }
    if let Some(network) = &container.network {
        words.extend(["--network".to_owned(), network.clone()]);
    }
    words.push(container.image.clone());
    words.extend(container.command.iter().cloned());
    Some(words)
}
