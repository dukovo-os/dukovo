// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob twins`: the toolkit comparison on Linux. The same apps written in
//! GTK 4, Qt 6 Widgets and Electron (`tools/twins`) run under labwc, drawing
//! on the CPU, and `twin-drive` (`tools/twins/drive`) plays `dukui-speed`'s
//! rows on them.
//!
//! The tree that boots is Ubuntu 26.04's packages and Electron's release,
//! pinned ([`crate::linux_twins`]), the twins built against them with the
//! host's compiler, `twin-drive`, and one family of fonts, the one DukUI
//! draws with (the port `noto-sans`). It boots as an initramfs on the pinned
//! Linux kernel, whose init is `linux-bench`, in QEMU here or on a lab
//! machine from the kit (`ob lab` passes it on with `--kit twins=DIR`).
//!
//! When a boot fails, look at `out/twins/serial.log`: the lines of
//! `linux-bench` and `twin-drive` say where it stopped, and a row's
//! `SPEED-FAILED` line why it was not measured.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::config::Firmware;
use crate::linux_twins::{self, ELECTRON_VERSION};
use crate::process::{self, step};
use crate::{Args, Context, Ctx, Error, Result, baseline, bench, linux_desktop, ports, qemu};

/// The files of the kit's folder.
const KERNEL: &str = "vmlinuz";
const INITRD: &str = "twins.cpio.gz";
const KIT_FILE: &str = "kit.toml";

/// The kernel command line word that has `linux-bench`, as process 1, run
/// the comparison. It is a word and not an argument after `--`, as the lab
/// appends `console=` to a kit's command line.
const TWINS_WORD: &str = "linux-bench.twins";

/// What `linux-bench` prints last.
const DONE: &str = "linux-bench: done";

/// How long the rows take on a lab machine, as dukovo-lab reads a duration.
const KIT_TIME: &str = "60m";

/// How long a boot may take here, with KVM and without.
const PATIENCE_KVM: Duration = Duration::from_hours(2);
const PATIENCE_EMULATED: Duration = Duration::from_hours(5);

/// The kernel's modules the tree loads, where they are not built in: the
/// virtual machine's graphics card, the virtual input devices, and the
/// firmware's framebuffer, which is the lab machines' screen.
const MODULES: [&str; 3] = ["virtio-gpu", "uinput", "simpledrm"];

/// The first inode numbers of the two trees in the initramfs, clear of
/// those of what `linux_init` holds and of each other.
const TREE_INO: u32 = 1000;
const OVERLAY_INO: u32 = 1_000_000;

/// The faces of the port `noto-sans` that are installed, as the port does.
const FACES: [&str; 4] = ["Regular", "Italic", "SemiBold", "Bold"];

/// Every letter comes from the one family.
const FONTS_CONF: &str = r#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <dir>/usr/share/fonts</dir>
  <cachedir>/tmp/fontconfig</cachedir>
  <match target="pattern">
    <edit name="family" mode="append" binding="weak"><string>Noto Sans</string></edit>
  </match>
</fontconfig>
"#;

/// What `ob twins` is asked to do.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    pins: bool,
    quick: bool,
    framebuffer: bool,
    rows: Option<String>,
    toolkits: Option<String>,
    kit: Option<PathBuf>,
    kernel: Option<String>,
}

pub(crate) fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    let asked = Asked {
        pins: args.flag("--pins"),
        quick: args.flag("--quick"),
        framebuffer: args.flag("--framebuffer"),
        rows: args.value("--rows")?,
        toolkits: args.value("--toolkits")?,
        kit: args.value("--kit")?.map(PathBuf::from),
        kernel: args.value("--linux-kernel")?,
    };
    args.finish()?;
    if asked.pins {
        return linux_twins::pin(ctx);
    }
    // The words are checked before an hour's build, and `twin-drive` checks
    // the names.
    let words = words(&asked)?;
    let dir = asked.kit.clone().unwrap_or_else(|| ctx.out.join("twins"));
    make_kit(ctx, &dir, asked.kernel.clone())?;
    if asked.kit.is_some() {
        step(&format!("The kit is in {}", ctx.display(&dir)));
        return Ok(());
    }
    boot(ctx, &dir, &words, asked.framebuffer)
}

/// The command line words that pass `asked` on to `linux-bench`.
fn words(asked: &Asked) -> Result<Vec<String>> {
    let mut words = Vec::new();
    if asked.quick {
        words.push(format!("{TWINS_WORD}-quick"));
    }
    for (word, list) in [("rows", &asked.rows), ("toolkits", &asked.toolkits)] {
        if let Some(list) = list {
            let plain = |c: char| c.is_ascii_lowercase() || c == '_' || c == ',';
            if list.is_empty() || !list.chars().all(plain) {
                crate::bail!("--{word} takes names with commas between them, not `{list}`");
            }
            words.push(format!("linux-bench.{word}={list}"));
        }
    }
    Ok(words)
}

/// Whether the trees of an earlier run are there, so that `ob lab` makes
/// the kit too.
pub(crate) fn was_made(ctx: &Ctx) -> bool {
    ctx.root.join(".cache/linux-twins/tree").is_dir()
}

/// Makes the kit's folder `dir`: the kernel, the initramfs and `kit.toml`.
pub(crate) fn make_kit(ctx: &Ctx, dir: &Path, kernel: Option<String>) -> Result<()> {
    step(&format!("Building the kit of the toolkit comparison, with Electron {ELECTRON_VERSION}"));
    process::create_dir(dir)?;
    let (kernel, modules) = match bench::linux_kernel(kernel)? {
        Some(kernel) => (kernel, None),
        None => {
            let pinned = baseline::fetch(ctx)?;
            (pinned.kernel, Some(pinned.modules))
        }
    };
    let tree = tree(ctx)?;
    let built = built(ctx)?;
    let overlay = overlay(ctx, &built)?;
    let init = bench::linux_bench_static(ctx)?;
    let init = std::fs::read(&init).context(|| format!("reading {}", init.display()))?;
    let mut loaded = Vec::new();
    let needed = bench::linux_modules(&kernel, modules.as_deref(), &MODULES)?;
    for (i, path) in needed.iter().enumerate() {
        let file = path.file_name().map_or_default(|name| name.to_string_lossy());
        let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
        loaded.push((format!("{i:02}-{file}"), bytes));
    }
    step("Packing the initramfs");
    let mut archive = bench::initramfs(&init, &[], &[], &loaded);
    archive.extend(bench::newc_tree_with_links(&tree, TREE_INO)?);
    archive.extend(bench::newc_tree_with_links(&overlay, OVERLAY_INO)?);
    let plain = dir.join("twins.cpio");
    std::fs::write(&plain, archive).context(|| format!("writing {}", plain.display()))?;
    process::run(ctx, Command::new("gzip").args(["-1", "-n", "-f"]).arg(&plain))?;
    let copy = dir.join(KERNEL);
    process::copy(&kernel, &copy)?;
    let file = dir.join(KIT_FILE);
    std::fs::write(&file, kit_file()).context(|| format!("writing {}", file.display()))
}

/// The kit's `kit.toml`, in the form dukovo-lab's `--kit` reads.
fn kit_file() -> String {
    format!(
        "# The toolkit comparison: `ob twins --kit` makes this folder.\n\
         kernel = \"{KERNEL}\"\n\
         initrd = \"{INITRD}\"\n\
         cmdline = \"{} linux-bench.clock=base {TWINS_WORD}\"\n\
         done = \"{DONE}\"\n\
         time = \"{KIT_TIME}\"\n",
        bench::LINUX_CMDLINE
    )
}

/// The tree that boots, but for what [`overlay`] adds: the packages that
/// run and Electron, put together once and again when a pin changes.
fn tree(ctx: &Ctx) -> Result<PathBuf> {
    let cache = ctx.root.join(".cache/linux-twins");
    let (tree, done) = (cache.join("tree"), cache.join("tree.made-from"));
    let stamp = linux_twins::made_from();
    if tree.is_dir() && std::fs::read_to_string(&done).is_ok_and(|was| was == stamp) {
        return Ok(tree);
    }
    let partial = cache.join("tree.partial");
    for stale in [&tree, &partial] {
        let _ = std::fs::remove_dir_all(stale);
    }
    linux_twins::unpack(ctx, true, &partial)?;
    let electron = linux_twins::electron(ctx)?;
    let into = partial.join("usr/lib/electron");
    step("Unpacking Electron");
    process::create_dir(&into)?;
    process::output(ctx, Command::new("unzip").arg("-q").arg(&electron).arg("-d").arg(&into))?;
    trim_electron(&into)?;
    linux_desktop::no_x_server(&partial)?;
    compile_schemas(ctx, &partial)?;
    std::fs::rename(&partial, &tree).context(|| format!("moving it to {}", tree.display()))?;
    std::fs::write(&done, stamp).context(|| format!("writing {}", done.display()))?;
    Ok(tree)
}

/// Leaves out of Electron's folder the licenses' page and the languages no
/// twin speaks.
fn trim_electron(folder: &Path) -> Result<()> {
    // The release may rename the page; it only takes room.
    let _ = std::fs::remove_file(folder.join("LICENSES.chromium.html"));
    let locales = folder.join("locales");
    let listed =
        std::fs::read_dir(&locales).context(|| format!("reading {}", locales.display()))?;
    for entry in listed {
        let entry = entry.context(|| format!("reading {}", locales.display()))?;
        if entry.file_name() != "en-US.pak" {
            let path = entry.path();
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Compiles the settings' schemas, which a package's installation would: GTK
/// reads its defaults from them.
fn compile_schemas(ctx: &Ctx, tree: &Path) -> Result<()> {
    let schemas = tree.join("usr/share/glib-2.0/schemas");
    let Some(compile) = process::find_program("glib-compile-schemas") else {
        return Err(Error::new("the GTK twin needs glib-compile-schemas for its settings")
            .hint("on Ubuntu it comes with libglib2.0-bin"));
    };
    process::output(ctx, Command::new(compile).arg(&schemas)).map(|_| ())
}

/// The GTK and Qt twins, built against a tree of all the pinned packages,
/// which is removed once they are.
fn built(ctx: &Ctx) -> Result<PathBuf> {
    let cache = ctx.root.join(".cache/linux-twins");
    let (built, done) = (cache.join("built"), cache.join("built.made-from"));
    let mut stamp = linux_twins::made_from();
    for toolkit in ["gtk", "qt"] {
        stamp.push_str(&sources(&ctx.root.join("tools/twins").join(toolkit))?);
    }
    if built.is_dir() && std::fs::read_to_string(&done).is_ok_and(|was| was == stamp) {
        return Ok(built);
    }
    let _ = std::fs::remove_file(&done);
    let sysroot = cache.join("sysroot");
    let _ = std::fs::remove_dir_all(&sysroot);
    linux_twins::unpack(ctx, false, &sysroot)?;
    for (toolkit, compiler) in [("gtk", ("CC", "cc")), ("qt", ("CXX", "c++"))] {
        step(&format!("Building twin-{toolkit} against Ubuntu's libraries"));
        let out = built.join(toolkit);
        let _ = std::fs::remove_dir_all(&out);
        process::run(ctx, &mut make_twin(ctx, toolkit, compiler, &sysroot, &out)?)?;
    }
    std::fs::remove_dir_all(&sysroot).context(|| format!("removing {}", sysroot.display()))?;
    std::fs::write(&done, stamp).context(|| format!("writing {}", done.display()))?;
    Ok(built)
}

/// `make` for the twin of `toolkit` into `out`, with the compiler
/// `variable` set to `compiler` and both it and pkg-config looking in
/// `sysroot`.
fn make_twin(
    ctx: &Ctx,
    toolkit: &str,
    (variable, compiler): (&str, &str),
    sysroot: &Path,
    out: &Path,
) -> Result<Command> {
    let Some(sysroot) = sysroot.to_str().filter(|path| !path.contains(char::is_whitespace)) else {
        crate::bail!("{}: the path to the checkout may hold no space", sysroot.display());
    };
    let libraries = format!("{sysroot}/usr/lib/x86_64-linux-gnu");
    let mut make = Command::new("make");
    make.arg("-C")
        .arg(ctx.root.join("tools/twins").join(toolkit))
        .arg(format!("OUT={}", out.display()))
        .arg(format!("{variable}={compiler} --sysroot={sysroot}"))
        // Before the host compiler's own folders, whose C++ library is
        // older than the one the toolkits need.
        .arg(format!("LDFLAGS=-L{libraries} -Wl,-rpath-link={libraries}"))
        .env("PKG_CONFIG_SYSROOT_DIR", sysroot)
        .env("PKG_CONFIG_LIBDIR", format!("{libraries}/pkgconfig:{sysroot}/usr/share/pkgconfig"))
        .env_remove("PKG_CONFIG_PATH");
    Ok(make)
}

/// The names and the text of the files in `folder`, in the order of their
/// names.
fn sources(folder: &Path) -> Result<String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))? {
        files.push(entry.context(|| format!("reading {}", folder.display()))?.path());
    }
    files.sort();
    let mut all = String::new();
    for file in files {
        let bytes = std::fs::read(&file).context(|| format!("reading {}", file.display()))?;
        all.push_str(&file.to_string_lossy());
        all.push_str(&String::from_utf8_lossy(&bytes));
    }
    Ok(all)
}

/// What is added to the tree: the programs, the Electron twin, the fonts and
/// their configuration, and the account that runs them.
fn overlay(ctx: &Ctx, built: &Path) -> Result<PathBuf> {
    let overlay = ctx.out.join("twins-overlay");
    let _ = std::fs::remove_dir_all(&overlay);
    let program = drive_static(ctx)?;
    for (from, name) in [
        (program, "twin-drive"),
        (built.join("gtk/twin-gtk"), "twin-gtk"),
        (built.join("qt/twin-qt"), "twin-qt"),
    ] {
        process::copy(&from, &overlay.join("usr/bin").join(name))?;
    }
    let app = ctx.root.join("tools/twins/electron");
    let listed = std::fs::read_dir(&app).context(|| format!("reading {}", app.display()))?;
    for entry in listed {
        let entry = entry.context(|| format!("reading {}", app.display()))?;
        let to = overlay.join("usr/share/twins/electron").join(entry.file_name());
        process::copy(&entry.path(), &to)?;
    }
    let fonts = noto_sans(ctx)?;
    for face in FACES {
        let file = format!("NotoSans-{face}.ttf");
        process::copy(&fonts.join(&file), &overlay.join("usr/share/fonts/noto-sans").join(&file))?;
    }
    for (path, text) in [
        ("etc/fonts/fonts.conf", FONTS_CONF),
        ("etc/passwd", "root:x:0:0:root:/root:/bin/sh\n"),
        ("etc/group", "root:x:0:\n"),
    ] {
        let path = overlay.join(path);
        if let Some(folder) = path.parent() {
            process::create_dir(folder)?;
        }
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    }
    Ok(overlay)
}

/// The folder of the faces of the port `noto-sans`, whose files DukUI draws
/// with.
fn noto_sans(ctx: &Ctx) -> Result<PathBuf> {
    let recipe = ports::recipes(ctx)?.into_iter().find(|(recipe, _)| recipe.name == "noto-sans");
    let (recipe, _) = recipe.ok_or_else(|| Error::new("there is no port noto-sans"))?;
    let source = ports::fetch_source(ctx, &recipe)?;
    let source = source.ok_or_else(|| Error::new("the port noto-sans has no source"))?;
    Ok(source.join("fonts/NotoSans/hinted/ttf"))
}

/// Builds `twin-drive` as a static program, which runs beside whatever
/// libraries the tree brings.
fn drive_static(ctx: &Ctx) -> Result<PathBuf> {
    step("Building twin-drive as a static program");
    let target = ctx.target.join("linux-guest");
    let mut cargo = process::cargo(ctx);
    cargo
        .args(["build", "--quiet", "--release", "-p", "twin-drive"])
        .args(["--target", "x86_64-unknown-linux-gnu"])
        .env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-C target-feature=+crt-static");
    process::run(ctx, &mut cargo)?;
    Ok(target.join("x86_64-unknown-linux-gnu/release/twin-drive"))
}

/// QEMU's arguments for the kit in `dir`: 4 CPUs, 4 GB, and a screen of 1920
/// by 1080 that is a virtio card's, or with `ovmf` the framebuffer the
/// firmware sets up on a standard VGA card, as on a lab machine.
fn qemu_args(dir: &Path, words: &[String], kvm: bool, ovmf: Option<(&Path, &Path)>) -> Vec<String> {
    let mut args: Vec<String> =
        ["-machine", "q35", "-smp", "4", "-m", "4G", "-display", "none"].map(String::from).into();
    args.extend(["-serial", "stdio", "-monitor", "none", "-no-reboot"].map(String::from));
    args.extend(if kvm {
        ["-enable-kvm", "-cpu", "host"].map(String::from).to_vec()
    } else {
        ["-cpu", "max"].map(String::from).to_vec()
    });
    match ovmf {
        Some((code, vars)) => {
            for (file, readonly) in [(code, ",readonly=on"), (vars, "")] {
                args.push("-drive".into());
                args.push(format!("if=pflash,format=raw{readonly},file={}", file.display()));
            }
            let vga = ["-vga", "none", "-device", "VGA,xres=1920,yres=1080"];
            args.extend(vga.map(String::from));
        }
        None => {
            let card = ["-vga", "none", "-device", "virtio-gpu-pci,xres=1920,yres=1080"];
            args.extend(card.map(String::from));
        }
    }
    let mut cmdline = format!("{} {TWINS_WORD}", bench::LINUX_CMDLINE);
    for word in words {
        cmdline.push(' ');
        cmdline.push_str(word);
    }
    args.push("-kernel".into());
    args.push(dir.join(KERNEL).display().to_string());
    args.push("-initrd".into());
    args.push(dir.join(INITRD).display().to_string());
    args.push("-append".into());
    args.push(cmdline);
    args
}

/// Whether a line of the console is one of the rows' or says where the boot
/// is.
fn shown(line: &str) -> bool {
    ["SPEED", "twin-drive:", "linux-bench:"].iter().any(|start| line.starts_with(start))
}

/// Boots the kit in `dir` and prints the rows' lines, to the last.
fn boot(ctx: &Ctx, dir: &Path, words: &[String], framebuffer: bool) -> Result<()> {
    let kvm = qemu::kvm_available();
    if !kvm {
        eprintln!("    No KVM: QEMU emulates, so the rows show that they run and no more.");
    }
    let ovmf =
        if framebuffer { Some(qemu::prepare_ovmf(ctx, Firmware::Uefi, "twins")?) } else { None };
    let ovmf = ovmf.as_ref().map(|(code, vars)| (code.as_path(), vars.as_path()));
    step("Booting the toolkit comparison");
    let mut qemu = Command::new("qemu-system-x86_64");
    qemu.args(qemu_args(dir, words, kvm, ovmf)).stdin(Stdio::null()).stdout(Stdio::piped());
    let mut child = qemu.spawn().context(|| "running qemu-system-x86_64".into())?;
    let log_path = dir.join("serial.log");
    let patience = if kvm { PATIENCE_KVM } else { PATIENCE_EMULATED };
    let outcome = follow(&mut child, &log_path, patience);
    // It has ended already when the machine powered off.
    let _ = child.kill();
    let _ = child.wait();
    outcome.map_err(|why| {
        Error::new(format!("{why}; the console's log is {}", ctx.display(&log_path)))
    })
}

/// Prints the lines of `child`'s console that are [`shown`] until the last,
/// and keeps them all at `log`.
fn follow(
    child: &mut std::process::Child,
    log: &Path,
    patience: Duration,
) -> std::result::Result<(), String> {
    let out = child.stdout.take().ok_or("QEMU has no standard output")?;
    let mut file = std::fs::File::create(log).map_err(|err| format!("{}: {err}", log.display()))?;
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).split(b'\n').map_while(std::io::Result::ok) {
            if send.send(String::from_utf8_lossy(&line).trim_end().to_owned()).is_err() {
                break;
            }
        }
    });
    let until = Instant::now() + patience;
    let mut rows_done = false;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let line = lines.recv_timeout(left).map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => format!("the rows did not end in {patience:?}"),
            mpsc::RecvTimeoutError::Disconnected => format!("QEMU ended before `{DONE}`"),
        })?;
        writeln!(file, "{line}").map_err(|err| format!("{}: {err}", log.display()))?;
        if shown(&line) {
            println!("{line}");
        }
        rows_done |= line == "twin-drive: done";
        if line == DONE {
            return rows_done.then_some(()).ok_or_else(|| "twin-drive did not finish".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for_goes_to_linux_bench_as_words() {
        let asked = Asked {
            quick: true,
            rows: Some("idle,typing".into()),
            toolkits: Some("qt".into()),
            ..Asked::default()
        };
        assert_eq!(
            words(&asked).unwrap(),
            ["linux-bench.twins-quick", "linux-bench.rows=idle,typing", "linux-bench.toolkits=qt"]
        );
        for wrong in ["", "a b", "x=1"] {
            let asked = Asked { rows: Some(wrong.into()), ..Asked::default() };
            assert!(words(&asked).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_kit_names_its_files_and_the_word_that_starts_the_rows() {
        let kit: toml::Table = toml::from_str(&kit_file()).unwrap();
        assert_eq!(kit["kernel"].as_str(), Some(KERNEL));
        assert_eq!(kit["initrd"].as_str(), Some(INITRD));
        let cmdline = kit["cmdline"].as_str().unwrap();
        assert!(cmdline.contains("console=ttyS0") && cmdline.ends_with(TWINS_WORD), "{cmdline}");
        assert!(!cmdline.contains(" -- "));
        assert_eq!(kit["done"].as_str(), Some(DONE));
    }

    #[test]
    fn the_machine_has_one_screen_of_1920_by_1080() {
        let dir = Path::new("/kit");
        let args = qemu_args(dir, &["linux-bench.twins-quick".into()], false, None);
        let line = args.join(" ");
        assert!(line.contains("-smp 4 -m 4G"), "{line}");
        assert!(line.contains("-vga none -device virtio-gpu-pci,xres=1920,yres=1080"), "{line}");
        assert!(line.ends_with("linux-bench.twins linux-bench.twins-quick"), "{line}");
        let firmware = (Path::new("/code"), Path::new("/vars"));
        let line = qemu_args(dir, &[], true, Some(firmware)).join(" ");
        assert!(line.contains("readonly=on,file=/code") && line.contains("-enable-kvm"));
        assert!(line.contains("-device VGA,xres=1920,yres=1080"), "{line}");
        assert!(!line.contains("virtio-gpu"), "{line}");
    }

    #[test]
    fn the_rows_and_the_boots_lines_are_shown() {
        assert!(shown("SPEED idle.qt wakes 0 times"));
        assert!(shown("SPEED-FAILED idle.qt gone"));
        assert!(shown(DONE));
        assert!(!shown("[    1.0] Linux version"));
    }
}
