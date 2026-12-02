// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The seccomp profiles Hull compiles for a container (ADR 0637). An input
//! that starts with `{` is read as the JSON of a profile, which may be
//! refused but never stops the parser. Any other input makes a profile of
//! its own: its bytes choose the default action, the arches, and rules
//! that name calls near one another and test their arguments at the edges
//! of 32 and 64 bits. The compiled program, which the kernel's checks must
//! take, answers every call as the evaluator that reads the profile does.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};

#[path = "../../systools/src/hull/seccomp.rs"]
#[allow(dead_code, reason = "the target uses the profile and the evaluator, not the rest")]
mod seccomp;

use seccomp::{Profile, reference};

/// The calls a rule names: some numbered one after another, so that
/// the program searches runs of them, one the table spells another way
/// and two it lacks.
const NAMES: [&str; 20] = [
    "read",
    "write",
    "open",
    "close",
    "stat",
    "fstat",
    "lstat",
    "poll",
    "lseek",
    "mmap",
    "ioctl",
    "socket",
    "connect",
    "clone",
    "personality",
    "_sysctl",
    "futex_waitv",
    "faccessat2",
    "process_madvise",
    "no_such_call",
];

const ACTIONS: [&str; 7] = [
    "SCMP_ACT_KILL",
    "SCMP_ACT_KILL_PROCESS",
    "SCMP_ACT_TRAP",
    "SCMP_ACT_ERRNO",
    "SCMP_ACT_TRACE",
    "SCMP_ACT_ALLOW",
    "SCMP_ACT_LOG",
];

const OPERATORS: [&str; 7] = [
    "SCMP_CMP_NE",
    "SCMP_CMP_LT",
    "SCMP_CMP_LE",
    "SCMP_CMP_EQ",
    "SCMP_CMP_GE",
    "SCMP_CMP_GT",
    "SCMP_CMP_MASKED_EQ",
];

/// Values that sit on the edges of the program's 32-bit halves.
const EDGES: [u64; 8] =
    [0, 1, 0xffff_ffff, 0x1_0000_0000, 0x1_0000_0001, 1 << 63, u64::MAX - 1, u64::MAX];

/// The input as a stream of bytes that never runs out: after its end every
/// byte is 0, so that any input is a profile.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn byte(&mut self) -> u8 {
        let (first, rest) =
            self.0.split_first().map_or((0, &[][..]), |(&first, rest)| (first, rest));
        self.0 = rest;
        first
    }

    fn below(&mut self, count: usize) -> usize {
        usize::from(self.byte()) % count
    }

    fn value(&mut self) -> u64 {
        match self.byte() % 4 {
            0 => u64::from(self.byte()),
            1 => EDGES[self.below(EDGES.len())],
            2 => (u64::from(self.byte()) << 32) | u64::from(self.byte()),
            _ => (0..8).fold(0, |value, _| (value << 8) | u64::from(self.byte())),
        }
    }
}

fn action(bytes: &mut Bytes<'_>) -> (&'static str, Option<u8>) {
    let name = ACTIONS[bytes.below(ACTIONS.len())];
    let takes_errno = name == "SCMP_ACT_ERRNO" || name == "SCMP_ACT_TRACE";
    let errno = bytes.byte();
    (name, (takes_errno && errno % 2 == 0).then_some(errno))
}

fn rule(bytes: &mut Bytes<'_>) -> Value {
    let names: Vec<&str> = (0..=bytes.below(4)).map(|_| NAMES[bytes.below(NAMES.len())]).collect();
    let (action, errno) = action(bytes);
    let args: Vec<Value> = (0..bytes.below(4))
        .map(|_| {
            let (index, op) = (bytes.below(6), OPERATORS[bytes.below(OPERATORS.len())]);
            json!({ "index": index, "op": op, "value": bytes.value(), "valueTwo": bytes.value() })
        })
        .collect();
    let mut rule = json!({ "names": names, "action": action, "args": args });
    if let Some(errno) = errno {
        rule["errnoRet"] = errno.into();
    }
    rule
}

/// The profile the bytes make.
fn profile_of(data: &[u8]) -> Value {
    let mut bytes = Bytes(data);
    let (default, errno) = action(&mut bytes);
    let arches = bytes.byte();
    let mut architectures = vec!["SCMP_ARCH_X86_64"];
    if arches & 1 != 0 {
        architectures.push("SCMP_ARCH_X86");
    }
    if arches & 2 != 0 {
        architectures.push("SCMP_ARCH_X32");
    }
    let rules: Vec<Value> = (0..bytes.below(96)).map(|_| rule(&mut bytes)).collect();
    let mut profile = json!({
        "defaultAction": default,
        "architectures": architectures,
        "syscalls": rules,
    });
    if let Some(errno) = errno {
        profile["defaultErrnoRet"] = errno.into();
    }
    profile
}

fuzz_target!(|data: &[u8]| {
    let text = if data.first() == Some(&b'{') {
        String::from_utf8_lossy(data).into_owned()
    } else {
        profile_of(data).to_string()
    };
    let profile = match Profile::from_json(&text) {
        Ok(profile) => profile,
        Err(error) => {
            assert!(data.first() == Some(&b'{'), "{error} for {text}");
            return;
        }
    };
    if let Some(difference) = reference::disagreement(&profile) {
        panic!("{difference} for {text}");
    }
});
