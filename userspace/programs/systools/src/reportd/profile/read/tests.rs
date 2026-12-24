// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use radix_abi::Status;

use super::*;
use crate::hardware::show::tests::{device, structure, tables};
use crate::reports::profiles::Choice;
use crate::reports::redact::Lists;

/// A folder with the machine's layout, which goes with the test.
struct Files(PathBuf);

impl Files {
    fn new(test: &str) -> Files {
        let root = std::env::temp_dir().join(format!("profile-read-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Files(root)
    }

    fn put(&self, path: &str, text: &str) {
        let file = self.0.join(path.trim_start_matches('/'));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn dmi(&self, field: &str, text: &str) {
        self.put(&format!("/kernel/class/dmi/id/{field}"), &format!("{text}\n"));
    }

    /// A PCI function with its numbers, class, and card's numbers.
    fn pci(&self, address: &str, id: (u16, u16), class: u32, card: (u16, u16)) {
        let dir = format!("/kernel/bus/pci/devices/{address}");
        self.put(&format!("{dir}/vendor"), &format!("{:#06x}\n", id.0));
        self.put(&format!("{dir}/device"), &format!("{:#06x}\n", id.1));
        self.put(&format!("{dir}/class"), &format!("{class:#08x}\n"));
        self.put(&format!("{dir}/subsystem_vendor"), &format!("{:#06x}\n", card.0));
        self.put(&format!("{dir}/subsystem_device"), &format!("{:#06x}\n", card.1));
    }

    fn link(&self, dir: &str, driver: &str) {
        let link = self.0.join(format!("kernel/bus/{dir}/driver"));
        symlink(format!("../../drivers/{driver}"), link).unwrap();
    }

    /// A USB device with one interface of `class`.
    fn usb(&self, name: &str, id: (u16, u16), class: u8, removable: &str) {
        let dir = format!("/kernel/bus/usb/devices/{name}");
        for (file, text) in [
            ("devnum", "2".to_string()),
            ("idVendor", format!("{:04x}", id.0)),
            ("idProduct", format!("{:04x}", id.1)),
            ("bDeviceClass", "00".into()),
            ("removable", removable.into()),
            ("serial", "0E5F4A21".into()),
            ("product", "My Own Stick".into()),
        ] {
            self.put(&format!("{dir}/{file}"), &format!("{text}\n"));
        }
        let interface = format!("/kernel/bus/usb/devices/{name}:1.0");
        self.put(&format!("{interface}/bInterfaceNumber"), "00\n");
        self.put(&format!("{interface}/bInterfaceClass"), &format!("{class:02x}\n"));
    }

    /// A disk of `gb` GB on `transport`.
    fn disk(&self, name: &str, transport: &str, model: &str, gb: u64) {
        let dir = format!("/kernel/block/{name}");
        self.put(&format!("{dir}/transport"), &format!("{transport}\n"));
        self.put(&format!("{dir}/removable"), "0\n");
        self.put(&format!("{dir}/size"), &format!("{}\n", gb * 1_000_000_000 / 512));
        self.put(&format!("{dir}/queue/rotational"), "0\n");
        self.put(&format!("{dir}/device/model"), &format!("{model}\n"));
        self.put(&format!("{dir}/device/serial"), "S4EVNX0N512345\n");
        self.put(&format!("{dir}/device/firmware_rev"), "2B2QEXM7\n");
    }

    /// An OptiPlex 7040 with two network cards of one model.
    fn optiplex(&self) {
        self.dmi("sys_vendor", "Dell Inc.");
        self.dmi("product_name", "OptiPlex 7040");
        self.dmi("product_family", "To Be Filled By O.E.M.");
        self.dmi("chassis_type", "6");
        self.dmi("board_vendor", "Dell Inc.");
        self.dmi("board_name", "0Y7WYT");
        self.dmi("bios_vendor", "Dell Inc.");
        self.dmi("bios_version", "1.23.0");
        self.dmi("bios_date", "07/12/2023");
        self.put("/kernel/firmware/acpi/tables/TPM2", "TPM2");
        self.put(MICROCODE, "0x000000f0\n");
        self.put("/kernel/cpus", "8\n");
        self.put("/processes/meminfo", "total: 15990000 kB\nfree: 1 kB\n");
        // The slot a card is in is not told: the second card is before the
        // graphics by its address, and after it by its number.
        self.pci("0000:00:02.0", (0x8086, 0x1912), 0x03_0000, (0x1028, 0x06b9));
        self.link("pci/devices/0000:00:02.0", "simple-framebuffer");
        self.pci("0000:00:1f.6", (0x8086, 0x15b7), 0x02_0000, (0x1028, 0x06b9));
        self.link("pci/devices/0000:00:1f.6", "radix-e1000");
        for address in ["0000:01:00.0", "0000:01:00.1"] {
            self.pci(address, (0x8086, 0x1521), 0x02_0000, (0x8086, 0x0001));
        }
        self.put(
            "/kernel/bus/pci/devices/0000:01:00.1/bind_error",
            "radix-igb: the card does not answer\n",
        );
        self.pci("0000:00:00.0", (0x8086, 0x191f), 0x06_0000, (0x1028, 0x06b9));
        self.usb("1-3", (0x046d, 0xc52b), 0x03, "removable");
        self.link("usb/devices/1-3:1.0", "usbhid");
        self.usb("1-9", (0x0a5c, 0x5832), 0x0b, "fixed");
        self.disk("nvme0n1", "nvme", "Samsung SSD 970 EVO Plus 1TB", 1000);
    }

    fn sources<'a>(&self, variables: &'a dyn Variables, tables: Option<Tables>) -> Sources<'a> {
        Sources {
            files: admin_about::Sources::under(&self.0),
            processor: Identity {
                vendor: "GenuineIntel".into(),
                family: 6,
                model: 94,
                stepping: 3,
                name: Some("Intel(R) Core(TM) i7-6700 CPU @ 3.40GHz".into()),
                threads_per_core: 2,
                hybrid: false,
                hypervisor: None,
            },
            tables,
            variables,
        }
    }

    fn found(&self) -> Found {
        self.found_without(Lists::default())
    }

    fn found_without(&self, lists: Lists) -> Found {
        let secure_boot = Variable(Ok(Some(vec![1])));
        let sources = self.sources(&secure_boot, Some(tables(0x03)));
        let system = System { version: "1.0.0".into(), channel: None, edition: None };
        gather(&sources, system, true, &Private::new(lists, &[]))
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Firmware whose every variable is this one.
struct Variable(Result<Option<Vec<u8>>, Status>);

impl Variables for Variable {
    fn get(&self, _name: &str) -> Result<Option<Vec<u8>>, Status> {
        self.0.clone()
    }

    fn set(&mut self, _name: &str, _data: &[u8]) -> Result<(), Status> {
        unreachable!("a profile writes no variable")
    }

    fn delete(&mut self, _name: &str) -> Result<(), Status> {
        unreachable!("a profile deletes no variable")
    }

    fn names(&self) -> Result<Vec<String>, Status> {
        unreachable!("a profile lists no variables")
    }
}

fn text_of(found: &Found) -> String {
    found.profile(&Choice::default()).unwrap().text()
}

#[test]
fn a_machine_is_read_into_the_form() {
    let files = Files::new("optiplex");
    files.optiplex();
    let found = files.found();
    let text = text_of(&found);
    let expected = r#"{
  "format": "dukovo-hardware-profile 1",
  "system": {"version": "1.0.0", "channel": null, "edition": null},
  "first_share": true,
  "machine": {"maker": "Dell Inc.", "model": "OptiPlex 7040", "family": null, "kind": "desktop", "virtual": null},
  "board": {"maker": "Dell Inc.", "name": "0Y7WYT"},
  "firmware": {"maker": "Dell Inc.", "version": "1.23.0", "year": 2023, "boot": "uefi", "secure_boot": true, "tpm": "2.0"},
  "processor": {"vendor": "GenuineIntel", "family": 6, "model": 94, "stepping": 3, "microcode": "0xf0", "name": "Intel(R) Core(TM) i7-6700 CPU @ 3.40GHz", "sockets": 1, "cores": 4, "threads": 8, "hybrid": false},
  "memory": {"gib": 16, "kind": "DDR4", "speed": 2133, "modules": 2, "ecc": false},
  "devices": [
    {"bus": "pci", "id": "8086:1521", "subsystem": "8086:0001", "class": "0200", "driver": null, "state": "no-driver"},
    {"bus": "pci", "id": "8086:1521", "subsystem": "8086:0001", "class": "0200", "driver": "radix-igb", "state": "failed"},
    {"bus": "pci", "id": "8086:15b7", "subsystem": "1028:06b9", "class": "0200", "driver": "radix-e1000", "state": "working"},
    {"bus": "pci", "id": "8086:1912", "subsystem": "1028:06b9", "class": "0300", "driver": "simple-framebuffer", "state": "basic"},
    {"bus": "pci", "id": "8086:191f", "subsystem": "1028:06b9", "class": "0600", "driver": null, "state": "not-told"},
    {"bus": "usb", "id": "046d:c52b", "class": "03", "place": "plugged-in", "driver": "usbhid", "state": "working"},
    {"bus": "usb", "id": "0a5c:5832", "class": "0b", "place": "built-in", "driver": null, "state": "no-driver"}
  ],
  "disks": [
    {"bus": "nvme", "model": "Samsung SSD 970 EVO Plus 1TB", "firmware": "2B2QEXM7", "gb": 1000, "solid_state": true}
  ],
  "monitors": []
}
"#;
    assert_eq!(text, expected);
    // The person is told why the card's driver failed, which is not sent.
    assert_eq!(found.parts[1].error.as_deref(), Some("the card does not answer"));
    assert!(!text.contains("answer"));
}

/// Nothing that says where a part is, what it is called here, or which one
/// of its kind it is.
#[test]
fn no_place_serial_number_or_name_of_a_part_is_in_a_profile() {
    let files = Files::new("private");
    files.optiplex();
    files.disk("sda", "usb", "Extreme SSD", 2000);
    files.put("/kernel/class/net/net0/address", "52:54:00:12:34:56\n");
    let text = text_of(&files.found());
    for private in [
        "0000:",
        "1f.6",
        "1-3",
        "1-9",
        "nvme0n1",
        "net0",
        "0E5F4A21",
        "S4EVNX0N512345",
        "My Own Stick",
        "SERIAL",
        "Extreme",
        "52:54",
        "DIMM",
        "2023-",
        "07/12",
    ] {
        assert!(!text.contains(private), "{private} is in {text}");
    }
}

#[test]
fn a_text_with_something_private_in_it_is_left_out_and_said() {
    let files = Files::new("matched");
    files.optiplex();
    files.dmi("board_name", "Board S0M3-TAG9");
    files.disk("nvme1n1", "nvme", "Vault of pinetree", 500);
    files.disk("nvme2n1", "nvme", "Vault of PineTree", 500);
    // Past where a text is cut, it is looked at all the same.
    files.dmi("product_name", &format!("{} S0M3TAG9", "long name ".repeat(7)));
    let found = files.found_without(Lists {
        hosts: vec!["pinetree".into()],
        serials: vec!["s0m3 tag9".into()],
        ..Lists::default()
    });
    assert_eq!(found.matched, ["machine model", "board name", "disk model"]);
    let text = text_of(&found);
    assert!(text.contains(r#""board": {"maker": "Dell Inc.", "name": null}"#), "{text}");
    assert!(!text.to_lowercase().contains("pinetree") && !text.contains("TAG9"), "{text}");
    // The two disks are the same now, which is one line and a count.
    let nameless: Vec<&Listed> =
        found.parts.iter().filter(|part| part.name == "a disk of 500 GB").collect();
    assert_eq!(nameless.iter().map(|part| part.count).collect::<Vec<_>>(), [2]);
}

#[test]
fn a_device_for_personal_health_is_never_listed() {
    let files = Files::new("health");
    files.optiplex();
    files.usb("1-4", (0x04b4, 0x0001), HEALTH, "removable");
    files.usb("1-5", (0x04b4, 0x0002), 0x03, "removable");
    files.put("/kernel/bus/usb/devices/1-5/bDeviceClass", "0f\n");
    let found = files.found();
    assert_eq!(found.health, 2);
    assert!(!text_of(&found).contains("04b4"));
    assert!(!found.parts.iter().any(|part| part.name.contains("04b4")));
}

/// A stick on a dock's hub is the person's as the dock is, and one whose
/// port does not say may be: both are among what a person may leave out as
/// their own.
#[test]
fn what_may_be_the_persons_own_is_told_from_the_machines() {
    let files = Files::new("dock");
    files.usb("1-1", (0x05e3, 0x0608), 0x09, "removable");
    files.usb("1-1.4", (0x0781, 0x5567), 0x08, "fixed");
    files.usb("1-2", (0x046d, 0xc31c), 0x03, "unknown");
    files.usb("1-9", (0x0a5c, 0x5832), 0x0b, "fixed");
    let found = files.found();
    let own: Vec<(&str, bool)> = found
        .parts
        .iter()
        .map(|part| match &part.part {
            Part::Device(device) => (device.id(), device.may_be_plugged_in()),
            _ => unreachable!("there are only devices"),
        })
        .collect();
    let expected =
        [("046d:c31c", true), ("05e3:0608", true), ("0781:5567", true), ("0a5c:5832", false)];
    assert_eq!(own, expected);
    let text = text_of(&found);
    assert_eq!(text.matches(r#""place": "plugged-in""#).count(), 2, "{text}");
    assert_eq!(text.matches(r#""place": null"#).count(), 1, "{text}");
}

#[test]
fn a_part_there_are_several_of_is_listed_once() {
    let files = Files::new("several");
    for n in 0..5 {
        files.pci(&format!("0000:3a:{n:02x}.0"), (0x8086, 0x2078), 0x08_8000, (0x8086, 0x0000));
        files.disk(&format!("nvme{n}n1"), "nvme", "Samsung MZQL2", 1920);
    }
    let found = files.found();
    let counts: Vec<u32> = found.parts.iter().map(|part| part.count).collect();
    assert_eq!(counts, [5, 5]);
    assert_eq!(text_of(&found).matches("8086:2078").count(), 1);
}

#[test]
fn past_the_most_of_a_list_the_rest_is_counted() {
    let files = Files::new("most");
    for n in 0..300u16 {
        let address = format!("0000:{:02x}:{:02x}.0", n / 32, n % 32);
        files.pci(&address, (0x8086, n), 0x08_8000, (0x8086, 0));
    }
    let found = files.found();
    assert_eq!((found.parts.len(), found.past_limits), (DEVICES_MAX, 44));
}

#[test]
fn the_disks_are_the_machines_own() {
    let files = Files::new("disks");
    files.disk("sda", "sata", "ST2000DM008", 2000);
    files.put("/kernel/block/sda/queue/rotational", "1\n");
    files.disk("sdb", "usb", "Extreme SSD", 1000);
    files.disk("sr0", "sata", "DVD-ROM", 4);
    files.put("/kernel/block/sr0/removable", "1\n");
    files.disk("vda", "virtio", "", 20);
    // A partition and an unlocked volume have no transport.
    files.put("/kernel/block/sda1/partition", "1\n");
    files.put("/kernel/block/unlocked0/size", "4096\n");
    let text = text_of(&files.found());
    let disks = text.split("\"disks\": ").nth(1).unwrap();
    let expected = r#"[
    {"bus": "sata", "model": "ST2000DM008", "firmware": "2B2QEXM7", "gb": 2000, "solid_state": false},
    {"bus": "virtio", "model": null, "firmware": "2B2QEXM7", "gb": 20, "solid_state": true}
  ],"#;
    assert!(disks.starts_with(expected), "{disks}");
}

#[test]
fn a_raid_controllers_disks_take_the_place_of_its_volumes() {
    let files = Files::new("raid");
    files.disk("sda", "raid", "PERC H740P Mini", 600);
    let volumes = text_of(&files.found());
    assert!(volumes.contains(r#"{"bus": "raid", "model": "PERC H740P Mini""#), "{volumes}");
    let folder = raid::ROOT;
    files.put(&format!("{folder}/0/controller"), raid::fixture::CONTROLLER);
    files.put(&format!("{folder}/0/disks"), raid::fixture::DISKS);
    let found = files.found();
    let text = text_of(&found);
    assert!(!text.contains("PERC") && !text.contains("S0M0001"), "{text}");
    let disks = text.split("\"disks\": ").nth(1).unwrap();
    let expected = r#"[
    {"bus": "sas", "model": "SEAGATE ST600MM0009", "firmware": "TT31", "gb": 600, "solid_state": false},
    {"bus": "sata", "model": "INTEL SSDSC2KB480G8", "firmware": "XCV1", "gb": 480, "solid_state": true}
  ],"#;
    assert!(disks.starts_with(expected), "{disks}");
    assert_eq!(found.parts[0].count, 3);
}

#[test]
fn a_monitor_is_its_model_and_the_mode_it_prefers() {
    let files = Files::new("monitor");
    files.put(
        screens::STATE,
        "front log\n\
         card 1 name=firmware0 kind=firmware model=Firmware framebuffer\n\
         screen 3 card=1 index=0 plugged=1 pipe=2 product=0 maker= name=\n\
         mode 3 width=1280 height=800 refresh_mhz=60000 preferred=1\n\
         card 5 name=virtio0 kind=virtio model=Virtio graphics card\n\
         screen 8 card=5 index=0 plugged=1 pipe=6 product=4660 maker=RHT name=QEMU Monitor\n\
         mode 8 width=1024 height=768 refresh_mhz=74990 preferred=1\n\
         mode 8 width=800 height=600 refresh_mhz=60000 preferred=0\n\
         screen 9 card=5 index=1 plugged=0 pipe=0 product=0 maker= name=\n",
    );
    let text = text_of(&files.found());
    let monitors = text.split("\"monitors\": ").nth(1).unwrap();
    let expected = r#"[
    {"maker": "RHT", "product": "1234", "name": "QEMU Monitor", "width": 1024, "height": 768, "hz": 75}
  ]"#;
    assert!(monitors.starts_with(expected), "{monitors}");
}

#[test]
fn how_the_firmware_starts_is_told_by_its_variables() {
    let files = Files::new("boot");
    let unsupported = Kernel::NotSupported.status(0);
    let refused = Kernel::NotPermitted.status(0);
    for (variable, boot, secure_boot) in [
        (Ok(Some(vec![1])), Some("uefi"), Some(true)),
        (Ok(Some(vec![0])), Some("uefi"), Some(false)),
        (Ok(None), Some("uefi"), Some(false)),
        (Err(unsupported), Some("bios"), Some(false)),
        (Err(refused), None, None),
    ] {
        let said = Variable(variable.clone());
        let sources = files.sources(&said, None);
        let private = Private::new(Lists::default(), &[]);
        let firmware = firmware(&sources, &mut Check { private: &private, matched: Vec::new() });
        assert_eq!((firmware.boot, firmware.secure_boot), (boot, secure_boot), "{variable:?}");
    }
}

#[test]
fn without_the_firmwares_tables_the_kernels_count_of_the_memory_stands() {
    let files = Files::new("memory");
    files.optiplex();
    let said = Variable(Ok(None));
    let memory = memory(&files.sources(&said, None));
    // 15,990,000 KiB are 15.2 GiB, as the firmware keeps some.
    assert_eq!(memory, Memory { gib: 15, kind: None, speed: None, modules: None, ecc: None });
}

/// A board may list the chip its firmware is in, and storage in a memory
/// slot, with the memory.
#[test]
fn what_stores_and_is_no_memory_is_not_counted() {
    /// Where [`device`] has the kind: 0x12 of the structure.
    const KIND: usize = 0x12 - 4;
    let files = Files::new("flash");
    let mut tables = tables(0x03);
    for kind in [0x09, 0x1f] {
        let mut store = device(16, false, 10, 10);
        store[KIND] = kind;
        let mut structures = structure(17, &store, &["SYSTEM ROM", "SPI"]);
        structures.append(&mut tables.structures);
        tables.structures = structures;
    }
    let said = Variable(Ok(None));
    let memory = memory(&files.sources(&said, Some(tables)));
    let expected = Memory {
        gib: 16,
        kind: Some("DDR4"),
        speed: Some(2133),
        modules: Some(2),
        ecc: Some(false),
    };
    assert_eq!(memory, expected);
}

#[test]
fn sockets_and_cores_are_counted_by_the_kernels_topology() {
    let files = Files::new("sockets");
    for cpu in 0..8 {
        let dir = format!("/kernel/devices/system/cpu/cpu{cpu}/topology");
        files.put(&format!("{dir}/physical_package_id"), &format!("{}\n", cpu / 4));
        files.put(&format!("{dir}/core_id"), &format!("{}\n", cpu % 4 / 2));
    }
    let processor = files.found().facts.processor;
    assert_eq!((processor.sockets, processor.cores, processor.threads), (2, 4, 8));
}

#[test]
fn words_of_the_form_stand_for_what_the_firmware_and_the_host_say() {
    for (chassis, kind) in [
        (1, Some("other")),
        (2, None),
        (3, Some("desktop")),
        (10, Some("laptop")),
        (23, Some("server")),
        (30, Some("tablet")),
        (35, Some("mini")),
        (200, Some("other")),
    ] {
        assert_eq!(kind_of_chassis(chassis), kind, "{chassis}");
    }
    assert_eq!(
        ["KVM", "Microsoft", "VBoxVBoxVBox", "bhyve bhyve "].map(host),
        ["kvm", "hyper-v", "virtualbox", "other"]
    );
    assert_eq!(
        ["DDR4", "DDR2 FB-DIMM", "LPDDR5", "RAM"].map(memory_kind),
        ["DDR4", "DDR2", "LPDDR5", "other"]
    );
    assert_eq!(microcode("0x000000f0\n").as_deref(), Some("0xf0"));
    assert_eq!(microcode("0x0\n"), None);
    assert_eq!(word("Beta", &["stable", "beta"]), Some("beta"));
    assert_eq!(word("canary", &["stable", "beta"]), None);
    assert_eq!(version_of("1.0.0-alpha.2"), "1.0.0-alpha.2");
    assert_eq!(version_of("my build"), env!("CARGO_PKG_VERSION"));
    assert_eq!(driver("radix-nvme").as_deref(), Some("radix-nvme"));
    assert_eq!(driver("Radix NVMe"), None);
}

/// The driver link of a function the kernel stopped stays.
#[test]
fn a_function_the_kernel_marked_failed_is_failed() {
    let files = Files::new("stopped");
    files.pci("0000:01:00.0", (0x8086, 0x1521), 0x02_0000, (0x8086, 0x0001));
    files.link("pci/devices/0000:01:00.0", "radix-igb");
    files.put("/kernel/bus/pci/devices/0000:01:00.0/error_state", "failed\n");
    let found = files.found();
    let text = text_of(&found);
    assert!(text.contains(r#""driver": "radix-igb", "state": "failed""#), "{text}");
    assert!(found.parts[0].error.as_deref().is_some_and(|why| why.contains("PCIe")));
}
