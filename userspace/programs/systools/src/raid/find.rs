// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which disk or volume of a controller a person means: a bay as `4` or
//! `0:4` (backplane and slot, the backplanes counted from 0) or as
//! `raid0:bay4`, and a volume by its name or its `sd` name. A word that
//! names none, or more than one, gets an answer that lists what there is.

use super::{Controller, Disk, Volume};

/// The disks of `controller` as a bay is typed.
fn bay_word(disk: &Disk, backplanes: bool) -> Option<String> {
    let slot = disk.slot?;
    match disk.index {
        Some(index) if backplanes => Some(format!("{index}:{slot}")),
        _ => Some(slot.to_string()),
    }
}

fn bays(controller: &Controller) -> String {
    let mut indexes: Vec<u32> = controller.disks.iter().filter_map(|disk| disk.index).collect();
    indexes.sort_unstable();
    indexes.dedup();
    let words: Vec<String> =
        controller.disks.iter().filter_map(|disk| bay_word(disk, indexes.len() > 1)).collect();
    if words.is_empty() { "there are none".into() } else { words.join(", ") }
}

/// The backplane, where one is named, and the slot that `bay` gives as `4`
/// or `0:4`.
///
/// # Errors
///
/// It is neither.
pub(crate) fn parse_bay(bay: &str) -> Result<(Option<u32>, u32), String> {
    let number =
        |text: &str| text.parse::<u32>().ok().filter(|_| text.bytes().all(|b| b.is_ascii_digit()));
    let parsed = match bay.split_once(':') {
        Some((index, slot)) => number(index).map(Some).zip(number(slot)),
        None => number(bay).map(|slot| (None, slot)),
    };
    parsed.ok_or_else(|| {
        format!("{bay} is not a bay: give a slot, as 4, or a backplane and slot, as 0:4")
    })
}

/// The disk of `controller` at `bay`.
///
/// # Errors
///
/// No disk is there, or more than one is, with the bays there are.
pub(crate) fn disk_at<'a>(controller: &'a Controller, bay: &str) -> Result<&'a Disk, String> {
    let found: Vec<&Disk> = if bay.starts_with("raid") {
        let named = |disk: &&Disk| controller.member_name(disk).as_deref() == Some(bay);
        controller.disks.iter().filter(named).collect()
    } else {
        let (index, slot) = parse_bay(bay)?;
        controller
            .disks
            .iter()
            .filter(|disk| disk.slot == Some(slot) && index.is_none_or(|i| disk.index == Some(i)))
            .collect()
    };
    match found.as_slice() {
        [disk] => Ok(disk),
        [] => Err(format!(
            "controller {} has no disk in bay {bay}; its bays are {}",
            controller.n,
            bays(controller)
        )),
        _ => Err(format!(
            "more than one disk is in bay {bay}; give the backplane too: {}",
            bays(controller)
        )),
    }
}

/// A volume as a person tells it from the others: its name, its `sd` name,
/// or its number.
pub(crate) fn volume_word(volume: &Volume) -> String {
    let name = volume.name.as_deref().filter(|name| !name.is_empty());
    name.or(volume.os.as_deref()).map_or_else(|| volume.target.to_string(), str::to_string)
}

fn volumes(controller: &Controller) -> String {
    let words: Vec<String> = controller
        .volumes
        .iter()
        .map(|volume| {
            let os = volume.os.as_deref().map_or_else(String::new, |os| format!(", {os}"));
            format!("{} ({}{os})", volume_word(volume), volume.level_words())
        })
        .collect();
    if words.is_empty() { "there are none".into() } else { words.join(", ") }
}

/// The volume of `controller` that `word` names: by its name, else its
/// `sd` name, else its number, which a volume with neither has alone.
/// `raid0:vol1` names volume number 1 of controller 0, whatever any volume
/// is called, for a caller that has the number.
///
/// # Errors
///
/// None is named so, or more than one is, with the volumes there are.
pub(crate) fn volume_named<'a>(
    controller: &'a Controller,
    word: &str,
) -> Result<&'a Volume, String> {
    let matching = |is: &dyn Fn(&Volume) -> bool| -> Vec<&'a Volume> {
        controller.volumes.iter().filter(|volume| is(volume)).collect()
    };
    let numbered = word.strip_prefix(&format!("raid{}:vol", controller.n));
    let mut found = matching(&|v| {
        numbered.is_none()
            && !word.is_empty()
            && (v.name.as_deref() == Some(word) || v.os.as_deref() == Some(word))
    });
    if found.is_empty() {
        found = matching(&|v| numbered.unwrap_or(word).parse() == Ok(v.target));
    }
    match found.as_slice() {
        [volume] => Ok(volume),
        [] => Err(format!(
            "controller {} has no volume {word}; it has {}",
            controller.n,
            volumes(controller)
        )),
        _ => Err(format!(
            "more than one volume is called {word}; give the sd name: {}",
            volumes(controller)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raid::fixture::Tree;
    use crate::raid::read;

    fn controller(disks: &str, volumes: &str) -> Controller {
        let tree = Tree::new();
        tree.put(0, "disks", disks);
        tree.put(0, "volumes", volumes);
        read(tree.path()).remove(0)
    }

    #[test]
    fn a_bay_is_a_slot_or_a_backplane_and_slot_or_the_member_name() {
        let one = controller("id=7\tenclosure=32\tindex=0\tslot=4\n", "");
        for bay in ["4", "0:4", "raid0:bay4"] {
            assert_eq!(disk_at(&one, bay).unwrap().id, 7, "{bay}");
        }
        let error = disk_at(&one, "5").unwrap_err();
        assert_eq!(error, "controller 0 has no disk in bay 5; its bays are 4");
        assert!(disk_at(&one, "four").unwrap_err().contains("is not a bay"));
        assert!(disk_at(&one, "1:4").is_err() && disk_at(&one, "raid1:bay4").is_err());
    }

    #[test]
    fn a_slot_in_two_backplanes_needs_the_backplane() {
        let two = controller(
            "id=1\tenclosure=32\tindex=0\tslot=4\nid=2\tenclosure=33\tindex=1\tslot=4\n",
            "",
        );
        let error = disk_at(&two, "4").unwrap_err();
        assert!(error.ends_with("give the backplane too: 0:4, 1:4"), "{error}");
        assert_eq!(disk_at(&two, "1:4").unwrap().id, 2);
    }

    #[test]
    fn a_volume_is_named_by_name_sd_name_or_number() {
        let found = controller(
            "",
            "target=0\tname=data\tlevel=raid1\tos=sda\ntarget=1\tname=data\tlevel=raid0\tos=sdb\n\
             target=2\tlevel=raid5\n",
        );
        assert_eq!(volume_named(&found, "sdb").unwrap().target, 1);
        assert_eq!(volume_named(&found, "2").unwrap().target, 2);
        let error = volume_named(&found, "data").unwrap_err();
        assert!(error.starts_with("more than one volume is called data"), "{error}");
        let error = volume_named(&found, "sdz").unwrap_err();
        assert!(
            error.contains("it has data (RAID 1, sda), data (RAID 0, sdb), 2 (RAID 5)"),
            "{error}"
        );
    }
}
