// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a program opens sockets of its own without telling DukUI.
//!
//! DukUI sees what its own fetch, share and mail calls send, and holds a
//! client's call to it. A socket the app's own code opens is seen only when
//! that code calls `dukui::outbound` before it sends, so a program that has
//! the one and not the other is flagged. The names of its functions say
//! which it has: both ways that `rustc` writes a name put each part of the
//! path after its length, so a path is found as text. Only the functions
//! that open a socket count: every DukUI app has others that name the
//! sockets of the runtime it waits with, and opens none.

use super::Finding;

/// The modules with the sockets to other computers, and what each is part
/// of. An optimized build keeps the name of an inner module's function where
/// the outer one's is part of its caller.
const MODULES: [(&str, &str); 7] = [
    ("5tokio3net3tcp", "tokio::net"),
    ("5tokio3net3udp", "tokio::net"),
    ("3mio3net3tcp", "tokio::net"),
    ("3mio3net3udp", "tokio::net"),
    ("3std3net3tcp", "std::net"),
    ("3std3net3udp", "std::net"),
    ("3std3sys3net", "std::net"),
];

/// The functions of theirs that open one.
const OPENERS: [&str; 6] = [
    "9TcpStream7connect",
    "9TcpStream12connect_addr",
    "9TcpStream15connect_timeout",
    "9TcpSocket7connect",
    "11TcpListener4bind",
    "9UdpSocket4bind",
];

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
    let names = || names.split(|byte| *byte == 0);
    let (_, module) = MODULES
        .iter()
        .find(|(module, _)| names().any(|name| after(name, module).is_some_and(opens)))?;
    if names().any(|name| after(name, OUTBOUND).is_some()) {
        return None;
    }
    Some(Finding::warns(
        "own-sockets",
        format!(
            "{id} opens sockets with {module} and never calls `dukui::outbound`, so what a \
             client's call makes it send is not seen. Call `dukui::outbound(&url).await` before \
             each connection or request."
        ),
    ))
}

/// What follows `part` in `name`; none where it is not there.
fn after<'a>(name: &'a [u8], part: &str) -> Option<&'a [u8]> {
    let at = name.windows(part.len()).position(|window| window == part.as_bytes())?;
    Some(&name[at + part.len()..])
}

/// Whether the rest of a name, behind its module, is that of a function that
/// opens a socket.
fn opens(rest: &[u8]) -> bool {
    OPENERS.iter().any(|function| after(rest, function).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = "_ZN3std3net3tcp9TcpStream7connect17h0123456789abcdefE";
    const V0: &str = "_RNvMs_NtNtNtCs1Zi2i76VgMr_5tokio3net3tcp6streamNtB4_9TcpStream7connect";
    // What an optimized build leaves of `std::net::TcpStream::connect` and of
    // tokio's `UdpSocket::bind`.
    const INNER: &str = "_RNvNvMs3_NtNtNtNtCs90G41Ahx1TB_3std3sys3net10connection6socketNtB7_\
                         9TcpStream7connect5inner";
    const MIO: &str = "_RNvMNtNtCsb7V9FTUJqyj_3mio3net3udpNtB2_9UdpSocket4bind";
    // Every DukUI app has these two, of the runtime it waits with.
    const FREES: &str = "_RINvNtCshLBaSlKreAZ_4core3ptr9drop_glueNtNtNtCsdRmKiOr0nte_3std3net3tcp\
                         9TcpStreamECsccRK7eQkjNZ_3mio";
    const WAITS: &str = "_RNvXs1_NtCsccRK7eQkjNZ_3mio9io_sourceINtB5_8IoSourceNtNtNtCsdRmKiOr0nte_\
                         3std3net3tcp11TcpListenerENtNtNtB7_5event6source6Source8registerB7_";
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
        assert!(said(&[INNER]).unwrap().contains("std::net"));
        assert!(said(&[INNER, MIO]).unwrap().contains("tokio::net"));
    }

    #[test]
    fn one_that_calls_it_or_opens_none_is_not() {
        assert_eq!(said(&[LEGACY, V0, CALLED]), None);
        assert_eq!(said(&[PIPE, OF_DUKUI]), None, "DukUI's own pipes are no sockets");
        assert_eq!(said(&[FREES, WAITS, PIPE]), None, "the runtime names sockets it never opens");
        assert_eq!(said(&["_RNvNt3std3net3tcp", "9TcpStream7connect"]), None, "two names");
    }

    #[test]
    fn a_program_without_names_is_said_to_be_unchecked() {
        let said = check("org.example.mail", None).unwrap();
        assert_eq!(said.rule, "sockets-unchecked");
    }
}
