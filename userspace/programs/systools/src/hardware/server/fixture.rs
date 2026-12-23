// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Trees of files for the tests of `hardware server` and `hardware
//! firmware`: a rack server like a Dell PowerEdge R740 (a BMC, two power
//! supplies one of them without input power, six fans, eight bays with a
//! failed disk and a rebuild, three slots and an onboard network card) and
//! a virtual machine like QEMU's with a BMC and nothing else.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use crate::admin_about::Sources;

/// A folder with the machine's layout, in a place of its own for each
/// call, as the tests run at once.
pub(crate) struct Machine(PathBuf);

impl Machine {
    pub(crate) fn new() -> Machine {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hardware-server-{}-{call}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Machine(dir)
    }

    pub(crate) fn sources(&self) -> Sources {
        Sources::under(&self.0)
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    pub(crate) fn put(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// A PCI function with the vendor and device numbers and class given.
    fn function(&self, address: &str, ids: (u16, u16), class: u32, label: Option<&str>) {
        let dir = format!("kernel/bus/pci/devices/{address}");
        self.put(&format!("{dir}/vendor"), &format!("{:#06x}\n", ids.0));
        self.put(&format!("{dir}/device"), &format!("{:#06x}\n", ids.1));
        self.put(&format!("{dir}/class"), &format!("{class:#08x}\n"));
        if let Some(label) = label {
            self.put(&format!("{dir}/label"), &format!("{label}\n"));
        }
    }

    /// A network card on `address`, with its link and speed.
    fn card(&self, name: &str, address: &str, up: bool, speed: i64) {
        let dir = format!("kernel/class/net/{name}");
        self.put(&format!("{dir}/card"), &format!("driver radix-intel-net\nbus {address}\n"));
        self.put(&format!("{dir}/operstate"), if up { "up\n" } else { "down\n" });
        self.put(&format!("{dir}/speed"), &format!("{speed}\n"));
    }

    pub(crate) fn dmi(&self, maker: &str, model: &str, bios: (&str, &str)) {
        for (name, value) in [
            ("sys_vendor", maker),
            ("product_name", model),
            ("bios_version", bios.0),
            ("bios_date", bios.1),
        ] {
            self.put(&format!("kernel/class/dmi/id/{name}"), &format!("{value}\n"));
        }
    }

    pub(crate) fn snapshot(&self, snapshot: &Value) {
        self.put("system/live/metrics/bmc", &format!("{snapshot}\n"));
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A numeric sensor as `bmc sensors --json` has it.
pub(crate) fn reading(
    number: u8,
    name: &str,
    (kind, unit): (&str, &str),
    (entity, instance): (&str, u8),
    value: f64,
) -> Value {
    json!({
        "number": number, "name": name, "type": kind, "entity": entity,
        "entity_instance": instance, "unit": unit, "status": "ok", "value": value,
        "raw": 1, "state": "ok", "asserted": [],
        "thresholds": {
            "lower_non_recoverable": null, "lower_critical": null, "lower_non_critical": null,
            "upper_non_critical": null, "upper_critical": null, "upper_non_recoverable": null
        }
    })
}

/// A discrete sensor with the states it says.
pub(crate) fn states(
    number: u8,
    name: &str,
    kind: &str,
    (entity, instance): (&str, u8),
    asserted: &[&str],
) -> Value {
    json!({
        "number": number, "name": name, "type": kind, "entity": entity,
        "entity_instance": instance, "unit": "", "status": "ok", "value": null,
        "raw": null, "state": null, "asserted": asserted,
        "thresholds": {
            "lower_non_recoverable": null, "lower_critical": null, "lower_non_critical": null,
            "upper_non_critical": null, "upper_critical": null, "upper_non_recoverable": null
        }
    })
}

/// An event of the BMC's log as `bmc events --json` has it.
pub(crate) fn event(id: u16, time: &str, sensor: &str, text: &str, severity: &str) -> Value {
    json!({
        "id": id, "record_type": 2, "time": time, "since_start": null,
        "sensor_type": "power supply", "sensor_number": 22, "sensor": sensor,
        "direction": "asserted", "event": text, "severity": severity,
        "reading": null, "threshold": null, "reading_raw": null, "threshold_raw": null
    })
}

/// The series metricsd keeps of `sensors`, beside them: the name of each
/// temperature, fan and power sensor, which the fixture's sensors do not
/// share.
pub(crate) fn series(sensors: &[Value]) -> Vec<Option<String>> {
    sensors
        .iter()
        .map(|sensor| {
            let kept = matches!(sensor["unit"].as_str(), Some("°C" | "RPM" | "W"));
            kept.then(|| sensor["name"].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

/// A snapshot with `sensors` and `events` around them.
pub(crate) fn snapshot(sensors: &[Value], events: &[Value], dcmi: bool) -> Value {
    json!({
        "format": 1,
        "time": "2026-11-30T14:05:00Z",
        "bmc": {"maker": "Dell", "firmware": "3.40", "ipmi_version": "2.0", "lan_address": "10.0.30.41"},
        "identify": "off",
        "power": dcmi.then(|| json!({
            "watts": 312, "minimum": 272, "maximum": 388, "average": 319, "period_seconds": 86400
        })),
        "power_cap": dcmi.then(|| json!({"watts": null, "active": false})),
        "sensors": sensors,
        "series": series(sensors),
        "log": {"entries": 348, "free_bytes": 10704, "capacity": 1024, "overflow": false},
        "events": events
    })
}

/// The disks of a PowerEdge's front: two solid state disks in a RAID 1
/// named `boot`, then a RAID 5 named `data` of four disks and a disk
/// being rebuilt into it, one failed, and one that belongs to no volume.
fn disks() -> String {
    let mut text = String::new();
    for (slot, state, volume, percent) in [
        (0, "online", 0, None),
        (1, "online", 0, None),
        (2, "online", 1, None),
        (3, "online", 1, None),
        (4, "failed", 1, None),
        (5, "online", 1, None),
        (6, "rebuilding", 1, Some(42)),
        (7, "unconfigured-good", -1, None),
    ] {
        let (interface, media, vendor, model, size, revision) = if slot < 2 {
            ("sata", "ssd", "ATA", "INTEL SSDSC2KB48", 480_103_981_056_u64, "XCV10132")
        } else {
            ("sas", "hdd", "SEAGATE", "ST1200MM0099", 1_200_243_695_616, "ST31")
        };
        let volume = if volume < 0 { "-".to_string() } else { volume.to_string() };
        let (task, percent) = match percent {
            Some(percent) => ("rebuild", percent.to_string()),
            None => ("none", "-".to_string()),
        };
        text.push_str(&format!(
            "id={slot}\tenclosure=32\tindex=0\tslot={slot}\tstate={state}\tinterface={interface}\t\
             media={media}\tvendor={vendor}\tmodel={model}\tserial=S{slot}\trevision={revision}\t\
             size={size}\traw-size={size}\tmedia-errors=0\tother-errors=0\tpredictive=0\t\
             smart-alert=no\ttemperature=30\tvolume={volume}\tspare=-\tos=-\ttask={task}\t\
             percent={percent}\telapsed=-\n"
        ));
    }
    text
}

/// A Dell PowerEdge R740 as the kernel and metricsd show it.
pub(crate) fn r740() -> Machine {
    let machine = Machine::new();
    machine.dmi("Dell Inc.", "PowerEdge R740", ("2.19.1", "06/12/2023"));
    machine.put("processes/uptime", "uptime_ns: 1036800000000000\n");
    machine.put(
        "system/settings/server.toml",
        "rack = \"Rack B4, U12\"\nrate = 0.25\ncurrency = \"EUR\"\n",
    );
    machine.put(
        "kernel/raid/0/controller",
        &crate::raid::fixture::CONTROLLER.replace("package 51.13.0-3485", "package 51.16.0-5150"),
    );
    machine.put(
        "kernel/raid/0/volumes",
        "target=0\tname=boot\tlevel=raid1\tsize=480103981056\tstate=optimal\ttask=none\n\
         target=1\tname=data\tlevel=raid5\tsize=3600731085824\tstate=degraded\ttask=none\n",
    );
    machine.put("kernel/raid/0/disks", &disks());
    machine.put(
        "kernel/firmware/slots",
        "Slot 1\tPCI Express 3 x8\tx8\tavailable\t-\n\
         Slot 2\tPCI Express 3 x8\tx8\tin-use\t0000:3b:00.0\n\
         Slot 3\tPCI Express 3 x8\tx8\tin-use\t0000:5e:00.0\n",
    );
    machine.put(
        "system/resources/hwdata/pci.ids",
        "14e4  Broadcom\n\t165f  BCM5720\n15b3  Mellanox\n\t1015  ConnectX-4 Lx\n\
         8086  Intel\n\t1572  X710\n",
    );
    for function in 0..4 {
        let label = format!("Integrated NIC 1 Port {}-1", function + 1);
        machine.function(
            &format!("0000:01:00.{function}"),
            (0x14e4, 0x165f),
            0x02_00_00,
            Some(&label),
        );
        machine.card(
            &format!("net{function}"),
            &format!("0000:01:00.{function}"),
            function < 2,
            if function < 2 { 1000 } else { -1 },
        );
    }
    for function in 0..2 {
        machine.function(&format!("0000:3b:00.{function}"), (0x15b3, 0x1015), 0x02_00_00, None);
        machine.card(
            &format!("net{}", 4 + function),
            &format!("0000:3b:00.{function}"),
            function == 0,
            if function == 0 { 1000 } else { -1 },
        );
        machine.function(&format!("0000:5e:00.{function}"), (0x8086, 0x1572), 0x02_00_00, None);
        machine.card(
            &format!("net{}", 6 + function),
            &format!("0000:5e:00.{function}"),
            true,
            10_000,
        );
        machine.put(
            &format!("kernel/class/net/net{}/card", 6 + function),
            &format!(
                "driver radix-intel-net\nmodel Intel X710 SFP+\nbus 0000:5e:00.{function}\n\
                 fastest 10000\nfirmware 9.53\n"
            ),
        );
    }
    machine.put(
        "kernel/firmware/microcode",
        "size 262144\nvendor intel\nupdates 3\nresult applied\nrevision 0x2007006\n",
    );
    let on = ["presence detected"];
    let mut sensors = vec![
        states(1, "PS1 Status", "power supply", ("power supply", 1), &on),
        states(
            2,
            "PS2 Status",
            "power supply",
            ("power supply", 2),
            &["presence detected", "input lost (AC or DC)"],
        ),
        states(
            3,
            "PS Redundancy",
            "power unit",
            ("power supply", 3),
            &["non-redundant, sufficient resources from redundant"],
        ),
        reading(4, "Pwr Consumption 1", ("current", "W"), ("power supply", 1), 312.0),
        reading(5, "Pwr Consumption 2", ("current", "W"), ("power supply", 2), 0.0),
        reading(6, "PS1 Voltage 1", ("voltage", "V"), ("power supply", 1), 229.0),
        reading(7, "PS2 Voltage 2", ("voltage", "V"), ("power supply", 2), 0.0),
        reading(8, "System Board 3.3V", ("voltage", "V"), ("system board", 1), 3.31),
        states(9, "Fan Redundancy", "fan", ("fan or cooling device", 7), &["fully redundant"]),
    ];
    sensors[6]["state"] = json!("lower critical");
    let mut inlet = reading(10, "Inlet Temp", ("temperature", "°C"), ("air inlet", 1), 23.0);
    inlet["thresholds"]["upper_non_critical"] = json!(42.0);
    inlet["thresholds"]["upper_critical"] = json!(47.0);
    sensors.push(inlet);
    sensors.push(reading(11, "Exhaust Temp", ("temperature", "°C"), ("air inlet", 2), 38.0));
    for (number, rpm) in [5520.0, 5480.0, 5640.0, 5560.0, 5400.0, 5520.0].into_iter().enumerate() {
        let name = format!("Fan {}", number + 1);
        let number = u8::try_from(20 + number).unwrap();
        sensors.push(reading(
            number,
            &name,
            ("fan", "RPM"),
            ("fan or cooling device", number),
            rpm,
        ));
    }
    let events = vec![
        event(10, "2026-11-29T22:47:00Z", "PS Redundancy", "redundancy lost", "warning"),
        event(11, "2026-11-29T22:47:00Z", "PS2 Status", "input lost (AC or DC)", "critical"),
    ];
    machine.snapshot(&snapshot(&sensors, &events, true));
    machine
}

/// A QEMU machine with a BMC that has one sensor and no DCMI.
pub(crate) fn qemu() -> Machine {
    let machine = Machine::new();
    machine.dmi("QEMU", "Standard PC (Q35 + ICH9, 2009)", ("1.16.3", "04/01/2014"));
    machine.put("processes/uptime", "uptime_ns: 7200000000000\n");
    let mut value = snapshot(&[], &[], false);
    value["bmc"] =
        json!({"maker": "Unknown", "firmware": "0.1", "ipmi_version": "2.0", "lan_address": null});
    value["identify"] = Value::Null;
    value["log"] = json!({"entries": 3, "free_bytes": 100, "capacity": 1024, "overflow": false});
    value["events"] =
        json!([event(1, "2026-11-30T08:00:00Z", "System Event", "system powered on", "info")]);
    machine.snapshot(&value);
    machine
}
