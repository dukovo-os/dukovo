// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const ROOT: &str = "0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11";
const VERSION: &str = "1.2.0";

/// The kernel's line for `request`, from an image of version 1.2.0 whose
/// flags are `flags`.
fn line(request: &Request, flags: &str) -> String {
    kernel_line(request, flags, Some(VERSION))
}

fn slot(word: &str, slot: &str, quiet: bool, console: &str, machine: &str) -> Request {
    slot_start(&SlotStart { word, root: ROOT, slot, quiet, console, machine_flags: machine })
}

// Each expectation below is the line GRUB's menu makes for the same inputs,
// written out from the commands of `menu.cfg`, `rescue.cfg` and `live.cfg.in`
// (GRUB puts the kernel's file name before the first word, which the stub
// does not), and then the stub's: the same words, with `loader=dukovo` and
// `image=1.2.0` added at the end of what comes before the image's flags.

#[test]
fn command_line_order() {
    // `multiboot2 .../radix $2 root=UUID=${dukovo_root} slot=$1 panic=10 $3
    // ${dukovo_console} ${slot_flags} ${dukovo_cmdline}`, with `quiet`, the
    // console's flag with the leading space GRUB drops, the slot's flags and
    // a lone `--` in the machine's.
    let request = slot("", "a", true, " console=ttyS0", "nokaslr -- /system/commands/spark -v");
    assert_eq!(
        line(&request, "slot-flag=1"),
        format!(
            "root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0 loader=dukovo image=1.2.0 \
             slot-flag=1 nokaslr -- /system/commands/spark -v"
        )
    );
    // The same with nothing to add: a release's slot flags are empty, and
    // so are many machines' flags.
    assert_eq!(
        line(&slot("", "b", true, "", ""), ""),
        format!("root=UUID={ROOT} slot=b panic=10 quiet loader=dukovo image=1.2.0")
    );
    // The entry's word comes first, and `quiet` goes when the entry gives
    // none: `dukovo_start "$slot" startup-trouble ""`.
    assert_eq!(
        line(&slot("startup-trouble", "a", false, "console=tty0", "x=1"), "f=2"),
        format!(
            "startup-trouble root=UUID={ROOT} slot=a panic=10 console=tty0 loader=dukovo \
             image=1.2.0 f=2 x=1"
        )
    );
    assert_eq!(
        line(&slot("fallback=b", "a", true, "", "x=1"), ""),
        format!("fallback=b root=UUID={ROOT} slot=a panic=10 quiet loader=dukovo image=1.2.0 x=1")
    );
    assert_eq!(
        line(&slot("firmware-from=a", "b", true, "", ""), ""),
        format!("firmware-from=a root=UUID={ROOT} slot=b panic=10 quiet loader=dukovo image=1.2.0")
    );

    // A `given` try: `dukovo_start "$slot" "trial=$n" "$options" "" given`
    // has `$options` where the console, the slot's flags and the machine's
    // go, and the image's flags stay out.
    let request = trial_start("7", ROOT, "b", "loglevel=7  selftest=fuzz");
    assert_eq!(
        line(&request, "slot-flag=1"),
        format!(
            "trial=7 root=UUID={ROOT} slot=b panic=10 loglevel=7 selftest=fuzz loader=dukovo \
             image=1.2.0"
        )
    );

    // Rescue (`rescue.cfg`): `radix live rescue=${dukovo_root}
    // ${dukovo_console} ${dukovo_cmdline}`, with `live` the image's flag.
    let request = rescue_start(ROOT, " console=ttyS0", "nokaslr");
    assert_eq!(
        line(&request, "live"),
        format!("loader=dukovo image=1.2.0 live rescue={ROOT} console=ttyS0 nokaslr")
    );
    assert_eq!(
        line(&rescue_start(ROOT, "", ""), "live"),
        format!("loader=dukovo image=1.2.0 live rescue={ROOT}")
    );

    // The stick (`live.cfg.in`): `radix live install console-sign-in=off
    // @CMDLINE@`, and the entries' other words.
    let image = "loader=dukovo image=1.2.0 live";
    for (entry, expected) in [
        ("install", format!("{image} install console-sign-in=off quiet serial-log=all")),
        (
            "install speech",
            format!("{image} install speech console-sign-in=off quiet serial-log=all"),
        ),
        (
            "install repair-startup",
            format!("{image} install repair-startup console-sign-in=off quiet serial-log=all"),
        ),
        ("", format!("{image} console-sign-in=off quiet serial-log=all")),
        (
            "install serial-console=any",
            format!("{image} install serial-console=any console-sign-in=off quiet serial-log=all"),
        ),
    ] {
        let request = stick_start(entry, "quiet serial-log=all");
        assert_eq!(line(&request, "live"), expected, "entry {entry:?}");
    }
    assert_eq!(
        line(&stick_start("install", ""), "live"),
        "loader=dukovo image=1.2.0 live install console-sign-in=off"
    );

    // A test image (`grub.cfg.in`: `radix @CMDLINE@`) starts with the
    // request that has nothing in it, and the machine's flags in the image.
    assert_eq!(
        line(&Request::default(), "selftest=fuzz console=ttyS0"),
        "loader=dukovo image=1.2.0 selftest=fuzz console=ttyS0"
    );
}

#[test]
fn command_line_has_no_image_word_without_a_version() {
    let request = Request { before: "a".into(), after: "b".into(), ..Request::default() };
    assert_eq!(kernel_line(&request, "f", None), "a loader=dukovo f b");
    assert_eq!(kernel_line(&Request::default(), "", None), "loader=dukovo");
}

#[test]
fn command_line_joins_words_with_single_spaces_and_keeps_a_lone_double_dash_last() {
    let request = Request {
        before: "  a \t b ".into(),
        after: "-- c\n d ".into(),
        image_flags: true,
        ..Request::default()
    };
    assert_eq!(kernel_line(&request, " f  g ", Some("9")), "a b loader=dukovo image=9 f g -- c d");
    // `image-flags=no` leaves the flags out and keeps the rest in order.
    let request = Request { image_flags: false, ..request };
    assert_eq!(kernel_line(&request, "f g", Some("9")), "a b loader=dukovo image=9 -- c d");
}

/// What PCR 11 measures of each kind of start (`measured::parts::odd_words`):
/// the request's words that are not ordinary. A word a builder gains must be
/// added here, as ordinary or as odd, on purpose: an odd word changes the
/// register, and what is sealed to it no longer opens by itself.
#[test]
fn odd_words_of_every_builder() {
    let odd = |request: &Request| {
        measured::parts::odd_words(&format!("{} {}", request.before, request.after))
    };
    // A slot's start as the boot manager makes it, with each entry's word:
    // ordinary but for startup trouble.
    for (word, measured) in [
        ("", ""),
        ("fallback=b", ""),
        ("essentials", ""),
        ("no-desktop", ""),
        ("firmware-from=a", ""),
        ("startup-trouble", "startup-trouble"),
    ] {
        assert_eq!(odd(&slot(word, "a", true, " console=ttyS0", "")), measured, "{word}");
        assert_eq!(odd(&slot(word, "b", false, "", "")), measured, "{word}");
    }
    // The machine's flags are the ESP's, so they are measured.
    assert_eq!(odd(&slot("", "a", true, "", "nokaslr -- -v")), "nokaslr -- -v");

    assert_eq!(odd(&trial_start("7", ROOT, "b", "loglevel=7")), "trial=7 loglevel=7");
    assert_eq!(odd(&rescue_start(ROOT, " console=ttyS0", "x=1")), format!("rescue={ROOT} x=1"));
    assert_eq!(
        odd(&stick_start("install edition=desktop", "y=2")),
        "install edition=desktop console-sign-in=off y=2"
    );
}
