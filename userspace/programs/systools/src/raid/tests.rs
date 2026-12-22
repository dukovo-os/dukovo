// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading the files of a controller.

use super::fixture::*;
use super::*;
use crate::json;

#[test]
fn a_controller_with_a_volume_and_disks_reads_whole() {
    let tree = Tree::new();
    tree.h740p();
    let found = read(tree.path());
    assert_eq!(found.len(), 1);
    let controller = &found[0];
    assert_eq!(controller.n, 0);
    let info = &controller.controller;
    assert_eq!(info.model.as_deref(), Some("PERC H740P Mini"));
    assert_eq!((info.numa, info.cache, info.temperature), (Some(0), Some(8 << 30), Some(56)));
    assert_eq!((info.fault.as_deref(), info.commands), (None, Some(256)));
    let volume = &controller.volumes[0];
    assert_eq!(volume.name, None, "an unnamed volume is `-`");
    assert_eq!((volume.disks.clone(), volume.stripe), (vec![0, 1], Some(65536)));
    assert_eq!((volume.os.as_deref(), volume.percent), (Some("sda"), None));
    assert_eq!(controller.disks.len(), 4);
    assert_eq!(controller.battery.as_ref().unwrap().voltage, Some(9450));
}

#[test]
fn a_disk_is_named_by_its_bay_and_a_passed_through_one_by_its_os_name() {
    let tree = Tree::new();
    tree.h740p();
    let controller = read(tree.path()).remove(0);
    let bays: Vec<_> = controller.disks.iter().map(|d| d.bay.as_deref().unwrap()).collect();
    assert_eq!(bays, ["Bay 0", "Bay 1", "Bay 2", "Bay 3"]);
    let behind: Vec<_> =
        controller.members().filter_map(|disk| controller.member_name(disk)).collect();
    assert_eq!(behind, ["raid0:bay0", "raid0:bay1", "raid0:bay3"]);
    let found = member(tree.path(), "raid0:bay3").unwrap();
    assert_eq!((found.0.n, found.1.id), (0, 3));
    assert!(member(tree.path(), "raid0:bay2").is_none());
    assert!(member(tree.path(), "raid1:bay0").is_none());
    assert!(member(tree.path(), "sda").is_none());
    assert!(is_member_name("raid0:bay3") && !is_member_name("sda"));
}

#[test]
fn disks_in_more_enclosures_have_their_backplane_in_the_name() {
    let tree = Tree::new();
    tree.put(
        0,
        "disks",
        "id=0\tenclosure=32\tindex=0\tslot=4\tstate=online\n\
             id=9\tenclosure=33\tindex=1\tslot=4\tstate=online\n",
    );
    let controller = read(tree.path()).remove(0);
    let bays: Vec<_> = controller.disks.iter().map(|d| d.bay.as_deref().unwrap()).collect();
    assert_eq!(bays, ["Bay 4, backplane 1", "Bay 4, backplane 2"]);
    assert_eq!(controller.member_name(&controller.disks[1]).unwrap(), "raid0:bay4-2");
}

#[test]
fn a_disk_attached_directly_has_a_slot_and_a_disk_without_one_has_no_bay() {
    let tree = Tree::new();
    tree.put(0, "disks", "id=5\tenclosure=-\tindex=-\tslot=2\tstate=online\nid=6\tstate=online\n");
    let controller = read(tree.path()).remove(0);
    assert_eq!(controller.disks[0].bay.as_deref(), Some("Slot 2"));
    assert_eq!(controller.disks[1].bay, None);
    assert_eq!(controller.member_name(&controller.disks[0]).unwrap(), "raid0:slot2");
    assert_eq!(controller.member_name(&controller.disks[1]), None);
}

#[test]
fn events_have_their_time_from_2000_or_from_the_controllers_start() {
    let tree = Tree::new();
    tree.h740p();
    let events = read(tree.path()).remove(0).events;
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].time, None);
    assert_eq!(events[0].boot_relative, Some(95));
    assert_eq!(events[0].at, None);
    assert_eq!(events[1].time.as_deref(), Some("2026-11-23T08:00:00Z"));
    assert_eq!(events[1].boot_relative, None);
    assert_eq!((events[1].code, events[1].disk), (Some(0x70), Some(3)));
    assert_eq!(events[1].bay.as_deref(), Some("Bay 3"));
    assert_eq!(events[2].locale, ["disk", "volume"]);
    assert_eq!(events[2].percent, Some(12));
    assert_eq!(events[2].text.as_deref(), Some("Rebuild progress on PD 03 is 12%; a=b"));
}

#[test]
fn only_the_newest_events_are_kept() {
    let tree = Tree::new();
    let mut lines = String::new();
    for seq in 1..=60 {
        lines.push_str(&format!("seq={seq}\ttime=boot+{seq}\tclass=info\ttext=x\n"));
    }
    tree.put(0, "events", &lines);
    let events = read(tree.path()).remove(0).events;
    assert_eq!(events.len(), EVENTS_KEPT);
    assert_eq!((events[0].seq, events[EVENTS_KEPT - 1].seq), (11, 60));
}

#[test]
fn lines_that_make_no_record_are_left_out_and_nothing_panics() {
    let tree = Tree::new();
    tree.put(0, "controller", "\u{fffd}\n\n   \nstate\nnuma many\ncache -\n=\n");
    tree.put(0, "volumes", "garbage\ntarget=x\n\t\t\ntarget=3\tsize=big\tdisks=a,,2\n");
    tree.put(0, "disks", "id=\nid=1\tslot=zz\tsmart-alert=maybe\tpercent=300\nslot=4\n");
    tree.put(0, "events", "seq=1\ttime=soon\tcode=51\n\nseq=\ntext=lost\n");
    tree.put(0, "battery", "");
    let controller = read(tree.path()).remove(0);
    assert_eq!(controller.controller, Info { state: Some(String::new()), ..Info::default() });
    assert_eq!(controller.volumes.len(), 1);
    assert_eq!((controller.volumes[0].target, controller.volumes[0].size), (3, None));
    assert_eq!(controller.volumes[0].disks, [2]);
    assert_eq!(controller.disks.len(), 1);
    let disk = &controller.disks[0];
    assert_eq!(
        (disk.slot, disk.smart_alert, disk.percent, disk.bay.clone()),
        (None, false, None, None)
    );
    assert_eq!(controller.events.len(), 1);
    assert_eq!((controller.events[0].time.clone(), controller.events[0].code), (None, None));
    assert_eq!(controller.battery, Some(Battery::default()));
}

#[test]
fn a_folder_that_is_not_there_or_is_not_a_controller_gives_none() {
    let tree = Tree::new();
    assert!(read(&tree.path().join("nowhere")).is_empty());
    fs::create_dir_all(tree.path().join("health")).unwrap();
    assert!(read(tree.path()).is_empty());
    let bare = Tree::new();
    bare.put(1, "controller", "model X\n");
    bare.put(0, "controller", "model Y\n");
    let numbers: Vec<_> = read(bare.path()).iter().map(|c| c.n).collect();
    assert_eq!(numbers, [0, 1]);
    assert_eq!(read(bare.path())[0].battery, None);
}

#[test]
fn what_a_disk_is_in_the_controllers_words() {
    let disk = |state: &str, alert: bool, predictive: u64| Disk {
        state: Some(state.into()),
        smart_alert: alert,
        predictive: Some(predictive),
        ..Disk::default()
    };
    assert!(disk("failed", false, 0).has_failed());
    assert!(disk("unconfigured-bad", false, 0).has_failed());
    assert!(!disk("online", true, 0).has_failed());
    assert!(disk("online", true, 0).is_predicted_to_fail());
    assert!(disk("online", false, 2).is_predicted_to_fail());
    assert!(!disk("online", false, 0).is_predicted_to_fail());
}

#[test]
fn a_battery_that_failed_is_gone_or_is_worn() {
    let battery = |state: &str, learn: &str| Battery {
        state: Some(state.into()),
        learn: Some(learn.into()),
        ..Battery::default()
    };
    assert!(battery("failed", "none").has_failed());
    assert!(battery("missing", "none").has_failed());
    assert!(!battery("optimal", "none").has_failed() && !battery("optimal", "none").is_worn());
    assert!(battery("degraded", "none").is_worn());
    assert!(battery("optimal", "failed").is_worn() && battery("optimal", "timed-out").is_worn());
    assert!(!battery("learning", "active").is_worn());
}

#[test]
fn the_document_has_the_files_keys_with_dashes_turned_to_underscores() {
    let tree = Tree::new();
    tree.h740p();
    let line = json::line(&Report { controllers: read(tree.path()) }).unwrap();
    json::assert_golden(&line, include_str!("../../tests/json/storage-raid.json"));
    let empty = json::line(&Report { controllers: read(&tree.path().join("nowhere")) }).unwrap();
    assert_eq!(empty, "{\"format\":1,\"controllers\":[]}");
}

#[test]
fn the_fields_of_a_newer_kernel_are_read_and_those_of_an_older_are_not_known() {
    let tree = Tree::new();
    tree.h740p();
    let old = read(tree.path()).remove(0);
    assert_eq!((old.controller.foreign, old.controller.jbod), (None, None));
    assert_eq!(old.controller.levels, None);
    assert_eq!((old.volumes[0].consistent, old.disks[0].spun_down), (None, None));
    assert_eq!((old.foreign.len(), old.patrol), (0, None));

    tree.put(
        0,
        "controller",
        "foreign 1\njbod yes\nlevels raid0,raid1,raid10\nmax-disks 32\nmax-spans 8\n\
         stripe-min 65536\nstripe-max 1048576\nmax-volumes 64\n",
    );
    tree.put(0, "disks", "id=1\tforeign=yes\tspun-down=no\tblink=on\n");
    tree.put(0, "volumes", "target=0\tconsistent=no\n");
    tree.put(
        0,
        "foreign",
        "config=0\tname=old\tlevel=raid5\tsize=1000\tdisks=4,5\tmembers=3\tmissing=1\t\
         after=degraded\n",
    );
    tree.put(0, "patrol", "mode auto\nevery continuous\nnext-in -\nstate active\nruns 7\n");
    let new = read(tree.path()).remove(0);
    let info = new.controller;
    assert_eq!((info.foreign, info.jbod, info.max_disks), (Some(1), Some(true), Some(32)));
    assert_eq!(info.levels.unwrap(), ["raid0", "raid1", "raid10"]);
    assert_eq!((info.stripe_min, info.stripe_max), (Some(65536), Some(1 << 20)));
    assert_eq!((info.max_spans, info.max_volumes), (Some(8), Some(64)));
    let disk = &new.disks[0];
    assert_eq!((disk.foreign, disk.spun_down, disk.blink), (Some(true), Some(false), Some(true)));
    assert_eq!(new.volumes[0].consistent, Some(false));
    let foreign = &new.foreign[0];
    assert_eq!((foreign.disks.clone(), foreign.missing), (vec![4, 5], Some(1)));
    assert_eq!(foreign.after.as_deref(), Some("degraded"));
    let patrol = new.patrol.unwrap();
    assert_eq!((patrol.continuous, patrol.every, patrol.next_in), (true, None, None));
    assert_eq!((patrol.state.as_deref(), patrol.runs), (Some("active"), Some(7)));
}
