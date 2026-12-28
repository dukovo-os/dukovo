// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Files, directories and descriptors on Radix (ADR 0064, ADR 0068).
//
// File descriptor `n` is the capability in slot FD_BASE + n: an open file
// description from radix-directory(2)'s `open` or radix-process(2)'s
// `pipe`, which the kernel gives an offset and status flags. dup derives
// a copy of the capability, which shares the description; close deletes
// it. Paths are resolved here against the working directory into a path
// beneath the root directory (SLOT_ROOT), as the kernel takes them.

#include <abi-bits/fcntl.h>
#include <bits/ensure.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/threads.hpp>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/statvfs.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/xattr.h>
#include <unistd.h>

#include "radix.hpp"

namespace {

// Whether `status` is the kernel error `code`.
bool is(uint64_t status, uint16_t code) {
	return RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN
			&& RADIX_STATUS_CODE(status) == code;
}

// Whether a call failed because its capability is of another kind than
// the call is for: a file's method on a directory, or the other way
// round, fails with no_such_method (radix-ipc(7)).
bool other_kind(uint64_t status) {
	return is(status, RADIX_KERNEL_NO_SUCH_METHOD) || is(status, RADIX_KERNEL_WRONG_KIND);
}

// The errno of a read (or with `writing` a write) that failed with
// `status`: a directory is not read as a file, and is never open for
// writing, and a descriptor not open for reading or writing is a bad one
// for it, as on Linux.
int io_errno(uint64_t status, bool writing) {
	if(other_kind(status))
		return writing ? EBADF : EISDIR;
	if(is(status, RADIX_KERNEL_MISSING_RIGHTS))
		return EBADF;
	return radix::to_errno(status);
}

// The errno of a pipe-size or owner request that failed with `status`:
// `other` if the capability is of another kind than the request is for,
// as a directory is, which the two requests name differently on Linux
// (EBADF for a pipe size, EINVAL for an owner).
int description_errno(uint64_t status, int other) {
	return other_kind(status) ? other : radix::to_errno(status);
}

// The owner F_SETOWN's `pid` names: a process, or minus a process group,
// and 0 for none. INT_MIN has no group's number to negate to: EINVAL, as
// on Linux.
int owner_of_pid(int pid, enum radix_owner_kind *kind, uint64_t *id) {
	if(pid == INT_MIN)
		return EINVAL;
	*kind = pid < 0 ? RADIX_OWNER_KIND_GROUP : RADIX_OWNER_KIND_PROCESS;
	*id = static_cast<uint64_t>(pid < 0 ? -pid : pid);
	return 0;
}

// The owner F_SETOWN_EX's `owner` names. A negative number names no
// thread, process or group: ESRCH, as on Linux. The kernel's kinds have
// F_OWNER_TID's, F_OWNER_PID's and F_OWNER_PGRP's numbers, which also
// fill F_GETOWN_EX's `type`.
int owner_of_ex(const struct f_owner_ex *owner, enum radix_owner_kind *kind, uint64_t *id) {
	if(!owner)
		return EFAULT;
	if(owner->type < F_OWNER_TID || owner->type > F_OWNER_PGRP)
		return EINVAL;
	if(owner->pid < 0)
		return ESRCH;
	*kind = static_cast<enum radix_owner_kind>(owner->type);
	*id = static_cast<uint64_t>(owner->pid);
	return 0;
}

// The kernel's OpenFlags for `flags`.
uint32_t open_flags(int flags) {
	// Every open asks for two: a path beneath a directory that this opens
	// fails with EXDEV at a symbolic link with an absolute target, which
	// radix::at follows from the root (ADR 0498), and a process of another
	// user that is sent the directory may not use the write right that
	// open_path takes for it (ADR 0214).
	uint32_t out = RADIX_OPEN_FLAGS_ABSOLUTE_LINKS_LEAVE | RADIX_OPEN_FLAGS_WRITES_BY_USER;
	// fchmod, fchown and futimens take a descriptor opened to read, but
	// none that only names its file. O_ACCMODE has O_PATH's bit, so this
	// comes before the short way out.
	if(!(flags & O_PATH))
		out |= RADIX_OPEN_FLAGS_CHANGES_BY_OWNER;
	// Most opens ask for no more than an access mode and close-on-exec:
	// those skip the other eight tests.
	if(!(flags & ~(O_ACCMODE | O_CLOEXEC)))
		return (flags & O_CLOEXEC) ? out | RADIX_OPEN_FLAGS_CLOSE_ON_EXEC : out;
	if(flags & O_CREAT)
		out |= RADIX_OPEN_FLAGS_CREATE;
	if(flags & O_EXCL)
		out |= RADIX_OPEN_FLAGS_EXCLUSIVE;
	if(flags & O_TRUNC)
		out |= RADIX_OPEN_FLAGS_TRUNCATE;
	if(flags & O_DIRECTORY)
		out |= RADIX_OPEN_FLAGS_DIRECTORY;
	if(flags & O_APPEND)
		out |= RADIX_OPEN_FLAGS_APPEND;
	if(flags & O_NONBLOCK)
		out |= RADIX_OPEN_FLAGS_NON_BLOCKING;
	if(flags & O_NOCTTY)
		out |= RADIX_OPEN_FLAGS_NO_TERMINAL;
	if(flags & O_CLOEXEC)
		out |= RADIX_OPEN_FLAGS_CLOSE_ON_EXEC;
	if(flags & O_NOFOLLOW)
		out |= RADIX_OPEN_FLAGS_NO_FOLLOW;
	return out;
}

// The permission bits of a mode the kernel takes: as Linux, the others
// are dropped.
uint32_t mode_bits(mode_t mode) {
	return static_cast<uint32_t>(mode) & 07777;
}

// Opens `path` with `flags` (the kernel's) and `rights` into the lowest
// free descriptor, making a file with `mode` if `flags` say to; returns 0
// and the descriptor and what it is. Inlined into open_path: as a call of
// its own it spent 25 of its 64 instructions saving and restoring
// registers.
[[gnu::always_inline]] inline int open_rights(const radix::Path &path, uint32_t flags,
		uint64_t rights, mode_t mode, int *fd, uint8_t *kind) {
	return radix::place(0, fd, [&](uint32_t slot) {
		struct radix_directory_open_results r;
		uint64_t status = radix_directory_open(path.dir, path.text, path.len, flags, rights,
				slot, mode_bits(mode), &r);
		if(!status)
			*kind = r.kind;
		return status;
	});
}

// The access mode of open's `flags`. mlibc's O_ACCMODE, as Linux's,
// takes in O_PATH, which opens a descriptor only to name a file by (to
// stat it, or to open files beneath it); that is one open for reading
// here, as Radix has nothing narrower.
int access_mode(int flags) {
	if(flags & O_PATH)
		return O_RDONLY;
	return flags & (O_RDONLY | O_WRONLY | O_RDWR);
}

// Opens `path` as POSIX's openat does, making a file with `mode`.
int open_path(const radix::Path &path, int flags, mode_t mode, int *fd) {
	// Linux 6.4 and later refuse to make a file that must be a directory,
	// and make nothing.
	if((flags & O_CREAT) && (flags & O_DIRECTORY))
		return EINVAL;
	uint32_t kernel_flags = open_flags(flags);
	uint64_t rights;
	switch(access_mode(flags)) {
	case O_WRONLY:
		rights = RADIX_RIGHTS_WRITE;
		break;
	case O_RDWR:
		rights = RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE;
		break;
	default:
		rights = RADIX_RIGHTS_READ;
		break;
	}
	uint8_t kind = 0;
	bool read_only = access_mode(flags) == O_RDONLY;
	// A directory opened to read, not only to name (O_PATH), needs its
	// read bit, as on Linux (ADR 0214), though the kernel checks it only
	// when it is listed: so opendir fails, not readdir.
	auto readable = [&](int e) {
		if(e || kind != RADIX_FILE_KIND_DIRECTORY || !read_only || (flags & O_PATH))
			return e;
		uint64_t status =
				radix_directory_check_access(radix::slot_of(*fd), ".", 1, 0, RADIX_DIRECTORY_READ_OK);
		if(!status)
			return 0;
		radix::delete_fd(*fd);
		return radix::to_errno(status);
	};
	// A directory opened for reading gets the write right too, where its
	// filesystem allows it: POSIX lets openat make files beneath any
	// directory descriptor, which takes that right here.
	if(read_only && (flags & O_DIRECTORY)) {
		int e = readable(open_rights(path, kernel_flags, RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE,
				mode, fd, &kind));
		if(e != EROFS && e != EACCES) {
			if(!e) {
				radix::set_dir_cursor(*fd, 0);
				radix::note_dir_path(*fd, path);
			}
			return e;
		}
	}
	if(int e = readable(open_rights(path, kernel_flags, rights, mode, fd, &kind)); e)
		return e;
	if(kind != RADIX_FILE_KIND_DIRECTORY)
		return 0;
	if(!read_only) {
		// POSIX opens a directory for reading only; the write right a
		// directory capability has is for making files beneath it.
		radix::delete_fd(*fd);
		return EISDIR;
	}
	radix::set_dir_cursor(*fd, 0);
	if(!(flags & O_DIRECTORY)) {
		// It turned out to be a directory: again, with the write right if
		// it may have it, in the same descriptor.
		int wider;
		uint8_t again;
		if(!open_rights(path, kernel_flags, RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, mode, &wider,
				&again)) {
			uint32_t slot = radix::slot_of(*fd);
			radix_capability_delete(slot);
			if(radix_capability_move_to(radix::slot_of(wider), slot)) {
				// It stays in the other descriptor.
				radix::fd_freed(*fd);
				*fd = wider;
			} else {
				radix::fd_freed(wider);
			}
		}
	}
	radix::note_dir_path(*fd, path);
	return 0;
}

// What the file `fd` is, as `struct stat`.
int stat_fd(int fd, struct stat *st) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_file_status f;
	uint64_t status = radix_file_stat(slot, &f, sizeof(f));
	if(!status) {
		radix::fill_stat(st, f);
		return 0;
	}
	if(!other_kind(status))
		return radix::to_errno(status);
	// A directory.
	status = radix_directory_stat(slot, ".", 1, 0, &f, sizeof(f));
	if(status)
		return radix::to_errno(status);
	radix::fill_stat(st, f);
	return 0;
}

// The kernel's PathFlags for the AT_ flags `flags`.
uint32_t path_flags(int flags) {
	return flags & AT_SYMLINK_NOFOLLOW ? RADIX_PATH_FLAGS_NO_FOLLOW : 0;
}

// What the file at `path` is, as `struct stat`: with `flags`
// AT_SYMLINK_NOFOLLOW, a symbolic link there itself.
int stat_path(const radix::Path &path, struct stat *st, int flags = 0) {
	struct radix_file_status d;
	uint64_t status =
			radix_directory_stat(path.dir, path.text, path.len, path_flags(flags), &d, sizeof(d));
	if(status)
		return radix::to_errno(status);
	radix::fill_stat(st, d);
	return 0;
}

// Removes `path`: a directory only with `directory`, which fails with
// ENOTDIR on anything else; a file only without, which fails with EISDIR
// on a directory. A symbolic link is removed itself, as a file.
int remove_path(const radix::Path &path, bool directory) {
	struct stat st;
	if(int e = stat_path(path, &st, AT_SYMLINK_NOFOLLOW); e)
		return e;
	if(directory && !S_ISDIR(st.st_mode))
		return ENOTDIR;
	if(!directory && S_ISDIR(st.st_mode))
		return EISDIR;
	return radix::to_errno(radix_directory_remove(path.dir, path.text, path.len));
}

// The rights of the capability for descriptor `fd`.
int rights_of(int fd, uint64_t *rights) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_capability_info_results info;
	if(uint64_t status = radix_capability_info(slot, &info); status)
		return radix::to_errno(status);
	*rights = info.rights;
	return 0;
}

// Linux's seals of a memory file, which are the kernel's bits.
constexpr unsigned int SEAL_SEAL = 0x1;
constexpr unsigned int SEALS_ALL = 0x3f;
// The longest name memfd_create takes, without its NUL.
constexpr size_t MEMFD_NAME_MAX = 249;

// F_ADD_SEALS of `add` for descriptor `fd`, which gives 0 in `*seals`, or
// with `adding` false F_GET_SEALS: the seals the memory file has, in
// `*seals`. As on Linux, in this order for adding: EPERM if the descriptor
// is not open for writing, EINVAL for a bit that is no seal, EINVAL for any
// file but a memory file (for reading too), EPERM if the file is sealed
// with F_SEAL_SEAL (adding none too), and EBUSY for F_SEAL_WRITE with a
// writable shared mapping.
int file_seals(int fd, uint32_t slot, bool adding, unsigned int add, int *seals) {
	if(adding) {
		uint64_t rights;
		if(int e = rights_of(fd, &rights); e)
			return e;
		if(!(rights & RADIX_RIGHTS_WRITE))
			return EPERM;
		if(add & ~SEALS_ALL)
			return EINVAL;
	}
	struct radix_file_seal_results r;
	if(uint64_t status = radix_file_seal(slot, adding ? add : 0, &r); status)
		return description_errno(status, EINVAL);
	if(adding && !add && (r.seals & SEAL_SEAL))
		return EPERM;
	*seals = adding ? 0 : static_cast<int>(r.seals);
	return 0;
}

// The errno of a lock that failed with `status`, as POSIX has it: a
// descriptor not open for what the lock guards is a bad one for it, and
// no memory for it is no locks.
int lock_errno(uint64_t status) {
	if(is(status, RADIX_KERNEL_MISSING_RIGHTS))
		return EBADF;
	if(is(status, RADIX_KERNEL_NO_MEMORY))
		return ENOLCK;
	return radix::to_errno(status);
}

// fcntl's record lock requests (F_GETLK, F_SETLK, F_SETLKW) and their
// open file description forms (F_OFD_...) with `lock` (radix-file(2)'s
// `lock` and `lock_holder`).
int record_lock(int fd, int request, struct flock *lock) {
	uint32_t slot = radix::slot_of(fd);
	bool ofd = request == F_OFD_GETLK || request == F_OFD_SETLK || request == F_OFD_SETLKW;
	bool testing = request == F_GETLK || request == F_OFD_GETLK;
	enum radix_lock_kind kind;
	switch(lock->l_type) {
	case F_RDLCK: kind = RADIX_LOCK_KIND_SHARED; break;
	case F_WRLCK: kind = RADIX_LOCK_KIND_EXCLUSIVE; break;
	case F_UNLCK:
		if(testing)
			return EINVAL;
		kind = RADIX_LOCK_KIND_NONE;
		break;
	default:
		return EINVAL;
	}
	// Linux asks open file description locks for a process number of 0.
	if(ofd && lock->l_pid)
		return EINVAL;
	// Where the range starts: counted from the start, the description's
	// offset or the end of the file.
	off_t base = 0;
	switch(lock->l_whence) {
	case SEEK_SET:
		break;
	case SEEK_CUR: {
		struct radix_file_seek_results r;
		if(uint64_t status = radix_file_seek(slot, 0, RADIX_WHENCE_CURRENT, &r); status)
			return other_kind(status) ? EINVAL : radix::to_errno(status);
		base = static_cast<off_t>(r.offset);
		break;
	}
	case SEEK_END: {
		// By its status: a seek to the end would move the offset.
		struct radix_file_status f;
		if(uint64_t status = radix_file_stat(slot, &f, sizeof(f)); status)
			return other_kind(status) ? EINVAL : radix::to_errno(status);
		base = static_cast<off_t>(f.size);
		break;
	}
	default:
		return EINVAL;
	}
	// A negative length is the bytes before the start.
	off_t start, length = lock->l_len;
	if(__builtin_add_overflow(base, lock->l_start, &start))
		return EOVERFLOW;
	if(length < 0) {
		if(length == INT64_MIN || __builtin_add_overflow(start, length, &start))
			return EINVAL;
		length = -length;
	}
	if(start < 0)
		return EINVAL;
	off_t last;
	if(length && __builtin_add_overflow(start, length - 1, &last))
		return EOVERFLOW;
	auto owner = ofd ? RADIX_LOCK_OWNER_DESCRIPTION_RANGE : RADIX_LOCK_OWNER_PROCESS;
	if(!testing) {
		// The wait for a lock is a cancellation point.
		bool wait = request == F_SETLKW || request == F_OFD_SETLKW;
		uint64_t status = radix_file_lock_with(wait ? radix::cancellable : radix_syscall, slot,
				owner, kind, start, length, wait);
		return status ? lock_errno(status) : 0;
	}
	struct radix_file_lock_holder_results r;
	if(uint64_t status = radix_file_lock_holder(slot, owner, kind, start, length, &r); status)
		return lock_errno(status);
	if(r.kind == RADIX_LOCK_KIND_NONE) {
		lock->l_type = F_UNLCK;
		return 0;
	}
	lock->l_type = r.kind == RADIX_LOCK_KIND_SHARED ? F_RDLCK : F_WRLCK;
	lock->l_whence = SEEK_SET;
	lock->l_start = static_cast<off_t>(r.start);
	lock->l_len = static_cast<off_t>(r.length);
	// An open file description's lock has no process: -1, as on Linux.
	lock->l_pid = r.process == UINT64_MAX ? -1 : static_cast<pid_t>(r.process);
	return 0;
}

// Copies descriptor `fd` into the lowest free descriptor from `min_fd`.
int dup_from(int fd, int min_fd, bool close_on_exec, int *newfd) {
	uint64_t rights;
	if(int e = rights_of(fd, &rights); e)
		return e;
	uint32_t from = radix::slot_of(fd);
	if(int e = radix::place(min_fd, newfd, [&](uint32_t slot) {
			return radix_capability_derive(from, slot, rights, 0);
		}); e)
		return e;
	radix::set_dir_cursor(*newfd, radix::dir_cursor(fd));
	radix::copy_dir_path(fd, *newfd);
	radix::note_socket_kind(*newfd, radix::socket_kind(fd));
	if(close_on_exec) {
		struct radix_capability_flags_results old;
		radix_capability_flags(radix::slot_of(*newfd), true, RADIX_SLOT_FLAGS_CLOSE_ON_EXEC, &old);
	}
	return 0;
}

// The descriptor that `path` is the name of (radix::named_descriptor), or
// -1.
int named_fd(const radix::Path &path) {
	size_t end = 0;
	int fd = path.dir == radix::SLOT_ROOT
			? radix::named_descriptor(path.text, path.len, &end) : -1;
	return fd >= 0 && end == path.len ? fd : -1;
}

// What the descriptor `from`, which a name in /devices/fd stands for, is:
// ENOENT if it is not open, as there is then no such name.
int stat_named(int from, struct stat *st) {
	uint64_t rights;
	if(rights_of(from, &rights))
		return ENOENT;
	return stat_fd(from, st);
}

// Opens descriptor `from` by its name in /devices/fd, with openat's `flags`:
// a copy of it, as dup makes, which shares its open file description and
// offset, as on the BSDs (Linux opens a file anew, at its start). As
// there, it has no more access than `from` has, and O_TRUNC does nothing.
int open_named(int from, int flags, int *fd) {
	uint64_t rights;
	if(rights_of(from, &rights))
		return ENOENT;
	struct stat st;
	if(int e = stat_fd(from, &st); e)
		return e;
	if((flags & O_CREAT) && (flags & O_EXCL))
		return EEXIST;
	bool reads = access_mode(flags) != O_WRONLY;
	bool writes = access_mode(flags) != O_RDONLY;
	if(S_ISDIR(st.st_mode) && writes)
		return EISDIR;
	if(!S_ISDIR(st.st_mode) && (flags & O_DIRECTORY))
		return ENOTDIR;
	if((reads && !(rights & RADIX_RIGHTS_READ)) || (writes && !(rights & RADIX_RIGHTS_WRITE)))
		return EACCES;
	return dup_from(from, 0, flags & O_CLOEXEC, fd);
}

} // namespace

namespace mlibc {

int Sysdeps<Open>::operator()(const char *pathname, int flags, mode_t mode, int *fd) {
	return sysdep<Openat>(AT_FDCWD, pathname, flags, mode, fd);
}

int Sysdeps<Openat>::operator()(int dirfd, const char *path, int flags, mode_t mode, int *fd) {
	return radix::at(dirfd, path, [&](const radix::Path &resolved) {
		if(int from = named_fd(resolved); from >= 0)
			return open_named(from, flags, fd);
		return open_path(resolved, flags, mode, fd);
	});
}

int Sysdeps<OpenDir>::operator()(const char *path, int *handle) {
	return sysdep<Open>(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC, 0, handle);
}

// readdir lists `.` and `..` first, as Linux does, though the kernel's
// listings leave them out: their cursors are above any a filesystem gives.
constexpr uint64_t DOTDOT_CURSOR = (uint64_t(1) << 62) | 1;
constexpr uint64_t LISTING_CURSOR = (uint64_t(1) << 62) | 2;

// Appends a dirent for `name` to the `max_size` bytes at `out`, of which
// `used` are taken; false if it does not fit.
static bool put_entry(char *out, size_t max_size, size_t &used, const char *name, size_t len,
		uint64_t next, unsigned char type) {
	size_t reclen = (offsetof(struct dirent, d_name) + len + 1 + 7) & ~size_t(7);
	if(used + reclen > max_size)
		return false;
	struct dirent *d = reinterpret_cast<struct dirent *>(out + used);
	// Listings carry no file numbers; the cursor is unique in the
	// directory, and never 0, which some programs skip.
	d->d_ino = next;
	d->d_off = static_cast<off_t>(next);
	d->d_reclen = static_cast<unsigned short>(reclen);
	d->d_type = type;
	memcpy(d->d_name, name, len);
	d->d_name[len] = 0;
	used += reclen;
	return true;
}

int Sysdeps<ReadEntries>::operator()(int handle, void *buffer, size_t max_size,
		size_t *bytes_read) {
	uint32_t slot = radix::slot_of(handle);
	if(slot == radix::NO_SLOT)
		return EBADF;
	auto out = static_cast<char *>(buffer);
	size_t used = 0;
	uint64_t cursor = radix::dir_cursor(handle);
	if(cursor == 0) {
		// Only a directory lists.
		struct radix_file_status d;
		if(uint64_t status = radix_directory_stat(slot, ".", 1, 0, &d, sizeof(d)); status)
			return other_kind(status) ? ENOTDIR : radix::to_errno(status);
		if(!put_entry(out, max_size, used, ".", 1, DOTDOT_CURSOR, DT_DIR))
			return EINVAL;
		cursor = DOTDOT_CURSOR;
	}
	if(cursor == DOTDOT_CURSOR && put_entry(out, max_size, used, "..", 2, LISTING_CURSOR, DT_DIR))
		cursor = LISTING_CURSOR;
	// A record here is at most 8 bytes longer than the kernel's (16 bytes
	// and the name, 8-byte aligned), so asking for two thirds of the room
	// always fits.
	char listed[1536];
	size_t ask = (max_size - used) * 2 / 3;
	if(ask > sizeof(listed))
		ask = sizeof(listed);
	if(cursor != DOTDOT_CURSOR) {
		struct radix_directory_list_results r;
		uint64_t from = cursor == LISTING_CURSOR ? 0 : cursor;
		if(uint64_t status = radix_directory_list(slot, from, listed, ask, &r); status) {
			if(!used)
				return radix::to_errno(status);
			r.count = 0;
		}
		size_t at = 0;
		for(uint32_t i = 0; i < r.count; i++) {
			struct radix_dir_entry entry;
			memcpy(&entry, listed + at, sizeof(entry));
			const char *name = listed + at + sizeof(entry);
			at += (sizeof(entry) + entry.name_len + 7) & ~size_t(7);
			unsigned char type;
			switch(entry.kind) {
			case RADIX_FILE_KIND_DIRECTORY: type = DT_DIR; break;
			case RADIX_FILE_KIND_BLOCK_DEVICE: type = DT_BLK; break;
			case RADIX_FILE_KIND_CHAR_DEVICE: type = DT_CHR; break;
			case RADIX_FILE_KIND_PIPE: type = DT_FIFO; break;
			case RADIX_FILE_KIND_SYMLINK: type = DT_LNK; break;
			case RADIX_FILE_KIND_SOCKET: type = DT_SOCK; break;
			default: type = DT_REG; break;
			}
			if(!put_entry(out, max_size, used, name, entry.name_len, entry.next, type))
				break;
			cursor = entry.next;
		}
	}
	radix::set_dir_cursor(handle, cursor);
	*bytes_read = used;
	return 0;
}

namespace {

// Reads up to `count` bytes of `fd` into `buf`, from `offset` or, with
// RADIX_FILE_CURRENT, the description's offset, made with `syscall`.
int read_with(radix_syscall_fn *syscall, int fd, uint64_t offset, void *buf, size_t count,
		ssize_t *bytes_read) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_file_read_results r;
	uint64_t status = radix_file_read_with(syscall, slot, offset, buf, count, &r);
	if(status)
		return io_errno(status, false);
	*bytes_read = static_cast<ssize_t>(r.count);
	return 0;
}

// Writes `count` bytes of `buf` to `fd` as read_with reads.
int write_with(radix_syscall_fn *syscall, int fd, uint64_t offset, const void *buf, size_t count,
		ssize_t *bytes_written) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_file_write_results r;
	uint64_t status = radix_file_write_with(syscall, slot, offset, buf, count, &r);
	if(status)
		return io_errno(status, true);
	*bytes_written = static_cast<ssize_t>(r.count);
	return 0;
}

} // namespace

int Sysdeps<Read>::operator()(int fd, void *buf, size_t count, ssize_t *bytes_read) {
	return read_with(radix_syscall, fd, RADIX_FILE_CURRENT, buf, count, bytes_read);
}

int Sysdeps<Write>::operator()(int fd, const void *buf, size_t count, ssize_t *bytes_written) {
	return write_with(radix_syscall, fd, RADIX_FILE_CURRENT, buf, count, bytes_written);
}

// Not in the dynamic linker, which has no threads to cancel; nor are the
// rest of the cancellation points.
#ifndef MLIBC_BUILDING_RTLD
// read(2) and write(2), cancellation points, unlike the C library's own
// reads and writes.
int Sysdeps<CancellableRead>::operator()(int fd, void *buf, size_t count, ssize_t *bytes_read) {
	return read_with(radix::cancellable, fd, RADIX_FILE_CURRENT, buf, count, bytes_read);
}

int Sysdeps<CancellableWrite>::operator()(int fd, const void *buf, size_t count,
		ssize_t *bytes_written) {
	return write_with(radix::cancellable, fd, RADIX_FILE_CURRENT, buf, count, bytes_written);
}

int Sysdeps<Pread>::operator()(int fd, void *buf, size_t n, off_t off, ssize_t *bytes_read) {
	if(off < 0)
		return radix::slot_of(fd) == radix::NO_SLOT ? EBADF : EINVAL;
	return read_with(radix::cancellable, fd, static_cast<uint64_t>(off), buf, n, bytes_read);
}

int Sysdeps<Pwrite>::operator()(int fd, const void *buf, size_t n, off_t off,
		ssize_t *bytes_written) {
	if(off < 0)
		return radix::slot_of(fd) == radix::NO_SLOT ? EBADF : EINVAL;
	return write_with(radix::cancellable, fd, static_cast<uint64_t>(off), buf, n,
			bytes_written);
}

namespace {

// One record of a socket that keeps the bounds of what is sent on it, read
// into `iovs` in turn as recvmsg puts one in its buffers: a read for each
// buffer would take a record for each, the rest of each one lost.
int read_one_record(int fd, const struct iovec *iovs, int iovc, size_t sum,
		ssize_t *bytes_read) {
	char *buffer = static_cast<char *>(malloc(sum));
	if(!buffer)
		return ENOMEM;
	ssize_t got;
	int e = read_with(radix::cancellable, fd, RADIX_FILE_CURRENT, buffer, sum, &got);
	if(!e) {
		size_t at = 0;
		for(int i = 0; i < iovc && at < static_cast<size_t>(got); i++) {
			size_t n = static_cast<size_t>(got) - at;
			if(n > iovs[i].iov_len)
				n = iovs[i].iov_len;
			memcpy(iovs[i].iov_base, buffer + at, n);
			at += n;
		}
		*bytes_read = got;
	}
	free(buffer);
	return e;
}

// One record of the buffers of `iovs`, sent in one write to a socket that
// keeps the bounds of what is sent on it, as sendmsg sends them: a write
// for each buffer would send a record for each.
int write_one_record(int fd, const struct iovec *iovs, int iovc, size_t sum,
		ssize_t *bytes_written) {
	char *buffer = static_cast<char *>(malloc(sum));
	if(!buffer)
		return ENOMEM;
	size_t at = 0;
	for(int i = 0; i < iovc; i++) {
		memcpy(buffer + at, iovs[i].iov_base, iovs[i].iov_len);
		at += iovs[i].iov_len;
	}
	int e = write_with(radix::cancellable, fd, RADIX_FILE_CURRENT, buffer, sum, bytes_written);
	free(buffer);
	return e;
}

} // namespace

// Only the first read of readv, and the first write of writev, can act on
// a cancel: one that comes after it has taken bytes leaves them for the
// call to return.
int Sysdeps<Readv>::operator()(int fd, const struct iovec *iovs, int iovc, ssize_t *bytes_read) {
	size_t sum;
	if(iovc < 0 || iovc > IOV_MAX)
		return EINVAL;
	if(int e = radix::iov_total(iovs, iovc, &sum); e)
		return e;
	// No bytes, or no buffers: a read of none, which checks the
	// descriptor as Linux's does.
	if(!sum) {
		char none;
		return read_with(radix::cancellable, fd, RADIX_FILE_CURRENT, &none, 0, bytes_read);
	}
	if(iovc > 1 && radix::keeps_bounds(radix::slot_of(fd)))
		return read_one_record(fd, iovs, iovc, sum, bytes_read);
	ssize_t total = 0;
	radix_syscall_fn *syscall = radix::cancellable;
	for(int i = 0; i < iovc; i++) {
		if(!iovs[i].iov_len)
			continue;
		ssize_t got;
		int e = read_with(syscall, fd, RADIX_FILE_CURRENT, iovs[i].iov_base, iovs[i].iov_len,
				&got);
		syscall = radix_syscall;
		if(e) {
			if(total)
				break;
			return e;
		}
		total += got;
		if(static_cast<size_t>(got) < iovs[i].iov_len)
			break;
	}
	*bytes_read = total;
	return 0;
}

int Sysdeps<Writev>::operator()(int fd, const struct iovec *iovs, int iovc,
		ssize_t *bytes_written) {
	size_t sum;
	if(iovc < 0 || iovc > IOV_MAX)
		return EINVAL;
	if(int e = radix::iov_total(iovs, iovc, &sum); e)
		return e;
	// No bytes, or no buffers: a write of none, which checks the
	// descriptor as Linux's does.
	if(!sum) {
		const char none = 0;
		return write_with(radix::cancellable, fd, RADIX_FILE_CURRENT, &none, 0, bytes_written);
	}
	// Up to PIPE_BUF bytes go in one write, which a pipe never mixes with
	// another's; and all of them to a socket that keeps records' bounds.
	if(iovc > 1 && sum > PIPE_BUF && radix::keeps_bounds(radix::slot_of(fd)))
		return write_one_record(fd, iovs, iovc, sum, bytes_written);
	if(iovc > 1 && sum <= PIPE_BUF) {
		char gathered[PIPE_BUF];
		size_t at = 0;
		for(int i = 0; i < iovc; i++) {
			memcpy(gathered + at, iovs[i].iov_base, iovs[i].iov_len);
			at += iovs[i].iov_len;
		}
		return write_with(radix::cancellable, fd, RADIX_FILE_CURRENT, gathered, sum,
				bytes_written);
	}
	ssize_t total = 0;
	radix_syscall_fn *syscall = radix::cancellable;
	for(int i = 0; i < iovc; i++) {
		if(!iovs[i].iov_len)
			continue;
		ssize_t put;
		int e = write_with(syscall, fd, RADIX_FILE_CURRENT, iovs[i].iov_base, iovs[i].iov_len,
				&put);
		syscall = radix_syscall;
		if(e) {
			if(total)
				break;
			return e;
		}
		total += put;
		if(static_cast<size_t>(put) < iovs[i].iov_len)
			break;
	}
	*bytes_written = total;
	return 0;
}
#endif

int Sysdeps<Seek>::operator()(int fd, off_t offset, int whence, off_t *new_offset) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	if(whence < SEEK_SET || whence > SEEK_END)
		return EINVAL;
	struct radix_file_seek_results r;
	uint64_t status = radix_file_seek(slot, offset, static_cast<enum radix_whence>(whence), &r);
	if(!status) {
		*new_offset = static_cast<off_t>(r.offset);
		return 0;
	}
	if(!other_kind(status))
		return radix::to_errno(status);
	// A directory: its listing's cursor, which readdir's offsets are
	// (rewinddir and seekdir).
	if(whence != SEEK_SET || offset < 0)
		return EINVAL;
	radix::set_dir_cursor(fd, static_cast<uint64_t>(offset));
	*new_offset = offset;
	return 0;
}

int Sysdeps<Close>::operator()(int fd) {
	if(radix::slot_of(fd) == radix::NO_SLOT)
		return EBADF;
	return radix::close_fd(fd);
}

// Closes the descriptors from `first` to `last`, or with CLOSE_RANGE_CLOEXEC
// marks them close-on-exec, as Linux's close_range does: a descriptor that
// fails to close is no error. CLOSE_RANGE_UNSHARE is taken and does
// nothing, as a Radix process shares its descriptor table with no other
// process.
int Sysdeps<CloseRange>::operator()(unsigned int first, unsigned int last, int flags) {
	unsigned int known = CLOSE_RANGE_UNSHARE | CLOSE_RANGE_CLOEXEC;
	if((static_cast<unsigned int>(flags) & ~known) || first > last)
		return EINVAL;
	// No descriptor is numbered past the table's last.
	unsigned int top = static_cast<unsigned int>(radix::MAX_FDS) - 1;
	if(first > top)
		return 0;
	radix::close_taken(static_cast<int>(first), static_cast<int>(last < top ? last : top),
			flags & CLOSE_RANGE_CLOEXEC);
	return 0;
}

int Sysdeps<Dup>::operator()(int fd, int flags, int *newfd) {
	return dup_from(fd, 0, flags & O_CLOEXEC, newfd);
}

int Sysdeps<Dup2>::operator()(int fd, int flags, int newfd) {
	uint32_t from = radix::slot_of(fd);
	uint32_t to = radix::slot_of(newfd);
	if(from == radix::NO_SLOT || to == radix::NO_SLOT || newfd >= radix::files_limit())
		return EBADF;
	uint64_t rights;
	if(int e = rights_of(fd, &rights); e)
		return e;
	if(fd == newfd)
		return 0;
	for(;;) {
		// Not atomic as POSIX asks: another thread may open newfd between
		// the close and the copy, which then takes it again.
		radix_capability_delete(to);
		uint64_t status = radix_capability_derive(from, to, rights, 0);
		if(!status)
			break;
		if(is(status, RADIX_KERNEL_OCCUPIED))
			continue;
		if(is(status, RADIX_KERNEL_NO_SUCH_SLOT)) {
			// Past the space's end: grow it, then try again.
			if(int e = radix::reach_slot(to); e)
				return e;
			continue;
		}
		return radix::to_errno(status);
	}
	radix::fd_taken(newfd);
	radix::set_dir_cursor(newfd, radix::dir_cursor(fd));
	radix::copy_dir_path(fd, newfd);
	radix::note_socket_kind(newfd, radix::socket_kind(fd));
	if(flags & O_CLOEXEC) {
		struct radix_capability_flags_results old;
		radix_capability_flags(to, true, RADIX_SLOT_FLAGS_CLOSE_ON_EXEC, &old);
	}
	return 0;
}

int Sysdeps<Fcntl>::operator()(int fd, int request, va_list args, int *result) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	switch(request) {
	case F_DUPFD:
	case F_DUPFD_CLOEXEC: {
		int min_fd = va_arg(args, int);
		if(min_fd < 0 || min_fd >= radix::files_limit())
			return EINVAL;
		return dup_from(fd, min_fd, request == F_DUPFD_CLOEXEC, result);
	}
	case F_GETFD: {
		struct radix_capability_flags_results r;
		if(uint64_t status = radix_capability_flags(slot, false, 0, &r); status)
			return radix::to_errno(status);
		*result = (r.flags & RADIX_SLOT_FLAGS_CLOSE_ON_EXEC) ? FD_CLOEXEC : 0;
		return 0;
	}
	case F_SETFD: {
		int value = va_arg(args, int);
		struct radix_capability_flags_results r;
		uint32_t flags = (value & FD_CLOEXEC) ? RADIX_SLOT_FLAGS_CLOSE_ON_EXEC : 0;
		*result = 0;
		return radix::to_errno(radix_capability_flags(slot, true, flags, &r));
	}
	case F_GETFL: {
		uint64_t rights;
		if(int e = rights_of(fd, &rights); e)
			return e;
		bool reads = rights & RADIX_RIGHTS_READ;
		bool writes = rights & RADIX_RIGHTS_WRITE;
		int flags = reads && writes ? O_RDWR : writes ? O_WRONLY : O_RDONLY;
		struct radix_file_status_flags_results r;
		uint64_t status = radix_file_status_flags(slot, false, 0, &r);
		if(!status) {
			if(r.flags & RADIX_DESCRIPTION_FLAGS_APPEND)
				flags |= O_APPEND;
			if(r.flags & RADIX_DESCRIPTION_FLAGS_NON_BLOCKING)
				flags |= O_NONBLOCK;
		} else if(!other_kind(status)) {
			return radix::to_errno(status);
		} else {
			// A directory is open for reading only, though its capability
			// may have the write right, for making files beneath it.
			flags = O_RDONLY | O_DIRECTORY;
		}
		*result = flags;
		return 0;
	}
	case F_SETFL: {
		int value = va_arg(args, int);
		uint32_t flags = 0;
		if(value & O_APPEND)
			flags |= RADIX_DESCRIPTION_FLAGS_APPEND;
		if(value & O_NONBLOCK)
			flags |= RADIX_DESCRIPTION_FLAGS_NON_BLOCKING;
		struct radix_file_status_flags_results r;
		uint64_t status = radix_file_status_flags(slot, true, flags, &r);
		*result = 0;
		// Directories have no status flags to set.
		if(other_kind(status))
			return 0;
		return radix::to_errno(status);
	}
	case F_GETLK:
	case F_OFD_GETLK:
	case F_SETLK:
	case F_SETLKW:
	case F_OFD_SETLK:
	case F_OFD_SETLKW:
		*result = 0;
		return record_lock(fd, request, va_arg(args, struct flock *));
	case F_ADD_SEALS:
	case F_GET_SEALS: {
		bool adding = request == F_ADD_SEALS;
		unsigned int add = adding ? va_arg(args, unsigned int) : 0;
		return file_seals(fd, slot, adding, add, result);
	}
	case F_GETPIPE_SZ:
	case F_SETPIPE_SZ: {
		// Linux reads the size as unsigned, so that a negative one is a size
		// past 2^31, which the kernel refuses.
		bool set = request == F_SETPIPE_SZ;
		uint64_t size = set ? va_arg(args, unsigned int) : 0;
		struct radix_file_pipe_size_results r;
		if(uint64_t status = radix_file_pipe_size(slot, set, size, &r); status)
			return description_errno(status, EBADF);
		*result = static_cast<int>(r.size);
		return 0;
	}
	case F_GETOWN: {
		struct radix_file_owner_results r;
		if(uint64_t status = radix_file_owner(slot, false, RADIX_OWNER_KIND_THREAD, 0, &r); status)
			return description_errno(status, EINVAL);
		// A group's number is given negated.
		int number = static_cast<int>(r.id);
		*result = r.kind == RADIX_OWNER_KIND_GROUP ? -number : number;
		return 0;
	}
	case F_GETOWN_EX: {
		auto *owner = va_arg(args, struct f_owner_ex *);
		if(!owner)
			return EFAULT;
		struct radix_file_owner_results r;
		if(uint64_t status = radix_file_owner(slot, false, RADIX_OWNER_KIND_THREAD, 0, &r); status)
			return description_errno(status, EINVAL);
		owner->type = static_cast<int>(r.kind);
		owner->pid = static_cast<pid_t>(r.id);
		*result = 0;
		return 0;
	}
	case F_SETOWN:
	case F_SETOWN_EX: {
		enum radix_owner_kind kind;
		uint64_t id;
		int e;
		if(request == F_SETOWN)
			e = owner_of_pid(va_arg(args, int), &kind, &id);
		else
			e = owner_of_ex(va_arg(args, const struct f_owner_ex *), &kind, &id);
		if(e)
			return e;
		struct radix_file_owner_results r;
		if(uint64_t status = radix_file_owner(slot, true, kind, id, &r); status)
			return description_errno(status, EINVAL);
		*result = 0;
		return 0;
	}
	default:
		return EINVAL;
	}
}

int Sysdeps<Stat>::operator()(mlibc::fsfd_target fsfdt, int fd, const char *path, int flags,
		struct stat *statbuf) {
	switch(fsfdt) {
	case fsfd_target::fd:
		return stat_fd(fd, statbuf);
	case fsfd_target::fd_path:
		if((flags & AT_EMPTY_PATH) && path && !*path)
			return stat_fd(fd, statbuf);
		break;
	case fsfd_target::path:
		fd = AT_FDCWD;
		break;
	default:
		return EINVAL;
	}
	return radix::at(fd, path, [&](const radix::Path &resolved) {
		if(int from = named_fd(resolved); from >= 0)
			return stat_named(from, statbuf);
		return stat_path(resolved, statbuf, flags);
	});
}

int Sysdeps<Statvfs>::operator()(const char *path, struct statvfs *out) {
	// Opened only to be asked about: a terminal does not become the
	// controlling one, and a named pipe does not wait for a writer.
	int fd;
	if(int e = sysdep<Open>(path, O_RDONLY | O_CLOEXEC | O_NOCTTY | O_NONBLOCK, 0, &fd); e)
		return e;
	int e = sysdep<Fstatvfs>(fd, out);
	sysdep<Close>(fd);
	return e;
}

namespace {

// Fills `out` from the figures of a filesystem, as radix-directory(2)'s
// `info` and radix-file(2)'s `filesystem_info` give them.
template<typename Results>
void fill_statvfs(const Results &r, struct statvfs *out) {
	memset(out, 0, sizeof(*out));
	out->f_bsize = r.block_size;
	out->f_frsize = r.block_size;
	out->f_blocks = r.blocks;
	out->f_bfree = r.free;
	out->f_bavail = r.free;
	out->f_files = r.files;
	out->f_ffree = r.free_files;
	out->f_favail = r.free_files;
	out->f_namemax = NAME_MAX;
	if(r.flags & RADIX_MOUNT_FLAGS_READ_ONLY)
		out->f_flag |= ST_RDONLY;
}

} // namespace

int Sysdeps<Fstatvfs>::operator()(int fd, struct statvfs *out) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_directory_info_results directory;
	uint64_t status = radix_directory_info(slot, &directory);
	if(!status) {
		fill_statvfs(directory, out);
		return 0;
	}
	if(!other_kind(status))
		return radix::to_errno(status);
	struct radix_file_filesystem_info_results file;
	if(status = radix_file_filesystem_info(slot, &file); status)
		return radix::to_errno(status);
	fill_statvfs(file, out);
	return 0;
}

int Sysdeps<Access>::operator()(const char *path, int mode) {
	return sysdep<Faccessat>(AT_FDCWD, path, mode, 0);
}

int Sysdeps<Faccessat>::operator()(int dirfd, const char *pathname, int mode, int flags) {
	if(mode & ~(R_OK | W_OK | X_OK))
		return EINVAL;
	// The kernel asks the second gate for the name the directory acts for
	// (ADR 0214): a process's real and effective IDs are the same, so
	// AT_EACCESS changes nothing.
	uint32_t want = (mode & R_OK ? RADIX_DIRECTORY_READ_OK : 0)
			| (mode & W_OK ? RADIX_DIRECTORY_WRITE_OK : 0)
			| (mode & X_OK ? RADIX_DIRECTORY_EXECUTE_OK : 0);
	return radix::at(dirfd, pathname, [&](const radix::Path &resolved) {
		struct stat st;
		if(int from = named_fd(resolved); from >= 0)
			return stat_named(from, &st);
		return radix::to_errno(radix_directory_check_access(resolved.dir, resolved.text,
				resolved.len, path_flags(flags), want));
	});
}

int Sysdeps<Mkdir>::operator()(const char *path, mode_t mode) {
	return sysdep<Mkdirat>(AT_FDCWD, path, mode);
}

int Sysdeps<Mkdirat>::operator()(int dirfd, const char *path, mode_t mode) {
	return radix::at(dirfd, path, [&](const radix::Path &resolved) {
		return radix::to_errno(radix_directory_make_directory(resolved.dir, resolved.text,
				resolved.len, mode_bits(mode)));
	});
}

int Sysdeps<Rmdir>::operator()(const char *path) {
	return sysdep<Unlinkat>(AT_FDCWD, path, AT_REMOVEDIR);
}

int Sysdeps<Unlinkat>::operator()(int dirfd, const char *path, int flags) {
	return radix::at(dirfd, path, [&](const radix::Path &resolved) {
		return remove_path(resolved, flags & AT_REMOVEDIR);
	});
}

int Sysdeps<Rename>::operator()(const char *path, const char *new_path) {
	return sysdep<Renameat>(AT_FDCWD, path, AT_FDCWD, new_path);
}

int Sysdeps<Renameat>::operator()(int olddirfd, const char *old_path, int newdirfd,
		const char *new_path) {
	return radix::at2(olddirfd, old_path, newdirfd, new_path,
			[&](const radix::Path &from, const radix::Path &to) {
		return radix_directory_rename(from.dir, from.text, from.len, to.dir, to.text, to.len);
	});
}

// The directory's set_size, which opens nothing, so that watches hear of
// the change alone, as on Linux (ADR 0615).
int Sysdeps<Truncate>::operator()(const char *path, off_t length) {
	if(length < 0)
		return EINVAL;
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(int from = named_fd(resolved); from >= 0)
			return sysdep<Ftruncate>(from, static_cast<size_t>(length));
		return radix::to_errno(radix_directory_set_size(resolved.dir, resolved.text,
				resolved.len, static_cast<uint64_t>(length)));
	});
}

// As on Linux, a negative length, a descriptor not open for writing and
// one that is no file are EINVAL. ftruncate passes its off_t as it is.
int Sysdeps<Ftruncate>::operator()(int fd, size_t size) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	if(static_cast<off_t>(size) < 0)
		return EINVAL;
	uint64_t status = radix_file_set_size(slot, size);
	if(other_kind(status) || is(status, RADIX_KERNEL_MISSING_RIGHTS))
		return EINVAL;
	int e = radix::to_errno(status);
	return e == EOPNOTSUPP ? EINVAL : e;
}

// posix_fallocate's errors in Linux's order: a negative offset or a
// length that is not positive, then a descriptor not open for writing (a
// directory never is), a pipe, anything but a file, and an end past the
// largest offset. posix_fallocate passes its off_t length as it is.
int Sysdeps<Fallocate>::operator()(int fd, off_t offset, size_t size) {
	auto length = static_cast<off_t>(size);
	if(offset < 0 || length <= 0)
		return EINVAL;
	struct stat st;
	if(int e = stat_fd(fd, &st); e)
		return e;
	uint64_t rights;
	if(int e = rights_of(fd, &rights); e)
		return e;
	if(S_ISDIR(st.st_mode) || !(rights & RADIX_RIGHTS_WRITE))
		return EBADF;
	if(S_ISFIFO(st.st_mode))
		return ESPIPE;
	if(!S_ISREG(st.st_mode))
		return ENODEV;
	if(length > INT64_MAX - offset)
		return EFBIG;
	off_t end = offset + length;
	if(end <= st.st_size)
		return 0;
	return sysdep<Ftruncate>(fd, end);
}

// A cancellation point, as fdatasync is.
int Sysdeps<Fsync>::operator()(int fd) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	uint64_t status = radix_file_sync_with(radix::cancellable, slot);
	if(other_kind(status))
		status = radix_directory_sync_with(radix::cancellable, slot);
	return radix::to_errno(status);
}

int Sysdeps<Fdatasync>::operator()(int fd) {
	return sysdep<Fsync>(fd);
}

void Sysdeps<Sync>::operator()() {
	// A sync of the tree's root syncs every filesystem (radix-files(7)).
	radix_directory_sync(radix::SLOT_ROOT);
}

namespace {

// Makes the directory at `resolved`, beneath the root, the working
// directory: `path` as the program gave it.
int enter(const radix::Path &resolved, const char *path) {
	// One call (radix-directory(2)'s `enter`, ADR 0800): a directory the
	// caller may search, as on Linux (ADR 0214), and where it really is,
	// links followed, so that getcwd says so and `..` from it leads where
	// the kernel's would. The kernel notes it for /processes
	// (radix-proc(5)). The path is beneath the root: after a `/`, with
	// room for the NUL.
	char absolute[radix::PATH_MAX_BYTES];
	struct radix_directory_enter_results r;
	if(uint64_t status = radix_directory_enter(resolved.dir, resolved.text, resolved.len,
			absolute + 1, sizeof(absolute) - 2, &r); status)
		return radix::path_errno(radix::to_errno(status), AT_FDCWD, path, resolved);
	absolute[0] = '/';
	if(r.len == 1 && absolute[1] == '.')
		absolute[1] = 0;
	else
		absolute[r.len + 1] = 0;
	return radix::set_cwd(absolute);
}

// Makes the directory `there`, found by a descriptor or beneath one, the
// working directory. A descriptor does not know its own path, so `noted` is
// made of the one that the C library noted for it (ADR 0089), and has to
// lead there still.
int enter_noted(const radix::Path &noted, const struct stat &there) {
	struct stat st;
	if(int e = stat_path(noted, &st); e)
		return radix::path_errno(e, AT_FDCWD, "/", noted);
	if(st.st_dev != there.st_dev || st.st_ino != there.st_ino)
		return ENOENT;
	return enter(noted, "/");
}

} // namespace

int Sysdeps<Chdir>::operator()(const char *path) {
	radix::Path resolved;
	if(int e = radix::resolve(AT_FDCWD, path, &resolved); e)
		return e;
	if(int fd = named_fd(resolved); fd >= 0) {
		int e = sysdep<Fchdir>(fd);
		return e == EBADF ? ENOENT : e;
	}
	if(resolved.dir == radix::SLOT_ROOT)
		return enter(resolved, path);
	// Beneath a directory descriptor, by its name.
	struct stat there;
	if(int e = sysdep<Stat>(mlibc::fsfd_target::path, 0, path, 0, &there); e)
		return e;
	if(int e = radix::from_root(&resolved); e)
		return e == EXDEV ? ENOSYS : e;
	return enter_noted(resolved, there);
}

int Sysdeps<Fchdir>::operator()(int fd) {
	struct stat there;
	if(int e = stat_fd(fd, &there); e)
		return e;
	if(!S_ISDIR(there.st_mode))
		return ENOTDIR;
	// A descriptor from before exec has no path.
	radix::Path noted;
	if(int e = radix::from_root(fd, ".", 1, &noted); e)
		return e == EXDEV ? ENOSYS : e;
	return enter_noted(noted, there);
}

int Sysdeps<GetCwd>::operator()(char *buffer, size_t size) {
	const char *dir = radix::cwd();
	size_t len = strlen(dir);
	if(len + 1 > size)
		return ERANGE;
	memcpy(buffer, dir, len + 1);
	return 0;
}

// chroot(2) fails with ENOSYS: the C library keeps the root each POSIX
// program is given (radix-posix(7)), and no call changes it. Linux
// programs have the Linux table's chroot (ADR 0639). mlibc would fail the
// call the same way without this sysdep, but would print a warning first.
int Sysdeps<Chroot>::operator()(const char *) {
	return ENOSYS;
}

int Sysdeps<Readlink>::operator()(const char *path, void *buffer, size_t max_size,
		ssize_t *length) {
	return sysdep<Readlinkat>(AT_FDCWD, path, buffer, max_size, length);
}

int Sysdeps<Readlinkat>::operator()(int dirfd, const char *path, void *buffer, size_t max_size,
		ssize_t *length) {
	return radix::at(dirfd, path, [&](const radix::Path &resolved) {
		struct radix_directory_read_link_results r;
		if(uint64_t status = radix_directory_read_link(resolved.dir, resolved.text, resolved.len,
				buffer, max_size, &r); status)
			return radix::to_errno(status);
		// What did not fit is cut off, as POSIX has it.
		*length = static_cast<ssize_t>(r.len < max_size ? r.len : max_size);
		return 0;
	});
}

int Sysdeps<Realpath>::operator()(const char *path, char *out, size_t size) {
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(size < 2)
			return ERANGE;
		// A descriptor's name leads to no other.
		if(int from = named_fd(resolved); from >= 0) {
			struct stat st;
			if(int e = stat_named(from, &st); e)
				return e;
			if(resolved.len + 2 > size)
				return ENAMETOOLONG;
			out[0] = '/';
			memcpy(out + 1, resolved.text, resolved.len + 1);
			return 0;
		}
		// The kernel's answer is beneath the root, or beneath the directory
		// descriptor whose name `path` starts with: after a `/`, or after
		// that name, with room for the NUL.
		size_t start = 0;
		if(resolved.dir != radix::SLOT_ROOT) {
			while(path[start] == '/')
				start++;
			size_t end = 0;
			radix::named_descriptor(path + start, strlen(path + start), &end);
			if(end + 3 > size)
				return ENAMETOOLONG;
			memcpy(out + 1, path + start, end);
			start = end + 1;
		}
		out[0] = '/';
		out[start] = '/';
		size_t room = size - start - 2;
		struct radix_directory_real_path_results r;
		if(uint64_t status = radix_directory_real_path(resolved.dir, resolved.text,
				resolved.len, out + start + 1, room, &r); status)
			return radix::to_errno(status);
		if(r.len > room)
			return ENAMETOOLONG;
		if(r.len == 1 && out[start + 1] == '.')
			out[start ? start : 1] = 0;
		else
			out[start + r.len + 1] = 0;
		return 0;
	});
}

int Sysdeps<Link>::operator()(const char *old_path, const char *new_path) {
	return sysdep<Linkat>(AT_FDCWD, old_path, AT_FDCWD, new_path, 0);
}

int Sysdeps<Linkat>::operator()(int olddirfd, const char *old_path, int newdirfd,
		const char *new_path, int flags) {
	if(flags & ~AT_SYMLINK_FOLLOW)
		return EINVAL;
	uint32_t link_flags = flags & AT_SYMLINK_FOLLOW ? RADIX_LINK_FLAGS_FOLLOW : 0;
	int e = radix::at2(olddirfd, old_path, newdirfd, new_path,
			[&](const radix::Path &from, const radix::Path &to) {
		return radix_directory_link(from.dir, from.text, from.len, link_flags, to.dir, to.text,
				to.len);
	});
	// Linux refuses a directory with EPERM, as POSIX allows.
	return e == EISDIR ? EPERM : e;
}

int Sysdeps<Symlink>::operator()(const char *target_path, const char *link_path) {
	return sysdep<Symlinkat>(target_path, AT_FDCWD, link_path);
}

int Sysdeps<Symlinkat>::operator()(const char *target_path, int dirfd, const char *link_path) {
	if(!target_path)
		return EFAULT;
	size_t len = strlen(target_path);
	if(!len)
		return ENOENT;
	if(len >= radix::PATH_MAX_BYTES)
		return ENAMETOOLONG;
	return radix::at(dirfd, link_path, [&](const radix::Path &resolved) {
		return radix::to_errno(radix_directory_make_link(resolved.dir, resolved.text,
				resolved.len, target_path, len));
	});
}

int Sysdeps<Chmod>::operator()(const char *pathname, mode_t mode) {
	return sysdep<Fchmodat>(AT_FDCWD, pathname, mode, 0);
}

namespace {

// Changes the owner, group or mode of the file or directory `fd` (ADR
// 0213), each that is RADIX_DIRECTORY_KEEP staying: a directory's
// capability takes the change as its own ".".
int set_access_fd(int fd, uint32_t owner, uint32_t group, uint32_t mode) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	uint64_t status = radix_file_set_access(slot, owner, group, mode);
	if(other_kind(status))
		status = radix_directory_set_access(slot, ".", 1, 0, owner, group, mode);
	return radix::to_errno(status);
}

// Changes the owner, group or mode of the file at `path`, as
// set_access_fd does; with `flags` AT_SYMLINK_NOFOLLOW, of a symbolic
// link there itself, whose mode cannot change (EOPNOTSUPP).
int set_access_path(const radix::Path &path, int flags, uint32_t owner, uint32_t group,
		uint32_t mode) {
	if(int from = named_fd(path); from >= 0)
		return set_access_fd(from, owner, group, mode);
	return radix::to_errno(radix_directory_set_access(path.dir, path.text, path.len,
			path_flags(flags), owner, group, mode));
}

// An owner or group of chown's as set_access takes it: -1 leaves it.
uint32_t kept_id(uint32_t id) {
	return id == static_cast<uint32_t>(-1) ? RADIX_DIRECTORY_KEEP : id;
}

} // namespace

int Sysdeps<Fchmod>::operator()(int fd, mode_t mode) {
	return set_access_fd(fd, RADIX_DIRECTORY_KEEP, RADIX_DIRECTORY_KEEP, mode_bits(mode));
}

int Sysdeps<Fchmodat>::operator()(int fd, const char *pathname, mode_t mode, int flags) {
	if(flags & ~AT_SYMLINK_NOFOLLOW)
		return EINVAL;
	return radix::at(fd, pathname, [&](const radix::Path &resolved) {
		return set_access_path(resolved, flags, RADIX_DIRECTORY_KEEP, RADIX_DIRECTORY_KEEP,
				mode_bits(mode));
	});
}

int Sysdeps<Fchownat>::operator()(int dirfd, const char *pathname, uid_t owner, gid_t group,
		int flags) {
	if(flags & ~(AT_EMPTY_PATH | AT_SYMLINK_NOFOLLOW))
		return EINVAL;
	if((flags & AT_EMPTY_PATH) && pathname && !*pathname)
		return set_access_fd(dirfd, kept_id(owner), kept_id(group), RADIX_DIRECTORY_KEEP);
	return radix::at(dirfd, pathname, [&](const radix::Path &resolved) {
		return set_access_path(resolved, flags, kept_id(owner), kept_id(group),
				RADIX_DIRECTORY_KEEP);
	});
}

namespace {

// A time of utimensat's as set_times takes it: TIME_OMIT, TIME_NOW, or
// nanoseconds since 1970, which cannot be before 1970 or past 2554.
int kernel_time(const struct timespec &ts, uint64_t *out) {
	if(ts.tv_nsec == UTIME_OMIT) {
		*out = RADIX_FILE_TIME_OMIT;
		return 0;
	}
	if(ts.tv_nsec == UTIME_NOW) {
		*out = RADIX_FILE_TIME_NOW;
		return 0;
	}
	if(ts.tv_nsec < 0 || ts.tv_nsec >= 1000000000 || ts.tv_sec < 0)
		return EINVAL;
	uint64_t nsec = ts.tv_nsec;
	if(static_cast<uint64_t>(ts.tv_sec) > (RADIX_FILE_TIME_NOW - 1 - nsec) / 1000000000)
		return EINVAL;
	*out = static_cast<uint64_t>(ts.tv_sec) * 1000000000 + nsec;
	return 0;
}

} // namespace

int Sysdeps<Utimensat>::operator()(int dirfd, const char *pathname, const struct timespec times[2],
		int flags) {
	uint64_t accessed = RADIX_FILE_TIME_NOW, modified = RADIX_FILE_TIME_NOW;
	if(times) {
		if(int e = kernel_time(times[0], &accessed); e)
			return e;
		if(int e = kernel_time(times[1], &modified); e)
			return e;
	}
	if(!pathname) {
		// futimens: a file, or a directory as its own ".".
		uint32_t slot = radix::slot_of(dirfd);
		if(slot == radix::NO_SLOT)
			return EBADF;
		uint64_t status = radix_file_set_times(slot, accessed, modified);
		if(other_kind(status))
			status = radix_directory_set_times(slot, ".", 1, accessed, modified, 0);
		return radix::to_errno(status);
	}
	return radix::at(dirfd, pathname, [&](const radix::Path &resolved) {
		return radix::to_errno(radix_directory_set_times(resolved.dir, resolved.text,
				resolved.len, accessed, modified, path_flags(flags)));
	});
}

int Sysdeps<Umask>::operator()(mode_t mode, mode_t *old) {
	// Kept by the kernel, so that exec keeps it, and applied by it to
	// what a program makes (ADR 0213).
	struct radix_process_file_mask_results r;
	if(uint64_t status = radix_process_file_mask(radix::SLOT_PROCESS, true, mode & 0777, &r);
			status)
		return radix::to_errno(status);
	*old = static_cast<mode_t>(r.mask);
	return 0;
}

int Sysdeps<Mkfifoat>::operator()(int dirfd, const char *path, mode_t mode) {
	return sysdep<Mknodat>(dirfd, path, S_IFIFO | (mode & 07777), 0);
}

int Sysdeps<Mknodat>::operator()(int dirfd, const char *path, int mode, int dev) {
	enum radix_file_kind kind;
	uint64_t device = 0;
	switch(mode & S_IFMT) {
	case 0:
	case S_IFREG:
		kind = RADIX_FILE_KIND_FILE;
		break;
	case S_IFIFO:
		kind = RADIX_FILE_KIND_PIPE;
		break;
	case S_IFSOCK:
		kind = RADIX_FILE_KIND_SOCKET;
		break;
	case S_IFCHR:
	case S_IFBLK:
		kind = (mode & S_IFMT) == S_IFCHR ? RADIX_FILE_KIND_CHAR_DEVICE
				: RADIX_FILE_KIND_BLOCK_DEVICE;
		device = (static_cast<uint64_t>(major(static_cast<dev_t>(dev))) << 32)
				| minor(static_cast<dev_t>(dev));
		break;
	case S_IFDIR:
		return EPERM;
	default:
		return EINVAL;
	}
	return radix::at(dirfd, path, [&](const radix::Path &resolved) {
		return radix::to_errno(radix_directory_make_node(resolved.dir, resolved.text,
				resolved.len, kind, device, mode_bits(mode)));
	});
}

int Sysdeps<Pipe>::operator()(int *fds, int flags) {
	uint32_t pipe_flags = 0;
	if(flags & O_NONBLOCK)
		pipe_flags |= RADIX_PIPE_FLAGS_NON_BLOCKING;
	if(flags & O_CLOEXEC)
		pipe_flags |= RADIX_PIPE_FLAGS_CLOSE_ON_EXEC;
	if(flags & ~(O_NONBLOCK | O_CLOEXEC | O_DIRECT))
		return EINVAL;
	for(;;) {
		radix::SlotClaim read_end;
		radix::SlotClaim write_end;
		if(int e = radix::free_slot(0, &read_end); e)
			return e;
		uint32_t read_slot = read_end.slot();
		int next = static_cast<int>(read_slot - radix::FD_BASE) + 1;
		if(next >= radix::MAX_FDS)
			return EMFILE;
		if(int e = radix::free_slot(next, &write_end); e)
			return e;
		uint32_t write_slot = write_end.slot();
		uint64_t status = radix_process_pipe(radix::SLOT_PROCESS, read_slot, write_slot,
				pipe_flags);
		// Something else filled one of them first: that one stays taken.
		if(is(status, RADIX_KERNEL_OCCUPIED)) {
			read_end.keep_if_full();
			write_end.keep_if_full();
			continue;
		}
		if(status)
			return radix::to_errno(status);
		read_end.keep();
		write_end.keep();
		fds[0] = static_cast<int>(read_slot - radix::FD_BASE);
		fds[1] = static_cast<int>(write_slot - radix::FD_BASE);
		return 0;
	}
}

// A memory file in the lowest free descriptor (radix-process(2)'s
// `memory_file`). As on Linux, in this order: EINVAL for a flag it does
// not know (MFD_HUGETLB among them) or MFD_EXEC with MFD_NOEXEC_SEAL,
// EFAULT for no name, EINVAL for a name of more than 249 bytes.
int Sysdeps<MemfdCreate>::operator()(const char *name, int flags, int *fd) {
	unsigned int known = MFD_CLOEXEC | MFD_ALLOW_SEALING | MFD_NOEXEC_SEAL | MFD_EXEC;
	unsigned int asked = static_cast<unsigned int>(flags);
	if((asked & ~known) || ((asked & MFD_EXEC) && (asked & MFD_NOEXEC_SEAL)))
		return EINVAL;
	if(!name)
		return EFAULT;
	// The name's length, counted only as far as one byte too many. (The
	// dynamic linker, which has this code too, has no strnlen.)
	size_t len = 0;
	while(len <= MEMFD_NAME_MAX && name[len])
		len++;
	if(len > MEMFD_NAME_MAX)
		return EINVAL;
	uint32_t memory_flags = 0;
	if(asked & MFD_CLOEXEC)
		memory_flags |= RADIX_MEMORY_FILE_FLAGS_CLOSE_ON_EXEC;
	if(asked & MFD_ALLOW_SEALING)
		memory_flags |= RADIX_MEMORY_FILE_FLAGS_ALLOW_SEALING;
	if(asked & MFD_NOEXEC_SEAL)
		memory_flags |= RADIX_MEMORY_FILE_FLAGS_NO_EXEC;
	for(;;) {
		radix::SlotClaim claim;
		if(int e = radix::free_slot(0, &claim); e)
			return e;
		uint32_t slot = claim.slot();
		// Charged to this process's own domain.
		uint64_t status = radix_process_memory_file(radix::SLOT_PROCESS, name, len, slot,
				memory_flags, 0);
		// Something else filled it first: that one stays taken.
		if(is(status, RADIX_KERNEL_OCCUPIED)) {
			claim.keep_if_full();
			continue;
		}
		if(status)
			return radix::to_errno(status);
		claim.keep();
		*fd = static_cast<int>(slot - radix::FD_BASE);
		return 0;
	}
}

int Sysdeps<Flock>::operator()(int fd, int options) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	enum radix_lock_kind kind;
	switch(options & ~LOCK_NB) {
	case LOCK_SH: kind = RADIX_LOCK_KIND_SHARED; break;
	case LOCK_EX: kind = RADIX_LOCK_KIND_EXCLUSIVE; break;
	case LOCK_UN: kind = RADIX_LOCK_KIND_NONE; break;
	default: return EINVAL;
	}
	// The description's lock on the whole file (radix-file(2)'s `lock`).
	uint64_t status = radix_file_lock(slot, RADIX_LOCK_OWNER_DESCRIPTION, kind, 0, 0,
			!(options & LOCK_NB));
	return status ? lock_errno(status) : 0;
}

int Sysdeps<Fadvise>::operator()(int fd, off_t offset, off_t length, int advice) {
	(void)offset;
	(void)length;
	(void)advice;
	struct stat st;
	return stat_fd(fd, &st);
}


#ifndef MLIBC_BUILDING_RTLD
// Extended attributes and access lists (ADR 0256): radix-directory(2)'s
// and radix-file(2)'s attribute methods, which keep Linux's names,
// limits and errors. A descriptor's go to the file's methods, which a
// directory's capability takes too.

namespace {

// The kernel's AttributeFlags for setxattr's `flags`: EINVAL for others.
int attribute_flags(int flags, uint32_t *out) {
	if(flags & ~(XATTR_CREATE | XATTR_REPLACE))
		return EINVAL;
	*out = 0;
	if(flags & XATTR_CREATE)
		*out |= RADIX_ATTRIBUTE_FLAGS_CREATE;
	if(flags & XATTR_REPLACE)
		*out |= RADIX_ATTRIBUTE_FLAGS_REPLACE;
	return 0;
}

// The length of an attribute's name, which the kernel bounds (ERANGE);
// none is EFAULT, as Linux's copy of it.
int name_len(const char *name, size_t *len) {
	if(!name)
		return EFAULT;
	*len = strlen(name);
	return 0;
}

int get_fd(int fd, const char *name, void *val, size_t size, ssize_t *nread) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	size_t len;
	if(int e = name_len(name, &len); e)
		return e;
	struct radix_file_get_attribute_results r;
	if(uint64_t status = radix_file_get_attribute(slot, name, len, val, size, &r); status)
		return radix::to_errno(status);
	*nread = r.len;
	return 0;
}

int get_path(const char *path, int flags, const char *name, void *val, size_t size,
		ssize_t *nread) {
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(int fd = named_fd(resolved); fd >= 0)
			return get_fd(fd, name, val, size, nread);
		size_t len;
		if(int e = name_len(name, &len); e)
			return e;
		struct radix_directory_get_attribute_results r;
		if(uint64_t status = radix_directory_get_attribute(resolved.dir, resolved.text,
				resolved.len, path_flags(flags), name, len, val, size, &r); status)
			return radix::to_errno(status);
		*nread = r.len;
		return 0;
	});
}

int set_fd(int fd, const char *name, const void *val, size_t size, int flags) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	uint32_t how;
	if(int e = attribute_flags(flags, &how); e)
		return e;
	size_t len;
	if(int e = name_len(name, &len); e)
		return e;
	return radix::to_errno(radix_file_set_attribute(slot, name, len, val, size, how));
}

int set_path(const char *path, int at_flags, const char *name, const void *val, size_t size,
		int flags) {
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(int fd = named_fd(resolved); fd >= 0)
			return set_fd(fd, name, val, size, flags);
		uint32_t how;
		if(int e = attribute_flags(flags, &how); e)
			return e;
		if(at_flags & AT_SYMLINK_NOFOLLOW)
			how |= RADIX_ATTRIBUTE_FLAGS_NO_FOLLOW;
		size_t len;
		if(int e = name_len(name, &len); e)
			return e;
		return radix::to_errno(radix_directory_set_attribute(resolved.dir, resolved.text,
				resolved.len, how, name, len, val, size));
	});
}

int list_fd(int fd, char *list, size_t size, ssize_t *nread) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	struct radix_file_list_attributes_results r;
	if(uint64_t status = radix_file_list_attributes(slot, list, size, &r); status)
		return radix::to_errno(status);
	*nread = r.len;
	return 0;
}

int list_path(const char *path, int flags, char *list, size_t size, ssize_t *nread) {
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(int fd = named_fd(resolved); fd >= 0)
			return list_fd(fd, list, size, nread);
		struct radix_directory_list_attributes_results r;
		if(uint64_t status = radix_directory_list_attributes(resolved.dir, resolved.text,
				resolved.len, path_flags(flags), list, size, &r); status)
			return radix::to_errno(status);
		*nread = r.len;
		return 0;
	});
}

int remove_fd(int fd, const char *name) {
	uint32_t slot = radix::slot_of(fd);
	if(slot == radix::NO_SLOT)
		return EBADF;
	size_t len;
	if(int e = name_len(name, &len); e)
		return e;
	return radix::to_errno(radix_file_remove_attribute(slot, name, len));
}

int remove_path(const char *path, int flags, const char *name) {
	return radix::at(AT_FDCWD, path, [&](const radix::Path &resolved) {
		if(int fd = named_fd(resolved); fd >= 0)
			return remove_fd(fd, name);
		size_t len;
		if(int e = name_len(name, &len); e)
			return e;
		return radix::to_errno(radix_directory_remove_attribute(resolved.dir, resolved.text,
				resolved.len, path_flags(flags), name, len));
	});
}

} // namespace

int Sysdeps<Setxattr>::operator()(const char *path, const char *name, const void *val,
		size_t size, int flags) {
	return set_path(path, 0, name, val, size, flags);
}

int Sysdeps<Lsetxattr>::operator()(const char *path, const char *name, const void *val,
		size_t size, int flags) {
	return set_path(path, AT_SYMLINK_NOFOLLOW, name, val, size, flags);
}

int Sysdeps<Fsetxattr>::operator()(int fd, const char *name, const void *val, size_t size,
		int flags) {
	return set_fd(fd, name, val, size, flags);
}

int Sysdeps<Getxattr>::operator()(const char *path, const char *name, void *val, size_t size,
		ssize_t *nread) {
	return get_path(path, 0, name, val, size, nread);
}

int Sysdeps<Lgetxattr>::operator()(const char *path, const char *name, void *val, size_t size,
		ssize_t *nread) {
	return get_path(path, AT_SYMLINK_NOFOLLOW, name, val, size, nread);
}

int Sysdeps<Fgetxattr>::operator()(int fd, const char *name, void *val, size_t size,
		ssize_t *nread) {
	return get_fd(fd, name, val, size, nread);
}

int Sysdeps<Listxattr>::operator()(const char *path, char *list, size_t size, ssize_t *nread) {
	return list_path(path, 0, list, size, nread);
}

int Sysdeps<Llistxattr>::operator()(const char *path, char *list, size_t size,
		ssize_t *nread) {
	return list_path(path, AT_SYMLINK_NOFOLLOW, list, size, nread);
}

int Sysdeps<Flistxattr>::operator()(int fd, char *list, size_t size, ssize_t *nread) {
	return list_fd(fd, list, size, nread);
}

int Sysdeps<Removexattr>::operator()(const char *path, const char *name) {
	return remove_path(path, 0, name);
}

int Sysdeps<Lremovexattr>::operator()(const char *path, const char *name) {
	return remove_path(path, AT_SYMLINK_NOFOLLOW, name);
}

int Sysdeps<Fremovexattr>::operator()(int fd, const char *name) {
	return remove_fd(fd, name);
}
#endif // !MLIBC_BUILDING_RTLD

} // namespace mlibc
