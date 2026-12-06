// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheels `ob wheels` builds (ADR 0915) install and run on Dukovo,
//! with each line of Python they are built for. A disk holds the .dkv files
//! of Python's two lines, 3.15 and 3.12 (ADR 0917), every wheel of the
//! recipes in wheels/ that either line takes, as `./ob wheels` built them
//! (the test builds what is not built), and a script. Alice installs both
//! lines for herself; each line's pip installs that line's wheels from the
//! disk with no index, each wheel's dependencies from the same folder; and
//! the script, run by each line, checks that pip installed each wheel of
//! that line's list, imports every module each recipe names, which loads
//! the compiled files through the dynamic linker, and runs the recipe's
//! smoke check, one line of Python that calls into what the module made. A
//! wheel that links wrongly, or a file of it that the policy of the platform
//! should have refused, fails here at its import. The script fails a line
//! whose list is empty, so the test cannot pass with nothing checked.

use super::super::*;
use super::go_toolchain::succeeds;
use super::python::{FILE, FILE_312};

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The lines of Python the test installs, each with its bundle file, and
/// the folder of the wheels on the disk.
const LINES: [(&str, &str); 2] = [("3.15", FILE), ("3.12", FILE_312)];
const FOLDER: &str = "wheels";

/// The script's file on the disk, beside the wheels' folder.
const SCRIPT_FILE: &str = "wheelchk.py";

/// The file on the disk, beside the wheels' folder, of the names a line's
/// pip is asked to install, one a line.
fn names_file(line: &str) -> String {
    format!("wheels-{line}.txt")
}

/// The script's text, with the list of what to check where it says.
const SCRIPT: &str = include_str!("../wheels/wheels-checks.py");
const PLACEHOLDER: &str = "@ENTRIES@";

/// How long, in seconds, a bundle's install, a line's first run, pip's and
/// the script's work may take under emulation.
const INSTALL_SECONDS: u64 = 600;
const FIRST_RUN_SECONDS: u64 = 120;
const PIP_SECONDS: u64 = 900;
const CHECKS_SECONDS: u64 = 600;

/// Dukovo's root on a copy of the test image, and the disk of Python's
/// bundles, the wheels and the script.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: PYTHON_WHEELS_FILES, ..bundle_files_disk(192 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "python-wheels",
    about: "The wheels ob builds from the recipes in wheels/ (ADR 0915) install and run with both lines of Python: 3.15 and 3.12 are installed for one person from their .dkv files, each line's pip installs its wheels from a disk with no index, and with each line every module a recipe names imports, through the dynamic linker, and passes the recipe's smoke check",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: python_wheels,
    disks: DISKS,
    second: None,
};

/// The names a line's pip is asked to install, one a line: each project
/// that has a wheel for the line, whose dependencies pip finds in the
/// folder too.
fn names(entries: &[crate::wheels::Entry]) -> String {
    let mut names: Vec<&str> = entries.iter().map(|entry| entry.project.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names.iter().fold(String::new(), |text, name| text + name + "\n")
}

/// The script, with the entries it checks for each line.
fn script(lines: &[(&str, Vec<crate::wheels::Entry>)]) -> Result<String, String> {
    #[derive(serde::Serialize)]
    struct Check<'a> {
        project: &'a str,
        version: &'a str,
        imports: &'a [String],
        smoke: Option<&'a str>,
    }
    let checks: BTreeMap<&str, Vec<Check<'_>>> = lines
        .iter()
        .map(|(line, entries)| {
            let checks = entries
                .iter()
                .map(|entry| Check {
                    project: &entry.project,
                    version: &entry.version,
                    imports: &entry.imports,
                    smoke: entry.smoke.as_deref(),
                })
                .collect();
            (*line, checks)
        })
        .collect();
    let json = serde_json::to_string(&checks).map_err(|err| format!("the checks: {err}"))?;
    // JSON escapes a quote, so that no three in a row end the raw
    // triple-quoted string the list is in.
    Ok(SCRIPT.replace(PLACEHOLDER, &json))
}

/// Makes the disk of Python's bundles, the wheels and the script, building
/// the wheels first if `./ob wheels` has not.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    crate::wheels::build_all(ctx, &[]).map_err(|err| err.to_string())?;
    // Each line's wheels, of which there must be some.
    let mut wheels: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut lines = Vec::new();
    for (line, _) in LINES {
        let mut entries = Vec::new();
        for (entry, bytes) in crate::wheels::built(ctx, line)? {
            wheels.insert(entry.file.clone(), bytes);
            entries.push(entry);
        }
        lines.push((line, entries));
    }
    make_bundle_disk(ctx, disk, path, |name| LINES.iter().any(|(_, file)| name == *file))?;
    let bundles = crate::bundles::dir(ctx);
    for (_, file) in LINES {
        if !bundles.join(file).exists() {
            return Err(format!(
                "{} is not there (run `./ob ports`)",
                bundles.join(file).display()
            ));
        }
    }
    let staging = path.with_extension("wheels");
    let copied = (|| {
        let folder = staging.join(FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|err| format!("making {}: {err}", folder.display()))?;
        for (file, bytes) in &wheels {
            std::fs::write(folder.join(file), bytes)
                .map_err(|err| format!("writing {file}: {err}"))?;
        }
        host_tool(
            std::process::Command::new("mcopy")
                .args(["-s", "-i"])
                .arg(path)
                .arg(&folder)
                .arg("::/"),
        )
    })();
    let _ = std::fs::remove_dir_all(&staging);
    copied?;
    let mut files: Vec<(String, String)> =
        lines.iter().map(|(line, entries)| (names_file(line), names(entries))).collect();
    files.push((SCRIPT_FILE.to_string(), script(&lines)?));
    let files: Vec<(&str, &str)> =
        files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    add_disk_files(path, &files)
}

fn python_wheels(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // For herself, in ~/applications: both lines, each a bundle of its own.
    for (line, file) in LINES {
        succeeds(
            vm,
            &format!("install-{line}"),
            &format!("cd {VOLUME}; bundle install --yes {file}"),
            INSTALL_SECONDS,
        )?;
    }
    for (line, _) in LINES {
        // Each line runs by its own name, with the access of whoever runs
        // it: its first run asks.
        let (major, minor) = line.split_once('.').unwrap_or_default();
        run_answering_until(
            vm,
            &format!(
                "clear; cd; python{line} -c 'import sys; print(\"line\", sys.platform, \
                 sys.version_info[:2])'"
            ),
            "line radix",
            FIRST_RUN_SECONDS,
        )?;
        vm.expect_screen(&[&format!("line radix ({major}, {minor})")])?;
        // The line's wheels, from the disk with no index, for herself.
        succeeds(
            vm,
            &format!("pip-{line}"),
            &format!(
                "python{line} -m pip install --no-index --find-links {VOLUME}/{FOLDER} -r \
                 {VOLUME}/{}",
                names_file(line)
            ),
            PIP_SECONDS,
        )?;
        // Each recipe's imports and smoke check, with the line's Python.
        run_within(
            vm,
            &format!("clear; python{line} {VOLUME}/{SCRIPT_FILE} > /tmp/wheels-{line} 2>&1"),
            CHECKS_SECONDS,
        )?;
        answer_prompt(vm, "$", &format!("clear; grep -v '^ok-' /tmp/wheels-{line}"))?;
        vm.expect_screen(&[&format!("wheels {line} passed")])?;
    }
    vm.press_power_button()?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::Entry;

    fn entry(project: &str, imports: &[&str], smoke: Option<&str>) -> Entry {
        Entry {
            file: format!("{project}-1.0-cp315-cp315-dukovo_1_0_x86_64.whl"),
            sha256: String::new(),
            size: 0,
            project: project.into(),
            version: "1.0".into(),
            python: "3.15".into(),
            abi3: false,
            pure: false,
            license: "MIT".into(),
            homepage: String::new(),
            sdist: String::new(),
            sdist_sha256: String::new(),
            links: Vec::new(),
            imports: imports.iter().map(ToString::to_string).collect(),
            smoke: smoke.map(ToString::to_string),
        }
    }

    #[test]
    fn the_files_are_the_lines_of_the_python_ports() {
        for ((line, file), port) in LINES.into_iter().zip(["python", "python3.12"]) {
            let recipe = std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../../ports/{port}/recipe.toml")),
            )
            .unwrap();
            assert!(recipe.contains(&format!("line = \"{line}\"")), "{port}");
            assert!(recipe.contains("id = \"org.python.python\""), "{port}");
            assert!(file.starts_with(&format!("org.python.python-{line}.")), "{file}");
        }
        assert_eq!(names_file("3.12"), "wheels-3.12.txt");
    }

    #[test]
    fn the_names_are_the_projects_once_each_in_order() {
        let entries = [entry("markupsafe", &[], None), entry("cffi", &[], None), entry("cffi", &[], None)];
        assert_eq!(names(&entries), "cffi\nmarkupsafe\n");
    }

    #[test]
    fn the_script_holds_each_lines_imports_and_smoke_checks() {
        let entries = vec![entry("m", &["m", "m._speedups"], Some("m.x('\"') == 1")), entry("n", &["n"], None)];
        let text = script(&[("3.15", entries), ("3.12", vec![entry("n", &["n"], None)])]).unwrap();
        assert!(!text.contains(PLACEHOLDER));
        assert!(text.contains(r#"{"3.12":[{"project":"n","version":"1.0","imports":["n"],"smoke":null}],"3.15":[{"project":"m","version":"1.0","imports":["m","m._speedups"],"smoke":"m.x('\"') == 1"}"#));
        let quoted = script(&[("3.15", vec![entry("p", &["p"], Some("p.f(\"\"\"x\"\"\")"))])]).unwrap();
        assert!(!quoted.replace(PLACEHOLDER, "").contains("\"\"\"x"));
    }

    #[test]
    fn the_script_ends_in_the_line_the_test_waits_for_and_fails_an_empty_list() {
        assert!(SCRIPT.contains("\"wheels %s passed %d of %d\" % (LINE,"));
        assert!(SCRIPT.contains("if ENTRIES and held == len(ENTRIES):"));
        assert!(SCRIPT.contains(".get(LINE, [])"));
        assert_eq!(SCRIPT.matches(PLACEHOLDER).count(), 1);
        assert!(CASE.about.contains("smoke check") && CASE.about.contains("both lines"));
    }

    #[test]
    fn the_disk_has_room_for_the_bundles_and_the_wheels() {
        assert!(DISKS[1].kib >= 128 * 1024);
        assert_eq!(DISKS[1].fat, PYTHON_WHEELS_FILES);
    }
}
