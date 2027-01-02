comes-with.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

comes-with.toml - the bundles that come with the system

# SYNOPSIS

_/system/resources/bundled/comes-with.toml_

# DESCRIPTION

The file lists the bundles that a release of Dukovo installs for everyone by
itself, such as the desktop's browser (ADR 1407). It is part of the signed
system. A release that comes with none has no such file.

```
comes_with_version = 1

[[bundle]]
id = "org.example.browser"
key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"
catalog = "dukovo"
with = "desktop"
allows = { "files.folder" = ["downloads=read-write"] }
pinned = "browser"
```

The install medium has each bundle's file in its folder _bundles_, beside
_release_, as _ID.dkv_. *dukovo-install*(8) copies the files of those that the
edition gets into the new system, where *bundled*(8) installs them at its first
start, without a network. On a computer that was updated to a release that lists
a bundle, bundled installs it from the bundle's catalog.

Each is installed once. An administrator who removes it is not given it back, by
a restart or by an update of the system.

# SETTINGS

*comes_with_version*
	The version of the file: 1.

*[[bundle]]*
	A bundle, up to 16 of them:

	*id*
		Its ID, with its line as _ID@LINE_ where it has one
		(*manifest.json*(5)).

	*key*
		The key that signs it, as *bundle key* prints one. bundled installs
		a file from the medium only if this key signed it.

	*catalog*
		The catalog that its updates come from, and that it is installed
		from where the medium did not bring it.

	*with*
		The computers that get it: *"desktop"*, those with the desktop, or
		*"every"*.

	*stays*
		*true* for one that other parts of the system need, which is not
		removed. Without it, an administrator removes the bundle as any
		other.

	*allows*
		The permissions everyone has given it from the start, each with the
		words that *bundle grant* takes, or none (*bundle*(1),
		PERMISSIONS). Only a permission that is otherwise asked on first
		use can be listed. A person takes one back with *bundle revoke* or
		in Settings, as if they had given it. A version that asks for more
		than the words here asks the person.

	*pinned*
		The launcher of it, by its *id* in *manifest.json*(5), that is
		pinned to the taskbar and the Super menu, after Atlas, for each
		person who has not changed their pins (*desktop.json*(5)).

Any other setting is an error, said with its line.

# FILES

_/system/state/bundled/arriving_
	The files that the installer copied, until bundled installed them.

_/system/state/bundled/came-with_
	The IDs of the bundles that were installed so, a line each.

# SEE ALSO

*bundle*(1), *manifest.json*(5), *dukovo.toml*(5), *bundled*(8),
*dukovo-install*(8)
