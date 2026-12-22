// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a program opens sockets of its own without telling DukUI.
//!
//! DukUI sees what its own fetch, share and mail calls send, and holds a
//! client's call to it. A socket the app's own code opens is seen only when
//! that code calls `dukui::outbound` before it sends, so a program that has
//! the one and not the other is flagged. The names of its functions say
//! which it has: both ways that `rustc` writes a name put each part of the
//! path after its length, so a path is found as text.

use super::Finding;

/// The modules whose functions open sockets to other computers.
const SOCKETS: [&str; 4] = ["3std3net3tcp", "3std3net3udp", "5tokio3net3tcp", "5tokio3net3udp"];

/// `dukui::outbound`, the function, as the names of its parts have it.
const OUTBOUND: &str = "5dukui8outbound8outbound";

/// What to say of the program of the app `id`. `names` is its table of
/// names, the section `.strtab` of an ELF file; none for one that has been
/// stripped of it.
#[must_use]
pub fn check(id: &str, names: Option<&[u8]>) -> Option<Finding> {
    let Some(names) = names else {
        return Some(Finding::warns(
            "sockets-unchecked",
            format!(
                "The program of {id} has no table of names, so whether it opens sockets without \
                 `dukui::outbound` cannot be seen. Leave `strip` out of its Cargo profile."
            ),
        ));
    };
    let has = |part: &str| names.windows(part.len()).any(|window| window == part.as_bytes());
    let opens = SOCKETS.iter().find(|part| has(part))?;
    if has(OUTBOUND) {
        return None;
    }
    let module = if opens.starts_with("5tokio") { "tokio::net" } else { "std::net" };
    Some(Finding::warns(
        "own-sockets",
        format!(
            "{id} opens sockets with {module} and never calls `dukui::outbound`, so what a \
             client's call makes it send is not seen. Call `dukui::outbound(&url).await` before \
             each connection or request."
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = "_ZN3std3net3tcp9TcpStream7connect17h0123456789abcdefE";
    const V0: &str = "_RNvMs_NtNtNtCs1Zi2i76VgMr_5tokio3net3tcp6streamNtB4_9TcpStream7connect";
    const PIPE: &str = "_RNvMs4_NtNtNtCs1Zi2i76VgMr_5tokio3net4unix4pipeNtB5_8Receiver5ready";
    const OF_DUKUI: &str = "_RNvNtCs7ZbBe5HIvkM_5dukui8outbound13attributes_of";
    const CALLED: &str = "_RNCNvNtCs7ZbBe5HIvkM_5dukui8outbound8outbound0B5_";

    fn said(names: &[&str]) -> Option<String> {
        let table = format!("\0{}\0", names.join("\0"));
        check("org.example.mail", Some(table.as_bytes())).map(|finding| finding.to_string())
    }

    #[test]
    fn a_program_that_opens_sockets_and_never_calls_outbound_is_flagged() {
        let legacy = said(&[LEGACY, OF_DUKUI]).unwrap();
        assert!(legacy.starts_with("warning[own-sockets]: org.example.mail opens"), "{legacy}");
        assert!(legacy.contains("std::net"), "{legacy}");
        assert!(said(&[V0, PIPE]).unwrap().contains("tokio::net"));
    }

    #[test]
    fn one_that_calls_it_or_opens_none_is_not() {
        assert_eq!(said(&[LEGACY, V0, CALLED]), None);
        assert_eq!(said(&[PIPE, OF_DUKUI]), None, "DukUI's own pipes are no sockets");
    }

    #[test]
    fn a_program_without_names_is_said_to_be_unchecked() {
        let said = check("org.example.mail", None).unwrap();
        assert_eq!(said.rule, "sockets-unchecked");
    }
}
