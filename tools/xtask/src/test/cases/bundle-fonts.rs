// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bundle brings fonts for every program (ADR 1313). Alice signs in, as
//! the owner, and starts the desktop with the terminal. A second disk has the
//! folder of a bundle with one small font of Arabic. The host has two words
//! printed of as many letters, which no font of the image has, each in a color
//! of its own, and compares what the screen shows of them: signs that
//! stand for a missing letter are the same in both, and letters are not.
//!
//! - without the bundle the two look alike;
//! - she packs the bundle, which signs it with her developer key. For her
//!   alone it is refused, and an administrator installs it for everyone;
//! - an app in its sandbox sees the font in that folder, cannot write there
//!   and sees nothing else of the bundle;
//! - a terminal that starts then shows letters;
//! - the bundle is removed while that terminal runs: it goes on, and so does
//!   the app, which sees no such folder any more.
//!
//! Not checked here: the titles of windows, the sign-in screen and an app of
//! DukUI, whose letters no color tells apart on a screen. Their host tests
//! draw them with the same list of folders.

use std::collections::BTreeSet;

use super::super::*;
use super::desktop_terminal::{alice_signs_in_to_the_terminal, window_shows};
use super::desktop_windows::{CARD_AND_TABLET, REST, point};
use super::help_session::as_root;
use crate::screen::Image;

const LABEL: &str = "LETTERS";

/// Where Spark mounts the disk, which comes after the root's.
const VOLUME: &str = "/volumes/vdb";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: BUNDLE_FONTS_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "bundle-fonts",
    about: "a bundle brings fonts for every program (ADR 1313): a font of Arabic is packed and signed with alice's developer key, refused for her alone and installed for everyone by an administrator; an app in its sandbox sees the folder of fonts and cannot write there; the terminal shows signs for missing letters before and letters after; the bundle is removed while the terminal and the app run, and both go on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: bundle_fonts,
    disks: DISKS,
    second: None,
};

/// The font, a part of Noto Sans Arabic.
const FONT: &str = "userspace/programs/dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf";

const MANIFEST: &str = r#"{
  "manifest_version": 2,
  "id": "org.example.letters",
  "name": "Letters",
  "summary": "Fonts for Arabic.",
  "version": "1.0.0",
  "publisher": { "name": "alice" },
  "license": "OFL-1.1",
  "requires_os": "1.0",
  "architectures": ["x86_64"],
  "programs": {},
  "icon": "resources/icon.svg",
  "entries": { "fonts": { "folder": "fonts" } }
}
"#;

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><path d="M8 8h32v32H8z"/></svg>
"#;

/// The app's command: what it sees of the fonts, whether it can write there,
/// and whether it sees the rest of the bundle. It says so again once a line
/// comes.
const LOOKS: &str = "#!/bin/sh\\nF=/applications/.fonts\\nlooks() { echo fonts $(ls \
                     $F/org.example.letters 2>/dev/null); touch $F/x \
                     $F/org.example.letters/x 2>/dev/null; echo wrote $?; cat \
                     /applications/letters/manifest.json >/dev/null 2>&1; echo rest $?; }\\n\
                     looks\\nread line\\nlooks\\n";

/// Two words of four letters each, teh marbuta and hamza, in UTF-8 as
/// `printf` takes it, with a space after each letter so that none joins the
/// next. The image's Noto Sans Math has the letters that formulas use, seen
/// and meem among them, and neither of these.
const WORDS: [&str; 2] = ["\\330\\251 ", "\\330\\241 "];

/// How long the screen may take to show a line.
const PATIENCE: Duration = Duration::from_secs(30);

/// Makes the disk: the folder of the bundle, unpacked.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.target.join("bundle-fonts/letters");
    for inside in ["fonts", "resources"] {
        let inside = folder.join(inside);
        std::fs::create_dir_all(&inside)
            .map_err(|err| format!("making {}: {err}", inside.display()))?;
    }
    let failed = |err: std::io::Error| format!("filling {}: {err}", folder.display());
    std::fs::write(folder.join("manifest.json"), MANIFEST).map_err(failed)?;
    std::fs::write(folder.join("resources/icon.svg"), ICON).map_err(failed)?;
    std::fs::copy(ctx.root.join(FONT), folder.join("fonts/arabic.ttf")).map_err(failed)?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-C"]).arg(path).arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let mut copy = std::process::Command::new("mcopy");
    host_tool(copy.arg("-s").arg("-i").arg(path).arg(&folder).arg("::/")).map(drop)
}

/// The places that `image` shows in red, or else in green, from the first
/// column and row of them on: the shape of a word. The words are in the left
/// half of the screen, and the window's red button to close it is in the
/// other. A color counts from less than the soft edges of a letter have,
/// which are a little brighter in green than in red.
fn shape(image: &Image, red: bool) -> BTreeSet<(usize, usize)> {
    let is_its = |&(x, y): &(usize, usize)| {
        let [r, g, b] = image.pixel(x, y);
        let (its, other) = if red { (r, g) } else { (g, r) };
        its > 130 && other < 60 && b < 60
    };
    let places = (0..image.height).flat_map(|y| (0..image.width / 2).map(move |x| (x, y)));
    let places: Vec<_> = places.filter(is_its).collect();
    let left = places.iter().map(|(x, _)| *x).min().unwrap_or_default();
    let top = places.iter().map(|(_, y)| *y).min().unwrap_or_default();
    places.into_iter().map(|(x, y)| (x - left, y - top)).collect()
}

/// Has the shell in front print the two words, and waits until the screen
/// shows them as `letters`, or as signs for missing ones.
fn words_are(vm: &mut Vm, letters: bool) -> Result<(), String> {
    let [teh, hamza] = WORDS.map(|letter| letter.repeat(4));
    vm.type_text(&format!(
        "clear; printf '\\033[38;2;255;0;0m{teh}\\n\\033[38;2;0;255;0m{hamza}\\033[0m\\n'; logger \
         printed now\n"
    ))?;
    vm.expect("alice: printed now")?;
    let until = Instant::now() + PATIENCE;
    loop {
        let image = vm.screenshot()?;
        let (teh, hamza) = (shape(&image, true), shape(&image, false));
        let differ = teh != hamza && !teh.is_empty() && !hamza.is_empty();
        if differ == letters {
            return Ok(());
        }
        if Instant::now() >= until {
            let (teh, hamza) = (teh.len(), hamza.len());
            return Err(format!("the words show with {teh} and {hamza} pixels: letters {differ}"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Starts the desktop with a terminal in front.
fn desktop(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", "clear; desktop terminal; echo \"desktop $?\"")?;
    window_shows(vm)?;
    point(vm, REST)
}

fn bundle_fonts(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_signs_in_to_the_terminal(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    desktop(vm)?;
    words_are(vm, false)?;
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;

    // Every file of that disk counts as a program's, and a bundle of fonts
    // has none.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; cp -r {VOLUME}/letters .; find letters -type f -exec chmod 644 {{}} +; \
             bundle pack letters -o letters.dkv > /dev/null; bundle install --yes letters.dkv"
        ),
    )?;
    vm.expect_screen(&["brings fonts, which are installed for everyone"])?;
    let install = as_root("bundle install --for-everyone --yes letters.dkv");
    answer_prompt(vm, "$", &format!("clear; {install} | tail -1"))?;
    vm.expect_screen(&["installed org.example.letters 1.0.0, for everyone"])?;

    // An app that waits in its sandbox while the bundle goes.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle new org.example.looks looks > /dev/null; printf '{LOOKS}' > \
             looks/bin/looks; chmod 755 looks/bin/looks; bundle pack looks -o looks.dkv > \
             /dev/null; bundle install --yes looks.dkv | tail -1; mkfifo line; looks < line > \
             said & exec 3> line; sleep 3; cat said"
        ),
    )?;
    vm.expect_screen(&["fonts arabic.ttf index", "wrote 1", "rest 1"])?;

    desktop(vm)?;
    words_are(vm, true)?;
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join("bundle-fonts.ppm"))?;
    let remove = as_root("bundle remove --for-everyone org.example.letters");
    vm.type_text(&format!("{remove}; logger removed $?\n"))?;
    vm.expect_anywhere("alice: removed 0")?;
    // This terminal has the font for as long as it runs, or gets on without
    // it: either way it draws.
    vm.type_text("clear; logger goes on\n")?;
    vm.expect("alice: goes on")?;
    window_shows(vm)?;
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;
    answer_prompt(vm, "$", "clear; echo on >&3; sleep 1; tail -3 said")?;
    vm.expect_screen(&["fonts", "wrote 1", "rest 1"])?;
    vm.expect_screen_without("arabic.ttf")?;

    desktop(vm)?;
    words_are(vm, false)?;
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])
}
