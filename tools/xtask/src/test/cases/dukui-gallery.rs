// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget gallery under a window server. alice signs in and starts a
//! window server built for test images, as the `dukui-widgets` test does,
//! and runs a script as the desktop's command. The script starts the
//! gallery and asks it for the names of its pages (`--pages`). For each it
//! clicks the page's row in the sidebar with the driver (`dukui-driver`)
//! and finds the page's heading; the app must still have the keyboard
//! after each. Alt+F4 closes it, and it ends well. No picture is taken.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_of};

/// The programs on the test's disk.
const PACKAGES: [&str; 3] = ["windowd", "dukui-driver", "dukui-gallery"];

/// The script the desktop runs. A page's row and heading carry its title,
/// which `title` gives for each name. A name it does not know ends the
/// script, so a new page is added here too.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
F=${XDG_RUNTIME_DIR:-/tmp}/dukui-gallery.found
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-gallery: no $*" >$L; cat $F >$L; exit 1; fi; sleep 0.5; done; cat $F >$L; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q "^\* [0-9]* $1 "; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-gallery: $1 has no keyboard" >$L; $D/dukui-driver windows >$L 2>&1; exit 1; fi; sleep 0.5; done; }
title() { case $1 in
  welcome) echo Welcome ;;
  buttons) echo Buttons ;;
  text) echo Text ;;
  fields) echo Fields ;;
  code) echo Editor of code ;;
  reading) echo Text to read ;;
  choices) echo Choices ;;
  sliders) echo Sliders and progress ;;
  display) echo Display ;;
  numbers) echo Numbers and plates ;;
  charts) echo Charts ;;
  lists) echo Lists ;;
  files) echo File views ;;
  containers) echo Containers ;;
  work) echo Work and Time ;;
  bars) echo Bars and overlays ;;
  drawing) echo Drawing ;;
  games) echo Games ;;
  *) return 1 ;;
esac; }
echo 'dukui-gallery: start' >$L
$D/dukui-gallery >$L 2>&1 &
P=$!
$D/dukui-driver wait org.dukovo.DukuiGallery 60 >$L 2>&1
focused org.dukovo.DukuiGallery
# The gallery opens on its first page, so a click on that row shows
# something only after another page.
retried click item Buttons
for page in $($D/dukui-gallery --pages); do
  name=$(title $page) || { echo "dukui-gallery: no title for $page" >$L; exit 1; }
  retried click item $name
  retried find heading $name
  focused org.dukovo.DukuiGallery
  echo "dukui-gallery: page $page" >$L
done
# Pictures of what stands over a page, for the drawings' sake.
shot() { sleep 2; echo "dukui-gallery: shot $1" >$L; sleep 3; }
over() { shot "$1"; $D/dukui-driver keys esc >$L 2>&1; sleep 1; }
try() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 20 ] && { echo "dukui-gallery: missed $*" >$L; cat $F >$L; return 1; }; sleep 0.5; done; }
$D/dukui-driver keys super+up >$L 2>&1; sleep 2
for page in $($D/dukui-gallery --pages); do
  retried click item $(title $page)
  shot page-$page
done
retried click item Buttons
try click popup-button More; over menu
try click popup-button Print Options; over entries
retried click item Bars and overlays
try click popup-button Details; over popover
try click button Delete Item; over question
try click button Rename Item…; over rename
try click button Copy Link; shot toast
try click button Show the hint; shot hint
echo 'dukui-gallery: shot done' >$L
echo 'dukui-gallery: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait $P
echo "dukui-gallery: closed $?" >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_GALLERY_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-gallery",
    about: "the DukUI widget gallery under a window server: a click on each page's row in the sidebar shows that page's heading and the app stays up; Alt+F4 closes the window",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_gallery,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_of(ctx, disk, path, &PACKAGES, SCRIPT, &[])
}

/// The page names the gallery has, in the sidebar's order.
const PAGES: [&str; 18] = [
    "welcome",
    "buttons",
    "text",
    "fields",
    "code",
    "reading",
    "choices",
    "sliders",
    "display",
    "numbers",
    "charts",
    "lists",
    "files",
    "containers",
    "work",
    "bars",
    "drawing",
    "games",
];

fn dukui_gallery(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    for page in PAGES {
        vm.expect_anywhere(&format!("dukui-gallery: page {page}"))?;
    }

    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    loop {
        vm.expect("dukui-gallery: shot ")?;
        let name = super::session_prompts::rest_of_line(vm)?;
        if name == "done" {
            break;
        }
        println!("    {name}");
        vm.keep_screen(&folder.join(format!("{name}.ppm")))?;
    }

    // The window is closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-gallery: close")?;
    vm.expect_anywhere("dukui-gallery: closed 0")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_has_a_title_for_each_page() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        for page in PAGES {
            assert!(SCRIPT.contains(&format!("  {page}) echo ")), "{page}");
        }
    }

    /// The driver looks for a role or a title that is not there until its
    /// time is up.
    #[test]
    fn the_script_looks_for_roles_and_titles_that_are_there() {
        const TREE: &str = include_str!("../../../../../userspace/programs/reading/src/tree.rs");
        const WORDS: &str = include_str!(
            "../../../../../userspace/programs/dukui/dukui-gallery/i18n/en-US/main.ftl"
        );
        let roles = TREE.split("pub enum Role {").nth(1).and_then(|rest| rest.split('}').next());
        let roles = roles.expect("the tree's roles");
        for (role, kind) in [("click item ", "    Item,\n"), ("find heading ", "    Heading,\n")] {
            assert!(SCRIPT.contains(&format!("retried {role}")) && roles.contains(kind), "{role}");
        }
        let named = WORDS.lines().filter_map(|line| line.strip_prefix("page-name-"));
        let named = named.filter_map(|line| line.split(' ').next());
        assert_eq!(named.collect::<Vec<_>>(), PAGES, "the pages of the gallery");
        for page in PAGES {
            let title = SCRIPT.split(&format!("  {page}) echo ")).nth(1).expect("a title");
            let title = title.split(" ;;").next().expect("the title ends");
            assert!(WORDS.contains(&format!("= {title}\n")), "{title}");
        }
    }
}
