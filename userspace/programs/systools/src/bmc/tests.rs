// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::ipmi::sim::{self, Sim};
use crate::json;

/// This machine's clock in the tests: 2026-11-06 21:20:00 UTC.
const NOW: i64 = 1_794_000_000;

/// A folder of the test's own, empty.
fn folder(name: &str) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("bmc-{}-{number}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A machine whose clock stands at `NOW`, whose ping answers nobody and
/// which waits no time: the tests that wait set what they need.
fn world(name: &str) -> World {
    World {
        progress: Box::new(|_| {}),
        clock: Box::new(|| NOW),
        identify_until: folder(name).join("identify-until"),
        ping: Box::new(|_| false),
        pause: Duration::ZERO,
        settle: Duration::ZERO,
        reset_wait: Duration::from_millis(50),
        check_wait: Duration::from_millis(50),
        stopped: Box::new(|| false),
        password: Box::new(|_| Ok(b"lab-bmc-pass-1".to_vec())),
    }
}

/// The lines a world says, as the test reads them.
fn said(world: &mut World) -> Rc<RefCell<Vec<String>>> {
    let lines = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    world.progress = Box::new(move |line| sink.borrow_mut().push(line.to_string()));
    lines
}

fn run(link: &mut dyn Transport, command: &Command) -> Result<Report, Fail> {
    super::run(link, command, &mut world("run"))
}

fn args(items: &[&str]) -> Args {
    Args::new("bmc", items.iter().map(OsString::from).collect())
}

fn parsed(items: &[&str]) -> Options {
    parse(&mut args(items)).unwrap()
}

fn refused(items: &[&str]) -> String {
    parse(&mut args(items)).unwrap_err().message
}

/// A BMC with an inlet temperature, a discrete power supply sensor, a
/// sensor of another controller, a non-linear fan, one whose scanning is
/// off and one that is unavailable.
fn bmc_with_sensors() -> Sim {
    let mut bmc = Sim::new();
    let mut other_owner = sim::full_record(3, 5, "Exhaust Temp");
    other_owner[5] = 0x30;
    let mut fan = sim::full_record(4, 6, "Fan Curve");
    fan[23] = 0x70;
    fan[12] = 0x04;
    fan[21] = 18;
    bmc.sdr = vec![
        sim::full_record(1, 4, "Inlet Temp"),
        sim::compact_record(2, 9, "PS Status", 1),
        other_owner,
        fan,
        sim::full_record(5, 7, "Idle Temp"),
        sim::full_record(6, 8, "Gone Temp"),
    ];
    // Raw 100 is 30 degrees with no threshold crossed.
    bmc.readings.insert(4, vec![100, 0x40, 0x00]);
    bmc.readings.insert(9, vec![0, 0xC0, 0x03, 0x00]);
    bmc.readings.insert(6, vec![50, 0x40, 0x08]);
    bmc.readings.insert(7, vec![0, 0x00, 0x00]);
    bmc.readings.insert(8, vec![0, 0x20, 0x00]);
    // The fan's constants at its reading: 2 * 50 + 10 * 10 = 200 RPM.
    bmc.factors.insert((6, 50), [0x02, 0x00, 0x0A, 0x00, 0x00, 0x01]);
    bmc
}

fn json_of(bmc: &mut Sim, command: &Command) -> String {
    run(bmc, command).unwrap().json().unwrap()
}

#[test]
fn a_bare_bmc_is_the_summary() {
    assert_eq!(parsed(&[]), Options { command: Command::Summary, json: false });
    assert_eq!(parsed(&["--json"]), Options { command: Command::Summary, json: true });
}

#[test]
fn the_commands_are_read_with_their_options() {
    assert_eq!(parsed(&["sensors"]).command, Command::Sensors);
    assert_eq!(parsed(&["--json", "sensors"]), Options { command: Command::Sensors, json: true });
    assert_eq!(parsed(&["events"]).command, Command::Events { clear: false, keep: None });
    assert_eq!(parsed(&["events", "--clear"]).command, Command::Events { clear: true, keep: None });
    assert!(parsed(&["fru", "--json"]).json);
    assert_eq!(parsed(&["lan"]).command, Command::Lan);
}

#[test]
fn identify_takes_seconds_on_or_off() {
    assert_eq!(parsed(&["identify"]).command, Command::Identify(Blink::Seconds(15)));
    assert_eq!(parsed(&["identify", "30"]).command, Command::Identify(Blink::Seconds(30)));
    assert_eq!(parsed(&["identify", "255"]).command, Command::Identify(Blink::Seconds(255)));
    assert_eq!(parsed(&["identify", "3600"]).command, Command::Identify(Blink::Seconds(3600)));
    assert_eq!(parsed(&["identify", "on"]).command, Command::Identify(Blink::On));
    assert_eq!(parsed(&["identify", "off"]).command, Command::Identify(Blink::Off));
    assert!(refused(&["identify", "0"]).contains("from 1 to 3600"));
    assert!(refused(&["identify", "3601"]).contains("from 1 to 3600"));
    assert!(refused(&["identify", "soon"]).contains("'soon'"));
    assert!(refused(&["identify", "5", "6"]).contains("unexpected argument '6'"));
}

#[test]
fn lan_set_takes_an_address_with_its_prefix_and_a_gateway_or_dhcp() {
    let expected = Command::LanStatic {
        address: Ipv4Addr::new(10, 0, 0, 5),
        mask: Ipv4Addr::new(255, 255, 255, 0),
        gateway: None,
        check: false,
    };
    assert_eq!(parsed(&["lan", "set", "address", "10.0.0.5/24"]).command, expected);
    let with_gateway = parsed(&["lan", "set", "address", "10.0.0.5/24", "gateway", "10.0.0.1"]);
    assert_eq!(
        with_gateway.command,
        Command::LanStatic {
            address: Ipv4Addr::new(10, 0, 0, 5),
            mask: Ipv4Addr::new(255, 255, 255, 0),
            gateway: Some(Ipv4Addr::new(10, 0, 0, 1)),
            check: false,
        }
    );
    assert_eq!(parsed(&["lan", "set", "dhcp"]).command, Command::LanDhcp { check: false });
    let wide = parsed(&["lan", "set", "address", "172.16.0.9/12"]);
    let Command::LanStatic { mask, .. } = wide.command else { panic!("a static address") };
    assert_eq!(mask, Ipv4Addr::new(255, 240, 0, 0));
}

#[test]
fn a_mistake_in_the_command_line_is_named() {
    assert!(refused(&["lan", "set", "address", "10.0.0.5"]).contains("prefix length"));
    assert!(refused(&["lan", "set", "address", "10.0.0.5/0"]).contains("prefix length"));
    assert!(refused(&["lan", "set", "address", "10.0.0.5/33"]).contains("prefix length"));
    assert!(refused(&["lan", "set", "address", "ten/8"]).contains("prefix length"));
    assert!(refused(&["lan", "set", "address", "10.0.0.5/8", "gateway", "x"]).contains("'x'"));
    assert!(refused(&["lan", "set"]).contains("address ADDRESS/PREFIX or dhcp"));
    assert!(refused(&["lan", "dhcp"]).contains("address ADDRESS/PREFIX or dhcp"));
    assert!(refused(&["sensors", "all"]).contains("unexpected argument 'all'"));
    assert!(refused(&["fans"]).contains("no command named fans"));
    assert!(refused(&["sensors", "--clear"]).contains("--clear is for bmc events"));
    assert!(refused(&["--all"]).contains("unrecognized option"));
}

#[test]
fn prefixes_are_read_from_netmasks() {
    assert_eq!(views::prefix_of(Ipv4Addr::new(255, 255, 255, 0)), Some(24));
    assert_eq!(views::prefix_of(Ipv4Addr::new(255, 255, 255, 255)), Some(32));
    assert_eq!(views::prefix_of(Ipv4Addr::new(0, 0, 0, 0)), Some(0));
    assert_eq!(views::prefix_of(Ipv4Addr::new(255, 0, 255, 0)), None);
}

#[test]
fn a_machine_without_a_bmc_and_a_user_who_may_not_open_it_are_told_so() {
    let sensors = Command::Sensors;
    let missing = open_failure(&io::Error::from(io::ErrorKind::NotFound), &sensors);
    assert_eq!(missing.message, "this machine has no BMC that Dukovo reaches");
    assert_eq!(missing.code, 1);
    let denied = open_failure(&io::Error::from(io::ErrorKind::PermissionDenied), &sensors);
    assert_eq!(denied.message, "the BMC is for an administrator: run elevate bmc sensors");
    let clearing = Command::Events { clear: true, keep: None };
    let denied = open_failure(&io::Error::from(io::ErrorKind::PermissionDenied), &clearing);
    assert!(denied.message.ends_with("elevate bmc events --clear"), "{}", denied.message);
}

#[test]
fn the_summary_says_what_the_bmc_is() {
    let mut bmc = Sim::new();
    let line = json_of(&mut bmc, &Command::Summary);
    json::assert_golden(&line, include_str!("../../tests/json/bmc-summary.json"));
    let text = run(&mut bmc, &Command::Summary).unwrap().text();
    assert_eq!(
        text,
        "Maker      Dell (674)\n\
         Product    0x0100\n\
         Firmware   3.20\n\
         IPMI       2.0\n\
         GUID       00112233-4455-6677-8899-aabbccddeeff\n\
         Functions  sensor device, SDR repository, SEL, FRU inventory\n\
         LAN        10.1.2.3/24 (static), MAC 00:11:22:33:44:55\n\
         Clock      not set (start +00:04:16)\n\
         Watchdog   not available\n"
    );
}

#[test]
fn a_bmc_with_no_lan_and_no_guid_says_none() {
    let mut bmc = Sim::new();
    bmc.channels.clear();
    bmc.guid = None;
    let text = run(&mut bmc, &Command::Summary).unwrap().text();
    assert!(text.contains("GUID       none\n"), "{text}");
    assert!(text.contains("LAN        none\n"), "{text}");
    let line = json_of(&mut bmc, &Command::Summary);
    assert!(line.contains(r#""guid":null"#) && line.contains(r#""lan":null"#), "{line}");
    let error = run(&mut bmc, &Command::Lan).err().unwrap();
    assert_eq!(error.message, "this BMC has no LAN channel");
}

#[test]
fn the_sensors_are_listed_with_their_readings_and_states() {
    let mut bmc = bmc_with_sensors();
    let line = json_of(&mut bmc, &Command::Sensors);
    json::assert_golden(&line, include_str!("../../tests/json/bmc-sensors.json"));
    let text = run(&mut bmc, &Command::Sensors).unwrap().text();
    assert_eq!(
        text,
        "NAME          TYPE          READING  STATE\n\
         Inlet Temp    temperature   30 °C    ok\n\
         PS Status     power supply  -        presence detected, failure detected\n\
         Exhaust Temp  temperature   -        not reachable\n\
         Fan Curve     fan           200 RPM  upper non-critical\n\
         Idle Temp     temperature   -        scanning disabled\n\
         Gone Temp     temperature   -        unavailable\n"
    );
}

#[test]
fn a_bmc_with_no_sensors_says_so() {
    let mut bmc = Sim::new();
    assert_eq!(run(&mut bmc, &Command::Sensors).unwrap().text(), "The BMC has no sensors.\n");
}

fn bmc_with_events() -> Sim {
    let mut bmc = bmc_with_sensors();
    bmc.sel = vec![
        // The inlet crossed its upper critical threshold: raw 120 is 40
        // degrees against 110, which is 35.
        sim::sel_entry(1, 100, 0x01, 4, 0x01, [0x59, 120, 110]),
        sim::sel_entry(2, 1_794_000_000, 0x08, 9, 0x6F, [0x01, 0, 0]),
        sim::sel_entry(3, 1_794_000_100, 0x23, 0, 0xEF, [0xC1, 0x04, 0]),
        sim::sel_entry(4, 1_794_000_200, 0x0C, 0, 0x6F, [0x01, 0, 0]),
    ];
    let mut oem = sim::sel_entry(5, 1_794_000_300, 0, 0, 0, [0; 3]);
    oem[2] = 0xC1;
    bmc.sel.push(oem);
    bmc
}

#[test]
fn the_event_log_is_read_with_the_sensors_names_and_values() {
    let mut bmc = bmc_with_events();
    let line = json_of(&mut bmc, &Command::Events { clear: false, keep: None });
    json::assert_golden(&line, include_str!("../../tests/json/bmc-events.json"));
    assert_eq!(bmc.sel.len(), 5, "reading the log leaves it");
}

#[test]
fn the_text_of_an_event_has_its_time_sensor_and_words() {
    let mut bmc = bmc_with_events();
    bmc.sel.truncate(1);
    let text = run(&mut bmc, &Command::Events { clear: false, keep: None }).unwrap().text();
    assert_eq!(
        text,
        "ID  TIME             SENSOR           EVENT\n\
         1   start +00:01:40  Inlet Temp (#4)  upper critical going high, asserted; \
         reading 40 °C, threshold 35 °C\n"
    );
}

#[test]
fn clearing_prints_the_log_and_empties_it() {
    let mut bmc = bmc_with_events();
    let report = run(&mut bmc, &Command::Events { clear: true, keep: None }).unwrap();
    assert!(bmc.sel.is_empty());
    assert_eq!(bmc.erase_requests, 1);
    let line = report.json().unwrap();
    assert!(line.contains(r#""cleared":true"#), "{line}");
    assert_eq!(line.matches(r#""id":"#).count(), 5);
    assert!(report.text().ends_with("The event log is cleared.\n"));
    let again = run(&mut bmc, &Command::Events { clear: false, keep: None }).unwrap();
    assert_eq!(again.text(), "The event log is empty.\n");
    assert_eq!(again.json().unwrap(), r#"{"format":1,"events":[],"cleared":false}"#);
}

#[test]
fn the_inventory_is_shown_by_area() {
    let mut bmc = Sim::new();
    bmc.fru = crate::ipmi::sim::fru_image();
    let line = json_of(&mut bmc, &Command::Fru);
    json::assert_golden(&line, include_str!("../../tests/json/bmc-fru.json"));
    let text = run(&mut bmc, &Command::Fru).unwrap().text();
    assert_eq!(
        text,
        "Chassis\n  Type           rack-mount chassis\n  Part number    CH-PART-1\n  \
         Serial number  CH-SERIAL\n  Custom         rack 12\n\n\
         Board\n  Manufactured   2022-03-01 10:00\n  Maker          Contoso\n  \
         Product        MB 4000\n  Serial number  123-45\n  Part number    DEAD\n\n\
         Product\n  Maker          Contoso Systems\n  Name           Rack Server 1U\n  \
         Part number    RS-1U\n  Version        v2\n  Serial number  SN-0001\n  \
         Asset tag      ASSET-7\n  FRU file ID    file.fru\n  Custom         extra one\n"
    );
}

#[test]
fn identify_runs_and_says_what_it_did() {
    let mut bmc = Sim::new();
    let line = json_of(&mut bmc, &Command::Identify(Blink::Seconds(30)));
    assert_eq!(line, r#"{"format":1,"mode":"seconds","seconds":30,"until":null}"#);
    let line = json_of(&mut bmc, &Command::Identify(Blink::On));
    assert_eq!(line, r#"{"format":1,"mode":"on","seconds":null,"until":null}"#);
    let off = run(&mut bmc, &Command::Identify(Blink::Off)).unwrap();
    assert_eq!(off.text(), "The identify light is off.\n");
    assert_eq!(bmc.identifies, [vec![30], vec![0, 1], vec![0]]);
    let one = run(&mut bmc, &Command::Identify(Blink::Seconds(1))).unwrap();
    assert_eq!(one.text(), "The identify light is on for 1 second.\n");
    bmc.identify_refused = true;
    let error = run(&mut bmc, &Command::Identify(Blink::Off)).err().unwrap();
    assert!(error.message.contains("invalid command"), "{}", error.message);
}

#[test]
fn the_lan_settings_are_shown_and_changed() {
    let mut bmc = Sim::new();
    let line = json_of(&mut bmc, &Command::Lan);
    json::assert_golden(&line, include_str!("../../tests/json/bmc-lan.json"));
    let text = run(&mut bmc, &Command::Lan).unwrap().text();
    assert_eq!(
        text,
        "Channel  1\nSource   static\nAddress  10.1.2.3\nNetmask  255.255.255.0 (/24)\n\
         Gateway  10.1.2.1\nMAC      00:11:22:33:44:55\nVLAN     291\n"
    );
    let set = Command::LanStatic {
        address: Ipv4Addr::new(192, 168, 7, 9),
        mask: Ipv4Addr::new(255, 255, 0, 0),
        gateway: Some(Ipv4Addr::new(192, 168, 7, 1)),
        check: false,
    };
    let changed = run(&mut bmc, &set).unwrap().text();
    assert!(changed.contains("Address  192.168.7.9\n"), "{changed}");
    assert!(changed.contains("Netmask  255.255.0.0 (/16)\n"), "{changed}");
    let dhcp = run(&mut bmc, &Command::LanDhcp { check: false }).unwrap().text();
    assert!(dhcp.contains("Source   dhcp\n"), "{dhcp}");
}

#[test]
fn a_refusal_of_the_bmc_is_the_commands_failure() {
    let mut bmc = Sim::new();
    bmc.refuse_lan_parameter = Some(4);
    let error = run(&mut bmc, &Command::LanDhcp { check: false }).err().unwrap();
    assert_eq!(error.code, 1);
    assert_eq!(
        error.message,
        "the BMC refused the command: invalid data field in request (0xCC); the old settings are \
         back"
    );
}

/// A BMC the test and a world's ping both reach.
#[derive(Clone)]
struct Shared(Rc<RefCell<Sim>>);

impl Transport for Shared {
    fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
        self.0.borrow_mut().request(netfn, cmd, data)
    }
}

fn dcmi_bmc() -> Sim {
    let mut bmc = Sim::new();
    bmc.dcmi = true;
    bmc
}

#[test]
fn the_new_commands_are_read_with_their_words() {
    assert_eq!(parsed(&["status"]).command, Command::Status);
    assert_eq!(parsed(&["boot"]).command, Command::Boot);
    for (word, device) in [
        ("none", BootDevice::None),
        ("network", BootDevice::Network),
        ("disk", BootDevice::Disk),
        ("setup", BootDevice::Setup),
        ("cd", BootDevice::Cd),
    ] {
        assert_eq!(parsed(&["boot", "next", word]).command, Command::BootNext(device));
    }
    assert_eq!(parsed(&["clock"]).command, Command::Clock);
    assert_eq!(parsed(&["clock", "set"]).command, Command::ClockSet);
    assert_eq!(parsed(&["watchdog", "--json"]).command, Command::Watchdog);
    assert_eq!(parsed(&["reset"]).command, Command::Reset);
    assert_eq!(parsed(&["power"]).command, Command::Power);
    assert_eq!(parsed(&["power", "cap", "350"]).command, Command::PowerCap(Cap::Watts(350)));
    assert_eq!(parsed(&["power", "cap", "65535"]).command, Command::PowerCap(Cap::Watts(65535)));
    assert_eq!(parsed(&["power", "cap", "off"]).command, Command::PowerCap(Cap::Off));
    assert_eq!(parsed(&["asset-tag"]).command, Command::AssetTag(AssetTag::Show));
    assert_eq!(parsed(&["asset-tag", "--none"]).command, Command::AssetTag(AssetTag::Clear));
    assert_eq!(
        parsed(&["asset-tag", "Rack 4, U12"]).command,
        Command::AssetTag(AssetTag::Set("Rack 4, U12".into()))
    );
    let keep = parsed(&["events", "--clear", "--keep", "/tmp/kept.json"]).command;
    assert_eq!(keep, Command::Events { clear: true, keep: Some(PathBuf::from("/tmp/kept.json")) });
    let checked = parsed(&["lan", "set", "dhcp", "--check"]).command;
    assert_eq!(checked, Command::LanDhcp { check: true });
    let checked = parsed(&["lan", "set", "address", "10.0.0.5/24", "--check"]).command;
    assert!(matches!(checked, Command::LanStatic { check: true, .. }));
}

#[test]
fn a_mistake_in_a_new_command_is_named() {
    assert!(refused(&["boot", "next", "floppy"]).contains("none, network, disk, setup or cd"));
    assert!(refused(&["boot", "next"]).contains("none, network, disk, setup or cd"));
    assert!(refused(&["boot", "now"]).contains("none, network, disk, setup or cd"));
    assert!(refused(&["clock", "now"]).contains("nothing or set"));
    assert!(refused(&["power", "cap"]).contains("nothing or cap WATTS|off"));
    assert!(refused(&["power", "cap", "0"]).contains("from 1 to 65535"));
    assert!(refused(&["power", "cap", "65536"]).contains("from 1 to 65535"));
    assert!(refused(&["power", "cap", "lots"]).contains("'lots'"));
    assert!(refused(&["status", "now"]).contains("unexpected argument 'now'"));
    assert!(refused(&["reset", "now"]).contains("unexpected argument 'now'"));
    assert!(refused(&["asset-tag", ""]).contains("1 to 63 printable ASCII"));
    assert!(refused(&["asset-tag", &"x".repeat(64)]).contains("1 to 63 printable ASCII"));
    assert!(refused(&["asset-tag", "tab\there"]).contains("printable ASCII"));
    assert!(refused(&["asset-tag", "A7", "--none"]).contains("--none takes no text"));
    assert!(refused(&["asset-tag", "A", "B"]).contains("unexpected argument 'B'"));
    assert!(refused(&["events", "--keep", "/tmp/x"]).contains("--keep is for bmc events --clear"));
    assert!(refused(&["sensors", "--check"]).contains("--check is for bmc lan set"));
    assert!(refused(&["lan", "--check"]).contains("--check is for bmc lan set"));
    assert!(refused(&["sensors", "--none"]).contains("--none is for bmc asset-tag"));
    assert!(parse(&mut args(&["events", "--clear", "--keep"])).is_err());
}

#[test]
fn the_advice_to_elevate_names_each_command() {
    for (items, word) in [
        (&["status"][..], "status"),
        (&["boot", "next", "cd"], "boot next"),
        (&["clock", "set"], "clock set"),
        (&["power", "cap", "off"], "power cap"),
        (&["asset-tag"], "asset-tag"),
        (&["reset"], "reset"),
        (&["lan", "set", "dhcp", "--check"], "lan set"),
    ] {
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let fail = open_failure(&denied, &parsed(items).command);
        assert!(fail.message.ends_with(&format!("elevate bmc {word}")), "{}", fail.message);
    }
}

#[test]
fn the_summary_gains_the_clock_and_the_watchdog_when_the_bmc_has_them() {
    let mut bmc = Sim::new();
    bmc.sel_time = u32::try_from(NOW - 5).unwrap();
    bmc.watchdog = vec![0x44, 0x01, 0x00, 0x00, 0x2C, 0x01, 0x7D, 0x00];
    let text = run(&mut bmc, &Command::Summary).unwrap().text();
    assert!(text.contains("Clock      5 seconds behind\n"), "{text}");
    assert!(text.ends_with("Watchdog   running, hard reset after 30 s\n"), "{text}");
    let line = json_of(&mut bmc, &Command::Summary);
    assert!(
        line.contains(
            r#""clock":{"bmc":"2026-11-06T21:19:55Z","since_start":null,"machine":"2026-11-06T21:20:00Z","behind_seconds":5}"#
        ),
        "{line}"
    );
    assert!(
        line.ends_with(
            r#""watchdog":{"use":"OS","running":true,"action":"hard reset","timeout":30,"remaining":12,"last_expiry":null}}"#
        ),
        "{line}"
    );
}

#[test]
fn the_chassis_status_is_shown() {
    let mut bmc = Sim::new();
    let line = json_of(&mut bmc, &Command::Status);
    assert_eq!(
        line,
        r#"{"format":1,"power_on":true,"identify":"off","drive_fault":false,"cooling_fault":false,"last_power_event":[]}"#
    );
    assert_eq!(
        run(&mut bmc, &Command::Status).unwrap().text(),
        "Power             on\n\
         Identify light    off\n\
         Drives            ok\n\
         Cooling           ok\n\
         Last power event  none told\n"
    );
    bmc.chassis_status = Some(vec![0x00, 0b0_1001, 0b0001_1100]);
    let report = run(&mut bmc, &Command::Status).unwrap();
    assert_eq!(
        report.text(),
        "Power             off\n\
         Identify light    not told\n\
         Drives            fault\n\
         Cooling           fault\n\
         Last power event  AC failed, power fault\n"
    );
    let line = report.json().unwrap();
    assert!(line.contains(r#""identify":null"#), "{line}");
    assert!(line.ends_with(r#""last_power_event":["AC failed","power fault"]}"#), "{line}");
    bmc.chassis_status = None;
    let error = run(&mut bmc, &Command::Status).err().unwrap();
    assert!(error.message.contains("invalid command"), "{}", error.message);
}

#[test]
fn the_boot_flags_are_shown_and_the_next_start_is_set() {
    let mut bmc = Sim::new();
    let line = json_of(&mut bmc, &Command::Boot);
    assert_eq!(line, r#"{"format":1,"next":"none","efi":false,"persistent":false}"#);
    let set = run(&mut bmc, &Command::BootNext(BootDevice::Setup)).unwrap();
    assert_eq!(
        set.json().unwrap(),
        r#"{"format":1,"next":"setup","efi":false,"persistent":false}"#
    );
    assert_eq!(
        set.text(),
        "Next start     the firmware's setup\n\
         Applies to     the next start only\n\
         Firmware mode  legacy BIOS\n"
    );
    assert_eq!(bmc.boot[&5], [0x80, 0b0001_1000, 0, 0, 0]);
    assert_eq!(bmc.boot[&3], [0x08]);
    let undone = json_of(&mut bmc, &Command::BootNext(BootDevice::None));
    assert_eq!(undone, r#"{"format":1,"next":"none","efi":false,"persistent":false}"#);
}

#[test]
fn flags_that_are_not_valid_ask_for_nothing() {
    let mut bmc = Sim::new();
    bmc.boot.insert(5, vec![0x40, 0b0000_1000, 0, 0, 0]);
    let line = json_of(&mut bmc, &Command::Boot);
    assert_eq!(line, r#"{"format":1,"next":"none","efi":false,"persistent":true}"#);
    bmc.boot.insert(5, vec![0xE0, 0b0000_1000, 0, 0, 0]);
    let report = run(&mut bmc, &Command::Boot).unwrap();
    assert!(report.json().unwrap().contains(r#""next":"disk","efi":true,"persistent":true"#));
    assert!(report.text().contains("Applies to     every start\n"), "{}", report.text());
    bmc.boot.remove(&5);
    let error = run(&mut bmc, &Command::Boot).err().unwrap();
    assert_eq!(error.message, "this BMC keeps no boot flags");
}

#[test]
fn the_bmc_clock_is_compared_with_this_machines_and_set_from_it() {
    let mut bmc = Sim::new();
    bmc.sel_time = u32::try_from(NOW - 5).unwrap();
    let report = run(&mut bmc, &Command::Clock).unwrap();
    assert_eq!(
        report.json().unwrap(),
        r#"{"format":1,"bmc":"2026-11-06T21:19:55Z","since_start":null,"machine":"2026-11-06T21:20:00Z","behind_seconds":5}"#
    );
    assert!(report.text().ends_with("Difference    5 seconds behind\n"), "{}", report.text());
    bmc.sel_time = u32::try_from(NOW + 1).unwrap();
    let text = run(&mut bmc, &Command::Clock).unwrap().text();
    assert!(text.ends_with("1 second ahead\n"), "{text}");
    let set = run(&mut bmc, &Command::ClockSet).unwrap();
    assert_eq!(bmc.sel_time_sets, [u32::try_from(NOW).unwrap()]);
    assert!(set.json().unwrap().ends_with(r#""behind_seconds":0}"#), "{}", set.json().unwrap());
    assert!(set.text().ends_with("Difference    none\n"), "{}", set.text());
}

#[test]
fn a_bmc_whose_clock_was_not_set_says_the_time_since_it_started() {
    let mut bmc = Sim::new();
    let report = run(&mut bmc, &Command::Clock).unwrap();
    assert_eq!(
        report.json().unwrap(),
        r#"{"format":1,"bmc":null,"since_start":256,"machine":"2026-11-06T21:20:00Z","behind_seconds":null}"#
    );
    assert!(report.text().starts_with("BMC           start +00:04:16\n"), "{}", report.text());
    assert!(report.text().ends_with("the BMC's clock is not set\n"));
}

#[test]
fn a_clock_the_bmc_refuses_is_the_commands_failure() {
    let mut bmc = Sim::new();
    bmc.sel_time_refused = true;
    let error = run(&mut bmc, &Command::ClockSet).err().unwrap();
    assert!(error.message.contains("parameter out of range"), "{}", error.message);
    let mut early = world("early");
    early.clock = Box::new(|| -1);
    let error = super::run(&mut Sim::new(), &Command::ClockSet, &mut early).err().unwrap();
    assert!(error.message.contains("outside what the BMC can hold"), "{}", error.message);
}

#[test]
fn the_watchdog_is_shown_or_the_lack_of_one_is_said() {
    let mut bmc = Sim::new();
    let error = run(&mut bmc, &Command::Watchdog).err().unwrap();
    assert_eq!(error.message, "this BMC has no watchdog timer");
    bmc.watchdog = vec![0x04, 0x03, 0x00, 0b11_0000, 0x10, 0x27, 0x00, 0x00];
    let report = run(&mut bmc, &Command::Watchdog).unwrap();
    assert_eq!(
        report.json().unwrap(),
        r#"{"format":1,"use":"OS","running":false,"action":"power cycle","timeout":1000,"remaining":0,"last_expiry":"the OS's watchdog, an OEM timer"}"#
    );
    assert_eq!(
        report.text(),
        "Used by      OS\n\
         State        stopped\n\
         Action       power cycle\n\
         Timeout      1000 s\n\
         Remaining    0 s\n\
         Last expiry  the OS's watchdog, an OEM timer\n"
    );
}

#[test]
fn a_reset_waits_for_the_bmc_to_answer_again() {
    let mut bmc = Sim::new();
    bmc.down_for = 3;
    let mut machine = world("reset");
    let lines = said(&mut machine);
    let report = super::run(&mut bmc, &Command::Reset, &mut machine).unwrap();
    assert_eq!(bmc.resets, 1);
    assert_eq!(report.json().unwrap(), r#"{"format":1,"answered_after_seconds":0}"#);
    assert_eq!(report.text(), "The BMC answered again after 0 seconds.\n");
    assert_eq!(report.exit_code(), 0);
    assert!(lines.borrow()[0].starts_with("The BMC is resetting."), "{:?}", lines.borrow());
}

#[test]
fn a_bmc_that_resets_before_it_answers_is_waited_for_as_well() {
    let mut bmc = Sim::new();
    bmc.reset_silent = true;
    bmc.down_for = 2;
    let mut machine = world("silent");
    let lines = said(&mut machine);
    let report = super::run(&mut bmc, &Command::Reset, &mut machine).unwrap();
    assert_eq!(report.exit_code(), 0);
    assert!(lines.borrow()[0].starts_with("The BMC reset before it answered."));
}

#[test]
fn a_bmc_that_does_not_answer_in_time_is_said_not_to_have() {
    let mut bmc = Sim::new();
    bmc.down_for = usize::MAX / 2;
    let report = run(&mut bmc, &Command::Reset).unwrap();
    assert_eq!(report.json().unwrap(), r#"{"format":1,"answered_after_seconds":null}"#);
    assert_eq!(report.text(), "The BMC did not answer again in the time waited.\n");
    assert_eq!(report.exit_code(), 1);
    bmc.unanswered = 0;
    bmc.reset_refused = true;
    let error = run(&mut bmc, &Command::Reset).err().unwrap();
    assert!(error.message.contains("invalid command"), "{}", error.message);
}

#[test]
fn a_bmc_without_dcmi_has_no_power_to_show_or_cap() {
    let mut bmc = Sim::new();
    let report = run(&mut bmc, &Command::Power).unwrap();
    assert_eq!(report.json().unwrap(), r#"{"format":1,"dcmi":false,"reading":null,"cap":null}"#);
    assert_eq!(report.text(), "This BMC has no DCMI power management.\n");
    let error = run(&mut bmc, &Command::PowerCap(Cap::Watts(300))).err().unwrap();
    assert_eq!(error.message, "this BMC has no DCMI power management");
    let mut bmc = dcmi_bmc();
    bmc.power_management = false;
    assert!(json_of(&mut bmc, &Command::Power).contains(r#""dcmi":false"#));
    assert!(bmc.power_limit.is_none());
}

#[test]
fn the_power_reading_and_the_cap_are_shown() {
    let mut bmc = dcmi_bmc();
    let report = run(&mut bmc, &Command::Power).unwrap();
    assert_eq!(
        report.json().unwrap(),
        r#"{"format":1,"dcmi":true,"reading":{"watts":312,"minimum":288,"maximum":388,"average":319,"period_seconds":86400,"active":true},"cap":{"watts":null,"active":false,"correction_ms":null,"action":null}}"#
    );
    assert_eq!(
        report.text(),
        "Power now  312 W\n\
         Lowest     288 W\n\
         Highest    388 W\n\
         Average    319 W over 86400 seconds\n\
         Cap        none\n"
    );
    bmc.measuring = false;
    bmc.power_limit = Some((0x01, 350, 6000, 30));
    let report = run(&mut bmc, &Command::Power).unwrap();
    assert!(report.text().starts_with("Power now  312 W (not measured)\n"), "{}", report.text());
    assert!(
        report.text().ends_with("Cap        350 W; over it for 6000 ms the BMC does: power off\n"),
        "{}",
        report.text()
    );
    assert!(report.json().unwrap().ends_with(
        r#""cap":{"watts":350,"active":true,"correction_ms":6000,"action":"power off"}}"#
    ));
}

#[test]
fn a_cap_is_set_and_activated_and_a_limit_the_bmc_has_keeps_its_action() {
    let mut bmc = dcmi_bmc();
    let report = run(&mut bmc, &Command::PowerCap(Cap::Watts(350))).unwrap();
    assert_eq!(bmc.power_limit, Some((0x11, 350, 1000, 1)));
    assert_eq!(bmc.activations, [true]);
    assert!(
        report
            .json()
            .unwrap()
            .ends_with(r#""cap":{"watts":350,"active":true,"correction_ms":1000,"action":"log"}}"#)
    );
    bmc.power_limit = Some((0x01, 300, 6000, 30));
    run(&mut bmc, &Command::PowerCap(Cap::Watts(320))).unwrap();
    assert_eq!(bmc.power_limit, Some((0x01, 320, 6000, 30)));
    run(&mut bmc, &Command::PowerCap(Cap::Off)).unwrap();
    assert_eq!(bmc.activations, [true, true, false]);
}

#[test]
fn a_cap_the_bmc_refuses_is_the_commands_failure() {
    let mut bmc = dcmi_bmc();
    bmc.power_limit_refused = Some(0xC9);
    let error = run(&mut bmc, &Command::PowerCap(Cap::Watts(5))).err().unwrap();
    assert_eq!(error.message, "the BMC refused the command: parameter out of range (0xC9)");
    assert!(bmc.activations.is_empty(), "a limit that was refused is not activated");
}

#[test]
fn the_asset_tag_is_shown_set_and_cleared() {
    let mut bmc = dcmi_bmc();
    let report = run(&mut bmc, &Command::AssetTag(AssetTag::Show)).unwrap();
    assert_eq!(report.json().unwrap(), r#"{"format":1,"asset_tag":null}"#);
    assert_eq!(report.text(), "The asset tag is not set.\n");
    let tag = "Rack 4, U12, in the room next to the lift";
    let report = run(&mut bmc, &Command::AssetTag(AssetTag::Set(tag.into()))).unwrap();
    assert_eq!(bmc.asset_tag, tag.as_bytes());
    assert_eq!(report.text(), format!("Asset tag  {tag}\n"));
    assert_eq!(report.json().unwrap(), format!(r#"{{"format":1,"asset_tag":"{tag}"}}"#));
    let cleared = run(&mut bmc, &Command::AssetTag(AssetTag::Clear)).unwrap();
    assert_eq!(cleared.json().unwrap(), r#"{"format":1,"asset_tag":null}"#);
    assert!(bmc.asset_tag.is_empty());
}

#[test]
fn a_bmc_without_dcmi_has_no_asset_tag() {
    let mut bmc = Sim::new();
    for what in [AssetTag::Show, AssetTag::Set("A7".into()), AssetTag::Clear] {
        let error = run(&mut bmc, &Command::AssetTag(what)).err().unwrap();
        assert_eq!(error.message, "this BMC has no DCMI, so no asset tag");
    }
}

#[test]
fn clearing_with_keep_writes_the_log_first_and_for_the_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("keep");
    let file = dir.join("state/events.json");
    let mut bmc = bmc_with_events();
    let command = Command::Events { clear: true, keep: Some(file.clone()) };
    let report = run(&mut bmc, &command).unwrap();
    assert!(bmc.sel.is_empty());
    assert!(report.json().unwrap().contains(r#""cleared":true"#));
    let kept = fs::read_to_string(&file).unwrap();
    assert!(kept.starts_with(r#"{"format":1,"events":["#) && kept.ends_with("\n"), "{kept}");
    assert_eq!(kept.matches('\n').count(), 1);
    assert_eq!(kept.matches(r#""id":"#).count(), 5);
    assert!(kept.contains(r#""cleared":false"#), "{kept}");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!dir.join("state/events.json.partial").exists());
}

#[test]
fn a_copy_replaces_an_older_one_whatever_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("keep-again");
    let file = dir.join("events.json");
    fs::write(&file, "older").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let mut bmc = bmc_with_events();
    run(&mut bmc, &Command::Events { clear: true, keep: Some(file.clone()) }).unwrap();
    assert!(fs::read_to_string(&file).unwrap().starts_with(r#"{"format":1"#));
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_log_whose_copy_cannot_be_kept_is_not_cleared() {
    let dir = folder("keep-fails");
    fs::write(dir.join("in-the-way"), "a file").unwrap();
    let mut bmc = bmc_with_events();
    let file = dir.join("in-the-way/events.json");
    let command = Command::Events { clear: true, keep: Some(file) };
    let error = run(&mut bmc, &command).err().unwrap();
    assert!(
        error.message.starts_with("cannot keep a copy of the event log in "),
        "{}",
        error.message
    );
    assert!(error.message.ends_with("; the log is not cleared"), "{}", error.message);
    assert_eq!(bmc.sel.len(), 5);
    assert_eq!(bmc.erase_requests, 0);
}

#[test]
fn a_blink_of_more_than_255_seconds_is_forced_on_and_its_end_is_written() {
    use std::os::unix::fs::PermissionsExt;
    let mut bmc = Sim::new();
    let mut machine = world("long-blink");
    let until = machine.identify_until.clone();
    let report =
        super::run(&mut bmc, &Command::Identify(Blink::Seconds(300)), &mut machine).unwrap();
    assert_eq!(bmc.identifies, [vec![0, 1]]);
    assert_eq!(fs::read_to_string(&until).unwrap(), "2026-11-06T21:25:00Z\n");
    assert_eq!(fs::metadata(&until).unwrap().permissions().mode() & 0o777, 0o644);
    assert_eq!(
        report.json().unwrap(),
        r#"{"format":1,"mode":"seconds","seconds":300,"until":"2026-11-06T21:25:00Z"}"#
    );
    assert!(report.text().starts_with("The identify light is on for 300 seconds, until "));
    // 255 is the most the BMC counts itself.
    super::run(&mut bmc, &Command::Identify(Blink::Seconds(255)), &mut machine).unwrap();
    assert_eq!(bmc.identifies.last(), Some(&vec![255]));
    assert!(!until.exists(), "a blink the BMC counts takes the older end away");
}

#[test]
fn turning_the_light_on_or_off_takes_the_end_of_a_long_blink_away() {
    let mut bmc = Sim::new();
    let mut machine = world("on-off");
    let until = machine.identify_until.clone();
    for what in [Blink::On, Blink::Off, Blink::Seconds(30)] {
        super::run(&mut bmc, &Command::Identify(Blink::Seconds(3600)), &mut machine).unwrap();
        assert!(until.exists());
        super::run(&mut bmc, &Command::Identify(what), &mut machine).unwrap();
        assert!(!until.exists(), "{what:?}");
    }
    // None to take away is no failure.
    super::run(&mut bmc, &Command::Identify(Blink::Off), &mut machine).unwrap();
}

#[test]
fn a_long_blink_the_bmc_refuses_leaves_no_end_behind() {
    let mut bmc = Sim::new();
    bmc.identify_refused = true;
    let mut machine = world("refused-blink");
    let until = machine.identify_until.clone();
    let error =
        super::run(&mut bmc, &Command::Identify(Blink::Seconds(600)), &mut machine).err().unwrap();
    assert!(error.message.contains("invalid command"), "{}", error.message);
    assert!(!until.exists());
}

#[test]
fn a_long_blink_whose_end_cannot_be_written_is_not_started() {
    let dir = folder("no-end");
    fs::write(dir.join("in-the-way"), "a file").unwrap();
    let mut bmc = Sim::new();
    let mut machine = world("no-end-world");
    machine.identify_until = dir.join("in-the-way/identify-until");
    let error =
        super::run(&mut bmc, &Command::Identify(Blink::Seconds(600)), &mut machine).err().unwrap();
    assert!(
        error.message.starts_with("cannot write the end of the blink to "),
        "{}",
        error.message
    );
    assert!(bmc.identifies.is_empty());
}

#[test]
fn an_address_that_answers_is_kept() {
    let mut bmc = Sim::new();
    let mut machine = world("check-answers");
    let lines = said(&mut machine);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = asked.clone();
    machine.ping = Box::new(move |address| {
        log.borrow_mut().push(address);
        log.borrow().len() >= 3
    });
    machine.check_wait = Duration::from_secs(30);
    let command = Command::LanStatic {
        address: Ipv4Addr::new(192, 168, 7, 9),
        mask: Ipv4Addr::new(255, 255, 0, 0),
        gateway: Some(Ipv4Addr::new(192, 168, 7, 1)),
        check: true,
    };
    let report = super::run(&mut bmc, &command, &mut machine).unwrap();
    assert_eq!(*asked.borrow(), [Ipv4Addr::new(192, 168, 7, 9); 3]);
    assert_eq!(report.exit_code(), 0);
    let line = report.json().unwrap();
    assert!(line.contains(r#""address":"192.168.7.9""#), "{line}");
    assert!(line.ends_with(r#""checked":true,"kept":true}"#), "{line}");
    assert!(
        report.text().ends_with("The new address answered and is kept.\n"),
        "{}",
        report.text()
    );
    let lines = lines.borrow();
    assert!(lines[0].starts_with("Checking that 192.168.7.9 answers a ping"), "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some("192.168.7.9 answers."));
}

#[test]
fn an_address_that_does_not_answer_is_taken_back() {
    let mut bmc = Sim::new();
    let mut machine = world("check-silent");
    let lines = said(&mut machine);
    let command = Command::LanStatic {
        address: Ipv4Addr::new(192, 168, 7, 9),
        mask: Ipv4Addr::new(255, 255, 0, 0),
        gateway: None,
        check: true,
    };
    let report = super::run(&mut bmc, &command, &mut machine).unwrap();
    assert_eq!(report.exit_code(), 1);
    let line = report.json().unwrap();
    assert!(line.contains(r#""address":"10.1.2.3""#), "{line}");
    assert!(line.ends_with(r#""checked":false,"kept":false}"#), "{line}");
    assert!(
        report.text().ends_with("did not answer: the old settings are back.\n"),
        "{}",
        report.text()
    );
    let lines = lines.borrow();
    assert!(lines[lines.len() - 3].starts_with("No answer from 192.168.7.9 in "), "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some("The old settings are back."));
}

#[test]
fn a_dhcp_address_is_read_from_the_bmc_and_pinged() {
    let mut bmc = Sim::new();
    // The address the BMC holds when the check reads it.
    bmc.lan.insert(3, vec![10, 9, 8, 7]);
    let mut machine = world("check-dhcp");
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = asked.clone();
    machine.ping = Box::new(move |address| {
        log.borrow_mut().push(address);
        true
    });
    let report = super::run(&mut bmc, &Command::LanDhcp { check: true }, &mut machine).unwrap();
    assert_eq!(*asked.borrow(), [Ipv4Addr::new(10, 9, 8, 7)]);
    assert!(report.json().unwrap().ends_with(r#""checked":true,"kept":true}"#));
    assert!(report.text().contains("Source   dhcp\n"), "{}", report.text());
}

#[test]
fn a_bmc_that_never_gets_an_address_is_taken_back_without_a_ping() {
    let mut bmc = Sim::new();
    bmc.lan.insert(3, vec![0, 0, 0, 0]);
    let mut machine = world("check-no-address");
    machine.ping = Box::new(|_| panic!("there is no address to ping"));
    let lines = said(&mut machine);
    let report = super::run(&mut bmc, &Command::LanDhcp { check: true }, &mut machine).unwrap();
    assert_eq!(report.exit_code(), 1);
    assert!(lines.borrow()[0].starts_with("Waiting up to "), "{:?}", lines.borrow());
    assert!(
        lines.borrow().iter().any(|line| line.starts_with("No answer from the BMC in ")),
        "{:?}",
        lines.borrow()
    );
    assert_eq!(bmc.lan[&4], [0x01]);
}

#[test]
fn a_change_without_a_check_is_not_pinged() {
    let mut bmc = Sim::new();
    let mut machine = world("no-check");
    machine.ping = Box::new(|_| panic!("no check was asked for"));
    let report = super::run(&mut bmc, &Command::LanDhcp { check: false }, &mut machine).unwrap();
    assert!(report.json().unwrap().ends_with(r#""checked":null,"kept":true}"#));
    assert_eq!(report.exit_code(), 0);
    assert!(!report.text().contains("answer"), "{}", report.text());
}

#[test]
fn old_settings_that_cannot_be_put_back_are_said_with_the_address() {
    let bmc = Shared(Rc::new(RefCell::new(Sim::new())));
    let mut machine = world("check-restore-fails");
    // The BMC refuses the source once the check has begun.
    let sim = bmc.0.clone();
    machine.ping = Box::new(move |_| {
        sim.borrow_mut().refuse_lan_parameter = Some(4);
        false
    });
    let command = Command::LanDhcp { check: true };
    let error = super::run(&mut bmc.clone(), &command, &mut machine).err().unwrap();
    assert!(
        error
            .message
            .starts_with("10.1.2.3 did not answer, and the old settings could not be put back "),
        "{}",
        error.message
    );
    assert!(error.message.contains("invalid data field in request"), "{}", error.message);
}

/// A Dell's BMC with `root` on its maker's password and `ops`, off.
fn accounts_bmc() -> Sim {
    let mut bmc = Sim::new();
    bmc.add_user(2, "root", 4, Some(true), b"calvin");
    bmc.add_user(3, "ops", 3, Some(false), b"ops-pass");
    bmc
}

#[test]
fn the_users_commands_are_read_with_their_names_and_levels() {
    let command = |items: &[&str]| parsed(items).command;
    assert_eq!(command(&["users"]), Command::Users);
    assert_eq!(
        command(&["users", "add", "lab-ops", "--may", "operate"]),
        Command::UserAdd { name: "lab-ops".into(), may: Privilege::Operate }
    );
    assert_eq!(
        command(&["users", "add", "--may", "look", "lab-ops"]),
        Command::UserAdd { name: "lab-ops".into(), may: Privilege::Look }
    );
    assert_eq!(
        command(&["users", "password", "root"]),
        Command::UserPassword { name: "root".into() }
    );
    assert_eq!(command(&["users", "on", "ops"]), Command::UserOn { name: "ops".into() });
    assert_eq!(command(&["users", "off", "ops"]), Command::UserOff { name: "ops".into() });
    assert_eq!(
        command(&["users", "may", "ops", "administer"]),
        Command::UserMay { name: "ops".into(), may: Privilege::Administer }
    );
    for (items, words) in [
        (&["users", "add", "lab-ops"][..], "needs --may"),
        (&["users", "add", "lab-ops", "--may", "root"], "administer, operate or look"),
        (&["users", "may", "ops", "none"], "administer, operate or look"),
        (&["users", "on", "seventeen-letters"], "1 to 16"),
        (&["users", "on", "lab ops"], "with no space"),
        (&["users", "--may", "look"], "--may is for bmc users add"),
        (&["users", "password"], "bmc users takes"),
        (&["users", "password", "root", "hunter2"], "bmc users takes"),
        (&["users", "remove", "ops"], "bmc users takes"),
    ] {
        let error = parse(&mut args(items)).unwrap_err();
        assert!(error.message.contains(words), "{items:?}: {}", error.message);
    }
}

#[test]
fn the_accounts_say_who_may_do_what_and_whether_the_maker_s_password_is_still_there() {
    let mut bmc = accounts_bmc();
    let report = run(&mut bmc, &Command::Users).unwrap();
    json::assert_golden(&report.json().unwrap(), include_str!("../../tests/json/bmc-users.json"));
    assert_eq!(
        report.text(),
        "ID  NAME  MAY         STATE\n\
         2   root  administer  on\n\
         3   ops   operate     off\n\
         root still has the maker's password: anyone who reaches the BMC can sign in with it. \
         Change it with: elevate bmc users password root\n"
    );
    // The test changed nothing.
    assert_eq!(bmc.users[&2].password, b"calvin");
    // Another password, and another maker, are not the maker's.
    bmc.users.get_mut(&2).unwrap().password = b"changed".to_vec();
    assert!(json_of(&mut bmc, &Command::Users).contains(
        r#""name":"root","privilege":"administer","enabled":true,"factory_password":false"#
    ));
    bmc.device_id[6] = 0x7C;
    assert!(json_of(&mut bmc, &Command::Users).contains(r#""factory_password":null"#));
}

#[test]
fn an_account_is_added_with_the_password_it_was_given_and_listed() {
    let mut bmc = accounts_bmc();
    let command = Command::UserAdd { name: "lab-ops".into(), may: Privilege::Operate };
    let line = json_of(&mut bmc, &command);
    assert!(line.contains(r#"{"id":4,"name":"lab-ops","privilege":"operate","enabled":true,"factory_password":null}"#), "{line}");
    assert_eq!(bmc.users[&4].password, b"lab-bmc-pass-1");
    // The password is in no word of the answer.
    assert!(!line.contains("lab-bmc-pass"));
}

#[test]
fn a_password_the_bmc_cannot_keep_is_refused_before_anything_is_sent() {
    let mut bmc = accounts_bmc();
    for given in [&b"twenty-one bytes long"[..], b"", b"caf\xc3\xa9", b"two\nlines"] {
        let mut world = world("password");
        let password = given.to_vec();
        world.password = Box::new(move |_| Ok(password.clone()));
        for command in [
            Command::UserAdd { name: "lab".into(), may: Privilege::Look },
            Command::UserPassword { name: "root".into() },
        ] {
            let error = super::run(&mut bmc, &command, &mut world).err().unwrap();
            assert!(error.message.contains("1 to 20"), "{}", error.message);
        }
    }
    assert!(bmc.password_requests.iter().all(|(_, request)| request[0] == 0b11), "only tests");
    assert_eq!(bmc.users.len(), 2);
}

#[test]
fn an_account_s_password_is_changed_and_it_is_turned_on_off_and_given_a_level() {
    let mut bmc = accounts_bmc();
    run(&mut bmc, &Command::UserPassword { name: "root".into() }).unwrap();
    assert_eq!(bmc.users[&2].password, b"lab-bmc-pass-1");
    run(&mut bmc, &Command::UserOn { name: "ops".into() }).unwrap();
    assert_eq!(bmc.users[&3].enabled, Some(true));
    run(&mut bmc, &Command::UserOff { name: "ops".into() }).unwrap();
    assert_eq!(bmc.users[&3].enabled, Some(false));
    run(&mut bmc, &Command::UserMay { name: "ops".into(), may: Privilege::Look }).unwrap();
    assert_eq!(bmc.users[&3].level, 2);
    let error = run(&mut bmc, &Command::UserOn { name: "nobody".into() }).err().unwrap();
    assert_eq!(error.message, "the BMC has no account named nobody");
}

/// A static address on another network, with no check of it.
fn moved(check: bool) -> Command {
    Command::LanStatic {
        address: Ipv4Addr::new(192, 168, 7, 9),
        mask: Ipv4Addr::new(255, 255, 0, 0),
        gateway: Some(Ipv4Addr::new(192, 168, 7, 1)),
        check,
    }
}

#[test]
fn a_value_the_bmc_refuses_half_way_puts_the_old_settings_back() {
    for parameter in [6, 12] {
        let mut bmc = Sim::new();
        let old = ipmi::read_lan(&mut bmc, 1).unwrap();
        bmc.refuse_lan_parameter = Some(parameter);
        let mut machine = world("half-way");
        let error = super::run(&mut bmc, &moved(false), &mut machine).err().unwrap();
        assert!(error.message.ends_with("; the old settings are back"), "{}", error.message);
        assert_eq!(ipmi::read_lan(&mut bmc, 1).unwrap(), old, "parameter {parameter}");
    }
}

/// A BMC that stops answering writes after `writes` of them.
struct Failing {
    bmc: Sim,
    writes: usize,
}

impl Transport for Failing {
    fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
        // Set LAN Configuration Parameters.
        if (netfn, cmd) == (0x0C, 0x01) {
            if self.writes == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the BMC did not answer"));
            }
            self.writes -= 1;
        }
        self.bmc.request(netfn, cmd, data)
    }
}

#[test]
fn old_settings_that_cannot_be_put_back_are_told_with_what_the_bmc_has() {
    // "Set in progress", the source and the address are taken.
    let mut bmc = Failing { bmc: Sim::new(), writes: 3 };
    let mut machine = world("stays");
    let error = super::run(&mut bmc, &moved(false), &mut machine).err().unwrap();
    assert!(error.message.contains("could not be put back"), "{}", error.message);
    assert!(
        error.message.ends_with(
            "the BMC now has a static address 192.168.7.9, netmask 255.255.255.0, gateway \
             10.1.2.1"
        ),
        "{}",
        error.message
    );
}

#[test]
fn a_signal_during_a_change_or_its_check_puts_the_old_settings_back() {
    for (check, after) in [(false, 0), (true, 0), (true, 2)] {
        let mut bmc = Sim::new();
        let old = ipmi::read_lan(&mut bmc, 1).unwrap();
        let mut machine = world("stopped");
        machine.check_wait = Duration::from_secs(30);
        // The signal comes after `after` looks at it.
        let looks = Cell::new(0);
        machine.stopped = Box::new(move || looks.replace(looks.get() + 1) >= after);
        let error = super::run(&mut bmc, &moved(check), &mut machine).err().unwrap();
        assert_eq!(error.message, "stopped; the old settings are back", "{check} {after}");
        assert_eq!(ipmi::read_lan(&mut bmc, 1).unwrap(), old);
    }
}

#[test]
fn an_address_another_machine_answers_is_refused_before_the_change() {
    for check in [false, true] {
        let mut bmc = Sim::new();
        let mut machine = world("taken");
        machine.ping = Box::new(|_| true);
        let error = super::run(&mut bmc, &moved(check), &mut machine).err().unwrap();
        assert!(error.message.contains("192.168.7.9 already answers"), "{}", error.message);
        assert!(bmc.lan_sets.is_empty());
    }
    // The BMC's own address answers, and may be given to it again.
    let mut bmc = Sim::new();
    let mut machine = world("own");
    machine.ping = Box::new(|_| true);
    let own = Command::LanStatic {
        address: Ipv4Addr::new(10, 1, 2, 3),
        mask: Ipv4Addr::new(255, 255, 255, 0),
        gateway: Some(Ipv4Addr::new(10, 1, 2, 1)),
        check: true,
    };
    assert!(super::run(&mut bmc, &own, &mut machine).is_ok());
}

/// A BMC that logs an entry after `events --clear` has read its log.
struct Logs {
    bmc: Sim,
    infos: usize,
}

impl Transport for Logs {
    fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
        // The third Get SEL Info is the one before the erase: one comes
        // before the log is read and one is the read's own.
        if (netfn, cmd) == (0x0A, 0x40) {
            self.infos += 1;
            if self.infos == 3 {
                self.bmc.sel.push(sim::sel_entry(2, 200, 0x01, 4, 0x01, [0x59, 0x5A, 0x55]));
                self.bmc.sel_added += 1;
            }
        }
        self.bmc.request(netfn, cmd, data)
    }
}

#[test]
fn an_entry_logged_while_the_log_is_read_is_in_the_copy_before_the_erase() {
    let mut bmc = Sim::new();
    bmc.sel = vec![sim::sel_entry(1, 100, 0x01, 4, 0x01, [0x59, 0x5A, 0x55])];
    let mut link = Logs { bmc, infos: 0 };
    let file = folder("kept").join("events.json");
    let command = Command::Events { clear: true, keep: Some(file.clone()) };
    let report = run(&mut link, &command).unwrap();
    let Report::Events(list) = report else { panic!("the events") };
    assert_eq!(list.events.len(), 2);
    let copy: serde_json::Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(copy["events"].as_array().unwrap().len(), 2);
    assert!(link.bmc.sel.is_empty());
}
