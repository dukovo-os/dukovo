// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hull's seccomp profiles (ADR 0637): an OCI `linux.seccomp` object
//! (runtime-spec 1.3.0, config-linux.md) compiled to the classic BPF
//! program that `seccomp(2)` takes on Dukovo's Linux table, which
//! radix-bpf checks and runs (`kernel/lib/bpf`, ADR 0623).
//!
//! [`Profile::from_json`] reads and validates the object; [`Profile::compile`]
//! turns it into a [`Compiled`] filter and the flags to install it with.
//! The program does four things in order:
//!
//! 1. It kills the thread unless the call's arch is x86-64 or, when the
//!    profile lists `SCMP_ARCH_X86`, 32-bit x86, whose calls get the
//!    default action: Dukovo has no 32-bit ABI, so the rules for it are
//!    never reached.
//! 2. It sends every call number from `0x40000000` up, the x32 ABI's, to
//!    the default action when the profile lists `SCMP_ARCH_X32` and
//!    kills the thread otherwise. Both kills are libseccomp's action for a
//!    call from an architecture the profile does not name
//!    (`SCMP_FLTATR_ACT_BADARCH`), which is `SCMP_ACT_KILL`, not the
//!    process-wide `SCMP_ACT_KILL_PROCESS`.
//! 3. It searches the numbers of the calls the profile names, in a binary
//!    search over runs of numbers that share a rule chain.
//! 4. It runs the call's rule chain: the profile's rules for the call in
//!    the profile's order, the first whose argument tests all hold
//!    deciding, and the default action when none does. Each test compares
//!    the argument's high word, then its low word, as libseccomp emits
//!    them for 64-bit values.
//!
//! libseccomp answers differently where the rules of one call overlap and
//! differ in action: it lets a rule with no argument tests win over every
//! rule that has some, whichever came first, and orders overlapping tests
//! by its own tree. A profile in which no call has rules that overlap
//! with different actions, as Podman's is, gets the same answers from
//! both.
//!
//! Names the Linux table (`radix_linux::nr`) lacks are skipped, as
//! libseccomp skips names its table lacks for an arch. A profile that
//! needs user notification (`listenerPath`, `listenerMetadata`,
//! `SCMP_ACT_NOTIFY`) is refused, as the kernel has none (ADR 0623).
//!
//! When a profile gives another answer than expected, run `cargo test
//! -p systools hull::seccomp` on the host. The tests hold a reference
//! evaluator that judges a call from the parsed profile, and they check
//! the program against it, against Podman's default profile, and against
//! the filter libseccomp compiled from the same profile
//! (`kernel/lib/bpf/src/fixtures/podman-default.bpf`). The fuzz target
//! `seccomp-profile` (`./ob test fuzz --target seccomp-profile`) runs
//! random profiles through the same check.

use std::collections::BTreeMap;
use std::fmt;

use radix_abi::process::ExecFilterFlags;
use radix_bpf::calls::CALLS;
use radix_bpf::machine::opcode::{ABS, ALU, AND, JA, JEQ, JGE, JGT, JMP, K, LD, RET, W};
use radix_bpf::seccomp::{
    AUDIT_ARCH_X86_64, ERRNO_MAX, RET_ALLOW, RET_ERRNO, RET_KILL_PROCESS, RET_KILL_THREAD, RET_LOG,
    RET_TRACE, RET_TRAP,
};
use radix_bpf::{INSTRUCTION, Instruction, MAX_INSTRUCTIONS};
use radix_linux::errno::EPERM;
use radix_linux::nr;
use radix_linux::seccomp::{FLAG_LOG, FLAG_SPEC_ALLOW};
use serde::Deserialize;

/// The arch of a 32-bit x86 call (`AUDIT_ARCH_I386`).
const AUDIT_ARCH_I386: u32 = 0x4000_0003;

/// The bit x32 calls have in their number (`__X32_SYSCALL_BIT`).
const X32_SYSCALL_BIT: u32 = 0x4000_0000;

/// Where `struct seccomp_data` keeps the call number and the arch.
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;

/// How far a conditional jump reaches: its offsets are 8 bits.
const NEAR: usize = 255;

/// The profile's file name for the call the table calls `constant`.
/// The table spells `_sysctl` without its underscore, so that no constant
/// starts with one.
fn call_name(constant: &str) -> String {
    if constant == "SYSCTL" { "_sysctl".to_owned() } else { constant.to_ascii_lowercase() }
}

/// Why a profile was not compiled. Each message names the field of the
/// profile it is about and says what to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The text is not a JSON seccomp profile: the message is the parser's.
    Json(String),
    /// A field asks for something Dukovo cannot do.
    Unsupported {
        /// The field, as the OCI configuration names it.
        field: String,
        /// What Dukovo lacks, and what to do instead.
        reason: &'static str,
    },
    /// A field has a value the specification does not allow.
    Invalid {
        /// The field, as the OCI configuration names it.
        field: String,
        /// What is wrong with it.
        problem: String,
    },
    /// The program would be longer than the kernel takes.
    TooLong {
        /// How many instructions it needs, at least.
        instructions: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(message) => write!(out, "the seccomp profile is not valid: {message}"),
            Error::Unsupported { field, reason } => {
                write!(out, "{field} is not supported: {reason}")
            }
            Error::Invalid { field, problem } => write!(out, "{field}: {problem}"),
            Error::TooLong { instructions } => write!(
                out,
                "the seccomp profile needs at least {instructions} instructions, and the kernel \
                 takes {MAX_INSTRUCTIONS}: name fewer calls, or give calls that share their \
                 argument tests one rule"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The refusal of everything that needs user notification.
const NOTIFY: &str = "Dukovo has no seccomp user notification (ADR 0623); remove it, and every \
                      SCMP_ACT_NOTIFY rule";

/// An OCI seccomp profile, read and validated. Its fields are the
/// profile's own, turned into what the program returns and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// What a call that no rule decides gets.
    default: u32,
    /// Whether `architectures` lists `SCMP_ARCH_X86`.
    x86: bool,
    /// Whether `architectures` lists `SCMP_ARCH_X32`.
    x32: bool,
    /// The `SECCOMP_FILTER_FLAG_*` bits the profile asks for.
    flags: u32,
    /// The rules, in the profile's order.
    rules: Vec<Rule>,
}

/// One entry of `syscalls`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The calls it covers, by name.
    names: Vec<String>,
    /// What a call it decides returns.
    value: u32,
    /// The tests all of which must hold, in the profile's order.
    args: Vec<Compare>,
}

/// One entry of a rule's `args`: a test of a 64-bit argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Compare {
    /// The argument's index, 0 to 5.
    index: usize,
    op: Op,
    /// `value`: the operand, or the mask of a masked test.
    value: u64,
    /// `valueTwo`: what a masked test compares the masked argument to.
    value_two: u64,
}

/// The operators `SCMP_CMP_*`, all unsigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    NotEqual,
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
    MaskedEqual,
}

/// The operators a profile may name, with what each stands for.
const OPERATORS: [(&str, Op); 7] = [
    ("SCMP_CMP_NE", Op::NotEqual),
    ("SCMP_CMP_LT", Op::Less),
    ("SCMP_CMP_LE", Op::LessOrEqual),
    ("SCMP_CMP_EQ", Op::Equal),
    ("SCMP_CMP_GE", Op::GreaterOrEqual),
    ("SCMP_CMP_GT", Op::Greater),
    ("SCMP_CMP_MASKED_EQ", Op::MaskedEqual),
];

impl Op {
    /// The operator the profile's `name` stands for.
    fn named(name: &str) -> Option<Op> {
        OPERATORS.iter().find(|(known, _)| *known == name).map(|&(_, op)| op)
    }
}

/// How an action takes the `errnoRet` of its rule.
#[derive(Clone, Copy)]
enum Action {
    /// The action returns this and takes no errno.
    Plain(u32),
    /// The action returns `base` with an errno of at most `most` in its low
    /// bits, `EPERM` when the rule gives none.
    WithErrno { base: u32, most: u16 },
}

/// The actions a profile may name. `SCMP_ACT_NOTIFY` is not among them:
/// Dukovo has no user notification.
const ACTIONS: [(&str, Action); 8] = [
    ("SCMP_ACT_KILL", Action::Plain(RET_KILL_THREAD)),
    ("SCMP_ACT_KILL_THREAD", Action::Plain(RET_KILL_THREAD)),
    ("SCMP_ACT_KILL_PROCESS", Action::Plain(RET_KILL_PROCESS)),
    ("SCMP_ACT_TRAP", Action::Plain(RET_TRAP)),
    ("SCMP_ACT_ERRNO", Action::WithErrno { base: RET_ERRNO, most: ERRNO_MAX }),
    ("SCMP_ACT_TRACE", Action::WithErrno { base: RET_TRACE, most: u16::MAX }),
    ("SCMP_ACT_ALLOW", Action::Plain(RET_ALLOW)),
    ("SCMP_ACT_LOG", Action::Plain(RET_LOG)),
];

/// The action a rule that needs user notification names.
const NOTIFY_ACTION: &str = "SCMP_ACT_NOTIFY";

/// What a flag does here.
#[derive(Clone, Copy)]
enum Flag {
    /// Sets this bit of the filter's flags.
    Sets(u32),
    /// Is accepted and changes nothing.
    Nothing,
    /// Is refused: it needs user notification.
    Refused,
}

/// The `SECCOMP_FILTER_FLAG_*` names the specification has, and what each
/// does here.
const FLAGS: [(&str, Flag); 4] = [
    // Dukovo's programs have one thread, so there is none to synchronize.
    ("SECCOMP_FILTER_FLAG_TSYNC", Flag::Nothing),
    ("SECCOMP_FILTER_FLAG_LOG", Flag::Sets(FLAG_LOG)),
    ("SECCOMP_FILTER_FLAG_SPEC_ALLOW", Flag::Sets(FLAG_SPEC_ALLOW)),
    ("SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV", Flag::Refused),
];

/// The arch names of `architectures` that change the program: x86-64 is
/// always served, and the other two are served when listed. Other names
/// are ignored, as Dukovo has no other ABI.
const ARCH_X86_64: &str = "SCMP_ARCH_X86_64";
const ARCH_X86: &str = "SCMP_ARCH_X86";
const ARCH_X32: &str = "SCMP_ARCH_X32";

/// The names the compiler recognizes in a profile, as `hull features`
/// reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Support {
    /// The `SCMP_ACT_*` actions.
    pub actions: Vec<String>,
    /// The `SCMP_CMP_*` operators.
    pub operators: Vec<String>,
    /// The `SCMP_ARCH_*` architectures a profile's `architectures` changes
    /// the filter with.
    pub archs: Vec<String>,
    /// The `SECCOMP_FILTER_FLAG_*` names the specification has.
    pub known_flags: Vec<String>,
    /// The flags a profile may carry, a part of `known_flags`.
    pub supported_flags: Vec<String>,
}

/// What the compiler recognizes, read from the tables it works by.
#[must_use]
pub fn support() -> Support {
    let own = |name: &str| name.to_owned();
    Support {
        actions: ACTIONS.iter().map(|(name, _)| own(name)).collect(),
        operators: OPERATORS.iter().map(|(name, _)| own(name)).collect(),
        archs: [ARCH_X86_64, ARCH_X86, ARCH_X32].map(own).to_vec(),
        known_flags: FLAGS.iter().map(|(name, _)| own(name)).collect(),
        supported_flags: FLAGS
            .iter()
            .filter(|(_, flag)| !matches!(flag, Flag::Refused))
            .map(|(name, _)| own(name))
            .collect(),
    }
}

/// The JSON of a profile, as the specification names its fields. Fields
/// it does not name, such as Podman's `archMap` and `comment`, are left
/// out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProfile {
    default_action: String,
    default_errno_ret: Option<u32>,
    architectures: Option<Vec<String>>,
    flags: Option<Vec<String>>,
    listener_path: Option<String>,
    listener_metadata: Option<String>,
    syscalls: Option<Vec<WireRule>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRule {
    names: Vec<String>,
    action: String,
    errno_ret: Option<u32>,
    args: Option<Vec<WireCompare>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCompare {
    index: u32,
    value: u64,
    value_two: Option<u64>,
    op: String,
}

fn invalid(field: &str, problem: String) -> Error {
    Error::Invalid { field: field.to_owned(), problem }
}

/// What a filter returns for the action `name`, with `errno` as the
/// profile gives it. Only `SCMP_ACT_ERRNO` and `SCMP_ACT_TRACE` take one,
/// as the specification says; `SCMP_ACT_ERRNO`'s is an errno Linux knows.
fn verdict(
    name: &str,
    errno: Option<u32>,
    action_field: &str,
    errno_field: &str,
) -> Result<u32, Error> {
    if name == NOTIFY_ACTION {
        return Err(Error::Unsupported { field: action_field.to_owned(), reason: NOTIFY });
    }
    let Some(&(_, action)) = ACTIONS.iter().find(|(known, _)| *known == name) else {
        return Err(invalid(action_field, format!("{name} is not an action of the specification")));
    };
    match (action, errno) {
        (Action::Plain(value), None) => Ok(value),
        (Action::Plain(_), Some(_)) => Err(invalid(
            errno_field,
            format!("{name} takes no errno; only SCMP_ACT_ERRNO and SCMP_ACT_TRACE do"),
        )),
        (Action::WithErrno { base, most }, errno) => {
            let most = u32::from(most);
            let data = errno.unwrap_or(EPERM.cast_unsigned());
            if data > most {
                return Err(invalid(
                    errno_field,
                    format!("{data} is above {most}, the most {name} takes"),
                ));
            }
            Ok(base | data)
        }
    }
}

/// The `SECCOMP_FILTER_FLAG_*` bits of the profile's `flags`.
fn filter_flags(names: &[String]) -> Result<u32, Error> {
    let mut flags = 0;
    for (index, name) in names.iter().enumerate() {
        let field = format!("linux.seccomp.flags[{index}]");
        match FLAGS.iter().find(|(known, _)| known == name) {
            Some((_, Flag::Sets(bit))) => flags |= bit,
            Some((_, Flag::Nothing)) => {}
            Some((_, Flag::Refused)) => return Err(Error::Unsupported { field, reason: NOTIFY }),
            None => {
                return Err(invalid(&field, format!("{name} is not a flag of the specification")));
            }
        }
    }
    Ok(flags)
}

fn read_compare(wire: &WireCompare, field: &str) -> Result<Compare, Error> {
    let index = usize::try_from(wire.index).ok().filter(|&index| index < 6).ok_or_else(|| {
        invalid(&format!("{field}.index"), format!("{} is not 0 to 5", wire.index))
    })?;
    let op = Op::named(&wire.op).ok_or_else(|| {
        invalid(
            &format!("{field}.op"),
            format!("{} is not an operator of the specification", wire.op),
        )
    })?;
    Ok(Compare { index, op, value: wire.value, value_two: wire.value_two.unwrap_or(0) })
}

/// The rules of one entry of `syscalls`: one, or where two of its tests
/// are of the same argument, one for each test, so that any of them
/// decides. runc makes them so (`matchCall` of its
/// libcontainer/seccomp/seccomp_linux.go), as libseccomp takes one test of
/// an argument in a rule at most (seccomp_rule_add(3)).
fn read_rules(wire: &WireRule, field: &str) -> Result<Vec<Rule>, Error> {
    if wire.names.is_empty() {
        return Err(invalid(
            &format!("{field}.names"),
            "has no name; it needs at least one".into(),
        ));
    }
    let value = verdict(
        &wire.action,
        wire.errno_ret,
        &format!("{field}.action"),
        &format!("{field}.errnoRet"),
    )?;
    let args = wire.args.iter().flatten().enumerate();
    let args = args
        .map(|(index, arg)| read_compare(arg, &format!("{field}.args[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    let rule = |args| Rule { names: wire.names.clone(), value, args };
    let repeats = args
        .iter()
        .enumerate()
        .any(|(at, arg)| args[..at].iter().any(|before: &Compare| before.index == arg.index));
    Ok(if repeats {
        args.into_iter().map(|arg| rule(vec![arg])).collect()
    } else {
        vec![rule(args)]
    })
}

impl Profile {
    /// Reads the JSON of a profile: the `linux.seccomp` object of an OCI
    /// configuration. Of `architectures` it reads whether `SCMP_ARCH_X86`
    /// and `SCMP_ARCH_X32` are there, and ignores the others, as Dukovo
    /// has no other ABI. It ignores fields it does not know, as the
    /// specification's readers do.
    ///
    /// # Errors
    ///
    /// [`Error::Json`] for text that is not a profile;
    /// [`Error::Unsupported`] for `listenerPath`, `listenerMetadata`,
    /// `SCMP_ACT_NOTIFY` and `SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV`;
    /// [`Error::Invalid`] for an unknown action, operator or flag, an
    /// argument index above 5, a rule with no names, and an errno where
    /// the action takes none or above what it takes.
    pub fn from_json(text: &str) -> Result<Profile, Error> {
        let wire: WireProfile =
            serde_json::from_str(text).map_err(|error| Error::Json(error.to_string()))?;
        for (field, present) in [
            ("linux.seccomp.listenerPath", wire.listener_path.is_some()),
            ("linux.seccomp.listenerMetadata", wire.listener_metadata.is_some()),
        ] {
            if present {
                return Err(Error::Unsupported { field: field.to_owned(), reason: NOTIFY });
            }
        }
        let default = verdict(
            &wire.default_action,
            wire.default_errno_ret,
            "linux.seccomp.defaultAction",
            "linux.seccomp.defaultErrnoRet",
        )?;
        let architectures = wire.architectures.unwrap_or_default();
        let lists = |name: &str| architectures.iter().any(|arch| arch == name);
        let flags = filter_flags(&wire.flags.unwrap_or_default())?;
        let rules = wire
            .syscalls
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, wire_rule)| {
                read_rules(wire_rule, &format!("linux.seccomp.syscalls[{index}]"))
            })
            .collect::<Result<Vec<_>, _>>()?
            .concat();
        Ok(Profile { default, x86: lists(ARCH_X86), x32: lists(ARCH_X32), flags, rules })
    }

    /// Compiles the profile.
    ///
    /// # Errors
    ///
    /// [`Error::TooLong`] when the program needs more than
    /// [`MAX_INSTRUCTIONS`] instructions.
    pub fn compile(&self) -> Result<Compiled, Error> {
        let mut compiler =
            Compiler { profile: self, assembler: Assembler::default(), returns: BTreeMap::new() };
        compiler.program()?;
        let instructions = compiler.assembler.assemble();
        if instructions.len() > MAX_INSTRUCTIONS {
            return Err(Error::TooLong { instructions: instructions.len() });
        }
        Ok(Compiled { instructions, flags: self.flags })
    }
}

/// A compiled profile: the filter and the flags to install it with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// The filter, which radix-bpf's `Program::check` accepts.
    pub instructions: Vec<Instruction>,
    /// The `SECCOMP_FILTER_FLAG_*` bits for `seccomp(2)`: LOG and
    /// SPEC_ALLOW when the profile has them.
    pub flags: u32,
}

impl Compiled {
    /// The instructions as `seccomp(2)` takes them: 8 bytes each, in the
    /// byte order of `struct sock_filter`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.instructions.len() * INSTRUCTION);
        for instruction in &self.instructions {
            bytes.extend_from_slice(&instruction.code.to_ne_bytes());
            bytes.push(instruction.jt);
            bytes.push(instruction.jf);
            bytes.extend_from_slice(&instruction.k.to_ne_bytes());
        }
        bytes
    }
}

/// A filter as radix-process(2)'s `exec_filter` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    /// [`Compiled::to_bytes`].
    pub program: Vec<u8>,
    /// Those the profile has.
    pub flags: ExecFilterFlags,
}

impl Filter {
    /// The filter that allows every call: the kernel sets a process's
    /// `no_new_privs` with a filter alone.
    #[must_use]
    pub fn allowing_all() -> Filter {
        let allow = Instruction { code: RET | K, jt: 0, jf: 0, k: RET_ALLOW };
        let compiled = Compiled { instructions: vec![allow], flags: 0 };
        Filter { program: compiled.to_bytes(), flags: ExecFilterFlags::NONE }
    }
}

/// The filter every process of a container starts under: process 1, each
/// that `exec` starts, and those a restore makes. It is the container's
/// `linux.seccomp`, compiled; or, for one without a profile whose process 1
/// is to have `no_new_privs`, [`Filter::allowing_all`]; or none.
///
/// # Errors
///
/// The profile's refusal, as `config.json`'s.
pub fn filter(
    seccomp: Option<&serde_json::Value>,
    no_new_privileges: bool,
) -> Result<Option<Filter>, String> {
    let Some(seccomp) = seccomp else {
        return Ok(no_new_privileges.then(Filter::allowing_all));
    };
    let refused = |error: Error| format!("config.json: 'linux.seccomp': {error}");
    let profile = Profile::from_json(&seccomp.to_string()).map_err(refused)?;
    let compiled = profile.compile().map_err(refused)?;
    let mut flags = ExecFilterFlags::NONE;
    for (bit, flag) in
        [(FLAG_LOG, ExecFilterFlags::LOG), (FLAG_SPEC_ALLOW, ExecFilterFlags::SPEC_ALLOW)]
    {
        if compiled.flags & bit != 0 {
            flags = flags.union(flag);
        }
    }
    Ok(Some(Filter { program: compiled.to_bytes(), flags }))
}

/// A place in the program a jump goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Label(usize);

/// A step of the program, before its jumps have offsets.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// `A = word at offset`.
    Load(u32),
    /// `A &= mask`.
    And(u32),
    /// Goes to `yes` when `A` and `k` satisfy `code` (`JEQ`, `JGT` or
    /// `JGE`, unsigned), to `no` when they do not.
    Test {
        code: u16,
        k: u32,
        yes: Label,
        no: Label,
    },
    Return(u32),
}

impl Step {
    /// How many instructions it takes: a test whose targets are far takes
    /// three.
    fn size(self, far: bool) -> usize {
        if far && matches!(self, Step::Test { .. }) { 3 } else { 1 }
    }
}

/// The program's steps and where its labels are, which become
/// instructions once every jump's distance is known.
#[derive(Default)]
struct Assembler {
    steps: Vec<Step>,
    /// The index of the step each label stands before.
    places: Vec<Option<usize>>,
}

impl Assembler {
    fn label(&mut self) -> Label {
        self.places.push(None);
        Label(self.places.len() - 1)
    }

    /// Puts `label` before the next step.
    fn place(&mut self, label: Label) {
        self.places[label.0] = Some(self.steps.len());
    }

    fn load(&mut self, offset: u32) {
        self.steps.push(Step::Load(offset));
    }

    fn and(&mut self, mask: u32) {
        self.steps.push(Step::And(mask));
    }

    fn test(&mut self, code: u16, k: u32, yes: Label, no: Label) {
        self.steps.push(Step::Test { code, k, yes, no });
    }

    fn ret(&mut self, value: u32) {
        self.steps.push(Step::Return(value));
    }

    /// Where each step starts, and the length of the program last.
    fn starts(&self, far: &[bool]) -> Vec<usize> {
        let mut starts = Vec::with_capacity(self.steps.len() + 1);
        let mut at = 0;
        for (step, &far) in self.steps.iter().zip(far) {
            starts.push(at);
            at += step.size(far);
        }
        starts.push(at);
        starts
    }

    /// The instructions. A conditional jump reaches 255 instructions on;
    /// one whose targets are further becomes a test that falls through to
    /// an unconditional jump for each answer, and making one longer moves
    /// every target after it, so the distances are measured again until
    /// none is new.
    fn assemble(&self) -> Vec<Instruction> {
        let mut far = vec![false; self.steps.len()];
        loop {
            let starts = self.starts(&far);
            let mut grew = false;
            for (at, step) in self.steps.iter().enumerate() {
                let Step::Test { yes, no, .. } = *step else { continue };
                if far[at] {
                    continue;
                }
                let reach = |label: Label| self.target(&starts, label) - (starts[at] + 1);
                if reach(yes) > NEAR || reach(no) > NEAR {
                    far[at] = true;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let starts = self.starts(&far);
        let mut program = Vec::with_capacity(starts[self.steps.len()]);
        for (at, step) in self.steps.iter().enumerate() {
            match *step {
                Step::Load(offset) => program.push(Instruction::new(LD | W | ABS, offset)),
                Step::And(mask) => program.push(Instruction::new(ALU | AND | K, mask)),
                Step::Return(value) => program.push(Instruction::new(RET | K, value)),
                Step::Test { code, k, yes, no } => {
                    let from = starts[at] + 1;
                    let (yes, no) = (self.target(&starts, yes), self.target(&starts, no));
                    if far[at] {
                        program.push(Instruction::jump(JMP | code, k, 0, 1));
                        program.push(Instruction::new(JMP | JA, jump(yes - (from + 1))));
                        program.push(Instruction::new(JMP | JA, jump(no - (from + 2))));
                    } else {
                        program.push(Instruction::jump(
                            JMP | code,
                            k,
                            short(yes - from),
                            short(no - from),
                        ));
                    }
                }
            }
        }
        program
    }

    /// The index of the instruction `label` stands before.
    fn target(&self, starts: &[usize], label: Label) -> usize {
        starts[self.places[label.0].expect("every label is placed before the program is assembled")]
    }
}

/// A forward distance as an unconditional jump's constant.
fn jump(distance: usize) -> u32 {
    u32::try_from(distance).expect("a program has at most 4,096 instructions to jump over")
}

/// A forward distance of at most [`NEAR`] as a conditional jump's offset.
fn short(distance: usize) -> u8 {
    u8::try_from(distance).expect("assembling made every near jump short")
}

/// The rules of one call: the indexes of the profile's rules, in its
/// order, up to the first that has no argument tests.
type Chain = Vec<usize>;

struct Compiler<'p> {
    profile: &'p Profile,
    assembler: Assembler,
    /// The `RET` each returned value has, placed at the end so that every
    /// jump to it goes forward.
    returns: BTreeMap<u32, Label>,
}

impl Compiler<'_> {
    /// The label of the step that returns `value`.
    fn returning(&mut self, value: u32) -> Label {
        if let Some(&label) = self.returns.get(&value) {
            return label;
        }
        let label = self.assembler.label();
        self.returns.insert(value, label);
        label
    }

    fn program(&mut self) -> Result<(), Error> {
        let profile = self.profile;
        let default = self.returning(profile.default);
        let kill = self.returning(RET_KILL_THREAD);
        let body = self.assembler.label();
        let other_arch = if profile.x86 { self.assembler.label() } else { kill };
        self.assembler.load(OFFSET_ARCH);
        self.assembler.test(JEQ, AUDIT_ARCH_X86_64, body, other_arch);
        if profile.x86 {
            self.assembler.place(other_arch);
            self.assembler.test(JEQ, AUDIT_ARCH_I386, default, kill);
        }
        self.assembler.place(body);
        self.assembler.load(OFFSET_NR);
        let search = self.assembler.label();
        self.assembler.test(JGE, X32_SYSCALL_BIT, if profile.x32 { default } else { kill }, search);
        self.assembler.place(search);

        let chains = self.chains();
        let mut targets = BTreeMap::new();
        let mut runs: Vec<Run> = Vec::new();
        for (&number, chain) in &chains {
            let target = match chain[..] {
                [only] if profile.rules[only].args.is_empty() => {
                    self.returning(profile.rules[only].value)
                }
                _ => *targets.entry(chain.clone()).or_insert_with(|| self.assembler.label()),
            };
            if target == default {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.target == target && run.last + 1 == number => run.last = number,
                _ => runs.push(Run { first: number, last: number, target }),
            }
        }
        self.search(&runs, default);
        for (chain, label) in targets {
            self.assembler.place(label);
            self.rules(&chain, default);
            self.check_length()?;
        }
        for (value, label) in std::mem::take(&mut self.returns) {
            self.assembler.place(label);
            self.assembler.ret(value);
        }
        self.check_length()
    }

    /// Refuses a program that is already too long, so that a huge profile
    /// does not make a huge program first.
    fn check_length(&self) -> Result<(), Error> {
        let instructions = self.assembler.steps.len();
        if instructions > MAX_INSTRUCTIONS {
            return Err(Error::TooLong { instructions });
        }
        Ok(())
    }

    /// Each call the profile names, and its rule chain.
    fn chains(&self) -> BTreeMap<u32, Chain> {
        let numbers = call_numbers();
        let mut chains: BTreeMap<u32, Chain> = BTreeMap::new();
        for (index, rule) in self.profile.rules.iter().enumerate() {
            for name in &rule.names {
                let Some(&number) = numbers.get(name.as_str()) else { continue };
                let chain = chains.entry(number).or_default();
                let decided =
                    chain.last().is_some_and(|&last| self.profile.rules[last].args.is_empty());
                // A rule after one with no tests is never reached, and a
                // name listed twice in one rule adds it once.
                if !decided && chain.last() != Some(&index) {
                    chain.push(index);
                }
            }
        }
        chains
    }

    /// The binary search over `runs`, sorted and apart: each leaf sends
    /// its run to its target, every other number to `default`.
    fn search(&mut self, runs: &[Run], default: Label) {
        let [first, ..] = runs else {
            self.assembler.ret(self.profile.default);
            return;
        };
        if runs.len() == 1 {
            self.leaf(first, default);
            return;
        }
        let (below, above) = runs.split_at(runs.len() / 2);
        let (low, high) = (self.assembler.label(), self.assembler.label());
        self.assembler.test(JGE, above[0].first, high, low);
        self.assembler.place(low);
        self.search(below, default);
        self.assembler.place(high);
        self.search(above, default);
    }

    fn leaf(&mut self, run: &Run, default: Label) {
        if run.first == run.last {
            self.assembler.test(JEQ, run.first, run.target, default);
            return;
        }
        let inside = self.assembler.label();
        self.assembler.test(JGE, run.first, inside, default);
        self.assembler.place(inside);
        self.assembler.test(JGT, run.last, default, run.target);
    }

    /// One call's rules in order, the first whose tests hold returning its
    /// value, and `default` when none does.
    fn rules(&mut self, chain: &[usize], default: Label) {
        let profile = self.profile;
        for (position, &index) in chain.iter().enumerate() {
            let rule = &profile.rules[index];
            let (value, args) = (rule.value, &rule.args);
            if args.is_empty() {
                self.assembler.ret(value);
                return;
            }
            let last = position + 1 == chain.len();
            let next = if last { default } else { self.assembler.label() };
            let pass = self.returning(value);
            for (at, arg) in args.iter().enumerate() {
                let yes = if at + 1 == args.len() { pass } else { self.assembler.label() };
                self.compare(arg, yes, next);
                if at + 1 < args.len() {
                    self.assembler.place(yes);
                }
            }
            if !last {
                self.assembler.place(next);
            }
        }
    }

    /// The test of one argument, high word first: goes to `yes` when it
    /// holds and to `no` when not.
    fn compare(&mut self, arg: &Compare, yes: Label, no: Label) {
        match arg.op {
            Op::Equal => self.equal(arg, yes, no),
            Op::NotEqual => self.equal(arg, no, yes),
            Op::Greater => self.ordered(arg, JGT, yes, no),
            Op::GreaterOrEqual => self.ordered(arg, JGE, yes, no),
            Op::Less => self.ordered(arg, JGE, no, yes),
            Op::LessOrEqual => self.ordered(arg, JGT, no, yes),
            Op::MaskedEqual => self.masked(arg, yes, no),
        }
    }

    fn equal(&mut self, arg: &Compare, yes: Label, no: Label) {
        let (high, low) = words(arg.value);
        let same_high = self.assembler.label();
        self.assembler.load(argument(arg.index, true));
        self.assembler.test(JEQ, high, same_high, no);
        self.assembler.place(same_high);
        self.assembler.load(argument(arg.index, false));
        self.assembler.test(JEQ, low, yes, no);
    }

    /// Goes to `yes` when the argument is above the operand (`JGT`) or
    /// not below it (`JGE`): the high words decide unless they are equal,
    /// then the low words.
    fn ordered(&mut self, arg: &Compare, low_code: u16, yes: Label, no: Label) {
        let (high, low) = words(arg.value);
        let (tie, same_high) = (self.assembler.label(), self.assembler.label());
        self.assembler.load(argument(arg.index, true));
        self.assembler.test(JGT, high, yes, tie);
        self.assembler.place(tie);
        self.assembler.test(JEQ, high, same_high, no);
        self.assembler.place(same_high);
        self.assembler.load(argument(arg.index, false));
        self.assembler.test(low_code, low, yes, no);
    }

    fn masked(&mut self, arg: &Compare, yes: Label, no: Label) {
        let (mask_high, mask_low) = words(arg.value);
        let (datum_high, datum_low) = words(arg.value_two);
        let same_high = self.assembler.label();
        self.assembler.load(argument(arg.index, true));
        self.assembler.and(mask_high);
        self.assembler.test(JEQ, datum_high, same_high, no);
        self.assembler.place(same_high);
        self.assembler.load(argument(arg.index, false));
        self.assembler.and(mask_low);
        self.assembler.test(JEQ, datum_low, yes, no);
    }
}

/// Calls `first` to `last`, which share a target.
struct Run {
    first: u32,
    last: u32,
    target: Label,
}

/// The offset of the high or low word of argument `index` in
/// `struct seccomp_data`, which x86-64 lays out with the low word first.
fn argument(index: usize, high: bool) -> u32 {
    let at = u32::try_from(index).expect("an argument index is below 6");
    16 + 8 * at + if high { 4 } else { 0 }
}

/// The high and the low 32 bits of `value`.
#[allow(clippy::cast_possible_truncation, reason = "the casts keep the low 32 bits, as meant")]
fn words(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

/// The call numbers of the names the Linux table knows.
fn call_numbers() -> BTreeMap<String, u32> {
    (0..u32::try_from(CALLS).expect("512 fits"))
        .filter_map(|number| Some((call_name(nr::name(u64::from(number))?), number)))
        .collect()
}

/// The reference evaluator, and what the tests and the fuzz target check
/// the program against it with.
#[cfg(any(test, feature = "fuzz"))]
pub mod reference {
    use super::{
        AUDIT_ARCH_I386, AUDIT_ARCH_X86_64, Compare, Op, Profile, RET_KILL_THREAD, X32_SYSCALL_BIT,
        call_name, nr, words,
    };
    use radix_bpf::{MAX_INSTRUCTIONS, Program, SeccompData};

    /// The call numbers the checks try: those of the Linux table's range
    /// and a little past it, which Linux has newer calls in.
    const NUMBERS: u32 = 468;

    /// What a call with number `number`, made with `arch` and `args`, is
    /// returned, judged straight from the profile: the x32 bit and the arch
    /// first, then the first rule that names the call and whose tests all
    /// hold, then the default.
    pub fn judge(profile: &Profile, number: u32, arch: u32, args: &[u64; 6]) -> u32 {
        if arch == AUDIT_ARCH_I386 {
            return if profile.x86 { profile.default } else { RET_KILL_THREAD };
        }
        if arch != AUDIT_ARCH_X86_64 {
            return RET_KILL_THREAD;
        }
        if number >= X32_SYSCALL_BIT {
            return if profile.x32 { profile.default } else { RET_KILL_THREAD };
        }
        let name = nr::name(u64::from(number)).map(call_name);
        let decides = |rule: &&super::Rule| {
            name.as_ref().is_some_and(|name| rule.names.contains(name))
                && rule.args.iter().all(|arg| holds(arg, args))
        };
        profile.rules.iter().find(decides).map_or(profile.default, |rule| rule.value)
    }

    /// Whether `args` pass one test, on whole 64-bit values.
    fn holds(arg: &Compare, args: &[u64; 6]) -> bool {
        let actual = args[arg.index];
        match arg.op {
            Op::NotEqual => actual != arg.value,
            Op::Less => actual < arg.value,
            Op::LessOrEqual => actual <= arg.value,
            Op::Equal => actual == arg.value,
            Op::GreaterOrEqual => actual >= arg.value,
            Op::Greater => actual > arg.value,
            Op::MaskedEqual => actual & arg.value == arg.value_two,
        }
    }

    /// The values of an argument that sit on the edges of `arg`: the
    /// operand and its neighbors, the same with another high word, the
    /// operand's words alone, and for a masked test the values that match
    /// by one bit.
    fn edges(arg: &Compare) -> Vec<u64> {
        let (high, low) = words(arg.value);
        let mut values = vec![
            arg.value,
            arg.value.wrapping_add(1),
            arg.value.wrapping_sub(1),
            arg.value.wrapping_add(1 << 32),
            arg.value.wrapping_sub(1 << 32),
            u64::from(low),
            u64::from(high) << 32,
            u64::from(high) << 32 | 0xffff_ffff,
        ];
        if arg.op == Op::MaskedEqual {
            let (mask, datum) = (arg.value, arg.value_two);
            values.extend([
                datum,
                datum | !mask,
                !mask,
                datum ^ mask.isolate_lowest_one(),
                datum ^ mask.checked_ilog2().map_or(0, |bit| 1u64 << bit),
                datum.wrapping_add(1),
                datum.wrapping_sub(1),
            ]);
        }
        values
    }

    /// Calls with the arguments to try them with: every number below
    /// [`NUMBERS`] with all arguments 0, and for each call a rule tests,
    /// the combinations of the edges of its tests. When there are more than
    /// `limit` for a call, `limit` of them, spread by a fixed sequence.
    pub fn probes(profile: &Profile, limit: usize) -> Vec<(u32, [u64; 6])> {
        let mut probes = Vec::new();
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for number in 0..NUMBERS {
            probes.push((number, [0; 6]));
            let Some(name) = nr::name(u64::from(number)).map(call_name) else { continue };
            let mut values: [Vec<u64>; 6] = std::array::from_fn(|_| vec![0]);
            for rule in profile.rules.iter().filter(|rule| rule.names.contains(&name)) {
                for arg in &rule.args {
                    values[arg.index].extend(edges(arg));
                }
            }
            for list in &mut values {
                list.sort_unstable();
                list.dedup();
            }
            let total = values.iter().fold(1usize, |total, list| total.saturating_mul(list.len()));
            for pick in 0..total.min(limit) {
                let mut rest = if total <= limit {
                    pick
                } else {
                    state =
                        state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    usize::try_from(state >> 33).unwrap_or(0)
                };
                let args: [u64; 6] = std::array::from_fn(|index| {
                    let list = &values[index];
                    let value = list[rest % list.len()];
                    rest /= list.len();
                    value
                });
                probes.push((number, args));
            }
        }
        probes
    }

    /// The first call the program and [`judge`] answer differently, if
    /// any, in words; or a program the kernel's checks refuse. A profile
    /// that is too long to compile has nothing to compare.
    pub fn disagreement(profile: &Profile) -> Option<String> {
        let compiled = match profile.compile() {
            Ok(compiled) => compiled,
            Err(super::Error::TooLong { .. }) => return None,
            Err(error) => return Some(error.to_string()),
        };
        let mut masks = vec![0u16; MAX_INSTRUCTIONS];
        let program = match Program::check(compiled.instructions.clone(), &mut masks) {
            Ok(program) => program,
            Err(invalid) => return Some(format!("the kernel refuses the program: {invalid:?}")),
        };
        let others = [0x3fff_ffff, X32_SYSCALL_BIT, X32_SYSCALL_BIT | 1, 0x8000_0000, u32::MAX];
        let calls = probes(profile, 512)
            .into_iter()
            .map(|(number, args)| (AUDIT_ARCH_X86_64, number, args))
            .chain(others.map(|number| (AUDIT_ARCH_X86_64, number, [0; 6])))
            .chain([(AUDIT_ARCH_I386, 0, [0; 6]), (0, 0, [0; 6]), (0x4000_003e, 1, [0; 6])]);
        for (arch, number, args) in calls {
            let data = SeccompData { nr: number.cast_signed(), arch, instruction_pointer: 0, args };
            let (expected, actual) = (judge(profile, number, arch, &args), program.run(&data));
            if expected != actual {
                return Some(format!(
                    "call {number:#x} of arch {arch:#x} with {args:x?}: the profile says \
                     {expected:#x}, the program {actual:#x}"
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::reference::{disagreement, probes};
    use super::*;
    use radix_bpf::seccomp::SeccompData;
    use radix_bpf::{Program, check};
    use serde_json::{Value, json};

    /// Podman's default profile (containers/common v0.64.2, Apache-2.0):
    /// the file as the project ships it, which Podman reduces to the
    /// rules of the container's capabilities before it gives it to a
    /// runtime.
    const PODMAN_PROFILE: &str = include_str!("podman-seccomp.json");

    /// What libseccomp 2.5 made of that profile on x86-64
    /// (`kernel/lib/bpf/src/fixtures/make.py`).
    const PODMAN_FILTER: &[u8] =
        include_bytes!("../../../../../kernel/lib/bpf/src/fixtures/podman-default.bpf");

    const ALLOW: u32 = RET_ALLOW;
    const EPERM_RETURN: u32 = RET_ERRNO | 1;
    const ENOSYS_RETURN: u32 = RET_ERRNO | 0x26;

    const READ: u32 = 0;
    const WRITE: u32 = 1;
    const IOCTL: u32 = 16;
    const SOCKET: u32 = 41;
    const SYSCTL: u32 = 156;

    fn profile(json: &Value) -> Profile {
        Profile::from_json(&json.to_string()).unwrap()
    }

    fn refused(json: &Value) -> Error {
        Profile::from_json(&json.to_string()).unwrap_err()
    }

    fn program(profile: &Profile) -> Program<Vec<Instruction>> {
        let compiled = profile.compile().unwrap();
        Program::check(compiled.instructions, &mut [0; MAX_INSTRUCTIONS]).unwrap()
    }

    fn ask(program: &Program<Vec<Instruction>>, number: u32, args: [u64; 6]) -> u32 {
        let data = SeccompData {
            nr: number.cast_signed(),
            arch: AUDIT_ARCH_X86_64,
            instruction_pointer: 0x40_1000,
            args,
        };
        program.run(&data)
    }

    fn first(value: u64) -> [u64; 6] {
        [value, 0, 0, 0, 0, 0]
    }

    /// A profile that allows `names` when `args` hold and kills the
    /// process otherwise.
    fn allowing(names: &[&str], args: &Value) -> Value {
        json!({
            "defaultAction": "SCMP_ACT_KILL_PROCESS",
            "syscalls": [{ "names": names, "action": "SCMP_ACT_ALLOW", "args": args }],
        })
    }

    fn agrees(json: &Value) {
        let profile = profile(json);
        assert_eq!(disagreement(&profile), None, "{json}");
    }

    #[test]
    fn a_profile_with_every_operator_is_judged_alike_by_the_evaluator_and_the_program() {
        agrees(&json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "defaultErrnoRet": 38,
            "architectures": ["SCMP_ARCH_X86_64", "SCMP_ARCH_X86", "SCMP_ARCH_X32"],
            "syscalls": [
                { "names": ["read", "write"], "action": "SCMP_ACT_ALLOW" },
                { "names": ["socket"], "action": "SCMP_ACT_ERRNO", "errnoRet": 97, "args": [
                    { "index": 0, "value": 40, "op": "SCMP_CMP_EQ" },
                    { "index": 1, "value": 1, "op": "SCMP_CMP_NE" },
                    { "index": 2, "value": 4294967296u64, "op": "SCMP_CMP_LT" },
                ]},
                { "names": ["ioctl"], "action": "SCMP_ACT_ALLOW", "args": [
                    { "index": 1, "value": 21505, "op": "SCMP_CMP_GE" },
                    { "index": 1, "value": 4294967297u64, "op": "SCMP_CMP_LE" },
                ]},
                { "names": ["ioctl"], "action": "SCMP_ACT_TRAP", "args": [
                    { "index": 1, "value": 18446744073709551615u64, "op": "SCMP_CMP_GT" },
                ]},
                { "names": ["clone", "unshare"], "action": "SCMP_ACT_ALLOW", "args": [
                    { "index": 0, "value": 2114060288u64, "valueTwo": 0, "op": "SCMP_CMP_MASKED_EQ" },
                ]},
                { "names": ["mmap"], "action": "SCMP_ACT_LOG", "args": [
                    { "index": 5, "value": 18374686479671623680u64, "valueTwo": 1229782938247303441u64,
                      "op": "SCMP_CMP_MASKED_EQ" },
                ]},
                { "names": ["getpid"], "action": "SCMP_ACT_TRACE", "errnoRet": 77 },
            ],
        }));
    }

    /// What an operator says of an argument and its operand.
    type Holds = fn(u64, u64) -> bool;

    #[test]
    fn each_operator_compares_whole_unsigned_64_bit_values() {
        let operands = [0u64, 1, 0xffff_ffff, 0x1_0000_0000, 0x1_0000_0001, 1 << 63, u64::MAX];
        let actuals = [
            0u64,
            1,
            2,
            0xffff_fffe,
            0xffff_ffff,
            0x1_0000_0000,
            0x1_0000_0001,
            0x2_0000_0000,
            0xffff_ffff_0000_0000,
            (1 << 63) - 1,
            1 << 63,
            u64::MAX - 1,
            u64::MAX,
        ];
        let operators: [(&str, Holds); 6] = [
            ("SCMP_CMP_EQ", |actual, operand| actual == operand),
            ("SCMP_CMP_NE", |actual, operand| actual != operand),
            ("SCMP_CMP_LT", |actual, operand| actual < operand),
            ("SCMP_CMP_LE", |actual, operand| actual <= operand),
            ("SCMP_CMP_GE", |actual, operand| actual >= operand),
            ("SCMP_CMP_GT", |actual, operand| actual > operand),
        ];
        for (operator, holds) in operators {
            for operand in operands {
                let args = json!([{ "index": 0, "value": operand, "op": operator }]);
                let filter = program(&profile(&allowing(&["ioctl"], &args)));
                for actual in actuals {
                    let expected = if holds(actual, operand) { ALLOW } else { RET_KILL_PROCESS };
                    assert_eq!(
                        ask(&filter, IOCTL, first(actual)),
                        expected,
                        "{actual:#x} {operator} {operand:#x}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_masked_test_compares_the_masked_argument_with_the_second_value() {
        let mask = 0xff00_0000_0000_00f0u64;
        let datum = 0x1200_0000_0000_0030u64;
        let args =
            json!([{ "index": 2, "value": mask, "valueTwo": datum, "op": "SCMP_CMP_MASKED_EQ" }]);
        let filter = program(&profile(&allowing(&["write"], &args)));
        let with = |third: u64| [0, 0, third, 0, 0, 0];
        assert_eq!(ask(&filter, WRITE, with(datum)), ALLOW);
        assert_eq!(ask(&filter, WRITE, with(datum | 0x00ff_ffff_ffff_ff0f)), ALLOW);
        assert_eq!(ask(&filter, WRITE, with(datum ^ (1 << 56))), RET_KILL_PROCESS);
        assert_eq!(ask(&filter, WRITE, with(datum ^ 0x10)), RET_KILL_PROCESS);
        assert_eq!(ask(&filter, WRITE, with(0)), RET_KILL_PROCESS);
        // The same bits of another argument do not count.
        assert_eq!(ask(&filter, WRITE, [datum, datum, 0, datum, datum, datum]), RET_KILL_PROCESS);
    }

    #[test]
    fn the_tests_of_a_rule_all_have_to_hold() {
        let args = json!([
            { "index": 0, "value": 5, "op": "SCMP_CMP_EQ" },
            { "index": 3, "value": 100, "op": "SCMP_CMP_GT" },
            { "index": 5, "value": 7, "valueTwo": 6, "op": "SCMP_CMP_MASKED_EQ" },
        ]);
        let filter = program(&profile(&allowing(&["read"], &args)));
        assert_eq!(ask(&filter, READ, [5, 0, 0, 101, 0, 6]), ALLOW);
        assert_eq!(ask(&filter, READ, [5, 0, 0, 101, 0, 14]), ALLOW);
        assert_eq!(ask(&filter, READ, [4, 0, 0, 101, 0, 6]), RET_KILL_PROCESS);
        assert_eq!(ask(&filter, READ, [5, 0, 0, 100, 0, 6]), RET_KILL_PROCESS);
        assert_eq!(ask(&filter, READ, [5, 0, 0, 101, 0, 7]), RET_KILL_PROCESS);
    }

    #[test]
    fn any_test_decides_where_a_rule_tests_one_argument_twice() {
        let equal =
            |index: u32, value: u64| json!({"index": index, "value": value, "op": "SCMP_CMP_EQ"});
        let refusing = |args: Value| {
            profile(&json!({
                "defaultAction": "SCMP_ACT_ALLOW",
                "syscalls": [{ "names": ["ioctl"], "action": "SCMP_ACT_ERRNO", "args": args }],
            }))
        };
        let twice = refusing(json!([equal(0, 16), equal(0, 17)]));
        let filter = program(&twice);
        for (value, answer) in [(16, EPERM_RETURN), (17, EPERM_RETURN), (2, ALLOW)] {
            assert_eq!(ask(&filter, IOCTL, first(value)), answer, "{value}");
        }
        assert_eq!(disagreement(&twice), None);
        // The tests of the other arguments are rules of their own too.
        let filter = program(&refusing(json!([equal(0, 16), equal(1, 3), equal(0, 17)])));
        assert_eq!(ask(&filter, IOCTL, [2, 3, 0, 0, 0, 0]), EPERM_RETURN);
        assert_eq!(ask(&filter, IOCTL, [2, 2, 0, 0, 0, 0]), ALLOW);
    }

    #[test]
    fn the_filter_of_a_container_has_its_profiles_flags_and_no_profile_allows_all() {
        let logging = json!({
            "defaultAction": "SCMP_ACT_ALLOW",
            "flags": ["SECCOMP_FILTER_FLAG_LOG", "SECCOMP_FILTER_FLAG_SPEC_ALLOW"],
        });
        for no_new_privileges in [false, true] {
            let filter = filter(Some(&logging), no_new_privileges).unwrap().unwrap();
            let both = ExecFilterFlags::LOG.union(ExecFilterFlags::SPEC_ALLOW);
            assert_eq!(filter.flags, both, "{no_new_privileges}");
        }
        assert_eq!(filter(None, false), Ok(None));
        let all = filter(None, true).unwrap().unwrap();
        // One `ret` of SECCOMP_RET_ALLOW (0x7fff0000), as sock_filter has it.
        assert_eq!(all.program, [6, 0, 0, 0, 0, 0, 0xff, 0x7f]);
    }

    #[test]
    fn the_first_rule_of_a_call_whose_tests_hold_decides() {
        let profile = profile(&json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "syscalls": [
                { "names": ["ioctl"], "action": "SCMP_ACT_ERRNO", "errnoRet": 2,
                  "args": [{ "index": 0, "value": 5, "op": "SCMP_CMP_EQ" }] },
                { "names": ["ioctl", "read"], "action": "SCMP_ACT_ALLOW",
                  "args": [{ "index": 0, "value": 3, "op": "SCMP_CMP_GE" }] },
                { "names": ["ioctl"], "action": "SCMP_ACT_ERRNO", "errnoRet": 7 },
                { "names": ["ioctl"], "action": "SCMP_ACT_ALLOW" },
            ],
        }));
        let filter = program(&profile);
        assert_eq!(ask(&filter, IOCTL, first(5)), RET_ERRNO | 2);
        assert_eq!(ask(&filter, IOCTL, first(6)), ALLOW);
        assert_eq!(ask(&filter, IOCTL, first(2)), RET_ERRNO | 7);
        assert_eq!(ask(&filter, READ, first(2)), EPERM_RETURN);
        assert_eq!(ask(&filter, READ, first(3)), ALLOW);
        assert_eq!(disagreement(&profile), None);
    }

    #[test]
    fn a_call_no_rule_names_gets_the_default_action() {
        let filter = program(&profile(&json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "defaultErrnoRet": 38,
            "syscalls": [{ "names": ["read"], "action": "SCMP_ACT_ALLOW" }],
        })));
        assert_eq!(ask(&filter, READ, [0; 6]), ALLOW);
        for number in [WRITE, IOCTL, 334, 439, 440, 467, 0x3fff_ffff] {
            assert_eq!(ask(&filter, number, [0; 6]), ENOSYS_RETURN, "{number}");
        }
    }

    #[test]
    fn every_action_returns_its_value_and_an_errno_only_where_it_takes_one() {
        let value = |action: &str, errno: Option<u32>| {
            let mut rule = json!({ "names": ["read"], "action": action });
            if let Some(errno) = errno {
                rule["errnoRet"] = errno.into();
            }
            let filter = program(&profile(
                &json!({ "defaultAction": "SCMP_ACT_ALLOW", "syscalls": [rule] }),
            ));
            ask(&filter, READ, [0; 6])
        };
        assert_eq!(value("SCMP_ACT_KILL", None), 0);
        assert_eq!(value("SCMP_ACT_KILL_THREAD", None), 0);
        assert_eq!(value("SCMP_ACT_KILL_PROCESS", None), 0x8000_0000);
        assert_eq!(value("SCMP_ACT_TRAP", None), 0x0003_0000);
        assert_eq!(value("SCMP_ACT_ERRNO", None), 0x0005_0001);
        assert_eq!(value("SCMP_ACT_ERRNO", Some(0)), 0x0005_0000);
        assert_eq!(value("SCMP_ACT_ERRNO", Some(4095)), 0x0005_0fff);
        assert_eq!(value("SCMP_ACT_TRACE", None), 0x7ff0_0001);
        assert_eq!(value("SCMP_ACT_TRACE", Some(65535)), 0x7ff0_ffff);
        assert_eq!(value("SCMP_ACT_LOG", None), 0x7ffc_0000);
        assert_eq!(value("SCMP_ACT_ALLOW", None), 0x7fff_0000);
    }

    #[test]
    fn the_default_action_takes_the_default_errno() {
        let default = |action: &str, errno: Value| {
            let filter =
                program(&profile(&json!({ "defaultAction": action, "defaultErrnoRet": errno })));
            ask(&filter, READ, [0; 6])
        };
        assert_eq!(default("SCMP_ACT_ERRNO", json!(38)), ENOSYS_RETURN);
        assert_eq!(default("SCMP_ACT_ERRNO", json!(null)), RET_ERRNO | 1);
        assert_eq!(default("SCMP_ACT_TRACE", json!(9)), RET_TRACE | 9);
        let filter = program(&profile(&json!({ "defaultAction": "SCMP_ACT_ERRNO" })));
        assert_eq!(ask(&filter, READ, [0; 6]), EPERM_RETURN);
    }

    #[test]
    fn calls_the_linux_table_lacks_are_skipped() {
        let bare = json!({ "defaultAction": "SCMP_ACT_ERRNO" });
        let only_unknown = json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "syscalls": [{ "names": ["no_such_call", "stat64", "process_madvise"], "action": "SCMP_ACT_ALLOW" }],
        });
        assert_eq!(
            profile(&only_unknown).compile().unwrap().instructions,
            profile(&bare).compile().unwrap().instructions
        );
        let some_unknown = json!({
            "defaultAction": "SCMP_ACT_ERRNO",
            "syscalls": [{ "names": ["no_such_call", "read", "process_madvise"], "action": "SCMP_ACT_ALLOW" }],
        });
        let filter = program(&profile(&some_unknown));
        assert_eq!(ask(&filter, READ, [0; 6]), ALLOW);
        assert_eq!(ask(&filter, 440, [0; 6]), EPERM_RETURN);
    }

    #[test]
    fn the_sysctl_call_is_named_as_libseccomp_names_it() {
        let filter = program(&profile(&allowing(&["_sysctl"], &json!([]))));
        assert_eq!(ask(&filter, SYSCTL, [0; 6]), ALLOW);
        let filter = program(&profile(&allowing(&["sysctl"], &json!([]))));
        assert_eq!(ask(&filter, SYSCTL, [0; 6]), RET_KILL_PROCESS);
    }

    #[test]
    fn a_call_in_a_run_of_numbers_gets_the_run_s_target() {
        let names = ["read", "write", "open", "close", "stat", "fstat", "lstat", "poll"];
        let filter = program(&profile(&allowing(&names, &json!(null))));
        for number in 0..=7 {
            assert_eq!(ask(&filter, number, [0; 6]), ALLOW);
        }
        for number in [8, 9, 100, 439] {
            assert_eq!(ask(&filter, number, [0; 6]), RET_KILL_PROCESS);
        }
        // One search leaf and the tests above it, not a test for each call.
        assert!(filter.len() < 16, "{} instructions", filter.len());
    }

    #[test]
    fn a_call_from_another_arch_or_with_the_x32_bit_is_not_given_the_rules() {
        let with = |architectures: Value| {
            profile(&json!({
                "defaultAction": "SCMP_ACT_ERRNO",
                "defaultErrnoRet": 38,
                "architectures": architectures,
                "syscalls": [{ "names": ["read"], "action": "SCMP_ACT_ALLOW" }],
            }))
        };
        let ask_arch = |filter: &Program<Vec<Instruction>>, arch: u32, number: u32| {
            let data = SeccompData { nr: number.cast_signed(), arch, ..SeccompData::default() };
            filter.run(&data)
        };
        let plain = program(&with(json!(["SCMP_ARCH_X86_64"])));
        let listed = program(&with(json!([
            "SCMP_ARCH_X86_64",
            "SCMP_ARCH_X86",
            "SCMP_ARCH_X32",
            "SCMP_ARCH_AARCH64",
            "SCMP_ARCH_NO_SUCH"
        ])));
        let default = ENOSYS_RETURN;
        for number in [READ, WRITE, 0x3fff_ffff] {
            let rules = if number == READ { ALLOW } else { default };
            assert_eq!(ask_arch(&plain, AUDIT_ARCH_X86_64, number), rules, "{number:#x}");
            assert_eq!(ask_arch(&listed, AUDIT_ARCH_X86_64, number), rules, "{number:#x}");
        }
        for number in [X32_SYSCALL_BIT, X32_SYSCALL_BIT | READ, 0x8000_0000, u32::MAX] {
            assert_eq!(ask_arch(&plain, AUDIT_ARCH_X86_64, number), RET_KILL_THREAD, "{number:#x}");
            assert_eq!(ask_arch(&listed, AUDIT_ARCH_X86_64, number), default, "{number:#x}");
        }
        for number in [READ, WRITE] {
            assert_eq!(ask_arch(&plain, AUDIT_ARCH_I386, number), RET_KILL_THREAD);
            assert_eq!(ask_arch(&listed, AUDIT_ARCH_I386, number), default);
            for other in [0, 0x4000_003e, 0xc000_00b7] {
                assert_eq!(ask_arch(&plain, other, number), RET_KILL_THREAD);
                assert_eq!(ask_arch(&listed, other, number), RET_KILL_THREAD);
            }
        }
    }

    #[test]
    fn the_flags_are_returned_and_tsync_is_taken_and_dropped() {
        let flags = |names: Value| {
            let profile = profile(&json!({ "defaultAction": "SCMP_ACT_ALLOW", "flags": names }));
            profile.compile().unwrap().flags
        };
        assert_eq!(flags(json!([])), 0);
        assert_eq!(flags(json!(["SECCOMP_FILTER_FLAG_TSYNC"])), 0);
        assert_eq!(flags(json!(["SECCOMP_FILTER_FLAG_LOG"])), 2);
        assert_eq!(flags(json!(["SECCOMP_FILTER_FLAG_SPEC_ALLOW"])), 4);
        assert_eq!(
            flags(json!([
                "SECCOMP_FILTER_FLAG_SPEC_ALLOW",
                "SECCOMP_FILTER_FLAG_TSYNC",
                "SECCOMP_FILTER_FLAG_LOG"
            ])),
            6
        );
    }

    #[test]
    fn what_needs_user_notification_is_refused_naming_the_field() {
        let refusal = |json: Value| match refused(&json) {
            Error::Unsupported { field, .. } => field,
            other => panic!("{other:?}"),
        };
        let allow = json!("SCMP_ACT_ALLOW");
        assert_eq!(
            refusal(json!({ "defaultAction": allow, "listenerPath": "/run/agent.sock" })),
            "linux.seccomp.listenerPath"
        );
        assert_eq!(
            refusal(json!({ "defaultAction": allow, "listenerMetadata": "tag" })),
            "linux.seccomp.listenerMetadata"
        );
        assert_eq!(
            refusal(json!({ "defaultAction": "SCMP_ACT_NOTIFY" })),
            "linux.seccomp.defaultAction"
        );
        assert_eq!(
            refusal(json!({
                "defaultAction": allow,
                "syscalls": [
                    { "names": ["read"], "action": "SCMP_ACT_ALLOW" },
                    { "names": ["write"], "action": "SCMP_ACT_NOTIFY" },
                ],
            })),
            "linux.seccomp.syscalls[1].action"
        );
        assert_eq!(
            refusal(json!({
                "defaultAction": allow,
                "flags": ["SECCOMP_FILTER_FLAG_LOG", "SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV"],
            })),
            "linux.seccomp.flags[1]"
        );
        let message = refused(&json!({ "defaultAction": allow, "listenerPath": "/x" })).to_string();
        assert!(message.contains("linux.seccomp.listenerPath is not supported"), "{message}");
        assert!(message.contains("SCMP_ACT_NOTIFY"), "{message}");
    }

    #[test]
    fn a_value_the_specification_does_not_allow_is_refused_naming_the_field() {
        let field = |json: Value| match refused(&json) {
            Error::Invalid { field, .. } => field,
            other => panic!("{other:?}"),
        };
        let rule = |extra: Value| {
            let mut rule = json!({ "names": ["read"], "action": "SCMP_ACT_ALLOW" });
            for (key, value) in extra.as_object().unwrap() {
                rule[key] = value.clone();
            }
            json!({ "defaultAction": "SCMP_ACT_ERRNO", "syscalls": [rule] })
        };
        assert_eq!(
            field(json!({ "defaultAction": "SCMP_ACT_MAYBE" })),
            "linux.seccomp.defaultAction"
        );
        assert_eq!(
            field(json!({ "defaultAction": "SCMP_ACT_ALLOW", "defaultErrnoRet": 1 })),
            "linux.seccomp.defaultErrnoRet"
        );
        assert_eq!(
            field(json!({ "defaultAction": "SCMP_ACT_ERRNO", "defaultErrnoRet": 4096 })),
            "linux.seccomp.defaultErrnoRet"
        );
        assert_eq!(
            field(
                json!({ "defaultAction": "SCMP_ACT_ALLOW", "flags": ["SECCOMP_FILTER_FLAG_FAST"] })
            ),
            "linux.seccomp.flags[0]"
        );
        assert_eq!(
            field(rule(json!({ "action": "SCMP_ACT_ERRNOR" }))),
            "linux.seccomp.syscalls[0].action"
        );
        assert_eq!(field(rule(json!({ "errnoRet": 1 }))), "linux.seccomp.syscalls[0].errnoRet");
        assert_eq!(field(rule(json!({ "names": [] }))), "linux.seccomp.syscalls[0].names");
        assert_eq!(
            field(rule(json!({ "args": [{ "index": 6, "value": 1, "op": "SCMP_CMP_EQ" }] }))),
            "linux.seccomp.syscalls[0].args[0].index"
        );
        assert_eq!(
            field(rule(json!({ "args": [
                { "index": 5, "value": 1, "op": "SCMP_CMP_EQ" },
                { "index": 0, "value": 1, "op": "SCMP_CMP_ABOUT" },
            ] }))),
            "linux.seccomp.syscalls[0].args[1].op"
        );
    }

    #[test]
    fn text_that_is_not_a_profile_is_refused_with_the_parser_s_message() {
        for text in ["", "[]", "{", r#"{"defaultAction": 7}"#, r#"{"syscalls": []}"#] {
            let Err(Error::Json(message)) = Profile::from_json(text) else {
                panic!("{text} was taken");
            };
            assert!(!message.is_empty());
        }
        let message = Profile::from_json("{").unwrap_err().to_string();
        assert!(message.starts_with("the seccomp profile is not valid: "), "{message}");
    }

    #[test]
    fn fields_the_specification_does_not_have_are_ignored() {
        let profile = profile(&json!({
            "defaultAction": "SCMP_ACT_ALLOW",
            "archMap": [],
            "syscalls": [{ "names": ["read"], "action": "SCMP_ACT_ERRNO", "comment": "no",
                           "includes": { "caps": ["CAP_SYS_ADMIN"] }, "args": null }],
        }));
        assert_eq!(ask(&program(&profile), READ, [0; 6]), EPERM_RETURN);
    }

    /// A profile that gives each of the first `count` calls of the table a
    /// rule of its own, which tests three arguments.
    fn with_rules_for(count: usize) -> Value {
        let numbers = call_numbers();
        let mut names: Vec<&String> = numbers.keys().collect();
        names.sort();
        let rules: Vec<Value> = names
            .into_iter()
            .take(count)
            .zip(0u64..)
            .map(|(name, value)| {
                json!({ "names": [name], "action": "SCMP_ACT_ALLOW", "args": [
                    { "index": 0, "value": value, "op": "SCMP_CMP_EQ" },
                    { "index": 1, "value": value << 33, "op": "SCMP_CMP_GT" },
                    { "index": 2, "value": value, "op": "SCMP_CMP_NE" },
                ]})
            })
            .collect();
        json!({ "defaultAction": "SCMP_ACT_ERRNO", "syscalls": rules })
    }

    #[test]
    fn a_profile_that_needs_more_than_4096_instructions_is_refused() {
        let mut longest = 0;
        let refusal = (1..=400)
            .find_map(|count| match profile(&with_rules_for(count)).compile() {
                Ok(compiled) => {
                    longest = compiled.instructions.len();
                    None
                }
                Err(error) => Some(error),
            })
            .expect("400 calls with three tests each do not fit");
        assert!(longest <= MAX_INSTRUCTIONS && longest > MAX_INSTRUCTIONS - 100, "{longest}");
        let Error::TooLong { instructions } = refusal else { panic!("{refusal:?}") };
        assert!(instructions > MAX_INSTRUCTIONS);
        let message = refusal.to_string();
        assert!(
            message.contains("4096") && message.contains(&instructions.to_string()),
            "{message}"
        );
    }

    #[test]
    fn a_long_program_jumps_where_the_short_jumps_do_not_reach() {
        let profile = profile(&with_rules_for(120));
        let compiled = profile.compile().unwrap();
        assert!(compiled.instructions.len() > 1000);
        let far = compiled.instructions.iter().filter(|i| i.code == JMP | JA).count();
        assert!(far > 100, "{far} unconditional jumps");
        assert_eq!(disagreement(&profile), None);
    }

    #[test]
    fn the_program_the_kernel_reads_back_is_the_one_compiled() {
        let profile = profile(&with_rules_for(60));
        let compiled = profile.compile().unwrap();
        let bytes = compiled.to_bytes();
        assert_eq!(bytes.len(), compiled.instructions.len() * INSTRUCTION);
        let read: Vec<Instruction> = bytes
            .as_chunks::<INSTRUCTION>()
            .0
            .iter()
            .map(|chunk| Instruction::from_bytes(*chunk))
            .collect();
        assert_eq!(read, compiled.instructions);
        assert_eq!(check(&read), Ok(()));
    }

    /// Podman's profile for a container with its default capabilities on
    /// x86-64, as `fixtures/make.py` of radix-bpf reduces it for
    /// libseccomp: the rules whose `includes` and `excludes` those
    /// capabilities satisfy, with the x86 and x32 architectures added.
    fn podmans_profile() -> Profile {
        const CAPABILITIES: [&str; 11] = [
            "CAP_CHOWN",
            "CAP_DAC_OVERRIDE",
            "CAP_FOWNER",
            "CAP_FSETID",
            "CAP_KILL",
            "CAP_NET_BIND_SERVICE",
            "CAP_SETFCAP",
            "CAP_SETGID",
            "CAP_SETPCAP",
            "CAP_SETUID",
            "CAP_SYS_CHROOT",
        ];
        let listed = |rule: &Value, part: &str, key: &str| -> Vec<String> {
            let names = rule[part][key].as_array().into_iter().flatten();
            names.map(|name| name.as_str().unwrap().to_owned()).collect()
        };
        let applies = |rule: &Value| {
            let arches = listed(rule, "includes", "arches");
            let included = listed(rule, "includes", "caps");
            let excluded = listed(rule, "excludes", "caps");
            (arches.is_empty() || arches.iter().any(|arch| arch == "amd64"))
                && included.iter().all(|cap| CAPABILITIES.contains(&cap.as_str()))
                && !excluded.iter().any(|cap| CAPABILITIES.contains(&cap.as_str()))
        };
        let mut whole: Value = serde_json::from_str(PODMAN_PROFILE).unwrap();
        let rules =
            whole["syscalls"].as_array().unwrap().iter().filter(|rule| applies(rule)).cloned();
        whole["syscalls"] = rules.collect();
        whole["architectures"] = json!(["SCMP_ARCH_X86_64", "SCMP_ARCH_X86", "SCMP_ARCH_X32"]);
        profile(&whole)
    }

    #[test]
    fn podmans_default_profile_is_judged_alike_by_the_evaluator_and_the_program() {
        assert_eq!(disagreement(&podmans_profile()), None);
    }

    #[test]
    fn podmans_default_profile_compiles_to_a_program_the_kernel_takes() {
        let compiled = podmans_profile().compile().unwrap();
        assert!(compiled.instructions.len() < MAX_INSTRUCTIONS, "{}", compiled.instructions.len());
        assert_eq!(compiled.flags, 0);
    }

    /// The calls Podman's profile names that libseccomp 2.5 numbers and the
    /// Linux table does not: process_madvise 440, mount_setattr 442,
    /// quotactl_fd 443, landlock_create_ruleset 444, landlock_add_rule 445,
    /// landlock_restrict_self 446, memfd_secret 447, process_mrelease 448,
    /// cachestat 451, fchmodat2 452, map_shadow_stack 453, futex_wake 454,
    /// futex_wait 455 and futex_requeue 456. Their names are skipped, so
    /// they get the default action.
    const NUMBERED_ONLY_BY_LIBSECCOMP: [u32; 14] =
        [440, 442, 443, 444, 445, 446, 447, 448, 451, 452, 453, 454, 455, 456];

    fn podmans_libseccomp_filter() -> Program<Vec<Instruction>> {
        let (chunks, rest) = PODMAN_FILTER.as_chunks::<INSTRUCTION>();
        assert!(rest.is_empty());
        let instructions: Vec<Instruction> =
            chunks.iter().map(|chunk| Instruction::from_bytes(*chunk)).collect();
        Program::check(instructions, &mut [0; MAX_INSTRUCTIONS]).unwrap()
    }

    #[test]
    fn podmans_default_profile_gives_the_answers_libseccomp_gives() {
        let profile = podmans_profile();
        let (ours, theirs) = (program(&profile), podmans_libseccomp_filter());
        let mut differing = std::collections::BTreeSet::new();
        for (number, args) in probes(&profile, 4096) {
            let (ours, theirs) = (ask(&ours, number, args), ask(&theirs, number, args));
            if ours == theirs {
                continue;
            }
            if NUMBERED_ONLY_BY_LIBSECCOMP.contains(&number) {
                assert_eq!(ours, ENOSYS_RETURN, "call {number}");
            } else {
                // The profile allows `socket` unless the domain is AF_NETLINK
                // and the protocol NETLINK_AUDIT, in two rules (a protocol other
                // than NETLINK_AUDIT, a domain other than AF_NETLINK) that
                // together say that. libseccomp 2.5 refuses the second with
                // EEXIST once x86 is one of the arches (`make.py` goes on, as
                // Podman does), so its filter gives the default action to
                // the other domains with that protocol.
                assert_eq!(number, SOCKET, "call {number} with {args:x?}");
                assert!(args[0] != 16 && args[2] == 9, "{args:x?}");
                assert_eq!((ours, theirs), (ALLOW, ENOSYS_RETURN));
            }
            differing.insert(number);
        }
        let mut expected: Vec<u32> = NUMBERED_ONLY_BY_LIBSECCOMP.to_vec();
        expected.push(SOCKET);
        expected.sort_unstable();
        assert_eq!(differing.into_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn podmans_default_profile_treats_the_other_arches_as_libseccomp_does_but_for_their_rules() {
        let profile = podmans_profile();
        let (ours, theirs) = (program(&profile), podmans_libseccomp_filter());
        let ask_arch = |filter: &Program<Vec<Instruction>>, arch: u32, number: u32| {
            filter.run(&SeccompData { nr: number.cast_signed(), arch, ..SeccompData::default() })
        };
        for number in [READ, WRITE, IOCTL, SOCKET, 134, 334, 439, X32_SYSCALL_BIT | READ] {
            // Numbers from the x32 bit up are the x32 ABI's, which Dukovo has
            // not: they get the default action, where libseccomp's filter
            // holds the x32 rules.
            if number >= X32_SYSCALL_BIT {
                assert_eq!(ask_arch(&ours, AUDIT_ARCH_X86_64, number), ENOSYS_RETURN);
            } else {
                assert_eq!(
                    ask_arch(&ours, AUDIT_ARCH_X86_64, number),
                    ask_arch(&theirs, AUDIT_ARCH_X86_64, number)
                );
            }
            // 32-bit x86 likewise has its own rules there and none here.
            assert_eq!(ask_arch(&ours, AUDIT_ARCH_I386, number), ENOSYS_RETURN);
            // Any other arch ends the thread, as libseccomp's bad-arch action does.
            for other in [0, 0x4000_003e, 0xc000_00b7] {
                assert_eq!(ask_arch(&ours, other, number), RET_KILL_THREAD);
                assert_eq!(ask_arch(&theirs, other, number), RET_KILL_THREAD);
            }
        }
    }
}
