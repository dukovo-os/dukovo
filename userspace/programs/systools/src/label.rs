// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! label(1): what a volume is called, and calling it something else, as
//! fatlabel, exfatlabel, ntfslabel, e2label and `btrfs filesystem label`
//! do for their formats (ADR 1223). A volume at `/volumes` is unmounted for
//! it and mounted again at the place of its new name, its owner's as
//! before. authd(8) has it change the drives that a person renames, so
//! that what a stranger's drive holds is read in a process of its own, and
//! without root's rights it asks authd for that itself.

use std::ffi::OsString;
use std::io::{self, Write};

use disk::label::{Format, Refused, set};
use file_work::drives::Ask;

use crate::args::{Arg, Args};
use crate::drives::ask::{asks_for, have_done};
use crate::probe::{self, Filesystem};
use crate::util::{self, Fail, usage};
use crate::{blockdev, df, eject, volumed};

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut operands: Vec<OsString> = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) if operands.len() < 2 => operands.push(operand),
            other => return Err(args.unknown(&other)),
        }
    }
    let mut operands = operands.into_iter();
    let what = operands.next().ok_or_else(|| usage("no volume given".into()))?;
    let what = what.to_string_lossy();
    let mounts = volumed::volume_mounts().map_err(|e| util::failed(&"/processes/mounts", e))?;
    let mount = match eject::named(&mounts, &what).as_slice() {
        [] => None,
        [one] => Some(*one),
        [..] => return Err(util::fail(format!("{what} has several volumes; name one of them"))),
    };
    let device = match mount {
        Some(mount) => mount.source.clone(),
        None => what.strip_prefix("/devices/").unwrap_or(&what).to_owned(),
    };
    let mut out = io::stdout().lock();
    let Some(name) = operands.next() else {
        let label = found(&device)?.label.unwrap_or_default();
        writeln!(out, "{label}")?;
        return Ok(0);
    };
    let name =
        name.into_string().map_err(|_| util::fail("the name is not text in UTF-8".into()))?;
    if let Some(drive) = asks_for(&what) {
        have_done(&Ask::Rename { name: drive.clone(), to: name }, &drive)?;
        writeln!(out, "label: {drive} has its new name")?;
        return Ok(0);
    }
    let format = format_of(found(&device)?.kind)
        .ok_or_else(|| util::fail(format!("{device}: its format's labels cannot be changed")))?;
    let refused = |refused| util::fail(format!("{device}: {}", words(refused, &name)));
    format.takes(&name).map_err(refused)?;
    let Some(mount) = mount else {
        return change(&device, format, &name).map(|()| 0);
    };
    let place = df::mount_path(mount);
    volumed::unmount(&place)
        .map_err(|why| util::fail(format!("{}: cannot unmount: {why}", place.display())))?;
    let changed = change(&device, format, &name);
    // As its owner's again, also if its name stayed.
    let said = volumed::mount_volume(&device, |_| mount.owner).said;
    changed?;
    writeln!(out, "label: {said}")?;
    Ok(0)
}

/// What is on the device `name`.
fn found(name: &str) -> Result<Filesystem, Fail> {
    probe::reader(name)
        .and_then(|mut read| probe::filesystem(&mut read))
        .ok_or_else(|| util::fail(format!("{name}: no such volume, or none that Dukovo reads")))
}

/// The format whose labels are changed, of a filesystem that libblkid calls
/// `kind`.
fn format_of(kind: &str) -> Option<Format> {
    Format::of(match kind {
        "vfat" => b"fat",
        "ext2" | "ext3" => b"ext4",
        other => other.as_bytes(),
    })
}

/// Calls the volume of `format` on the device `name`, which is mounted
/// nowhere, `label`.
fn change(name: &str, format: Format, label: &str) -> Result<(), Fail> {
    let opened = blockdev::open(name.as_ref(), true, None)?;
    let uses = opened.uses();
    if uses != 0 {
        return Err(util::fail(blockdev::in_use(name, uses)));
    }
    if !opened.writable {
        return Err(util::fail(format!("{name} can only be read")));
    }
    let device = opened.device().map_err(|e| util::failed(&opened.shown, e))?;
    set(&device, format, label)
        .map_err(|refused| util::fail(format!("{name}: {}", words(refused, label))))
}

/// Why the volume is not called `label` now.
fn words(refused: Refused, label: &str) -> String {
    match refused {
        Refused::TooLong(fit) => {
            let start: String = label.chars().take(fit).collect();
            format!("the name is too long: its format has room for \"{start}\"")
        }
        Refused::Character(c) => format!("its format cannot have {c:?} in a name"),
        Refused::Kept(why) | Refused::Failed(why) => why,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_changed_on_the_formats_of_drives() {
        for kind in ["vfat", "exfat", "ntfs", "btrfs", "ext2", "ext3", "ext4"] {
            assert!(format_of(kind).is_some(), "{kind}");
        }
        for kind in ["swap", "BitLocker", "crypto_LUKS", "iso9660", "udf"] {
            assert!(format_of(kind).is_none(), "{kind}");
        }
    }

    #[test]
    fn a_name_that_does_not_fit_is_shown_as_far_as_it_does() {
        let said = words(Refused::TooLong(11), "Pictures of 2026");
        assert_eq!(said, "the name is too long: its format has room for \"Pictures of\"");
        assert_eq!(words(Refused::Character('.'), ""), "its format cannot have '.' in a name");
    }
}
