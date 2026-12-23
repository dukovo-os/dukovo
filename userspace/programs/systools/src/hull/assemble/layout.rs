// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a container's view holds, place by place (ADR 0635): the root
//! filesystem, `mounts` in order, the devices, `maskedPaths` and
//! `readonlyPaths`, decided without touching the system so that every
//! rule has a host test. linuxd's own root, the person's with the
//! container's processes as its `/processes`, is laid out here too.
//!
//! A view starts empty, and the kernel attaches nothing beneath a place
//! attached already (radix-directory(2), `attach`). So the root
//! filesystem goes under the view's root (`attach_under`, ADR 0640), and
//! so does the folder of any place with places beneath it (`/dev`'s
//! memory filesystem, the root filesystem's `/etc` under a bind of
//! `/etc/hosts`): the view's folder there shows that folder's names and
//! status and takes new files into it, and the places beneath lie on
//! top, as mounts do on Linux. A folder that its source lacks is the
//! view's own, which takes no new files, and a note says so.
//!
//! A mount's destination follows the root filesystem's links, as runc
//! follows them within the root: a mount at `/var/run/x`, with `/var/run`
//! a link to `/run`, goes at `/run/x`. `/proc` and `/sys` are linuxd's,
//! whose folders Hull does not look in, so a mask or a read-only place
//! beneath them is left out with a note; linuxd serves `/sys/fs/cgroup`
//! beneath its `/sys` already.
//!
//! What a bind's source holds is the container's to change, and a volume
//! may hold a link made to lead a mask or a read-only place to a file of
//! the machine. So a masked or read-only path follows links as a mount's
//! destination does, within the container, and a place beneath a source's
//! folder is opened from that folder ([`Source::Within`]), which no link
//! leads out of, whatever changes after Hull looked.
//!
//! The state folders of a person's containers hold what Hull runs outside
//! a container, their hooks among it, and are the person's, as the
//! container's processes are. So where a bind or the root filesystem holds
//! one, an empty folder lies over it.

use std::collections::{BTreeSet, VecDeque};

pub use manifest::way::{Step, refused_step};

use crate::hull::plan::{DEFAULT_DEVICES, DeviceKind, DevicePlan, MountKind, Plan, clean};
use crate::linux::view::{DEVICES, Mount, TERMINAL_DEVICES};

/// The most directories, attached places and links a view holds, its
/// root included (the kernel's `VIEW_FILES`).
pub const VIEW_FILES: usize = 512;

/// Where a container's `/dev/tty` and `/dev/ptmx` lead: the person's
/// `/devices` with those names alone, at the same path as in their own
/// root.
pub const TERMINAL_FOLDER: &str = "/devices";

/// The ptmx of the person's pseudo-terminals' folder: where the machine
/// has one, every folder of them has its own, the container's `/dev/pts`
/// too, which its `/dev/ptmx` leads to.
const PTS_PTMX: &str = "/devices/pts/ptmx";

/// What a place of the view leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A path beneath the container's root filesystem, with its owners
    /// mapped; empty for the root itself.
    Rootfs(String),
    /// A path of the person's own root: a bind mount's source, or a device
    /// of `/devices`.
    Person(String),
    /// `path`, a relative path, beneath the person's folder at `folder`:
    /// opened from that folder, so that no link in it leads out of it.
    Within { folder: String, path: String },
    /// A folder of the container's linuxd: `proc` or `sys`.
    Linuxd(String),
    /// A memory filesystem of its own: a `tmpfs` or `mqueue` mount, or the
    /// empty folder over a masked one.
    Memory {
        /// The bytes it holds at most, 0 for no limit of its own.
        size: u64,
    },
    /// The container's IPC filesystem: its own with an `ipc` namespace,
    /// the person's `/devices/shm` without one.
    Ipc,
    /// A symbolic link to the target.
    Link(String),
    /// A folder of the person's with only `names` in it
    /// (`attach_names`).
    Names { folder: String, names: Vec<String> },
    /// The container's processes, as its resource domain lists them
    /// (`resource_domain processes`): linuxd's `/processes`.
    Processes,
    /// A folder of pseudo-terminals of its own, with its own `ptmx` and
    /// numbers from 0 (`directory pts_instance`): a devpts mount, as
    /// Linux's `newinstance` makes one.
    Pts,
}

impl Source {
    /// The source of `name` beneath this one, for the sources that have
    /// paths. The person's root is all theirs: what is in it is a path of
    /// its own, and a folder below it is one to stay in.
    fn join(&self, name: &str) -> Option<Source> {
        match self {
            Source::Rootfs(path) if path.is_empty() => Some(Source::Rootfs(name.into())),
            Source::Rootfs(path) => Some(Source::Rootfs(format!("{path}/{name}"))),
            Source::Person(path) if path == "/" => Some(Source::Person(join(path, name))),
            Source::Person(path) => {
                Some(Source::Within { folder: path.clone(), path: name.into() })
            }
            Source::Within { folder, path } => {
                Some(Source::Within { folder: folder.clone(), path: format!("{path}/{name}") })
            }
            Source::Linuxd(path) => Some(Source::Linuxd(format!("{path}/{name}"))),
            Source::Memory { .. }
            | Source::Ipc
            | Source::Link(_)
            | Source::Names { .. }
            | Source::Processes
            | Source::Pts => None,
        }
    }

    /// Whether the source has a folder whose names Hull looks at.
    fn listed(&self) -> bool {
        matches!(self, Source::Rootfs(_) | Source::Person(_) | Source::Within { .. })
    }
}

/// One place to attach: where it is in the view, what it leads to, and
/// whether the container may change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attach {
    /// The path in the view, absolute.
    pub at: String,
    pub source: Source,
    pub write: bool,
    /// Whether it is a folder, which is opened as one.
    pub folder: bool,
    /// Whether the folder goes under the view's folder at `at`
    /// (`attach_under`), with the places beneath it on top.
    pub under: bool,
}

/// What a path of a source is, as the listing of its folder says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// A regular file.
    File,
    /// A character or block device.
    Device,
    /// A symbolic link, with its target.
    Link(String),
    /// A fifo or a socket, which a view cannot hold.
    Other,
}

/// One entry of a folder's listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
}

/// How the layout looks at the root filesystem and the person's files:
/// the system's filesystem for `hull create`, a table for the tests.
pub trait Look {
    /// The entries of the folder `source` names, one of the sources whose
    /// names Hull looks at.
    ///
    /// # Errors
    ///
    /// The folder's path and why it could not be read.
    fn list(&self, source: &Source) -> Result<Vec<Entry>, String>;

    /// What `source` is, `None` if there is nothing there.
    fn kind(&self, source: &Source) -> Option<Kind>;

    /// Whether `source` is a device node of `kind` with these numbers.
    fn is_device(&self, _source: &Source, _kind: DeviceKind, _major: u32, _minor: u32) -> bool {
        false
    }

    /// The path of the person's that `path` leads to, its links followed,
    /// as mount(2) follows a bind source's; `path` itself where nothing
    /// is there to follow, or where [`check_root_binds`] found no link.
    fn follow(&self, path: &str) -> String {
        path.to_string()
    }

    /// What `path` itself is, not followed if it is a link, for
    /// [`check_root_binds`]; `None` if there is nothing there.
    fn step(&self, _path: &str) -> Option<Step> {
        None
    }
}

/// The annotation that names the administrator a root container was made
/// for (ADR 1156): Podman's patch sets it from `SUDO_USER` on a root
/// `create` or `run`, and containers(1) through it.
pub const ASKER: &str = "io.dukovo.asker";

/// The annotation that lists, a line each, the folders and files a root
/// container made for an administrator binds as it was asked to: the
/// sources [`check_root_binds`] checks at each create. Podman's own binds
/// (the container's `hosts`, its secrets, its named volumes) are not in it.
pub const BINDS: &str = "io.dukovo.binds";

/// The sources of [`BINDS`] in `plan`, a line each, if it is a container
/// made for an administrator. What [`check_root_binds`] found on the way to
/// one may be another by the time it is opened, where a container has a
/// folder on that way to write in. So each is opened a part at a time, and
/// a link that has come there is refused, not followed.
pub fn checked_binds(plan: &Plan) -> Option<&str> {
    plan.annotations
        .contains_key(ASKER)
        .then(|| plan.annotations.get(BINDS).map_or("", String::as_str))
}

/// The folders no container is given whole: each holds folders that no
/// container may be given (ADR 1156).
const WHOLE: [&str; 5] = ["/", "/users", "/shared", "/shared/services", "/volumes"];

/// The system's own folders, nothing beneath which a container is given.
/// The snapshots hold what the others held, `/system/state` too.
const SYSTEMS: [&str; 7] =
    ["/system", "/kernel", "/devices", "/processes", "/applications", "/boot", "/snapshots"];

/// The folder of root's checkpoint files, which `containers` restores from
/// ([`refused_place`]).
pub const ROOT_CHECKPOINTS: &str = "/shared/checkpoints";

/// The subvolume of `/system/state`, which tells a system's partition from
/// another volume (ADR 0137).
const STATE: &str = "@state";

/// Why `path`, absolute and clean, may not be given to a container made
/// for the person whose home is `home`, or `None` if it may (ADR 1156):
/// the folders [`WHOLE`] lists, the system's folders and what is beneath
/// them, a system's subvolumes and a disk's snapshots where the volume is
/// mounted, the services' own folders, what people's apps keep (ADR 1099),
/// other people's home folders, and the checkpoint files of root's
/// containers, which a container could change between the check of one and
/// its restore.
pub fn refused_place(path: &str, home: Option<&str>) -> Option<String> {
    if WHOLE.contains(&path) {
        return Some(format!("{path} holds folders that no container may be given"));
    }
    if let Some(system) = SYSTEMS.iter().find(|system| path == **system || beneath(path, system)) {
        return Some(format!("{path} is in {system}, the system's own"));
    }
    if on_volume(path).is_some_and(|(_, rest)| rest.starts_with('@')) {
        return Some(format!("{path} is in a subvolume that the system keeps on that disk"));
    }
    if beneath(path, "/shared/services") {
        return Some(format!("{path} is a service's own folder"));
    }
    if path == ROOT_CHECKPOINTS || beneath(path, ROOT_CHECKPOINTS) {
        return Some(format!("{path} is where the checkpoints of root's containers are"));
    }
    if path == accounts::APP_DATA || beneath(path, accounts::APP_DATA) {
        return Some(format!("{path} is where people's apps keep their data"));
    }
    let own = home.is_some_and(|home| path == home || beneath(path, home));
    if beneath(path, "/users") && !own {
        return Some(format!("{path} is in another person's home folder"));
    }
    None
}

/// The volume of `path`, a clean path in `/volumes`, and the rest of the
/// path, empty for the volume itself.
fn on_volume(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix("/volumes/")?;
    Some(path.split_once('/').unwrap_or((path, "")))
}

/// Why `path`, which [`refused_place`] takes, may not be given whole, or
/// `None` if it may: it is a volume that holds a system, as `there` tells
/// of a path in it.
pub fn refused_volume(path: &str, there: impl Fn(&str) -> bool) -> Option<String> {
    let (_, rest) = on_volume(path)?;
    (rest.is_empty() && there(&join(path, STATE))).then(|| format!("{path} holds a Dukovo system"))
}

/// Checks the bind sources of a container that root makes for the
/// administrator `asker`, of home `home`, as [`BINDS`] lists them (ADR
/// 1156): each is a place [`refused_place`] takes, and each part on the
/// way to it, itself included, passes [`refused_step`], so that no other
/// account can make it lead elsewhere. Podman keeps a source's path and
/// Hull follows it again at every create, which a container's every start
/// is, so the check is made each time.
///
/// # Errors
///
/// The source and why it is refused.
pub fn check_root_binds(
    sources: &str,
    asker: u32,
    home: Option<&str>,
    look: &dyn Look,
) -> Result<(), String> {
    for source in sources.lines().filter(|line| !line.is_empty()) {
        let refused = |why: String| format!("the bind of {source} is refused: {why}");
        if !source.starts_with('/') || clean(source) != source {
            return Err(refused("give a full path with no `.` or `..`".into()));
        }
        let there = |path: &str| look.step(path).is_some();
        if let Some(why) = refused_place(source, home).or_else(|| refused_volume(source, there)) {
            return Err(refused(why));
        }
        let mut at = String::from("/");
        let parts = source.split('/').filter(|part| !part.is_empty());
        for part in std::iter::once("").chain(parts) {
            if !part.is_empty() {
                at = join(&at, part);
            }
            let step = look.step(&at).ok_or_else(|| refused(format!("{at} is not there")))?;
            if let Some(why) = refused_step(&at, step, asker) {
                return Err(refused(why));
            }
        }
    }
    Ok(())
}

/// The whole view: its places in the order to attach them, the lines of
/// `/proc/mounts` that linuxd shows, and what the person is told.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub attaches: Vec<Attach>,
    pub mounts: Vec<Mount>,
    pub notes: Vec<String>,
}

/// A place the plan asks for, before the folders above places are laid
/// out.
#[derive(Clone, Debug)]
struct Place {
    at: String,
    source: Source,
    write: bool,
    folder: bool,
}

/// `name` beneath the absolute path `at`.
fn join(at: &str, name: &str) -> String {
    if at == "/" { format!("/{name}") } else { format!("{at}/{name}") }
}

/// Whether `path` is strictly beneath `at`.
fn beneath(path: &str, at: &str) -> bool {
    if at == "/" {
        return path != "/";
    }
    path.strip_prefix(at).is_some_and(|rest| rest.starts_with('/'))
}

/// The names of `path` below `at`, which it is beneath.
fn below<'a>(path: &'a str, at: &str) -> &'a str {
    if at == "/" { &path[1..] } else { &path[at.len() + 1..] }
}

/// The first name of `path` below `at`, which it is beneath.
fn first_below<'a>(path: &'a str, at: &str) -> &'a str {
    let rest = below(path, at);
    rest.split('/').next().unwrap_or(rest)
}

/// Whether a mount's options make it read-only.
fn read_only(options: &[String]) -> bool {
    options.iter().any(|option| option == "ro")
}

/// What a container's devpts mount is: a folder of pseudo-terminals of
/// its own, which shows the terminals the container makes and no others,
/// numbered from 0, as Linux gives each container a devpts instance. A
/// restore makes each again at its number there (ADR 0957).
fn devpts() -> (Source, &'static str, bool) {
    (Source::Pts, "devpts", true)
}

/// The path of the node of `/devices` that is `device`, by its kind and
/// numbers, the nearest to `/devices` of several. The numbers 0:0 are those
/// of every node that has none, so they name no node. The folder of shared
/// memory is left out, since what is in it people made.
fn node_of(device: &DevicePlan, look: &dyn Look) -> Option<String> {
    if (device.major, device.minor) == (0, 0) {
        return None;
    }
    let mut folders = VecDeque::from([TERMINAL_FOLDER.to_string()]);
    while let Some(folder) = folders.pop_front() {
        for entry in look.list(&Source::Person(folder.clone())).unwrap_or_default() {
            let path = join(&folder, &entry.name);
            match entry.kind {
                Kind::Folder if entry.name != "shm" => folders.push_back(path),
                Kind::Device => {
                    let node = Source::Person(path.clone());
                    if look.is_device(&node, device.kind, device.major, device.minor) {
                        return Some(path);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Lays out the view of `plan`. `bundle` is the bundle's folder, which a
/// relative path is in, and `states` are the folders of containers' states,
/// with no link in them.
///
/// # Errors
///
/// A bind source that is not there or is of a state folder, a device that
/// `/devices` lacks or that is a fifo, a path to mask or to make read-only
/// where Hull cannot, a folder that cannot be listed, or more places than a
/// view holds.
pub fn layout(
    plan: &Plan,
    bundle: &str,
    states: &[String],
    look: &dyn Look,
) -> Result<Layout, String> {
    let in_bundle = |path: &str| {
        if path.starts_with('/') { clean(path) } else { clean(&format!("{bundle}/{path}")) }
    };
    let mut planner =
        Planner { places: Vec::new(), notes: Vec::new(), own_ipc: plan.namespaces.ipc.is_new() };
    let mut mounts = vec![Mount {
        at: "/".into(),
        kind: "rootfs",
        write: !plan.root_read_only,
        source: "rootfs".into(),
    }];
    planner.put("/", Source::Rootfs(String::new()), !plan.root_read_only, true);
    for mount in &plan.mounts {
        let at = planner.resolve(&mount.destination, look);
        if at == "/" {
            planner.notes.push("a mount at / is left out: the root filesystem is there".into());
            continue;
        }
        let write = !read_only(&mount.options);
        // A bind's path as the file names it, links unfollowed: the root
        // that `mountinfo` shows for it.
        let mut bound = None;
        let (source, kind, write) = match &mount.kind {
            MountKind::Proc => (Source::Linuxd("proc".into()), "proc", write),
            MountKind::Sysfs => (Source::Linuxd("sys".into()), "sysfs", write),
            MountKind::Cgroup2 => (Source::Linuxd("sys/fs/cgroup".into()), "cgroup2", write),
            MountKind::Tmpfs { size } => (Source::Memory { size: *size }, "tmpfs", write),
            MountKind::Mqueue => (Source::Memory { size: 0 }, "mqueue", write),
            // Its size is the filesystem's, which is made before the view.
            MountKind::SharedMemory { .. } => (Source::Ipc, "tmpfs", write),
            MountKind::Devpts => devpts(),
            MountKind::Bind { source, read_only, .. } => {
                let path = in_bundle(source);
                bound = Some(path.clone());
                (Source::Person(look.follow(&path)), "bind", !read_only)
            }
        };
        let folder = match &source {
            Source::Person(path) => match look.kind(&source) {
                Some(kind) => kind == Kind::Folder,
                None => {
                    return Err(format!(
                        "config.json: 'mounts' binds {at} from {path}, which is not there"
                    ));
                }
            },
            _ => true,
        };
        if let Source::Person(path) = &source
            && let Some(state) = states.iter().find(|state| path == *state || beneath(path, state))
        {
            return Err(format!(
                "config.json: 'mounts' binds {at} from {path}, which is in {state}, where Hull \
                 keeps containers' state"
            ));
        }
        let shown = bound.unwrap_or_else(|| mount.source.clone());
        mounts.push(Mount { at: at.clone(), kind, write, source: shown });
        planner.put(&at, source, write, folder);
    }
    planner.cover(states, &look.follow(&in_bundle(&plan.root)));
    planner.devices(plan, look)?;
    for (at, target) in LINKS {
        planner.put(at, Source::Link((*target).into()), true, false);
    }
    planner.masks(&plan.masked_paths, look)?;
    planner.read_only(&plan.readonly_paths, look)?;
    planner.drop_unreachable();
    let mut out = Layout { mounts, ..Layout::default() };
    let root = (Source::Rootfs(String::new()), !plan.root_read_only, true);
    planner.emit("/", Some(root), look, &mut out)?;
    out.notes.splice(0..0, planner.notes);
    let used = view_files(&out.attaches);
    if used > VIEW_FILES {
        return Err(format!(
            "the container's view needs {used} places and folders, more than a view holds \
             ({VIEW_FILES}): bind fewer files beside each other"
        ));
    }
    Ok(out)
}

/// The view's directories, places and links that `attaches` make, its
/// root included: each place, and each folder made on the way to one.
fn view_files(attaches: &[Attach]) -> usize {
    let mut made = BTreeSet::new();
    for attach in attaches {
        let mut path = attach.at.as_str();
        while path != "/" && made.insert(path) {
            path = match path.rsplit_once('/') {
                Some(("", _)) | None => "/",
                Some((parent, _)) => parent,
            };
        }
    }
    made.len() + 1
}

/// linuxd's root: the person's own, entry by entry, with the container's
/// processes as its `/processes`, so that linuxd's `/proc` lists them
/// alone (linuxd(8)).
///
/// # Errors
///
/// If the person's root cannot be listed.
pub fn linuxd_root(look: &dyn Look) -> Result<Vec<Attach>, String> {
    let mut attaches = entries(look, "/", &Source::Person("/".into()), true)?;
    attaches.retain(|attach| attach.at != "/processes");
    attaches.push(Attach {
        at: "/processes".into(),
        source: Source::Processes,
        write: false,
        folder: true,
        under: false,
    });
    Ok(attaches)
}

/// The places that show the person's folder `source` at `at` entry by entry:
/// what Hull attaches in its stead when the folder is a view's own, which
/// no view may attach whole, as the folders a service's view makes for the
/// places it attaches are (ADR 0646). Each folder is a place, writable if
/// `write`, each file and device a place to read, and each link a link.
/// A file of the root, as `.hidden` is, is the system's, which the person
/// may read and not change, so it is opened to read: opened to change, it
/// would be refused. In a folder, its files' own owners and modes decide.
///
/// # Errors
///
/// If the folder cannot be listed.
pub fn entries(
    look: &dyn Look,
    at: &str,
    source: &Source,
    write: bool,
) -> Result<Vec<Attach>, String> {
    let mut attaches = Vec::new();
    for entry in look.list(source)? {
        let folder = entry.kind == Kind::Folder;
        let source = match entry.kind {
            Kind::Link(target) => Source::Link(target),
            Kind::Other => continue,
            Kind::Folder | Kind::File | Kind::Device => source
                .join(&entry.name)
                .ok_or_else(|| format!("{source:?} has no entries to attach"))?,
        };
        let at = join(at, &entry.name);
        attaches.push(Attach { at, source, write: write && folder, folder, under: false });
    }
    Ok(attaches)
}

/// The links runc makes in `/dev`.
const LINKS: &[(&str, &str)] = &[
    ("/dev/fd", "/proc/self/fd"),
    ("/dev/stdin", "/proc/self/fd/0"),
    ("/dev/stdout", "/proc/self/fd/1"),
    ("/dev/stderr", "/proc/self/fd/2"),
];

/// What a path of the container is.
enum Found {
    /// There, from this source, of this kind.
    There(Source, Kind),
    /// A folder that the view has of its own, on the way to a place.
    OnTheWay,
    /// Not there, or in a memory filesystem, which is empty.
    Missing,
    /// Beneath linuxd's folder at this path.
    Linuxd(String),
    /// Beneath the folder at this path, which Hull cannot look in.
    Unseen(String),
}

/// The refusal of `path` of `list`, one of `linux`'s lists of paths.
fn refused_list(list: &str, path: &str, why: &str) -> String {
    format!("config.json: 'linux.{list}' has {path}: {why}")
}

/// The refusal of `path` of `list`, beneath the folder at `at` that Hull
/// cannot look in.
fn unseen_list(list: &str, path: &str, at: &str) -> String {
    refused_list(list, path, &format!("Hull cannot reach what is in {at}, only {at} whole"))
}

struct Planner {
    places: Vec<Place>,
    notes: Vec<String>,
    /// Whether the container's IPC filesystem is its own, and so empty.
    own_ipc: bool,
}

impl Planner {
    /// Puts a place at `at`, over one that is there already.
    fn put(&mut self, at: &str, source: Source, write: bool, folder: bool) {
        self.places.retain(|place| place.at != at);
        self.places.push(Place { at: at.into(), source, write, folder });
    }

    /// The place at exactly `at`.
    fn place(&self, at: &str) -> Option<&Place> {
        self.places.iter().find(|place| place.at == at)
    }

    /// The deepest place at or above `path`, with the rest of the path
    /// below it.
    fn covering(&self, path: &str) -> Option<(&Place, String)> {
        self.places
            .iter()
            .filter(|place| place.at == path || beneath(path, &place.at))
            .max_by_key(|place| place.at.len())
            .map(|place| {
                let rest = if place.at == path { "" } else { below(path, &place.at) };
                (place, rest.to_string())
            })
    }

    /// Lays an empty folder over each of the folders `states` that a place
    /// shows: the root filesystem, which is the person's folder `rootfs`, or
    /// a bind of a folder above it.
    fn cover(&mut self, states: &[String], rootfs: &str) {
        let mut shown = Vec::new();
        for state in states {
            for place in &self.places {
                let folder = match &place.source {
                    Source::Rootfs(_) => rootfs,
                    Source::Person(path) => path,
                    _ => continue,
                };
                if !beneath(state, folder) {
                    continue;
                }
                let at = join(&place.at, below(state, folder));
                // A place nearer to it than this one hides it already.
                if self.covering(&at).is_some_and(|(nearest, _)| nearest.at == place.at) {
                    shown.push(at);
                }
            }
        }
        for at in shown {
            self.put(&at, Source::Memory { size: 0 }, false, true);
        }
    }

    /// What `path` of the container is, as the place that covers it
    /// shows it. A path through a link is not there: [`Planner::resolve`]
    /// has followed the links that lead somewhere.
    fn find(&self, path: &str, look: &dyn Look) -> Found {
        if let Some(linuxds) = self
            .places
            .iter()
            .find(|place| matches!(place.source, Source::Linuxd(_)) && beneath(path, &place.at))
        {
            return Found::Linuxd(linuxds.at.clone());
        }
        let Some((place, rest)) = self.covering(path) else { return Found::Missing };
        let found = match &place.source {
            source if source.listed() => Self::beneath(source, &rest, look),
            Source::Link(target) if rest.is_empty() => {
                Some(Found::There(place.source.clone(), Kind::Link(target.clone())))
            }
            source if rest.is_empty() => Some(Found::There(source.clone(), Kind::Folder)),
            Source::Memory { .. } | Source::Link(_) => None,
            Source::Ipc if self.own_ipc => None,
            _ => Some(Found::Unseen(place.at.clone())),
        };
        found.unwrap_or_else(|| {
            if self.places.iter().any(|place| beneath(&place.at, path)) {
                Found::OnTheWay
            } else {
                Found::Missing
            }
        })
    }

    /// What `rest`, a relative path, is beneath `source`; `None` if it is
    /// not there or a name on the way to it is no folder.
    fn beneath(source: &Source, rest: &str, look: &dyn Look) -> Option<Found> {
        let mut here = source.clone();
        for name in rest.split('/').filter(|name| !name.is_empty()) {
            if here != *source && look.kind(&here)? != Kind::Folder {
                return None;
            }
            here = here.join(name)?;
        }
        let kind = look.kind(&here)?;
        Some(Found::There(here, kind))
    }

    /// `path` with each link on the way, and one at its end, followed
    /// within the container, as the places shown so far have it. A `..` in
    /// a link's target leads up from where the names before it lead.
    fn resolve(&self, path: &str, look: &dyn Look) -> String {
        let path = clean(path);
        // The names still to walk, the next one last.
        let mut left: Vec<String> = path.rsplit('/').map(String::from).collect();
        let mut at = String::from("/");
        // As many links as Linux follows in one walk; one more is a name.
        let mut links = 40;
        while let Some(name) = left.pop() {
            match name.as_str() {
                "" | "." => continue,
                ".." => {
                    at.truncate(at.rfind('/').unwrap_or(0).max(1));
                    continue;
                }
                _ => {}
            }
            let here = join(&at, &name);
            match self.find(&here, look) {
                Found::There(_, Kind::Link(target)) if links > 0 => {
                    links -= 1;
                    left.extend(target.rsplit('/').map(String::from));
                    if target.starts_with('/') {
                        at = String::from("/");
                    }
                }
                _ => at = here,
            }
        }
        at
    }

    /// The default devices that `/devices` has, and `linux.devices`. A
    /// terminal's devices stand for what each open makes (the opener's
    /// terminal, a new pseudo-terminal), so an open of them for the view
    /// would fix the one `create` made: they are links into
    /// [`TERMINAL_FOLDER`], the person's `/devices` with their names
    /// alone, as `linux run` shows them.
    fn devices(&mut self, plan: &Plan, look: &dyn Look) -> Result<(), String> {
        let mut terminal = Vec::new();
        for name in DEFAULT_DEVICES {
            let source = Source::Person(format!("/devices/{name}"));
            if look.kind(&source).is_none() {
                continue;
            }
            // runtime-spec's /dev/ptmx is a link to pts/ptmx, the ptmx of
            // the devpts mount, which /devices/pts has too.
            if name == "ptmx" && look.kind(&Source::Person(PTS_PTMX.into())).is_some() {
                self.put("/dev/ptmx", Source::Link("pts/ptmx".into()), true, false);
                continue;
            }
            if TERMINAL_DEVICES.contains(&name) {
                terminal.push((format!("/dev/{name}"), name.to_string()));
                continue;
            }
            let write = DEVICES.iter().any(|&(device, write)| device == name && write);
            self.put(&format!("/dev/{name}"), source, write, false);
        }
        for device in &plan.devices {
            if device.kind == DeviceKind::Fifo {
                return Err(format!(
                    "config.json: 'linux.devices' has the fifo {}, and Hull attaches devices of \
                     /devices only",
                    device.path
                ));
            }
            let Some(node) = node_of(device, look) else {
                let kind = if device.kind == DeviceKind::Block { "block" } else { "character" };
                return Err(format!(
                    "config.json: 'linux.devices' has {}, the {kind} device {}:{}, and no node of \
                     /devices has that number: most have none, and a bind in 'mounts' gives a \
                     container one by its path",
                    device.path, device.major, device.minor
                ));
            };
            if device.mode.is_some() || device.uid.is_some() || device.gid.is_some() {
                self.notes.push(format!(
                    "{}: the device's mode and owner are {node}'s, not the file's",
                    device.path
                ));
            }
            let name = below(&node, TERMINAL_FOLDER);
            if TERMINAL_DEVICES.contains(&name) {
                if !device.write {
                    self.notes.push(format!("{}: a terminal is never read-only", device.path));
                }
                terminal.push((device.path.clone(), name.to_string()));
                continue;
            }
            self.put(&device.path, Source::Person(node), device.write, false);
        }
        if !terminal.is_empty() {
            let mut names: Vec<String> = terminal.iter().map(|(_, name)| name.clone()).collect();
            names.sort();
            names.dedup();
            let folder = Source::Names { folder: "/devices".into(), names };
            self.put(TERMINAL_FOLDER, folder, true, true);
            for (at, name) in terminal {
                self.put(&at, Source::Link(format!("{TERMINAL_FOLDER}/{name}")), true, false);
            }
        }
        Ok(())
    }

    /// `maskedPaths`: the null device over a file, an empty folder over a
    /// folder and all the places beneath it, as runc mounts them, at the end
    /// of the path's links; a path that is not there, or is beneath one
    /// masked already, is left alone.
    fn masks(&mut self, paths: &[String], look: &dyn Look) -> Result<(), String> {
        let mut masked: Vec<String> = Vec::new();
        for path in paths {
            let path = self.resolve(path, look);
            if masked.iter().any(|done| path == *done || beneath(&path, done)) {
                continue;
            }
            if path == "/" {
                return Err(refused_list("maskedPaths", &path, "it is the root filesystem"));
            }
            let folder = match self.find(&path, look) {
                Found::There(_, Kind::Folder) | Found::OnTheWay => true,
                Found::There(_, Kind::Link(_)) | Found::Missing => continue,
                Found::There(..) => false,
                Found::Linuxd(at) => {
                    self.notes.push(format!("{path} is not masked: {at} is linuxd's"));
                    continue;
                }
                Found::Unseen(at) => return Err(unseen_list("maskedPaths", &path, &at)),
            };
            self.places.retain(|place| !beneath(&place.at, &path));
            let over = if folder {
                Source::Memory { size: 0 }
            } else {
                Source::Person("/devices/null".into())
            };
            self.put(&path, over, false, folder);
            masked.push(path);
        }
        Ok(())
    }

    /// `readonlyPaths`: what each leads to, attached again without the
    /// right to write. The places beneath one keep theirs, as mounts do with
    /// runc.
    fn read_only(&mut self, paths: &[String], look: &dyn Look) -> Result<(), String> {
        const LIST: &str = "readonlyPaths";
        for path in paths {
            let path = self.resolve(path, look);
            if path == "/" {
                return Err(refused_list(LIST, &path, "'root.readonly' does that"));
            }
            match self.find(&path, look) {
                // A folder of the view's own takes no new files, and a fifo
                // or a socket is written through a read-only mount too.
                Found::There(_, Kind::Link(_) | Kind::Other) | Found::OnTheWay | Found::Missing => {
                }
                Found::There(Source::Pts, _) => {
                    return Err(refused_list(LIST, &path, "no terminal in it could be written to"));
                }
                Found::There(source, kind) => {
                    self.put(&path, source, false, kind == Kind::Folder);
                }
                Found::Linuxd(at) => {
                    self.notes.push(format!("{path} is not made read-only: {at} is linuxd's"));
                }
                Found::Unseen(at) => return Err(unseen_list(LIST, &path, &at)),
            }
        }
        Ok(())
    }

    /// Leaves out the places beneath linuxd's folders and links, which
    /// Hull does not look in; `/sys/fs/cgroup` beneath linuxd's `/sys` is
    /// served by it already.
    fn drop_unreachable(&mut self) {
        let whole: Vec<(String, bool)> = self
            .places
            .iter()
            .filter_map(|place| match &place.source {
                Source::Linuxd(_) => Some((place.at.clone(), true)),
                Source::Link(_) => Some((place.at.clone(), false)),
                _ => None,
            })
            .collect();
        let mut notes = Vec::new();
        self.places.retain(|place| {
            let Some((at, linuxd)) = whole.iter().find(|(at, _)| beneath(&place.at, at)) else {
                return true;
            };
            let served = *linuxd && matches!(&place.source, Source::Linuxd(_));
            if !served {
                let whose = if *linuxd { "linuxd's" } else { "a link" };
                notes.push(format!("{} is left out: {at} is {whose}", place.at));
            }
            false
        });
        self.notes.extend(notes);
    }

    /// Attaches `at` from `source` (with its write right and whether it
    /// is a folder), or, when places lie beneath it, puts its folder under
    /// the view's folder there and goes on to the places beneath, as the
    /// root always does: a name beneath that no place has is the folder's,
    /// whose own folder of that name goes under the view's in turn.
    fn emit(
        &self,
        at: &str,
        source: Option<(Source, bool, bool)>,
        look: &dyn Look,
        out: &mut Layout,
    ) -> Result<(), String> {
        let below: BTreeSet<&str> = self
            .places
            .iter()
            .filter(|place| beneath(&place.at, at))
            .map(|place| first_below(&place.at, at))
            .collect();
        if below.is_empty() && at != "/" {
            if let Some((source, write, folder)) = source {
                out.attaches.push(Attach { at: at.into(), source, write, folder, under: false });
            }
            return Ok(());
        }
        match &source {
            Some((folder, write, true))
                if folder.listed() || matches!(folder, Source::Memory { .. }) =>
            {
                out.attaches.push(Attach {
                    at: at.into(),
                    source: folder.clone(),
                    write: *write,
                    folder: true,
                    under: true,
                });
            }
            Some(_) => out.notes.push(format!(
                "{at} has places beneath it, so it is a folder of the view's and takes no new files"
            )),
            None => {}
        }
        for name in below {
            let child = join(at, name);
            let child_source = match self.place(&child) {
                Some(place) => Some((place.source.clone(), place.write, place.folder)),
                None => match &source {
                    Some((listed, write, _)) if listed.listed() => {
                        let joined = listed.join(name);
                        match joined.as_ref().and_then(|joined| look.kind(joined)) {
                            Some(Kind::Folder) => joined.map(|joined| (joined, *write, true)),
                            Some(_) => {
                                out.notes.push(format!(
                                    "{child} is not a folder, so the places beneath it hide it"
                                ));
                                None
                            }
                            None => None,
                        }
                    }
                    _ => None,
                },
            };
            self.emit(&child, child_source, look, out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::hull::plan::{Ids, from_json};

    /// Parts of paths by path, as `lstat` shows them.
    struct Steps(BTreeMap<&'static str, Step>);

    impl Look for Steps {
        fn list(&self, _source: &Source) -> Result<Vec<Entry>, String> {
            Ok(Vec::new())
        }

        fn kind(&self, _source: &Source) -> Option<Kind> {
            None
        }

        fn step(&self, path: &str) -> Option<Step> {
            self.0.get(path).copied()
        }
    }

    const ALICE: u32 = 1000;

    fn steps(extra: &[(&'static str, Step)]) -> Steps {
        let root = |mode| Step { owner: 0, mode, link: false };
        let alice = |mode| Step { owner: ALICE, mode, link: false };
        let mut table = BTreeMap::from([
            ("/", root(0o755)),
            ("/users", root(0o755)),
            ("/users/alice", alice(0o700)),
            ("/users/alice/web", alice(0o755)),
            ("/users/bob", Step { owner: 1001, mode: 0o700, link: false }),
            ("/users/bob/web", Step { owner: 1001, mode: 0o755, link: false }),
            ("/srv", root(0o755)),
            ("/srv/site", root(0o755)),
            ("/srv/drop", root(0o777)),
        ]);
        table.extend(extra.iter().copied());
        Steps(table)
    }

    #[test]
    fn a_container_is_given_no_system_folder_and_no_one_elses_home() {
        let home = Some("/users/alice");
        for refused in ["/", "/users", "/shared", "/shared/services", "/system", "/system/settings"]
            .into_iter()
            .chain(["/kernel/x", "/devices/sda", "/processes/1", "/applications/a", "/boot/efi"])
            .chain(["/shared/services/web", "/users/bob", "/users/bob/web", "/users/alicex"])
            .chain(["/snapshots", "/snapshots/state/monday/authd", "/volumes"])
            .chain(["/volumes/sda5/@state/authd", "/volumes/sda5/@snapshots"])
            .chain(["/shared/checkpoints", "/shared/checkpoints/.work"])
            .chain(["/users/.app-data", "/users/.app-data/1000/notes"])
        {
            assert!(refused_place(refused, home).is_some(), "{refused}");
        }
        for allowed in ["/users/alice", "/users/alice/web", "/shared/projects", "/srv"]
            .into_iter()
            .chain(["/volumes/USB", "/volumes/USB/photos", "/volumes/USB/x/@y"])
        {
            assert_eq!(refused_place(allowed, home), None, "{allowed}");
            assert_eq!(refused_volume(allowed, |_| false), None, "{allowed}");
        }
        let system = |path: &str| path == "/volumes/sda5/@state";
        assert!(refused_volume("/volumes/sda5", system).is_some());
        assert_eq!(refused_volume("/volumes/USB", system), None);
        assert!(refused_place("/users/alice", None).is_some());
    }

    #[test]
    fn a_root_containers_binds_are_checked_part_by_part() {
        let look = steps(&[]);
        let home = Some("/users/alice");
        let check = |sources: &str| check_root_binds(sources, ALICE, home, &look);
        assert_eq!(check("/users/alice/web\n/srv/site\n"), Ok(()));
        assert_eq!(check(""), Ok(()));
        let refused = |sources: &str, why: &str| {
            let error = check(sources).unwrap_err();
            assert!(error.contains(why), "{sources}: {error}");
        };
        refused("/users/bob/web", "another person's home folder");
        refused("/system/settings", "the system's own");
        refused("/srv/drop", "/srv/drop may be changed by its group or by others");
        refused("/srv/gone", "/srv/gone is not there");
        refused("/srv/../system", "no `.` or `..`");
        refused("srv/site", "a full path");
        // A link swapped in for the folder is refused, wherever it leads.
        let swapped = steps(&[("/srv/site", Step { owner: 0, mode: 0o777, link: true })]);
        let error = check_root_binds("/srv/site", ALICE, home, &swapped).unwrap_err();
        assert!(error.contains("/srv/site is a symbolic link"), "{error}");
        // A part another account owns could be renamed by it.
        let theirs = steps(&[("/srv/site", Step { owner: 1001, mode: 0o755, link: false })]);
        let error = check_root_binds("/srv/site", ALICE, home, &theirs).unwrap_err();
        assert!(error.contains("an account other than root and the asker"), "{error}");
    }

    /// A root filesystem and a person's files, as listings by path.
    struct Table(BTreeMap<String, Vec<Entry>>);

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry { name: name.into(), kind }
    }

    fn path_of(source: &Source) -> String {
        match source {
            Source::Rootfs(path) if path.is_empty() => "rootfs:".into(),
            Source::Rootfs(path) => format!("rootfs:/{path}"),
            Source::Person(path) if path == "/" => "person:".into(),
            Source::Person(path) => format!("person:{path}"),
            Source::Within { folder, path } => format!("person:{folder}/{path}"),
            other => format!("{other:?}"),
        }
    }

    impl Look for Table {
        fn list(&self, source: &Source) -> Result<Vec<Entry>, String> {
            self.0.get(&path_of(source)).cloned().ok_or_else(|| format!("{source:?}: missing"))
        }

        fn kind(&self, source: &Source) -> Option<Kind> {
            let path = path_of(source);
            let (folder, name) = path.rsplit_once('/')?;
            self.0.get(folder)?.iter().find(|e| e.name == name).map(|e| e.kind.clone())
        }

        fn is_device(&self, source: &Source, kind: DeviceKind, major: u32, minor: u32) -> bool {
            NODES.contains(&(path_of(source).as_str(), kind, major, minor))
        }

        fn follow(&self, path: &str) -> String {
            match self.kind(&Source::Person(path.into())) {
                Some(Kind::Link(target)) => target,
                _ => path.into(),
            }
        }
    }

    /// The machine's nodes that have a number.
    const NODES: [(&str, DeviceKind, u32, u32); 5] = [
        ("person:/devices/null", DeviceKind::Character, 1, 3),
        ("person:/devices/tty", DeviceKind::Character, 5, 0),
        ("person:/devices/sda", DeviceKind::Block, 8, 0),
        ("person:/devices/sdb", DeviceKind::Block, 8, 16),
        ("person:/devices/input/event0", DeviceKind::Character, 13, 64),
    ];

    /// An alpine-like root filesystem, and the person's root, home and
    /// `/devices`.
    fn table() -> Table {
        let mut map = BTreeMap::new();
        let dirs =
            |names: &[&str]| names.iter().map(|n| entry(n, Kind::Folder)).collect::<Vec<_>>();
        let mut root = dirs(&["dev", "etc", "proc", "sys", "tmp", "usr", "var"]);
        root.push(entry("bin", Kind::Link("usr/bin".into())));
        root.push(entry("socket", Kind::Other));
        map.insert("rootfs:".into(), root);
        map.insert("rootfs:/dev".into(), vec![entry("console", Kind::Device)]);
        map.insert(
            "rootfs:/etc".into(),
            vec![
                entry("hosts", Kind::File),
                entry("passwd", Kind::File),
                entry("apk", Kind::Folder),
            ],
        );
        map.insert("rootfs:/usr".into(), dirs(&["bin", "lib"]));
        map.insert("rootfs:/usr/bin".into(), vec![entry("sh", Kind::File)]);
        let devices =
            ["null", "zero", "full", "random", "urandom", "tty", "ptmx", "fuse", "sda", "sdb"];
        let mut nodes: Vec<Entry> = devices.iter().map(|n| entry(n, Kind::Device)).collect();
        nodes.extend(dirs(&["shm", "pts", "input"]));
        map.insert("person:/devices".into(), nodes);
        map.insert("person:/devices/input".into(), vec![entry("event0", Kind::Device)]);
        map.insert(
            "person:".into(),
            vec![
                entry(".hidden", Kind::File),
                entry("system", Kind::Folder),
                entry("processes", Kind::Folder),
                entry("home", Kind::Folder),
                entry("tmp", Kind::Link("/system/tmp".into())),
            ],
        );
        map.insert("person:/home".into(), vec![entry("alice", Kind::Folder)]);
        map.insert(
            "person:/home/alice".into(),
            vec![entry("hosts", Kind::File), entry("b", Kind::Folder)],
        );
        map.insert("person:/home/alice/b".into(), vec![entry("data", Kind::Folder)]);
        Table(map)
    }

    fn plan(extra: &str) -> Plan {
        let text = format!(
            r#"{{"ociVersion": "1.3.0", "process": {{"cwd": "/", "args": ["sh"]}},
                "root": {{"path": "rootfs"}} {extra}}}"#
        );
        from_json(text.as_bytes(), Ids { uid: 1000, gid: 1000, pid: 4242 }).unwrap()
    }

    /// The view of `plan`, where Hull keeps no states.
    fn layout(plan: &Plan, bundle: &str, look: &dyn Look) -> Result<Layout, String> {
        super::layout(plan, bundle, &[], look)
    }

    fn at<'a>(layout: &'a Layout, path: &str) -> Option<&'a Attach> {
        layout.attaches.iter().find(|attach| attach.at == path)
    }

    /// Where the place at `path` is in the order of attaching.
    fn order(layout: &Layout, path: &str) -> usize {
        layout.attaches.iter().position(|attach| attach.at == path).unwrap()
    }

    const MOUNTS: &str = r#", "mounts": [
        {"destination": "/proc", "type": "proc", "source": "proc"},
        {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["size=1m"]},
        {"destination": "/dev/pts", "type": "devpts", "source": "devpts"},
        {"destination": "/dev/shm", "type": "tmpfs", "source": "shm"},
        {"destination": "/sys", "type": "sysfs", "source": "sysfs", "options": ["ro"]},
        {"destination": "/sys/fs/cgroup", "type": "cgroup", "source": "cgroup"},
        {"destination": "/etc/hosts", "type": "bind", "source": "/home/alice/hosts", "options": ["rbind", "ro"]}
    ]"#;

    #[test]
    fn the_root_filesystem_lies_under_the_views_root() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        let root = &layout.attaches[0];
        assert_eq!(
            (root.at.as_str(), root.source.clone(), root.write, root.under),
            ("/", Source::Rootfs(String::new()), true, true)
        );
        // Its entries, a fifo or a socket among them, are reached through
        // the view's root.
        for path in ["/usr", "/bin", "/socket"] {
            assert!(at(&layout, path).is_none(), "{path}");
        }
        assert!(!layout.notes.iter().any(|note| note.contains("socket")));
    }

    #[test]
    fn mounts_become_linuxd_memory_and_person_places() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        let proc = at(&layout, "/proc").unwrap();
        assert_eq!((proc.source.clone(), proc.write), (Source::Linuxd("proc".into()), true));
        let sys = at(&layout, "/sys").unwrap();
        assert_eq!((sys.source.clone(), sys.write), (Source::Linuxd("sys".into()), false));
        // linuxd's /sys serves the cgroup files itself, with no note.
        assert!(at(&layout, "/sys/fs/cgroup").is_none());
        assert!(!layout.notes.iter().any(|note| note.contains("cgroup")));
        assert_eq!(at(&layout, "/dev/shm").unwrap().source, Source::Ipc);
        assert_eq!(at(&layout, "/dev/pts").unwrap().source, Source::Pts);
        let hosts = at(&layout, "/etc/hosts").unwrap();
        assert_eq!(
            (hosts.source.clone(), hosts.write, hosts.folder),
            (Source::Person("/home/alice/hosts".into()), false, false)
        );
    }

    #[test]
    fn every_container_has_a_folder_of_terminals_of_its_own() {
        // One that can make terminals, as its maker has /devices/ptmx.
        let pts = at(&layout(&plan(MOUNTS), "/b", &table()).unwrap(), "/dev/pts").unwrap().clone();
        assert_eq!((pts.source, pts.write, pts.folder), (Source::Pts, true, true));
        // One whose maker cannot, as a container service's.
        let mut table = table();
        table.0.get_mut("person:/devices").unwrap().retain(|entry| entry.name != "ptmx");
        let pts = at(&layout(&plan(MOUNTS), "/b", &table).unwrap(), "/dev/pts").unwrap().clone();
        assert_eq!((pts.source, pts.write), (Source::Pts, true));
        // And one with a terminal: none sees its maker's.
        let text = format!(
            r#"{{"ociVersion": "1.3.0", "process": {{"terminal": true, "cwd": "/", "args": ["sh"]}},
                "root": {{"path": "rootfs"}} {MOUNTS}}}"#
        );
        let terminal = from_json(text.as_bytes(), Ids { uid: 1000, gid: 1000, pid: 4242 }).unwrap();
        let layout = super::layout(&terminal, "/b", &[], &table).unwrap();
        assert_eq!(at(&layout, "/dev/pts").unwrap().source, Source::Pts);
        let makers = Source::Person("/devices/pts".into());
        assert!(!layout.attaches.iter().any(|place| place.source == makers));
    }

    #[test]
    fn a_folder_with_a_bind_beneath_it_lies_under_the_views_folder() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        let etc = at(&layout, "/etc").unwrap();
        assert_eq!(
            (etc.source.clone(), etc.write, etc.under),
            (Source::Rootfs("etc".into()), true, true)
        );
        assert!(at(&layout, "/etc/passwd").is_none() && at(&layout, "/etc/apk").is_none());
        assert!(order(&layout, "/") < order(&layout, "/etc"));
        assert!(order(&layout, "/etc") < order(&layout, "/etc/hosts"));
    }

    #[test]
    fn a_tmpfs_with_places_beneath_it_lies_under_the_views_folder() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        let dev = at(&layout, "/dev").unwrap();
        assert_eq!(
            (dev.source.clone(), dev.write, dev.under),
            (Source::Memory { size: 1 << 20 }, true, true)
        );
        assert!(!layout.notes.iter().any(|note| note.starts_with("/dev has places beneath it")));
        // The root filesystem's own /dev is hidden by the tmpfs.
        assert!(at(&layout, "/dev/console").is_none());
        assert!(order(&layout, "/dev") < order(&layout, "/dev/null"));
    }

    #[test]
    fn the_default_devices_and_links_are_in_dev() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        for (name, write) in [("null", true), ("zero", false), ("full", true)] {
            let device = at(&layout, &format!("/dev/{name}")).unwrap();
            assert_eq!(device.source, Source::Person(format!("/devices/{name}")));
            assert_eq!((device.write, device.folder), (write, false), "{name}");
        }
        // A terminal's devices are reached through the person's /devices,
        // which shows them alone, as an open of them makes one anew.
        for name in ["tty", "ptmx"] {
            let link = at(&layout, &format!("/dev/{name}")).unwrap();
            assert_eq!(link.source, Source::Link(format!("/devices/{name}")));
        }
        let names = ["ptmx", "tty"].map(String::from).to_vec();
        let devices = at(&layout, "/devices").unwrap();
        assert_eq!(devices.source, Source::Names { folder: "/devices".into(), names });
        assert!(devices.folder);
        assert_eq!(at(&layout, "/dev/fd").unwrap().source, Source::Link("/proc/self/fd".into()));
        assert_eq!(
            at(&layout, "/dev/stderr").unwrap().source,
            Source::Link("/proc/self/fd/2".into())
        );

        // With a ptmx in /devices/pts, /dev/ptmx is runtime-spec's link.
        let mut table = table();
        table.0.insert("person:/devices/pts".into(), vec![entry("ptmx", Kind::Device)]);
        let layout = super::layout(&plan(MOUNTS), "/b", &[], &table).unwrap();
        assert_eq!(at(&layout, "/dev/ptmx").unwrap().source, Source::Link("pts/ptmx".into()));
        let names = vec!["tty".to_string()];
        let devices = at(&layout, "/devices").unwrap();
        assert_eq!(devices.source, Source::Names { folder: "/devices".into(), names });
    }

    /// `linux.devices` with one device, and what follows in `linux`.
    fn device(path: &str, kind: &str, major: u32, minor: u32, more: &str) -> String {
        format!(
            r#", "linux": {{"devices": [{{"path": "{path}", "type": "{kind}", "major": {major}, "minor": {minor}}}] {more}}}"#
        )
    }

    #[test]
    fn a_device_is_the_node_with_its_kind_and_number_whatever_its_name() {
        for (path, kind, major, minor, node) in [
            ("/dev/sda", "b", 8, 16, "/devices/sdb"),
            ("/dev/xvda", "b", 8, 0, "/devices/sda"),
            ("/dev/input/event0", "c", 13, 64, "/devices/input/event0"),
        ] {
            let layout =
                layout(&plan(&device(path, kind, major, minor, "")), "/b", &table()).unwrap();
            let place = at(&layout, path).unwrap();
            assert_eq!((&place.source, place.write), (&Source::Person(node.into()), true));
        }
        // The terminal's is a link, as one that is there by default is.
        let layout = layout(&plan(&device("/dev/console", "c", 5, 0, "")), "/b", &table()).unwrap();
        assert_eq!(
            at(&layout, "/dev/console").unwrap().source,
            Source::Link("/devices/tty".into())
        );
    }

    #[test]
    fn a_device_the_machine_has_no_node_of_is_refused() {
        // sda is a block device, and fuse, like most, has no number.
        for (path, kind, major, minor) in
            [("/dev/sda", "c", 8, 0), ("/dev/sda", "b", 8, 1), ("/dev/fuse", "c", 0, 0)]
        {
            let refused =
                layout(&plan(&device(path, kind, major, minor, "")), "/b", &table()).unwrap_err();
            let want = format!("device {major}:{minor}, and no node of /devices has that number");
            assert!(refused.contains(&want), "{refused}");
        }
        let fifo = r#", "linux": {"devices": [{"path": "/dev/p", "type": "p"}]}"#;
        let refused = layout(&plan(fifo), "/b", &table()).unwrap_err();
        assert!(refused.contains("the fifo /dev/p"), "{refused}");
    }

    #[test]
    fn a_device_the_rules_let_no_one_write_is_attached_to_read() {
        let rules = r#", "resources": {"devices": [{"allow": false, "access": "rwm"},
            {"allow": true, "type": "b", "major": 8, "minor": 0, "access": "r"}]}"#;
        let layout = layout(&plan(&device("/dev/sda", "b", 8, 0, rules)), "/b", &table()).unwrap();
        assert!(!at(&layout, "/dev/sda").unwrap().write);
    }

    #[test]
    fn masks_cover_files_with_null_and_folders_with_an_empty_read_only_one() {
        let masked = r#", "linux": {"maskedPaths": ["/etc/passwd", "/usr/lib", "/usr/lib/x", "/proc/kcore", "/nothing"]}"#;
        let layout = layout(&plan(&format!("{MOUNTS}{masked}")), "/b", &table()).unwrap();
        let passwd = at(&layout, "/etc/passwd").unwrap();
        assert_eq!(
            (passwd.source.clone(), passwd.write),
            (Source::Person("/devices/null".into()), false)
        );
        let lib = at(&layout, "/usr/lib").unwrap();
        assert_eq!(
            (lib.source.clone(), lib.write, lib.folder),
            (Source::Memory { size: 0 }, false, true)
        );
        assert!(at(&layout, "/usr/lib/x").is_none());
        assert!(at(&layout, "/nothing").is_none());
        assert!(
            layout.notes.iter().any(|note| note == "/proc/kcore is not masked: /proc is linuxd's")
        );
        // /usr lies under the view's /usr, with the mask on top.
        let usr = at(&layout, "/usr").unwrap();
        assert_eq!((usr.source.clone(), usr.under), (Source::Rootfs("usr".into()), true));
        assert!(at(&layout, "/usr/bin").is_none());
    }

    /// The view of `mounts` with `linux`, and the refusal where it has one.
    fn listed(mounts: &str, linux: &str) -> Result<Layout, String> {
        let mounts = format!(r#", "mounts": [{mounts}], "linux": {{{linux}}}"#);
        layout(&plan(&mounts), "/b", &table())
    }

    #[test]
    fn a_mask_hides_the_places_beneath_it() {
        let secrets = r#"{"destination": "/data/x", "type": "bind", "source": "/home/alice/b", "options": ["bind"]}"#;
        let host = r#"{"destination": "/data", "type": "bind", "source": "/home/alice", "options": ["bind"]}"#;
        // Beneath a bind, and beneath a folder that only the view has.
        for mounts in [format!("{host}, {secrets}"), secrets.to_string()] {
            let layout = listed(&mounts, r#""maskedPaths": ["/data"]"#).unwrap();
            let data = at(&layout, "/data").unwrap();
            assert_eq!(
                (&data.source, data.write, data.under),
                (&Source::Memory { size: 0 }, false, false)
            );
            assert!(at(&layout, "/data/x").is_none());
        }
    }

    #[test]
    fn memory_filesystems_obey_both_lists() {
        let mounts = r#"{"destination": "/tmp", "type": "tmpfs", "source": "t"},
            {"destination": "/dev/shm", "type": "tmpfs", "source": "shm"},
            {"destination": "/dev/pts", "type": "devpts", "source": "devpts"}"#;
        let masked = listed(mounts, r#""maskedPaths": ["/tmp", "/dev/shm", "/dev/pts"]"#).unwrap();
        for path in ["/tmp", "/dev/shm", "/dev/pts"] {
            let place = at(&masked, path).unwrap();
            assert_eq!(
                (&place.source, place.write),
                (&Source::Memory { size: 0 }, false),
                "{path}"
            );
        }
        let read_only = listed(mounts, r#""readonlyPaths": ["/tmp", "/dev/shm"]"#).unwrap();
        for (path, source) in [("/tmp", Source::Memory { size: 0 }), ("/dev/shm", Source::Ipc)] {
            let place = at(&read_only, path).unwrap();
            assert_eq!((&place.source, place.write), (&source, false), "{path}");
        }
        assert!(masked.notes.is_empty() && read_only.notes.is_empty());
    }

    #[test]
    fn a_listed_path_that_hull_cannot_reach_is_refused_or_noted() {
        let mounts = r#"{"destination": "/dev/shm", "type": "tmpfs", "source": "shm"},
            {"destination": "/dev/pts", "type": "devpts", "source": "devpts"},
            {"destination": "/proc", "type": "proc", "source": "proc"}"#;
        for (list, why) in [
            (r#""maskedPaths": ["/dev/shm/x"]"#, "Hull cannot reach what is in /dev/shm"),
            (r#""readonlyPaths": ["/dev/shm/x"]"#, "Hull cannot reach what is in /dev/shm"),
            (r#""maskedPaths": ["/dev/tty"]"#, "'linux.maskedPaths' has /devices/tty"),
            (r#""readonlyPaths": ["/dev/pts"]"#, "no terminal in it could be written to"),
            (r#""maskedPaths": ["/"]"#, "it is the root filesystem"),
            (r#""readonlyPaths": ["/"]"#, "'root.readonly' does that"),
        ] {
            let refused = listed(mounts, list).unwrap_err();
            assert!(refused.contains(why), "{list}: {refused}");
        }
        // Hull's own link leads there, as an image's would.
        let noted = listed(mounts, r#""maskedPaths": ["/dev/stdin"]"#).unwrap();
        assert_eq!(noted.notes, ["/proc/self/fd/0 is not masked: /proc is linuxd's"]);
        // The container's own shared memory starts empty: nothing is there.
        let own = r#""namespaces": [{"type": "ipc"}], "maskedPaths": ["/dev/shm/x"]"#;
        assert!(listed(mounts, own).unwrap().notes.is_empty());
    }

    #[test]
    fn the_folders_of_containers_states_are_hidden_from_a_container() {
        let mut table = table();
        table.0.insert("person:/system".into(), vec![entry("tmp", Kind::Folder)]);
        table.0.insert("person:/system/tmp".into(), vec![entry("hull", Kind::Folder)]);
        table.0.insert("person:/system/tmp/hull".into(), vec![entry("web", Kind::Folder)]);
        table.0.get_mut("person:").unwrap().push(entry("data", Kind::Link("/system".into())));
        let states = ["/system/tmp/hull".to_string()];
        let bound = |source: &str, more: &str| {
            let bind = format!(
                r#", "mounts": [{{"destination": "/host", "type": "bind", "source": "{source}", "options": ["bind"]}} {more}]"#
            );
            super::layout(&plan(&bind), "/b", &states, &table)
        };
        // /tmp and /data are links, as mounts follow them.
        for (source, state) in [("/tmp", "/host/hull"), ("/data", "/host/tmp/hull")] {
            let layout = bound(source, "").unwrap();
            let host = at(&layout, "/host").unwrap();
            assert!(host.write && host.under, "{source}");
            let hidden = at(&layout, state).unwrap();
            assert_eq!(
                (&hidden.source, hidden.write),
                (&Source::Memory { size: 0 }, false),
                "{source}"
            );
        }
        for source in ["/system/tmp/hull", "/system/tmp/hull/web"] {
            let refused = bound(source, "").unwrap_err();
            assert!(refused.contains("where Hull keeps containers' state"), "{refused}");
        }
        // A mount over it hides it as well, and is what is there.
        let over = r#", {"destination": "/host/hull", "type": "bind", "source": "/home/alice", "options": ["bind"]}"#;
        let layout = bound("/tmp", over).unwrap();
        assert_eq!(at(&layout, "/host/hull").unwrap().source, Source::Person("/home/alice".into()));
        // A root filesystem is a folder of the person's too.
        let text = r#"{"ociVersion": "1.3.0", "process": {"cwd": "/", "args": ["sh"]},
            "root": {"path": "/system/tmp"}}"#;
        let plan = from_json(text.as_bytes(), Ids { uid: 1000, gid: 1000, pid: 4242 }).unwrap();
        let layout = super::layout(&plan, "/b", &states, &table).unwrap();
        assert_eq!(at(&layout, "/hull").unwrap().source, Source::Memory { size: 0 });
    }

    #[test]
    fn read_only_paths_are_attached_again_without_write() {
        let paths = r#", "linux": {"readonlyPaths": ["/usr/bin", "/proc/sys", "/gone"]}"#;
        let layout = layout(&plan(&format!("{MOUNTS}{paths}")), "/b", &table()).unwrap();
        let bin = at(&layout, "/usr/bin").unwrap();
        assert_eq!((bin.source.clone(), bin.write), (Source::Rootfs("usr/bin".into()), false));
        assert!(
            layout.notes.iter().any(|note| note.starts_with("/proc/sys is not made read-only"))
        );
        assert!(at(&layout, "/gone").is_none());
    }

    #[test]
    fn a_masked_or_read_only_path_follows_its_links_within_the_container() {
        // /bin is a link to usr/bin.
        let paths = r#", "linux": {"maskedPaths": ["/bin/sh"], "readonlyPaths": ["/bin"]}"#;
        let layout = layout(&plan(&format!("{MOUNTS}{paths}")), "/b", &table()).unwrap();
        let null = Source::Person("/devices/null".into());
        assert_eq!(at(&layout, "/usr/bin/sh").map(|sh| &sh.source), Some(&null));
        let bin = at(&layout, "/usr/bin").unwrap();
        assert_eq!((bin.source.clone(), bin.write), (Source::Rootfs("usr/bin".into()), false));
        assert!(at(&layout, "/bin").is_none());
    }

    #[test]
    fn a_links_way_up_starts_where_the_names_before_it_lead() {
        // /way/../secret, with /way a link to /usr/lib, is /usr/secret.
        let mut table = table();
        let root = table.0.get_mut("rootfs:").unwrap();
        root.push(entry("way", Kind::Link("usr/lib".into())));
        root.push(entry("x", Kind::Link("way/../secret/.".into())));
        table.0.get_mut("rootfs:/usr").unwrap().push(entry("secret", Kind::Folder));
        table.0.insert("rootfs:/usr/secret".into(), vec![entry("file", Kind::File)]);
        let mask = r#", "linux": {"maskedPaths": ["/x/file"]}"#;
        let layout = layout(&plan(mask), "/b", &table).unwrap();
        let null = Source::Person("/devices/null".into());
        assert_eq!(at(&layout, "/usr/secret/file").map(|file| &file.source), Some(&null));
    }

    /// Alice's folder `b` bound at /data, holding a folder, a file and
    /// links as the container may leave them there, and `linux`.
    fn over_a_bind(linux: &str) -> Layout {
        let mut table = table();
        table.0.insert(
            "person:/home/alice/b".into(),
            vec![
                entry("data", Kind::Folder),
                entry("etc", Kind::Link("/etc".into())),
                entry("up", Kind::Link("../../hosts".into())),
                entry("gone", Kind::Link("/system/settings".into())),
                entry("loop", Kind::Link("loop".into())),
            ],
        );
        table.0.insert(
            "person:/home/alice/b/data".into(),
            vec![entry("file", Kind::File), entry("deep", Kind::Folder)],
        );
        table.0.insert("person:/system".into(), vec![entry("settings", Kind::Folder)]);
        table.0.insert("person:/system/settings".into(), vec![entry("shadow", Kind::File)]);
        table.0.insert("person:/etc".into(), vec![entry("passwd", Kind::File)]);
        let bind = r#", "mounts": [{"destination": "/data", "type": "bind", "source": "/home/alice/b", "options": ["bind"]}]"#;
        layout(&plan(&format!("{bind}{linux}")), "/b", &table).unwrap()
    }

    fn within(path: &str) -> Source {
        Source::Within { folder: "/home/alice/b".into(), path: path.into() }
    }

    #[test]
    fn a_place_in_a_binds_source_is_opened_from_its_folder() {
        let layout =
            over_a_bind(r#", "linux": {"readonlyPaths": ["/data/data/deep", "/data/data/file"]}"#);
        let places: Vec<(&str, &Source, bool, bool)> = layout
            .attaches
            .iter()
            .filter(|place| place.at.starts_with("/data"))
            .map(|place| (place.at.as_str(), &place.source, place.write, place.under))
            .collect();
        assert_eq!(
            places,
            [
                ("/data", &Source::Person("/home/alice/b".into()), true, true),
                ("/data/data", &within("data"), true, true),
                ("/data/data/deep", &within("data/deep"), false, false),
                ("/data/data/file", &within("data/file"), false, false),
            ]
        );
    }

    #[test]
    fn a_link_in_a_binds_source_leads_to_no_file_of_the_machine() {
        let paths = r#"["/data/gone/shadow", "/data/etc/passwd", "/data/up", "/data/loop/x"]"#;
        for list in ["readonlyPaths", "maskedPaths"] {
            let layout = over_a_bind(&format!(r#", "linux": {{"{list}": {paths}}}"#));
            // The bind is whole, and /etc/passwd is the image's own.
            let data = at(&layout, "/data").unwrap();
            assert_eq!(
                (&data.source, data.under),
                (&Source::Person("/home/alice/b".into()), false)
            );
            let passwd = at(&layout, "/etc/passwd").unwrap();
            let shown = if list == "maskedPaths" {
                Source::Person("/devices/null".into())
            } else {
                Source::Rootfs("etc/passwd".into())
            };
            assert_eq!((&passwd.source, passwd.write), (&shown, false), "{list}");
            let given = |place: &&Attach| match &place.source {
                Source::Person(path) => !path.starts_with("/devices/") && path != "/home/alice/b",
                Source::Within { .. } => true,
                _ => false,
            };
            assert_eq!(layout.attaches.iter().find(given), None, "{list}");
        }
    }

    #[test]
    fn a_read_only_root_lies_under_the_views_root_without_write() {
        let text = r#"{"ociVersion": "1.3.0", "process": {"cwd": "/", "args": ["sh"]},
            "root": {"path": "rootfs", "readonly": true}}"#;
        let plan = from_json(text.as_bytes(), Ids { uid: 1000, gid: 1000, pid: 4242 }).unwrap();
        let layout = layout(&plan, "/b", &table()).unwrap();
        let root = at(&layout, "/").unwrap();
        assert!(root.under && !root.write);
        // With no tmpfs at /dev, the root filesystem's lies under the
        // view's, without write too.
        let dev = at(&layout, "/dev").unwrap();
        assert_eq!((dev.source.clone(), dev.write), (Source::Rootfs("dev".into()), false));
        assert_eq!(
            layout.mounts[0],
            Mount { at: "/".into(), kind: "rootfs", write: false, source: "rootfs".into() }
        );
    }

    #[test]
    fn a_relative_bind_source_is_in_the_bundle_and_a_mount_beneath_a_missing_folder_is_the_views() {
        let binds = r#", "mounts": [{"destination": "/srv/data", "type": "bind", "source": "data", "options": ["bind"]}]"#;
        let layout = layout(&plan(binds), "/home/alice/b", &table()).unwrap();
        let data = at(&layout, "/srv/data").unwrap();
        assert_eq!(
            (data.source.clone(), data.folder),
            (Source::Person("/home/alice/b/data".into()), true)
        );
        // The root filesystem has no /srv: the view's own folder, which
        // takes no new files, with nothing under it.
        assert!(at(&layout, "/srv").is_none());
    }

    #[test]
    fn a_bind_source_follows_its_links_as_mount_does() {
        // The person's /tmp is a link to /system/tmp, as /etc may be.
        let mut table = table();
        table.0.insert("person:/system".into(), vec![entry("tmp", Kind::Folder)]);
        let binds = r#", "mounts": [{"destination": "/mnt/tmp", "type": "bind", "source": "/tmp", "options": ["bind"]}]"#;
        let layout = layout(&plan(binds), "/b", &table).unwrap();
        let place = layout.attaches.iter().find(|a| a.at == "/mnt/tmp").unwrap();
        assert_eq!(
            (place.source.clone(), place.folder),
            (Source::Person("/system/tmp".into()), true)
        );
    }

    #[test]
    fn a_bind_source_that_is_not_there_is_refused() {
        let gone = r#", "mounts": [{"destination": "/x", "type": "bind", "source": "/nope", "options": ["bind"]}]"#;
        let refused = super::layout(&plan(gone), "/b", &[], &table()).unwrap_err();
        assert!(refused.contains("binds /x from /nope, which is not there"), "{refused}");
    }

    #[test]
    fn the_mount_lines_follow_the_mounts_in_order() {
        let layout = layout(&plan(MOUNTS), "/b", &table()).unwrap();
        let kinds: Vec<&str> = layout.mounts.iter().map(|mount| mount.kind).collect();
        assert_eq!(
            kinds,
            ["rootfs", "proc", "tmpfs", "devpts", "tmpfs", "sysfs", "cgroup2", "bind"]
        );
        assert!(!layout.mounts[5].write);
        // The device each shows is the file's source, and a bind's the
        // path it binds, as runtime-tools' runtimetest reads them back.
        let sources: Vec<&str> = layout.mounts.iter().map(|mount| mount.source.as_str()).collect();
        assert_eq!(
            sources,
            ["rootfs", "proc", "tmpfs", "devpts", "shm", "sysfs", "cgroup", "/home/alice/hosts"]
        );
    }

    #[test]
    fn a_later_mount_at_the_same_place_replaces_the_earlier() {
        let twice = r#", "mounts": [
            {"destination": "/tmp", "type": "tmpfs", "source": "a"},
            {"destination": "/tmp", "type": "bind", "source": "/home/alice", "options": ["bind"]}]"#;
        let layout = layout(&plan(twice), "/b", &table()).unwrap();
        assert_eq!(at(&layout, "/tmp").unwrap().source, Source::Person("/home/alice".into()));
        assert_eq!(layout.attaches.iter().filter(|attach| attach.at == "/tmp").count(), 1);
    }

    #[test]
    fn a_mount_beneath_a_link_of_the_root_filesystem_follows_the_link() {
        let under = r#", "mounts": [{"destination": "/bin/x", "type": "tmpfs", "source": "a"}]"#;
        let layout = layout(&plan(under), "/b", &table()).unwrap();
        assert!(at(&layout, "/bin/x").is_none() && at(&layout, "/bin").is_none());
        let bin = at(&layout, "/usr/bin").unwrap();
        assert_eq!((bin.source.clone(), bin.under), (Source::Rootfs("usr/bin".into()), true));
        assert_eq!(at(&layout, "/usr/bin/x").unwrap().source, Source::Memory { size: 0 });
        assert!(at(&layout, "/usr/bin/sh").is_none());
        assert_eq!(layout.mounts[1].at, "/usr/bin/x");
    }

    #[test]
    fn a_place_beneath_a_link_of_the_view_is_left_out() {
        let under = r#", "mounts": [{"destination": "/dev/fd/9", "type": "tmpfs", "source": "a"}]"#;
        let layout = layout(&plan(under), "/b", &table()).unwrap();
        assert!(at(&layout, "/dev/fd/9").is_none());
        assert!(layout.notes.iter().any(|note| note == "/dev/fd/9 is left out: /dev/fd is a link"));
    }

    #[test]
    fn a_view_holds_each_place_and_each_folder_on_the_way_to_one() {
        let place = |at: &str| Attach {
            at: at.into(),
            source: Source::Memory { size: 0 },
            write: true,
            folder: true,
            under: false,
        };
        let attaches = ["/", "/a/b/c", "/a/d", "/e"].map(place);
        // The root, /a, /a/b, /a/b/c, /a/d and /e.
        assert_eq!(view_files(&attaches), 6);
    }

    #[test]
    fn linuxds_root_is_the_persons_with_the_containers_processes() {
        let attaches = linuxd_root(&table()).unwrap();
        let names: Vec<(&str, &Source)> =
            attaches.iter().map(|attach| (attach.at.as_str(), &attach.source)).collect();
        assert_eq!(
            names,
            [
                ("/.hidden", &Source::Person("/.hidden".into())),
                ("/system", &Source::Person("/system".into())),
                ("/home", &Source::Person("/home".into())),
                ("/tmp", &Source::Link("/system/tmp".into())),
                ("/processes", &Source::Processes),
            ]
        );
        // The root's file is read alone; its folders take changes.
        let write: Vec<bool> = attaches.iter().map(|attach| attach.write).collect();
        assert_eq!(write, [false, true, true, false, false]);
    }
}
