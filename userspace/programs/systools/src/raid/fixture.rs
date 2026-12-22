// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder of the files the driver writes, in a place of its own for
//! each call, as the tests run at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

pub(crate) struct Tree(PathBuf);

impl Tree {
    pub(crate) fn new() -> Tree {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("raid-{}-{call}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tree(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes the file `name` of controller `n`.
    pub(crate) fn put(&self, n: u32, name: &str, text: &str) {
        let path = self.0.join(n.to_string()).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A PERC H740P Mini with a RAID 1 of two disks, a solid state
    /// disk passed through and a third disk that is rebuilding.
    pub(crate) fn h740p(&self) {
        self.put(0, "controller", CONTROLLER);
        self.put(0, "volumes", VOLUMES);
        self.put(0, "disks", DISKS);
        self.put(0, "battery", BATTERY);
        self.put(0, "events", EVENTS);
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) const CONTROLLER: &str = "\
model PERC H740P Mini
serial 1A2B3C4D
package 51.13.0-3485
firmware 5.130.00-2780
interface fusion
chip SAS3508
pci 0000:3b:00.0
numa 0
cache 8589934592
mode mixed
battery cachevault
temperature 56
state operational
fault -
volumes 1
degraded 0
offline 0
disks 3
critical 0
failed 0
commands 256
unknown-key some value
";

pub(crate) const VOLUMES: &str = "target=0\tname=-\tlevel=raid1\tsize=599550590976\t\
stripe=65536\tstate=optimal\twrite=back\tdefault-write=back\tread=ahead\tdisk-cache=default\t\
disks=0,1\tos=sda\ttask=none\tpercent=-\telapsed=-\tfuture=1\n";

pub(crate) const DISKS: &str = "\
id=0\tenclosure=32\tindex=0\tslot=0\tstate=online\tinterface=sas\tmedia=hdd\tvendor=SEAGATE\t\
model=ST600MM0009\tserial=S0M0001\trevision=TT31\tsize=599550590976\traw-size=600127266816\t\
media-errors=0\tother-errors=0\tpredictive=0\tsmart-alert=no\ttemperature=31\tvolume=0\t\
spare=-\tos=-\ttask=none\tpercent=-\telapsed=-
id=1\tenclosure=32\tindex=0\tslot=1\tstate=online\tinterface=sas\tmedia=hdd\tvendor=SEAGATE\t\
model=ST600MM0009\tserial=S0M0002\trevision=TT31\tsize=599550590976\traw-size=600127266816\t\
media-errors=0\tother-errors=0\tpredictive=0\tsmart-alert=no\ttemperature=32\tvolume=0\t\
spare=-\tos=-\ttask=none\tpercent=-\telapsed=-
id=2\tenclosure=32\tindex=0\tslot=2\tstate=jbod\tinterface=sata\tmedia=ssd\tvendor=ATA\t\
model=INTEL SSDSC2KB480G8\tserial=BTYF0001\trevision=XCV1\tsize=480103981056\t\
raw-size=480103981056\tmedia-errors=0\tother-errors=0\tpredictive=0\tsmart-alert=no\t\
temperature=28\tvolume=-\tspare=-\tos=sdb\ttask=none\tpercent=-\telapsed=-
id=3\tenclosure=32\tindex=0\tslot=3\tstate=rebuilding\tinterface=sas\tmedia=hdd\tvendor=SEAGATE\t\
model=ST600MM0009\tserial=S0M0003\trevision=TT31\tsize=599550590976\traw-size=600127266816\t\
media-errors=0\tother-errors=0\tpredictive=0\tsmart-alert=no\ttemperature=33\tvolume=0\t\
spare=-\tos=-\ttask=rebuild\tpercent=42\telapsed=1800
";

pub(crate) const BATTERY: &str = "\
type cachevault
state optimal
charge 100
temperature 28
voltage 9450
current 0
learn none
write-through no
flags -
";

pub(crate) const EVENTS: &str = "\
seq=1233\ttime=boot+95\tclass=info\tlocale=controller\tcode=0x00f7\tvolume=-\tdisk=-\tenclosure=-\tslot=-\tpercent=-\ttext=Host driver is loaded
seq=1234\ttime=848736000\tclass=warning\tlocale=disk\tcode=0x0070\tvolume=-\tdisk=3\tenclosure=0\tslot=3\tpercent=-\ttext=Removed: PD 03(e0x20/s3)
seq=1235\ttime=848736060\tclass=progress\tlocale=disk,volume\tcode=0x0067\tvolume=0\tdisk=3\tenclosure=0\tslot=3\tpercent=12\ttext=Rebuild progress on PD 03 is 12%; a=b
";
