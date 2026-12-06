// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheels of the `python` boot test (ADR 0913): four probes that pip
//! installs from the test's disk of bundles with no index, and the script
//! that checks them. Each is a few functions in C (wheels/probe) against
//! Python's stable ABI, so that one build serves both of Python's lines.
//! The test builds them here with the toolchain's compiler, as ob wheels
//! (ADR 0915) builds a package's extension modules, and writes each as a
//! wheel tagged cp312-abi3-dukovo_1_0_x86_64 with the zip writer that ob
//! wheels uses, so that the test needs no network, no build backend and no
//! second Python on the build machine.
//!
//! One probe is a module, `probe`. Another, `probe_missing`, needs
//! libnothere.so, which no folder holds, and so cannot be imported. Two
//! packages, `probe_a` and `probe_b`, each hold a module of one file name,
//! _same.abi3.so, that answers with its own letter.

use std::path::{Path, PathBuf};

use super::*;
use crate::wheels::archive::{self, Member};

/// The script that makes the checks, from the disk of bundles: its name on
/// the disk, its text and the number of checks of each of its groups, which
/// a unit test checks against the text.
pub(super) const CHECKS_FILE: &str = "checks.py";
pub(super) const CHECKS: &str = include_str!("wheels/checks.py");
pub(super) const CTYPES_CHECKS: usize = 2;
pub(super) const PROBE_CHECKS: usize = 8;

/// The wheels' folder on the disk.
pub(super) const FOLDER: &str = "wheels";

/// What every probe is tagged: Python 3.12's stable ABI, which both lines
/// run, on Dukovo 1.x, as the wheel platform's policy names it.
const TAG: &str = "cp312-abi3-dukovo_1_0_x86_64";

/// The version of every probe.
const VERSION: &str = "1.0";

/// The probes' C files, and the folder holding the stub of libnothere.so
/// and its header, from the repository's root. The posix test `dynamic`
/// builds the same stub for the libraries of its own that need it.
const SOURCES: &str = "tools/xtask/src/test/wheels/probe";
const NOTHERE: &str = "userspace/posix/dynamic";

/// The port whose build the probes' headers are from, and where they are in
/// its install.
const PYTHON_PORT: &str = "python";
const HEADERS: &str = "include/python3.15";

/// A module of a probe, written in C.
struct Module {
    /// Its file in the wheel.
    file: &'static str,
    /// Its source, in [`SOURCES`].
    source: &'static str,
    /// What the compiler is told besides.
    flags: &'static [&'static str],
    /// Whether it needs libnothere.so: it is linked against the stub, as a
    /// library that nothing refers to is left out of a link.
    needs_nothere: bool,
}

/// A wheel's distribution: its name and what is in it besides the
/// metadata.
struct Probe {
    name: &'static str,
    modules: &'static [Module],
    /// Python files, each a path and its text.
    python: &'static [(&'static str, &'static str)],
}

/// A package's `__init__.py`: the packages hold nothing else of Python's.
const PACKAGE: &str = "# A package of the python boot test's probes.\n";

const PROBES: &[Probe] = &[
    Probe {
        name: "probe",
        modules: &[Module {
            file: "probe.abi3.so",
            source: "probe.c",
            flags: &[],
            needs_nothere: false,
        }],
        python: &[],
    },
    Probe {
        name: "probe_missing",
        modules: &[Module {
            file: "probe_missing.abi3.so",
            source: "missing.c",
            flags: &[],
            needs_nothere: true,
        }],
        python: &[],
    },
    Probe {
        name: "probe_a",
        modules: &[Module {
            file: "probe_a/_same.abi3.so",
            source: "same.c",
            flags: &["-DLETTER=\"a\""],
            needs_nothere: false,
        }],
        python: &[("probe_a/__init__.py", PACKAGE)],
    },
    Probe {
        name: "probe_b",
        modules: &[Module {
            file: "probe_b/_same.abi3.so",
            source: "same.c",
            flags: &["-DLETTER=\"b\""],
            needs_nothere: false,
        }],
        python: &[("probe_b/__init__.py", PACKAGE)],
    },
];

/// The probes as wheels, each its file name and its bytes.
///
/// # Errors
///
/// If the toolchain or Python's headers are not built (`./ob ports`), or a
/// compile fails.
pub(super) fn build(ctx: &Ctx) -> Result<Vec<(String, Vec<u8>)>, String> {
    let toolchain = crate::ports::find_toolchain(ctx).map_err(|err| err.to_string())?;
    let headers = python_headers(ctx)?;
    let nothere = ctx.root.join(NOTHERE);
    let sources = ctx.root.join(SOURCES);
    let work = ctx.target.join("python-wheels");
    std::fs::create_dir_all(&work).map_err(|err| format!("making {}: {err}", work.display()))?;
    let compile = |output: &Path, source: &Path, flags: &[&str], links: bool| {
        let mut cmd = std::process::Command::new(toolchain.cc());
        // Python.h is not ours: its warnings are not errors.
        cmd.args(["-shared", "-fPIC", "-O2", "-Wall", "-Wextra", "-I"])
            .arg(&headers)
            .arg("-I")
            .arg(&nothere)
            .args(flags)
            .arg("-o")
            .arg(output)
            .arg(source);
        if links {
            cmd.arg("-L").arg(&work).arg("-lnothere");
        }
        host_tool(&mut cmd).map(drop)
    };
    // The stub of libnothere.so is built from the posix test's source, not
    // taken from that test's build, which `ob image` makes: this test needs
    // nothing of that. Nothing installs it, so no folder holds the library.
    compile(
        &work.join("libnothere.so"),
        &nothere.join("nothere.c"),
        &["-Wl,-soname,libnothere.so"],
        false,
    )?;
    let mut wheels = Vec::new();
    for probe in PROBES {
        let mut members = Vec::new();
        for module in probe.modules {
            let output = work.join(format!("{}-{}", probe.name, module.file.replace('/', "-")));
            compile(&output, &sources.join(module.source), module.flags, module.needs_nothere)?;
            let bytes = std::fs::read(&output)
                .map_err(|err| format!("reading {}: {err}", output.display()))?;
            members.push(Member { path: module.file.to_string(), bytes, mode: 0o755 });
        }
        for (path, text) in probe.python {
            members.push(Member {
                path: (*path).to_string(),
                bytes: text.as_bytes().to_vec(),
                mode: 0o644,
            });
        }
        wheels.push((wheel_file(probe.name), wheel(probe.name, members)?));
    }
    Ok(wheels)
}

/// Python's headers, the folder `include/python3.15` that the python
/// port's build.sh keeps in its info folder for builds of packages, as the
/// bundle carries none.
fn python_headers(ctx: &Ctx) -> Result<PathBuf, String> {
    let folder = crate::ports::info_dir(ctx, PYTHON_PORT).join(HEADERS);
    if folder.join("Python.h").is_file() {
        Ok(folder)
    } else {
        Err(format!(
            "Python's headers (Python.h) are not in {} (run `./ob ports`)",
            folder.display()
        ))
    }
}

/// The file name of the wheel of `name`: the distribution, its version and
/// its tag, as PEP 427 spells them.
fn wheel_file(name: &str) -> String {
    format!("{name}-{VERSION}-{TAG}.whl")
}

/// The wheel of the distribution `name` holding `members`: a zip archive of
/// them and of the metadata PEP 427 asks for, `WHEEL`, `METADATA` and
/// `RECORD`, in the distribution's `.dist-info` folder.
fn wheel(name: &str, mut members: Vec<Member>) -> Result<Vec<u8>, String> {
    let info = format!("{name}-{VERSION}.dist-info");
    let text = |file: &str, text: String| Member {
        path: format!("{info}/{file}"),
        bytes: text.into_bytes(),
        mode: 0o644,
    };
    // Root-Is-Purelib is false: the wheel holds compiled modules.
    members.push(text(
        "WHEEL",
        format!("Wheel-Version: 1.0\nGenerator: ob test\nRoot-Is-Purelib: false\nTag: {TAG}\n"),
    ));
    members.push(text(
        "METADATA",
        format!(
            "Metadata-Version: 2.1\nName: {name}\nVersion: {VERSION}\nSummary: A probe of the \
             python boot test\n"
        ),
    ));
    members.sort_by(|a, b| a.path.cmp(&b.path));
    let record = archive::record(&info, &members);
    members.push(text("RECORD", record));
    archive::zip(&members)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_holds_its_files_and_a_record_of_them() {
        let members = vec![
            Member {
                path: "m/_x.abi3.so".into(),
                bytes: vec![0x7f, b'E', b'L', b'F', 1, 2],
                mode: 0o755,
            },
            Member { path: "m/__init__.py".into(), bytes: b"# x\n".to_vec(), mode: 0o644 },
        ];
        let files = archive::tests::read_stored(&wheel("m", members).unwrap());
        let names: Vec<&str> = files.iter().map(|(name, _, _)| name.as_str()).collect();
        // Sorted, with RECORD last, as it lists the others.
        assert_eq!(
            names,
            [
                "m-1.0.dist-info/METADATA",
                "m-1.0.dist-info/WHEEL",
                "m/__init__.py",
                "m/_x.abi3.so",
                "m-1.0.dist-info/RECORD"
            ]
        );
        let find = |name: &str| files.iter().find(|(file, _, _)| file == name).unwrap();
        assert_eq!(find("m/_x.abi3.so").1, 0o10_0755);
        assert_eq!(find("m/__init__.py").1, 0o10_0644);
        let wheel_text = String::from_utf8(find("m-1.0.dist-info/WHEEL").2.clone()).unwrap();
        assert!(wheel_text.contains("Root-Is-Purelib: false"));
        assert!(wheel_text.contains(&format!("Tag: {TAG}")));
        // Each file but RECORD is in it, with the hash and size of its bytes.
        let record = String::from_utf8(find("m-1.0.dist-info/RECORD").2.clone()).unwrap();
        let lines: Vec<&str> = record.lines().collect();
        assert_eq!(lines.len(), files.len());
        assert_eq!(lines.last(), Some(&"m-1.0.dist-info/RECORD,,"));
        for (name, _, bytes) in files.iter().filter(|(name, _, _)| !name.ends_with("RECORD")) {
            let wanted = format!("{name},{},{}", archive::record_hash(bytes), bytes.len());
            assert!(lines.contains(&wanted.as_str()), "{wanted} is not in {record}");
        }
    }

    #[test]
    fn a_wheel_is_the_same_bytes_every_time() {
        let make = || {
            wheel("m", vec![Member { path: "m.abi3.so".into(), bytes: vec![1, 2, 3], mode: 0o755 }])
        };
        assert_eq!(make().unwrap(), make().unwrap());
    }

    #[test]
    fn the_file_names_are_wheels() {
        assert_eq!(wheel_file("probe_a"), "probe_a-1.0-cp312-abi3-dukovo_1_0_x86_64.whl");
        for probe in PROBES {
            // PEP 427: the distribution, version, Python, ABI and platform.
            let file = wheel_file(probe.name);
            let parts: Vec<&str> = file.strip_suffix(".whl").unwrap().split('-').collect();
            assert_eq!(parts.len(), 5, "{file}");
            assert!(!probe.name.contains('-'), "{} would split a name", probe.name);
            for module in probe.modules {
                assert!(
                    module.file.ends_with(".abi3.so"),
                    "{} is no module of the stable ABI",
                    module.file
                );
                let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SOURCES);
                assert!(source.join(module.source).is_file(), "{} is not there", module.source);
            }
        }
    }

    #[test]
    fn two_probes_have_modules_of_one_file_name() {
        let name = |probe: &str| {
            let probe = PROBES.iter().find(|p| p.name == probe).unwrap();
            probe.modules[0].file.rsplit('/').next().unwrap()
        };
        assert_eq!(name("probe_a"), name("probe_b"));
        assert_ne!(
            PROBES.iter().find(|p| p.name == "probe_a").unwrap().modules[0].flags,
            PROBES.iter().find(|p| p.name == "probe_b").unwrap().modules[0].flags
        );
    }

    #[test]
    fn the_script_counts_the_checks_the_test_expects() {
        // The checks of each group, by the name of its function.
        let in_group = |function: &str| {
            let (_, rest) = CHECKS.split_once(&format!("def {function}():")).unwrap();
            let body = rest.split("\ndef ").next().unwrap().split("\nGROUPS").next().unwrap();
            body.matches("check(").count()
        };
        assert_eq!(in_group("in_ctypes"), CTYPES_CHECKS);
        assert_eq!(in_group("in_probes"), PROBE_CHECKS);
    }
}
