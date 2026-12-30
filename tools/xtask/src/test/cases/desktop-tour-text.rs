// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tour of the Text editor on the whole desktop, which keeps a picture of
//! each surface to be laid beside its drawing. It checks nothing, and is not
//! a part of the tests: `./ob test boot desktop-tour-text` writes its
//! pictures to out/tour-text, as NAME.ppm.

use super::super::*;
use super::dukui_window::{LABEL, VOLUME};
use super::session_prompts::rest_of_line;
use super::session_sign_in::powers_off;

/// The script the desktop runs. `shot` asks the host for a picture and gives
/// it the time to take it. What is not found is said, and the tour goes on.
pub const SCRIPT: &str = r##"D=/volumes/vdb
L=/devices/kmsg
A=org.dukovo.text
F=$HOME/driver.said
X=$HOME/shop
says() { echo "tour-text: $*" >$L; }
shot() { sleep 1.5; says "shot $1"; sleep 2.5; }
at_once() { says "shot $1"; sleep 2; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 16 ] && { says "missed $*"; cat $F >$L; return 1; }; sleep 0.5; done; }
keys() { $D/dukui-driver keys "$@" >$F 2>&1 || cat $F >$L; sleep 0.5; }
at() { $D/dukui-driver pointer $1 $2 >$F 2>&1; sleep 0.3; }
types() { retried type "$@"; }
started() { n=0; until pgrep -x text-editor >/dev/null && $D/dukui-driver wait $A 10 >$F 2>&1; do n=$((n + 1)); [ $n -gt 8 ] && { says 'missed the menu'; return; }; keys super; sleep 2; types 'Text editor'; sleep 2; keys enter; sleep 3; done; sleep 2; }
opens() { started; text-editor "$@" >$L 2>&1 & retried wait $A 60; sleep 3; }
gone() { pkill -x text-editor; n=0; while pgrep -x text-editor >/dev/null; do n=$((n + 1)); [ $n -gt 40 ] && break; sleep 0.5; done; rm -rf $HOME/.local/share/org.dukovo.text; sleep 1; }
look() { echo "{$BASE${1:+,$1}}" >$HOME/.config/windowd.next; mv $HOME/.config/windowd.next $HOME/.config/windowd.json; sleep 4; }
service() { printf '#:schema service.json\nservice_version = 3\ndiscription = "The shop"\nprogram = "/applications/shop/bin/serve"\narguments = ["--port", "8080"]\naccount = "shop"\n\n[ready]\nwhen = "started"\ntimeout = 30\n\n[stop]\ntimeout = "30"\n\n[logs]\nfiles = ["/applications/shop/logs/*.log"]\nkeep = 7\n' >$X/web.toml; }
colors() { printf '{\n  "name": "evening",\n  "colors": {\n    "window": "#1B2D47",\n    "accent": "#6FB6F5",\n    "accent-strong": "#2F6FB5",\n    "text": "#E8F1FC"\n  },\n  "buttons": {\n    "edge": "accent",\n    "radius": 4.0\n  }\n}\n' >$X/colors.json; }
all() { service; colors; opens "$X/web.toml" "$X/colors.json" "$X/Lake trip.md" $X/Groceries.txt; }
menu() { retried click popup-button "$1"; }
does() { keys ctrl+shift+p; types "$1"; sleep 1; keys enter; sleep 1; }
BASE='"locale":{"languages":["en-US"]},"region":{"formats":"en-US","hours":"12"},"session":{"lock_after":0},"at_sign_in":[]'
cd $HOME
mkdir -p $X
cp $D/service.json $X/
printf '# Lake trip\n\nLeave Friday after four. Bring the **blue** tent, not the green one.\n\n## To pack\n\n- [x] Duke'"'"'s bed\n- [x] The small stove\n- [ ] A map, [the paper one](map.md)\n' >"$X/Lake trip.md"
printf 'Milk\nBread\nThe good butter\n' >$X/Groceries.txt

all
shot 01-tabs
keys ctrl+tab
sleep 1
does 'List of what is wrong'
shot 01-list
keys ctrl+home
keys down down down down down
keys ctrl+f1
shot 01-says
keys esc
types '# '
at_once 01-not-saved
keys ctrl+z

keys ctrl+tab
sleep 1
keys ctrl+f
types accent
shot 04-find
keys ctrl+h
shot 04-replace
keys esc
keys ctrl+g
shot 04-go-to
keys esc

keys ctrl+shift+tab
sleep 1
for name in File Edit View; do menu $name; shot 05-$name; keys esc; done
menu Edit
retried click menu-item Lines
shot 05-lines
keys esc esc
shot 05-after-lines
for name in UTF-8 LF; do menu $name; shot 05-foot-$name; keys esc; done
menu UTF-8
shot 05-foot-again
keys esc
retried click popup-button TOML: service.json
shot 05-foot-kind
keys esc
retried click popup-button 4 spaces
shot 05-foot-indent
keys esc

at 420 80
$D/dukui-driver windows >$L 2>&1
keys ctrl+shift+p
types Move Tab to New Window
sleep 1
keys enter
shot 11-pulled-out
keys ctrl+shift+p
types Merge All Windows
sleep 1
keys enter
shot 11-merged
keys ctrl+comma
shot 07-preferences
keys esc
gone

n=0; while [ $n -lt 220 ]; do n=$((n + 1)); echo "2026-12-26 09:40:02 INFO  web: GET /basket 200 in $n ms"; done >$X/shop.log
printf '2026-12-26 09:40:31 WARN  stock: 3 tries to reach db.example\n2026-12-26 09:40:58 ERROR stock: gave up after 5 tries\n' >>$X/shop.log
opens $X/shop.log
does Follow
sleep 1
shot 06-follow
at 640 300
$D/dukui-driver scroll up 20 >$F 2>&1
echo '2026-12-26 09:41:15 INFO  web: GET / 200 in 4 ms' >>$X/shop.log
shot 06-new-lines
truncate -s 3G $X/access.log
opens $X/access.log
shot 06-part
keys esc
printf 'caf\351 and more\n' >$X/old.txt
printf 'KEY=1\n' >$X/.env
head -c 4000 /system/commands/sh >$X/thing.bin
printf 'a\342\200\213b\342\200\256c\n' >$X/hidden.txt
for file in old.txt .env thing.bin hidden.txt; do opens $X/$file; shot 06-bar-${file#.}; done
gone

opens /system/settings/ssh/sshd_config
shot 02-system
keys ctrl+end
types 'PasswordAuthentication nope'
sleep 2
shot 02-mistake
keys ctrl+s
sleep 4
shot 02-stopped
keys esc
gone

for set in 'light|"look":{"theme":"light"}' 'contrast|"look":{"theme":"high-contrast"}' 'largest|"look":{"size":"largest"}'; do
  tag=${set%%|*}
  look "${set#*|}"
  all
  keys ctrl+tab
  sleep 1
  does 'List of what is wrong'
  shot 09-$tag
  menu Edit
  shot 09-$tag-edit
  keys esc
  keys ctrl+f
  types port
  shot 09-$tag-find
  keys esc
  gone
done

BASE='"locale":{"languages":["ar"]},"session":{"lock_after":0},"at_sign_in":[]'
look
all
keys ctrl+tab
sleep 1
shot 10-arabic
keys ctrl+f
types port
shot 10-arabic-find
gone
says 'done'
"##;

/// The notice of the first time is as if it had shown.
pub const FILES: &str = "cd \"$HOME\"\nmkdir -p .config .local/state/desktopd\n\
    echo '{\"locale\":{\"languages\":[\"en-US\"]},\"region\":{\"formats\":\"en-US\",\"hours\":\"12\"},\
    \"session\":{\"lock_after\":0},\"at_sign_in\":[]}' >.config/windowd.json\n\
    : >.local/state/desktopd/first-time\n";

/// The files of the tour on the disk of test programs, made in `folder`.
pub fn files(ctx: &Ctx, folder: &Path) -> Result<Vec<PathBuf>, String> {
    let schema = std::fs::read_to_string(ctx.root.join("userspace/schemas/service.json"))
        .map_err(|err| format!("reading the schema of services: {err}"))?;
    [("tour.sh", SCRIPT), ("files.sh", FILES), ("service.json", &schema)]
        .into_iter()
        .map(|(name, text)| {
            let file = folder.join(name);
            std::fs::write(&file, text)
                .map_err(|err| format!("writing {}: {err}", file.display()))?;
            Ok(file)
        })
        .collect()
}

pub const CASE: Case = Case {
    name: "desktop-tour-text",
    about: "a tour that keeps pictures of the Text editor",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1280,yres=760",
        "-device",
        "virtio-tablet-pci,display=gpu0",
    ],
    script: tour,
    disks: &[
        Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
        Disk { fat: DUKUI_DOCUMENTS_FILES, ..dukui_files_disk(128 * 1024, LABEL) },
    ],
    second: None,
};

fn tour(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/files.sh; echo \"files $?\""))?;
    vm.expect_screen(&["files 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; env WINDOWD_TEST_DESKTOPD=1 XDG_SESSION_ID=1 {VOLUME}/windowd \
             sh {VOLUME}/tour.sh 2>~/windowd.said; echo \"desktop $?\""
        ),
    )?;
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-text");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    while vm.expect_first(&["tour-text: shot ", "tour-text: done"])? == 0 {
        let name = rest_of_line(vm)?;
        println!("    {name}");
        vm.keep_screen(&folder.join(format!("{name}.ppm")))?;
    }
    powers_off(vm)
}
