// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! linuxd(8): `linuxd serve`, which `linux run` starts beside each Linux
//! program it starts, and `linuxd serve --container`, which Hull starts
//! for a container (ADR 0621; the parts are in the library, `lib.rs`).

#![forbid(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flags = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["serve"] => Some((false, false)),
        ["serve", "--again"] => Some((true, false)),
        ["serve", "--container"] => Some((false, true)),
        ["serve", "--again", "--container"] | ["serve", "--container", "--again"] => {
            Some((true, true))
        }
        _ => None,
    };
    let Some((again, container)) = flags else {
        eprintln!(
            "usage: linuxd serve [--again] [--container]  (linux run and Hull start it; \
             see linuxd(8))"
        );
        std::process::exit(2);
    };
    std::process::exit(linuxd::serve::run(again, container));
}
