// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the changes, on a model of the firmware that keeps disks,
//! arrays, volumes and spares, answers from them and applies what it is
//! sent, reading it as the parsers do. It refuses a command whose sequence
//! number is old, as a real one does.

use std::string::{String, ToString};
use std::vec::Vec;

use crate::Target;
use crate::change::{
    Change, Firmware, Kind, Made, Mode, Refusal, SCRATCH, Start, Test, To, exposed, run,
};
use crate::dcmd::{Config, CtrlInfo, LdConfig, PdInfo, PdState, RaidLevel, mbox, opcode};

/// 1.2 TB, in blocks, as a controller coerces it.
const TB12: u64 = 2_344_091_648;
/// The device ID of an enclosure's processor, which is no disk.
const ENCLOSURE: u16 = 32;

fn put<const N: usize>(b: &mut [u8], at: usize, v: [u8; N]) {
    b[at..at + N].copy_from_slice(&v);
}

#[derive(Clone, Copy)]
struct Disk {
    id: u16,
    serial: u16,
    sequence: u16,
    state: PdState,
    foreign: bool,
    blocks: u64,
    ssd: bool,
    sata: bool,
}

/// The firmware's side.
struct Model {
    disks: Vec<Disk>,
    /// Each an entry of the configuration, as `CFG_READ` has it.
    arrays: Vec<Vec<u8>>,
    volumes: Vec<Vec<u8>>,
    spares: Vec<Vec<u8>>,
    /// The volumes an import brings.
    foreign: Vec<Vec<u8>>,
    levels: u32,
    jbod: bool,
    /// What the host uses.
    used: Vec<Target>,
    patrol: Vec<u8>,
    /// Every command sent: its opcode, mailbox and data.
    sent: Vec<(u32, [u8; 12], Vec<u8>)>,
    /// Every SCSI command sent to a disk.
    commands: Vec<(u16, Vec<u8>)>,
    /// Every self-test asked of a disk, and whether as a SATA one.
    tests: Vec<(u16, bool, Test)>,
    /// An opcode the firmware refuses.
    refuses: Option<u32>,
    /// The state every volume has in the configuration, where that is an
    /// old one.
    recorded: Option<u8>,
}

impl Model {
    /// Eight ready 1.2 TB SAS disks, 0 to 7, in no volume.
    fn new() -> Model {
        let disk = |id| Disk {
            id,
            serial: id,
            sequence: 2,
            state: PdState::UnconfiguredGood,
            foreign: false,
            blocks: TB12,
            ssd: false,
            sata: false,
        };
        let mut patrol = std::vec![0u8; 208];
        put(&mut patrol, 200, 604_800u32.to_le_bytes());
        Model {
            disks: (0..8).map(disk).collect(),
            arrays: Vec::new(),
            volumes: Vec::new(),
            spares: Vec::new(),
            foreign: Vec::new(),
            levels: 0b10111,
            jbod: false,
            used: Vec::new(),
            patrol,
            sent: Vec::new(),
            commands: Vec::new(),
            tests: Vec::new(),
            refuses: None,
            recorded: None,
        }
    }

    fn disk(&mut self, id: u16) -> &mut Disk {
        self.disks.iter_mut().find(|disk| disk.id == id).unwrap()
    }

    fn state(&self, id: u16) -> PdState {
        self.disks.iter().find(|disk| disk.id == id).unwrap().state
    }

    fn change(&mut self, line: &str) -> Result<Made, Refusal> {
        let mut scratch = std::vec![0xa5u8; SCRATCH];
        run(&Change::parse(line.as_bytes())?, self, &mut scratch)
    }

    /// Why `line` is not done, and what sort of failure it is.
    fn refusal(&mut self, line: &str) -> (Kind, String) {
        let sent = self.sent.len();
        let refusal = self.change(line).unwrap_err();
        if refusal.kind != Kind::Refused {
            assert_eq!(self.sent.len(), sent, "refused, and yet sent: {line}");
        }
        (refusal.kind, refusal.to_string())
    }

    fn volume(&self, target: u8) -> LdConfig<'_> {
        let bytes = self.volumes.iter().find(|bytes| bytes[0] == target).unwrap();
        LdConfig::parse(bytes).unwrap()
    }

    fn set_volume_state(&mut self, target: u8, state: u8) {
        self.volumes.iter_mut().find(|bytes| bytes[0] == target).unwrap()[38] = state;
    }

    fn configuration(&self) -> Vec<u8> {
        let mut out = std::vec![0u8; Config::HEADER];
        for part in [&self.arrays, &self.volumes, &self.spares] {
            part.iter().for_each(|entry| out.extend_from_slice(entry));
        }
        if let Some(state) = self.recorded {
            let at = Config::HEADER + self.arrays.len() * 288;
            (0..self.volumes.len()).for_each(|n| out[at + n * 256 + 38] = state);
        }
        let size = out.len() as u32;
        put(&mut out, 0, size.to_le_bytes());
        for (at, count, size) in [
            (4, self.arrays.len(), 288u16),
            (8, self.volumes.len(), 256),
            (12, self.spares.len(), 40),
        ] {
            put(&mut out, at, (count as u16).to_le_bytes());
            put(&mut out, at + 2, size.to_le_bytes());
        }
        out
    }

    /// The disk a command names by its mailbox, whose sequence number
    /// must be the one it has.
    fn named(&mut self, mailbox: &[u8; 12]) -> Result<&mut Disk, Refusal> {
        let id = u16::from_le_bytes([mailbox[0], mailbox[1]]);
        let sequence = u16::from_le_bytes([mailbox[2], mailbox[3]]);
        let disk = self.disks.iter_mut().find(|disk| disk.id == id).ok_or(REFUSED)?;
        if disk.sequence != sequence { Err(REFUSED) } else { Ok(disk) }
    }

    fn apply(&mut self, opcode: u32, mailbox: &[u8; 12], data: &[u8]) -> Result<(), Refusal> {
        match opcode {
            opcode::CFG_ADD => {
                let config = Config::parse(data).map_err(|_| REFUSED)?;
                assert_eq!(config.size() as usize, data.len());
                for array in config.arrays() {
                    for member in array.members() {
                        let disk = self.disk(member.device_id);
                        assert_eq!(member.sequence, disk.sequence);
                        assert_eq!(member.state, PdState::Online);
                        assert!(array.size_blocks() <= disk.blocks);
                        disk.state = PdState::Online;
                        disk.sequence += 1;
                    }
                }
                let start = Config::HEADER;
                let volumes = start + config.array_count() * 288;
                self.arrays.extend(data[start..volumes].chunks(288).map(<[u8]>::to_vec));
                self.volumes.extend(data[volumes..].chunks(256).map(<[u8]>::to_vec));
            }
            opcode::LD_DELETE => {
                let volume = self.volumes.iter().position(|v| v[0] == mailbox[0]).ok_or(REFUSED)?;
                assert_eq!(self.volumes[volume][2..4], mailbox[2..4]);
                self.volumes.remove(volume);
            }
            opcode::LD_SET_PROPERTIES => {
                let volume = self.volumes.iter_mut().find(|v| v[0] == mailbox[0]).ok_or(REFUSED)?;
                assert_eq!(volume[2..4], mailbox[2..4]);
                volume[..32].copy_from_slice(data);
            }
            opcode::PD_SET_STATE => {
                let state = u16::from_le_bytes([mailbox[4], mailbox[5]]);
                let disk = self.named(mailbox)?;
                disk.state = PdState::from_raw(state.into());
                disk.sequence += 1;
            }
            opcode::CFG_MAKE_SPARE => {
                self.spares.push(data.to_vec());
                let id = u16::from_le_bytes([data[0], data[1]]);
                self.disk(id).state = PdState::HotSpare;
            }
            opcode::CFG_REMOVE_SPARE => {
                self.named(mailbox)?.state = PdState::UnconfiguredGood;
                self.spares.clear();
            }
            opcode::CFG_FOREIGN_IMPORT => {
                assert_eq!(mailbox[0], 0xff);
                self.volumes.append(&mut self.foreign);
            }
            opcode::CFG_FOREIGN_CLEAR => self.foreign.clear(),
            opcode::PATROL_SET_PROPERTIES => self.patrol = data.to_vec(),
            opcode::PD_LOCATE_START
            | opcode::PD_LOCATE_STOP
            | opcode::PATROL_START
            | opcode::PATROL_STOP => assert!(data.is_empty()),
            _ => panic!("an opcode the model does not have: {opcode:#x}"),
        }
        Ok(())
    }
}

const REFUSED: Refusal = Refusal::new(Kind::Refused, "the firmware refused");

impl Firmware for Model {
    fn read(&mut self, opcode: u32, mailbox: &[u8; 12], out: &mut [u8]) -> Result<usize, Refusal> {
        if self.refuses == Some(opcode) {
            return Err(REFUSED);
        }
        let answer = match opcode {
            opcode::CTRL_GET_INFO => {
                let mut b = std::vec![0u8; CtrlInfo::LEN];
                (b[1340], b[1341]) = (32, 8);
                put(&mut b, 1500, self.levels.to_le_bytes());
                put(&mut b, 1504, (1u32 << 8).to_le_bytes());
                (b[1512], b[1513]) = (7, 11);
                put(&mut b, 1568, (u32::from(self.jbod) << 13).to_le_bytes());
                b
            }
            opcode::PD_GET_INFO => {
                let id = u16::from_le_bytes([mailbox[0], mailbox[1]]);
                let disk = self.disks.iter().find(|disk| disk.id == id).ok_or(REFUSED)?;
                let mut b = std::vec![0u8; PdInfo::LEN];
                put(&mut b, 0, disk.id.to_le_bytes());
                put(&mut b, 2, disk.sequence.to_le_bytes());
                put(&mut b, 184, disk.state.raw().to_le_bytes());
                let interface: u32 = if disk.sata { 3 } else { 2 };
                let kind = interface << 12 | u32::from(disk.foreign) << 4;
                put(&mut b, 188, kind.to_le_bytes());
                put(&mut b, 248, disk.blocks.to_le_bytes());
                // The unit serial number page: `SN` and the disk's own.
                let serial = std::format!("SN{:04}  ", disk.serial);
                (b[101], b[103]) = (0x80, serial.len() as u8);
                b[104..104 + serial.len()].copy_from_slice(serial.as_bytes());
                b[370] = if disk.ssd { 2 } else { 1 };
                b
            }
            opcode::LD_GET_INFO => {
                let volume = self.volumes.iter().find(|v| v[0] == mailbox[0]).ok_or(REFUSED)?;
                let mut b = volume.clone();
                b.resize(384, 0);
                put(
                    &mut b,
                    256,
                    self.volume(mailbox[0]).spans().next().unwrap().num_blocks.to_le_bytes(),
                );
                b
            }
            opcode::LD_GET_PROPERTIES => {
                self.volumes.iter().find(|v| v[0] == mailbox[0]).ok_or(REFUSED)?[..32].to_vec()
            }
            opcode::LD_GET_LIST => {
                let mut b = std::vec![0u8; 8];
                put(&mut b, 0, (self.volumes.len() as u32).to_le_bytes());
                for volume in &self.volumes {
                    let mut entry = [0u8; 16];
                    entry[0] = volume[0];
                    entry[4] = volume[38];
                    b.extend_from_slice(&entry);
                }
                b.resize(out.len(), 0);
                b
            }
            opcode::CFG_READ => self.configuration(),
            opcode::CFG_FOREIGN_SCAN => {
                let mut b = std::vec![0u8; 196];
                put(&mut b, 0, (self.foreign.len() as u32).to_le_bytes());
                b
            }
            opcode::PD_LIST_QUERY => {
                assert_eq!(*mailbox, mbox::pd_list_query_exposed());
                let passed = self.disks.iter().filter(|disk| disk.state == PdState::System);
                let ids: Vec<u16> = passed.map(|disk| disk.id).collect();
                if ids.is_empty() {
                    return Ok(0);
                }
                let mut b = std::vec![0u8; 8 + ids.len() * 24];
                put(&mut b, 4, (ids.len() as u32).to_le_bytes());
                for (n, id) in ids.iter().enumerate() {
                    put(&mut b, 8 + n * 24, id.to_le_bytes());
                    b[8 + n * 24 + 6] = if *id == ENCLOSURE { 0x0d } else { 0 };
                }
                b
            }
            opcode::PATROL_GET_PROPERTIES => self.patrol.clone(),
            opcode::CTRL_GET_SECONDS => 800_000_000u32.to_le_bytes().to_vec(),
            _ => panic!("an opcode the model does not have: {opcode:#x}"),
        };
        let n = answer.len().min(out.len());
        out[..n].copy_from_slice(&answer[..n]);
        Ok(n)
    }

    fn send(&mut self, opcode: u32, mailbox: &[u8; 12], data: &[u8]) -> Result<(), Refusal> {
        self.sent.push((opcode, *mailbox, data.to_vec()));
        if self.refuses == Some(opcode) {
            return Err(REFUSED);
        }
        self.apply(opcode, mailbox, data)
    }

    fn command(&mut self, device: u16, cdb: &[u8]) -> Result<(), Refusal> {
        self.commands.push((device, cdb.to_vec()));
        Ok(())
    }

    fn test(&mut self, device: u16, sata: bool, test: Test) -> Result<(), Refusal> {
        self.tests.push((device, sata, test));
        Ok(())
    }

    fn in_use(&self, target: Target) -> bool {
        self.used.contains(&target)
    }
}

/// A model with RAID 5 `data` on disks 2, 3 and 4.
fn with_raid5() -> Model {
    let mut model = Model::new();
    model.change("create\tlevel=raid5\tdisks=2,3,4\tname=data").unwrap();
    model.sent.clear();
    model
}

/// Every line that is not a change says why, and none reaches the firmware.
#[test]
fn a_line_that_is_not_a_change_says_why() {
    for (line, why) in [
        ("", "it is not a change the driver makes"),
        ("format\tdisk=1", "it is not a change the driver makes"),
        ("delete", "it names no volume"),
        ("delete\tvolume=one", "a volume is named by its number"),
        ("delete\tvolume=70000", "a volume is named by its number"),
        ("delete\tvolume", "a field is key=value"),
        ("delete\tvolume=1\tvolume=2", "a field is given twice"),
        ("delete\tvolume=1\tforce=yes", "it has a field the request does not take"),
        ("blink\tdisk=1", "it does not say to what"),
        ("blink\tdisk=1\tto=red", "a light goes on or off"),
        ("blink\tdisk=1,1\tto=on", "a disk is named twice"),
        ("blink\tdisk=1,\tto=on", "a disk is named by its number"),
        ("disk\tdisk=1,2\tto=offline", "it takes one disk"),
        ("disk\tdisk=1\tto=failed", "it is not a state a disk is put in"),
        ("set\tvolume=0", "it sets nothing"),
        ("set\tvolume=0\tname=sixteen letters!", "a volume's name has at most 15 characters"),
        (
            "set\tvolume=0\tname= data",
            "a volume's name is printable ASCII, with no space at its ends",
        ),
        ("create\tdisks=1", "it names no RAID level"),
        ("create\tlevel=raid7\tdisks=1", "it is not a RAID level a volume is made with"),
        ("create\tlevel=raid0\tdisks=1\tspans=9", "a volume has 1 to 8 spans"),
        ("create\tlevel=raid0\tdisks=1\tsize=0", "a size is a number of bytes, or max"),
        ("create\tlevel=raid0\tdisks=1\tstripe=100", "a stripe is a power of two of bytes"),
        ("test\tdisk=1", "it names no self-test"),
        ("test\tdisk=1\tkind=long", "a self-test is short or extended, or stops"),
        ("patrol", "it does not say to what"),
        ("patrol\tmode=manual\tevery=60", "only automatic patrol reads have a schedule"),
        ("patrol\tmode=auto\tevery=0", "patrol reads are at least a second apart"),
    ] {
        let refusal = Change::parse(line.as_bytes()).unwrap_err();
        assert_eq!((refusal.kind, refusal.why), (Kind::Invalid, why), "{line:?}");
    }
    let long = std::format!("delete\tvolume=1{}", " ".repeat(1024));
    assert_eq!(Change::parse(long.as_bytes()).unwrap_err().why, "it is too long");
    let many = std::format!(
        "blink\tto=on\tdisk={}",
        (0..65).map(|n| n.to_string()).collect::<Vec<_>>().join(",")
    );
    assert_eq!(Change::parse(many.as_bytes()).unwrap_err().why, "it names too many disks");
}

/// A line's newline and the order of its fields do not matter, and what it
/// leaves out has a value.
#[test]
fn a_line_is_read_whatever_the_order_of_its_fields() {
    let line = b"create\tname=data 1\tdisks=4,2,3\tlevel=raid5\n";
    let Change::Create(create) = Change::parse(line).unwrap() else { panic!("not a create") };
    assert_eq!(create.disks.as_slice(), [4, 2, 3]);
    assert_eq!(create.name, b"data 1");
    assert_eq!((create.level, create.spans, create.size), (RaidLevel::Raid5, 1, None));
    assert_eq!((create.stripe, create.start), (256 << 10, Start::Fast));
    assert!(create.write_back && create.read_ahead);
    assert_eq!(
        Change::parse(b"patrol\tnext=60\tmode=auto").unwrap(),
        Change::Schedule { mode: Mode::Auto, every: None, next: Some(60) }
    );
    assert_eq!(
        Change::parse(b"disk\tto=ready\tdisk=9").unwrap(),
        Change::Disk { disk: 9, serial: None, to: To::Ready }
    );
}

/// The configuration a RAID 5 adds: an array of its disks, at the size of
/// the smallest, and the volume over whole stripes of it.
#[test]
fn a_volume_is_made_of_the_disks_named() {
    let mut model = Model::new();
    model.disk(3).blocks = TB12 - 1000;
    let made = model.change("create\tlevel=raid5\tdisks=2,3,4,5\tname=data").unwrap();
    assert!(made.look);
    assert_eq!(made.volumes.iter().collect::<Vec<_>>(), [0]);

    let volume = model.volume(0);
    assert_eq!(volume.name().to_string(), "data");
    assert_eq!(volume.raid_level(), RaidLevel::Raid5);
    assert_eq!((volume.primary_level(), volume.level_qualifier()), (5, 3));
    assert_eq!(volume.stripe_bytes(), Some(256 << 10));
    assert_eq!((volume.num_drives(), volume.span_depth()), (4, 1));
    assert_eq!(volume.init_state(), 1);
    let policy = volume.default_cache_policy();
    assert!(policy.write_back() && policy.allow_write_cache() && policy.read_ahead());
    assert!(!policy.write_cache_bad_bbu(), "writes are not held without a battery");
    assert_eq!(volume.current_cache_policy(), policy);
    let span = volume.span(0).unwrap();
    let blocks = (TB12 - 1000) / 512 * 512;
    assert_eq!((span.start_block, span.num_blocks, span.array_ref), (0, blocks, 0));

    let bytes = model.configuration();
    let array = Config::parse(&bytes).unwrap().arrays().next().unwrap();
    assert_eq!(array.size_blocks(), TB12 - 1000);
    assert_eq!(array.members().map(|m| m.device_id).collect::<Vec<_>>(), [2, 3, 4, 5]);
}

/// A second volume takes the target ID and the array reference that are
/// free, wherever the gaps are.
#[test]
fn a_volume_takes_the_first_ids_free() {
    let mut model = Model::new();
    for line in [
        "create\tlevel=raid1\tdisks=0,1",
        "create\tlevel=raid0\tdisks=2",
        "create\tlevel=raid0\tdisks=3",
    ] {
        model.change(line).unwrap();
    }
    model.change("delete\tvolume=1").unwrap();
    model.arrays.remove(1);
    let made = model.change("create\tlevel=raid10\tspans=2\tdisks=4,5,6,7").unwrap();
    assert_eq!(made.volumes.iter().collect::<Vec<_>>(), [1]);
    let volume = model.volume(1);
    assert_eq!(volume.raid_level(), RaidLevel::Raid10);
    assert_eq!((volume.num_drives(), volume.span_depth(), volume.secondary_level()), (2, 2, 3));
    assert_eq!(volume.spans().map(|span| span.array_ref).collect::<Vec<_>>(), [1, 3]);
    let bytes = model.configuration();
    let members: Vec<Vec<u16>> = Config::parse(&bytes)
        .unwrap()
        .arrays()
        .map(|array| array.members().map(|m| m.device_id).collect())
        .collect();
    assert_eq!(members, [std::vec![0, 1], std::vec![3], std::vec![4, 5], std::vec![6, 7]]);
}

/// A size is rounded up to whole stripes of every disk, and one the disks
/// do not hold is refused.
#[test]
fn a_size_is_a_share_of_each_disk() {
    let mut model = Model::new();
    // 1 TB over three data disks, in 64 KiB stripes.
    let line = "create\tlevel=raid5\tdisks=0,1,2,3\tstripe=65536\tsize=1000000000000\tstart=full\
                \twrite=through\tread=none";
    model.change(line).unwrap();
    let volume = model.volume(0);
    let blocks = volume.span(0).unwrap().num_blocks;
    assert!(blocks.is_multiple_of(128));
    let bytes = blocks * 3 * 512;
    assert!((1_000_000_000_000..1_000_000_000_000 + 3 * 65536).contains(&bytes));
    assert_eq!(volume.init_state(), 2);
    assert_eq!(volume.default_cache_policy().raw(), 0);

    let whole = TB12 / 512 * 512 * 512;
    let mut fits = Model::new();
    fits.change(&std::format!("create\tlevel=raid1\tdisks=0,1\tsize={whole}")).unwrap();
    let over = std::format!("create\tlevel=raid1\tdisks=0,1\tsize={}", whole + 1);
    assert_eq!(
        Model::new().refusal(&over),
        (Kind::Invalid, "the disks do not hold a volume of that size".into())
    );
    // Large enough to pass 64 bits in bytes, were it multiplied.
    let huge = std::format!("create\tlevel=raid0\tdisks=0\tsize={}", u64::MAX);
    assert_eq!(Model::new().refusal(&huge).0, Kind::Invalid);
}

/// What a level needs is checked before anything is sent.
#[test]
fn a_volume_its_disks_or_the_controller_cannot_make_is_refused() {
    let words = |line: &str| Model::new().refusal(line);
    let invalid = |why: &str| (Kind::Invalid, String::from(why));
    assert_eq!(words("create\tlevel=raid5\tdisks=0,1"), invalid("the level needs more disks"));
    assert_eq!(words("create\tlevel=raid6\tdisks=0,1,2"), invalid("the level needs more disks"));
    assert_eq!(words("create\tlevel=raid1\tdisks=0,1,2,3"), invalid("the level takes fewer disks"));
    assert_eq!(
        words("create\tlevel=raid10\tdisks=0,1,2,3"),
        invalid("RAID 10, 50 and 60 have two spans or more, and no other level does")
    );
    assert_eq!(
        words("create\tlevel=raid50\tspans=2\tdisks=0,1,2,3,4,5,6"),
        invalid("each span takes as many disks as the others")
    );
    assert_eq!(
        words("create\tlevel=raid0\tdisks=0\tstripe=4096"),
        invalid("the controller does not make stripes of that size")
    );
    assert_eq!(words("create\tlevel=raid0\tdisks=9").0, Kind::NotFound);

    let line = "create\tlevel=raid5\tdisks=0,1,2";
    let mut model = Model::new();
    model.levels = 0b11;
    assert_eq!(model.refusal(line).0, Kind::Busy);
    let mut model = Model::new();
    model.disk(1).ssd = true;
    assert_eq!(model.refusal(line).0, Kind::Invalid);
    let mut model = Model::new();
    model.disk(1).sata = true;
    assert_eq!(model.refusal(line).0, Kind::Invalid);
    let mut model = Model::new();
    model.disk(1).foreign = true;
    assert_eq!(model.refusal(line), (Kind::Busy, "a disk holds another controller's setup".into()));
    for state in [PdState::Online, PdState::HotSpare, PdState::System, PdState::UnconfiguredBad] {
        let mut model = Model::new();
        model.disk(2).state = state;
        assert_eq!(model.refusal(line), (Kind::Busy, "a disk is not ready for a volume".into()));
    }
    let mut model = Model::new();
    model.refuses = Some(opcode::CFG_ADD);
    assert_eq!(model.refusal(line), (Kind::Refused, "the firmware refused".into()));
}

/// A volume in use is not deleted; one that is not, is.
#[test]
fn only_a_volume_not_in_use_is_deleted() {
    let mut model = with_raid5();
    model.used.push(Target::Volume(0));
    assert_eq!(model.refusal("delete\tvolume=0"), (Kind::Busy, "the volume is in use".into()));
    assert_eq!(model.refusal("delete\tvolume=1").0, Kind::NotFound);
    model.used.clear();
    model.volumes[0][2] = 7;
    assert!(model.change("delete\tvolume=0").unwrap().look);
    assert!(model.volumes.is_empty());
}

/// A request that says what was seen at a number does nothing to another
/// volume or disk that has the number by now.
#[test]
fn a_change_finds_what_was_seen_or_is_not_made() {
    let mut model = Model::new();
    model.change("create\tlevel=raid1\tdisks=2,3\tname=data").unwrap();
    model.sent.clear();
    let blocks = TB12 - TB12 % 512;
    let size = blocks * 512;
    let other = (Kind::NotFound, String::from("another volume has its number by now"));
    assert_eq!(
        model.refusal(&std::format!("delete\tvolume=0\tsize={}\tname=data", size / 2)),
        other
    );
    assert_eq!(model.refusal(&std::format!("delete\tvolume=0\tsize={size}\tname=-")), other);
    assert_eq!(model.refusal("delete\tvolume=0\tname=dat"), other);
    assert_eq!(model.refusal("delete\tvolume=0\tname=data2"), other);
    assert_eq!(model.refusal("delete\tvolume=0\tsize=big").0, Kind::Invalid);

    let other = (Kind::NotFound, String::from("another disk is in its place by now"));
    model.disk(6).state = PdState::HotSpare;
    for line in [
        "disk\tdisk=2\tserial=SN0003\tto=offline",
        "spare\tdisk=5\tserial=-",
        "unspare\tdisk=6\tserial=SN0007",
        "power\tdisk=5\tserial=SN00055\tto=off",
    ] {
        assert_eq!(model.refusal(line), other, "{line}");
    }
    assert!(model.commands.is_empty());

    model.change("disk\tdisk=2\tserial=SN0002\tto=offline").unwrap();
    model.change("power\tdisk=5\tserial=SN0005\tto=off").unwrap();
    // A volume without a name has the dash the report writes for it.
    model.volumes[0][4..20].fill(0);
    model.change(&std::format!("delete\tvolume=0\tsize={size}\tname=-")).unwrap();
    assert!(model.volumes.is_empty());
}

/// Setting one thing of a volume leaves the others.
#[test]
fn a_volume_keeps_what_is_not_set() {
    let mut model = with_raid5();
    model.volumes[0][20] |= 0x10 | 0x02;
    model.change("set\tvolume=0\twrite=through").unwrap();
    let policy = model.volume(0).default_cache_policy();
    assert!(!policy.write_back() && !policy.write_adaptive());
    assert!(policy.read_ahead() && policy.write_cache_bad_bbu() && policy.allow_write_cache());
    assert_eq!(model.volume(0).name().to_string(), "data");

    model.change("set\tvolume=0\tname=db\tread=none\tdisk-cache=off").unwrap();
    let volume = model.volume(0);
    assert_eq!(volume.name().to_string(), "db");
    assert!(!volume.default_cache_policy().read_ahead());
    assert_eq!(volume.disk_cache(), crate::dcmd::DiskCache::Disabled);
    assert_eq!(model.refusal("set\tvolume=3\tname=x").0, Kind::NotFound);
}

/// A spare is large enough for what it stands in for, and gives the bay
/// back once its disk is replaced.
#[test]
fn a_spare_serves_every_volume_or_one() {
    let mut model = with_raid5();
    model.change("spare\tdisk=6").unwrap();
    assert_eq!(model.spares[0][4..8], [0b10, 0, 0, 0]);
    assert_eq!(model.state(6), PdState::HotSpare);
    assert_eq!(model.refusal("spare\tdisk=6").0, Kind::Busy);
    model.disk(6).sequence = 9;
    model.change("unspare\tdisk=6").unwrap();
    assert_eq!(model.refusal("unspare\tdisk=6").0, Kind::Busy);

    model.change("spare\tdisk=6\tvolume=0").unwrap();
    assert_eq!(model.spares[0][4..10], [0b11, 0, 0, 1, 0, 0]);
    assert_eq!(model.refusal("spare\tdisk=7\tvolume=5").0, Kind::NotFound);
    model.disk(7).blocks = TB12 - 1;
    let why = |all| std::format!("the disk is smaller than one {all}");
    assert_eq!(model.refusal("spare\tdisk=7").1, why("a volume uses"));
    assert_eq!(model.refusal("spare\tdisk=7\tvolume=0").1, why("the volume uses"));

    let mut model = Model::new();
    model.change("create\tlevel=raid0\tdisks=0").unwrap();
    assert_eq!(model.refusal("spare\tdisk=1\tvolume=0").0, Kind::Busy);
}

/// A disk is taken offline only while its volume can spare it.
#[test]
fn no_disk_a_volume_needs_is_taken_offline() {
    let mut model = with_raid5();
    let needs = (Kind::Busy, String::from("a volume would lose its data without the disk"));
    model.change("disk\tdisk=3\tto=offline").unwrap();
    assert_eq!(model.state(3), PdState::Offline);
    model.set_volume_state(0, 2);
    assert_eq!(model.refusal("disk\tdisk=4\tto=offline"), needs);

    let mut model = Model::new();
    model.change("create\tlevel=raid0\tdisks=0,1").unwrap();
    assert_eq!(model.refusal("disk\tdisk=0\tto=offline"), needs);
    assert_eq!(model.refusal("disk\tdisk=5\tto=offline").0, Kind::Busy);

    // RAID 6 loses nothing with one disk gone, and all with two.
    let mut model = Model::new();
    model.change("create\tlevel=raid6\tdisks=0,1,2,3").unwrap();
    model.set_volume_state(0, 1);
    model.change("disk\tdisk=0\tto=offline").unwrap();
    model.set_volume_state(0, 2);
    assert_eq!(model.refusal("disk\tdisk=1\tto=offline"), needs);
}

/// A volume's state is what it says of itself, not what the configuration
/// still says of it.
#[test]
fn a_disk_goes_by_the_state_its_volume_has() {
    let (offline, degraded, optimal) = (0, 2, 3);
    let mut model = with_raid5();
    model.set_volume_state(0, degraded);
    model.recorded = Some(optimal);
    assert_eq!(model.refusal("disk\tdisk=4\tto=offline").0, Kind::Busy);

    model.disk(3).state = PdState::Failed;
    model.recorded = Some(offline);
    assert_eq!(model.refusal("disk\tdisk=3\tto=online").0, Kind::Busy);
}

/// A disk whose volume went on without it is rebuilt; one whose volume
/// stopped comes back as it is.
#[test]
fn a_disk_comes_back_as_its_volume_allows() {
    let mut model = with_raid5();
    model.disk(3).state = PdState::Failed;
    model.set_volume_state(0, 2);
    assert_eq!(
        model.refusal("disk\tdisk=3\tto=online"),
        (Kind::Busy, "its volume went on without it: the disk is rebuilt instead".into())
    );
    model.change("disk\tdisk=3\tto=rebuild").unwrap();
    assert_eq!(model.state(3), PdState::Rebuild);
    assert_eq!(model.refusal("disk\tdisk=3\tto=rebuild").0, Kind::Busy);

    model.disk(4).state = PdState::Offline;
    model.set_volume_state(0, 0);
    model.change("disk\tdisk=4\tto=online").unwrap();
    assert_eq!(model.state(4), PdState::Online);
}

/// A disk goes to the host without RAID only where the controller lets
/// it, and comes back only when the host does not use it.
#[test]
fn a_disk_is_passed_through_and_taken_back() {
    let mut model = Model::new();
    assert_eq!(model.refusal("disk\tdisk=1\tto=jbod").0, Kind::Busy);
    model.jbod = true;
    model.disk(1).foreign = true;
    assert_eq!(model.refusal("disk\tdisk=1\tto=jbod").0, Kind::Busy);
    model.disk(1).foreign = false;
    assert!(model.change("disk\tdisk=1\tto=jbod").unwrap().look);
    model.used.push(Target::Disk(1));
    assert_eq!(model.refusal("disk\tdisk=1\tto=ready"), (Kind::Busy, "the disk is in use".into()));
    assert_eq!(model.refusal("power\tdisk=1\tto=off").0, Kind::Busy);
    model.used.clear();
    model.change("disk\tdisk=1\tto=ready").unwrap();
    assert_eq!(model.state(1), PdState::UnconfiguredGood);
    assert_eq!(model.refusal("disk\tdisk=1\tto=ready").0, Kind::Busy);
    model.disk(1).state = PdState::UnconfiguredBad;
    model.change("disk\tdisk=1\tto=ready").unwrap();
}

/// Only a disk no volume works with is spun down.
#[test]
fn the_host_sees_volumes_and_disks_passed_through() {
    let seen = |model: &mut Model| {
        let mut found = Vec::new();
        let mut scratch = std::vec![0xa5; SCRATCH];
        let untold = exposed(model, &mut scratch, &mut |target| found.push(target));
        untold.map(|untold| (found, untold))
    };
    let mut model = with_raid5();
    assert_eq!(seen(&mut model), Ok((std::vec![Target::Volume(0)], None)));
    model.disk(6).state = PdState::System;
    let enclosure = Disk { id: ENCLOSURE, ..*model.disk(6) };
    model.disks.push(enclosure);
    let both = Ok((std::vec![Target::Volume(0), Target::Disk(6)], None));
    assert_eq!(seen(&mut model), both);
    // One that does not tell of itself is asked for its volumes all the
    // same; one that does not tell of its disks says so, and is not taken
    // to have none.
    model.refuses = Some(opcode::CTRL_GET_INFO);
    assert_eq!(seen(&mut model), both);
    model.refuses = Some(opcode::PD_LIST_QUERY);
    assert_eq!(seen(&mut model), Ok((std::vec![Target::Volume(0)], Some(REFUSED))));
}

#[test]
fn a_disk_at_work_is_not_spun_down() {
    let mut model = with_raid5();
    for (line, why) in [
        ("power\tdisk=2\tto=off", "the disk is in a volume"),
        ("power\tdisk=99\tto=off", "there is no such disk"),
    ] {
        assert_eq!(model.refusal(line).1, why);
    }
    model.change("power\tdisk=7\tto=off").unwrap();
    model.change("power\tdisk=7\tto=on").unwrap();
    model.disk(2).state = PdState::Failed;
    model.change("power\tdisk=2\tto=off").unwrap();
    let cdb = |start| std::vec![0x1b, 1, 0, 0, start, 0];
    assert_eq!(model.commands, [(7, cdb(0)), (7, cdb(1)), (2, cdb(0))]);
}

/// Lights and patrol reads go to the firmware as they are asked.
#[test]
fn a_self_test_goes_to_the_disk_as_what_it_is() {
    let mut model = with_raid5();
    model.disk(5).sata = true;
    // A disk at work in a volume tests itself beside its work.
    model.change("test\tdisk=2\tkind=short").unwrap();
    model.change("test\tdisk=5\tkind=extended").unwrap();
    model.change("test\tdisk=5\tkind=stop").unwrap();
    assert_eq!(
        model.tests,
        [(2, false, Test::Short), (5, true, Test::Extended), (5, true, Test::Stop)]
    );
    let gone = model.refusal("test\tdisk=9\tkind=short");
    assert_eq!(gone, (Kind::NotFound, "there is no such disk".into()));
    assert!(model.sent.is_empty());
}

#[test]
fn lights_and_patrol_reads_are_passed_on() {
    let mut model = Model::new();
    model.change("blink\tdisk=4,300\tto=on").unwrap();
    model.change("blink\tdisk=4\tto=off").unwrap();
    model.change("patrol\tto=start").unwrap();
    model.change("patrol\tto=stop").unwrap();
    let sent: Vec<_> = model.sent.iter().map(|(opcode, m, _)| (*opcode, m[0], m[1])).collect();
    assert_eq!(
        sent,
        [
            (opcode::PD_LOCATE_START, 4, 0),
            (opcode::PD_LOCATE_START, 44, 1),
            (opcode::PD_LOCATE_STOP, 4, 0),
            (opcode::PATROL_START, 0, 0),
            (opcode::PATROL_STOP, 0, 0),
        ]
    );

    model.patrol[1] = 32;
    model.change("patrol\tmode=auto\tnext=3600").unwrap();
    assert_eq!(model.patrol[..2], [0, 32], "the rest stays as it was");
    let properties = crate::change::PatrolProperties::parse(&model.patrol).unwrap();
    assert_eq!((properties.next(), properties.every()), (800_003_600, 604_800));
    model.change("patrol\tmode=off").unwrap();
    let properties = crate::change::PatrolProperties::parse(&model.patrol).unwrap();
    assert_eq!((properties.mode(), properties.every()), (Some(Mode::Off), 604_800));
}

/// Foreign setups are imported, or cleared, all at once, and only when
/// there are any.
#[test]
fn foreign_setups_are_imported_or_cleared() {
    let mut other = Model::new();
    other.change("create\tlevel=raid1\tdisks=5,6\tname=archive").unwrap();
    let mut model = with_raid5();
    for line in ["import", "clear-foreign"] {
        assert_eq!(model.refusal(line).0, Kind::NotFound);
    }
    let mut archive = other.volumes.remove(0);
    archive[0] = 9;
    model.foreign.push(archive.clone());
    let made = model.change("import").unwrap();
    assert_eq!(made.volumes.iter().collect::<Vec<_>>(), [9]);

    model.foreign.push(archive);
    assert!(model.change("clear-foreign").unwrap().look);
    assert!(model.foreign.is_empty());
}

/// A controller that stops answering ends the change with its own reason.
#[test]
fn an_answer_that_cannot_be_read_ends_the_change() {
    for opcode in [opcode::CTRL_GET_INFO, opcode::CFG_READ, opcode::LD_GET_LIST] {
        let mut model = Model::new();
        model.refuses = Some(opcode);
        assert_eq!(model.refusal("create\tlevel=raid0\tdisks=0").0, Kind::Refused);
        assert!(model.sent.is_empty());
    }
    // Room for no answer at all.
    let mut model = with_raid5();
    let change = Change::parse(b"delete\tvolume=0").unwrap();
    assert_eq!(run(&change, &mut model, &mut []).unwrap_err().why, "out of memory");
}
