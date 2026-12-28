// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `doctor` with computers that are not there.

use std::io::ErrorKind;

use super::checks::{self, Manager};
use super::computer::fake::Fake;
use super::*;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::Form;

const GB: u64 = 1_000_000_000;

fn plain() -> Say {
    Say::new(Form::Quiet, false)
}

/// An Ubuntu with Rust and no QEMU, whose person may not use KVM.
fn ubuntu() -> Fake {
    let mut fake = Fake::new(System::Linux)
        .file("/etc/os-release", "NAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\nID=ubuntu\n")
        .file("/proc/meminfo", "MemTotal:       16000000 kB\n")
        .program("rustup --version", "rustup 1.29.0 (28d1352db 2026-09-01)\n")
        .program(
            "rustup toolchain list",
            "stable-x86_64-unknown-linux-gnu (default)\n\
             nightly-2026-10-15-x86_64-unknown-linux-gnu\n",
        );
    fake.kvm = Err(ErrorKind::PermissionDenied);
    fake
}

fn numbers(texts: &[&str]) -> Vec<Number> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

fn found() -> Found {
    Found {
        number: "1.1".into(),
        sdk: Sdk::Here {
            folder: "~/.local/share/dukovo/sdk/1.1".into(),
            rust: "nightly-2026-10-15".into(),
        },
        offered: Some(numbers(&["1.0", "1.1", "1.2-beta.1"])),
        free: Some(212 * GB),
        sdk_bytes: GB + GB / 10,
        machine_bytes: 2 * GB + 4 * GB / 10,
        key: Some(DeveloperKey { shown: "RWS4 kT9e 2Fqa".into(), copied: None }),
        ending: Vec::new(),
        app: Some(App {
            folder: "~/notes".into(),
            asks: Ok(vec!["network.outbound".into()]),
            has_c: false,
        }),
    }
}

fn whole(computer: &dyn Computer, found: &Found) -> String {
    report(plain(), computer, found, &sections(computer, found))
}

/// The row called `name`.
fn row(computer: &dyn Computer, found: &Found, name: &str) -> Row {
    let rows = sections(computer, found).into_iter().flat_map(|section| section.rows);
    rows.into_iter().find(|row| row.name == name).unwrap()
}

fn shown(row: &Row) -> &str {
    &row.fix.as_ref().unwrap().shown
}

#[test]
fn ubuntu_without_qemu_is_told_what_to_type() {
    assert_eq!(
        whole(&ubuntu(), &found()),
        "This computer  Ubuntu 26.04, 8 processors, 15 GB of memory

  good     Rust              rustup 1.29, nightly-2026-10-15 beside your own
  good     SDK 1.1           newest. 1.2-beta.1 is there to try
  missing  QEMU              needed by `dukovo run`
                             sudo apt install qemu-system-x86 ovmf
  slow     Speed-up (KVM)    you may not use /dev/kvm
                             sudo usermod -aG kvm alex, then sign in again
  good     Room              212 GB free. The SDK uses 1.1 GB,
                             the test machine 2.4 GB
  not used C compiler        only for C code inside an app

Your key
  no copy  RWS4 kT9e 2Fqa    signs what you publish. Without it nobody
                             gets your updates.
                             dukovo key copy FILE

~/notes
  good     bundle.toml       asks for network.outbound

3 things to do. `dukovo doctor --fix` does them one by one and asks."
    );
}

#[test]
fn with_nothing_wrong_the_report_is_three_lines() {
    let mut fake = ubuntu()
        .program("qemu-system-x86_64 --version", "QEMU emulator version 10.1.0 (Debian)\n")
        .file("/usr/share/OVMF/OVMF_CODE_4M.fd", "")
        .file("/usr/share/OVMF/OVMF_VARS_4M.fd", "");
    fake.kvm = Ok(());
    let mut found = found();
    found.key = Some(DeveloperKey { shown: "RWS4".into(), copied: Some("December 20".into()) });
    assert_eq!(
        whole(&fake, &found),
        "good  This computer, SDK 1.1 and QEMU\n\
         good  Your key, copied on December 20\n\
         good  ~/notes"
    );
    found.key = None;
    found.app = None;
    assert_eq!(whole(&fake, &found), "good  This computer, SDK 1.1 and QEMU");
    found.offered = Some(numbers(&["1.1", "1.2"]));
    assert_eq!(
        whole(&fake, &found),
        "good  This computer, SDK 1.1 and QEMU\nnew   SDK 1.2 is there: dukovo sdk use 1.2"
    );
}

#[test]
fn an_sdk_is_said_to_be_the_newest_or_which_is() {
    let news = |number: &str, offered: &[&str]| {
        let here = Sdk::Here { folder: "~/sdk/1.1".into(), rust: "nightly".into() };
        checks::sdk(number, &here, News::of(number.parse().unwrap(), &numbers(offered))).text
    };
    assert_eq!(news("1.1", &["1.0", "1.1"]), "newest");
    assert_eq!(news("1.1", &["1.0", "1.1", "1.2-beta.1"]), "newest. 1.2-beta.1 is there to try");
    assert_eq!(news("1.0", &["1.0", "1.1", "1.2-beta.1"]), "1.1 is there: dukovo sdk use 1.1");
    assert_eq!(news("1.2-beta.1", &["1.1", "1.2-beta.1"]), "newest");
    assert_eq!(news("1.2-beta.1", &["1.2-beta.1", "1.2"]), "1.2 is there: dukovo sdk use 1.2");
    assert_eq!(news("1.1", &[]), "in ~/sdk/1.1", "the index could not be read");
}

#[test]
fn the_last_line_says_what_fix_can_do() {
    let mut fake = ubuntu()
        .program("qemu-system-x86_64 --version", "QEMU emulator version 10.1.0 (Debian)\n")
        .file("/usr/share/OVMF/OVMF_CODE_4M.fd", "")
        .file("/usr/share/OVMF/OVMF_VARS_4M.fd", "");
    fake.kvm = Ok(());
    let mut found = found();
    let text = whole(&fake, &found);
    assert!(text.ends_with("\n\n1 thing to do."), "the key is copied by hand: {text}");
    found.key = None;
    found.sdk = Sdk::Missing;
    let text = whole(&fake, &found);
    assert!(text.ends_with("\n1 thing to do. `dukovo doctor --fix` asks and does it."), "{text}");
}

#[test]
fn a_person_without_a_name_adds_themself_to_kvm_by_hand() {
    let mut fake = ubuntu();
    fake.nameless = true;
    let fix = checks::speed_up(&fake).fix.unwrap();
    assert_eq!(fix.shown, "sudo usermod -aG kvm $USER, then sign in again");
    assert_eq!(fix.run, None, "no shell is there to fill in the name");
}

/// What `doctor` finds in the app whose `bundle.toml` is `text`.
fn found_with(name: &str, text: &str, chosen: &str) -> Found {
    let folder = Scratch::new(name);
    folder.write("app/bundle.toml", text);
    folder.write("config/config.toml", chosen);
    let env = Env {
        say: plain(),
        home: Home::in_folder(&folder.0),
        here: folder.0.join("app"),
        package: None,
        confined: None,
    };
    find(&env, &ubuntu()).unwrap()
}

#[test]
fn the_sdk_is_the_app_s_be_it_a_beta_and_else_the_chosen_one() {
    let found = found_with("doctor-beta", "sdk = \"1.2-beta.1\"\n", "sdk = \"1.1\"\n");
    assert_eq!(found.number, "1.2-beta.1");
    let found = found_with("doctor-outside", "sdk = \"../..\"\n", "sdk = \"1.7\"\n");
    assert_eq!(found.number, "1.7");
}

#[test]
fn a_bundle_toml_with_something_wrong_is_broken_and_says_what() {
    let text = "id = \"org.example.notes\"\nname = \"Notes\"\nsdk = \"1.1\"\nicno = \"x\"\n";
    let found = found_with("doctor-broken", text, "");
    let row = row(&ubuntu(), &found, "bundle.toml");
    assert_eq!(row.state, State::Broken);
    assert!(row.text.contains("bundle.toml:4: "), "{}", row.text);
    assert!(shown(&row).contains("`icon`"), "{}", shown(&row));
}

#[test]
fn each_distribution_has_its_own_package_names() {
    for (release, qemu, rustup) in [
        (
            "ID=fedora\n",
            "sudo dnf install qemu-system-x86 qemu-img edk2-ovmf",
            "sudo dnf install rustup, then rustup-init",
        ),
        ("ID=arch\n", "sudo pacman -S qemu-desktop edk2-ovmf", "sudo pacman -S rustup"),
        (
            "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
            "sudo zypper install qemu-x86 qemu-ovmf-x86_64",
            "sudo zypper install rustup",
        ),
        (
            "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
            "sudo apt install qemu-system-x86 ovmf",
            "sudo apt install rustup",
        ),
    ] {
        let fake = Fake::new(System::Linux).file("/etc/os-release", release);
        assert_eq!(shown(&checks::qemu(&fake)), qemu);
        assert_eq!(shown(&checks::rust(&fake, None)), rustup);
    }
    let unknown = Fake::new(System::Linux).file("/etc/os-release", "ID=other\n");
    assert_eq!(Manager::of(&unknown), None);
    assert!(checks::qemu(&unknown).fix.unwrap().run.is_none());
}

#[test]
fn an_old_qemu_and_one_without_firmware_are_not_good() {
    let old =
        ubuntu().program("qemu-system-x86_64 --version", "QEMU emulator version 7.2.17 (Debian)\n");
    let row = checks::qemu(&old);
    assert_eq!(row.state, State::Old);
    assert_eq!(row.text, "QEMU 7.2.17, and 8 or later is needed");
    assert_eq!(shown(&row), "sudo apt install --only-upgrade qemu-system-x86");
    let bare = ubuntu().program("qemu-system-x86_64 --version", "QEMU emulator version 8.2.2\n");
    let row = checks::qemu(&bare);
    assert_eq!(row.text, "QEMU 8.2.2, without its UEFI firmware");
    assert_eq!(row.state, State::Missing);
}

#[test]
fn a_missing_nightly_and_a_missing_sdk_are_fetched_by_command() {
    let fake = ubuntu().program("rustup toolchain list", "stable-x86_64-unknown-linux-gnu\n");
    let row = checks::rust(&fake, Some("nightly-2026-10-15"));
    assert_eq!(row.state, State::Missing);
    assert!(shown(&row).starts_with("rustup toolchain install nightly-2026-10-15 --profile"));
    let row = checks::sdk("1.1", &Sdk::Missing, None);
    assert_eq!(shown(&row), "dukovo sdk install 1.1");
}

#[test]
fn a_mac_with_an_arm_chip_is_told_why_the_machine_is_slow() {
    let mut mac = Fake::new(System::MacOs)
        .program("sw_vers -productVersion", "15.2\n")
        .program("/opt/homebrew/bin/qemu-system-x86_64 --version", "QEMU emulator version 9.2.0\n")
        .file("/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "")
        .file("/opt/homebrew/share/qemu/edk2-i386-vars.fd", "");
    mac.arm = true;
    assert_eq!(checks::system_name(&mac), "macOS 15.2");
    assert_eq!(checks::qemu(&mac).state, State::Good);
    let row = checks::speed_up(&mac);
    assert_eq!(
        row.text,
        "This Mac has an Arm chip and Dukovo runs on x86-64, so the test machine is about ten \
         times slower."
    );
    assert_eq!((row.state, row.fix), (State::Slow, None));
    assert_eq!(shown(&checks::rust(&mac, None)), "brew install rustup");
    mac.arm = false;
    assert_eq!(checks::speed_up(&mac).state, State::Slow);
    let intel = mac.program("sysctl -n kern.hv_support", "1\n");
    assert_eq!(checks::speed_up(&intel).state, State::Good);
}

#[test]
fn windows_is_asked_for_its_hypervisor_platform_and_uses_winget() {
    let windows = Fake::new(System::Windows);
    assert_eq!(shown(&checks::qemu(&windows)), "winget install SoftwareFreedomConservancy.QEMU");
    assert_eq!(shown(&checks::rust(&windows, None)), "winget install Rustlang.Rustup");
    let row = checks::speed_up(&windows);
    assert_eq!(row.state, State::Slow);
    assert!(shown(&row).contains("HypervisorPlatform"));
    assert_eq!(row.fix.unwrap().run, None, "it takes an administrator");
    let on = windows.program(
        "powershell -NoProfile -Command (Get-CimInstance Win32_OptionalFeature -Filter \
         \"Name='HypervisorPlatform'\").InstallState",
        "1\r\n",
    );
    assert_eq!(checks::speed_up(&on).state, State::Good);
}

#[test]
fn kvm_that_is_not_there_has_no_command() {
    let fake = Fake::new(System::Linux);
    let row = checks::speed_up(&fake);
    assert!(row.text.starts_with("there is no /dev/kvm"));
    assert_eq!(row.fix, None);
}

#[test]
fn a_c_compiler_is_missed_only_by_an_app_with_c_code() {
    let none = ubuntu();
    assert_eq!(checks::c_compiler(&none, false).state, State::NotUsed);
    assert_eq!(checks::c_compiler(&none, true).state, State::Missing);
    let old = ubuntu().program("clang -dumpversion", "18.1.3\n");
    assert_eq!(checks::c_compiler(&old, true).state, State::Old);
    let new = old.program("clang-21 -dumpversion", "21.0.0\n");
    let mut with_c = found();
    with_c.app.as_mut().unwrap().has_c = true;
    assert_eq!(row(&new, &with_c, "C compiler").text, "Clang 21, for C code inside an app");
}

#[test]
fn free_room_is_read_from_df_and_little_of_it_is_said() {
    let fake = ubuntu().program(
        "df -Pk /data",
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
         /dev/sda 2 1000000 1 3145728 25% /my disk\n",
    );
    // A device name with spaces does not move the column.
    assert_eq!(checks::free_room(&fake, std::path::Path::new("/data")), Some(3 << 30));
    let row = checks::room(Some(3 * GB), 0, 0);
    assert_eq!(row.state, State::Low);
    assert_eq!(row.text, "3.0 GB free. The SDK uses nothing,\nthe test machine nothing");
}

#[test]
fn dukovo_needs_no_test_machine() {
    let dukovo = Fake::new(System::Dukovo);
    let names: Vec<String> =
        sections(&dukovo, &found())[0].rows.iter().map(|row| row.name.clone()).collect();
    assert_eq!(names, ["Rust", "SDK 1.1", "Room", "C compiler"]);
}

#[test]
fn fix_runs_each_command_it_can_and_says_which_failed() {
    let fake = ubuntu();
    let found = found();
    let say = Say::new(Form::Quiet, true);
    fix(say, &fake, &sections(&fake, &found), "/opt/dukovo").unwrap();
    assert_eq!(
        *fake.executed.borrow(),
        ["sudo apt install qemu-system-x86 ovmf", "sudo usermod -aG kvm alex"],
        "the key is copied by hand and a compiler nothing needs is left alone"
    );
    let sections = vec![Section {
        heading: "This computer".into(),
        rows: vec![checks::sdk("fails", &Sdk::Missing, None)],
    }];
    let why = fix(say, &fake, &sections, "/opt/dukovo").unwrap_err();
    assert!(why.hint.unwrap().contains("dukovo sdk install fails"));
    let last = fake.executed.borrow().last().cloned().unwrap();
    assert_eq!(last, "/opt/dukovo sdk install fails --yes", "the yes is for its question too");
}

#[test]
fn fix_runs_nothing_that_was_not_agreed_to() {
    let fake = ubuntu();
    let sections = sections(&fake, &found());
    assert!(fix(plain(), &fake, &sections, "dukovo").is_err(), "nobody is there to ask");
    assert!(fake.executed.borrow().is_empty());
}

#[test]
fn the_app_s_c_code_and_the_sdk_s_sizes_are_found_in_folders() {
    let folder = Scratch::new("doctor-folders");
    folder.write("sdk/1.1/rust/a", "1234");
    folder.write("sdk/1.1/machine/disk", "123456");
    folder.write("app/target/x.c", "");
    assert_eq!(measure(&folder.0.join("sdk"), "machine"), (4, 6));
    assert!(!has_c(&folder.0.join("app")));
    folder.write("app/src/x.c", "");
    assert!(has_c(&folder.0.join("app")));
    assert_eq!(there(&folder.0.join("sdk/none/deeper")), folder.0.join("sdk"));
}

#[test]
fn the_key_s_row_shows_the_start_of_its_public_half_and_when_it_was_copied() {
    let folder = Scratch::new("doctor-key");
    let env = Env {
        say: plain(),
        home: Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
        confined: None,
    };
    assert_eq!(developer_key(&env).unwrap(), None);
    let key = key::get(&env).unwrap();
    let encoded = key.public.encoded();
    let found = developer_key(&env).unwrap().unwrap();
    assert_eq!(found.shown.replace(' ', ""), encoded[..12]);
    assert_eq!((found.shown.len(), found.copied), (14, None));
    std::fs::write(key.path.with_file_name("developer.copied"), &encoded).unwrap();
    let copied = developer_key(&env).unwrap().unwrap().copied;
    assert_eq!(copied, Some(times::day(times::now())));
}

#[test]
fn an_app_whose_feed_ends_soon_is_named_with_what_renews_it() {
    let mut found = found();
    let note = |name: &str, expires| Note {
        id: "org.example.notes".into(),
        name: name.into(),
        project: "/srv/notes".into(),
        address: "https://example.org/notes/".into(),
        key: "RW".into(),
        version: 1,
        expires,
    };
    found.ending = vec![note("Notes", i64::MAX / 4), note("A name that is far too long", 1)];
    let text = whole(&ubuntu(), &found);
    assert!(text.contains("\nWhat you published\n  ends     Notes "), "{text}");
    let rows = sections(&ubuntu(), &found).into_iter().flat_map(|section| section.rows);
    let rows: Vec<Row> = rows.filter(|row| row.state == State::Ends).collect();
    assert_eq!(shown(&rows[0]), "cd /srv/notes\ndukovo publish --renew");
    assert!(rows[0].text.starts_with("computers take no update of it after "));
    assert!(rows[1].text.starts_with("computers take no update of it since "));
}

#[test]
fn an_sdk_that_is_only_partly_there_is_not_called_good() {
    let scratch = Scratch::new("doctor-part");
    let folder = scratch.0.join("1.0");
    assert!(matches!(sdk_in(&folder, None), Sdk::Missing));
    scratch.write("1.0/rust/lib/a", "");
    assert!(matches!(sdk_in(&folder, None), Sdk::Broken(_)), "it does not say what it is");
    let about = "sdk = \"1.0\"\nrust = \"nightly-2026-10-15\"\ngiven = []\nchanged = []\n";
    scratch.write("1.0/rust/kit.toml", about);
    let Sdk::Broken(why) = sdk_in(&folder, None) else { panic!("its mark is not there") };
    assert_eq!(why, "only a part of it is here");
    scratch.write(&format!("1.0/rust/{}", app_build::kit::WHOLE), &"0".repeat(64));
    assert!(matches!(sdk_in(&folder, None), Sdk::Here { .. }));
}

#[test]
fn a_mac_whose_rustup_is_not_on_the_path_is_told_to_add_it() {
    let mac = Fake::new(System::MacOs).file("/opt/homebrew/opt/rustup/bin/rustup", "");
    let row = checks::rust(&mac, None);
    assert_eq!(row.state, State::Missing);
    assert!(row.text.contains("not on PATH"), "{}", row.text);
    assert_eq!(
        shown(&row),
        "echo 'export PATH=\"/opt/homebrew/opt/rustup/bin:$PATH\"' >> ~/.zprofile, then open a new terminal"
    );
}

#[test]
fn an_old_clang_is_told_what_brings_a_newer_one() {
    let mac = Fake::new(System::MacOs).program("clang -dumpversion", "17.0.0\n");
    assert_eq!(shown(&checks::c_compiler(&mac, true)), "brew install llvm");
    let mac = mac.program("/opt/homebrew/opt/llvm/bin/clang -dumpversion", "21.1.0\n");
    assert_eq!(checks::c_compiler(&mac, true).state, State::Good);
    let linux = ubuntu().program("clang -dumpversion", "18.1.3\n");
    assert_eq!(shown(&checks::c_compiler(&linux, true)), "sudo apt install clang-20");
}
