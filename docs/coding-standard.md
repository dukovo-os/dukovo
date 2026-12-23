<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coding standard

This standard applies to every crate in the repository. It implements
section 12.2 of the Radix specification; the lints named here are set in the
workspace manifests, so `./ob lint` and CI enforce them.

## Language and toolchain

- Rust, edition 2024, built with the nightly pinned in `rust-toolchain.toml`.
- Kernel code is `#![no_std]`. Host tools use the standard library.
- Code is formatted with rustfmt (`./ob fmt`, settings in `rustfmt.toml`)
  and passes Clippy with every warning treated as an error.

## Lints

Besides Clippy's default lints, every workspace turns on the same 42 of its
pedantic ones: those that find bugs (`cast_ptr_alignment`,
`missing_panics_doc`, `large_stack_arrays`, `no_mangle_with_rust_abi`,
`case_sensitive_file_extension_comparisons`), needless copies and work
(`needless_pass_by_value`, `assigning_clones`, `implicit_clone`,
`large_types_passed_by_value`, `format_collect`, `unused_self`), and
pointer casts that do not say what they keep (`ptr_as_ptr`,
`borrow_as_ptr`, `ref_as_ptr`), with a few that keep code alike
(`manual_let_else`, `semicolon_if_nothing_returned`). The set is listed
once in each manifest, the four workspaces' and the bench program's, and
a test of xtask's checks that the five agree.

The user programs also have `userspace/programs/clippy.toml`, which names
the methods they may not call: `set_read_timeout` and `set_write_timeout`
of a Unix socket, which work on Linux, where the unit tests run, and fail
on Dukovo. `sysapi::deadline` gives a Unix stream a time limit instead.

The rest of the pedantic group stays off. Most of it is taste
(`must_use_candidate`, `module_name_repetitions`, `doc_markdown`), and the
casting lints (`cast_possible_truncation`, `cast_possible_wrap`,
`cast_sign_loss`, `cast_precision_loss`) fire on thousands of casts that
are right by construction, such as a page count into `usize` or a
register's low bits; a cast that can lose bits or change sign is checked
in review instead, and one that may meet such a value uses `try_from` or
says in a comment why it cannot. Code with reason to differ from a lint
allows it where it is, with a comment saying why.

## `unsafe` code

Only the trusted computing base may use `unsafe` (ADR 0730). Today that is:

- the architecture crate `kernel/arch/x86_64`, for everything that touches
  hardware: port and MSR access, page tables, descriptor tables, assembly;
- the RISC-V crate `kernel/arch/riscv64`, which is `#![deny(unsafe_code)]`
  and allows it only in its smoke boot (ADR 0270): its entry and trap
  assembly, SBI calls, CSRs and the device tree OpenSBI passes;
- `kernel/lib/sync`, whose locks hand out references guarded by atomics;
- the device access library `kernel/lib/hw`, which is
  `#![deny(unsafe_code)]` and allows it only in the volatile accesses to
  device registers and DMA memory, in the `unsafe` constructors that
  the architecture calls, whose contracts say what it promises, and in
  the processor's CRC-32C instruction and BMI2's shifts, which read and
  write registers alone;
- the memory manager `kernel/mm`, which is `#![deny(unsafe_code)]` and
  allows it only in the modules that touch the memory it manages (its raw
  accesses, the slab free-object pattern, the heap's `free`, its
  `Platform` trait and the stress test) and in the counting allocator
  that tests measure a structure's memory with, which passes every call
  on; its allocators' logic is safe code, checked on the host and by
  Kani;
- `kernel/lib/uacpi`, which links uACPI's C, the interpreter of the
  firmware's AML (ADR 0200): it is `#![deny(unsafe_code)]` and allows it
  only in its `ffi` module, where the C is called and calls the kernel
  back through a safe trait;
- the kernel crate `kernel/radix`, which is `#![deny(unsafe_code)]` and
  allows it only at marked sites: exporting its entry point, putting the
  locks into panic mode, the context switch and borrowing the running
  thread, per-CPU data, building an open file in place, handing half
  of a `join` on the caller's stack to another CPU's helper (ADR 0133),
  and borrowing an object from a locked capability space (ADR 0354);
- the vDSO `kernel/lib/vdso`, which is `#![deny(unsafe_code)]` and allows
  it only in its host tests, which call the functions of the image they
  map;
- in user space, `libradix`'s system call stubs and the runtime
  `radix-rt` (its start-up and heap), for the programs without Rust's
  standard library; the user-mode tests `usertests`, which make raw calls
  on purpose; and **sysapi** (`userspace/programs/sysapi`), for the
  programs on the standard library;
- the firmware crate `boot/efiapi` (ADR 0960), through which the boot
  manager and the startup image's stub call UEFI: the firmware's calls
  are function pointers and tables it lays out, and the hand-off to the
  kernel is assembly. It wraps each in a safe function, as sysapi does
  for the system, and no other crate of `boot/` uses `unsafe`.

Every other crate starts each of its targets with
`#![forbid(unsafe_code)]`: its library, its programs, its tests, benchmarks
and examples, and its build script, each of which Rust compiles as a crate
of its own. That covers the other kernel crates, including the other
libraries under `kernel/lib/`, the HAL, the AArch64 stubs and the system
call interface `kernel/abi`; the build tools under `tools/`; and every
service, program, library and test in user space. In particular every
parser of data from outside the kernel (boot information, ACPI tables,
microcode, fonts, the symbol table, the crash log) is safe code, and so are
the capability core `kernel/cap`, which decides who may use what, the
scheduling policy `kernel/sched`, and the lock checker `kernel/lib/lockdep`.
The one exception is the firmware's AML, which uACPI's C interprets.

A program on Rust's standard library makes every call that the standard
library has none for through sysapi: descriptors, pipes and descriptors
passed over a socket, files' extended attributes, nodes and times, forks,
sessions and the environment, signals, `poll`, terminals and
pseudo-terminals, accounts, the host's name, random bytes, memory shared
with the kernel by a file, and the kernel's own calls (`sysapi::kernel`).
sysapi's functions are safe because of rules that hold for the whole
program, which a function can check and a block in a program cannot:

- Descriptors are `OwnedFd`, taken as `impl AsFd`; what sysapi makes is
  closed on exec.
- A descriptor a parent handed down is claimed with `fd::handed_down`,
  which takes a number only once (it marks it closed on exec as it takes
  it), and standard input and output with `fd::take_standard`, which
  leaves them on the null device. A program never makes an owned
  descriptor from a number itself.
- A fork and a change to the environment are refused while the process
  has more than one thread.
- A signal is caught by sysapi's one handler, which sets a flag in a
  `static Caught` and may wake a pipe; the program never writes a handler.
- A service waits for what it does next, and never sleeps a short time
  to look at a flag again: its signals wake its `poll` through a pipe
  (systools' `Wake`), whose timeout is the time of the next thing due,
  and none when nothing is (ADR 0820). One that follows devices waits on
  `/kernel/device_changes` with it (`DeviceChanges`, ADR 0821).
- Memory shared with the kernel by a file is a `MemoryFile` sysapi makes,
  with no name and no descriptor given out, which is mapped once and
  keeps its length from then on: the one `SharedMapping` lends its pages
  as slices. The program names the file's slot only in a kernel request
  that reads the pages, as the display layer reads a picture's. A file
  whose descriptor goes to a library that draws in its pages, as a
  picture's goes to the renderer, has no `SharedMapping`: the program's
  mapping of it is a `SharedCells`, which lends the pages as cells, and
  the library draws on the thread that holds it.

A program that needs a call sysapi lacks adds it to sysapi, with a test,
and calls that.

`ob lint` checks all of this (`tools/xtask/src/unsafe_code.rs`): every
target of every crate in the workspaces starts with
`#![forbid(unsafe_code)]`, but those of the crates above.

Wherever `unsafe` is used:

- Every `unsafe` block is preceded by a `// SAFETY:` comment that states
  which invariants make it sound (Clippy `undocumented_unsafe_blocks` is
  `deny`).
- Every `unsafe fn` has a `# Safety` section saying what the caller must
  guarantee (Clippy `missing_safety_doc` is `deny`).
- Unsafe operations inside an `unsafe fn` still need their own `unsafe`
  block (`unsafe_op_in_unsafe_fn` is `deny`).
- Keep `unsafe` blocks small, and wrap them in safe functions whose
  signatures make misuse impossible, as `Serial` does for port I/O.

## Errors and panics

- Recoverable failures return `Result` with an error type that says what
  went wrong. Errors are not silently discarded; where a result really
  cannot fail, say so in a comment next to the discard.
- Production kernel paths do not panic. A panic is acceptable only for an
  invariant violation the kernel cannot continue from, such as being started
  without a Multiboot2 boot loader.
- Resources are released by `Drop` (RAII), not by hand on each exit path.

## Indices a program chooses

- An index a program chooses (a system call's number, a capability slot, a
  method's argument, a signal, a timer or a request number, an entry read
  from memory shared with the kernel) goes through
  `radix_sync::nospec::index` after its bounds check, before it indexes
  anything: the processor may run ahead of the check and read past the end
  of the table (Spectre v1, ADR 0790). Indices the kernel computes, loop
  counters and values masked to the table's size need nothing.
- In the same way, a range of a program's memory that the kernel copies
  from or to goes through `radix_sync::nospec::range` after the check that
  it lies in the program's half, and the copy takes the range it gives
  (ADR 0803). `copy_from_user` and `copy_to_user` do; code that reaches a
  program's memory some other way must too.

  ```rust
  if slot as usize >= slots.len() {
      return Err(CapError::NoSuchSlot);
  }
  let slot = &slots[nospec::index(slot as usize, slots.len())];
  ```

## Documentation

- Every crate and module starts with a `//!` comment saying what it is for.
- Every public item has a doc comment (`missing_docs` is on).
- Non-obvious subsystems get a design document under `docs/design/` when
  they land, and decisions get an architecture decision record.
- Every command, file format, kernel command-line flag and interface gets a
  man page; see [CONTRIBUTING.md](../CONTRIBUTING.md).

## Readable code

Code is written for the next person who has to debug it, often someone
who has never seen it before and is in a hurry. They should be able to
open a file, see what it does and find where things go wrong without
asking anyone.

- A module's `//!` comment says what it does, how it fits with its
  neighbors, and where to start when it misbehaves: the log lines it
  writes, the `kdb` commands that show its state, the boot test that
  covers it.
- Comments explain why: the reason for a choice, the hardware quirk or
  specification section behind it, the bug a check prevents. They do not
  repeat what the next line says, narrate the steps of a function, or
  describe how the code came to be ("now we", "changed to", "new"). A
  comment that would be wrong after a small change belongs in the commit
  message instead.
- Names say what a thing is in the words of its domain (`free_frames`,
  `retry_after`), not in generic ones (`data`, `handler`, `manager`,
  `helper`). Abbreviations are the ones the specification or Linux uses.
- A function does one thing and fits on a screen. Deep nesting gives way
  to early returns, and long `match` arms move into named functions.
- Error messages and log lines say what failed, on which object, and what
  the person can do about it, in plain words.
- Spelling is American everywhere: `color`, `center`, `behavior`,
  `gray`, `canceled`. That holds for names in the code, comments,
  messages, settings keys, file formats and pages alike. A name another
  project owns keeps the spelling its owner gave it.
- No dead code, commented-out code, leftover debugging output or
  placeholder `TODO`s. A `TODO` names the follow-up issue or the phase that
  will do it.
- Code reads like the code around it. Match the file's existing style
  instead of adding a new pattern, and prefer the plain, obvious way to
  write something over a clever one.
- Each subsystem's handbook chapter or design document has a
  "Troubleshooting" section: the usual symptoms, what causes them and how
  to check.

## Quality gates

Dukovo aims to be best in class in how its code is written and tested, not
only in what it does. These gates make that measurable. Each one is turned
on in CI as the post-Phase-13 audit brings an area up to it; until then it
reports without failing.

- **Coverage.** Line coverage is measured on every pull request with
  `cargo llvm-cov` and may not drop. Crates under `kernel/lib/` keep at
  least 80%.
- **Mutation testing.** `cargo mutants` runs nightly on the crates where a
  missed bug costs most: capabilities, the memory manager, Btrfs and the
  network parsers. A mutant that survives is either covered by a new test
  or explained in the crate's notes.
- **`unsafe` budget.** CI counts the `unsafe` blocks in each crate. A pull
  request that adds one says why in its description, and the count may
  only grow with that reason.
- **Clippy pedantic.** `clippy::pedantic` is on in every crate. Each
  allowed lint carries a comment saying why, where it is allowed.
- **Documentation checks.** `./ob docs --check` fails when a module lacks
  its `//!` comment or a subsystem's chapter lacks its Troubleshooting
  section (see Readable code above).

## Testing

- Code that can run on the host does: parsers, data structures, policy and
  algorithms live in crates under `kernel/lib/` that compile for the host
  and carry unit tests (`./ob test unit` runs them).
- Hardware-facing code is tested by booting it in QEMU through `./ob test`.
  A boot test can check the serial log, type `kdb` commands and read the
  framebuffer; paths that only run on failure get a `selftest=` case.
- Kernel code reaches hardware only through the `radix-hal` traits, so it
  also compiles against the AArch64 and RISC-V stubs, which `./ob lint`
  checks.

## Dependencies

- Third-party crates must come from crates.io under a license `deny.toml`
  allows (Apache-2.0, MIT or compatible), and pass cargo-deny's advisory
  check.
- A new third-party dependency in a kernel crate needs an architecture
  decision record, because it becomes part of the trusted computing base.
