ob(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

ob - build, run and test Dukovo

# SYNOPSIS

*./ob* [*--verbose*] _command_ [_options_]

*./ob* *--container* _command_ [_options_]

# DESCRIPTION

*ob* is the single entry point for building Dukovo. It compiles the Radix
kernel, assembles bootable images, boots them in QEMU, runs the test suites
and builds the documentation. It needs no root access.

*./ob* at the top of the repository is a small shell script. It builds the
real tool from _tools/xtask_ with the Rust toolchain pinned in
_rust-toolchain.toml_ and runs it, so the first command takes a little
longer. Settings come from _dukovo.toml_ (see *dukovo.toml*(5)); command
options override them.

Build output goes to _out/_ and Cargo's intermediate files to _target/_
(the kernel's to _target/kernel/_, the user programs' to
_target/userspace/_).

# GLOBAL OPTIONS

*-v*, *--verbose*
	Print every external command (cargo, grub-mkimage, xorriso,
	qemu-system-x86_64) before running it.

*--container*
	Run the command inside the pinned build container rather than on the
	host. The wrapper uses Podman, or Docker if Podman is not installed, and
	builds the container image from _tools/container/Containerfile_ on first
	use. Build output still lands in the repository. This is how to build on
	macOS, Windows, or a Linux distribution *ob doctor* does not know.

*-h*, *--help*
	Show the list of commands. After a command name, show that command's
	help.

*-V*, *--version*
	Print the Dukovo version.

# COMMANDS

*setup*
	Install the Rust toolchain pinned in _rust-toolchain.toml_ with
	*rustup*(1), including rustfmt, Clippy, the Rust sources (the kernel
	compiles its own copy of the *core* library) and the
	aarch64-unknown-none target (*lint* checks the AArch64 stubs of the
	hardware abstraction layer against it), then run *doctor* and
	*crates*, so that editors' Rust tools find the crates the kernel
	patches. Run it once after cloning and again whenever the pinned
	toolchain changes. On Dukovo itself the toolchain is a bundle of the
	catalog, which *setup* does not install: it runs *doctor* and
	*crates*.

*doctor*
	Check every host tool the build needs: rustup, the pinned toolchain
	with its sources and AArch64 target, QEMU, OVMF, the tools that build
	GRUB (Bison, flex and gawk, with Clang and LLD), musl's *musl-gcc* (for the Linux programs the
	*linux-programs* boot test runs), xorriso, mtools, dosfstools, exfatprogs, gdisk, fdisk, The
	Sleuth Kit, btrfs-progs, e2fsprogs, the tools that build
	the ports (Clang 20 or later with compiler-rt's builtins, LLD, LLVM's
	tools, Meson 1.3 or later, Ninja, git, curl and patch,
	the last two of which the kernel's patched crates need too), the
	libraries that Python's port builds a Python for the host with (zlib,
	OpenSSL, libffi, bzip2 and liblzma, with their headers), scdoc,
	mandoc and mdBook. For anything missing, print the exact install
	command for Debian, Ubuntu, Fedora or Arch Linux. Also report whether KVM is usable (without it QEMU still works,
	only slower), whether GDB is installed for *run --gdb*, and whether
	dash, bash, *unshare*, *prlimit* and *setpriv* are there for *test
	corpus*, and *qemu-system-riscv64* for *test riscv*. Exits with
	status 1 when a required tool is missing.

	On Dukovo itself (ADR 1445), print the *bundle install* command of
	each bundle of the catalog that is missing, and list beside them the
	programs that only tests use and Dukovo has not.

*build* [*--debug* | *--release*]
	Build the Radix kernel for its own target,
	_kernel/targets/x86_64-radix-kernel.json_, write the kernel's symbol
	table into its *.ksyms* section (see *radix-debug*(7)), and install it
	as _out/sysroot/boot/radix_. Then write the C headers of the system
	call interface, which *ridlc* generates from _abi/\*.ridl_, into
	_out/sysroot/system/include/radix/_ (see *radix-ipc*(7)), build those
	of the ports that the image needs and that changed (see *ports*), the C
	test programs of
	_userspace/posix/_ and the programs on Rust's standard library in
	_userspace/programs/_, and build the native user programs in
	_userspace/_ for _userspace/targets/x86_64-radix-user.json_. Their
	test image goes to _out/sysroot/boot/usertests_, which every image
	loads as a boot module, and Spark, the programs it starts and the
	files the ports put there go into the boot archive,
	_out/sysroot/boot/bootfs_ (see *spark*(8)). Dukovo's own manual
	pages from _docs/man/_ go there too, but not this one or
	*dukovo.toml*(5), and *makewhatis*(8) indexes every page. The build
	fails if a program in _/system/commands_ has no page; from each program's
	page it writes the program's completion file for *nukesh*(1) into
	_/system/resources/nukesh/completions/_. It also fails, naming each
	program, if one in the image has neither Dukovo's ELF note nor
	Dukovo's dynamic linker as its interpreter, since the kernel would run
	it as a Linux program (see *radix-posix*(7)).

	*--debug*
		Build without optimisation.

	*--release*
		Build with optimisation. This is the default unless
		*build.profile* in _dukovo.toml_ says otherwise.

*build-cache* *record* | *adopt*
	CI's cache of the kernel and program builds (ADR 0928). Main's
	first boot shard builds the system from nothing and saves
	_target/kernel/_, _target/userspace/_, _target/programs/_ and
	_kernel/patched/_ and _userspace/programs/patched/_; the jobs of a pull request that build the system
	restore the newest such build and take it up, so that Cargo builds
	again only what the pull request changed. Cargo judges a crate by
	the times of its files, and a checkout makes every file new.

	*record*
		Write down in _target/build-cache.toml_ the commit the build
		in _target/_ is of, and when it was recorded. Refuses a work
		tree whose tracked files differ from that commit, and shows
		how they differ.

	*adopt*
		Take up the build that CI restored: fetch its commit from
		_origin_ if this clone lacks it, give every tracked file that is
		unchanged since then, every folder whose tracked entries are
		unchanged, and the pinned toolchain's rust-src, a time before
		any build, and check that what changed is newer than the build.
		If it fails, the build must not be used; CI then builds from
		nothing.

*ports* [*--rebuild* _name_]... [*--no-python-apps*] [*--compilers*]++
*ports* [*--rebuild* _name_]... (*--image* | *--part* _number_/_count_)
	Build the ports in _ports/_, software from elsewhere built for Radix,
	each after the ports it needs: the C library (mlibc) and the
	C++ headers it is built with, Rust's standard library, the C.UTF-8
	locale, the crates.io crates patched for Radix, uutils' core
	utilities and findutils, ncurses, zlib, less, mandoc, GNU grep, sed,
	diffutils and patch, awk and bc, gzip, bzip2, xz, zstd and lz4,
	libarchive, Zip, file and jq, and Lua, mlibc's own tests and
	libc-test, which the *posix* boot test runs. A port is built again only when something that went into
	its last build changed: its directory, the toolchain (and the pinned
	Rust toolchain, for Rust's standard library) or a port it needs.
	Before it is, the files its last build wrote into the sysroot are
	removed, with the folders that leaves empty, unless another port's
	build wrote them too: *ob* lists them in _out/ports/NAME.files_,
	beside the port's stamp. A build that fails is listed too. The files
	of a port that _ports/_ no longer has, as one that only another branch
	has, are removed the same way; when there were any, so is its stamp,
	and the port is built again if it comes back (ADR 0924). Of a build
	that no list names, as one an older *ob* made, *ob* cannot tell the
	files, so it stops before building until *ob clean* has removed them.
	After Rust's standard library is built, its *libc* crate is checked
	against the C library (see *PORTS*). *build* runs this first,
	without the ports of Python applications.
	The ports of the catalog's bundles, ripgrep and bat, go into no
	image: each is packed into a signed _out/bundles/ID-VERSION.dkv_
	(see *PORTS*, ADR 0370), once ld.so would find every library that
	each program and shared library for x86-64 in it needs, but those in
	the folders its recipe names as *test-data*, in a folder of the
	file's run path that starts with _$ORIGIN_ or among the shared
	libraries the image carries in _/system/libraries_; a bundle that
	lacks one, or whose run path names a folder outside it, is refused,
	with the file and the library (ADR 0900).

	A port whose recipe has *[python]* is the bundle of a Python
	application, built on the wheels of *wheels*, which are built on
	the other ports (see *PYTHON PACKAGES*, ADR 0936): *ports* builds
	the other ports, then the wheels, each only when what it is built
	from changed, then these (ADR 1141). *ports* and *catalog sign* are
	the only commands that build these ports: *build*, *test*, *image*,
	*lab* and the others that build the ports on their way leave them
	out, and a boot test that installs one takes the bundle *ports*
	packed last.

	*--rebuild* _name_
		Build this port even if nothing changed; repeat the option for
		more.

	*--no-python-apps*
		Leave out the ports of Python applications, and every port that
		needs one: nothing of theirs is fetched, built, packed or
		removed. CI's Ports job builds the ports so, and its wheels job
		builds the rest after the wheels.

	*--compilers*
		Take the compilers that run on Dukovo too: the ports whose recipe
		says _compiler = true_, and every port that needs one. They take
		hours to build, so that every other build of the ports leaves
		them out, as it says for each.

	*--image*
		Build only the ports that an image needs, as *build* does.

	*--part* _number_/_count_
		Build the ports that an image needs, and one part of the
		others, but those of Python applications and the compilers:
		part _number_ of _count_ that take about as long as each
		other. No part needs a port of another. When every port has to
		be built, CI's Ports job builds each part on a machine of its
		own (ADR 1450).

*ports outdated* [*--tsv*]
	Ask each port's git repository for its tags and list, for each port,
	whether its upstream has released a newer version of the same series
	than the release the recipe pins; snapshots and development versions
	do not count, and for a port with a *series*, nor does a release
	outside it. A port pinned to a tag of git is asked in its own
	repository. A port pinned by a release archive is asked in the
	repository, and by the tag, that its *[upstream]* table names (see
	*PORTS*). A port whose *[upstream]* says *none*, a port pinned to a
	commit with no tag and the toolchain's ports are not checked.
	With *--tsv*, only the ports with a newer release, one line each:
	name, pinned tag and newer tag, separated by tabs. CI runs it each
	Monday and opens an issue for each (ADR 0370).

*ports audit*
	Check the _Cargo.lock_ of each bundle's port in Rust, at its pinned
	commit with its patches, against the RustSec advisory database with
	*cargo-audit*, which must be installed (with *cargo install
	cargo-audit --locked*). A vulnerability fails it; crates that are only
	unmaintained or unsound are shown. CI runs it each day.

*ports stamps* [*--no-python-apps*] [*--compilers*]
	Print each port's name and the stamp a build of it would have, a
	port a line, without fetching or building anything. A stamp counts
	what *ports* compares to decide whether to build a port again: its
	directory, the toolchain, the system call headers and the stamps of
	the ports it needs. CI names its cache of the built ports by them
	(ADR 0920). Only those of the ports that *ports* builds with the
	same options are printed.

*crates*
	Fetch each crate from crates.io that _kernel/patches/crates.toml_
	or _userspace/programs/patches/crates.toml_ lists, check the SHA-256
	of its _.crate_ file, apply its patch from the list's folder and put
	it in _kernel/patched/_ or _userspace/programs/patched/_, where the
	workspace's _Cargo.toml_ takes it from in place of crates.io's:
	smoltcp for the kernel, patched so that a closed socket's memory
	comes back, and the renderer's vello crates for the programs (ADR
	0182). A crate already there from the same file and patch is left as
	it is, and one the list no longer has is removed. Every *ob* command
	that runs Cargo on a workspace does this first; run it before Cargo
	commands of your own, such as cargo-deny's, which CI runs after it.

*sdk* [*--machine*] [*--index* *--keys* _folder_ [*--serial* _n_] [*--first*|*--renew*]] [*--local* _folder_]
	Make the packages of the SDK of this tree, which *dukovo*(1) builds
	apps with where there is no source tree (*dukovo-sdk*(7)), in
	_out/sdk/_<number>: _rust_ and _dev_, each with a _licenses_ folder
	and each packed into a _.tar.zst_ file beside it. The same files pack
	to the same bytes. _dev_ has the pages of *docs developer* for this
	version alone, with pictures of one pixel for a point, and the command
	fails when it is more than 60 MB packed.

	*--machine* makes the third package, _machine_, alone: _disk.qcow2_,
	the disk of the test machine that *dukovo machine* starts. It is an
	installed system of this tree, 16 GiB and thin, with an administrator
	*developer* who is signed in at the screen with no password, a window
	server that takes test input, and nothing of what a developer's
	machine does without; the command prints how large it is, and fails
	when it is more than 450 MiB packed. Its version ends in *-dev*, and
	neither *dukovo-install*(8) nor *sysupdate*(8) takes it for a release
	(ADR 1243). It needs *qemu-img*. Whoever reaches such a system is in
	it: never use it as a release.

	*--index* signs the index of what is packed, and of the builds of
	*dukovo* and of its windows' programs in _out/sdk/programs/_, named as
	_dukovo-preview-linux-x86_64_ is, into _out/sdk/repository/_, a folder
	for each release of _dukovo-os/sdk_. The keys are in _folder_:
	_root.json_, which a person signed, and _ROLE.key_ for each role whose
	secret half is a file; *--serial* adds the release key of that YubiKey.
	What the folder's index lists already stays listed, so the index that
	is out has to be there; *--first* begins one that lists nothing yet. A
	program that is listed is never replaced by another one of its version,
	and each *dukovo* has to trust a root that is among the keys.

	*--renew* signs the index that is out for another month, with nothing
	packed. Whoever signs the releases does this every three weeks: once
	an index is older than a month, no *dukovo* fetches from it.

	*--local* makes such a repository in _folder_ of what is packed,
	signed with keys made for it, for trying things, and prints the
	variables that have *dukovo* take it. It makes the _rust_ and _dev_
	packages first only when there are none.

*sdk* *--action* _folder_
	Lay the GitHub Action _dukovo-os/setup-dukovo_ out in _folder_, from
	_userspace/programs/sdk/setup-dukovo_. A job that uses it runs the
	builds of *dukovo* that are in _out/sdk/programs/_ now, and no other:
	their SHA-256 are in its file _programs_.

*app* _folder_ [*--no-open*] [*--released*]
	Build the app in _folder_, one *dukui new* wrote (a Cargo package
	and a _bundle.toml_ with the app's ID, name and an icon of the
	system's set), for Dukovo, against the toolchain *ports* builds. The
	app keeps its own _Cargo.lock_, and its build goes to
	_target/apps/_. An app without a lock gets that of the programs' host
	builds, as *dukui new* gives it. The build takes, of the crates the
	tree and the ports patch, those the lock reaches; a crate that the
	lock has at another version than the patch is moved to the patch's
	with *cargo update*, and *ob* says so in a line. The build works on a
	copy of the lock beside what it builds, so that *cargo test* in the
	app's folder finds every crate where it was. Its bundle, with the manifest *ob* writes from
	_bundle.toml_, the program, the icon and the _i18n_ folder, is signed
	with the build's key (see *PORTS*) and packed into _out/apps/_; the
	command prints the file. Without *--no-open* it then boots an
	installed system as *run --installed* does, with a graphics card, a
	tablet and a second disk that holds the bundle and a script, since a
	live system mounts no disk but its own and has no room to install a
	bundle. It first prints what to do in QEMU's window (the serial line
	has no desktop): sign in, which on a new image first makes an
	account, and type _desktop sh /volumes/\*/dukui-run.sh_. What the
	system writes is gone when QEMU ends. *dukui run* runs this command,
	so that an app is built as the tree builds its own programs.

	_bundle.toml_ has the app's *id*, *name* and *icon*, and any other
	key of *bundle.toml*(5), such as the table *[actions]* with the app's
	*description* for the card that grants it, its *kinds* and the
	programs of it that are AI clients, *client*. The rest of the
	manifest's *actions* is made from
	the app's _commands_ folder and its _skills_ folder, which goes into
	the bundle. Each rule of *dukui-commands*(5) that the app breaks is a
	line on standard error, and an *error* stops the build.

	*--released*
		Keep the commands folder in _commands/.released_, with the app's
		version, once the bundle is packed: what later versions are
		compared with. Run it when the app is released, and commit the
		folder.

*wheels* [_project_]... | *--list* | *check* _file.whl_
	Build the Python packages of _wheels/_ as wheels for Dukovo, from their
	sources, and check them (see *WHEELS*, ADR 0915). Without a project,
	every recipe is built, for each line of Python it names; with
	projects, those. A wheel whose inputs did not change is not built
	again. Run *ports* first: the wheels are built with the python ports'
	own host Pythons, their target data and the toolchain.

	*--list*
		List the recipes, each version of each, and the lines of Python they
		are built for.

	*check* _file.whl_
		Check a wheel that exists against the platform's policy: the
		libraries and symbols of each compiled file, its run path, its
		stack and segments, the wheel's tag and its _RECORD_.

*image* [*--iso* | *--installed* | *--cloud* | *--lab* [*--lab-key* _file_] [*--lab-password* _file_]] [*--cmdline* _flags_] [*--microcode* _path_] [*--disk-check* _serial_] [*--debug* | *--release*]
	Build the kernel, then the install stick's image
	_out/dukovo-VERSION-x86_64.img_, which starts under UEFI and under
	legacy BIOS into the live system, and carries the signed release of
	the system that the installer installs (ADR 0308). Write it to a USB
	stick as shown in *EXAMPLES*. With *--iso*, the image is
	_out/dukovo-VERSION-x86_64.iso_ instead, for optical media, which
	El Torito starts under either firmware, and which carries the same
	release in its _release_ directory, on a disc labelled
	*DUKOVO_LIVE* (ADR 0433). *dukovo-boot*(7) lists what the image
	contains. The programs that test the system are not among it, and
	_/system/tests_ is empty (ADR 1361), but with *--lab* and
	*--disk-check*; *run* and *test boot* have them.

	Both start Dukovo's boot manager under UEFI, which *ob* builds from
	_boot/_ (ADR 0960), and GRUB 2.12 under a BIOS, which *ob* builds
	from the GNU project's tarball the first time, checked against its pinned SHA-256, into
	_.cache/grub_, with Clang, LLD, flex, gawk and Bison (some two minutes;
	ADR 1446).
	The disk image is a GPT that Dukovo's own code makes: a BIOS boot
	partition holding GRUB's _core.img_, the EFI system partition,
	FAT32, which the kernel's FAT crate fills with the boot manager, the
	startup image and GRUB's files, and DUKOVO_LIVE, the
	third: Btrfs made and filled by the kernel's Btrfs crate, as
	*mkfs-btrfs*(8) makes one, whose read-only subvolume _release_ holds
	the release, signed with this machine's keys, which *ob* makes in
	_.cache/release-keys_ the first time (*system-release*(8)); the
	project's stick and ISO of a release are made by *release images*,
	and trust the project's release root instead. The boot
	menu starts the live system, which Spark runs from memory without
	taking any disk's root (*spark*(8)), or boots the machine's first
	disk.

	Every image carries a license manifest. *ob* lists each component
	that goes into it: the crates linked into the kernel (from *cargo
	tree*), the standard library crates built from the Rust sources, GRUB,
	and the microcode if any. It checks each component's SPDX license
	against the allow-list of its area, and fails if a component declares
	no license or one outside that list. Kernel crates follow
	_kernel/deny.toml_, which allows permissive licenses only; GRUB, a
	separate program, may be GPL-3.0-or-later. It then writes an SPDX 2.3
	document, the text of every license it names, and each component's
	own notice files to _/system/resources/licenses/_ in the image, and a copy
	of the document next to the image.

	*--iso*
		Make an ISO, _out/dukovo-VERSION-x86_64.iso_, instead, for
		virtual machines and optical media, with *xorriso*(1). It runs
		the same live system, and carries the signed release in its
		_release_ directory, on a disc labelled DUKOVO_LIVE, which the
		live system mounts read-only and the installer installs from (ADR
		0433). Burnt to a DVD, it installs Dukovo as the stick does.

	*--installed*
		Make the disk of an installed system,
		_out/dukovo-VERSION-x86_64-installed.img_, instead: the same three
		partitions, but the boot manager starts the kernel and the startup
		archive, Spark alone, from slot A's folder on the EFI system
		partition, _EFI/Dukovo/a_ (ADR 0962), and GRUB under a BIOS from
		the system slot, _@system.a/startup_, which it finds by the
		root's Btrfs UUID; the system runs from the disk, not from memory
		(ADR 0307). See *Installed systems* in *dukovo-boot*(7).

	*--cloud*
		Make a cloud machine's disk,
		_out/dukovo-VERSION-x86_64-cloud.img_, instead: an installed
		system's disk as *--installed* makes it, with *cloud-setup*(8) and
		*sshd*(8) turned on by override files, so that it sets itself up
		at its first boot from a config disk labelled *cidata* or from its
		cloud's metadata service, as *cloud-config*(5) says (ADR 0328). The
		raw image is AWS's; the host's *qemu-img*, which the image never
		carries, writes it beside as _.qcow2_ (compressed: KVM, Proxmox,
		OpenStack, DigitalOcean), _.vmdk_ (VMware, VirtualBox), _.vhdx_
		(Hyper-V) and a fixed _.vhd_ (Azure). The root grows over the
		cloud's larger disk at boot.

		It also writes the folder _out/secure-boot/_, the keys a cloud
		needs to start the image with Secure Boot on, made from the
		system the image was made from. For Google Cloud: _pk.der_ (Dukovo's
		certificate, as the platform key), _kek-dukovo.der_,
		_kek-microsoft-2011.der_ and _kek-microsoft-2023.der_ (the key
		exchange keys: Microsoft's two let its signed updates of db and
		dbx apply), _db-dukovo.der_ (the signature database),
		_dbx.bin_ (Microsoft's revocation list as signature lists, for the
		forbidden database) and _gcloud.txt_ (the *gcloud compute images
		create* command that names them). For AWS: _pk.esl_, _kek.esl_ and
		_db.esl_ (the same keys as signature lists) and _aws.txt_ (the
		*uefivars.py* command of AWS's python-uefivars that makes the blob
		the *--uefi-data* option of *aws ec2 register-image* takes, from
		those files and _dbx.bin_, and that command). Nothing is
		uploaded. A system that carries no certificate of Dukovo's (a
		release before its key ceremony) gets no folder, and *ob* says so.

	*--lab*
		Make the Dukovo Lab's test image,
		_out/dukovo-VERSION-x86_64-lab.img_, instead: an installed
		system's disk as *--installed* makes it, with four things beside
		the system's slot, which stays a release's: an administrator's
		account *lab*, which signs in over SSH with the lab's key and
		whose password, the lab's own, lets tests run commands as root
		through *elevate*(8); sshd turned on by an override file; a
		sign-in banner that says the image is a test image (ADRs 0401 and
		0408); and _/system/settings/netlog_ naming the lab computer,
		_10.77.0.1_, as the target of *netlog*(8), so that a real lab
		machine with no serial port sends its log to the lab. Its
		systools is built with the *lab* feature, which gives the web
		console the route the lab's tests run an elevated command by,
		_POST /api/1/test/elevate_, and the long action *lab.long*
		that its task tests run (ADRs 0514 and 0516); no other image,
		the boot tests' images included, has either. *lab run* tests it.
		Never give it to anyone as a release.

	*--lab-key* _file_
		The lab's public key, one *ssh-ed25519* line, instead of
		_~/.config/dukovo-lab/lab_ed25519.pub_, which *dukovo-lab key*
		makes. The private key never goes into the image.

	*--lab-password* _file_
		The lab account's password, the file's first line, instead of
		_~/.config/dukovo-lab/lab_password_, which *dukovo-lab key* makes
		too. Only its hash goes into the image. Without either, the
		account's password is one no one knows, and tests that run as
		root refuse.

	*--cmdline* _flags_
		Kernel command-line flags instead of *boot.cmdline*, such as
		*"kdb loglevel=debug"*. *dukovo-boot*(7) lists the flags.

	*--microcode* _path_
		Add the Intel updates and AMD containers in _path_, a file or a
		directory such as _/lib/firmware/intel-ucode_ or
		_/lib/firmware/amd-ucode_, or one that holds both, instead of
		those named by *image.microcode*. Every update and container is
		checked, and the command fails if _path_ holds none. See *MICROCODE* in *dukovo-boot*(7).

	*--disk-check* _serial_
		Add a second boot menu entry, *Dukovo disk check: erases the disk
		with serial* _serial_, which runs the disk check of a real
		machine on the disk with that serial number and on no other
		(ADR 0122), after the kernel's benchmarks (*selftest=bench
		init-after-selftest*) and then the POSIX benchmarks, whose
		numbers its report keeps, with Spark mounting no disk (ADR
		0124). Put Linux's side of the
		check in the image's _crosscheck_ directory: the program built
		for Linux, linked against the C library of the live system it
		runs on, *linux-bench* and the POSIX benchmarks built for Linux
		as static programs, and _run.sh_, which runs them there and
		saves both systems' numbers for *bench --from*. Everything on the
		disk is lost. The handbook's Supported hardware chapter gives the
		steps. The kernel command line may not have a *--* part, or a
		*selftest* flag, with it.

*run* [*--uefi* | *--bios*] [*--media* _kind_] [*--installed*] [*--headless*] [*--gdb*] [*--no-net*] [*--cmdline* _flags_] [*--microcode* _path_] [*--debug* | *--release*] [*--* _qemu-args_...]
	Build the image and boot it in QEMU on a q35 machine with
	*run.memory* of memory and *run.cpus* CPUs. The guest's serial port is
	this terminal; press *Ctrl-A* then *X* to quit QEMU, or *Ctrl-A* then
	*C* for the QEMU monitor. A QEMU window shows the screen unless there
	is no display. KVM is used when _/dev/kvm_ is usable. When the guest
	restarts, as after a panic, it boots the image again and shows the
	crash log of the previous boot. The image file itself is never
	modified.

	*--uefi*
		Boot through OVMF. This is the default unless *run.firmware* says
		otherwise.

	*--bios*
		Boot through SeaBIOS, as a legacy BIOS machine.

	*--media* _kind_
		Attach the image as *usb* (a USB stick on an xHCI controller, the
		default), *cdrom* (a SATA CD-ROM, which holds the ISO that
		*image --iso* makes), *ide-cdrom* (the same ISO in a CD-ROM on an
		IDE controller's secondary channel, as an older PC has it),
		*disk* (a SATA hard disk) or *usb-iso* (the ISO written to a
		USB stick, as people write a Linux ISO).

	*--installed*
		Boot the disk of an installed system that *image --installed*
		makes, as a SATA hard disk unless *--media* says otherwise.

	*--headless*
		Do not open a QEMU window. This is automatic when neither
		*DISPLAY* nor *WAYLAND_DISPLAY* is set.

	*--gdb*
		Start QEMU paused, with its GDB stub on localhost port 1234, and
		write the GDB script _out/qemu/radix.gdb_, which loads the
		kernel's symbols, connects and stops at the kernel's first Rust
		function. Run *gdb -x out/qemu/radix.gdb* in another terminal.
		The kernel is booted with *nokaslr* added to its flags, so it
		runs at the addresses GDB's symbols name. See *radix-debug*(7).

	*--no-net*
		Give the guest no network card. By default it gets a virtio
		network card on QEMU's user network, which hands out an address
		by DHCP and reaches the outside through the host; the guest's SSH
		port 22 is forwarded to localhost port 2222. Network arguments of
		your own after *--* (*-nic*, *-netdev* or *-net*) replace that
		card.

	*--cmdline* _flags_, *--microcode* _path_
		As for *image*.

	*--* _qemu-args_
		Pass everything after *--* to *qemu-system-x86_64*(1) unchanged,
		for example *-- -d int* to log interrupts.

*test* [*unit* | *boot* | *kani* | *tla* | *tuf* | *corpus* | *riscv* | *lab-writer* | *go-suite* | *linux-suite*] [*--case* _name_]... [*--affected* _commit_ [*--plan*]] [*--shard* _part_/_parts_] [*--timeout* _seconds_] [*--retry*] [*--image-only*] [*--debug* | *--release*] | *--list* | *replay* [*--case* _name_] [*--points* *all*|_n_] [*--part* _k_/_m_] [*--seed* _n_] [*--log* _path_ [*--point* _n_]] [*--timeout* _seconds_] | *fuzz* [*--target* _name_] [*--seconds* _n_] | *matrix* *--list* [*--full*]
	Run the unit tests of the build tool and the kernel libraries on this
	machine, then the boot tests: build a test image and boot it in QEMU
	once per case below. Each case follows the serial console, types
	*kdb* commands where it needs to, and reads the framebuffer console's
	text from QEMU screenshots by matching the kernel's own font. A case
	passes when every expected line appears in order and QEMU exits as
	expected, usually through the *qemu-exit* flag (see
	*dukovo-boot*(7)). Serial logs and screenshots go to _out/test/_; a
	case that fails while its machine runs leaves what the screen showed
	then in _out/test/NAME-failed.ppm_.
	Give *unit* or *boot* to run only that part. Without KVM the boot
	tests take a few minutes. *boot --case* _name_ *--image-only* boots
	nothing: it writes each case's image, its command line in place, to
	_out/test/name.img_, for a machine to boot by itself, as CI's
	Windows job boots *smbd*'s.

	The Btrfs tests make their filesystems with *mkfs.btrfs*. When the
	system's lacks *--subvol*, *--compress* or *--inode-flags*, as Ubuntu
	24.04's btrfs-progs 6.6 does, *test* fetches Ubuntu 26.04's
	btrfs-progs package (6.17.1), checks its SHA-256, and unpacks it into
	_.cache/btrfs-progs/_ with *dpkg-deb*(1), without installing it.

	On Dukovo itself *unit* builds the ports the image needs first, and the
	tests as the image's programs are built. It leaves out those that need
	another system, and names them: the tests of the filesystems, for which
	Linux's programs make and check disks, and of DukUI's windows of the
	developer's own desktop.

	*kani* checks the Kani proof harnesses of the kernel's memory manager,
	capability core, scheduling policy and IPC arithmetic instead (see
	*Verification* in _docs/design/memory.md_,
	_docs/design/capabilities.md_, _docs/design/scheduler.md_ and
	_docs/design/ipc.md_), and of the storage libraries' bounds: block
	requests and partitions, paths, and FAT's table entries and long
	names; and of the slot state of _userspace/programs/slots_ (ADR
	0536), which it builds as a host build of the programs' workspace in
	_target/kani-programs_. Each takes
	from seconds to several minutes, so plain *ob test* leaves them out,
	and CI runs them in a job of their own. It needs the Kani release
	that *ob doctor* names, installed with *cargo install --locked
	kani-verifier --version* _version_ and then *cargo kani setup*.

	*tla* checks the TLA+ models with the TLC model checker instead: the
	capability store's derivation tree, retyping and revocation, in
	_kernel/cap/tla/_, twice for the safety properties (once with more
	capabilities, once with memory nested deeper) and once, on a smaller
	model, for liveness; how the scheduler blocks, wakes and switches
	threads between CPUs, once for safety and once for liveness, and how
	an idle CPU is woken, in _kernel/sched/tla/_; how endpoints hand
	messages, calls and replies between threads, in _kernel/ipc/tla/_,
	once for each; how the ends of a shared-memory channel wake each
	other, in _userspace/libradix/tla/_; how a FAT volume's clusters
	change hands while their data waits to be written back, in
	_kernel/fs/fat/tla/_; and how futex waits (twice: wakers that wake
	one each, and one that wakes several in batches), *poll*, the timer
	thread and file locks wait without losing a wake-up, in
	_kernel/radix/tla/_. That takes about twelve minutes on 4 CPUs, so
	plain *ob test* leaves it out too, and CI runs it in a job of its
	own. TLC needs Java 11 or later (the *default-jre-headless* package on
	Debian, Ubuntu and Linux Mint). The first run downloads the pinned
	release of the TLA+ tools from GitHub into _.cache/tla/_ and checks
	its SHA-256; TLC's working files go to _out/tla/_.

	*tuf* runs the TUF conformance suite instead (ADR 0380): it builds
	the TUF client's conformance CLI, *tuf-conformance*, for the host and
	runs tuf-conformance's tests against it, which serve repositories
	over HTTP and check what the client trusts, fetches and refuses. The
	tests the client is expected to fail, with why, are in
	_userspace/programs/tuf/tuf-conformance.xfails_. The first run
	fetches the suite at its pinned commit into _.cache/tuf-conformance/_
	and installs the Python packages it pins in a virtual environment
	there. It needs Python 3.10 or later with venv, git and faketime (the
	*python3-venv* and *faketime* packages on Debian, Ubuntu and Linux
	Mint). It takes seconds; CI runs it in a job of its own.

	*corpus* runs the shell corpus instead (ADR 0103): the sources that
	_userspace/programs/nukesh/tests/corpus.toml_ lists, each a git
	repository pinned by its commit and fetched into
	_target/ports/sources/_ once. smoosh's tests of the POSIX shell must
	give what their files expect under Nukesh as *sh*; every other
	source's tests and scripts must give the same exit status and
	standard output under Nukesh as under dash or bash, whichever the
	source is written for. A test listed in its source's *known* table,
	with the reason, may differ; one that no longer does is reported, so
	that its entry goes. *--case* _name_ runs only that source. The corpus
	runs in a sandbox: new user, mount, PID and network namespaces, the
	system read-only, the corpus copied into a tmpfs on _/tmp_, and each
	test as *nobody* in a PID namespace of its own. It needs dash, bash,
	*unshare*(1), *prlimit*(1) and *setpriv*(1), a C compiler, and, as a
	user other than root, user namespaces, which Ubuntu 23.10 and later
	allow only after *sudo sysctl
	kernel.apparmor_restrict_unprivileged_userns=0*. Plain *ob test*
	leaves it out, and CI runs it in a job of its own; it takes about
	seven minutes.

	*riscv* builds the RISC-V smoke boot instead (ADR 0270),
	_kernel/arch/riscv64_'s *radix-riscv64-smoke* for
	*riscv64gc-unknown-none-elf*, and boots it on QEMU's *virt* machine
	under the OpenSBI QEMU ships, without KVM. It passes when the boot
	prints its banner, turns Sv39 paging on, takes an SBI timer interrupt
	and powers off through SBI, in that order, within a minute; its
	output goes to _out/test/riscv-smoke.log_. It takes seconds and needs
	*qemu-system-riscv64* (the *qemu-system-misc* package on Debian,
	Ubuntu and Linux Mint). Plain *ob test* leaves it out, and CI runs it
	after *lint* on every push.

	*go-suite* runs Go's own tests of its standard library on Dukovo,
	with the *go* command of the Go bundle (_dev.go.go_), instead. It is a
	run of its own, as *soak* is, and not one of the boot tests: its
	machine is larger than theirs, and CI runs it only for changes to Go.
	It takes about 10 minutes with KVM. Before the boot *ob* asks the
	toolchain's *go* for the packages of *std* that have tests and writes
	them, the skips of _userspace/go/skips.txt_ for them, and the script
	to the disk of the bundle. The machine has 4 CPUs, 6 GiB of memory
	and a root grown to 12 GiB. alice installs the bundle and runs
	*go test -short -timeout 15m* of the packages that have no skip in
	one call, and of each package that has skips in a call of its own
	with *-skip*, as a pattern applies to every package of a call. The
	run passes when no package failed; a package that *go test* does not
	say *ok* for failed. The script's log is saved as
	_out/test/go-suite.log_, which CI keeps as an artifact
	(_.github/workflows/go-suite.yml_). Plain *ob test* leaves it out.
	*--timeout* _seconds_ is how long the whole machine may run; without
	it, 1 hour and 17 minutes. A line of _skips.txt_ whose package is
	written *suite:*_path_ is a skip that only this run reads.

	*linux-suite* runs LTP's system call tests and the seccomp
	differential on this machine's Linux and in Dukovo's Linux view, and
	judges Dukovo by Linux (ADR 0628). *ob* fetches LTP at its release
	20260930, builds _testcases/kernel/syscalls_ with this machine's C
	compiler and glibc, and refuses a program that loads a library the
	Linux base lacks. It runs every case of LTP's _runtest/syscalls_ here
	with *suite-run* (_userspace/linux/suite-run.c_), one at a time, each in
	a process group of its own and ended after 3 minutes, as the user
	who runs *ob*, which must not be root: about 8 minutes; after three
	cases in a row that run out of time, *suite-run* runs no more. The cases that
	pass, but for those that _tools/xtask/src/test/linux-suite-skips.txt_
	names, then run on Dukovo, in a machine with 4 CPUs, 4 GiB of memory
	and a root grown to 2 GiB: alice installs the Linux base and runs
	*suite-run* and *seccomp-diff* (_userspace/posix/linux/seccomp-diff.c_,
	2,000 seeded filters) under *linux run*. Each case must pass on Dukovo
	too, and *seccomp-diff* must print Linux's lines; a case that does not
	pass on Linux is listed and not judged. The report, with the counts,
	the times and each case that failed with the lines of its log that
	say why, is _out/test/linux-suite.txt_; the logs of the cases that
	failed on Dukovo are _out/test/linux-suite-failed.log_, and the
	machine's threads, with what each waited for, every five minutes of
	the run, _out/test/linux-suite-threads.txt_. A skip is a case's name, or a
	pattern with *\**, and a reason that quotes, in double quotes, words
	of its row of _docs/deferred.md_; *ob* refuses a skip whose row is not
	there or that names no case. *--timeout* _seconds_ is how long the
	machine may run; without it, 1 hour and 45 minutes. CI runs it for
	changes to the Linux layer (_.github/workflows/linux-suite.yml_).
	Plain *ob test* leaves it out. LTP is GPL-2.0 and is never put in an
	image or a bundle.

	The *containers-validation* boot test makes its disk from what *ob*
	fetches and builds on this machine: runtime-tools at its v0.9.0
	commit, whose _validation/_ tests and *runtimetest* the go port's
	toolchain builds as static Linux programs (with no cgo, in a build folder of their own
	in _target/containers-validation_), and busybox's 1.38.0 and
	alpine's 3.24.4 images, each as an OCI image layout that *ob* writes
	around the layer it fetches from Docker Hub by its pinned digest and
	size, as it fetches a port's image (_tools/xtask/src/test/containers-fixtures.toml_).
	_tools/xtask/src/test/containers-validation.txt_ lists the tests that
	run, which must pass, and those that wait, each with its reason;
	*ob* refuses to build the disk when the list leaves out a test of
	runtime-tools or names one it does not have. The images are test
	fixtures on that disk only, never in an image or a bundle.

	*lab-writer* checks the lab's net boot of real machines end to end
	(ADR 0429), in QEMU with OVMF: QEMU's own DHCP and TFTP, on a network
	laid out as the lab's, serve the network GRUB, which reads a boot
	script as *dukovo-lab* writes one and loads the disk writer over HTTP
	from a pretend lab on this PC. The writer must find its disk by serial
	number among two, write the test image to it alone, zero the disk's
	last mebibyte, and then restart when the lab takes its hash and power
	off when the lab refuses it. It builds the writer's kit and the
	network GRUB as *lab* does, and its logs go to
	_out/lab-writer-check_. Plain *ob test* leaves it out, and CI runs it
	in the job that holds the Linux of *bench*.

	*replay* checks that a power cut at any point of an update leaves the
	old system or the new one (ADR 0536). It records the boot test
	*update-power-replay*, or with *--case* *update-power-replay-bios*,
	which stages the test update, restarts into it and lets it prove
	itself, with the boot disk behind QEMU's *blklogwrites* driver, which
	logs every write, zero write, discard and flush that reaches it. It
	then rebuilds the disk as a power cut at each flush of the update, or
	between two flushes, would leave it, boots each on a snapshot, and
	checks that the machine starts slot A or slot B and nothing else, with
	no kernel panic and no Btrfs error; that *sysupdate status* names the
	slot as the running one; that *sysupdate verify* reads it back against
	its signed list; and, on slot A, that a stage goes through. A cut
	between two flushes keeps a part of the writes since the first, never
	none and never all, as a disk that was not told to flush may. Every
	cut runs, and the exit status is not zero if any failed.

	*--points* _n_ takes a sample of _n_ cuts, which always holds the
	first and the last flush of the update, and *--points all* every cut;
	without it, 16. *--part* _k_/_m_ takes every _m_-th of those cuts,
	starting with the _k_-th, so that _m_ runs on _m_ machines boot each cut
	once. *--seed* _n_ sets the draw of the sample and of the writes a cut
	keeps; the run prints it, and without *--seed* it comes from the
	clock.

	The recording and the cuts leave their files in _out/test/replay/_:
	_case.log_, the write log; _case.marks_, the entries of the log at the
	start and at the end of the update; and _case.base.img_, the disk the
	recording started with, which the log is applied to. A run in which
	every cut passes removes the log and the disk. A cut that fails keeps
	them with its own disk, _case-cut-N.img_, and its serial log,
	_case-cut-N.log_, and prints the command that boots it again without
	recording: *--log* _path_ takes that recording, whose _case.marks_ and
	_case.base.img_ lie beside it, and *--point* _n_ boots the cut of that
	number alone, which is the same whatever *--points* and *--part*
	chose. *--point* needs *--log*, and leaves out *--points* and *--part*.

	*fuzz* runs the cargo-fuzz targets of the update path's parsers and
	verifiers (ADR 0536), of the boot manager's readers (ADR 0960), of
	Secure Boot's signatures (ADR 0966), of linuxd's netlink requests
	(ADR 0621), of Hull's seccomp profiles (ADR 0637), of DukUI's
	pictures (ADR 1051) and of what its commands carry (ADR 1023), of the
	system's font index, of DukUI's message formatting, of its shortcuts,
	of what it pastes, of the MCP server's messages (ADR 0692), of what
	the service for AI clients reads and writes (ADRs 1048 and 1098) and of
	the desktop's settings file (ADR 1207), in _userspace/programs/fuzz_: *release-list*, *tuf-root*, *tuf-targets*,
	*tuf-snapshot*, *tuf-timestamp*, *rollout*, *advisories*,
	*canary-report*, *slot-state*, *fatmap-locate* (a FAT volume of 512-byte
	sectors, searched for the three files of the slot state),
	*startup-image* (a startup image's sections and the start request),
	*authenticode-parse* (a signed PE file's hash and signatures, a
	certificate, and the signature lists of Secure Boot's key variables),
	*linuxd-netlink* (linuxd's netlink request parser),
	*seccomp-profile* (Hull's seccomp profile compiler),
	*key-server-answer* (what a client asks a key server, ADR 0983),
	*key-server-advertisement* (a key server's list of its keys, and the
	token of a disk bound to one),
	*keyring-items* (what authd says of a keyring's entry, ADR 0986),
	*ssh-agent-message* (what a program asks the SSH agent, ADR 0987),
	*color-profile* (the ICC profile of a DukUI picture, converted to sRGB),
	*dukui-image* (a picture file DukUI decodes: PNG, JPEG, GIF, WebP or
	SVG), *dukui-value* (a command sent by its ID, with its arguments
	encoded), *dukui-clipboard* (what another program put on the
	clipboard),
	*font-file* (a font that a bundle brings for every program),
	*font-index* (the index of the system's fonts that text is set in),
	*fluent-args* (a Fluent file and the arguments a DukUI message is
	formatted with), *shortcut-parse* (a command's shortcut or two-chord
	sequence, as an app writes it), *dukui-text-edit* (DukUI's editing
	core: keys, clicks and input method events on a text in every script),
	*mcp-messages* (what an AI client sends an MCP server, on a pipe
	and as it comes over HTTPS), *actions-protocol* (the frames an app and
	*actionsd*(8) read from each other), *actions-arguments* (a tool
	call's arguments against an action's schema), *consent-card* (the
	file of a card that asks the person), *desktop-json* (the desktop's
	settings file, read and changed one key at a time), *launchers* (the
	apps in the desktop's menus, as bundles name them and as
	*bundled*(8) lists them), *own-launcher* (a person's own launcher,
	as its file and as the command it starts), *git-settings* (the files of
	a person's Git settings, as *docd*(8) reads them), *rubble-wall* (a wall
	of the game Rubble Rebound, as people send each other),
	*text-checks* (the Text editor's checks and tidying of a file),
	*text-compare* (two versions of a file compared and three merged),
	*text-schema* (a JSON Schema held against a file) and *web-client* (an
	answer of a server to an app, and a kept one read back).
	The TUF targets feed mutated metadata through the trusted-metadata
	update with a fixed root, so that its signature checks run; a target
	with an encoder checks that what it reads, it writes back and reads
	again as it was. Each target runs for *--seconds* seconds (60 without
	it), or only the one *--target* names, on a corpus in a folder of its
	own under _.cache/fuzz/_, which starts from the seeds kept in git
	under _userspace/programs/fuzz/corpus/_ and which the run adds
	to. A crash fails the run, and its input is left in a folder of the
	target's under
	_out/fuzz/_: *cargo fuzz run --fuzz-dir userspace/programs/fuzz*
	_name_ _input_ runs it again. It needs the cargo-fuzz release that
	*ob doctor* names, installed with *cargo install --locked
	cargo-fuzz --version* _version_. Plain *ob test* leaves it out.

	*matrix --list* prints the jobs of the update test matrix (ADR 0536) as
	one line of JSON, an array of objects with a _name_, the _run_ command
	and, for a job that needs it, an _env_ object of environment variables:
	_.github/workflows/update-matrix.yml_ takes it as its jobs. The
	nightly sample is 16 cuts of each firmware type, both first-start kill
	loops (*update-first-start-kills* and *update-first-start-kills-bios*),
	the update boot tests together, the TUF conformance suite, and each
	fuzz target for 600 seconds; *--full*, for a release candidate, is
	every cut in eight parts of each firmware type, both kill loops with
	*OB_TEST_KILLS* at 20, the update boot tests, the conformance suite,
	and each fuzz target for 3600 seconds.

	*uefi-usb*, *bios-usb*, *uefi-cdrom*, *bios-cdrom*
		Boot with 4 CPUs under each firmware and medium, and check the
		memory map, the KASLR layout, that W^X holds, the frame
		allocator's zones, the CPU list, timer interrupts on every CPU
		and an IPI to each. *uefi-cdrom* boots with *nox2apic* and checks
		for xAPIC mode; with KVM, which always offers x2APIC, the other
		three check for x2APIC mode. *bios-cdrom* boots with *nokaslr*
		and *nopcid*, and *bios-usb* with *lockdep*, so the lock checker
		watches a whole boot of a release build.

	Every boot test also fails if the kernel logs a lock checker report
	(*Lock checker:* lines), except in the *lockdep* case that seeds
	them, or a thread that would sleep with preemption held off.

	*screen*
		Boot under UEFI and read the boot log back from the framebuffer.

	*consoles*
		Boot normally, with no program on the command line, so Spark
		starts its services: read Nukesh's prompt off consoled's tty1,
		type a command on QEMU's PS/2 keyboard and read its answer back,
		send two notifications with *notify-send*(1) and read them off
		the bottom line, one until its time is up and a critical one
		until a key is pressed, and list them with *notifications*(1),
		switch to tty2 with Alt+F2, switch the keyboard to the German
		layout with *keymap*(1) and type a Z, an E with a dead acute and
		an @ with AltGr, restart consoled with *service*(8), which must
		keep the layout, switch back to US, and power the machine off
		with *poweroff*(8) (*consoled*(8), *spark*(8)).

	*power-button*
		Boot normally under BIOS, and once consoled has started, press
		the machine's power button with QMP's _system_powerdown_, which
		raises ACPI's power button event. The kernel must say it hears
		the button through uACPI, then that it was pressed; Spark must
		stop the services and the kernel power the machine off through
		uACPI, and QEMU end on ACPI's S5 (*radix-power*(2), *spark*(8),
		*dukovo-boot*(7)'s *ACPI*).

	*aml-off*
		As *power-button*, under UEFI and with *aml=off*: no AML runs, so
		the kernel must hear the button and power the machine off by
		itself.

	*acpi-power*
		Boot normally under BIOS with an SSDT of the test's
		(_tools/xtask/src/acpi/power.asl_, through QEMU's _-acpitable_),
		as QEMU has no battery, AC adapter, lid or power button of the
		ACPI namespace: the kernel must say what each is, through uACPI.
		At the console, the battery's and the adapter's files in
		_/sys/class/power_supply_ and the lid's
		_/proc/acpi/button/lid/LID0/state_ must read as the table says,
		and the fixed power button must still power the machine off
		(*radix-sysfs*(5), *radix-proc*(5), *dukovo-boot*(7)'s *ACPI*).
		The kernel is started with *selftest=acpi-method*, which gives
		it _/kernel/test/acpi-method_ (*radix-debug*(7)): the test runs
		the table's test methods through it. Closing the lid must report
		SW_LID on the input device _Lid Switch_, as must opening it, and
		a notify that finds the lid as it was must report nothing.
		Plugging the adapter in must move _/kernel/supply_changes_ by
		two, the adapter and the battery that now charges, and pulling it
		out again by two, and a notify that changes nothing by none.

	*acpi-thermal*
		Boot normally under BIOS with an SSDT of the test's
		(_tools/xtask/src/acpi/thermal.asl_), as QEMU has no thermal
		zone: the kernel must say what its zone is, and at the console
		the zone's files in _/sys/class/thermal_, and hwmon's _acpitz_
		through *sensors*(1), must read as the table says. Once the
		console has read its temperature three times, the zone warms
		5 °C a read: the kernel must say it cannot slow QEMU's
		CPUs at each step past the passive trip point, warn at the hot
		one, and at the critical one Spark must power the machine off
		(*radix-sysfs*(5), *dukovo-boot*(7)'s *ACPI*).

	*usb-devices*
		Boot normally under UEFI with the lock checker on and the *dbc*
		flag, with QEMU's USB keyboard on the xHCI controller's second
		port beside the boot stick, and a hub on the third with a mouse
		behind it and a second hub with a keyboard behind that. The kernel
		must name the controller, say it has no Debug Capability, and name
		each hub and each device on its port, and at the console
		*lsusb*(8) must list each by its number, IDs and names and show
		the tree of ports, interfaces and drivers; USB tablets
		plugged into the fourth port and into the first hub with QEMU's
		_device_add_ must be named too, and pulling them out with
		_device_del_ logged; pulling out the second hub must let go of its
		keyboard. The power button ends the test (*dukovo-boot*(7)'s
		*USB*).

	*usb-input*
		Boot normally under UEFI with the lock checker on, with QEMU's
		USB keyboard and mouse on the xHCI controller's second and
		third ports, the keyboard taking QEMU's input from the screen.
		The kernel must say what each is read into. On the console,
		typing on the USB keyboard and on the PS/2 one must reach the
		same shell; holding a key on the USB keyboard must repeat it;
		_/devices/mouse_ must read the mouse moving and its button
		going down and up, then where a USB tablet plugged into the
		fourth port with _device_add_ points; and pulling out the
		keyboard with a key held must stop its repeat
		(*radix-input*(2)).

	*watchdog*, *watchdog-tco*
		Boot with *--watchdog 12 --test-hang* for Spark, with QEMU's
		i6300esb under BIOS (*watchdog*) or with the TCO timer of q35's
		ICH9 under UEFI (*watchdog-tco*). The kernel must find the
		watchdog and Spark start it, then stop responding; the watchdog
		must restart the machine, and the next boot must say it did.
		*watchdog* also boots with *kdb*, which must keep the machine
		from restarting while it waits, for twice the timeout. Spark
		then pets it for twice its timeout without a restart, and the
		power button powers the machine off (*spark*(8)'s *WATCHDOG*).

	*machine-check*
		Boot with *mce-poll=1 panic=0* and fill the CPUs'
		machine-check banks with QEMU's _mce_ monitor command, as a
		CPU would: a corrected cache error on CPU 1, which the kernel
		must log, decoded, within a second; corrected memory read
		errors, two on channel 1 of bank 3 and one naming no channel,
		which _/kernel/devices/system/edac/mc/mc0_ must count, as the
		console reads them (*radix-sysfs*(5)); then an uncorrected memory
		error on CPU 0 with the processor's state corrupt, which must
		panic with the decoded error. The machine restarts, the next
		boot must find the error in its bank, and the power button
		powers the machine off (*dukovo-boot*(7)'s *MACHINE CHECKS*).

	*machine-check-program*
		Boot 2 CPUs of an emulated Intel Skylake, whose software error
		recovery QEMU emulates, with *mce-poll=1*, and point Spark at
		_/system/tests/posix/memfail_, which reads a page of its own in a
		loop. A memory scrubbing error the CPU goes on after, on CPU 0,
		must be logged and its page retired. With the machine stopped
		where a CPU runs memfail in user mode, an uncorrected data load
		error naming its page's physical address (QEMU's _gva2gpa_) must
		end only memfail, with SIGBUS (*BUS_MCEERR_AR*, the page's
		address, *si_addr_lsb* 12); its handler's next read of the page
		must fault without a machine check, and _/processes/meminfo_
		must count 8 KiB of bad memory (ADR 0168).

	*spark-oom*
		Boot with 512 MiB and point Spark at the test service _hog_,
		which takes memory until the out-of-memory policy stops its
		domain; check that Spark says so and starts it again, waiting
		longer the second time (*spark*(8)).

	*swap*
		Boot 2 CPUs with 512 MiB and a 1 GiB virtio disk the host's
		*mkswap* made a swap area of. _/system/tests/posix/swaptest_
		must turn it on with *swapon*(8), find that it cannot be turned
		on twice and that the disk refuses writes, fill 640 MiB with a
		pattern and read it all back, fork a child that checks half of
		it and changes a quarter while the parent's stays, and turn the
		area off with *swapoff*(8) while some of what it keeps is still
		on it: the first 16 MiB, or as much of them as half the memory
		left free has room for. All without the out-of-memory policy
		stopping a domain. The area's header must be as *mkswap* made
		it after the boot.

	*spark-stop*
		Point Spark at three test services: _stubborn_ ignores SIGTERM,
		and Spark stops its domain 5 seconds after *service stubborn
		restart* and again after *stop*; _leaver_ ends and leaves a
		process in its domain, which Spark stops; _driver_ makes the
		requests and powers the machine off (*spark*(8)).

	*service-graph*
		Boot 2 CPUs with the default services and
		_/system/tests/posix/graphtest_, which writes services that
		name each other in *requires* and *after* and checks what
		*service status* says of them (ADR 0470): one that requires
		another waits until that one listens; one whose requirement
		ends, or is stopped by a request, is stopped, saying why; one that keeps failing its health
		check is restarted until Spark gives up on it, and starts again
		once fixed; two that wait for each other never start; and a
		setup step is done before what requires it starts. Powering off
		must then stop a service before the one it requires
		(*service.toml*(5)).

	*logging*
		Boot 2 CPUs with the default services (Spark's *--services*) and
		_/system/tests/posix/logtest_, which writes lines to the kernel
		log as a program and checks what *log*(1), *journalctl*(1) and
		*dmesg*(1) show of them and of the services: levels, names and
		process numbers, a program's line with a service's name in front
		of it kept as the program's, the kernel's records alone, a line
		*log -f* shows as it comes, the boots and the day files; then
		*service logd restart*, after which no record is kept twice
		(*logd*(8)); the audit log's events from Spark and the kernel
		and none from a program; *logtrim*(8) and journalctl's
		*--vacuum-time* removing old day files, each removal an event;
		and *notifyd*(8) naming each notification's sender as the kernel
		does, whatever name it claims, refusing a flood and keeping
		nothing of a notification in the log.

	*principals*
		Boot 2 CPUs with _/system/tests/posix/principals_ as a program
		that holds the names capability (Spark's *--names*), which makes
		a tree in _/tmp_ for two users and starts itself as bob and as
		alice, each with a root that acts for them and has no bypass
		right (*radix-names*(2)). Alice checks her name and that it
		cannot change; that she cannot read bob's 0700 home or list it,
		give her files to another or a group not hers, change bob's
		files' modes, remove or rename them in a sticky directory, link
		to his files she may not write, set his files' times, or run a
		file without an execute bit; that what she makes in a
		set-group-ID directory takes its group; and that she can
		neither signal nor trace bob's processes or root's, and reads
		only their *status* in _/processes_. Root, whose root has the
		bypass right, then reads both homes, and a capability stamped
		for bob makes files that are his and reaches alice's only with
		the bypass right (ADR 0214). Last, root starts itself as carol,
		who starts a child, and ends her (*radix-names*(2)'s *end*): both
		end, the kernel answers 0 the second time, a capability stamped
		for her before is denied even with the bypass right, one stamped
		after is not, and root cannot be ended (ADR 0220).

	*views*
		Boot 2 CPUs with _/system/tests/posix/views_ as a program that
		holds the names capability, which builds a view for alice as
		authd will build a session's (*radix-directory*(2)'s
		*make_view* and *attach*): the system's files, the devices, her
		home, a message of the day attached read-only, a link with
		Unix's name, and a _/tmp_ of the session's own; then starts
		itself as alice with the view as her root, without the right to
		add to it. Alice checks that she sees the view's names and
		nothing past them, not the system's _/tmp_; that _.._, getcwd,
		realpath and links work across its entries; that what was
		attached read-only and the view's own directories take nothing;
		that she can neither mount nor attach in it; and that she can
		make a view of her own from what she holds. Root then finds what
		she made where the view put it, and checks that a view refuses
		another name's capabilities, one without the bypass right when
		it has it, a view's own, a pipe, a taken name and a path through
		what it attached, and mounts beneath it (ADR 0215).

	*services*
		Boot 2 CPUs with the shipped services and
		_/system/tests/posix/servicetest_, which checks their TOML files
		with *service check* and finds each kept as Spark's last good
		copy; writes a file of before Phase 13, which Spark converts to
		TOML with its comments as it starts the service, keeping the old
		one as _legacy.service.old_; writes a new file with *service
		new* and edits it with *service edit*, which leaves the file as
		it was when an edit does not read and is given up, and puts it in
		place once it is fixed; has Spark start the new service, and
		refuse one whose file does not read; and breaks the file of a
		running service, which Spark then restarts from its last good
		copy, saying which line is wrong (ADR 0216). Then gives the
		service _inside_ a secret with *service secret set*, after Spark
		has refused to start it without one, and has it check from
		inside its view (ADR 0217): its secret as a read-only file and in
		no variable, what every service reads, _/bin/sh_ and
		_/usr/bin/env_, its own folder and _/tmp_, nothing past them,
		and a file of mode 000 closed to it.

	*accounts*
		Boot 2 CPUs with the shipped services, *authd*(8) among them,
		and _/system/tests/posix/accounttest_ as a program that holds
		the names capability, which makes alice, an administrator, and
		bob, with an empty password, with *user*(8); checks the account
		files and the hashes' file, their modes and the homes, and what
		*getpwnam*(3), *getgrnam*(3), *id*(1) and *user list* read;
		asks authd over its socket as sign-in will, where a right
		password passes and a wrong one, or a name there is not, is
		answered alike after two seconds, a second try at once after
		four; changes alice's password as root with *passwd*(1); then
		starts itself as alice, who changes her own password given hers
		but not bob's, makes no account, checks no password but hers,
		and can neither read the hashes nor change the account files
		(ADR 0218). Then root changes bob's full name and makes him an
		administrator and not; is asked for a yes before disabling or
		demoting alice, the last administrator; starts bob with a child
		and cannot rename his account while they run; disables it, which
		ends both, after which his password answers that it is disabled
		and *user list* says so; enables it; renames it to robert, with
		his group and his home; removes it, deleting the home, after
		which its number is retired and carol, made next, gets the one
		after; archives carol's home in _/users/.removed_ and keeps
		dave's, and a new dave is told whose the kept home is (ADR 0220).

	*signin*
		Boot 2 CPUs under UEFI from USB with the shipped services and
		_/system/tests/posix/signintest_ as root. The machine has no
		account, so *login*(1) on tty1 asks for the owner's: the test
		types alice, an administrator, and her password twice, and she
		is signed in, with her ids, home, shell and terminal checked at
		her shell. signintest makes bob through *authd*(8); the test
		signs him in on tty2, where he cannot list alice's home,
		*who*(1) lists both, and *signintest mount* finds that he
		mounts and unmounts nothing; *signintest network* listens on
		port 8080 and connects to it, but may not bind port 80 (ADR
		0257); he leaves a note in his _/tmp_,
		which is his, mode 1777 (ADR 0255); he writes a line with
		*logger*(1), and
		*log*(1) shows him that line alone, with its hint, while
		*dmesg*(1) and *log --audit* are refused him (ADR 0252);
		signintest checks that each session's
		leader acts for its user on a terminal of its own, and that
		*authd*(8) resets no password outside the startup-trouble menu. Bob signs out
		and the sign-in comes back; a name that is no account's and a
		wrong password are refused, the second after a wait, and the
		right one signs him in again, told of his last sign-in and the
		wrong password since, and his note is still in his _/tmp_.
		*last*(1), *lastb*(1) and *lastlog*(8) show him his own sign-ins
		alone, with a hint; alice, still signed in on tty1, cannot list
		bob's home, reads every wrong password, the unknown name's too,
		with *elevate lastb*, and finds bob's note neither in her _/tmp_
		nor in the system's, but *elevate cat* reads it at its real
		path. Then she shares a folder with bob with *setfacl*(1): he
		may pass through her home, read her file and write the one she
		makes after, which takes the folder's default list, as
		*getfacl*(1) shows, but not list her home or write her file. The
		power button ends it (ADRs 0250, 0254, 0255, 0256 and 0257).

	*elevate*
		Boot 2 CPUs under BIOS from USB with the shipped services and
		_/system/tests/posix/signintest_ as root, and sign alice, the
		owner, in on tty1 and bob on tty2, as *signin* does. Bob, no
		administrator, cannot *elevate*(8), and *authd*(8)'s audit line
		says so. Alice types her password once on tty1, at *consoled*(8)'s
		own prompt on the bottom line, after Ctrl+Alt+Delete clears what
		she typed there first, and none of it reaches her shell; then she
		runs commands as root: *id*(1), *sudo*(8), *env*(1), which shows
		root's environment with the fixed *PATH* and *SUDO_USER*, and the
		hashes' file, which she cannot read herself, and the kernel log
		and the audit log through *elevate dmesg* and
		*elevate log --audit*; elevated, *signintest network --low*
		also listens on port 80. Ctrl+C stops an
		elevated *sleep*(1) through its own terminal; *elevate -s* gives
		root's shell on a terminal of its own; *elevate -k* locks the
		pane again, *-n* then will not ask, a wrong password is asked
		again, Esc closes the prompt, and *-S* reads the password from the
		input. Ctrl+Alt+Delete with no prompt shows consoled's menu; Esc
		closes it, and Enter shows the sign-in on tty3, where nobody is
		signed in. Alice cannot disable her own account; she disables
		bob's, which ends his session on tty2 at once, and his password
		then gets that it is disabled, until she enables it and he signs
		in again. *elevate last* and *elevate lastlog* show her everyone's
		sign-ins: both of bob's, hers, the computer's start, and root's
		none. The power button ends it (ADRs 0219, 0220, 0251, 0252,
		0254 and 0257).

	*startup-trouble*
		Boot 2 CPUs under UEFI from USB with *startup-trouble*, as the
		boot menu's second entry does (ADR 0253). tty1's sign-in shows
		the startup-trouble menu first, which has no password to reset
		while there is no account; signing in makes alice's, the
		owner's. She signs out, and the menu resets her password: the
		old one is refused, the new one signs her in, *authd*(8)'s audit
		line says so, and she is told before her shell starts, once and
		not again. The menu powers the computer off.

	*spark-network*
		Boot 2 CPUs under UEFI from USB and point Spark at two test
		services that run _/system/tests/posix/netgrant_: _granted_ asks
		to connect out and to listen on ports 8000 to 8009 and 9000, and
		checks that it holds exactly those three network capabilities,
		that the C library's sockets listen on ports 8005 and 9000 and
		connect out, and that binding port 8010 fails with EACCES; _none_
		asks for nothing, and checks that it holds no network capability
		and cannot make a socket (*spark*(8)).

	*page-fault*
		Boot with *selftest=page-fault* and check the panic report on the
		serial port and on the screen, with its symbolized backtrace.

	*crash-log-uefi*, *crash-log-bios*
		Boot with *selftest=crash-reboot*, let the panic restart the
		machine, and check that the next boot shows the panic from the
		crash log. The UEFI case has 5 GiB of memory, so the log lies
		above 4 GiB; the BIOS case has 1 GiB.

	*kdb*
		Boot with *kdb* and *selftest=breakpoint*, and run every *kdb*
		command at the breakpoint and at the end of boot.

	*mm-stress*
		Boot 4 CPUs on 2 NUMA nodes (QEMU's *-numa* options), check that
		the kernel reads both nodes from the SRAT and SLIT, and run
		*selftest=mm-stress*: tens of millions of heap allocations and
		frees, and areas mapped and unmapped, on every CPU at once, with
		nothing leaked or damaged at the end.

	*tlb*
		Boot 4 CPUs with *selftest=tlb*, which checks that every CPU
		sees a changed kernel mapping after a TLB shootdown and that
		address spaces switched on several CPUs keep their own mappings.

	*framework-ec*
		Boot with an SSDT of the test's that names a Framework EC
		(*FRMWC004*): the kernel must find the device, and, with no EC
		behind it in QEMU, say so and leave it alone; then *ectool*(8),
		typed at the console, whose shell holds the platform
		capability, must say that the kernel drives no embedded
		controller.

	*smbus*
		Boot to the console under BIOS: the kernel must find the SMBus
		controller of q35's ICH9 at port 0x700 and the eight memory
		modules' EEPROMs QEMU puts on it,
		_/sys/bus/i2c/devices/i2c-0/name_ must name its adapter, and
		SeaBIOS's SMBIOS tables must be found in its area. The tables'
		memory device, which the test gives QEMU, says DDR4, so the
		kernel must take the first module's EEPROM for an EE1004,
		whose page selects two of QEMU's DDC devices take: its _name_
		must say *ee1004*, its _eeprom_ must read 512 bytes, and
		*hwinfo* must show the module's SPD data as blank, as QEMU's
		EEPROM is.

	*smbios*
		Boot to the console under UEFI with QEMU's SMBIOS tables given a
		machine's, a board's and a memory device's strings: the kernel
		must find them through the UEFI system table and log the machine
		and its memory slots as Linux does, and say that QEMU's kind
		of memory has no SPD EEPROM it reads; _/sys/class/dmi/id_ must name
		the product and leave out its serial number; and *hwinfo* must
		show the system, the board with their serial numbers, and the
		memory device.

	*gpio*
		Boot with QEMU's _pc-testdev_ and an SSDT of the test's whose
		AMD and Intel GPIO controllers have their registers in the test
		device's memory and its ISA interrupts 5 and 6: the kernel must
		set both up, route their interrupts, and ask for the firmware's
		events on their pins that the controllers' _\_AEI_ list, then run
		*selftest=gpio*, whose events must each run their method once.

	*i2c*
		Boot with QEMU's _pc-testdev_ and an SSDT of the test's whose
		Intel LPSS (in ACPI mode) and AMD DesignWare I2C controllers
		have their registers in the test device's memory, with a device
		on each bus and one that is not there: the kernel must log both
		buses, at fast and standard mode, and their two devices; then
		*selftest=i2c* reads back how LPSS and each controller were set
		up and runs a transfer on each. The device on the Intel bus is a
		HID over I2C touchpad by its _\_CID_: the kernel must read its
		_\_DSM_ and say that its HID descriptor at 20h could not be
		read. At the console, the buses' and devices' names must be in
		_/sys/bus/i2c/devices_.

	*msr*
		Boot with *selftest=msr*: EFER must read, and with KVM a read
		of an MSR no processor has must fault and go on, as the
		temperature sensors' reads do. Without KVM, QEMU reads it as 0,
		and the test must say it skipped.

	*caps*
		Boot 4 CPUs with *selftest=caps*, the capability store's test
		suite: no capability can be forged or have its rights widened,
		revokes reach everything derived even while 3 other CPUs keep
		deriving, every kind of operation on all 4 CPUs at once keeps the
		store whole, and nothing leaks. The lock-order checker is on.

	*fpu*
		Boot 4 CPUs with *selftest=fpu*: three threads per CPU fill the
		vector registers with their own values and check them after
		every switch, a thousand times each; then one thread moves
		between two CPUs and must find its own values on each arrival.

	*sched-fair*
		Boot 4 CPUs under UEFI with *selftest=sched-fair*: fair threads
		on one CPU get equal shares, a thread reniced to nice 5 gets the
		share its weight gives, and two resource domains of CPU weights
		200 and 100 get two thirds and one third of what they share.

	*sched-rt*
		Boot 4 CPUs with *selftest=sched-rt*: a woken real-time thread of
		higher priority runs at once, a timer wakes a real-time thread
		within a millisecond (median) even on a busy CPU, FIFO threads of
		one priority run in turn and round-robin ones share the CPU.

	*sched-pi*
		Boot 4 CPUs under UEFI with *selftest=sched-pi*: a low-priority
		thread holding a mutex that a high-priority thread wants runs at
		the high priority until it lets go, so a thread of middle
		priority cannot keep both waiting, also when the owner itself
		waits for a mutex held by a third thread.

	*sched-balance*
		Boot 4 CPUs on 2 NUMA nodes under UEFI with
		*selftest=sched-balance*: eight threads started on one CPU spread
		out evenly over all four, across both nodes.

	*lockdep*
		Boot 4 CPUs with *selftest=lockdep*, which seeds deadlocks: two
		spin locks and two mutexes taken in opposite orders on different
		CPUs, and a mutex taken under a spin lock. The case checks that
		the lock checker reports each one, with the places where both
		orders were seen.

	*rcu*
		Boot 4 CPUs under UEFI with *selftest=rcu*: readers on the other
		three CPUs never see an object freed after it was replaced
		before a grace period passed.

	*user*
		Boot 2 CPUs under UEFI with *selftest=user*. A user program
		from the test image calls every system call and capability
		method with good and bad arguments and checks each answer: its
		start page, retyping memory into frames and mapping them,
		deriving, moving, sealing and revoking capabilities, random
		bytes, threads with their own thread pointer, the kernel log
		(cut at 256 bytes, with control characters and bad UTF-8
		replaced), rings, and processes: making one and the objects
		charged to it, building it from outside, ending it, hearing of
		its end, and that a process made for it ends with it. Then eight
		programs each make one fault: a
		null pointer, a write to a read-only page, code on the stack, a
		privileged instruction, a jump into the kernel's half, an
		undefined instruction, a breakpoint and a division by zero. The
		case checks the kernel's report of each and that it ended only
		that program.

	*ipc*
		Boot 2 CPUs with *selftest=ipc*: pairs of user programs, on one
		CPU and then on two, call and answer over an endpoint, pass
		capabilities in messages, signal each other's notifications,
		send messages through a shared-memory channel, and post to each
		other's rings, a thousand times each, checking every answer.

	*fuzz*
		Boot 2 CPUs with *selftest=fuzz* and the lock checker on: eight
		groups of three user programs make 4,000 random system calls,
		methods and ring entries each, sharing endpoints, notifications,
		memory and a tmpfs of their own, making, building, starting and
		ending processes, and calling every directory and file method on
		files they make. The case fails if the kernel panics or the lock
		checker reports, if a failed call returns anything but an error
		that its documentation lists with 0 in every result register, if
		the capability store fails its audit or keeps anything
		afterwards, or if the tmpfs, with whatever they mounted in it,
		cannot be taken away. The log names the seeds; boot with
		*fuzz-seed=*_n_ to repeat a run.

	*spark*
		Boot 2 CPUs under UEFI from USB with the command line *lockdep --
		/system/tests/hello one two*. The kernel starts Spark from the
		boot archive (see *spark*(8)); Spark starts _/system/tests/hello_
		with the arguments *one two*, the program prints them, fills its
		heap and exits, and Spark reaps it. The case checks every line
		of both programs, that each was placed at a random page-aligned
		address in the image window, the two apart, that the program
		exited with 0, and that all of its memory came back.

	*storage*
		Boot 2 CPUs under UEFI with four virtio disks, formatted on the
		host by *mkfs.fat*: FAT12, FAT16 and FAT32 disks used whole, and
		one with an MBR partition table holding a FAT32 partition. Spark
		builds the directory hierarchy and mounts each volume at
		_/volumes/<name>_; _/system/tests/storage write_ writes files of
		many sizes, a long-named one and directories to each, sees a
		chown to another user refused, as FAT keeps no owners, checks
		_/tmp_, _/devices_, _/kernel_ and _/processes_, and syncs. On the host,
		*fsck.fat -n* checks every volume and mtools reads every file
		back; the host then writes a file to one. A second boot from the
		same disks runs _/system/tests/storage check_, which reads
		everything back, the host's file too, and checks that _/processes_
		lists the running processes. dosfstools and mtools must be
		installed (*ob doctor* says how).

	*storage-sata*
		The *storage* test with the same four disks on SATA, the ports
		of an AHCI controller added to the machine (QEMU's *ich9-ahci*),
		the last of them solid state, with its partition in a GPT rather
		than an MBR. The kernel must name them _sda_ to _sdd_, find
		their queue depth, write cache and TRIM, and name the partition
		_sdd1_ with its GPT name. The host checks that both copies of
		the GPT are as it wrote them.

	*storage-usb*
		The *storage* test with the same four disks as USB sticks
		(QEMU's *usb-storage*) on the boot stick's xHCI controller: two
		at SuperSpeed on root ports, and two at full speed behind a hub,
		the partition in a GPT. The kernel must name them _sdb_ to
		_sde_ after the boot stick's _sda_, say where each is, and
		name the partition _sde1_; Spark leaves the boot stick's EFI
		system partition alone. After the second boot's check, the
		first stick is pulled out, which takes _sdb_ away, and plugged
		in again, which gives it _sdb_ again.

	*storage-uas*
		The *storage* test with the same four disks on three USB devices
		that speak USB Attached SCSI (QEMU's *usb-uas*, with a *scsi-hd*
		for each logical unit), on the boot stick's controller with two
		SuperSpeed root ports: two logical units of one at SuperSpeed,
		whose commands go on streams, and one unit each of two at high
		speed, which have none, the partition in a GPT. The kernel must
		find the first device's units with REPORT LUNS, name them _sdb_
		and _sdc_, and the others _sdd_ and _sde_, and say each is driven
		over UAS. After the second boot's check, the device with two
		units is pulled out, which takes _sdb_ and _sdc_ away.

	*volumes*
		A FAT stick labelled _DUKOVOUSB_ on the boot stick's controller,
		with the default services (Spark's *--services*) and
		_/system/tests/posix/volumetest DUKOVOUSB_. Spark mounts it at
		_/volumes/sdb_ at boot, and *volumed*(8) leaves it there. Pulled
		out, it must be unmounted; plugged in again, mounted at
		_/volumes/DUKOVOUSB_, where the program writes _ejected.txt_,
		checks *volumed --list* shows it, ejects it with *eject*(1) and
		checks it is gone. Pulled out once more, the host reads the file
		back with mtools.

	*storage-nvme*
		The *storage* test with the same four disks as NVMe namespaces,
		two on each of two controllers (QEMU's *nvme* and *nvme-ns*), on
		4 CPUs, the partition in a GPT as in *storage-sata*. The kernel
		must name them _nvme0n1_, _nvme0n2_, _nvme1n1_ and _nvme1n2_, the
		partition _nvme1n2p1_, and give each controller 4 I/O queues with
		an MSI-X vector for each CPU.

	*storage-4k*
		The *storage* test on disks of 4 KiB sectors (QEMU's
		_logical_block_size=4096_): FAT12 and FAT16 on two virtio disks,
		and FAT32 on two 288 MiB NVMe namespaces, the smallest FAT32
		volumes of such sectors, the second in a GPT counted in 4 KiB
		blocks. Each filesystem has sectors of 4 KiB too
		(*mkfs.fat -S 4096*). The kernel must say that the disks have
		4096-byte sectors and give the partition's start in 512-byte
		sectors, as Linux does.

	*exfat-write*
		The *storage* test on two exFAT disks *mkfs.exfat* made: a 64
		MiB NVMe namespace with clusters of 32 KiB, larger than a page,
		and a 32 MiB virtio disk with clusters of a sector. Spark must
		mount both, as exFAT, to write. After each boot, exfatprogs'
		*fsck.exfat -n* must find nothing wrong; between the boots, The
		Sleuth Kit (*fls* and *icat*), an exFAT reader of its own, must
		read every file back as written, and none of those renamed or
		removed. A chown to another user is refused, as exFAT keeps
		no owners. The host writes no file of its own to them: no tool on
		Linux writes to exFAT without mounting it. exfatprogs and The
		Sleuth Kit must be installed (*ob doctor* says how).

	*disk-raw*
		Boot 2 CPUs under UEFI with three 8 MiB disks of known bytes, a
		virtio disk, a solid state SATA disk and an NVMe namespace, and no
		filesystem. _/system/tests/storage raw vda sda nvme0n1_ asks each
		disk Linux's block
		requests (*radix-block*(2)) and checks them against _/kernel/block_,
		reads at odd offsets and across the end, writes at odd offsets,
		parts of sectors and across the end, reads every write back,
		discards a megabyte, flushes, and checks what is refused: a
		discard of part of a sector or past the end, a terminal request,
		and a discard or a write without the write right. On the host,
		every byte of every disk must be what the writes left, with the
		discarded range zeroed (QEMU punches holes for discards).

	*disk-raw-4k*
		The *disk-raw* test on a virtio disk and an NVMe namespace of
		4 KiB sectors, where a part of a sector is a part of 4 KiB: the
		kernel reads the whole sectors around it and writes them back,
		and a discard must cover whole 4 KiB sectors.

	*iommu*
		The *disk-raw* test behind QEMU's Intel VT-d unit (*intel-iommu*),
		with the virtio disk told to go through it and QEMU's *edu* test
		device added, on 2 CPUs under UEFI booted from the USB stick: the
		unit must translate with 3-level page tables and queued
		invalidation, every disk and the stick must work with each device
		reaching only what is mapped for it, and *selftest=iommu*
		(*radix-debug*(7)) must pass, its two stopped writes logged (ADR
		0164). The unit remaps interrupts (QEMU's *intremap=on*, with
		*kernel-irqchip=split* under KVM), and the case ends with the
		power button, whose SCI comes through the I/O APIC's interrupt
		entry: Spark must power the machine off (ADR 0166).

	*iommu-amd*
		The *iommu* test behind QEMU's AMD IOMMU (*amd-iommu*), which the
		ACPI IVRS table describes: the IOMMU must translate with 4-level
		page tables and 65536 domains, every disk and the stick must work
		with each device reaching only what is mapped for it, and
		*selftest=iommu* must pass, and the power button must power the
		machine off through the remapped SCI. QEMU's AMD IOMMU logs no
		event for a page that is not mapped, so the test counts none (ADR
		0165, 0166).

	*net*
		Boot 2 CPUs under UEFI from the USB stick with a virtio network
		card on QEMU's user network, behind QEMU's VT-d unit, and
		*selftest=net* with *ip=10.0.2.15/24* and *gateway=10.0.2.2*: the
		card must be found with the MAC address QEMU gives it and 256
		slots each way, take the address and router of the flags, and
		QEMU's router must answer all four pings (*radix-debug*(7), ADR
		0180, 0181).

	*sockets*
		Boot 2 CPUs under UEFI from the USB stick with a virtio network
		card on QEMU's user network, which runs *cat* for each connection
		to 10.0.2.100 port 7, and *ip=10.0.2.15/24* and
		*gateway=10.0.2.2*. Spark starts _/system/tests/sockets virtio_
		with its network capability (*--network*): the program derives a
		capability that may only connect out and one that may only listen
		on ports 8000 to 8009; connects, listens and takes connections
		over TCP on the loopback interface, sends a line each way and a
		mebibyte one way, and shuts each end down in turn; sends UDP
		datagrams each way; checks that each method refuses what the
		capability it is given does not allow; and connects through the
		card to QEMU's *cat*, which must send back what it sent. Every
		socket's memory must come back to the kernel (*radix-network*(2),
		ADR 0183).

	*interfaces*
		Boot 2 CPUs under UEFI from the USB stick with a virtio network
		card on QEMU's user network, as for *sockets*, but with no
		address. Spark starts _/system/tests/posix/interfaces_ with its
		network capability: the program finds the card as *net0*,
		number 2, through the C library and _/kernel/class/net_; sends a
		DHCPDISCOVER from 0.0.0.0 through a socket bound to the card
		with SO_BINDTODEVICE, which QEMU's DHCP server must answer with
		an offer of 10.0.2.15 that the socket receives; gives the card
		that address and the router with *ip*(8), which must show them;
		connects through the card to QEMU's *cat*, which *ss*(8) must
		list; and takes the address and router away again with *ip*(8),
		each change logged by the kernel (ADR 0190).

	*dhcp*
		Boot as for *interfaces*, with Spark's services in
		_/system/tests/services/dhcp_: *netd*(8), which must set the
		card up by QEMU's DHCP server and say so. Spark starts
		_/system/tests/posix/dhcp_ beside it with its network capability:
		the card must have 10.0.2.15/24 and the router, netd's
		_resolv.conf_ must name QEMU's DNS server, and
		_/etc/resolv.conf_ lead to *resolved*(8)'s, netd must have a
		lease file, and a connection through
		the card to QEMU's *cat* must echo; sockets
		bound to *lo* must share port 68 with netd's, one at a time, and
		others be refused it; netd started again must go on with its
		lease, and the connection through it; and with an address of the
		program's own added, settings that give the card an address must
		replace the lease, and settings that say nothing bring DHCP's
		back, the program's address staying through both (ADR 0191).

	*disk-check*
		Boot 2 CPUs under UEFI with a 128 MiB NVMe disk whose serial
		number is _dukovo-test-0_, and run the disk check of a real
		machine on it (*ob image --disk-check*, ADR 0122):
		_/system/tests/posix/disktest --yes-erase dukovo-test-0_ must
		find the disk by its serial number, write its 64 places, read
		them back, measure its transfers and save its report on the
		disk. The kernel's benchmarks run first, Spark mounts no disk
		(*--no-volumes*), and the program then runs the POSIX benchmarks
		and keeps their lines and the kernel's in its report (ADR 0124). The host then builds Linux's side of
		the same program and runs it on the disk's file, which must find
		the report, read back every place and give the benchmarks'
		lines.

	*disk-errors*
		Boot 2 CPUs under UEFI with an 8 MiB SATA disk and an 8 MiB NVMe
		namespace through QEMU's *blkdebug* driver, which fails a read
		of sector 6000 once, and every read of sector 10000 and write of
		sector 12000. _/system/tests/storage errors sda nvme0n1_ reads the
		first, which must come back on its retry, and the others, which
		must end in EIO after five tries each, with a read that reaches
		the failing sector ending short; then reads and writes elsewhere
		must work. The kernel must log each failed request, with the
		NVMe status for the namespace's.
		The kernel must log each recovery of the port, 16 in all, and
		the disk must hold on the host what it held before.

	*disk-health*
		Boot 2 CPUs under UEFI with an 8 MiB SATA disk, NVMe namespace
		and virtio disk, as on a normal boot. Spark must start the
		*diskhealth* service after *consoled*, and it must log that the
		NVMe drive and the SATA disk pass. At the console, *diskhealth*
		must show both passing and the virtio disk keeping no record,
		with exit status 0, and *diskhealth -a* the SATA disk's
		attributes and the NVMe drive's health log (ADR 0157).

	*storage-tools*
		Boot 2 CPUs under UEFI with a 48 MiB virtio disk holding FAT32 in
		a GPT partition and a 128 MiB virtio disk of Btrfs, as on a
		normal boot. At the console, *lsblk* must list the partition and
		the Btrfs disk with their kinds, labels and where Spark mounted
		them; *blkid* their labels and kinds, the GPT and the disk with
		the Btrfs label; and *findmnt* the Btrfs mount's source, kind and
		options and the FAT mount's target, and nothing for a kind no
		mount has, with exit status 1. *fstrim -v* must trim the Btrfs and
		say how much, and refuse the FAT, which does not discard;
		*iostat* must show the Btrfs disk, and its _stat_ count the
		discards. On the host, *btrfs check* must pass on the trimmed
		disk.

	*btrfs*
		Boot 2 CPUs under UEFI with two 128 MiB Btrfs disks that
		*mkfs.btrfs* made of the same files: an NVMe namespace of 4 KiB
		sectors with BLAKE2b, nodes of 4 KiB, metadata once, data
		compressed with zstd and its holes named (*-O ^no-holes*), and a
		virtio disk as it makes one by default (CRC-32C, nodes of 16 KiB,
		metadata twice) but for data compressed with zlib. The files are of
		sizes around the inline and sector limits, sparse, deep and wide,
		with text that compresses, links of both kinds, a FIFO, a name
		that is not ASCII and a subvolume; the host changes a byte of one
		file's second sector on each disk. Radix does not write named
		holes, and the virtio disk is attached read-only (QEMU's
		_readonly=on_), so Spark must mount both read-only, and
		_/system/tests/storage list_ must list every file, directory and
		link as the host made it, with each file's size and FNV-1a hash,
		the damaged file failing with *io*, and every write refused with
		*read_only*. On the host, each disk must be byte for byte as it
		was made.

	*btrfs-write*
		The *storage* test on two 128 MiB Btrfs disks of the *btrfs*
		test's kinds, uncompressed, which *mkfs.btrfs* made holding only
		the file the host writes to FAT disks between the boots. Spark
		must mount both to write; on Btrfs the program also writes
		_grow.bin_, 12 MiB, past the first data chunk, and gives files
		owners, groups and modes, a chown taking a set-user-ID bit away
		and a set-group-ID directory's files taking its group. After
		each boot, Linux's *btrfs check --check-data-csum* must find
		nothing wrong; between the boots, *btrfs restore* must copy out
		every file as written, and none of those renamed or removed,
		and *btrfs inspect-internal dump-tree* must show the owners,
		groups and modes given.

	*btrfs-stress*
		The long filesystem stress run of Phase 10. Boot 4 CPUs under
		UEFI with the *btrfs-write* test's two disks, the NVMe one
		compressing with zstd. _/system/tests/posix/torture_ starts two
		workers on each volume, all at once, which for two minutes make
		random changes, each in a directory of its own: files written
		whole, in part, past their end and appended to, cut and grown,
		saved through a temporary file and a rename, renamed over each
		other and between directories, linked and removed, symbolic
		links made and renamed over each other, and directories of small
		files made and removed, with *fsync*(2) of files and directories
		between. Each worker keeps in memory what its files should hold,
		reads one back now and then, checks everything at the end and
		syncs it. *btrfs check --check-data-csum* must then find nothing
		wrong. Booted again, _torture --check_ works out each worker's
		changes again from the same seed, as many as it made, and every
		file's bytes, size and link count, every symbolic link and every
		directory's entries must be as they leave them; then it removes
		it all, and *btrfs check* must pass once more. The program runs
		on Linux too, where its answers were checked.

	*btrfs-power-cut*
		Boot 2 CPUs under UEFI with a 128 MiB Btrfs disk as *mkfs.btrfs*
		makes one by default. _/system/tests/storage churn_ writes a file,
		syncs it, renames it and syncs the directory, then removes the
		file of eight rounds before and syncs again, saying so after each
		sync, and the host kills QEMU 0 to 1.5 seconds after round 30,
		mid-write. *btrfs check* must find nothing wrong, and as *btrfs
		restore* copies the files out, each file said synced must be
		whole unless said removed, each said removed gone, and any other
		whole or a start of itself. Booted again,
		_/system/tests/storage churned_ must find the same, remove the
		files and write and sync another, and *btrfs check* must pass
		again.

	*btrfs-log*
		Boot 2 CPUs under UEFI with the 128 MiB Btrfs disk Linux left
		with changes in its log of fsyncs alone, which *ob fixture
		btrfs-log* made. Spark must mount it, which replays the log;
		_/system/tests/storage replayed_ must list every file, directory
		and link as Linux listed them after its own replay of the same
		disk, then write and sync a file. The superblock must name no
		log after the boot, and *btrfs check* must find nothing wrong.

	*btrfs-raid*
		Boot 2 CPUs under UEFI with two 512 MiB virtio disks of one
		Btrfs RAID1 *mkfs.btrfs* made, and a third and a fourth of raw
		bytes. Spark must mount it once, from _vda_, leave _vdb_ alone as
		in use and _vdc_ and _vdd_ as holding nothing;
		_/system/tests/storage write_ writes its files. Between the boots
		the host wipes _vdb_'s superblock, as if it were pulled out. The
		second boot must mount _vda_ alone, with the kernel's warning of
		a disk missing, and _/system/tests/storage
		check --no-host-file --quota --replace 2 vdc --add vdd --balance --remove
		1_ must read every byte back, turn simple quotas on (ADR 0170), put
		_vdc_ in the place of _vdb_ (device 2), which the
		kernel rebuilds from _vda_'s copies with none left unmended, add
		_vdd_ (device 3), move every chunk, and take _vda_ out (device 1),
		its chunks moved to the others (ADR 0159), reading every byte
		back after each, and show what the top subvolume's quota group
		counts. After each boot *btrfs check* must find nothing wrong,
		its quota groups' counts among it, given every disk still there,
		and given each of them alone.

	*btrfs-raid-pull*
		Boot 2 CPUs under UEFI with two 512 MiB virtio disks of one
		Btrfs RAID1 *mkfs.btrfs* made, one of which QEMU's blkdebug
		fails, as if pulled out, at a random write: every read, write and
		flush from then on fails with EIO. _/system/tests/storage write_
		must write its files without an error, and the kernel must warn
		that a disk failed and was left out. *btrfs check* must then find
		nothing wrong from each disk alone. The second boot has the disk
		back: the kernel must warn that it missed changes, and
		_/system/tests/storage check --no-host-file --scrub_ must read
		every byte back and scrub, leaving nothing no copy mends. After
		it *btrfs check* must find nothing wrong from both disks, and
		from each alone. A failure names the disk pulled and after how
		many writes.

	*ext4-write*
		The *storage* test on two ext4 disks *mkfs.ext4* made holding
		only the file the host writes to FAT disks between the boots: a
		64 MiB NVMe namespace of 4 KiB sectors with blocks of 4 KiB, as
		it makes one by default, and a 32 MiB virtio disk with blocks of
		1 KiB, smaller than a page. Spark must mount both, as ext4, to
		write. After each boot, e2fsprogs' *e2fsck -fn* must find nothing
		wrong, both on the disk as Radix left it and on a copy whose
		journal *e2fsck* replayed; between the boots, *debugfs* must copy
		out every file as written, and none of those renamed or removed,
		and show the owners, groups and modes the program gave, as on
		*btrfs-write*. e2fsprogs must be installed (*ob doctor* says how).

	*ext4-power-cut*
		The *btrfs-power-cut* test on a 64 MiB ext4 disk as *mkfs.ext4*
		makes one by default: the host kills QEMU after round 30 of
		_/system/tests/storage churn_, mid-write, and on a copy of the
		disk whose journal *e2fsck* replayed, as Linux would at its next
		mount, *e2fsck -fn* must find nothing wrong, and as *debugfs*
		copies the files out, each file said synced must be whole unless
		said removed, each said removed gone, and any other whole or a
		start of itself. Booted
		again, Radix replays the journal itself, and
		_/system/tests/storage churned_ must find the same, remove the
		files and write and sync another, and *e2fsck* must pass again.

	*root*
		Boot 2 CPUs under UEFI from the test image as a USB stick, with
		a copy of it and a Dukovo root partition, as
		*image --installed* makes one, as a virtio disk. Spark must find Dukovo's root on _vda3_,
		mount it again to compress, mount its subvolumes and copy the
		default settings in. _/system/tests/storage root_ checks in
		_/processes/mounts_ that _/system_ is _@system.a_, read-only,
		and the others are on the same disk, that _/system_ refuses a
		file and is root's, whoever made the image, and writes and syncs a file in _/system/settings_,
		_/system/state_, _/applications_, _/users_ and _/shared_.
		Booted again, Spark must add no default settings, and
		_/system/tests/storage rooted_ must read each file back. After
		each boot, *btrfs check --check-data-csum* must find nothing
		wrong in the partition.

	*posix*
		Boot 4 CPUs under UEFI from USB with the lock checker on; Spark
		starts _/system/tests/posix/run_ on a pseudo-terminal (see
		*spark*(8)). It runs every test of the POSIX layer as a shell
		runs a job, in a process group of its own in the foreground:
		the C programs of _userspace/posix/_, on the C library (fork,
		exec, signals, pipes, *poll*, terminals and job control, clocks
		and timers, files and their locks, threads and their
		cancellation, *posix_spawn*, resource limits and *printf*'s
		formats), a program linked dynamically with a library of its
		own and one it opens with *dlopen*, the test of Rust's standard
		library, the C library's own tests and Lua's test suite (see
		*radix-posix*(7)). The case checks that every test passed and
		that the runner exited with 0.

	*oom*
		Boot 4 CPUs with *selftest=oom*: a resource domain's memory limit
		refuses what passes it, and when memory runs out the kernel stops
		an app domain, then a service domain that its supervisor
		restarts, and never a system domain.

	*stack-overflow*
		Boot with *selftest=stack-overflow* and check that the panic
		report names the stack guard page.

	*smep*, *smap*
		Boot with *selftest=smep* or *selftest=smap* and check that the
		page fault is reported as SMEP or SMAP stopping the kernel from
		running, or reading, a user page.

	*microcode*
		Boot an image with a generated microcode file on an emulated
		Intel CPU, and check that the kernel finds the matching update.

	The boot tests that Phases 11, 12 and 13 added next are described
	below, each under its phase. Newer ones have a file each, and
	*dukovo-boot-tests*(7) describes them.

	_Phase 11: hardware support_

	*ntfs*
		Spark must mount two NTFS disks, to write: a 64 MiB NVMe
		namespace of 4 KiB sectors with
		clusters of 4 KiB that *mkntfs* made and *ntfscp* wrote files to,
		and an 8 MiB virtio disk of the volume *ob fixture ntfs-3g*
		filled, with clusters of 512 bytes.
		_/system/tests/storage list --no-write_ must list every file,
		directory and link of both as the host made them: links, a
		junction and absolute links read as on their
		own volume, each hard link as the same file, compressed and
		sparse files byte for byte, and the file marked offline failing
		with *invalid_argument* rather than reading as zeros. Neither
		disk may change, as reading writes nothing. ntfs-3g must be
		installed (*ob doctor* says how).

	*ntfs-write*
		The *storage* test on two NTFS disks *mkntfs* made and *ntfscp*
		wrote files to, which the test writes over: a 64 MiB NVMe
		namespace of 4 KiB sectors, clusters and records, and a 32 MiB
		virtio disk of 512-byte sectors and clusters. Spark must mount
		both to write. After each boot, ntfs-3g's *ntfsresize --info*
		must find each cluster in use held by one file and each file's
		clusters in use, its *ntfsfix -n* must find _$MFTMirr_ as _$MFT_
		begins, and the volume must not be left marked dirty. Between
		the boots, The Sleuth Kit (*fls* and *icat*) must read every file
		back as written, find none of those renamed or removed and none
		in no directory, and the host writes a file of its own with
		*ntfscp*, which the second boot must read (ADR 0237). ntfs-3g and
		The Sleuth Kit must be installed (*ob doctor* says how).

	*usb-ehci*
		Boot with a keyboard and a tablet on QEMU's EHCI controller,
		which has no companions: the keyboard types into the shell, and
		*lsusb -t* shows the bus at 480M with its EHCI driver.

	*usb-ohci*
		Boot with a full-speed keyboard on QEMU's OHCI controller, and a
		mouse behind a hub: the keyboard types into the shell, and
		*lsusb -t* shows the bus at 12M with its OHCI driver.

	*usb-companions*
		Boot with QEMU's ICH9 EHCI controller and its three UHCI
		companions: a high-speed keyboard stays on the EHCI controller
		and types, a full-speed hub is handed to a companion, which
		names the mouse behind it, and *lsusb -t* shows both buses.

; Phase 11's boot tests go above this line.

	_Phase 12: networking_

	*tls*
		Boot 2 CPUs under UEFI from the USB stick, and have Spark start
		_/system/tests/posix/tls-test_ with its network capability
		(ADR 0192). ring's SHA-2, HMAC and HKDF must give their
		standards' answers, its AES-GCM and ChaCha20-Poly1305 seal 36
		messages as OpenSSL does and refuse each with a changed tag, and
		OpenSSL's ECDSA, Ed25519 and RSA signatures must check out.
		rustls must then make 19 handshakes over *lo*, each with the
		version, cipher suite, key exchange group and kind of server key
		asked for, every one TLS 1.2 and 1.3 offer on ring, and carry 4
		MiB each way through one connection; and refuse a certificate for
		another name, from an unknown authority, expired, or without its
		intermediate, and a server of TLS 1.2 alone, ask for and check a
		client's certificate, and not trust the test authority by the
		system's roots. At least 100 root certificates must parse from
		_/system/resources/certificates/ca-certificates.crt_, which
		_/etc/ssl/certs/ca-certificates.crt_ and _/etc/ssl/cert.pem_ must
		lead to.

; Phase 12's boot tests go above this line.

	_Phase 13: security and accounts_

; Phase 13's boot tests go above this line.

	*--case* _name_
		Run only this boot test; repeat the option for more.

	*--shard* _part_/_parts_
		Split the boot tests into _parts_ shares that take about as long,
		and run share _part_: *--shard 2/5* runs the second of five. The
		times come from _tools/xtask/src/test/times.txt_, how long each
		test takes on CI; a test it does not name counts as 40 seconds.
		Tests that install the catalog's bundles are in one share, as the
		first of them in a run packs the bundles, and so are those of
		DukUI's windows, whose programs the first of them builds; tests
		that together take longer than a share are in as few shares as
		hold them. CI
		runs the boot tests in up to thirty-six jobs this way. It needs
		*boot*.

	*--affected* _commit_
		Run only the boot tests that the changes since _commit_ reach, as
		CI does for a pull request (ADR 0421): the changes since HEAD
		left _commit_, with the working tree's changes and new files.
		A change no boot test reads (writing, the lab's tests, the TLA+
		models) adds none; a test's own file in
		_tools/xtask/src/test/cases/_ adds that test; a path that tests
		name in _tools/xtask/src/test/covers.txt_ adds them; any other
		path, and one the kernel, the C library, Spark, the harness or
		CI holds, adds a broad sample of about 26 minutes. When any test
		runs, the smoke tests and every test _covers.txt_ does not name
		run too. It prints each changed file and what it adds. It needs
		*boot*, and goes with *--shard* and *--list*, which then name
		the tests it chose: *ob test boot --affected origin/main --list*.

	*--plan*
		With *--affected*, run nothing: print how many of CI's machines
		the chosen tests need, one for each ten minutes of them by
		_times.txt_ and at most thirty-six, as _parts=_ and _shards=_
		lines for _$GITHUB_OUTPUT_.

	*--list*
		Name every boot test and what it checks, and run none; with
		*--affected*, the tests it chose.

	*--timeout* _seconds_
		Fail a boot test that has not finished after this long. The
		default is 300.

	*--retry*
		Run a boot test that fails once more, and fail it only if it
		fails again. A test that passes the second time is flaky: the
		run passes, the test is shown as *FLAKY*, and
		_out/test/flaky.txt_ names it with why it failed, its first
		serial log kept as _out/test/boot-_name_-first.log_. CI runs
		the boot tests this way and shows each flaky test as a warning
		on the run. It needs *boot*.

*lab* [*--no-build* | *--image* _file_] [*--lab-key* _file_] [*--lab-password* _file_] [*--debug* | *--release*] [_command_ [_options_]]
	Run *dukovo-lab*, the Dukovo Lab's harness (from
	_https://github.com/dukovo-os/lab_), on this tree's tests in
	_lab/tests_ (ADR 0401). For *run* and *ui*, first build the lab image
	as *image --lab* does, and pass it on with this tree's version and
	commit; every other command (*list*, *show*, *machines*, *findings*,
	*send*, *schedule* and the rest) passes through as it is. Each test
	boots the image on one of the lab's machines, QEMU by default, and
	the run leaves a bundle of results, logs and screenshots under
	_~/.local/share/dukovo-lab/runs_. *ob* exits as *dukovo-lab* does: 0
	when every test passed, 1 when one failed, 2 for a bad request or
	test file, 3 when the lab itself broke, 4 when a machine is busy.

	With no _command_, set the lab up and open it: install or update
	*dukovo-lab*, make the lab's key and password if they are missing,
	clone lab-results for sending findings, check QEMU, put in place the
	systemd user timer that starts schedules (*dukovo-lab schedule
	install*), set up the lab network when a machine file names a real
	machine (below), then build the image and open the runner page. Each
	step is skipped once it is done.

	The lab network (ADR 0429) is what a real lab machine, one with
	*driver* "amt", "plug" or "redfish", boots from this PC before each
	fresh boot: *ob* builds the disk writer's kit (_tools/lab-writer_ as
	the init of the pinned Linux of *bench*, with the disk and network
	drivers of most PCs) in _out/lab-writer_ and the network GRUB in
	_out/lab-net_, installs them in _/srv/dukovo-lab_ (each machine file's
	*writer* and *tftp*, under its driver's name), and runs dnsmasq (from
	*dnsmasq-base*) as the system service *dukovo-lab-dnsmasq*, configured
	in _/etc/dukovo-lab/dnsmasq.conf_. dnsmasq answers on the lab card
	alone: the one card holding the lab PC's lab address (*lab_address*,
	_10.77.0.1/24_), which must not carry this PC's default route. It
	serves no DNS, offers no gateway, and gives addresses only to the real
	machines, each its *machine_address* by its *mac*. Installing takes
	*sudo*, asked for only when something changed. When the lab network
	cannot be set up, *ob* says why and goes on, for QEMU's tests.

	*attack* [_test_...] is a name for running the security range. It
	becomes *run* of the *security* category, or of the tests named in it
	(a bare _test_ is one under *security/*), on a freshly built image.
	Those tests probe the machine from an attacker on a private network
	only the two share, reachable from nowhere else: open ports, SSH's
	sign-in and its crypto.

	For *run* and *ui*, also build the Linux kit that the performance
	tests' *bench* steps hold Dukovo to, in _out/lab-linux_, and pass it
	with *--linux*: the Linux kernel *bench* measures against (the one in
	*OB_LINUX_KERNEL* when it is set, else fetched as *bench* fetches it) and an
	initramfs whose only process is _tools/linux-bench_, running the same
	POSIX benchmarks. With *--no-build*, the kit already in _out_ is used.
	When the kit cannot be built, *ob* says why and the performance tests
	skip. A *--linux* given after _command_ is passed on instead.

	Once *ob twins* was run in this checkout (_.cache/linux-twins_ is
	there), also make the toolkit comparison's kit in _out/lab-twins_
	and pass it with *--kit* _twins=DIR_. With *--no-build*, the kit
	already in _out_ is used.

	For *run* and *ui*, also make the browser kit that the web console's
	tests drive pages with (ADR 0510), in _out/lab-browsers_, and pass it
	with *--browsers*: Playwright and axe-core at the versions that
	_lab/browsers/package.json_ pins, installed with *npm ci*, and
	Playwright's Chromium, Firefox and WebKit in the kit's _browsers_
	folder, installed with *playwright install* unless
	*PLAYWRIGHT_BROWSERS_PATH* names engines already. With *--no-build*,
	the kit already in _out_ is used. When the kit cannot be made (no
	*npm*, no network), *ob* says why and the tests with *browser* steps
	skip. A *--browsers* given after _command_ is passed on instead.

	For *run* and *ui*, also pass the console's fonts,
	_kernel/lib/fbcon/fonts_, with *--fonts*, which the *screen* steps
	read the console's text with, and build the install stick and the
	install DVD as *image* and *image --iso* do and pass them with
	*--stick* and *--dvd*, for the installer's tests (those with *boot =
	"stick"* or *boot = "dvd"*). With *--no-build*, the stick and DVD
	already in _out_ are used; with *--image*, neither is built, and the
	installer's tests skip unless a *--stick* or *--dvd* is given after
	_command_. They also pass this tree's *ob* with *--ob*, whose
	*disc-drive* holds the music CD of an audio CD test in the machine,
	as QEMU's own drives hold none.

	*coverage* [*--check*] is *ob*'s own, and runs no test: it prints
	each command, service, console page and API route new since 0.15
	beside the lab tests that cover it, from _lab/coverage.toml_, and
	how many of them have tests. With *--check*, as CI runs it, it
	prints only that count and what falls short, and exits 1 when
	anything does: a command or service the tree has (the manual pages
	of sections 1 and 8, the system's service files, and the catalog
	bundles' commands and services) that _lab/before-phase-16.txt_ does
	not list and that has no entry; an entry with no tests or with a
	test that is not in _lab/tests_; a test that never names what it
	covers, in its file, in a script beside it that it runs as
	_{here}/NAME_ or in the script of its *browser* step; or an entry of
	something the tree no longer has. It also holds each action of the
	web console's API, as _lab/actions.toml_ lists them, to its five
	tests: a Rust module of host tests (*checks*), two boot test cases
	(*route* and *same_as_command*) and two lab tests (*browser* and
	*ansible*), and exits 1 for each that is not in the tree, naming
	the actions that name it. The host test *actions_toml* writes the
	file from the registry; *UPDATE_ACTIONS=1 ./ob test unit* rewrites
	it.

	*canary* _name_ [*--config* _dir_] [*--store* _dir_] is *ob*'s own too: it
	makes the lab machine _name_ a canary of the beta channel (ADR 0784), in
	20 to 40 minutes, in a terminal on the lab PC, which needs KVM, QEMU
	with OVMF, *gh* and *dukovo-lab*. The machine's file must have a
	*driver* that boots it from the lab network ("amt", "plug" or "redfish")
	and its network card's *mac*, and _name_ must be a canary's name, 1 to
	32 of _a-z_, _0-9_ and _-_, not starting or ending with _-_ (it is the
	machine's host name too). It reads the release that the update server
	serves on beta, takes its install stick from _out/release-images/VERSION_
	or downloads it from the release's page on GitHub into
	_out/lab-canary/VERSION_, and checks it as *release publish* does. It
	installs it in QEMU from the stick's serial console entry, onto a blank
	8 GiB disk, with the lab account as the administrator and the hash of
	the lab's password, never the password, in the answers (*install-answers*(5)),
	boots that disk alone, signs in on the serial console, and runs
	*sysupdate channel beta* and *sysupdate canary enrol* _name_. It then
	puts *role = "canary"* in the machine's file and removes its *pool*
	and *spare*, sets up the lab network as plain *ob lab* does, with
	a route out for canaries that takes *sudo* once, puts the canary on
	the update server's list with its key as *release canary add* does,
	which asks for the server's password, and has
	*dukovo-lab run --canary* write the disk to the machine and wait
	until its sign-in shows on the serial console. It then asks the
	update server until it has the canary's first report, about ten
	minutes after the system starts, and stops if the canary is not
	green. It
	updates dukovo-lab first, as plain *ob lab* does, and stops if the
	update fails, and it loads the CPU's KVM module with *sudo* when
	there is no _/dev/kvm_, as after a restart on a PC that blocks the
	module from loading by itself.
	Everything it says goes to the standard error but one line, on the
	standard output, that says the canary has reported. Making a canary
	again enrolls it with a new key, which replaces the one the server
	lists. The serial logs of the two QEMU runs are in
	_out/lab-canary/NAME_.

	For *run* and *ui*, also build the ports and pack the catalog's
	bundles, for the service bundles' tests, and name their folders to
	the tests' host steps: *DUKOVO_LAB_BUNDLES*, _out/bundles_, and
	*DUKOVO_LAB_PORTS*, _out/ports_, whose _PORT/for-lab_ folders hold
	what a port builds for the lab's tests, as the sqlite port's test
	program and scripts. Of the bundles it also makes a catalog of the
	nginx and Python ones, signed with throwaway keys, for the web
	console's test of adding an app, and names its folder,
	_out/lab-catalog_, in *DUKOVO_LAB_CATALOG*. A test that needs one
	skips when the folder is not named, as with *--image*. It also builds
	the test programs the image does not hold, those DukUI's speed is
	measured with, and names their folder, _out/lab/programs_, in
	*DUKOVO_LAB_PROGRAMS*, for the tests that copy them onto the machine. It also makes
	the archives of the images the container tests pull, alpine, nginx
	and postgres, from the boot tests' fixtures, and names their folder,
	_out/lab/images_, in *DUKOVO_LAB_IMAGES*: a machine on the lab
	network, which has no way out, loads them in place of a pull.

	*dukovo-lab* is found on *PATH*, or at *OB_LAB*. The handbook's Lab
	tests chapter shows how to write a test, and its Coverage section
	how an entry is written.

	*--no-build*
		Test the lab image already in _out_.

	*--image* _file_
		Test this image instead of building one. The service bundles'
		tests use the catalog bundles this tree packed already, if any.

	*--lab-key* _file_
		The lab's public key, as *image --lab* takes it.

	*--lab-password* _file_
		The lab's password, as *image --lab* takes it.

*bench* [*--gate* [*--defer-close*]] [*--public* _file_] [*--linux-kernel* _file_] [*--runs* _n_] [*--no-linux*] [*--instructions*] [*--display*] [*--desktop*] [*--shell*] [*--scaling*] [*--from* _file_] [*--summary* _file_] [*--debug* | *--release*]

*bench* *--dukui* [*--gate* [*--main* _file_] | *--bless* [*--why* _text_] | *--runs* _n_ | *--frames*] [*--summary* _file_] [*--debug* | *--release*] [_row_...]

*bench* *--dukui* *--timed* [*--summary* _file_] [*--debug* | *--release*] [_row_...]

*bench* *--dukui* *--since* _tag_ [*--summary* _file_]

*bench* *--dukui* *--keep* _label_ _log_...
	Measure what system calls, IPC round trips, context switches, fresh
	pages, TLB shootdowns, memory copies, files, POSIX calls, changes of
	a screen's picture and a mouse's motions cost on Radix, next to
	Linux.
	Build a test image and boot it in QEMU on 2 CPUs with
	*selftest=bench*, where the benchmark programs of the test image time
	the cheapest system calls (an unknown number, which only enters and
	leaves the kernel; a yield; a capability method; 64 random bytes), a
	switch between two programs, a fresh page made, mapped, written and
	given back, a page unmapped while its address space runs on the other
	CPU, a copy between two 32 MiB buffers, round trips between two
	programs over an endpoint, a notification, a shared-memory channel and
	a ring, with both on one CPU and on two, three of the system calls
	and endpoint round trips (a pair of programs on each CPU) on both CPUs
	at once, and a file opened and closed, its status, and 4 KiB read
	from and written to it, on a tmpfs. Then boot it again, with Spark
	running the POSIX benchmarks, a C program on the C library
	(_userspace/posix/bench.c_): *fork*(2) and *waitpid*(2), a program
	run with *execv*(3), a pipe's throughput, a signal to itself,
	*poll*(2), futex round trips through semaphores between two
	threads, and between two processes in shared memory, on one CPU and
	on two, reads and writes of 4 KiB, 64 KiB and 1 MiB of a virtio
	disk, _vda_ on both systems, a file on this machine, and of an SD
	card, a file too, in QEMU's _sdhci-pci_ reader, _mmcblk0_ on both,
	and reads of 64 KiB and 1 MiB of a disc, a file too, in a DVD drive
	on the AHCI controller, _cd0_ on Radix and _sr0_ on Linux. A third
	boot, on the same machine with a virtio graphics card of 1024 by 768
	beside its VGA card and a virtio mouse, runs *display-test cost*: a
	change of a screen's picture checked, left to wait for the beat and
	shown at once, 64 by 64 pixels of it shown, and the pointer moved,
	on the firmware's framebuffer and on the virtio card; then 400
	motions of the mouse, which *ob* sends through QEMU 5 ms apart, each
	from the time its interrupt stamped it with to the program that
	waited for it having read it. The kernel counts what it does for
	each of these rows too. Under KVM, *ob* also asks QEMU what the
	host counted for each system's virtual machine while the motions
	were sent (QMP's *query-stats*: exits from the virtual machine and
	why, halts, interrupts given), and the report says it for each
	motion on both systems: an exit costs far more than the
	instructions around it, and the kernel's own counts show only the
	exits it knows it asks for.

	Then boot Linux in a virtual machine set up the same way, with
	_tools/linux-bench_ built as a static program and run as its only
	process, which times the closest Linux operations (*getppid*(2),
	*sched_yield*(2), *fcntl*(2), *getrandom*(2), *mmap*(2) with a
	first-touch fault, *mprotect*(2), the same copy, and round trips over
	pipes, eventfds, futexes and Unix sockets, pinned the same way, pipe
	round trips with a pair of threads on each CPU at once, the same file
	calls on a tmpfs, and last the same POSIX benchmarks, built from the
	same file with this machine's C library, with the same disk, card
	and disc opened with *O_DIRECT*). It boots once more on the machine
	with the virtio card and the mouse, with a VESA mode of 1280 by 800
	so that its _simpledrm_ driver has the firmware's framebuffer, for
	*linux-bench --only display*: an atomic commit checked and made,
	*DIRTYFB* of 64 by 64 pixels and a pointer move on its DRM cards, by
	the time that passed, or for a commit and a *DIRTYFB* on the virtio
	card, which its driver holds for a frame, by the calling thread's
	processor time, and the same motions read from the mouse's event
	device (ADR 0709). A boot of either system that
	does not say those sizes for its two screens fails. This
	Linux boots with its default protections against CPU vulnerabilities,
	as Radix does. Under KVM, Radix and this Linux are measured
	three times in turn, and each operation counts its fastest run on
	each side. Last, run _tools/linux-bench_ on this machine too, for
	reference.

	The report gives Radix, Linux in the virtual machine, their ratio and
	this machine's Linux side by side, with what the kernel did per
	operation (switches, timer writes, interrupts sent, halts, polls). It
	is printed and written to _out/bench/report.md_, and the numbers to
	_out/bench/results.json_. _docs/design/ipc.md_ says how each is
	measured.

	The *lx_* rows are one static Linux program, _tools/linux-bench_
	with *--only linux*, run on both systems: in the Linux virtual
	machine as the other rows are, and on Dukovo under *linux run*, in a
	machine of its own that boots like the *linux-view* boot test's:
	alice installs the Linux base, copies the program to her home and
	runs it (_tools/xtask/src/test/linux_bench.rs_). A row is held to
	parity once a run has shown Radix at 1.00 of Linux or better; until
	then it is reported with its ratio and marked as not gated yet. The
	*ct_start* and *ct_exec* rows are a container's cost: *hull run* of
	busybox's *true*, from create to exit, and *hull exec* of *true* in a
	running container, against *runc*, or *crun* if there is no *runc*, on
	this machine's Linux with the same bundle (busybox's image, from the
	pinned layer of _tools/xtask/src/test/containers-fixtures.toml_),
	which is the report's Linux (host) column: the virtual machine has no
	container runtime. The *ct_tcp_segment* and *ct_tcp_carried* rows time
	a 64-byte request and its response on one TCP connection, averaged over
	20,000 exchanges, of _pingpong_, a small static C program that *ob*
	builds: between two containers on one segment of Hull's network on
	Dukovo, and between two network namespaces joined by a veth pair on
	Linux; and from a container to the benchmark program's own server at the
	segment's gateway on Dukovo, and from a network namespace through
	*pasta*, or without it a veth pair, to a server on this machine's
	network on Linux. The *ct_podman_run* and *ct_nginx* rows are Podman's:
	*podman run --rm busybox true* from the command to its exit, and one
	request for the page of nginx in a container through a published port,
	which *serverbench --http* (_userspace/posix/serverbench.c_, the HTTP
	driver of the server benchmarks) drives on 8 keep-alive connections.
	They run on Linux under Podman with *crun*, in folders of their own,
	from the same OCI archives of busybox's and nginx's images, and nginx has
	the same settings (the image's page, no access log, no limit on the
	requests of a connection). Dukovo's side of the six is the benchmark
	program run with *--containers* (_userspace/posix/bench.c_), as alice,
	on a machine that *ob* boots for it with Podman's bundle installed from
	a disk of the images, _pingpong_ and the bundles' files
	(_tools/xtask/src/test/container_bench.rs_); it takes minutes, runs
	under KVM only and is left out of *--instructions*. A side that cannot
	be measured, a machine with no *runc* or *crun*, no *podman* and *crun*,
	or no user namespaces without root, or a Dukovo that does not run a
	container, gives no number for its rows and says why, and the report
	shows the other side alone. They are not gated yet. Use KVM: without
	it QEMU emulates every instruction, the Radix numbers measure the
	emulator, the Linux virtual machine does not run, and the boot takes
	minutes. CI runs *ob bench --gate* on every merge, and on every
	pull request whose changes reach what it measures (*--affected*),
	and shows the report in the job's summary.

	*--gate*
		Fail if any operation was not measured on both systems, or Radix
		takes longer than Linux in the virtual machine at any of them:
		the performance gate of the plan. While an operation is over,
		boot again the machine that measures it on Radix's side, and
		then the Linux virtual machine, up to four more times, each
		operation keeping its fastest run. The other machines' operations
		keep the runs they had on both sides, so every operation has as
		many runs on Radix as on Linux.

	*--defer-close*
		With *--gate*: when every operation still over the gate is within
		1.10 times Linux's time, name them in _out/bench/close.txt_ and
		pass. CI then runs *ob bench --gate* again on another runner, and
		that run's verdict is the gate's: a host that slows one side of
		an operation in every run on one machine cannot fail a pull
		request, and a loss of a few percent, which is on every machine,
		still does. An operation further over, or not measured, fails at
		once.

	*--affected* _commit_
		Measure nothing: print whether the changes since _commit_ reach
		what CI's benchmark jobs measure, as _bench=true_ or
		_bench=false_ for _$GITHUB_OUTPUT_, and on the standard error
		each changed file and why it does or does not (ADR 0926). A
		file the kernel, the C library, Spark, the harness or CI holds
		reaches them, and so do the benchmark programs, the Linux layer,
		ports and container runtime of their rows, the parts of *ob*
		only the benchmark jobs run, and a file no boot test names.
		Writing, the lab's tests, a boot test's own file and a file only
		the boot tests that name it read do not. The changes are those
		*test boot --affected* takes. CI runs the benchmarks for a pull
		request when they reach them.

	*--linux-kernel* _file_
		The Linux kernel to boot instead of the baseline. Without it,
		*ob* uses *OB_LINUX_KERNEL*, else the pinned baseline: one
		release of the generic kernel that a default install of Ubuntu
		26.04 LTS boots, named in _tools/xtask/src/baseline.rs_. *ob*
		fetches its two packages once into _.cache/linux-baseline_,
		checks their SHA-256 and unpacks them there with *dpkg-deb* and
		*depmod*, without installing them, so that every machine and
		every run holds Radix to the same Linux (ADRs 0290 and 1000).

	*--runs* _n_
		Measure Radix and the Linux virtual machine in turn _n_ times
		instead of three, keeping each operation's fastest run. Without
		KVM there is always one run.

	*--public* _file_
		Measure for dukovo.org's performance page and write the result
		file to _file_, in the format of _docs/performance/README.md_.
		Each run boots every machine but the containers' and is kept
		whole, both sides of it, nine runs unless *--runs* says otherwise;
		no run is measured again because a row is slower. A run whose two
		sides took more than 2% apart for one CPU cycle ran at different
		clocks, and is named in the file with the reason and replaced by
		another, up to twice the runs in all, after which *bench* fails.
		The report then shows the kept runs alone. It needs KVM and the
		pinned Linux, so it takes no *--gate*, *--linux-kernel* or
		*OB_LINUX_KERNEL* (ADR 1001).

	*--no-linux*
		Skip both Linux baselines.

	*--instructions*
		Count instead of time: boot Radix under QEMU's instruction
		counting (*-icount shift=0,align=off*, no KVM), where each
		instruction moves the guest's clock by a nanosecond, so each
		benchmark gives the user and kernel instructions an operation
		took, the same on every machine. The kernel is given
		*norandmaps* (*dukovo-boot*(7)), so that programs' memory is in
		the same places every run. The report goes to
		_out/bench/instructions.md_; no Linux runs. With *--gate*, fail
		if an operation on one CPU takes more instructions than its
		budget (*BUDGETS* in _tools/xtask/src/bench.rs_: what it took
		when the budget was set, plus a tenth), or if a motion of the
		mouse sends more than 0.1 interrupts to another CPU
		(*EVENT_LIMITS*, ADR 0710): the kernel counts them, and a
		reader woken on a CPU that slept counts few instructions more
		and takes several times as long. CI runs
		*ob bench --instructions --gate* on every pull request and every
		merge, so a longer hot path fails there even when the timings are
		noisy.

	*--display*
		Measure the display and input rows alone: Radix's boot with the
		virtio graphics card and mouse, and Linux's, _n_ times each as
		*--runs* says, for work on those rows. Nothing else is built or
		booted, nothing is gated, and the report, with the kernel's
		counts and the host's, goes to _out/bench/display.md_ and
		*--summary*'s file. It takes *--runs*, *--no-linux*,
		*--linux-kernel* and *--summary*.

	*--dukui*
		Count what each step of DukUI's apps costs instead (ADR 1050):
		a key typed, a list scrolled, an app started. The test image
		boots on one CPU under QEMU's instruction counting, with a
		screen of 1280 by 800, and *dukui-speed* runs each row in the
		window server there. The report goes to _out/bench/dukui.md_
		and the counts, in the budgets' form, to
		_out/bench/dukui-counts.toml_. With rows named, only those run.
		*--gate* fails when a count is over its budget in
		_userspace/programs/dukui/dukui-speed/budgets.toml_, and with
		*--main* _file_, the _dukui-counts.toml_ of a run on main,
		passes what main already is over by itself. *--bless* writes the
		counts as the budgets, and needs *--why* _text_ to raise one.
		*--runs* _n_ boots _n_ times and says how far each count spreads.
		*--frames* lists every frame of the steps, with when each part of
		it was done, in _out/bench/dukui-frames.txt_. CI runs
		*ob bench --dukui --gate* for a change to what the rows run.

		*--timed* measures the rows by the clock instead, in a virtual
		machine under KVM on 4 CPUs, with a screen of 1920 by 1080 and
		with one of 3840 by 2160 at scale 2. The report,
		_out/bench/dukui-timed.md_, has the two beside each other, with
		times in milliseconds. Nothing is gated, and without KVM it
		refuses to run.

		*--since* _tag_ measures nothing: it says how each budget moved
		since the release _tag_, which rows came and went, and why
		budgets were raised, from the budgets file as git has it. Then
		it says how the lab's numbers did, those of _docs/dukui/speed_.

		*--keep* _label_ _log_... measures nothing: it writes what the
		logs of the lab's runs on one machine say into
		_docs/dukui/speed/label.json_, with this checkout's version and
		commit, so run it in a checkout of what they measured.

	*--desktop*
		Measure the desktop's everyday work alone (ADR 0724): a second
		with nothing moving, a frame of a window drawn anew, a key on
		its way from the driver to a program, and a window moved and
		resized with the mouse. Dukovo runs *desktop*(1), and Linux runs
		labwc drawing with pixman, each with the same program in it
		(*window-test cost*) on a machine with a virtio graphics card,
		keyboard and mouse. The key's rows are timed by the program; the
		others are the time the host's processors ran the machine's CPUs
		for the step, less what they run with nothing moving. Dukovo's
		desktop then moves the window once more with its frame of glass
		(ADR 0879), a row Linux has no number beside. The Linux
		desktop is 83 of Ubuntu's packages, pinned in
		_tools/xtask/src/linux_desktop.pins_ and fetched once into
		_.cache/linux-desktop_, which takes *dpkg-deb*; *--no-linux*
		measures Dukovo alone and fetches nothing. Nothing is gated, and
		the report goes to _out/bench/desktop.md_ and *--summary*'s file.
		It takes *--runs*, *--no-linux*, *--linux-kernel* and
		*--summary*. Without KVM both systems are measured once and the
		numbers are QEMU's emulation.

	*--shell*
		Boot nothing: time *nukesh*(1) next to bash on this machine
		(ADR 0266). Each runs interactively under *script*(1) with an
		empty home, and the report gives the fastest of 20 starts to the
		first prompt and of 100 round trips of *true* and Enter to the
		next prompt, with their ratio, in _out/bench/shell.md_ and
		*--summary*'s file. It is a report, not part of *--gate*.

	*--scaling*
		Time only how opening and closing files scales: boot Radix and
		then Linux, in the same virtual machine, on 4 CPUs, where the
		POSIX benchmarks run with *--scaling*: 1, 4 and 8 workers,
		threads of one process and then processes of their own, open and
		close a file each, in a tmpfs directory each, all at once. The
		report, in _out/bench-scaling/report.md_ and *--summary*'s file,
		gives, on each side, the time from the workers' common start until
		the last of them is done, per open and close, the two sides'
		ratio, and each side's time over one worker's. With
		*--gate* it fails unless Radix's time is at most Linux's on every
		row, measuring both again (up to 6 more runs) while one is over;
		CI runs it so after the benchmarks.

	*--from* _file_
		Measure nothing, and report the numbers of a real machine
		instead: Dukovo's and Linux's, which the disk check measures on
		it in turn (*image --disk-check*, ADR 0124) and Linux's side
		saves as _dukovo-bench.txt_, given as _file_. Each row compares
		Dukovo with Linux on the same machine, and the report gives the
		processor's clock on each. It is printed and written to
		_out/bench/machine.md_. A real machine's numbers are a check,
		not a gate, so *--from* takes no other option but *--summary*.

	*--summary* _file_
		Also append the Markdown report to _file_. CI passes
		*$GITHUB_STEP_SUMMARY*.

	*--debug*, *--release*
		As for *build*.

*twins* [*--quick*] [*--framebuffer*] [*--rows* _row_,...] [*--toolkits* _name_,...] [*--linux-kernel* _file_]

*twins* *--kit* _dir_

*twins* *--pins*
	The toolkit comparison: the counter, Notes and the editor written in
	GTK 4, Qt 6 Widgets and Electron (_tools/twins_), each drawing on the
	CPU under labwc, with the timed rows of *bench* *--dukui* played on
	them on Linux. Puts a tree together from packages of Ubuntu 26.04,
	pinned in _tools/xtask/src/linux_twins.pins_, and Electron's release,
	pinned too, into _.cache/linux-twins_, and builds the GTK and Qt twins
	against it with the host's compiler. It takes *dpkg-deb*, *unzip*,
	*gzip*, *make*, *pkg-config*, a C and a C++ compiler,
	*glib-compile-schemas* and *depmod*, and fetches about 500 MB the first time. The tree boots as an
	initramfs on the pinned Linux kernel of *bench*, whose init is
	_tools/linux-bench_; _tools/twins/drive_ makes a keyboard and a
	pointer through _/dev/uinput_, puts *wire-times* between each twin and
	labwc, and prints a line for each number, such as
	_SPEED typing.gtk wire_median 1200000 ns_, or _SPEED-FAILED_ with the
	reason for a row that could not be measured. Without *--kit* it then
	runs in QEMU with 4 CPUs, 4 GB and a virtio screen of 1920 by 1080,
	and keeps the console in _out/twins/serial.log_. Without KVM the
	numbers are of the emulator and mean nothing.

	*--quick*
		A few steps of each row, small files and short rests, to see
		that every row runs.

	*--framebuffer*
		Boot with UEFI on a standard VGA card with no driver but the
		firmware's framebuffer, as a lab machine's screen is.

	*--rows* _row_,..., *--toolkits* _name_,...
		Only these rows, or these toolkits (_gtk_, _qt_, _electron_).

	*--linux-kernel* _file_
		Boot this kernel instead of the pinned one, with its modules
		as *bench* finds them.

	*--kit* _dir_
		Only make the folder that *dukovo-lab* boots: the kernel, the
		initramfs and _kit.toml_.

	*--pins*
		Make the pinned list again from the names in
		_tools/xtask/src/linux_twins.names_ and the archive's index.

*soak* [*--hours* _n_] [*--summary* _file_] [*--debug* | *--release*]
	Run an installed system under a mixed load for hours or days, and
	check that what it uses does not creep (ADR 0427). Build an
	installed system's test disk, as *test* does for *installed-uefi*,
	boot it in QEMU on 2 CPUs with 1 GiB of memory and a virtio network
	card on QEMU's user network, and run rounds of load from the shell
	on tty1 until the time is up. Each round writes 128 MiB of random
	bytes to a file in _/shared_, copies it, compares the two and
	removes them, runs 300 programs one after another, takes 32 MiB
	from a program of this machine's over the network, and then gives
	the memory in use (neither free nor the page cache) and the space
	_/shared_'s filesystem uses. Each round is a line of
	_out/test/soak/rounds.csv_.

	A round whose files differ, whose programs stop, or whose bytes do
	not all come fails the soak at once, as does memory in use past
	twice the first round's. At the end the last quarter of the rounds
	is held to the second quarter, after the caches have warmed: the
	memory in use may grow by a twentieth of it or 8 MiB, whichever is
	more, and the disk space used by 64 MiB. Releases soak for seven
	days on the lab's PC; CI soaks for five hours each week
	(_.github/workflows/soak.yml_).

	*--hours* _n_
		How long the load runs, from a fraction of an hour to 720.
		The default is 168, seven days. A verdict needs at least 8
		rounds.

	*--summary* _file_
		Also append the Markdown report to _file_. CI passes
		*$GITHUB_STEP_SUMMARY*.

	*--debug*, *--release*
		As for *build*.

*catalog* *key* *yubikey* [*--serial* _n_] | *key* *new* _file_ _name_ [_role_]... | *root* [*--days* _n_] | *sign* [*--days* _n_] [*--remove* _path_]... [*--renew*] [*--next-build* _id_]... [*--rebuild-reason* _text_] [*--yes*|*--preview*|*--expect* _digest_] [_bundle_]... | *withdraw* _id_ _version_ *--kind* *broken*|*malicious* *--reason* _text_ [*--yes*|*--preview*|*--expect* _digest_] | *publish* | *status* [*--json*] | *server* *setup* [*--dukovo*] | *deploy* | *check* [_url_] | *verify* | *pr* | *rollout* (*pause* _id_ _version_ _reason_ | *resume* _id_ _version_)
	Make and sign the catalog's TUF repository in _catalog/_ (ADR 0381),
	with catalog-repo, which ob builds for this machine. Every command
	takes *--key* _file_, an Ed25519 secret key that signs in place of a
	YubiKey: the update server's online key, or a test's.

	*key yubikey* adds to _catalog/keys/_ the ECDSA P-256 key in slot 9c
	(Digital Signature) of a YubiKey, the only one plugged in or the one
	*--serial* names, to sign for root and targets. The key is made on
	the YubiKey with *ykman*, as _catalog/README.md_ says, and its secret
	half never leaves it. *key new* makes an Ed25519 key, its secret half
	in _file_, readable by its owner alone, to sign for the roles named,
	snapshot and timestamp by default.

	*root* signs the next root from the keys in _catalog/keys/_, each
	role signed for by any one of its keys, with every YubiKey plugged in
	that holds a root key of the old root or the new one; it is good for
	a year. *sign* builds the ports, the wheels and then the ports of
	Python applications, which are built on the wheels (ADR 0936), and
	packs the bundles as *ob ports* does, then lists what
	changes in targets, the bundles in _out/bundles/_, or those named,
	and the paths
	*--remove* takes out, asks, and signs the next targets with one touch
	of a YubiKey, good for half a year. A bundle's ID and version, once
	signed, are never signed again as other bytes: a bundle whose version
	the targets list already, packed again as other bytes, is not an
	error but is kept as signed, listed on a line that starts with *=*,
	and the rest of the batch is signed. The new bundles wait in
	_out/catalog/store/_. Each target lists the names of its bundle's
	commands as *custom.commands*, and no word, a short name (the last
	part of an ID) or a command, may belong to two IDs (ADR 0931): a
	clash is refused before anything is asked, naming the word and both
	IDs. A target signed before lists its commands once its bundle is
	in _out/catalog/store/_. A batch never adds a path the targets list,
	as a published file never changes: that is refused too ("PATH is
	listed already, and a published file never changes").

	A pack of a listed version is compared with the newest build the
	targets list of it, file by file, by the signed _files.sha256_
	lists, which are read from _out/catalog/store/_; the SBOM is left
	out, since it holds the packing time, and the manifest counts only
	when it differs in more than its version. A *=* line says which of
	three it is:

	_= PATH: packed again with the same files; nothing to publish_
		The bytes differ, as they do after any commit, and the
		files do not. Nothing is to be done.

	_= PATH: packed again with other files (bin/rg); --next-build ID publishes them as 15.2.0_2_
		The files named differ: it is a rebuild, for instance after
		a fix to the C library. *--next-build* publishes it.

	_= PATH: packed again as other bytes; the signed bytes are not in the store, so the files were not compared; --next-build ID publishes them as 15.2.0_2_
		The signed bytes are not in _out/catalog/store/_, as on a
		checkout that did not sign them, so the files are not
		compared. Publish it only when the files are known to
		differ.

	*--next-build* _id_
		Publish the recipe version of _id_ as its next build, with
		*@*_line_ after the ID of a line's bundle, such as
		_org.nodejs.node@26_. After
		*ob ports* packs everything, ob packs the version of each
		named _id_ again as one past the newest build the targets
		list of it, a withdrawn build counted so that no number is
		given twice, and the builds of the ID and of its lines
		counted together, as their files share names (ADR 0937),
		as _out/bundles/ID-VERSION_N.dkv_, with the
		reason in _ID-VERSION_N.reason_ beside it. The build is
		_VERSION_N_, with N from 2 to 9999 (*manifest.json*(5)).
		Packing a bundle removes the other versions' _.dkv_ and
		_.reason_ files of the same ID, and of the same line for a
		line's, from _out/bundles/_. May be
		given again for each _id_. Needs *--rebuild-reason*, and is
		refused with *--expect*, *--renew* or a bundle named. It
		fails with "no port packs ID", with "ID VERSION is not in the
		catalog: it publishes as a new version, without --next-build"
		when the targets list no such version, and with "ID VERSION
		has had its last build, 9999".

	*--rebuild-reason* _text_
		Why the builds are made: one line of at most 200 bytes,
		which computers show where they offer the update. It is
		written to each _.reason_ file, and the target records it as
		*custom.rebuild.reason*. *sign --expect* _digest_ afterwards
		needs nothing more: catalog-repo reads the _.reason_ file.
		A build whose files are the same as those of the version it
		rebuilds is refused ("PATH has the same files as 15.2.0,
		which is signed: nothing to rebuild"), and so is one with no
		reason file.

	A rebuild is listed as _+ PATH (ID 15.2.0_2, N bytes, publisher
	verified, rebuild of 15.2.0: bin/rg): REASON_, or with _rebuild of
	15.2.0 (files not compared)_ when the files were not compared.

	*publish* signs a snapshot and timestamp
	with the online key and lays out what the update server serves in
	_out/catalog/site/_, every file by its version or SHA-256, then reads
	it all back as a new computer would. *status* says each role's
	version and expiry, and warns a month before. The YubiKeys need
	yubikey-manager (the *yubikey-manager* package on Debian, Ubuntu and
	Linux Mint) and the system's Python.

	*sign --renew* signs the targets again as they are, with no bundle
	read and none taken out, to renew their expiry; it packs nothing, and
	is refused when a bundle is named or *--remove* is given.

	*sign* also signs the catalog's Python packages (ADR 0916): it builds
	the wheels as *wheels* does, after the ports, and signs those
	_out/wheels/wheels.json_ lists that the catalog does not, into the
	targets role *python*, which the targets delegate to their own keys,
	with the sdists in _target/wheels/sources/_ that a package under a
	license of the GPL's family publishes beside its wheels, and, when
	its recipe has patches, one file of them beside each sdist,
	_python/sources/STEM.dukovo-patches.tar_, signed in the same role
	(ADR 0934): the sdist alone is not the Corresponding Source of the
	wheel Dukovo built from it. It leaves with the sdist and the wheel,
	as the sdist does. A batch that
	changes them signs _catalog/metadata/python.json_ too, with the same
	YubiKey in the same session (*tools/yubikey-piv.py sign* _SERIAL_
	*--messages 2*): one PIN, and a second touch. A wheel built again as
	other bytes is kept as signed, on a line that starts with *=*.
	*--remove* _python/FILE_ takes a wheel out, for good: an sdist leaves
	only with the wheels built from it, and
	_catalog/metadata/python-removed.json_ keeps each path taken out with
	the SHA-256 it was signed as, which is never signed again, whatever
	its bytes, as the server and every cache keep the file; a wheel built
	again after it left needs a new version. _python.json_ is good for
	twice the targets' days, and is signed again by *--renew*, and by any
	batch when it would expire before the new targets do, or within 30
	days. The plan of a batch that signs the role is of format 2, with a
	*python* object: the role's version it follows and makes, each wheel
	or sdist added (its project, version, tags, the versions of Python it
	takes, length and SHA-256), taken out or built again (and whether it
	was taken out before), and whether it is renewed; the digest covers
	it, and the SHA-256 of the _targets.json_ and _python.json_ the batch
	follows, so that *--expect* refuses a batch whose metadata changed
	since its plan. Any other plan is of format 1.

	*--preview* lists the change, writes the plan to
	_out/catalog/plan.json_ and prints a line saying which targets
	version would be signed and until when, then *Plan:* and the plan's
	absolute path as the last line. It signs nothing and looks for no
	key, and takes no path of its own in ob. The plan is a JSON file of
	the action (*sign*, *renew* or *withdraw*), the targets version it
	follows and makes, the keys that may sign, each bundle added (with
	its length and SHA-256), taken out, newly marked as verified or
	withdrawn, the versions kept as signed, and a *digest*: the SHA-256,
	in 64 lower-case hex digits, of what signing would write, which
	leaves out the clock (the expiry and a withdrawal's time) and the
	kept versions. *--expect* _digest_ lists the batch again and signs it
	with no question only if its digest is _digest_; otherwise it fails
	with "prepare again", before any key is looked for. Only one of
	*--yes*, *--preview* and *--expect* may be given. *sign* packs the
	ports first only when no bundle is named and neither *--renew* nor
	*--expect* is given, since packing again could change what was read.
	*sign* also refuses a bundle whose bytes changed after the list was
	made.

	A rebuild is an added bundle in the plan with *change* *"rebuild"*,
	*replaces* (the version it rebuilds), *files* (the files that
	differ, or null when they were not compared) and *reason*. The
	format of the plan and the digest are as for any batch.

	Before *sign* or *withdraw*, ob reads what the update server serves,
	and refuses, with "this checkout is behind; pull main first", when it
	serves a newer targets or root version than _catalog/_ holds; a
	server it cannot read is warned of, and signing goes on offline.

	*withdraw* pulls a version the targets list (ADR 0593). _id_ is the
	bundle's full ID as its target has it, which is _ID_@_LINE_ for a
	bundle with a line, and _version_ is the version. It lists the
	change, asks, and signs the next targets with a YubiKey as *sign*
	does, with the target's custom field *withdrawn* set to the *--kind*,
	the *--reason* (one line of at most 200 bytes) and the time now; the
	target stays listed. A deploy then sends it to the server. It
	refuses a version no target lists, and one withdrawn already as the
	same kind or a worse one: a malicious withdrawal is never made
	broken again, but a broken one may be made malicious. Computers keep
	what they read of it for good and leave that version; *bundle*(1)
	says how.

	The update server (ADR 0382) is reached with *ssh*(1) as
	*$OB_UPDATE_SSH*, by default _updates.dukovo.org_, with the login
	of whoever signs: the signed bundles exist only on that computer.
	Only *ssh*, *sh* and *tar* need be on the server, which may be an
	Ubuntu one or a Dukovo one. *server setup* copies
	_tools/update-server/_, catalog-repo and system-release, built for
	release, to _~/dukovo-update-server/_ there and runs its _setup.sh_
	through *sudo*(8), which installs Caddy to serve the catalog and the
	system's releases over https, makes the server's online keys the
	first time, and lets that login deploy. With *--dukovo* it copies
	_tools/update-server/dukovo/_, the scripts they run and a catalog-repo
	built for Radix instead (Dukovo's image has system-release already),
	and runs _dukovo/setup_ through *elevate*(8), which asks for the
	password: it installs nginx from the catalog, asks *certd*(8) for the
	host's certificate, and makes the server's jobs services of Spark
	with the online keys as their secrets. Either way it then writes the
	catalog's online key's public half to _catalog/keys/online.json_, for
	the next root to list, and the system releases' to
	_releases/keys/online.json_ (see *release*), and fails if a different
	one is there. It can run again, to update the server. *deploy* sends
	_catalog/keys/_ and _catalog/metadata/_ whole, as one *tar* stream
	that replaces the folders the server held, and the signed bundles and
	Python packages in _out/catalog/store/_ that the server does not hold
	yet, which it is asked for by name, as others; the server serves each
	Python package by its name too, under _python/_, where pip's links
	point, and publishes them with its
	online key, or keeps what it served and says why, and takes the
	files that deploy added back out of its store, for the next deploy
	to send again (ADR 0937); then *deploy*
	checks what the server serves. The server signs the timestamp again
	every six hours, and the snapshot when it has two days left. Each day
	it also fetches OSV's advisories and signs the list of the bundles'
	known flaws with the online key, which the targets delegate that list
	to (ADR 0389); so *sign* needs _catalog/keys/online.json_. *check*
	reads a catalog served at _url_, by default
	_https://updates.dukovo.org/catalog/_, as a new computer would, from
	the first root in _catalog/metadata/_, and fetches every bundle and
	Python package, each Python package by its name under _python/_ too;
	the one that *deploy* ends with is the same, so none is needed after
	it.
	*status* lists the roles' versions and expiry, the keys and the
	bundles that *sign* would add; with *--json* it prints the same as
	JSON, and the bundles in _out/bundles/_ not yet signed, as *unsigned*
	with *added* (each next build among them with *change* _rebuild_, the
	build it *replaces*, its *files* and its *reason*, as a plan has it),
	*removed*, *verified* (publishers newly marked) and
	*rebuilt* (versions packed again as other bytes, each with *files*,
	which is _[]_ when the files are the same, the files that differ, or
	null when they were not compared, and *next*, the build
	*--next-build* would give it), *wheels* (the wheels and sdists of
	_out/wheels/_ not yet signed), *wheels_rebuilt*, *wheels_taken_out*
	(wheels built again under a path taken out before) and
	*wheels_error*, why the wheels could not be read, or null, for Dukovo
	Ops. *served* of catalog-repo, which *updates status* runs, reads
	what the server serves without fetching the bundles, and lists a
	delegated role the client refuses under *refused*, with whether it
	expired.

	*verify* checks _catalog/_ offline, as a computer checks what it is
	served: every root from the first signed by its own keys and by the
	one before, the targets signed by the newest root's keys and not
	expired, and every target under the path its ID and version give;
	and _python.json_, when the targets delegate the role, as they must
	when there is one, signed as they delegate it, not expired, and each
	wheel listed as its name says. It prints one line, such as _catalog:
	root 1, targets version 2 signed by c81a7cbb…, 9 bundles, good until
	2027-05-20_, with the number of wheels after the bundles' when there
	are any, and exits 1 with the reason otherwise. CI runs it on every pull request (ADR 0594).
	*since* of catalog-repo lists what the targets changed since those in
	a file.

	*pr* records in a pull request what *sign* signed and *deploy*
	published (ADR 0594). It runs *verify*, fetches _origin/main_, takes
	the files of _catalog/keys/_ and _catalog/metadata/_ that differ from
	main's, and refuses when _catalog/_ is older than main, when a
	version main holds has other bytes, or when the update server does
	not serve what _catalog/_ holds. It builds one commit on _origin/main_
	in an index of its own, signed off with *git config* *user.name* and
	*user.email*, and pushes it, never forced, as _catalog-targets-N_ (or
	_catalog-root-M_ when only the root changed); a branch of that name on
	GitHub with no open pull request is refused. It opens the pull
	request with *gh*, which must be installed (*sudo apt install gh*) and
	signed in (*gh auth login*), and turns on auto-merge, squashing; when
	the repository refuses that, it says to merge when the checks pass. An
	open pull request of that branch is reported, not opened again. An
	older open catalog pull request is named in the new one and not
	closed. HEAD, the branch and the working tree are never touched; only
	the signed files are staged, so that the next *git pull --ff-only*
	takes main's copies. The last two lines are *Targets version N is
	live, and this pull request records it:* (*this open pull request*
	when one was open) and its URL. With nothing differing from main it
	prints *catalog/ is main's: nothing to propose* and succeeds.

	The newest version of each bundle goes out to computers in waves
	(ADR 0544), as a system release does (*release*): the targets
	delegate the role *rollout* to the online key, for the paths
	_rollout/ID/VERSION.json_ and no others, so the next *sign* puts the
	delegation in; a catalog signed before it has no waves, and every
	computer takes its updates as it did. Each time the server publishes
	and every six hours it signs the rollout of each bundle's newest
	version: the canaries first, then on days 1, 3, 5 and 7 the
	computers numbered below 10, 100, 500 and 1000. Its plan, in
	_rollout.json_ beside the online key, is never served. A version
	the server first sees counts from that day; the versions listed when
	the server first signs rollouts have every wave open, since every
	computer could take them already.

	*rollout* holds or frees the waves on the server, with no key of
	the signer's: it runs the server's _catalog-rollout.sh_ as its user,
	through *sudo*, which asks for the password. *pause* keeps the waves
	of a bundle's newest version where they are, with a reason computers
	show; *resume* lets them open on schedule again. The rollouts are
	signed again at once. Only a bundle's newest version has a rollout.
	The canaries that hold every bundle's waves while one is not green
	are changed with *release canary* (ADR 0533), and *rollout canary*
	is refused. *bundle*(1) says what a computer does with one.

*release* *status* [*--json*] | *start* _version_ | *rerun* _version_ | *build* [*--out* _dir_] | *sign* _version_ [*--channel* _channel_] [*--serial* _n_] [*--preview* | *--expect* _digest_] | *record* _version_ | *images* _version_ [*--serial* _n_] [*--expect* _sha256_] [*--unsigned*] | *publish* _version_ [*--notes-from* *main*] | *notes* _version_ | *verify-build* _version_ | *key* (*yubikey* [*--serial* _n_] | *secure-boot* [*--replace*]) | *root* [*--repo* _repository_] | *server* *setup* [*--dukovo*] | *channel* _repository_ (_channel_ _version_ | *--firmware* _version_|*none* _channel_) | *advisories* _repository_ | *deploy* _repository_ | *send* [*--copy-only*] _repository_ | *check* [*--root* _file_] [_url_] | *rollout* (*pause* _version_ _reason_ | *resume* _version_) | *canaries* [*--json*] | *canary* (*add* _name_ _key_ | *remove* _name_ | _name_ *red*|*green* _reason_ | _name_ *auto*)
	Build the system's release, and deploy the system's releases to the
	update server and check what it serves (ADR 0467), over the same SSH
	login as *catalog*.

	A release is made in Dukovo Ops' release card, which runs these
	commands in order (ADR 0783), or by hand with them. *status* says
	where the release of the version main builds is, or the release
	branch that the checkout is on: the checkout, the
	three gates on its commit, read with *gh*, this machine's build beside
	CI's, what is signed and made in _out/_, the version updates.dukovo.org
	serves on beta, and the release's tag and GitHub page. Its last line
	is what moves the release on, and the command that does it; with
	*--json*, it prints all of it as one line of JSON, the format Dukovo
	Ops reads. It writes nothing but CI's lists of the commit, which it
	downloads once the reproducible run has passed. *start* pulls that branch,
	refuses unless it builds _version_, has its notes in
	_releases/notes/VERSION.md_ and this machine can build it, starts each
	gate that has not run on the commit, and waits until GitHub shows a
	run of each. *rerun* runs the failed jobs of each gate that failed
	again.

	*build* builds the system as this commit makes it, as the slot of
	an image holds it, and writes what two builds of the commit are
	compared by (ADR 0535) into _dir_, by default
	_out/release-build_:

	- _files.txt_, a list with one line for each folder, file and link
	  of the tree, sorted by path: its kind (*d*, *f* or *l*), its mode
	  in octal, a file's SHA-256 and size, a file's time in seconds
	  since 1970, its path, and a link's target, separated by tabs;
	- _system.json_, the release list, unsigned, as *system-release
	  list* writes it, which is what *system-release make* signs;
	- _system.json.sha256_, the list's SHA-256.

	The last line it prints is that SHA-256: two builds of one commit
	print the same one, on any machine, and ADR 0457's three builds
	must agree on it. *build* signs nothing. The tree trusts a root of
	the repository's, not this machine's release keys, which would make
	every machine's tree its own: _releases/metadata/1.root.json_ once
	the key ceremony has signed it, and _releases/stand-in-root.json_,
	whose keys were thrown away, until then. The tree is left in
	_out/release-build-tree_, for reading a file that differs. It takes
	as long as *ob build*, and *SOURCE_DATE_EPOCH* is the commit's time
	unless it is set. On a system that is not Ubuntu 24.04 or made from
	it, as CI's are, it runs in the pinned container (*--container*), as
	the builds of *sign*, *images* and *verify-build* do, and _dir_ is in
	the checkout (ADR 1484). CI runs *build* twice in different
	places and compares the results (_.github/workflows/reproducible.yml_).

	*sign* signs the release of this checkout's commit on a YubiKey
	(ADRs 0457 and 0778), as _releases/README.md_ walks through. It
	refuses unless the checkout has nothing changed and builds
	_version_, and, read with *gh* from GitHub, the commit is on main or
	a release branch with *CI passed*, a full run of the update test
	matrix and a run of the reproducible workflow green on it. It
	downloads that run's two builds into _out/release-sign/ci-COMMIT_,
	runs *build*, and refuses unless all three have the same
	_system.json.sha256_ and _files.txt_. Then it signs the tree's boot
	programs for Secure Boot, as *system-release*(8) *secure-boot sign*
	does, on the YubiKey, or the one *--serial* names, with one PIN and
	a touch or two: it stops unless each program is the file the three
	builds' _system.json_ names, and checks each new signature against
	_releases/keys/secure-boot/ca.pem_. The tree is listed again, as
	_out/release-build/system-signed.json_, which *offer* signs.
	*fetch* reads what the update server serves into
	_out/release-sign/version_, and *offer* adds the release there and
	points _channel_, *beta* by default, at it, with the security
	advisories of _security/advisories_, in one targets version: it
	shows what it is about to sign and asks for the version to be
	typed, and the YubiKey, or the one *--serial* names, asks for its PIN
	and a touch. Last, it sends the signature to Sigstore's Rekor log,
	keeps the answer in _out/release-sign/version.rekor.json_ and prints
	the entry's address; *record* sends it again when the log could not
	be reached. *$DUKOVO_REKOR* names another log, such as
	_https://rekor.sigstage.dev_. The repository is then sent with
	*deploy*.

	*--preview* does everything *sign* does but sign: it writes what
	would be signed, the files the release's GitHub page will get, the
	notes as the page will show them, and a digest of what the YubiKey
	would sign, to _out/release-sign/plan.json_, and prints the line the
	signing of the boot programs starts with, then *Plan:* _path_ last.
	What it reviews is the build the three builds agreed on, before its
	boot programs are signed. *--expect* _digest_ signs the boot
	programs, then the release without the version typed, from the build
	the preview made: *offer* signs only when the release, with the
	build's list in place of the signed one, has that digest, and the
	two lists differ in nothing but the boot programs' hashes and sizes,
	so it signs nothing when what the update server serves has changed
	since. A signing that stopped after the boot programs were signed
	needs a new preview.

	*images* makes the project's install stick and ISO of _version_ once
	it is signed and deployed (ADR 0779), as _releases/README.md_ walks
	through. It refuses unless the checkout has nothing changed and
	builds _version_. It runs *build*, and *system-release*(8)
	*secure-boot fetch* puts the boot programs the server serves into the
	tree, which must be the build's but for their signatures, signed by
	the Secure Boot CA. *medium* reads the release as the update server
	serves it, from _releases/metadata/1.root.json_, and refuses unless
	it is the one just built, byte for byte, and each boot program
	verifies against the CA. The stick and the ISO trust that root and
	carry the release as served, so a system installed from one takes
	its updates from the server. Then *system-release sums* writes their
	_SHA256SUMS_, shows it, asks for the version to be typed, and signs
	it on the YubiKey, or the one *--serial* names, into
	_SHA256SUMS.yubikey-SERIAL.sig_, which *openssl dgst -sha256 -verify*
	checks with _releases/keys/yubikey-SERIAL.pem_. It sends the
	signature to the Rekor log as *sign* does; *record* sends the
	release's and the images' entries the log has not answered. All of
	it is left in _out/release-images/version_. With *--expect* _sha256_,
	the release built must be the one whose list has that SHA-256, the
	one reviewed and signed, and the checksums are signed without the
	version typed. With *--unsigned*, it makes the images and stops before
	the checksums, as the run in the container does.

	*publish* puts the release on GitHub: it checks the images as a
	tester does, with *openssl* and *sha256sum*, sends a signature the
	Rekor log has not answered yet, pushes the annotated tag v_version_
	on the commit the release was signed from, and makes the GitHub
	release, a pre-release for a version with a pre-release part, with
	the notes and the four files, or completes the one there, uploading
	only what differs. A tag is never moved. The notes are
	_releases/notes/VERSION.md_ at the tag, with the download section in
	place of its line *<!-- dukovo: download -->*; with *--notes-from
	main*, main's file, for a fix that merged after the tag. It prints
	the release's address last. *notes* prints the notes as *publish*
	puts them.

	*verify-build* _version_ builds this checkout, which must be the
	commit _version_ was signed from, and *system-release*(8)
	*secure-boot verify-build* reads the release as the update server
	serves it and refuses unless the two are the same in everything but
	the signatures on the boot programs, which it checks against
	_releases/keys/secure-boot/ca.pem_. It needs no YubiKey, and writes
	_out/release-verify_ and the tree _out/release-build-tree_.

	*key secure-boot* is the Secure Boot key ceremony (ADR 0966), which
	_releases/README.md_ walks through, with both YubiKeys plugged in. It
	refuses when _releases/keys/secure-boot/ca.pem_ is there. It prints
	each step before it runs it: the Secure Boot CA, made and put into
	slot 93 of both YubiKeys, into _ca.pem_ and _ca.der_; for each YubiKey
	its signing key in slot 94, and its certificate, signed by the other
	YubiKey's slot 93, into _yubikey-SERIAL.pem_; and *system-release*(8)
	*secure-boot check-keys*, which prints the CA certificate's SHA-256.
	With *--replace*, the slots are written over, for a lost CA (the
	handbook's *Keys and incidents*). *openssl* makes _ca.der_.

	*key yubikey* and *root* are the key ceremony (ADRs 0457 and 0538),
	which _releases/README.md_ walks through. *key yubikey* adds
	_releases/keys/yubikey-SERIAL.json_, the public half of the P-256
	key in slot 95 of the YubiKey plugged in, or of the one *--serial*
	names, made with ykman, and the key alone in PEM beside it,
	_releases/keys/yubikey-SERIAL.pem_. *root* signs root version 1 of the system's
	releases on both YubiKeys, a PIN and a touch for each, from their
	keys and the server's online key in _releases/keys/_, and writes
	_releases/metadata/1.root.json_. The last line it prints is the
	root's SHA-256. It signs the first root once (*system-release*(8)
	*first-root*).

	Once the first root is there, *root* signs the next (ADR 0780;
	*system-release*(8) *next-root*), from _releases/keys/_ as it is
	now: a YubiKey whose files were taken out is dropped, one whose
	files were added is named and signs it too, and a new
	_releases/keys/online.json_ is named for snapshot and timestamp. It
	reads what updates.dukovo.org serves into _out/release-root/N_, adding
	the roots of _releases/metadata/_ the server lacks, shows the root
	and signs it once *root N* is typed, signs the targets again as they
	are, writes _releases/metadata/N.root.json_ and says how to deploy
	it; with nothing served yet, it keeps no folder, as the root then
	goes out with the first release *sign* signs. With *--repo*, it signs into
	_repository_ instead, which a server that cannot be read needs. The
	handbook's *Keys and incidents* says when.

	*server setup* is *catalog server setup*, which sets up both; it
	writes the server's online key for the system's releases to
	_releases/keys/online.json_, for the release keys' next root to name
	for snapshot and timestamp beside their own keys (*root*), and fails
	if a different one is there.

	*channel* has the channel of an update _repository_, which
	*system-release add* added a release to, offer that release, or with
	*--firmware* a firmware set or *none*, as *system-release channel* does
	with this machine's release keys. It also signs the security
	advisories of _security/advisories_ in the same targets version, as
	the index _advisories/index.json_ and a target for each (ADR 0534), so
	that a machine that takes the release reads what is known of it.
	*advisories* signs the advisories alone, in one targets version, for
	a corrected advisory or one for an app that goes out without a
	release; it signs nothing when they are as the repository has them,
	and an advisory removed from the folder leaves the repository's
	targets. Neither signs anything when an advisory does not check
	(*security check*).

	*deploy* sends the update _repository_ that *system-release add* and
	*channel* signed to the server's incoming folder with *tar*: its
	metadata and targets whole, replacing those the server held, and the
	files the server's store and incoming folder do not hold yet, which
	it is asked for by name. It then waits up to ten minutes for the
	server: it takes the roots, targets, release lists, channels and
	files, each file checked against its SHA-256, signs a snapshot and
	timestamp with its online key, reads it all back from the first root,
	and only then serves it, or keeps what it served and says why. The
	repository's first root must be _releases/metadata/1.root.json_,
	which the key ceremony signs on the hardware keys (ADR 0457); until
	then *deploy* refuses. The server signs the timestamp again every six
	hours, and the snapshot when it has two days left. *check* reads the
	releases served at _url_, by default
	_https://updates.dukovo.org/system/_, as a computer online would, from
	that first root: every release list and channel. With *--root*, it
	reads from the first root in _file_ instead, for the update server of
	a test or of the lab.

	*send* does what *deploy* does to the server *$OB_UPDATE_SSH* names,
	for any repository whatever its first root is, and reads nothing back
	from the project's address: for the update server of a test or of the
	lab (_lab/tests/updates/server-on-dukovo.toml_), which
	*$OB_UPDATE_SSH_OPTIONS* may reach at a port with a key of its own.
	With *--copy-only* it stops once the files are in the server's incoming
	folder, before it says the deploy is *ready*: the server publishes
	nothing of it until a later *send* does.

	*rollout* holds or frees the waves on the server (ADR 0469), with no
	release key: it runs the server's _system-rollout.sh_ as its user,
	through *sudo*, or through *elevate* on a Dukovo server, which asks
	for the password. *pause* keeps a
	release's waves where they are, with a reason machines show;
	*resume* lets them open on schedule again. The rollouts are signed
	again at once. A withdrawal is *system-release pull*, then
	*deploy*.

	*canary* and *canaries* are the canaries' (ADR 0533): machines of
	the project that send the server a signed report each hour. While
	one is not green, no further wave opens of any release or bundle:
	a canary is not green while it has no report, its newest report
	is more than two hours old, its last health check failed, it fell
	back after an update, *dukovo-check* found failures, a service has
	failed, or it still runs the system release its channel has offered
	for more than six hours. *canary add* _name_ _key_ enrols a canary
	with the key *sysupdate canary enrol* printed on it, and *canary
	remove* _name_ takes it off the list, which frees the waves it
	held. *canary* _name_ *red* _reason_ or *green* _reason_ sets its
	colour by hand, which wins over its reports until *canary* _name_
	*auto*. They change the list on the server as root, through *sudo*,
	or through *elevate* on a Dukovo server, which asks for the
	password; the server then signs the rollouts again, at once on an
	Ubuntu server and within 5 minutes on a Dukovo one. The list is one
	for the system's releases and the catalog. *canaries* shows each
	canary's colour and why, when it last reported, the release it runs
	and any colour set by hand, read with no terminal and no password:
	on an Ubuntu server through a *sudo* rule for this one command that
	the setup writes. With *--json* it prints them as JSON, for Dukovo
	Ops. *rollout canary* _name_ *red*|*green*, here and in *catalog
	rollout*, is refused: it said which canary held the waves by hand,
	and the reports now do.

*updates* *status* [*--json*]
	Show what the update server serves, read as a new computer reads it
	from the first roots in _catalog/_ and _releases/metadata/_: the
	catalog with *catalog-repo served*, and the system's releases with
	*system-release served*, which ob builds for this machine, run with
	*--json*. Neither fetches a bundle or a release file, only the
	metadata, the catalog's list of known flaws and the rollouts. Each
	side says when its roles' signatures run out, and the status says
	what needs you: a root, targets or Python packages signature that
	has run out or does within 30 days, or that cannot be read, which
	only the YubiKeys can sign again (*catalog root*, *catalog sign*); a
	signature the server makes itself, the
	timestamp, snapshot, flaws or rollout, that has run out, which means
	the server's refresh job has stopped; a rollout that is held
	(*catalog rollout*, *release rollout*); a bundle in the catalog with
	a known high or critical flaw, which a new version of it fixes; and
	a side that cannot be read. The system's releases are not read until
	_releases/metadata/1.root.json_ is signed (ADR 0457). Without
	*--json* it prints a short summary ending in one line, such as
	*Updates: 2 things need you*; with it, the whole status as JSON, for
	Dukovo Ops. It exits 0 whenever it printed a status, even when
	something needs you, and fails only when it is misused or cannot
	build the programs.

*fixture* *btrfs-log*|*btrfs-radix-log*|*btrfs-send*|*ntfs-3g* [*--linux-kernel* _file_]

*fixture* *btrfs-send* *--check* _dir_

*fixture* *release* _version_ [*--check*]
	Make test data that only Linux makes, for the host tests of Radix's
	filesystems, and the disk of an old release for the boot tests that
	update from it. *btrfs-log* makes a 128 MiB Btrfs disk with
	*mkfs.btrfs*, boots Linux in a virtual machine on it with
	_tools/linux-bench_ as its only process (*--btrfs-log make*), which
	commits a set of files, changes them with an *fsync*(2) after each
	change and powers off, so that the changes are in Btrfs's log tree
	alone; then boots it again on a copy (*--btrfs-log list*) to list the
	disk as its last commit has it and as Linux has it after replaying
	the log. The disk, kept as its blocks that are not all zeros, and the
	lists go to _kernel/fs/btrfs/src/tests/fixtures/_, which the
	Btrfs host tests check Radix's replay against (ADR 0151). The
	fixtures are checked in; make them again only to change what the
	log holds.

	*btrfs-radix-log* checks the other way round (ADR 0154): a Btrfs host
	test writes files on a disk *mkfs.btrfs* made, changes them with an
	*fsync*(2) after each change and cuts the power after the last, so
	the changes are in the log Radix wrote alone; Linux boots on a copy
	(*--btrfs-log list*) to list it before and after replaying that
	log, and *btrfs check* checks what the replay left. The disk and the
	lists go to the fixtures, which the host tests check Radix's own
	replay against.

	*btrfs-send*, as root, has this machine's Linux make a Btrfs disk in
	a file, mount it through a loop device, fill a subvolume with what a
	send carries (folders deep and renamed, small, large, sparse and
	cloned files, hard and symbolic links, a named pipe, a device,
	extended attributes, owners, modes and times), snapshot it
	read-only, change it and snapshot it again. *btrfs send* writes the
	first snapshot whole and the second as its changes, and a list of
	each snapshot's files goes beside the streams in the fixtures, which
	the Btrfs host tests receive and check (ADR 0462). It needs
	*setfattr* and *getfattr* (the *attr* package).

	*btrfs-send --check* _dir_ checks the other way round: Linux's *btrfs
	receive* takes the streams Radix sent that the Btrfs host tests kept
	in _dir_, when run with *SEND_STREAMS_TO*=_dir_ (and *SEND_SEEDS* for
	more rounds), each seed's rounds in order, on a new Btrfs it mounts,
	as root; and each copy must list as the snapshot sent did.

	*ntfs-3g* formats an 8 MiB NTFS volume of 512-byte clusters with
	*mkntfs* and fills it through ntfs-3g's FUSE driver, which takes root
	(or a FUSE that lets the user mount) and *setfattr*: directories deep
	and wide, names of every kind, hard links enough to need an
	attribute list, links of ntfs-3g's own, Windows' and WSL's and a
	junction, compressed and sparse files, a file in pieces, an
	alternate data stream, a short name, and files marked read-only and
	offline. The volume, kept as its sectors that are not all zeros,
	goes to _kernel/fs/ntfs/src/fixtures/_, which the NTFS host tests and
	the *ntfs* boot test read (ADR 0236).

	*release* _version_ makes the installed disk of the release _version_
	(such as 0.15.0) for the boot tests *update-from-*_version_ and
	*update-from-*_version_*-bios* (ADR 0536), as
	_target/fixtures/VERSION/installed.img_. It fetches the tag *v*_version_
	if the repository lacks it, checks it out in a git worktree in
	_target/fixtures/VERSION/src_, and runs that tree's own *./ob image
	\--installed \--user alice \--password-file* _file_ *\--test-cost*, so
	that the disk is the release's own build, with the administrator
	alice. The worktree builds everything from its sources, with nothing
	of this checkout's build, so that nothing newer reaches the old
	release's disk, and is removed afterwards. A
	second full build needs about 15 GB of free disk and the time of an
	image build, and the boot tests do not make it for you: they stop and
	name this command when the fixture is missing.

	A release trusts the root of the update keys that sign what it is
	offered, which its boot archive carries. The old tree therefore builds
	with a copy of this checkout's _.cache/release-keys_ (made first when
	there are none), and a copy of them is kept in
	_target/fixtures/VERSION/release-keys_, which the disk trusts. A
	boot test run that includes an *update-from-* case copies the
	fixture's keys to _.cache/release-keys_ before anything is signed or
	built if there are none, and stops, saying which to remove, if there
	are others. A fixture made already for these keys is left as it is.

	With *--check*, it says whether the fixture is made and trusts
	_.cache/release-keys_ (or whether that is absent, so that the fixture's
	keys will be used), and exits with 1 when it is missing or trusts
	other keys.

	*--linux-kernel* _file_
		As for *bench*; the kernel needs Btrfs, built in or as a module
		in *OB_LINUX_MODULES*.

*disc-drive* _socket_ [_disc_]
	Plug an emulated USB CD drive into the machine whose QEMU listens on
	the Unix socket _socket_ with a *usb-redir* device, as the lab's
	harness does for tests of audio CDs, which QEMU's own drives cannot
	play (ADR 0447), and of discs burned, which they cannot record (ADR
	0449). The drive speaks usbredir to QEMU, is a Bulk-Only mass storage
	device to the machine, and answers a CD drive's SCSI and MMC commands
	itself, READ CD, CD-Text and the commands that write a disc among
	them. _disc_ is a cue sheet and the files it names (audio tracks, data
	tracks of 2,048 or 2,352 bytes a sector, and CD-Text from its *TITLE*
	and *PERFORMER* lines) or an ISO image. Each line on standard input
	asks something of the drive: *insert* _disc_ puts a disc in; *blank*
	_kind_ [_sectors_] puts a blank disc in, a *cd-r*, *cd-rw*, *dvd-r*,
	*dvd+rw*, *dvd+r*, *bd-r* or *bd-re*, of a whole disc's sectors or
	_sectors_; *save* _path_ writes the data burned on the disc to _path_
	and prints *saved* and its sectors; *take-out*
	takes it out, even one the machine locked in; *button* presses the
	eject button, so that a locked disc stays and the drive asks the
	machine to let it go; *locked* prints *locked yes* or *locked no*;
	and *unplug*, or the end of the input, unplugs the drive and ends.

*boot* *speech* [*--check*]
	Record the boot menu's voice. The boot manager says what it shows from
	recordings, one for each entry of its vocabulary
	(_boot/manager/src/speech/vocabulary.rs_). *speech* speaks every entry
	with the host build of the eSpeak NG port, in readerd's voice and rate (*en*,
	175 words a minute, the pitch 50), at 22,050 Hz, cuts the silence eSpeak
	NG leaves at each end of a clip (samples no louder than 32, which is 60
	dB below full scale), gives all clips one gain so that the loudest
	sample of all is 6 dB below full scale, packs each as IMA ADPCM, and
	writes _boot/speech/clips/NNNN.ima_, one for each entry, and
	_boot/speech/clips.toml_, which names each clip's text, file, samples,
	start and SHA-256 and the eSpeak NG it was made with. It writes only the
	files that changed and removes clips no entry names. The recordings are
	GPL-3.0-or-later, as eSpeak NG is. eSpeak NG is found in the port's
	work folder, as built by *ports*, or in the folder
	*OB_ESPEAK_HOST* names. With *--check* it records nothing and fails,
	naming the entry, when a text of the vocabulary was added, removed,
	changed or moved or a clip is not the file _clips.toml_ hashes; the
	build of the boot manager makes the same check before it joins the
	clips into _speech.dat_.

*docs* [*--check*]
	Build the man pages from _docs/man/\*.scd_ into _out/docs/man/_ and the
	handbook from _docs/handbook/_ into _out/docs/handbook/_. The pages of
	section 2, one for each system call and one for each interface, are
	generated from _abi/\*.ridl_ by *ridlc* (see *radix-ipc*(7)); their
	scdoc sources go to _out/docs/man-src/_. Every man page
	is checked with *mandoc -T lint*, and any warning fails the command.

	*--check*
		Also fail when a man page title does not match its file name, or
		when one of these is not documented in bold in its page: an *ob*
		command (this page), an _dukovo.toml_ key (*dukovo.toml*(5)), a
		kernel flag (*dukovo-boot*(7)), a *kdb* command or a self-test
		(*radix-debug*(7)). Fail too when an example marked as a test (a
		code block that opens with *```console test*, in the handbook or
		in _docs/guides/_, _docs/tutorials/_ or _docs/runbooks/_) is one
		the *docs-examples* boot test cannot run; when a page of
		_docs/guides/_, _docs/tutorials/_ or _docs/runbooks/_ has no boot
		test named for it (*guide-*_name_, *tutorial-*_name_ or
		*runbook-*_name_); or when the code gives an error ID of an area
		listed in _docs/errors/README.md_ that has no page in
		_docs/errors/_, or a page there is for an ID no code gives. Fail
		too when a bundle of _ports/_ has no guide in the handbook, or
		more than one: the section that says how to set it up and start
		using it, marked by a line _<!-- guide: ID -->_ above its heading,
		whose opening the app's page on dukovo.org shows (ADR 0907).

*docs site* [*--check*] [*--version* _name_]
	Build the support center, the site dukovo.org/support serves, into
	_out/docs/site/_: a page for every man page (section 2 included),
	every handbook chapter in the order of its _SUMMARY.md_, every design
	note in _docs/design/_ and every decision record, the roadmap, and the
	tutorials, guides, runbooks and error pages of _docs/tutorials/_,
	_docs/guides/_, _docs/runbooks/_ and _docs/errors/_ when those folders
	exist, and the security advisories of _security/advisories_ (ADR
	0534): an index and a page for each, newest first, with its severity,
	the versions it affects and those that fix it, its aliases linked to
	their sources and what to do, and an RSS 2.0 feed, _security/feed.xml_,
	whose links are absolute under https://dukovo.org/support/. With no
	advisory, the index says that none has been published and the feed has
	no item. Man pages are rendered by *mandoc -T html* and link the pages
	they name; links between Markdown files lead to their pages, and links
	to other files of the tree lead to GitHub. Every page has links to
	report a problem with it and to edit its source. The search covers
	every page by its title, summary and other names. The layout, styles
	and home page are in _docs/site/_.

	*--check*
		Also fail when a link between the site's pages, or to a part of
		a page, leads nowhere, or when searching for a man page's name,
		one of its other names, an error ID or an advisory's ID does not
		show its page.

	*--version* _name_
		The release the pages describe, which their header shows (the
		default is this tree's version).

*docs developer* [*--check*] [*--out* _folder_]
	Build the site for people who write apps, developer.dukovo.org, into
	_out/docs/developer/_, or into _folder_ (ADR 1254). Its pages are the
	ones that _docs/developer/contents.toml_ lists, which are files of
	_docs/developer/_ and chapters of the handbook; a reference made of
	the doc comments of the SDK's public names, in the groups of
	_docs/developer/reference.toml_; what an app can use of the system,
	from _docs/developer/services.toml_ and the list of permissions; the
	samples of _userspace/programs/sdk/samples/_; and the manual pages of
	the SDK's commands. The code that a page shows is a part of a file
	that is built: a sample, a state of the tutorial's app, or
	_userspace/programs/sdk/examples/_. A picture is what a
	*#[dukui::preview]* function of such a file draws.

	The pages describe the SDK's version. _folder_ keeps a folder for each
	version that was built into it, and the newest is also at its top.
	Each page is there as Markdown too, at the same address with _.md_,
	and _llms.txt_ lists them. The pages load nothing from elsewhere and
	set no cookie, and all but the search and the choice of the theme work
	without JavaScript.

	*--check*
		Also run the tests of the code that the pages show, and fail
		when a link leads nowhere, when a public name has no group or
		no example, when a page shows code that is not built or a
		command that *dukovo* does not have, when a permission has no
		row among what an app can use, when a search for a page's name
		does not show the page, or when the front page or the search
		index is larger than it may be.

	*--out* _folder_
		The folder to write the site into.

*earlier-settings* [*--check*]
	Write the default settings that each release from 0.15.0 to
	1.0.0-alpha.1 shipped, from its tag, to
	_userspace/earlier-settings/VERSION_. They go with the image, so that
	an update knows a setting that nobody edited from one that the
	administrator did (ADR 1362). A system of a later release keeps a
	record of what it was shipped, so a new release adds none.

	*--check*
		Write nothing, and fail if a tag's are missing, as CI does.

*lint*
	Check formatting with rustfmt; check that every crate outside the
	trusted computing base starts each of its targets with
	*#![forbid(unsafe_code)]* (ADR 0730); and run Clippy, treating every
	warning as an error, on the build tool, on the kernel for x86-64, on
	the architecture-independent kernel against the AArch64 and RISC-V
	stubs of the hardware abstraction layer (with the RISC-V smoke boot),
	on the kernel libraries with their tests, and on the user programs. CI
	runs the same command.

*fmt*
	Format all Rust code with rustfmt.

*security* *check* | *advisory* *new* | *scan* [*--json*] [*--osv-url* _url_]
	The project's security advisories, DKSA (ADR 0534): one OSV 1.6 file
	each in _security/advisories_, as _DKSA-YYYY-NNNN.json_.
	*check* reads every one of them as *system-release*(8), built for
	this machine, reads them when it signs them for the update server: the
	file is valid OSV with Dukovo's fields, has the id its file is named
	for and a number of its own, gives versions in Dukovo's order, and says
	no TODO. It prints how many there are and the worst severity, and
	exits 1 when one does not check. It checks _security/vex.json_ too (ADR
	0537): an OpenVEX 0.2.0 document, each of whose statements has a status
	of _not_affected_, _fixed_, _affected_ or _under_investigation_, names
	its products as package URLs with a version, says why in
	_status_notes_ or _impact_statement_, has a justification or an
	_impact_statement_ when its status is _not_affected_, and has an
	_action_statement_ when it is _affected_. CI runs it. *advisory new*
	writes the next free number of this year from a template, with today's date and
	the severity *medium*, in which text that needs writing says TODO, so
	that *check* refuses it until it is written. _security/advisories/README.md_
	describes the format, and _docs/runbooks/security-advisory.md_ goes from a
	report to a published advisory. *release channel* and *release
	advisories* sign the advisories for machines, and *docs site* builds
	their pages and feed.

	*scan* looks for known flaws in what the system is built from (ADR
	0534). It runs *cargo audit --json* on every _Cargo.lock_ the
	repository tracks, without changing any of them, and on the lock of
	every Rust port that *ports audit* audits, which *cargo-audit* must
	be installed for. It then asks OSV (_api.osv.dev_, through *curl*), in
	one batch, which advisories name each of these: the commit a port's
	recipe pins, and the commit of each of its *[[extra]]* sources; for a
	port pinned by a release archive, the commit of the tag its
	*[upstream]* names, which *git ls-remote* resolves, once for each
	port (for an annotated tag, the commit it points to); and each crate a
	recipe lists (*[[crate]]*), by its name and version on crates.io,
	unless a _Cargo.lock_ it audited lists that crate; and in OSV's Go
	ecosystem, by path and version, once each: each Go module the
	go-modules port patches (*[[module]]*); each bundle's port in Go, by
	the module its _go.mod_ names, at the tag its recipe pins; each module
	that _go.mod_ requires, from the port's source at the pinned commit
	with its patches, as *ports audit* reads a Rust port's _Cargo.lock_,
	and as a *replace* in it names, but one the go-modules port patches
	in its place; and Go's standard library, as OSV's Go package *stdlib*
	at the version of the go port. As a _Cargo.lock_ does, _go.mod_ names
	what the program's tests need too. A port whose
	*[upstream]* says *none* has no commit to ask by, and a port with
	*data_only* takes only data from its source, so the scan does not ask
	about the project's flaws; each is listed as not asked about, with its
	reason. The severity of a finding is the
	one its advisory names, or the base score of its CVSS 3 vector
	(Critical from 9.0, High from 7.0, Medium from 4.0, Low below); an
	advisory that gives neither has no severity, and is never guessed at.
	A warning of *cargo-audit* about a crate that is unmaintained or
	yanked is no finding.

	Each finding has a product, a package URL:
	_pkg:generic/<port>@<version>_, with the recipe's version, for a port;
	_pkg:generic/<repository>@<commit>_, with the name of its repository
	and the commit pinned, for an extra source;
	_pkg:cargo/<name>@<version>_ for a crate; and
	_pkg:golang/<module path>@<version>_ for a Go module, with the
	parts of its path set apart by _/_ and its version as Go writes it,
	and _pkg:golang/stdlib@<version>_ for the standard library. A statement of _security/vex.json_ (OpenVEX, ADR 0537) names an
	advisory, by its ID or one of its aliases, and a product, and has a
	status of _not_affected_ or _fixed_ and the reason. A finding that a
	statement names in this way is left out of the findings and listed as
	not affected, with the statement's status and reason. The statement
	names the version, so that it lapses when the part moves to another
	version, and the advisory is weighed again then. A statement that
	clears no finding, because the advisory does not match the product or
	the product has moved to another version, is listed too, so that it
	can be removed or corrected.

	The text lists the findings, most severe first, those that statements
	clear, the ports not asked about, and the statements that clear
	nothing. With *--json* it prints one JSON object: _findings_, an array
	whose entries have _id_, _aliases_, _severity_ (_critical_, _high_,
	_medium_, _low_, or null), _summary_, _component_, _product_, _source_
	(_cargo-audit_ or _osv_), _url_ and _location_; _not_affected_, the
	findings that statements clear, each with its _id_, _product_,
	_component_, _status_ (_not_affected_ or _fixed_), _justification_
	(one of OpenVEX's, or null) and _statement_, the reason the statement
	gives; _not_covered_, the ports it did not ask about, each with its
	_port_, _version_, _url_ and _reason_, a phrase that says whether only
	data is taken, there is no repository to ask or the recipe has no
	*[upstream]*; and _unused_statements_, the _id_ and _product_ of each
	statement that clears no finding. *--osv-url* names another server that
	answers as OSV does, for a test. *scan* exits 0 whatever it finds,
	and non-zero only when it could not run, such as when OSV cannot be
	reached or when a tag cannot be resolved, in which case it names each
	port it could not. The *sbom-scan* job of
	_.github/workflows/upstream.yml_ runs it every day, and opens an
	issue for each finding (_docs/handbook/src/release-train.md_).

*signoff* [_base_]
	Check that every commit after _base_ carries a *Signed-off-by:* line,
	which certifies the Developer Certificate of Origin (see
	_CONTRIBUTING.md_). Without _base_, the check starts where the current
	branch left _origin/main_. A person signs off their own commits, with
	the email address they are the author under. A commit written by a
	tool, such as an AI assistant or a GitHub App, needs the sign-off of
	the person who submits it, and a tool's own sign-off does not count.
	Merge commits are skipped. CI runs this on the commits of every pull
	request; *git rebase --signoff* _base_ adds missing sign-offs.

*clean* [*--all*]
	Remove _out/_ and the kernel's and the user programs' build
	directories. The build's bundle key, _out/bundles/build.key_ and
	_build.pub_, stays: a computer binds an app to the key it was first
	installed with, so the bundles built after a clean must be signed
	by the same key to install over those built before (ADR 0925).

	*--all*
		Also remove _target/_, _.cache/_, _kernel/patched/_ and
		_userspace/programs/patched/_, which hold the build tool itself,
		the container's Cargo cache and the crates the kernel and the
		programs patch.

*help* [_command_]
	Show the list of commands, or the help for one command.

# PORTS

A port is a directory _ports/<name>/_ (ADR 0069) holding:

_recipe.toml_
	The port's name, version, summary, SPDX license and home page; its
	source, a git repository and the full commit it is pinned to (with
	*paths*, the only directories of a large repository it needs, of
	which nothing else is fetched), a
	release archive (*url*, *sha256* and *mirrors* that serve the same
	file, ADR 0086; with *rust-src = true*, the archive of the pinned Rust
	toolchain's *rust-src* component, whose _library_ directory, with the
	crates it vendors, is the source), an image of a container registry
	(*registry*, *repository*, the *tag* that names the image, and its
	*layers*, the SHA-256 *digest* and the *size* in bytes of each,
	ADR 0622), or, for a bundle's port that is built from this repository, *tree*, the
	folders and files of the repository the build reads, as paths from
	its root (ADR 0860): nothing is fetched or copied, the build reads
	them where they are, a change beneath any of them builds the port
	anew, and a build that links a crate of the repository the tree does
	not name fails, saying which; for a
	release archive, an *[upstream]* table, which names the project's own
	git repository (*git*, an https:// URL) and the *tag* of the release
	the archive is, a tag that names the recipe's version, or says
	*none* with a reason of one line when the project has no public git
	repository (the archive stays what is built; *security scan* asks
	OSV by the tag's commit, and *ports outdated* reads the repository's
	tags for a newer release); a port pinned by git has no *[upstream]*,
	since its source is its upstream; *series*, the leading numbers of
	the releases a port follows, such as *3.5* for a long-term release,
	which hold its version and limit what *ports outdated* offers;
	*data_only*, a reason of one line, for a port that takes only data
	from its source, such as locale tables, and builds none of the
	project's code, so that the project's flaws are not the system's:
	*security scan* does not ask about them, and lists the port as not
	asked about, with the reason; a port with *data_only* has a source
	and lists no crates; any
	*extra* sources unpacked inside its tree, each with its own commit
	and license (a port with no source of its own but *extra* ones builds
	only those); crates from crates.io unpacked inside it (*[[crate]]*:
	name, version, the SHA-256 of the _.crate_ file that Cargo.lock
	records too, license, and a *path* other than _<name>-<version>_);
	Go modules from Go's module proxy unpacked inside it (*[[module]]*:
	path, version, the SHA-256 of the proxy's zip of it, license, and
	*all-versions = true* for one that takes the place of every version
	of its path, ADR 0600), as the *go-modules* port, which patches them
	for Radix, names them; files downloaded as they are and copied into
	its source (*[[download]]*: name, version, an https:// *url* of the
	file, its *sha256*, the *path* it goes to in the source, and
	license, and *build-only* for a tool the build only runs), such as
	the wheels a web page installs in the browser from its own server
	(ADR 0935), each a package of its own in the license manifest unless
	*build-only*; for a program in Go, its *[go-licenses]*: the
	license of a module it links whose license files *ob* cannot read,
	by the module's path, each with a comment above it that says where
	the license is stated;
	for a port whose build runs npm, such as a web front end built with
	Vite, its *[npm]*: the *lock*, an npm lock file in the port's
	directory, which *ob* puts at the top of the patched source as
	_package-lock.json_, and the *generators*, packages by name whose
	code a build tool writes into the output without the output's
	modules naming them, such as Tailwind's CSS (ADR 0904); and its
	*[npm-licenses]*: the license of a package the output holds whose
	_package.json_ names none, by the package's name, each with a
	comment above it that says where the license is stated;
	for a bundle of a Python application, its *[python]*: the *line* of
	Python (_3.12_), the *lock*, a requirements file that pins every file
	of every project by its SHA-256, as *uv pip compile* writes it with
	its options *--universal* and *--generate-hashes*, found in the
	port's directory or else in its source, the projects Dukovo builds as other
	projects of the same version (*replace*, as _psycopg-binary =
	"psycopg-c"_), the projects it does without (*leave-out*, each with a
	comment above it that says why), and *interpreter = true* when the
	bundle carries the line's interpreter and standard library (the port
	*depends* on the python port of the line, which is named
	_python_ and the line, as _python3.12_; ADR 0934); and its
	*[python-licenses]*: the license of a distribution whose metadata
	names none that *ob* can read, by the project's normalized name, each
	with a comment above it that says where the license is stated; an
	entry for a distribution whose metadata states a license is an error;
	the ports it *depends* on; whether it belongs to the
	*toolchain*, so that what it installs is only used to build and
	never reaches an image; the files of the sysroot it puts in the boot
	archive (*image*, a path ending in _/_ meaning a whole directory);
	for a source without a LICENSE or COPYING file, the files that hold
	its *notices* (one with the name of an earlier one goes by its
	folder's name and its own, as _Zend-LICENSE_); and code from other
	projects the port keeps in its own directory (*bundled*: name,
	version, license, home page and notice files), each a package of its
	own in the license manifest;
	for a port that only a release of its own language builds, as Go's
	compiler is built by Go, its *[bootstrap]*: the *minimum* release that
	will do, such as *1.24.6*, and the release *ob* downloads when
	*GOROOT_BOOTSTRAP* is not set, a zip at an https:// *url* pinned by
	its *sha256* and *size* in bytes, and the *root* folder in it that
	holds the tree;
	and for a port the catalog carries rather than the image, its
	*[bundle]*: the bundle's *id*, *name*, *description* (a paragraph
	for the manifest) and *commands* (ADR 0370), which may be none for
	a bundle of libraries that has a program in *programs*;
	for a bundle of fonts (ADR 1313) the folder of its *fonts* and
	neither commands nor programs; and
	for a service bundle (ADR 0491) its other *programs*, the ports it
	*links* (whose packages and licenses, with the compiler's runtime,
	go into its SBOM), and its *services*, *permissions* and *data*, as
	*manifest.json*(5) has them, written in TOML; its *aliases*,
	commands that run another of its programs by their own name, as
	_valkey-check-rdb = "valkey-server"_ (ADR 0492); its *test-data*,
	the bundle's folders of files its tests read and never run, which
	packing does not check for their libraries (ADR 0900); and
	*runs_with*, _your-access_ (the default, as command-line tools run)
	or _sandbox_, for commands that run in the bundle's sandbox with what
	its permissions give; its
	*short_name* and *arguments_reach_data*, as *manifest.json*(5) has
	them; and *[bundle.actions]*, with the *description*, *kinds* and
	*client* that _bundle.toml_ has (see *app*), for an app whose
	_commands_ and _skills_ folders give the *actions* of its manifest
	(ADR 1044). A bundle made from an app's project in this repository
	names the project's folder with *app* and says only its *id*, its
	*name*, its command and what it *links*: the rest comes from the
	project, as *dukovo pack* takes it (ADR 1320), and the project's
	_Cargo.toml_ may name no path, no git address and no crate that only
	this repository has.

_patches/\*.patch_
	Changes to the source, applied in name order with *patch -p1*. Each
	starts with SPDX lines and a paragraph saying what it changes and
	why.

_build.sh_
	Builds the port in a fresh copy of its patched source and installs
	it into the sysroot, _out/sysroot_, or for a toolchain port into
	_out/toolchain_. It runs with _out/toolchain/bin_ at the front of
	*PATH* and gets in its environment the port's directory, source and
	an empty build directory (*PORT_DIR*, *PORT_SRC*, *PORT_BUILD*),
	for a port with a *[bootstrap]*, *GOROOT_BOOTSTRAP*, the tree of
	the release that builds it (see below), an empty directory for what
	*ob* needs to know of the build
	(*PORT_INFO*: _image_, more files of the sysroot for the image, one a
	line, such as links and manual pages; and for a program in Rust,
	_crates.txt_, the crates it links as *cargo tree -e
	normal,no-proc-macro --prefix none --format '{p}|{l}'* lists them,
	and its _Cargo.lock_; for a program in Go, _modules.txt_, what *go
	version -m* says of each program it installs; for a port with
	*[npm]*, _npm-packages.json_, the packages of its lock whose files
	its output holds, a JSON list of their folders in the lock (*path*,
	as _node_modules/a/node_modules/b_), *name* and *version*, which the
	build must write; and what other builds
	take from the port:
	_for-bundles/_, which the ports of bundles build from, and
	_for-lab/_, what the lab's tests use, which *lab* names in
	*DUKOVO_LAB_PORTS*), for a bundle's port an empty folder for the
	bundle (*PORT_BUNDLE*), *SYSROOT*, *TOOLCHAIN*, Cargo for Radix
	(*CARGO_RADIX*), Go for Radix (*GO_RADIX*), for a port with
	*[npm]*, npm's settings, a cache of its own that holds every package
	of the lock (*NPM_CONFIG_CACHE*), offline, with no install scripts,
	audit or funding notes, so that *npm ci* installs only what the lock
	pins, *PREFIX* (_/system_), *JOBS*, *HOST*
	(*x86_64-radix*), the toolchain's programs as *CC*, *CXX*, *AR*,
	*RANLIB*, *NM*, *STRIP* and *OBJCOPY*, by their names (such as
	*x86_64-radix-cc*), which *PATH* finds in the toolchain's _bin/_
	first, so that what a package records of its build holds no path of
	the checkout, *CFLAGS* and *CXXFLAGS*, the
	Meson cross files (*CROSS_FILE*, *LIBC_CROSS_FILE*), the CMake
	toolchain file (*CMAKE_TOOLCHAIN_FILE*), *RUST_TARGET* (the target
	specification of programs on Rust's standard library), pkg-config's
	settings for the sysroot and *SOURCE_DATE_EPOCH*, which is
	2026-01-01 00:00:00 UTC for every port at every commit, so that a port
	cached at one commit is the port another builds; *LANG* and *LC_ALL*
	are _C.UTF-8_, and the host's own *CPPFLAGS*, *LDFLAGS* and
	*PKG_CONFIG_PATH* are taken away.

Sources are fetched once into _target/ports/_: with git by commit, and
checked to be that commit; release archives from their *url* or, when
that cannot be reached, from each of their *mirrors* in turn, the first
copy whose SHA-256 is the one pinned; crates from crates.io, checked
against their SHA-256; Go modules from proxy.golang.org, checked
against theirs; the files of *[[download]]*, from their *url*, checked
against their SHA-256 and kept in _target/ports/sources/downloads/_
under it, so that a file already there with that name is used without
the network; the layers of an image from its registry, with the
anonymous token the registry gives for the repository, as the blobs of the
digests pinned, each checked against its SHA-256 and size and kept as
_layer-N.blob_ in the source's folder, which a build reads and unpacks
itself (_ports/linux-base/build.sh_ does); and the packages of an npm lock
from npm's registry, at the address the lock gives, which must be on
registry.npmjs.org, checked against the SHA-512 the lock pins, into
_target/ports/sources/npm/_, leaving out those whose *os*, *cpu* or
*libc* is not the build machine's (Linux, x64 and glibc), such as a
native tool's builds for other machines. npm runs on the build
machine's Node, 22.17 or later (*ob doctor*). The modules a program in Go
names in its _go.mod_ are fetched by Go itself into Go's module cache,
_target/ports/sources/go-mod_, checked against the program's _go.sum_. An unpacked archive or crate is used again only
while it holds the files, of the same sizes, that *ob* noted when it
unpacked it, and a clone only while it has its commit; else the source
is fetched again. A build uses nothing the recipe does not name. A
source is copied into the build with its files' times, so make never
remakes a release's generated files. Every port's license and notices go into the image's license
manifest.

A bundle's port installs into *PORT_BUNDLE* instead of the sysroot: a
program _bin/NAME_ for each of its *commands* and *programs*, and
anything else the bundle holds, such as _man/man1/_. Nothing of it reaches an image.
A bundle's port may also install a static library and its headers into
the sysroot, for the ports built on it, as PostgreSQL's does for PHP;
only what the port lists in *image* reaches an image. *ob* gives the
folder a _manifest.json_ (*manifest.json*(5)): the recipe's version,
summary, license and home page, its git repository as the
source, the publisher "Dukovo catalog", each command running with
the access of whoever runs it, as command-line tools do, which the
install sheet says, an alias running the program it names, and the
recipe's services, permissions and data folder. It writes
_sbom.spdx_, listing every component the port builds in as the image's
manifest does, and _licenses/_ with their texts and notices, after
checking them against the ports' allow-list, MPL-2.0, PCRE2's license
with its exception, the Boost license, those of PHP and what it
bundles, the Unlicense, the GPL with the GCC Runtime Library Exception,
which the runtime libraries of GCC are under, the public domain
notices of llama.cpp's hashes, and those of Open WebUI's page: its own
license, CC-BY-4.0, the PSF's, CNRI's and the MIT-CMU licenses and the
license of a Svelte package named LIL. For a program in Go, each module
_modules.txt_ names is a component: one the *go-modules* port patched,
with that recipe's license, and any other with the license its files
state, which *ob* reads by phrase from its folder in the module cache;
a text it cannot read, or one of a license the lists do not allow,
fails the bundle unless *[go-licenses]* gives the module's license. Go's
standard library and runtime, in every program, are a component too.
Each *[[download]]* but a *build-only* one is a component, with the
license the recipe gives, its URL and SHA-256, and, for a wheel or
another zip, the license and
notice files of its _.dist-info_ folder: all those in a _licenses_ or
_license_files_ folder there, and those at its top whose names begin
with LICENSE, COPYING and the like.
For a port with *[npm]*, each package _npm-packages.json_ lists, and
each of its *generators*, is a component, with the license its
_package.json_ gives or *[npm-licenses]* states, and the license and
notice files at the top of its tarball; a package the lock does not
have, or whose license is not known, fails the bundle. For a port with
*[python]*, each distribution in its site-packages is a component, with
the license its *License-Expression*, else its *License* where that is
an SPDX expression or a name *ob* knows, else its one license
classifier gives, or else *[python-licenses]* states (a wheel of Dukovo's
whose metadata names none has the license of its recipe in _wheels/_;
the classifiers that do not say which license, as _Apache Software
License_, name none), with the package URL of PyPI that advisories name it
by, and the files of its _.dist-info_ folder that hold licenses or
notices; a distribution whose license is none of these fails the bundle.
The ports a wheel of Dukovo's links statically (*links* in its recipe) are
components too, with the compiler-rt builtins, as for a bundle's
*links*. It then signs the folder and packs it into
_out/bundles/ID-VERSION.dkv_ with the code *bundle*(1) packs with. The
key is the file *OB_BUNDLE_KEY* names, or the build's own,
_out/bundles/build.key_, made the first time, which *clean* keeps;
Dukovo trusts neither, and the catalog signs what it publishes with its
own keys (ADR 0370). Each checkout has a key of its own: to install the
bundles of two checkouts on one computer, give both the same
*OB_BUNDLE_KEY*.
*ports* packs the bundles, as does a boot test that installs them; *build*
and *image* do not. The folder a bundle's port installs into is
_out/ports/NAME/bundle/_, beside its stamp. When it is gone, or Cargo's
registry lacks a crate the port links, or Go's module cache a module,
whose notices the bundle carries, as after a restored cache, packing
builds the port again first.

The toolchain is the host's Clang, LLD and LLVM tools, made to target
Radix by the scripts and Meson cross files *ob* writes into
_out/toolchain/_: _bin/x86_64-radix-cc_, _-ar_, _-nm_ and the rest, and
_meson/radix.ini_ for programs and _meson/radix-libc.ini_ for the C
library itself. The C library is compiled for no operating system and
linked as programs are. Meson asks which linker that is without saying
so, for which Clang on Linux calls GCC, so _bin/ld.lld_ is there too:
the LLD that GCC finds first on *PATH*. On Dukovo each _config.guess_
in a port's source, which does not know Dukovo, is replaced by one that
answers as on Linux. *x86_64-radix-cc* compiles for Radix's ABI, which
is Linux's x86-64 one (see *radix-posix*(7)), with *\_\_radix\_\_* and
*\_\_dukovo\_\_* defined and Linux's own macros not, against the
sysroot's headers only. It links a static position-independent program,
as every program in _/system_ is. With *-dynamic* it links a program
that the dynamic linker, _/system/libraries/ld.so_, starts on the shared C
library, and with *-shared* a shared library, as a bundle that ships
libraries of its own needs (ADR 0071). *x86_64-radix-c++* is the same
for C++, on LLVM's libc++, libc++abi and libunwind, which the
*llvm-runtimes* port builds (ADR 0090): it puts libc++'s headers before
the C library's, unless given *-nostdinc++*, and links the three
libraries before the C library, unless given *-nostdlib++* or
*-nodefaultlibs*. The sysroot has them as static libraries, and as
one shared library too, _libc++.so.1_ with libc++abi and libunwind in
it, which the image carries in _/system/libraries_ as the system's C++
runtime (ADR 0919); it has no _libc++.so_ link, so that links take the
static libraries. The port keeps that link, and a copy of the file, in
its _for-bundles/libraries_, for a bundle whose C++ code is in shared
libraries of its own: given *-L* that folder, *-dynamic* and *-shared*
links take _libc++.so.1_ (ADR 0900).

_cmake/radix.cmake_ is the toolchain file for ports that build with
CMake (3.28 or later): it names the wrappers and the sysroot, in which
alone CMake looks for libraries, headers and packages, and the system
*Radix*, which _cmake/Platform/_ describes to CMake as a Unix whose
compilers and linker take Linux's settings, with _/system_ the first
prefix to look in.

_bin/x86_64-radix-configure_ _source_ [_argument_...] runs the
autoconf *configure* script of _source_ for Radix in the current
directory, with the arguments after it: it puts a script that knows
*x86_64-radix* in front of each _config.sub_ in _source_, gives the
build machine with *--build* and *x86_64-radix* with *--host*, so that
configure always knows it is cross compiling, passes the toolchain's
programs and *CFLAGS*, and sets *CONFIG_SITE* to
_autotools/config.site_, which answers what configure would have to run
a program for Radix to find out, and *CONFIG_SHELL* to _/bin/sh_.

_bin/x86_64-radix-cargo_ is Cargo for programs on Rust's standard
library for Radix (ADR 0080), used as *cargo* is: it builds for the
*x86_64-unknown-radix* target against the rust-std port's sysroot,
links with *x86_64-radix-cc*, which it names _bin/x86_64-radix-clang_, as
rustc knows a C compiler by its name, and gives the program the crates the
rust-crates port patched for Radix in place of crates.io's, each one
the workspace's Cargo.lock names (all of them when there is no
Cargo.lock yet), and the libc crate the rust-std port patched. It gives
them through a link to the toolchain's Rust folder they are in,
_.radix-rust_, that it makes in the workspace's folder: Cargo names a
crate inside the workspace by its path from there, so that the names of
what it builds do not depend on where the checkout is (ADR 0535). Cargo warns of a
patch it then finds no use for, such as one for another version of a
crate the lock names. When *ob* builds
the programs on Rust's standard library itself, it gives Cargo
*SQLITE3_LIB_DIR* and *SQLITE3_INCLUDE_DIR*, the sysroot's _libraries_
and _include_, and *SQLITE3_STATIC*, so that libsqlite3-sys links the
sqlite port's _libsqlite3.a_ instead of building a copy (ADR 0511).

Given *--target x86_64-unknown-radix*, as maturin gives it (and *cargo
metadata* *--filter-platform* with that name), Cargo for Radix builds for
the target's file, which the name stands for, and never for two targets.
Programs are static, but a shared library of Rust (a *cdylib*, ADR 0914)
links the shared C library: build it with *-C target-feature=-crt-static*,
which Cargo for Radix takes from the *CARGO_ENCODED_RUSTFLAGS* of its
caller and puts after its own flags.

_bin/x86_64-radix-go_ is Go for programs in Go (ADR 0600), used as *go*
is, in a module's folder or one below it: it builds for *radix/amd64*
with cgo off, against the program's own _go.sum_, and gives the program
the modules the go-modules port patched for Radix in place of the module
proxy's, each one _go.sum_ names at the version the port patched, or at
any version for one the port marks *all-versions*. It writes
_.radix-go.mod_, the program's _go.mod_ with a *replace* for each, and
_.radix-go.sum_, a copy of _go.sum_, beside _go.mod_, and runs the go
port's *go* with *-modfile* naming them, *-mod=readonly*, *-trimpath*
and *-buildvcs=false*, *GOWORK*, *GOSUMDB* and *GOTELEMETRY* off,
*GOTOOLCHAIN=local*, the module proxy as *GOPROXY*, and its caches in
_target/_, so that a module _go.sum_ does not pin stops the build and
nothing is written to _go.sum_. The patched modules are reached through
a link to the toolchain's folder of them, _.radix-go_, beside _go.mod_,
so that the paths recorded in the program do not depend on where the
checkout is (ADR 0535). When the program names an older Go than a
patched module needs, it raises the *go* line in _.radix-go.mod_ and
adds a *godebug* line, so that the program keeps the defaults of the Go
it names. A program whose _go.mod_ replaces a module the port patches is
refused. With *--host* first, it builds for the build machine instead,
as a program's generator of its own sources needs. With *--cgo* first,
it builds the program's C code too, with cgo on and *CC* and *CXX* the
toolchain's *x86_64-radix-cc* and *x86_64-radix-c++* in their
*-dynamic* mode, as *ob* builds Go's own cgo tests (ADRs 0357 and
0901): the program then needs, as every Go program on Radix does,
_/system/libraries/ld.so_ and _libc.so_. *--cgo* and *--host* together
are refused.

After building Rust's standard library, *ob* checks its *libc* crate
against the C library: the size and alignment of every structure and
type, the offset and size of every field and the value of every
constant the crate's Radix module declares, as Clang sees them in the
C library's headers, and that the C library defines every function it
declares and declares it with as many parameters, each of the same
kind and size as the crate's, and the same result. Any difference
fails the build.

The *go* port builds Go's toolchain, the compiler, linker and standard
library of the Go Authors patched for Radix (_GOOS=radix_), with Go's own
_make.bash_ from the release's source, into _out/toolchain/go/_, so that
_out/toolchain/go/bin/go_ is the toolchain; the Go tree is whole there but
for the repository's history, the compiler's own tests, the API lists and
the documentation. Only a release of Go builds Go. *ob* gives the build the
tree *GOROOT_BOOTSTRAP* names, if its _VERSION_ is a release of the
recipe's *minimum* or later, and refuses it, with the version it found,
if not. Without the variable it downloads the Go toolchain module the
recipe's *[bootstrap]* pins, checks its size and SHA-256 and unpacks it
once into _target/ports/sources/_, with the programs in its _bin_ and
_pkg/tool_ made executable, as a zip keeps no modes; nothing of that
release is in the toolchain that is built. When the port has patches, its
_build.sh_ then builds the whole standard library for Radix, so that a
patch that does not compile fails the port.

*ob* builds programs in Go with that toolchain and no other, in an
environment of its own and nothing from the build machine's: *GOOS* is
*radix*, *GOARCH* *amd64*, *GOAMD64* *v1*, *CGO_ENABLED* 0, *GOROOT* the
toolchain's tree, *GOTOOLCHAIN* *local*, *GOTELEMETRY* and *GOENV* off,
*GOFLAGS* _-trimpath -buildvcs=false_, and *GOPROXY*, *GOSUMDB* and *GOWORK*
off, so that nothing is fetched. The build cache, the module cache and
*GOPATH* are in _target/go/_, where the standard library for Radix is
compiled once for the programs built after it. The *go-runtime* boot test
builds the Go programs of _userspace/go_ and the test binaries of Go's
standard library this way, and puts them on a disk, with the tests of those
packages that _userspace/go/skips.txt_ leaves out: a line each of a package, a
test or a subtest (_Test/sub_, with _\*_ for any run of letters) and the
reason, which names the feature Radix lacks.

# WHEELS

A wheel is a Python package's built form, which *pip* installs. *ob wheels*
builds each wheel for Dukovo from the package's sdist, so that a package
with code in C, C++ or Rust installs and runs on a system that has no
compiler and that PyPI has no wheels for (ADRs 0913 and 0915).

A recipe is a directory _wheels/<project>/_, named for the project's
normalized name on PyPI, holding:

_recipe.toml_
	The project's *name*, *version*, SPDX *license* and *homepage*; its
	sdist, in *[source]*: the *url* on files.pythonhosted.org, its
	*sha256* and the *epoch* it was published, which is the date the build
	gives the wheel; the *backend* that builds it (*setuptools*,
	*meson-python*, *maturin*, *scikit-build-core*, *hatchling* or
	*flit-core*), which
	_pyproject.toml_ must name too; *pythons*, the lines of Python it is
	built for, or *abi3* with the oldest line, for one wheel of the stable
	ABI; *pure = true* for a project of Python alone, built once; *links*,
	the ports whose static libraries it links; *[env]*, settings of the
	build, as environment variables, of which the names the build sets
	itself are refused (the search path, the clock, the language, the
	compilers and tools, and what begins with *DUKOVO\_*, *\_PYTHON\_*,
	*PYO3\_*, *CARGO*, *RUST*, *PIP\_* and the like), and only *CFLAGS*,
	*CXXFLAGS* and *LDFLAGS*, which follow the build's, may be set among
	them; *config_settings*, options for the backend, each as
	*python -m build* takes it after *-C* (*setup-args=-Dname=value*
	gives meson-python's Meson an option); *imports*, the modules the *python-wheels* boot test imports; and
	*smoke*, one line of Python that must hold after them; *crates*, for a
	package in Rust whose _Cargo.lock_ is not at the top of the sdist, the
	folder that has it; and *[[also]]* tables, each another *version* of the
	project with its own *[source]* (and its own *pythons* or *abi3*, if
	they differ), built with everything else of the recipe as a wheel of
	its own: Open WebUI's lock pins versions older than the newest;
	*in_tree_backend*, for an sdist that keeps its backend in its own tree
	(*backend-path*), the *build-backend* it names, built as setuptools;
	and *license_texts*, the text of each *LicenseRef-* license of
	*license*, which the SBOM carries.

_patches/_
	Patches to the sdist's source, applied in order of name as a port's are,
	before the backend is checked against _pyproject.toml_ (a patch may
	give a package the backend that *ob* builds with). The files of
	_patches/VERSION/_, when the folder is there, apply after them to that
	version only (for a recipe with *[[also]]* versions).

_wheels/build-requirements-<line>.txt_ holds what each line's build
environment installs from PyPI: every requirement pinned by version and by
the SHA-256 of a wheel, installed with *--require-hashes*.

For each recipe and line, *ob* unpacks the sdist, checked against its
SHA-256, and builds it with the python port's host build of that line
(_out/ports/PORT/build-python_), in a virtual environment of
_out/wheels/env/LINE_. The backend sees Dukovo: _sitecustomize.py_ gives it
the platform Radix, the uname of Dukovo and the sysconfig data of Python as
built for Dukovo, which names the toolchain's compilers (*CC*, *CXX*,
*LDSHARED*, *AR*, *NM*, *STRIP*), with *PKG_CONFIG_LIBDIR* the sysroot's, the
headers of the python port, *\_PYTHON\_HOST\_PLATFORM* *dukovo-1.0-x86_64*,
*SOURCE_DATE_EPOCH* the sdist's date and *PYTHONHASHSEED* 0, with no
index. Only the first build of a line needs the network. Whatever is
built, the compilers write the checkout's, the build directory's and the
work folder's names (_/dukovo_, _/dukovo-target_, _/build_, and _/cargo_
for Cargo's home) where they would write their paths, so that a wheel is
the same file whichever folder the tree is in; so are those names in the
text files of a wheel that hold them (numpy writes its compilers and flags
into _\_\_config\_\_.py_).

A C++ module is linked with *-L* naming the llvm-runtimes port's
_for-bundles/libraries_, where the unversioned _libc++.so_ is, so that it
needs _libc++.so.1_, which the image has as a system library, and not a
copy of the C++ runtime (ADR 0919). A package built with Meson
(*meson-python*) is given a cross file that *ob* writes into the work
folder: the toolchain's compilers and tools, the build Python, the host
machine (system *radix*, CPU x86_64, little endian), that programs it
builds cannot be run, and the layout of *long double* that those programs
would be asked. A package in Rust (*maturin*) is built by the toolchain's
maturin, never the one on PyPI, with Cargo for Radix (_out/toolchain/bin_),
for the target _x86_64-unknown-radix_, with *PYO3_CROSS_LIB_DIR* the
target's sysconfig data (and its _build-details.json_, for the lines that
write one) and *PYO3_CROSS_PYTHON_VERSION* the line. Its _Cargo.lock_ is
moved to target-lexicon 0.13.5, the version the rust-crates port patches
for Radix (ADR 0914), and its crates are fetched, as the lock names them,
into _target/wheels/cargo_, which CI may keep; the build itself is
offline. Run *ports* first for these two as well: they need the maturin and
llvm-runtimes ports. A recipe that *links* a port is given the port's
headers and libraries (*-I* and *-L*) from its _for-bundles_ folder, where
it has one, else from the sysroot's _system_ folder, with
*-Wl,--exclude-libs,ALL* so that the module does not export the symbols of
the static libraries it holds; the wheel gets the port's license files in
_licenses/PORT/_ of its _.dist-info_. For *openssl* in a package in Rust
the build is given *OPENSSL_STATIC*, *OPENSSL_DIR*, *OPENSSL_INCLUDE_DIR*
and *OPENSSL_LIB_DIR*. A wheel for the stable ABI is named, and says in its
_WHEEL_, the line of its recipe, though maturin tags it for the oldest
Python its crate supports; any other tag of such a wheel is refused.

Each compiled file of the wheel is then read as the dynamic linker reads
it, from its program headers and its dynamic segment (a file that cannot be
read whole is refused), and checked against
_tools/xtask/src/wheels/policy/dukovo_1_0.toml_: it is a shared library for
x86-64 named _\*.so_ (or _\*.so.N_ in _<project>.libs/_), not a program, and
not in the _scripts_, _headers_ or _data_ of the wheel's _.data_ folder; it
may need only _libc.so_, _libc++.so.1_ and libraries of the wheel's own
_<project>.libs/_ folder; its run path may only be *$ORIGIN*-relative into
that folder; every undefined symbol that is not weak must be defined by a
library it needs, or be one of Python's own, whose names start with *Py* or
*\_Py*, that _python3_ exports (Python's stable ABI alone, for an *abi3*
wheel); and it has no executable stack, no segment both writable and
executable and no text relocations. A wheel tagged for the platform holds a
compiled file, and a wheel of Python alone none. A file that breaks the
policy stops the build, and the message gives the file, the rule and the
library or symbol. The compiled files are stripped, the tag is checked,
_RECORD_ is made again, and the wheel is written the same on every run.

The output is _out/wheels/LINE/NAME.whl_, _out/wheels/wheels.json_, which
lists each wheel of the recipes as they are now with its SHA-256, size,
project, version, line, license, sdist and ports, and
_out/wheels/wheels.spdx_, an SPDX 2.3 document that says each wheel was made
from its sdist and links its ports. A wheel of a recipe that has gone, or of
an earlier version, is removed. The sdists are in
_target/wheels/sources_. For a recipe under a license of the GPL's family that
has patches, *wheels* also writes them there as _STEM.dukovo-patches.tar_ (STEM
is the sdist's name without its extension), a POSIX tar of the patches in the
order they are applied, each named by its path in the recipe's _patches/_
folder, with mode 0644, no owner and time 0, so that the same patches are the
same bytes. _wheels.json_ names it (*patches*, *patches_sha256*), and the
_wheels.spdx_ comment of the wheel, and the license manifest of each bundle
that installs the wheel, give where the catalog publishes it, with the sdist's
address as the download location.

# PYTHON PACKAGES

A port whose recipe has *[python]* (see *PORTS*) is the bundle of a Python
application, and *ob* installs the packages it runs on into the bundle's
_lib/python<line>/site-packages_ before the port's _build.sh_ runs (ADR
0934). The wheels it uses are those of *ob wheels*, which *ports* builds
after the other ports and before this one (ADRs 0936 and 1141). *ob*

- reads the lock and keeps the lines whose environment markers hold on
  Radix: *sys_platform* is _radix_, *os_name* _posix_, *platform_machine*
  _x86_64_, *platform_system* _Dukovo_, *implementation_name* _cpython_,
  *platform_python_implementation* _CPython_, and the version of Python is
  the line's; the markers are evaluated by the *packaging* that the build
  Python's *pip* carries. Two lines of a project that both hold are an
  error; a project in *leave-out* is dropped;
- takes the wheel of each project that has a recipe in _wheels/_ from
  _out/wheels/LINE_, at the version the lock pins, as the project named by
  *replace* when it names one; another version, or a recipe whose wheel is
  not built, is an error, and so is a wheel whose bytes are not the
  SHA-256 that _wheels.json_ records or that the lock does not pin, as the
  wheel's own hash or the source distribution's it was built from (the
  error says how to make the lock again; a *replace*d project is not
  checked against the lock, which pins another project's files);
- takes the wheel of every other project from PyPI, once, into
  _target/ports/sources/pypi_ (CI keeps it with the other sources): the
  file of the pinned version that is of Python alone (_py3-none-any_,
  or for a line up to this one) and whose SHA-256 the lock holds, found
  through PyPI's JSON API and checked against that hash; a project with
  only compiled wheels or only a source distribution on PyPI is not built;
- names every project that cannot be had, with the reason, in one error,
  before it installs anything;
- installs the wheels with the pip of the line's build environment
  (_out/wheels/env/LINE_), offline, from the wheels alone and each checked
  against its SHA-256 (*-I --isolated --no-deps --no-index
  --require-hashes --only-binary=:all:*, for the platform of Dukovo and
  the line, with no *PIP_* variable of the caller's);
- with *interpreter = true*, copies _bin/python3_ and the standard library
  of the line from the python port's bundle, without its test suite and its
  own _site-packages_ (the port must *depend* on that python port).

*build.sh* then runs with *PORT_PYTHON*, the environment's Python, and
*PORT_SITE_PACKAGES*, and may add to the site-packages. Afterwards *ob*
removes the programs, headers and other files of a wheel's *data* scheme
that *pip* wrote beside the library (the first lines of programs name the
build machine's Python), with their lines of _RECORD_, and each
_direct_url.json_, which names the checkout a wheel was installed from;
checks every ELF file in the
site-packages as *ob wheels check* checks a wheel, each as the file of its
distribution (a compiled file that no _RECORD_ lists, or in a wheel of
Python alone, is refused); compiles the library's files with
*--invalidation-mode unchecked-hash*, in one process so that the bytes
are the same on every run, for the path they have once the bundle is
installed; and lists the distributions and their licenses for the
bundle's SBOM (see *PORTS*). A port is built again when a wheel of
Dukovo's it holds is not the one in _out/wheels_, and when the build
requirements of the line, the recipes in _wheels/_ or the policy and its
check change.

# ENVIRONMENT

*CARGO_BUILD_JOBS*
	How many Rust compilers run at once. On Dukovo *ob* sets it if it is
	not set: one for each processor, but no more than one for every 4 GB of
	memory. Elsewhere Cargo runs one for each processor.

*GOROOT_BOOTSTRAP*
	The tree of a Go release, Go 1.24.6 or later, that builds the *go*
	port's toolchain, instead of the release *ob* downloads and unpacks
	(see *PORTS*).

*OB_BUNDLE_KEY*
	A minisign secret key file, unencrypted, that signs the catalog's
	bundles of ports instead of the build's own key (see *PORTS*).

*OB_CONTAINER_ENGINE*
	Program to use for *--container*, such as *podman* or *docker*.

*OB_ESPEAK_HOST*
	The folder of a host build of eSpeak NG, holding _src/espeak-ng_ and
	_espeak-ng-data_, for *boot speech*, where the port's own work folder
	under _target/_ has none.

*OB_LAB*
	The *dukovo-lab* program *lab* runs, when it is not the first on
	*PATH*.

*OB_LINUX_KERNEL*
	The Linux kernel *bench* and *fixture* boot, when *--linux-kernel* is
	not given.

*OB_LINUX_MODULES*
	The directory of that kernel's modules, when they are not in
	_/lib/modules/_ under its release: *ob* loads Btrfs from it, and the
	modules its _modules.dep_ says Btrfs needs.

*OB_OVMF_CODE*, *OB_OVMF_VARS*
	Paths to OVMF's code and variable-store images, when they are installed
	somewhere *ob* does not look.

*OB_OVMF_SECURE_CODE*, *OB_OVMF_SECURE_VARS*
	The same for OVMF's Secure Boot build and its empty variable store,
	which the Secure Boot boot tests start in setup mode. Both are given,
	or neither.

*OB_TARGET_DIR*
	Directory for Cargo output instead of _target/_.

*OB_TEST_KILLS*
	How many times the boot tests *update-first-start-kills* and
	*update-first-start-kills-bios* reset the machine during the first
	start of an update (ADR 0536); 6 by default.

*OB_TEST_SEED*
	The seed of the random times, between 1 and 40 seconds, that those
	boot tests wait before each reset. They print it, so that a failure can
	be run again; by default it comes from the clock.

*OB_UPDATE_SSH*
	The update server as *ssh*(1) names it, such as
	_user@updates.dukovo.org_ or a host in _~/.ssh/config_, for *catalog
	server setup* and *catalog deploy*; _updates.dukovo.org_ by default.

*OB_UPDATE_SSH_OPTIONS*
	More options for the *ssh*(1) and *scp*(1) that reach the update
	server, as words set apart by blanks, such as *-o Port=2222 -i*
	_key_: for a server that is not at the usual port or takes a key of
	its own, as the lab's is. Empty by default.

*RUSTC_WRAPPER*
	A program Cargo runs rustc through, such as *sccache*. *ob* runs
	Cargo with *RUSTC_WRAPPER* set to itself, which gives each crate an
	identity that does not depend on where the checkout is (ADR 0535),
	and runs the program set here in turn.

*SOURCE_DATE_EPOCH*
	Timestamp for files in the image, and, with the version and the kind
	of image, what the identifiers of its disks and filesystems are made
	from (ADR 0535). By default *ob* uses the time of the current Git
	commit. Ports, and the programs on Rust's standard library, are built
	at a time of their own, whatever this says.

# FILES

_dukovo.toml_
	Build configuration; see *dukovo.toml*(5).

_rust-toolchain.toml_
	The pinned Rust toolchain.

_image/grub/grub.cfg.in_
	Template for the GRUB menu in every image, which a BIOS shows.

_kernel/targets/x86_64-radix-kernel.json_
	The kernel's Rust target specification.

_out/sysroot/boot/radix_
	The kernel built by *ob build*.

_userspace/targets/x86_64-radix-user.json_
	The user programs' Rust target specification.

_out/sysroot/boot/usertests_
	The test image of user programs built by *ob build*.

_abi/\*.ridl_
	The system call interface, from which *ridlc* generates the Rust
	bindings, the C headers in _out/sysroot/system/include/radix/_ and
	the section 2 man pages.

_ports/_
	The ports (see *PORTS*); their sources are fetched into
	_target/ports/_.

_out/toolchain/_
	The C toolchain's wrapper scripts and Meson cross files, and the
	toolchain ports' files: Rust's standard library for Radix, and the Go
	toolchain in _go/_, and maturin, which builds Python packages in
	Rust, in _maturin/bin/maturin_ (ADR 0914).

_target/go/_
	The build cache, module cache and _GOPATH_ of the programs in Go that
	*ob* builds (see *PORTS*).

_out/sysroot/system/_
	What the ports and the C test programs install: headers in
	_include/_, the C library, its start files and the dynamic linker in
	_lib/_, and the programs the boot archive holds.

_out/sysroot/boot/bootfs_
	The boot archive built by *ob build*.

_kernel/deny.toml_
	The license allow-list of the kernel, used by *ob image* and by
	cargo-deny in CI.

_kernel/patches/_
	The crates from crates.io the kernel builds patched: _crates.toml_,
	which lists each with the SHA-256 of its _.crate_ file and its
	license, and each one's _<name>-<version>.patch_.

_userspace/programs/patches/_
	The same for the programs' workspace: _crates.toml_ and each crate's
	_<name>-<version>.patch_.

_kernel/patched/_, _userspace/programs/patched/_
	The patched crates, made by *crates* (not in git).

_LICENSES/_
	The texts of the licenses that files in the repository use, as the
	REUSE specification asks. *ob image* copies the ones the image needs.

_image/licenses/_
	The other license texts that *ob image* puts into the image, named
	_LICENSE-<id>.txt_. Each text is kept in only one of the two
	directories, verbatim from the SPDX license list.

_REUSE.toml_
	Copyright and license information for files that cannot carry an SPDX
	header; see *CONTRIBUTING.md*.

_out/dukovo-VERSION-x86_64.img_
	The boot image built by *ob image*.

_out/dukovo-VERSION-x86_64.spdx_
	The image's license manifest (SPDX 2.3 tag-value).

_out/qemu/radix.gdb_
	The GDB script written by *ob run --gdb*.

_out/test/_
	Test images, serial logs and screenshots from *ob test*.

_out/test/replay/_
	What *ob test replay* records and replays: the write log, its marks,
	the disk the recording started with, and what a failed cut leaves.

_out/fuzz/_
	The input of each crash *ob test fuzz* found, in a folder for its
	target.

_out/bench/_
	The benchmark report (_report.md_), its numbers (_results.json_),
	the instruction counts of *--instructions* (_instructions.md_),
	the serial logs of the benchmark boots and the Linux virtual machine
	(_boot-bench.log_, _boot-posix-bench.log_, _boot-linux.log_), the
	POSIX benchmarks built for Linux (_posix-bench_), that machine's
	initramfs (_linux-bench.cpio_) and the disk both benchmark
	(_bench-disk.img_), from *ob bench*.

# EXIT STATUS

*ob* exits with 0 on success and 1 on any failure. Errors are printed with
an *ob: error:* prefix, usually followed by an *ob: hint:* line saying what
to do next.

# EXAMPLES

Prepare a new machine, then boot Dukovo in QEMU:

```
./ob setup
./ob run
```

Boot as a legacy BIOS machine from a virtual hard disk, without a window:

```
./ob run --bios --media disk --headless
```

Boot with the kernel debugger and debug messages:

```
./ob run --cmdline "kdb loglevel=debug"
```

Debug the kernel with GDB, from two terminals:

```
./ob run --gdb --debug
gdb -x out/qemu/radix.gdb
```

Build an image that loads Intel microcode, here from Debian's
*intel-microcode* package, or AMD's, from its *amd64-microcode* package:

```
./ob image --microcode /lib/firmware/intel-ucode
./ob image --microcode /lib/firmware/amd-ucode
```

Build the image and write it to a USB stick. Check the device name with
*lsblk*(8) first: everything on that device is erased.

```
./ob image
lsblk -d -o NAME,SIZE,MODEL,TRAN
sudo dd if=out/dukovo-1.0.0-alpha.2-x86_64.img of=/dev/sdX bs=4M conv=fsync status=progress
```

Graphical alternatives that write the same image are balenaEtcher, GNOME
Disks ("Restore Disk Image") and Rufus in DD mode.

Build on a host without the tools installed, using Podman or Docker:

```
./ob --container test
```

# SEE ALSO

*dukovo.toml*(5), *dukovo-boot*(7), *radix-debug*(7), *radix-ipc*(7),
*radix-posix*(7), *spark*(8), *qemu-system-x86_64*(1), *grub-mkimage*(1), *xorriso*(1), *rustup*(1), *gdb*(1), *dd*(1)

The Dukovo handbook, chapter "Building Dukovo with ob", in
_docs/handbook/_ or _out/docs/handbook/index.html_ after *ob docs*.
