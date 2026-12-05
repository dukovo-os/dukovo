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
//! ([`container_environment`]) and the wait at a stop ([`stop_wait`]). A mistake in the table is a [`Problem`] about the key, as in the
//! rest of the file; `service check` prints it with the line.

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
/// that is: places and whether the service may change them.
///
/// - The Podman bundle's folder, read-only: `podman`, and the settings
///   in `share/containers` it reads beside itself, are in it.
/// - `/devices/fuse`: linuxd serves the `/proc` and `/sys` that Linux
///   programs in a container read through it, and Hull opens it for
///   linuxd.
/// - `/devices/pts`: Podman's configuration of every container mounts
///   devpts at `/dev/pts`, which Hull attaches from the caller's
///   `/devices/pts` and refuses to start the container without. A
///   container's terminal is written, so it is held so.
///
/// What else Podman and Hull need is in [`super::ALWAYS`] already:
/// `/system/commands` holds hull, hull-monitor, hull-network, hull-dns and
/// linuxd, which Podman finds there (`helper_binaries_dir`,
/// `conmon_path`, the `hull` runtime); `/system/settings` holds
/// `/etc/containers`, Podman's settings and the networks that root made
/// with `podman network create`, which a service reads and does not
/// change; and `/devices/shm` is the
/// containers' shared memory. Hull leaves out of a container's `/dev`
/// the default devices the service has not (`full`, `tty`, `ptmx`),
/// which a container without a terminal does without. The service's
/// state folder, [`state_folder`], and live folder, [`live_folder`],
/// depend on its name, and a service without an account adds
/// [`CONTAINER_ROOT`]; [`container_places`] gives them all.
pub const CONTAINER_ALWAYS: &[(&str, bool)] =
    &[(PODMAN_BUNDLE, false), ("/devices/fuse", true), ("/devices/pts", true)];

/// The folder of root's networks' run files, which Spark makes, as its
/// views make no folder that deep in `/system/live` (see
/// [`container_folders`]).
const ROOT_NETWORKS: &str = "/system/live/containers/networks";

/// What a container service without an account holds beside
/// [`CONTAINER_ALWAYS`]: the places Podman and Hull share between all of
/// root's containers, each read-write, since they keep one copy of
/// each for the machine.
///
/// - `/system/state/hull`: Hull's state for root, where each container's
///   folder and keeper socket are. Podman passes Hull no `--root` of a
///   service's own when it cleans a container up after its end (its
///   cleanup command carries no runtime flags), so root's containers,
///   the service's among them, are in Hull's folder for root.
/// - `/system/live/containers/networks`: the run folder of root's
///   networks, with their address database, which every root Podman
///   shares so that no two containers are given one address. A person's
///   is beneath their run root, as the service's is with an account.
/// - `/system/live/lock`: `/run/lock`, where root's Podman takes the
///   networks' lock, `netavark.lock`, for the same reason. With an
///   account, the lock is in the service's own storage.
pub const CONTAINER_ROOT: &[(&str, bool)] =
    &[("/system/state/hull", true), (ROOT_NETWORKS, true), ("/system/live/lock", true)];

/// How long Spark waits, beyond `stop.timeout`, for a container service
/// to end after its stop signal, in seconds. Podman passes the signal to
/// the container, which has `stop.timeout` to end, as `--stop-timeout`
/// gives `podman stop` too; once it has, Podman runs hull-network to take
/// it off its network, has Hull remove it and removes its layer (`--rm`),
/// each a program of its own. Spark's wait ends Podman's domain, which
/// would leave the container's address taken in the networks' database
/// until the next start replaced it, so it waits for a container that
/// ended at the last moment to be removed too.
pub const STOP_MARGIN: u32 = 10;

/// The folder of the states of the services, each in a folder of its name.
const STATES: &str = "/system/state/services/";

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
}

fn pull<'de, D: Deserializer<'de>>(d: D) -> Result<Pull, D::Error> {
    Ok([Pull::Missing, Pull::Always, Pull::Never][super::word(d, "container.pull", Pull::WORDS)?])
}

impl ContainerFile {
    /// The container the table says, checked against the file's
    /// permissions: each published host port is one `network.listen`
    /// names, and each mount's source is a place the view holds.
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

/// One item of `volumes`, whose source is a place of the view or a named
/// volume.
fn check_volume(text: &str, permissions: &Permissions) -> Result<Volume, Problem> {
    let shown = text.escape_debug();
    let wrong = |why: String| {
        Problem::about("container.volumes", format!("container.volumes `{shown}` {why}"))
            .with_fix("write SOURCE:DESTINATION or SOURCE:DESTINATION:ro")
    };
    let volume = Volume::parse(text).map_err(wrong)?;
    if !volume.source.starts_with('/') || permissions.runs_with_your_access {
        return Ok(volume);
    }
    let places = permissions.places();
    let held = places.iter().find(|place: &&Place| within(&volume.source, &place.path));
    match held {
        Some(place) if !place.write && !volume.read_only => Err(Problem::about(
            "container.volumes",
            format!(
                "container.volumes `{shown}` mounts {}, which the service may only read \
                 (files.read), so the container may not change it",
                volume.source
            ),
        )
        .with_fix(format!("add :ro, or move {} to files.read-write", place.path))),
        Some(_) => Ok(volume),
        None => Err(Problem::about(
            "container.volumes",
            format!(
                "container.volumes `{shown}` mounts {}, which is in neither files.read nor \
                 files.read-write",
                volume.source
            ),
        )
        .with_fix(format!(
            "add {} to files.read, with :ro on the volume, or to files.read-write",
            volume.source
        ))),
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
    format!("{STATES}{name}")
}

/// The live folder of the service `name`, which has an `account` or not:
/// where its sockets are made, and Podman keeps what goes at shutdown
/// (`LIVE/storage`).
pub fn live_folder(name: &str, account: Option<&str>) -> String {
    match account {
        Some(account) => format!("/system/live/services/{account}"),
        None => format!("/system/live/{name}"),
    }
}

/// The places of the view of the container service `name`, which has an
/// `account` or not, beyond [`super::ALWAYS`] and its file's own:
/// [`CONTAINER_ALWAYS`], its state and live folders, read-write, and,
/// without an account, [`CONTAINER_ROOT`].
pub fn container_places(name: &str, account: Option<&str>) -> Vec<Place> {
    let place = |&(path, write): &(&str, bool)| Place { path: path.into(), write };
    let own = [state_folder(name), live_folder(name, account)];
    let root = if account.is_none() { CONTAINER_ROOT } else { &[] };
    CONTAINER_ALWAYS
        .iter()
        .map(place)
        .chain(own.into_iter().map(|path| Place { path, write: true }))
        .chain(root.iter().map(place))
        .collect()
}

/// The folders Spark makes for the container service `name`, in order,
/// before it builds its view, each the account's if it has one: its state
/// folder, the folder of Podman's large temporary files in it
/// ([`container_environment`]'s `TMPDIR`), its live folder, and, without an
/// account, the run folder of root's networks, which is deeper in
/// `/system/live` than a view makes a place.
pub fn container_folders(name: &str, account: Option<&str>) -> Vec<String> {
    let state = state_folder(name);
    let tmp = format!("{state}/tmp");
    let mut folders = Vec::from([state, tmp, live_folder(name, account)]);
    if account.is_none() {
        folders.push(ROOT_NETWORKS.into());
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
///   cannot be), and `XDG_RUNTIME_DIR`, the live folder, for what goes at
///   shutdown, as a person's `/run/user/UID` does. Podman passes them on
///   to the cleanup it has hull-monitor run at the container's end.
pub fn container_environment(name: &str, service: &Service) -> Vec<String> {
    if service.container.is_none() {
        return Vec::new();
    }
    let state = state_folder(name);
    let mut variables = Vec::from([("TMPDIR", format!("{state}/tmp"))]);
    if let Some(account) = service.account.as_deref() {
        variables.push(("HOME", state));
        variables.push(("XDG_RUNTIME_DIR", live_folder(name, Some(account))));
    }
    variables
        .into_iter()
        .filter(|(variable, _)| service.environment.iter().all(|(set, _)| set != variable))
        .map(|(variable, value)| format!("{variable}={value}"))
        .collect()
}

/// How long Spark waits for the service to end after its stop signal
/// before it ends its domain, in seconds: `stop.timeout`, and for a
/// container [`STOP_MARGIN`] more, for Podman to remove the container
/// after the container's own `stop.timeout`.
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
