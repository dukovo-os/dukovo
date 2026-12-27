types(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

types - the kinds of files, and the mark of a file from elsewhere

# SYNOPSIS

_/system/resources/types/CLASS.toml_

*entries.types* in _manifest.json_

# DESCRIPTION

The system's list of kinds of files (ADR 0760). *atlas*(1) shows a file's
kind in its words and with its icon, *open*(1) and *docd*(8) find the app
that opens it, and what a double press may do with it is written here too.
A kind is named by its media type, as the web and mail do: _image/jpeg_.

The list is part of the system's image and changes with it. The system's own
programs have it built in, and the files are there for whoever else reads it. A
bundle can bring kinds that the list has not (*manifest.json*(5), *entries*).

# HOW A FILE'S KIND IS FOUND

The name decides first. The longest of its endings that the list has is
the file's, in capitals or not: _photos.tar.gz_ is a _.tar.gz_. A few files
are known by their whole name, as _Makefile_ is.

A name that says nothing leaves it to the first 1,024 bytes, which are
compared at fixed places with what the list has. No part of the file is
read for its meaning. A script is known by the program that its first line
names.

A program that is named as a script is said to be the program it is.
Otherwise the name stands: a picture on a stick from another computer is a
picture, though every file there says that it may be run.

# THE FILES

There is a file for each class: _text_, _document_, _picture_, _song_,
_video_, _archive_, _program_ and _other_. The order of the classes, and of
the kinds in each, is that of the column _Kind_ in Atlas.

*icon* = _"name"_
	The icon of the kinds that name none, by its name in the system's
	set. Required.

*parent* = _"type"_
	The parent of the kinds that name none.

*[[kind]]*
	A kind, with these keys:

*type* = _"type"_
	Its name, a media type in lowercase. Required.

*words* = _"what it is"_
	What a person calls it: _JPEG picture_. Required.

*also* = [_"type"_, ...]
	Other names it goes by. What is chosen for one holds for all.

*icon* = _"name"_
	Its icon.

*parent* = _"type"_
	What it is a kind of: _text/markdown_ is a kind of _text/plain_. An app
	that opens the parent opens it too, after those that open it itself.
	Every kind is one of its group, such as _image/\*_, by its name;
	_application/\*_ is no group.

*endings* = [_"ending"_, ...]
	The endings of its files' names, without the first dot and in
	lowercase, the usual one first.

*names* = [_"name"_, ...]
	Whole names of its files, in lowercase.

*bytes* = [_"pattern"_, ...]
	How its files begin: bytes as two hexadecimal digits, characters
	between *'* and *'*, *..* for a byte that may be any, and *@8* to go
	on at the byte with that number. Of two that fit, the one that says
	more counts.

*text* = [_"text"_, ...]
	What its files begin with after spaces and empty lines, in capitals or
	not, for files that are text.

*interpreters* = [_"name"_, ...]
	The programs that run its files, as the first line names them after
	_#!_.

*acts* = _"what"_
	That a file of this kind does something when it is opened, and what:
	_program_, _script_, _foreign-program_ for a program or an installer of
	another system, _library_, _bundle_, _launcher_ or _link_. A double press
	never starts one, and no app can say that it opens one, except a
	script, which is text.

Each type, name and ending is in the list once.

# WHAT A DOUBLE PRESS DOES

A file goes to the app that opens its kind (*open*(1)). What *acts* does
not:

- A program shows what it is and where it came from, and is run only from
  there. So does a script that may be run or that came from elsewhere; any
  other script opens as the text it is.
- A _.dkv_ file shows the app in it, which can be installed from there.
- A program or an installer of another system, and a library, say that
  they are one.
- A launcher of another system starts nothing: a _.desktop_ file opens as
  text.
- A _.url_ file is a link, and opens as one.

# FILES FROM ELSEWHERE

A file that was downloaded or saved from a message has a mark, in the
extended attributes that other systems use (ADR 1228):

*user.xdg.origin.url*
	The address it came from. *curl*(1) and web browsers write it.

*user.Zone.Identifier*
	The same as Windows writes it on its drives: a text with
	_[ZoneTransfer]_, _ZoneId=_ and, if known, _HostUrl=_ and _ReferrerUrl=_.
	Zone 3 is the internet, and 4 is a place that is not trusted. Where
	an app that may use the network saved a new file, *docd*(8) writes
	zone 3 and the app's ID as _LastWriterPackageFamilyName=_.

A copy keeps the marks. A document with one opens as any other. Before a
program or a script with one runs for the first time, the person is asked;
their yes is kept as _ZoneId=2_, a trusted place, beside the address.

# EXAMPLES

```
icon = "image-x-generic"

[[kind]]
type = "image/jpeg"
words = "JPEG picture"
also = ["image/jpg", "image/pjpeg"]
endings = ["jpg", "jpeg", "jpe", "jfif"]
bytes = ["ff d8 ff"]
```

# SEE ALSO

*atlas*(1), *bundle*(1), *open*(1), *manifest.json*(5), *bundled*(8), *docd*(8)
