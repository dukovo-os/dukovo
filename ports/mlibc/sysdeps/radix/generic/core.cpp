// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The Radix system layer's core: logging, memory, threads, futexes,
// clocks and what the system is (ADR 0068).

#include <abi-bits/vm-flags.h>
#include <bits/ensure.h>
#include <errno.h>
#include <limits.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/debug.hpp>
#include <mlibc/tcb.hpp>
#include <mlibc/threads.hpp>
#include <semaphore.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

#include "radix.hpp"

// Where new threads start (x86_64/thread-entry.S), and the labels of the
// cancellable system calls (x86_64/cancel.S).
#ifndef MLIBC_BUILDING_RTLD
extern "C" void __mlibc_thread_entry();
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_begin[];
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_end[];
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_now[];
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_masked_begin[];
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_masked_end[];
extern "C" [[gnu::visibility("hidden")]] const char __radix_cancel_masked_now[];
#endif

// frigg's assertions call frg_panic (options/internal/generic/frigg.cpp)
// through a weak reference, which does not take it out of a static
// libc.a, so a failed one would trap without a word. This reference does.
extern "C" void frg_panic(const char *message);
[[gnu::used]] static void (*const keep_frg_panic)(const char *) = frg_panic;

namespace mlibc {

void Sysdeps<LibcLog>::operator()(const char *message) {
	// To standard error, where a program's user sees it, and to the kernel
	// log if that fails (before standard error is open, say).
	size_t len = strlen(message);
	ssize_t written;
	char newline = '\n';
	if(sysdep<Write>(2, message, len, &written) || sysdep<Write>(2, &newline, 1, &written))
		radix::log(message, len);
}

[[noreturn]] void Sysdeps<LibcPanic>::operator()() {
	sysdep<LibcLog>("mlibc: panic; ending the process with SIGABRT");
	radix_process_kill(radix::SLOT_PROCESS, static_cast<int64_t>(radix::pid()), SIGABRT);
	radix_process_exit(radix::SLOT_PROCESS, 128 + SIGABRT);
	__builtin_trap();
}

[[noreturn]] void Sysdeps<Exit>::operator()(int status) {
	radix_process_exit(radix::SLOT_PROCESS, static_cast<uint64_t>(status) & 0xff);
	__builtin_trap();
}

[[noreturn]] void Sysdeps<ThreadExit>::operator()() {
	radix_process_exit_thread(radix::SLOT_PROCESS, 0);
	__builtin_trap();
}

int Sysdeps<TcbSet>::operator()(void *pointer) {
	// x86-64's thread pointer points at the TCB itself (its first word
	// points to itself).
	return radix::to_errno(radix_process_set_thread_pointer(radix::SLOT_PROCESS,
			reinterpret_cast<uint64_t>(pointer)));
}

pid_t Sysdeps<FutexTid>::operator()() {
	struct radix_process_thread_id_results r;
	if(radix_process_thread_id(radix::SLOT_PROCESS, &r))
		return 0;
	return static_cast<pid_t>(r.thread);
}

pid_t Sysdeps<GetTid>::operator()() {
	return sysdep<FutexTid>();
}

// The dynamic linker is built from this file too, but without the rest of
// the C library: it starts no threads, and has none of the string
// functions what follows uses.
#ifndef MLIBC_BUILDING_RTLD
int Sysdeps<Clone>::operator()(void *tcb, pid_t *pid_out, void *stack) {
	(void)tcb;
	struct radix_process_start_results r;
	uint64_t status = radix_process_start(radix::SLOT_PROCESS,
			reinterpret_cast<uint64_t>(&__mlibc_thread_entry),
			reinterpret_cast<uint64_t>(stack), 0, radix::NO_SLOT, &r);
	if(status)
		return radix::to_errno(status);
	*pid_out = static_cast<pid_t>(r.thread);
	return 0;
}
#endif

void Sysdeps<Yield>::operator()() {
	radix_yield();
}

namespace {

// The rights of memory with `prot`'s access.
uint64_t rights_of(int prot) {
	uint64_t rights = 0;
	if(prot & PROT_READ)
		rights |= RADIX_RIGHTS_READ;
	if(prot & PROT_WRITE)
		rights |= RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE;
	if(prot & PROT_EXEC)
		rights |= RADIX_RIGHTS_READ | RADIX_RIGHTS_EXECUTE;
	return rights;
}

// Nanoseconds in `ts`, at most UINT64_MAX.
uint64_t ns_of(const struct timespec *ts) {
	if(ts->tv_sec < 0)
		return 0;
	uint64_t secs = static_cast<uint64_t>(ts->tv_sec);
	if(secs >= UINT64_MAX / 1000000000 - 1)
		return UINT64_MAX;
	return secs * 1000000000 + static_cast<uint64_t>(ts->tv_nsec);
}

} // namespace

int Sysdeps<AnonAllocate>::operator()(size_t size, void **pointer) {
	return sysdep<VmMap>(nullptr, size, PROT_READ | PROT_WRITE,
			MAP_PRIVATE | MAP_ANONYMOUS, -1, 0, pointer);
}

int Sysdeps<AnonFree>::operator()(void *pointer, size_t size) {
	return sysdep<VmUnmap>(pointer, size);
}

int Sysdeps<VmMap>::operator()(void *hint, size_t size, int prot, int flags, int fd, off_t offset,
		void **window) {
	if(!size)
		return EINVAL;
	// More than all the addresses a program has, which the kernel calls an
	// invalid size: Linux's and POSIX's ENOMEM.
	if(size > RADIX_ADDRESS_SPACE_USER_TOP)
		return ENOMEM;
	// Linux's MAP_HUGETLB, which <sys/mman.h> has only with mlibc's Linux
	// interfaces: Radix has no huge pages to give, so the answers are
	// Linux's when none is reserved, ENOMEM for memory and EINVAL for a
	// file, and a program that asks for them maps ordinary pages after.
	if(flags & 0x40000)
		return (flags & MAP_ANONYMOUS) ? ENOMEM : EINVAL;
	uint32_t map_flags = 0;
	if(flags & MAP_FIXED)
		map_flags |= RADIX_MAP_FLAGS_FIXED;
	// Linux's MAP_FIXED_NOREPLACE, which <sys/mman.h> has only with
	// mlibc's Linux interfaces.
	if(flags & 0x100000)
		map_flags |= RADIX_MAP_FLAGS_FIXED_NO_REPLACE;
	uint64_t rights = rights_of(prot);
	uint64_t address = reinterpret_cast<uint64_t>(hint);
	if(flags & MAP_ANONYMOUS) {
		if(flags & MAP_SHARED)
			map_flags |= RADIX_MAP_FLAGS_SHARED;
		struct radix_address_space_map_anonymous_results r;
		uint64_t status = radix_address_space_map_anonymous(radix::SLOT_SPACE, address, size,
				rights, map_flags, &r);
		if(status)
			return radix::to_errno(status);
		*window = reinterpret_cast<void *>(r.address);
		return 0;
	}
	// A shared mapping maps the file's own pages (ADR 1420), but for a
	// filesystem without a page cache, whose files can only be mapped so to
	// read: the kernel answers no_device for the others.
	if(flags & MAP_SHARED)
		map_flags |= RADIX_MAP_FLAGS_SHARED;
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	if(offset < 0 || (offset & 4095))
		return EINVAL;
	struct radix_address_space_map_file_results r;
	uint64_t status = radix_address_space_map_file(radix::SLOT_SPACE, address, size, rights,
			map_flags, slot, static_cast<uint64_t>(offset), &r);
	// A file that cannot be mapped so: ENODEV, as Linux's mmap says it.
	if(RADIX_STATUS_DOMAIN(status) == RADIX_FILE_ERROR_DOMAIN
			&& RADIX_STATUS_CODE(status) == RADIX_FILE_NO_DEVICE)
		return ENODEV;
	if(status)
		return radix::to_errno(status);
	*window = reinterpret_cast<void *>(r.address);
	return 0;
}

int Sysdeps<VmUnmap>::operator()(void *pointer, size_t size) {
	return radix::to_errno(radix_address_space_discard(radix::SLOT_SPACE,
			reinterpret_cast<uint64_t>(pointer), size));
}

int Sysdeps<VmProtect>::operator()(void *pointer, size_t size, int prot) {
	return radix::to_errno(radix_address_space_protect(radix::SLOT_SPACE,
			reinterpret_cast<uint64_t>(pointer), size, rights_of(prot)));
}

// What memory advice Radix takes: all of it as hints, which it is free to
// ignore.
static bool advice_known(int advice) {
	switch(advice) {
	case POSIX_MADV_NORMAL:
	case POSIX_MADV_RANDOM:
	case POSIX_MADV_SEQUENTIAL:
	case POSIX_MADV_WILLNEED:
	case POSIX_MADV_DONTNEED:
		return true;
	default:
		return false;
	}
}

int Sysdeps<Madvise>::operator()(void *addr, size_t length, int advice) {
	// Linux's MADV_DONTNEED, unlike POSIX's, drops the pages, which then
	// read as zeros; MADV_FREE lets them be dropped. The address space's
	// forget drops them and keeps the mapping (ADR 0611). Linux answers
	// ENOMEM for a range that is not all mapped.
	if(advice == MADV_DONTNEED || advice == MADV_FREE) {
		uint64_t address = reinterpret_cast<uint64_t>(addr);
		if(address & 4095)
			return EINVAL;
		if(!length)
			return 0;
		uint64_t status = radix_address_space_forget(radix::SLOT_SPACE, address, length);
		if(RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN
				&& RADIX_STATUS_CODE(status) == RADIX_KERNEL_NOT_MAPPED)
			return ENOMEM;
		return radix::to_errno(status);
	}
	if(!advice_known(advice))
		return EINVAL;
	return 0;
}

int Sysdeps<PosixMadvise>::operator()(void *addr, size_t length, int advice) {
	(void)addr;
	(void)length;
	return advice_known(advice) ? 0 : EINVAL;
}

#ifndef MLIBC_BUILDING_RTLD
// A shared mapping shows its file's own pages, so that MS_INVALIDATE has
// nothing to do, and MS_ASYNC leaves them to their filesystem, as on Linux.
int Sysdeps<Msync>::operator()(void *addr, size_t length, int flags) {
	uint64_t address = reinterpret_cast<uint64_t>(addr);
	if((flags & ~(MS_ASYNC | MS_INVALIDATE | MS_SYNC)) || (address & 4095)
			|| ((flags & MS_ASYNC) && (flags & MS_SYNC)))
		return EINVAL;
	// A cancellation point also where there is nothing to wait for.
	thread_testcancel();
	if(!length)
		return 0;
	if(length > RADIX_ADDRESS_SPACE_USER_TOP)
		return ENOMEM;
	uint64_t status = radix_address_space_sync_with(radix::cancellable, radix::SLOT_SPACE,
			address, length, (flags & MS_SYNC) ? RADIX_SYNC_FLAGS_WAIT : 0);
	// A page that nothing maps: ENOMEM, as POSIX has it.
	if(RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN
			&& RADIX_STATUS_CODE(status) == RADIX_KERNEL_NOT_MAPPED)
		return ENOMEM;
	return radix::to_errno(status);
}
#endif

namespace {

// Waits on the futex at `pointer`, made with `syscall`.
int futex_wait(radix_syscall_fn *syscall, int *pointer, int expected,
		const struct timespec *time) {
	uint64_t timeout = 0;
	if(time) {
		timeout = ns_of(time);
		// 0 means no limit to the kernel: the shortest wait instead.
		if(!timeout)
			timeout = 1;
	}
	uint64_t status = radix_address_space_futex_wait_with(syscall, radix::SLOT_SPACE,
			reinterpret_cast<uint64_t>(pointer), static_cast<uint32_t>(expected), timeout);
	return radix::to_errno(status);
}

} // namespace

int Sysdeps<FutexWait>::operator()(int *pointer, int expected, const struct timespec *time) {
	return futex_wait(radix_syscall, pointer, expected, time);
}

#ifndef MLIBC_BUILDING_RTLD
// The wait of a cancellation point: ECANCELED for a cancel that is due,
// which the caller acts on (radix.hpp's cancellable_masked).
int Sysdeps<CancellableFutexWait>::operator()(int *pointer, int expected,
		const struct timespec *time) {
	return futex_wait(radix::cancellable_masked, pointer, expected, time);
}

// SIGCANCEL's handler found the thread at `uctx`, whose cancellation is
// enabled and asked for: if it is about to make a cancellable system call
// (x86_64/cancel.S), or to make one again, it acts on the cancel there as
// the handler returns.
int Sysdeps<CancelInContext>::operator()(ucontext_t *uctx) {
	auto &pc = uctx->uc_mcontext.gregs[REG_RIP];
	auto between = [pc](const char *begin, const char *end) {
		return pc >= reinterpret_cast<uintptr_t>(begin) && pc < reinterpret_cast<uintptr_t>(end);
	};
	if(between(__radix_cancel_begin, __radix_cancel_end))
		pc = reinterpret_cast<uintptr_t>(__radix_cancel_now);
	else if(between(__radix_cancel_masked_begin, __radix_cancel_masked_end))
		pc = reinterpret_cast<uintptr_t>(__radix_cancel_masked_now);
	else
		return 0;
	return 1;
}
#endif

int Sysdeps<FutexWake>::operator()(int *pointer, bool all) {
	struct radix_address_space_futex_wake_results r;
	return radix::to_errno(radix_address_space_futex_wake(radix::SLOT_SPACE,
			reinterpret_cast<uint64_t>(pointer), all ? INT32_MAX : 1, &r));
}

namespace {

// The CPU time in nanoseconds of the thread or process that the negative
// clock id `clock` is the clock of. A thread of another process, and a
// thread or process that is not there, are EINVAL, as on Linux.
int cpu_clock_ns(int clock, uint64_t *ns) {
	uint64_t id;
	bool process;
	if(int e = radix::cpu_clock(clock, &id, &process); e)
		return e;
	struct radix_process_cpu_time_results r;
	if(uint64_t status = radix_process_cpu_time(radix::SLOT_PROCESS, id, process, &r); status) {
		int e = radix::to_errno(status);
		return e == ESRCH ? EINVAL : e;
	}
	*ns = r.ns;
	return 0;
}

} // namespace

int Sysdeps<ClockGet>::operator()(int clock, time_t *secs, long *nanos) {
	if(clock < 0) {
		uint64_t ns;
		if(int e = cpu_clock_ns(clock, &ns); e)
			return e;
		*secs = static_cast<time_t>(ns / 1000000000);
		*nanos = static_cast<long>(ns % 1000000000);
		return 0;
	}
	enum radix_clock_kind kind;
	if(int e = radix::clock_kind(clock, &kind); e)
		return e;
	uint64_t ns;
	if(!radix::vdso_clock(kind, &ns)) {
		struct radix_process_clock_results r;
		uint64_t status = radix_process_clock(radix::SLOT_PROCESS, kind, &r);
		if(status)
			return radix::to_errno(status);
		ns = r.ns;
	}
	*secs = static_cast<time_t>(ns / 1000000000);
	*nanos = static_cast<long>(ns % 1000000000);
	return 0;
}

int Sysdeps<ClockGetres>::operator()(int clock, time_t *secs, long *nanos) {
	enum radix_clock_kind kind;
	if(clock < 0) {
		// Reading the clock proves that it is there.
		uint64_t ns;
		if(int e = cpu_clock_ns(clock, &ns); e)
			return e;
	} else if(int e = radix::clock_kind(clock, &kind); e) {
		return e;
	}
	*secs = 0;
	*nanos = 1;
	return 0;
}

// Sets the time of day through the clock capability in SLOT_CLOCK
// (radix-clock(2)), which only a program given admin.time holds, and one
// elevate(8) runs: EPERM without it, as Linux without CAP_SYS_TIME. The
// other clocks cannot be set (EINVAL), as on Linux.
int Sysdeps<ClockSet>::operator()(int clock, time_t secs, long nanos) {
	if(clock != CLOCK_REALTIME)
		return EINVAL;
	if(secs < 0 || nanos < 0 || nanos >= 1000000000
			|| static_cast<uint64_t>(secs) > UINT64_MAX / 1000000000 - 1)
		return EINVAL;
	uint64_t ns = static_cast<uint64_t>(secs) * 1000000000 + static_cast<uint64_t>(nanos);
	uint64_t status = radix_clock_set(RADIX_STARTUP_SLOT_CLOCK, ns);
	if(!status)
		return 0;
	if(RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN) {
		switch(RADIX_STATUS_CODE(status)) {
		case RADIX_KERNEL_EMPTY_SLOT:
		case RADIX_KERNEL_NO_SUCH_SLOT:
		case RADIX_KERNEL_WRONG_KIND:
		case RADIX_KERNEL_MISSING_RIGHTS: return EPERM;
		default: break;
		}
	}
	return radix::to_errno(status);
}

int Sysdeps<Sleep>::operator()(time_t *secs, long *nanos) {
	struct timespec want = {*secs, *nanos};
	uint64_t ns = ns_of(&want);
	if(!ns) {
#ifndef MLIBC_BUILDING_RTLD
		// A cancellation point all the same.
		thread_testcancel();
#endif
		return 0;
	}
	time_t start_secs;
	long start_nanos;
	sysdep<ClockGet>(CLOCK_MONOTONIC, &start_secs, &start_nanos);
	// A futex nobody wakes: the wait ends when the time has passed, when a
	// signal comes, or early, as the machine wakes from its own sleep: then
	// the rest is still to go. A cancellation point.
	int word = 0;
	uint64_t left = ns;
	int e;
	do {
		uint64_t status = radix_address_space_futex_wait_with(radix::cancellable,
				radix::SLOT_SPACE, reinterpret_cast<uint64_t>(&word), 0, left);
		e = radix::to_errno(status);
		if(e == ETIMEDOUT) {
			*secs = 0;
			*nanos = 0;
			return 0;
		}
		if(e && e != EINTR)
			return e;
		time_t now_secs;
		long now_nanos;
		sysdep<ClockGet>(CLOCK_MONOTONIC, &now_secs, &now_nanos);
		uint64_t passed = static_cast<uint64_t>(now_secs - start_secs) * 1000000000
				+ static_cast<uint64_t>(now_nanos) - static_cast<uint64_t>(start_nanos);
		left = passed < ns ? ns - passed : 0;
	} while(!e && left);
	*secs = static_cast<time_t>(left / 1000000000);
	*nanos = static_cast<long>(left % 1000000000);
	return e;
}

int Sysdeps<GetEntropy>::operator()(void *buffer, size_t length) {
	auto bytes = static_cast<char *>(buffer);
	while(length) {
		size_t n = length < 256 ? length : 256;
		if(uint64_t status = radix_random_read(radix::SLOT_RANDOM, bytes, n); status)
			return radix::to_errno(status);
		bytes += n;
		length -= n;
	}
	return 0;
}

#ifndef MLIBC_BUILDING_RTLD
namespace {

// Reads the first line of a file of /kernel into `out` (`size` bytes, with
// its NUL), without the newline. Returns whether it could.
bool read_sys(const char *path, char *out, size_t size) {
	int fd;
	if(sysdep<Open>(path, O_RDONLY | O_CLOEXEC, 0, &fd))
		return false;
	ssize_t got = 0;
	int e = sysdep<Read>(fd, out, size - 1, &got);
	sysdep<Close>(fd);
	if(e || got <= 0)
		return false;
	out[got] = 0;
	if(char *newline = strchr(out, '\n'); newline)
		*newline = 0;
	return true;
}

// The number of KiB on the line of /processes/meminfo that starts with `key`
// (as "free:"), or -1 if none does.
long memory_kib(const char *key) {
	char text[1024];
	int fd;
	if(sysdep<Open>("/processes/meminfo", O_RDONLY | O_CLOEXEC, 0, &fd))
		return -1;
	ssize_t got = 0;
	int e = sysdep<Read>(fd, text, sizeof(text) - 1, &got);
	sysdep<Close>(fd);
	if(e || got <= 0)
		return -1;
	text[got] = 0;
	size_t len = strlen(key);
	for(char *line = text; *line;) {
		if(!strncmp(line, key, len))
			return strtol(line + len, nullptr, 10);
		char *next = strchr(line, '\n');
		if(!next)
			break;
		line = next + 1;
	}
	return -1;
}

} // namespace

int Sysdeps<Uname>::operator()(struct utsname *buf) {
	memset(buf, 0, sizeof(*buf));
	strncpy(buf->sysname, "Dukovo", sizeof(buf->sysname) - 1);
	if(sysdep<GetHostname>(buf->nodename, sizeof(buf->nodename)))
		strncpy(buf->nodename, "dukovo", sizeof(buf->nodename) - 1);
	// "Radix 0.9.0 (Dukovo Server 0.9.0)": the second word is the release, as
	// Linux's is its version number, and the whole line the version.
	char version[64];
	if(!read_sys("/kernel/version", version, sizeof(version)))
		strcpy(version, "Radix unknown");
	strncpy(buf->version, version, sizeof(buf->version) - 1);
	const char *release = strchr(version, ' ');
	release = release ? release + 1 : version;
	size_t length = strcspn(release, " ");
	if(length >= sizeof(buf->release))
		length = sizeof(buf->release) - 1;
	memcpy(buf->release, release, length);
	strncpy(buf->machine, "x86_64", sizeof(buf->machine) - 1);
	// No domain until networking (Phase 12): "(none)", Linux's text for
	// none, which getdomainname gives.
#if defined(_GNU_SOURCE)
	strcpy(buf->domainname, "(none)");
#else
	strcpy(buf->__domainname, "(none)");
#endif
	return 0;
}

namespace {

// The machine's name, which hostname(1) sets and discoverd(8) answers
// for as NAME.local (ADR 0338): the first line of this file, as Linux's
// /etc/hostname has it.
constexpr const char *HOSTNAME_FILE = "/system/settings/hostname";

// The name a machine has until it is given one.
constexpr const char DEFAULT_HOSTNAME[] = "dukovo";

// The longest name: what uname's nodename holds, 64 bytes, as Linux's
// HOST_NAME_MAX is (mlibc's says 255).
constexpr size_t HOSTNAME_MAX = sizeof(utsname::nodename) - 1;

} // namespace

int Sysdeps<GetHostname>::operator()(char *buffer, size_t bufsize) {
	char name[HOSTNAME_MAX + 2];
	size_t length = 0;
	if(read_sys(HOSTNAME_FILE, name, sizeof(name))) {
		length = strlen(name);
		while(length && (name[length - 1] == ' ' || name[length - 1] == '\t'
				|| name[length - 1] == '\r'))
			length--;
	}
	// None, or one too long to be a name: the default's.
	if(!length || length > HOSTNAME_MAX) {
		length = sizeof(DEFAULT_HOSTNAME) - 1;
		memcpy(name, DEFAULT_HOSTNAME, length);
	}
	if(bufsize <= length)
		return ENAMETOOLONG;
	memcpy(buffer, name, length);
	buffer[length] = 0;
	return 0;
}

// Names the machine: writes its settings' file, which an administrator
// may; EPERM for anyone else, as on Linux.
int Sysdeps<SetHostname>::operator()(const char *buffer, size_t bufsize) {
	if(bufsize > HOSTNAME_MAX || memchr(buffer, '\n', bufsize) || memchr(buffer, 0, bufsize))
		return EINVAL;
	int fd;
	if(int e = sysdep<Open>(HOSTNAME_FILE, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644, &fd); e)
		return e == EACCES || e == EROFS ? EPERM : e;
	char line[HOSTNAME_MAX + 1];
	memcpy(line, buffer, bufsize);
	line[bufsize] = '\n';
	ssize_t wrote = 0;
	int e = sysdep<Write>(fd, line, bufsize + 1, &wrote);
	sysdep<Close>(fd);
	if(e)
		return e;
	return wrote == static_cast<ssize_t>(bufsize + 1) ? 0 : EIO;
}

int Sysdeps<Sysconf>::operator()(int num, long *ret) {
	switch(num) {
	case _SC_NPROCESSORS_CONF:
	case _SC_NPROCESSORS_ONLN: {
		char cpus[32];
		*ret = 1;
		if(read_sys("/kernel/cpus", cpus, sizeof(cpus))) {
			long n = strtol(cpus, nullptr, 10);
			if(n > 0)
				*ret = n;
		}
		return 0;
	}
	// What exec takes. xargs and find put as many names into one command
	// as this allows, and exec refuses the command if it says too much.
	case _SC_ARG_MAX:
		*ret = RADIX_PROCESS_EXEC_MAX;
		return 0;
	case _SC_OPEN_MAX:
		*ret = radix::files_limit();
		return 0;
	// The processes its person may have, and -1 without a limit. Bash asks
	// at its first job.
	case _SC_CHILD_MAX: {
		struct rlimit limit;
		if(int e = sysdep<GetRlimit>(RLIMIT_NPROC, &limit); e)
			return e;
		*ret = limit.rlim_cur == RLIM_INFINITY ? -1 : static_cast<long>(limit.rlim_cur);
		return 0;
	}
	case _SC_PAGESIZE:
		*ret = 4096;
		return 0;
	case _SC_CLK_TCK:
		*ret = 100;
		return 0;
	case _SC_PHYS_PAGES:
	case _SC_AVPHYS_PAGES: {
		long kib = memory_kib(num == _SC_PHYS_PAGES ? "total:" : "free:");
		if(kib < 0)
			return EINVAL;
		*ret = kib / 4;
		return 0;
	}
	// Named semaphores: as many as sem_open's table holds, musl's 256
	// (patch 0070); unnamed ones have no limit. Python's multiprocessing
	// and concurrent.futures ask before they start.
	case _SC_SEM_NSEMS_MAX:
		*ret = 256;
		return 0;
	case _SC_SEM_VALUE_MAX:
		*ret = SEM_VALUE_MAX;
		return 0;
	// The longest name ttyname gives, with its NUL: glibc's 32, more than
	// /devices/pts/N or a serial line's /devices/<name> takes. Python's
	// os.ttyname sizes its buffer with it.
	case _SC_TTY_NAME_MAX:
		*ret = 32;
		return 0;
	default:
		// mlibc's own answer.
		return EINVAL;
	}
}
#endif

int Sysdeps<GetRlimit>::operator()(int resource, struct rlimit *limit) {
	// The RLIMIT_ numbers are the kernel's LimitKind, and RLIM_INFINITY
	// its UNLIMITED.
	if(resource < 0)
		return EINVAL;
	struct radix_process_limits_results r;
	if(uint64_t status = radix_process_limits(radix::SLOT_PROCESS,
			static_cast<enum radix_limit_kind>(resource), false, 0, 0, &r); status)
		return radix::to_errno(status);
	limit->rlim_cur = r.current;
	limit->rlim_max = r.max;
	return 0;
}

int Sysdeps<SetRlimit>::operator()(int resource, const struct rlimit *limit) {
	if(resource < 0)
		return EINVAL;
	struct radix_process_limits_results r;
	if(uint64_t status = radix_process_limits(radix::SLOT_PROCESS,
			static_cast<enum radix_limit_kind>(resource), true, limit->rlim_cur,
			limit->rlim_max, &r); status)
		return radix::to_errno(status);
	if(resource == RLIMIT_NOFILE)
		radix::set_files_limit(limit->rlim_cur);
	return 0;
}

int Sysdeps<GetCurrentStackInfo>::operator()(void **stack_base, size_t *stack_size) {
	// Only the first thread asks: pthread_getattr_np knows its other
	// threads' stacks.
	return radix::first_stack(stack_base, stack_size);
}

} // namespace mlibc
