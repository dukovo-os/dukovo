// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drives a person sees, and what is done with one for them (ADR
//! 1223).
//!
//! volumed(8) looks at the disks and writes the list ([`Listed`]). authd(8)
//! does what a person asks of a drive in it ([`act`]), as root.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use disk::label::{self, Format};
use file_work::drives::{Ask, Drive, Kind, List, MOST, PATH, Refused, State, Whose};
use settings_file::files::Files;
use sysapi::dir::Dir;
use sysapi::mounts::EVERYONE;

use crate::eject::Unpulled;
use crate::probe::{self, Filesystem};
use crate::proc::{self, Mount};
use crate::unlock::Locked;
use crate::util;
use crate::{df, eject, volumed};

pub(crate) mod ask;

/// The types of partitions that hold nothing for a person, as
/// `/kernel/block` gives them: Microsoft's reserved one, and the one GRUB
/// starts from.
const HIDDEN: [&str; 2] =
    ["e3c9e316-0b5c-4db8-817d-f92df00215ae", "21686148-6449-6e6f-744e-656564454649"];

/// The most bytes that authd reads of the list, which holds [`MOST`] drives:
/// a name, a maker and a number take a few hundred each.
const LIST_MOST: u64 = (MOST as u64) << 12;

/// A disk, a partition or an unlocked volume that can be a drive, and what
/// the kernel and its first sectors say of it.
#[derive(Clone, Debug, Default)]
struct Part {
    /// Its name in `/devices`.
    device: String,
    /// The disk it is on.
    disk: String,
    /// How that is attached.
    transport: Option<String>,
    /// That is an optical drive.
    is_disc: bool,
    /// Its medium comes and goes.
    is_removable: bool,
    size: u64,
    maker: Option<String>,
    parttype: Option<String>,
    /// It refuses writes itself.
    refuses: bool,
    /// Its mount that people use, as [`people_use`] finds it.
    mount: Option<Mount>,
    /// Dukovo is on it.
    is_systems: bool,
    /// It is mounted elsewhere, or used in another way.
    is_used: bool,
    found: Option<Filesystem>,
    /// What BitLocker says it is, if it is locked with it.
    description: Option<String>,
    /// Windows' memory is in it.
    is_asleep: bool,
}

impl Part {
    /// The one of the device `name`, with `mounts` as they are.
    fn read(name: &str, mounts: &[Mount]) -> Part {
        let disk = eject::disk_of(name).to_owned();
        let of_disk = |what: &str| probe::block_text(&disk, what);
        let own: Vec<&Mount> = mounts.iter().filter(|mount| mount.source == name).collect();
        let (mount, is_systems) = people_use(&own);
        let mount = mount.cloned();
        let found = probe::reader(name).and_then(|mut read| probe::filesystem(&mut read));
        let is_bitlocker = found.as_ref().is_some_and(|found| found.kind == "BitLocker");
        let is_asleep = mount.as_ref().is_some_and(|mount| {
            mount.kind == "ntfs" && mount.read_only && is_asleep(&df::mount_path(mount))
        });
        Part {
            device: name.to_owned(),
            transport: of_disk("transport"),
            is_disc: of_disk("disc").is_some(),
            is_removable: of_disk("removable").as_deref() == Some("1"),
            size: probe::block_text(name, "size").and_then(|n| n.parse().ok()).unwrap_or(0) * 512,
            maker: of_disk("device/model").filter(|maker| !maker.is_empty()),
            parttype: probe::block_text(name, "parttype"),
            refuses: probe::block_text(name, "ro").as_deref() == Some("1"),
            is_used: mount.is_none() && !own.is_empty(),
            mount,
            is_systems,
            description: is_bitlocker.then(|| Locked::open(name).ok()?.description()).flatten(),
            is_asleep,
            found,
            disk,
        }
    }

    /// What it is.
    fn kind(&self) -> Kind {
        if self.is_systems {
            Kind::System
        } else if self.is_disc {
            Kind::Disc
        } else if self.transport.as_deref() == Some("usb") {
            Kind::Usb
        } else if self.disk.starts_with("mmcblk") && self.is_removable {
            Kind::Card
        } else {
            Kind::Inside
        }
    }

    /// The drive a person sees, whose name none of `taken` is. None for
    /// what is nobody's to open: parts that machines start from, and one
    /// inside the machine that is not mounted for people.
    fn drive(&self, taken: &BTreeSet<String>) -> Option<Drive> {
        let kind = self.kind();
        let found = self.found.as_ref();
        let lock = found.and_then(Filesystem::lock);
        let state = match &self.mount {
            Some(mount) if !mount.read_only => State::Open,
            Some(_) if self.is_asleep && !self.refuses => State::Asleep,
            Some(_) => State::ReadOnly,
            None if self.is_used || self.size == 0 => return None,
            None if lock.is_some() => State::Locked,
            None if kind == Kind::Inside => return None,
            None if self.parttype.as_deref().is_some_and(|kind| HIDDEN.contains(&kind)) => {
                return None;
            }
            None => State::Unreadable,
        };
        // The folders of the system's disk make up the whole tree.
        let place = match kind {
            Kind::System => Some(PathBuf::from("/")),
            _ => self.mount.as_ref().map(df::mount_path),
        };
        let name = match &place {
            _ if kind == Kind::System => None,
            Some(place) => Some(place.file_name()?.to_string_lossy().into_owned()),
            None => {
                let label = match &self.description {
                    Some(said) => Some(named_by_windows(said)),
                    None => found.and_then(|found| found.label.as_deref()),
                };
                Some(volumed::place_for(label, &self.device, |name| taken.contains(name)))
            }
        };
        let format = self.mount.as_ref().and_then(|mount| {
            let known = volumed::KINDS.iter().find(|(kind, _)| *kind == mount.kind.as_bytes())?.1;
            // How large a file can be on it, and in how many names, is a
            // matter of which FAT it is.
            let version = found.map(|found| &*found.version).filter(|_| known == "FAT");
            Some(version.filter(|version| version.starts_with(known)).unwrap_or(known).to_owned())
        });
        // A locked drive says what locked it.
        let format = format.or_else(|| lock.filter(|_| state == State::Locked).map(str::to_owned));
        Some(Drive {
            name,
            device: self.device.clone(),
            place: place.map(|place| place.to_string_lossy().into_owned()),
            kind,
            state,
            format,
            size: self.size,
            maker: self.maker.clone(),
            number: found.and_then(|found| found.uuid.clone()),
            whose: match self.mount.as_ref().and_then(|mount| mount.owner) {
                Some(EVERYONE) => Whose::Everyone,
                Some(owner) => Whose::Person(owner),
                None => Whose::Files,
            },
        })
    }
}

/// Which of the mounts `own` of one device people use, and whether it is
/// the device that Dukovo is on.
///
/// `/` itself is in memory where Dukovo is installed: Spark mounts each part
/// of the system's disk at a folder of its own, `/system` to be read only,
/// and the whole disk in `/volumes` as well. What people can do with it is
/// what they can do in `/users`.
fn people_use<'a>(own: &[&'a Mount]) -> (Option<&'a Mount>, bool) {
    let at = |path: &str| own.iter().copied().find(|it| df::mount_path(it) == Path::new(path));
    if let Some(systems) = at("/").or_else(|| at("/system")) {
        return (at("/users").or(Some(systems)), true);
    }
    let in_volumes = |mount: &Mount| df::mount_path(mount).parent() == Some(Path::new("/volumes"));
    (own.iter().copied().find(|mount| in_volumes(mount)), false)
}

/// Whether the Windows on the NTFS volume mounted at `place` is asleep on
/// it: its memory is in `hiberfil.sys` then, which begins with these
/// letters, and with others once it has woken.
fn is_asleep(place: &Path) -> bool {
    let mut begins = [0; 4];
    let read = std::fs::File::open(place.join("hiberfil.sys"))
        .and_then(|mut file| io::Read::read_exact(&mut file, &mut begins));
    read.is_ok() && begins.eq_ignore_ascii_case(b"hibr")
}

/// The volume's name in `description`, which Windows writes as `COMPUTER
/// NAME 3/14/2025` when it encrypts one: that of the computer for a volume
/// without a name, and all of it if it was written in another way.
fn named_by_windows(description: &str) -> &str {
    let is_date = |word: &str| {
        word.len() >= 6
            && word.contains(|c: char| c.is_ascii_digit())
            && word.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '.' | '-'))
    };
    match description.trim().rsplit_once(' ') {
        Some((before, date)) if is_date(date) => {
            let before = before.trim_end();
            before.split_once(' ').map_or(before, |(_, name)| name.trim_start())
        }
        _ => description.trim(),
    }
}

/// The drives: the system's first, those inside the machine, and then what
/// is plugged in.
fn found() -> io::Result<Vec<Drive>> {
    let mounts = proc::mounts()?;
    let names: BTreeSet<String> = probe::devices()?.into_iter().map(|(name, _)| name).collect();
    let parts = names.iter().filter(|name| {
        // An unlocked volume is the drive then, and not the one it is in.
        volumed::is_volume(name, &names)
            && !names.iter().any(|other| probe::under(other) == Some(name.as_str()))
    });
    Ok(drives_of(parts.map(|name| Part::read(name, &mounts)).collect()))
}

/// The drives that `parts` are.
fn drives_of(mut parts: Vec<Part>) -> Vec<Drive> {
    // Those with a place have their name from it, and the others get one
    // that is left.
    parts.sort_by_key(|part| part.mount.is_none());
    let mut taken = BTreeSet::new();
    let mut drives: Vec<Drive> = Vec::new();
    for part in parts {
        if let Some(drive) = part.drive(&taken) {
            taken.extend(drive.name.clone());
            drives.push(drive);
        }
    }
    let order = |kind| match kind {
        Kind::System => 0,
        Kind::Inside => 1,
        Kind::Usb | Kind::Card | Kind::Disc => 2,
    };
    drives.sort_by(|a, b| (order(a.kind), &a.device).cmp(&(order(b.kind), &b.device)));
    drives.truncate(MOST);
    drives
}

/// The list as volumed last wrote it.
#[derive(Default)]
pub(crate) struct Listed(Option<List>);

/// What a person plugged in and what they pulled out, of the drives that
/// were open.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Changed {
    pub(crate) came: Vec<Drive>,
    pub(crate) went: Vec<Drive>,
}

impl Listed {
    /// Writes the drives as they are, unless the file has them already, and
    /// says what changed since they were written last. Those there at the
    /// first time did not come.
    pub(crate) fn write(&mut self) -> io::Result<Changed> {
        let now = List { drives: found()? };
        if self.0.as_ref() == Some(&now) {
            return Ok(Changed::default());
        }
        let part = format!("{PATH}.new");
        std::fs::write(&part, now.write())?;
        std::fs::rename(&part, PATH)?;
        let changed = self.0.as_ref().map_or_default(|before| changed(before, &now));
        self.0 = Some(now);
        Ok(changed)
    }
}

/// What changed in the drives a person carries, from `before` to `now`.
fn changed(before: &List, now: &List) -> Changed {
    let not_in =
        |list: &List, drive: &Drive| !list.carried().any(|other| other.called() == drive.called());
    Changed {
        came: now.carried().filter(|drive| not_in(before, drive)).cloned().collect(),
        went: before.carried().filter(|drive| not_in(now, drive)).cloned().collect(),
    }
}

/// Whether the device `name` is of something a person carries.
pub(crate) fn is_carried(name: &str) -> bool {
    matches!(Part::read(name, &[]).kind(), Kind::Usb | Kind::Card | Kind::Disc)
}

/// Whether an administrator made the drive with the number `number`
/// everyone's.
pub(crate) fn is_everyones(number: &str) -> bool {
    let (files, _) = Files::read(Path::new(settings_file::files::SYSTEM), None);
    files.drives.everyone.contains(number)
}

/// The drive called `name` in volumed's list, which `person` may have
/// something done with. authd reads no disk itself: what a stranger's holds
/// was read by volumed, which has the disks and little else.
pub(crate) fn drive(name: &str, person: u32) -> Result<Drive, Refused> {
    let is_it = |drive: &Drive| drive.name.as_deref() == Some(name);
    let drive = listed()?.drives.into_iter().find(is_it).ok_or(Refused::Gone)?;
    match drive.whose {
        Whose::Person(owner) if owner != person => Err(Refused::NotAllowed),
        _ => Ok(drive),
    }
}

/// volumed's list.
pub(crate) fn listed() -> Result<List, Refused> {
    let (folder, file) = PATH.rsplit_once('/').unwrap_or_default();
    let read = Dir::open(folder).and_then(|folder| folder.read(file, LIST_MOST));
    let (text, _) = read.map_err(|error| failed(&error))?;
    let text = String::from_utf8_lossy(&text);
    List::read(&text).map_err(|error| Refused::Failed(format!("{PATH}: {error}")))
}

fn failed(error: &io::Error) -> Refused {
    Refused::Failed(util::strip_os_error(error))
}

/// How the drive is mounted, which only one with a name is asked for: never
/// the system's.
fn mount_of(drive: &Drive) -> Result<Mount, Refused> {
    let mounts = volumed::volume_mounts().map_err(|error| failed(&error))?;
    let is_it = |mount: &Mount| mount.source == drive.device;
    mounts.into_iter().find(is_it).ok_or(Refused::Gone)
}

/// The locked drive called `name`, which `person` may have unlocked.
pub(crate) fn locked(name: &str, person: u32) -> Result<Drive, Refused> {
    let drive = drive(name, person)?;
    if drive.state == State::Locked { Ok(drive) } else { Err(Refused::Gone) }
}

/// The own number of `drive` and how it is mounted, if it can be everyone's.
pub(crate) fn shareable(drive: &Drive) -> Result<(&str, Mount), Refused> {
    let mount = mount_of(drive)?;
    let number = drive.number.as_deref().ok_or(Refused::NotAllowed)?;
    if !volumed::keeps_no_owners(mount.kind.as_bytes()) {
        return Err(Refused::NotAllowed);
    }
    Ok((number, mount))
}

/// Does what `person`, whose session is in front, asks of `drive`, which is
/// the one that authd found by its name and, for [`Ask::Everyone`], had an
/// administrator allow it of. authd does [`Ask::Unlock`] and [`Ask::Eject`]
/// itself. `called`
/// gives the name of the app that a process is of, if it is one's.
pub(crate) fn act(
    ask: &Ask,
    drive: &Drive,
    person: u32,
    called: impl Fn(u64) -> Option<String>,
) -> Result<(), Refused> {
    match ask {
        Ask::Rename { to, .. } => {
            let mount = mount_of(drive)?;
            let format = Format::of(mount.kind.as_bytes());
            let format = format.filter(|_| drive.can_be_ejected()).ok_or(Refused::NotAllowed)?;
            if mount.read_only {
                return Err(Refused::ReadOnly);
            }
            format.takes(to).map_err(of_label)?;
            again(drive, &mount, called, || set_label(&drive.device, to).map(|()| mount.owner))
        }
        Ask::Everyone { everyone, .. } => {
            let (number, mount) = shareable(drive)?;
            again(drive, &mount, called, || {
                set_everyones(number, *everyone).map_err(Refused::Failed)?;
                let is_theirs = drive.kind == Kind::Usb;
                Ok(if *everyone { Some(EVERYONE) } else { is_theirs.then_some(person) })
            })
        }
        Ask::Eject { .. } | Ask::Unlock { .. } => Err(Refused::NotAllowed),
    }
}

/// Whether `drive`, which authd found by its name, is still there and one
/// that is taken out.
pub(crate) fn can_leave(drive: &Drive) -> Result<(), Refused> {
    if drive.can_be_ejected() { is_there(drive) } else { Err(Refused::NotAllowed) }
}

/// Why it was not ejected.
pub(crate) fn unpulled(why: Unpulled) -> Refused {
    match why {
        Unpulled::Busy { users, .. } => Refused::InUse(users),
        Unpulled::Other(why) => Refused::Failed(why),
    }
}

/// Has label(1) call the volume on `device`, which is mounted nowhere,
/// `label`.
fn set_label(device: &str, label: &str) -> Result<(), Refused> {
    let ran = Command::new("/system/commands/label")
        .args(["--", device, label])
        .output()
        .map_err(|error| failed(&error))?;
    if ran.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    Err(Refused::Failed(said.lines().next().unwrap_or("label(1) failed").to_owned()))
}

/// Whether the device of `drive` is still that drive's, and not another
/// one's that was plugged in since.
fn is_there(drive: &Drive) -> Result<(), Refused> {
    if volumed::number_of(&drive.device) == drive.number { Ok(()) } else { Err(Refused::Gone) }
}

/// Mounts `drive`, which is mounted as `mount` says, again after `between`,
/// which says whose it is to be; it stays as it was if that fails. It has
/// the place of the name it has then. Another drive that has its device by
/// now is left alone, and one that comes in the middle is nobody's.
fn again(
    drive: &Drive,
    mount: &Mount,
    called: impl Fn(u64) -> Option<String>,
    between: impl FnOnce() -> Result<Option<u32>, Refused>,
) -> Result<(), Refused> {
    is_there(drive)?;
    let place = df::mount_path(mount);
    volumed::take_away(&place).map_err(|error| in_use(&error, place, called))?;
    let done = between();
    let owner = *done.as_ref().unwrap_or(&mount.owner);
    let mounted = volumed::mount_volume(&mount.source, |number| {
        owner.filter(|_| number == drive.number.as_deref())
    });
    match mounted.at {
        Some(_) => done.map(drop),
        None => Err(Refused::Failed(mounted.said)),
    }
}

/// Why the volume at `place` cannot be unmounted, which `error` says.
fn in_use(error: &io::Error, place: PathBuf, called: impl Fn(u64) -> Option<String>) -> Refused {
    let users = match error.raw_os_error() {
        Some(libc::EBUSY) => eject::users(&[place], called),
        _ => Vec::new(),
    };
    if users.is_empty() { failed(error) } else { Refused::InUse(users) }
}

/// Why a drive did not get its new name.
fn of_label(refused: label::Refused) -> Refused {
    match refused {
        label::Refused::TooLong(fit) => Refused::TooLong(fit),
        label::Refused::Character(c) => Refused::Character(c),
        label::Refused::Kept(why) | label::Refused::Failed(why) => Refused::Failed(why),
    }
}

/// Puts the drive's number into the system's settings of files, or takes it
/// out.
fn set_everyones(number: &str, everyone: bool) -> Result<(), String> {
    let path = Path::new(settings_file::files::SYSTEM);
    settings_file::change(path, |text| {
        // The file has `text`, and keeps it while this runs.
        let (files, _) = Files::read(path, None);
        let mut drives = files.drives.everyone;
        let changes = if everyone { drives.insert(number.into()) } else { drives.remove(number) };
        if !changes {
            return Ok(None);
        }
        let drives = drives.into_iter().collect::<Vec<_>>().into();
        settings_file::with(text, &["drives"], "everyone", &drives).map(Some)
    })
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of the disk `disk`, attached by `transport`.
    fn part(device: &str, disk: &str, transport: &str) -> Part {
        Part {
            device: device.into(),
            disk: disk.into(),
            transport: Some(transport.into()),
            size: 1 << 34,
            ..Part::default()
        }
    }

    fn mounted(part: Part, at: &str, kind: &str, owner: Option<u32>) -> Part {
        let mount = Mount {
            source: part.device.clone(),
            path: at.into(),
            kind: kind.into(),
            read_only: false,
            label: None,
            owner,
            unwritten: false,
        };
        Part { mount: Some(mount), is_systems: at == "/", ..part }
    }

    fn holding(part: Part, kind: &'static str, label: Option<&str>) -> Part {
        let label = label.map(Into::into);
        Part { found: Some(Filesystem { kind, label, ..Filesystem::default() }), ..part }
    }

    #[test]
    fn a_person_sees_what_can_be_opened_and_all_that_was_plugged_in() {
        let parts = vec![
            // Two sticks with a name in common, one of them unreadable to
            // Dukovo.
            holding(part("sdc1", "sdc", "usb"), "hfs", Some("HOLIDAY")),
            mounted(part("sdb1", "sdb", "usb"), "/volumes/HOLIDAY", "exfat", Some(1000)),
            // Microsoft's reserved partition on a disk that is plugged in.
            Part { parttype: Some(HIDDEN[0].into()), ..part("sdb2", "sdb", "usb") },
            // The system's disk, with room to swap to and Windows beside it.
            holding(part("sda3", "sda", "sata"), "swap", None),
            mounted(part("sda2", "sda", "sata"), "/", "btrfs", None),
            holding(part("sda4", "sda", "sata"), "BitLocker", None),
            mounted(part("sda5", "sda", "sata"), "/volumes/Data", "ntfs", Some(EVERYONE)),
            Part { is_used: true, ..part("sdd1", "sdd", "usb") },
        ];
        let drives = drives_of(parts);
        let shown: Vec<_> =
            drives.iter().map(|it| (it.name.as_deref(), it.kind, it.state, it.whose)).collect();
        assert_eq!(
            shown,
            [
                (None, Kind::System, State::Open, Whose::Files),
                (Some("sda4"), Kind::Inside, State::Locked, Whose::Files),
                (Some("Data"), Kind::Inside, State::Open, Whose::Everyone),
                (Some("HOLIDAY"), Kind::Usb, State::Open, Whose::Person(1000)),
                (Some("HOLIDAY-sdc1"), Kind::Usb, State::Unreadable, Whose::Files),
            ]
        );
        assert_eq!(drives[0].place.as_deref(), Some("/"));
        assert_eq!(drives[3].format.as_deref(), Some("exFAT"));
        assert_eq!(drives[3].place.as_deref(), Some("/volumes/HOLIDAY"));
    }

    #[test]
    fn the_system_s_disk_is_known_by_the_folders_it_is_mounted_at() {
        let used = |mounts: &str, device: &str| {
            let mounts = proc::parse_mounts(mounts.as_bytes());
            let own: Vec<&Mount> = mounts.iter().filter(|mount| mount.source == device).collect();
            let (mount, is_systems) = people_use(&own);
            (mount.map(|mount| (df::mount_path(mount), mount.read_only)), is_systems)
        };
        let installed = "tmpfs / tmpfs rw\n\
                         sda5 /volumes/sda5 btrfs rw\n\
                         sda5 /system btrfs ro\n\
                         sda5 /system/settings btrfs rw\n\
                         sda5 /users btrfs rw\n\
                         sdb1 /volumes/HOLIDAY exfat rw\n\
                         sdc1 /shared ext4 rw\n";
        assert_eq!(used(installed, "sda5"), (Some(("/users".into(), false)), true));
        assert_eq!(used(installed, "sdb1"), (Some(("/volumes/HOLIDAY".into(), false)), false));
        assert_eq!(used(installed, "sdc1"), (None, false), "it is used, but not by its name");
        assert_eq!(used("sda2 / ext4 rw\n", "sda2"), (Some(("/".into(), false)), true));
        let live = "tmpfs / tmpfs rw\n\
                    bootfs /system bootfs ro\n\
                    sda1 /volumes/sda1 iso9660 ro\n";
        assert_eq!(used(live, "sda1"), (Some(("/volumes/sda1".into(), true)), false));
    }

    #[test]
    fn a_fat_is_said_with_its_size() {
        let format = |kind: &str, version: &str| {
            let part = mounted(part("sdb1", "sdb", "usb"), "/volumes/A", kind, None);
            let found = Filesystem { version: version.into(), ..Filesystem::default() };
            Part { found: Some(found), ..part }.drive(&BTreeSet::new()).unwrap().format
        };
        assert_eq!(format("fat", "FAT32").as_deref(), Some("FAT32"));
        assert_eq!(format("fat", "").as_deref(), Some("FAT"));
        assert_eq!(format("exfat", "1.0").as_deref(), Some("exFAT"));
    }

    #[test]
    fn what_came_and_went_is_of_what_a_person_carries_and_is_open() {
        let list = |names: &[(&str, &str, &str)]| {
            let part = |&(device, transport, at): &(&str, &str, &str)| {
                mounted(part(device, device, transport), at, "exfat", None)
            };
            List { drives: drives_of(names.iter().map(part).collect()) }
        };
        let names = |drives: Vec<Drive>| -> Vec<String> {
            drives.iter().map(|drive| drive.called().to_owned()).collect()
        };
        let before =
            list(&[("sda1", "sata", "/volumes/DATA"), ("sdb1", "usb", "/volumes/HOLIDAY")]);
        let after = list(&[("sdc1", "sata", "/volumes/MORE"), ("sdd1", "usb", "/volumes/WORK")]);
        let Changed { came, went } = changed(&before, &after);
        assert_eq!((names(came), names(went)), (vec!["WORK".into()], vec!["HOLIDAY".into()]));
        assert_eq!(changed(&before, &before), Changed::default());
    }

    #[test]
    fn a_drive_that_is_only_read_says_whether_windows_sleeps_on_it() {
        let state = |change: fn(&mut Part)| {
            let mut part = mounted(part("sdb1", "sdb", "usb"), "/volumes/A", "ntfs", None);
            part.mount.as_mut().unwrap().read_only = true;
            change(&mut part);
            part.drive(&BTreeSet::new()).unwrap().state
        };
        assert_eq!(state(|_| {}), State::ReadOnly);
        assert_eq!(state(|part| part.is_asleep = true), State::Asleep);
        // A switch on the drive says so whatever is on it.
        assert_eq!(state(|part| (part.is_asleep, part.refuses) = (true, true)), State::ReadOnly);
    }

    #[test]
    fn a_locked_drive_has_the_name_windows_gave_it() {
        assert_eq!(named_by_windows("LAPTOP-5F3 Old laptop 3/14/2025"), "Old laptop");
        assert_eq!(named_by_windows("LAPTOP-5F3 C: 14.03.2025"), "C:");
        assert_eq!(named_by_windows("LAPTOP-5F3  2025-03-14"), "LAPTOP-5F3");
        assert_eq!(named_by_windows("LAPTOP-5F3 Backup 2"), "LAPTOP-5F3 Backup 2");
        let locked = holding(part("sdb1", "sdb", "usb"), "BitLocker", None);
        let description = Some("PC Work/home 3/14/2025".into());
        let drives = drives_of(vec![Part { description, ..locked }]);
        assert_eq!(drives[0].name.as_deref(), Some("Work_home"));
    }

    #[test]
    fn windows_is_asleep_while_its_memory_is_there() {
        let place = std::env::temp_dir().join(format!("drives-asleep-{}", std::process::id()));
        std::fs::create_dir_all(&place).unwrap();
        assert!(!is_asleep(&place));
        for (begins, asleep) in
            [("hibr..", true), ("HIBR..", true), ("wake..", false), ("h", false)]
        {
            std::fs::write(place.join("hiberfil.sys"), begins).unwrap();
            assert_eq!(is_asleep(&place), asleep, "{begins}");
        }
        std::fs::remove_dir_all(&place).unwrap();
    }
}
