keyring(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

keyring - keep passwords, keys and other secrets in your keyring

# SYNOPSIS

*keyring set* _name_

*keyring add* _kind_ _name_ [*--user* _user_] [*--site* _site_]

*keyring get* _name_

*keyring list* [*--kind* _kind_] [*--json*]

*keyring show* _name_ [*--secret*]

*keyring history* _name_ [*--secret*]

*keyring code* _name_

*keyring remove* _name_

*keyring ssh new* _name_

*keyring ssh add* _file_ [*--name* _name_]

*keyring ssh public* _name_

*keyring get* _service_ _user_

*keyring set* _service_ _user_

*keyring del* _service_ _user_

*keyring unlock*

*keyring lock*

# DESCRIPTION

Your keyring keeps secrets such as tokens for git and other services,
the passphrases of your SSH keys and Wi-Fi passwords, each as an entry
with a name. *authd*(8) keeps it (ADR 0393), in a file sealed under a
key made from your password, which holds no secret, and no entry's
name, in the clear.

authd opens your keyring when you sign in with your password, at a
console or over SSH, and makes it then if you have none. It stays open
while you are signed in, and closes when your last session ends. A
session that started without your password, as one over SSH with a key,
opens it with *keyring unlock*.

An account with no password has no keyring: nothing could lock it.

Two helpers keep their secrets in it themselves: git's tokens for
https, as *git* _protocol_*://*_user_*@*_host_ entries
(*git-credential-keyring*(1)), and the passphrases of your SSH keys, as
*ssh* _path_ entries (*ssh-askpass-keyring*(1)).

An app in a sandbox reaches its own entries alone, as *app* _ID name_
entries, unless you give it *keyring.shared* (*bundle*(1)).

# COMMANDS

*set* _name_
	Keeps a secret as the entry _name_, in place of one of that name.
	At a terminal it asks for the secret, unseen; otherwise the secret
	is the whole of the standard input, without its last newline.

*get* _name_
	Writes the secret of the entry _name_. A newline follows it only
	when the output is a terminal.

*add* _kind_ _name_ [*--user* _user_] [*--site* _site_]
	Keeps a new entry of a kind: *secret*, *password*, *passkey*,
	*openpgp-key*, *wifi*, *certificate*, *note* or *one-time-code*.
	The secret is asked for or read as with *set*. A one-time code's
	secret is the _otpauth://totp/_ address the site gives, often shown
	as a QR code. SSH keys are kept with *ssh new* and *ssh add*.

*list* [*--kind* _kind_] [*--json*]
	Writes the entries' names, one to a line; with *--kind*, those of
	one kind. *--json* writes each entry's name, kind, details and
	dates. No secret is among them.

*show* _name_ [*--secret*]
	Writes what the entry is: its kind, details and dates, and with
	*--secret* its secret.

*history* _name_ [*--secret*]
	Writes until when each earlier password of the entry was in use,
	and with *--secret* the passwords. The last 10 are kept.

*code* _name_
	Writes the code of this moment from a one-time code's entry
	(RFC 6238), as an authenticator app shows it. The clock must be
	right.

*remove* _name_
	Removes the entry _name_.

*ssh new* _name_
	Makes an Ed25519 SSH key in your keyring, which is never written to
	a file, and prints its public line, for a server's
	_authorized_keys_ or a site that asks for it.

*ssh add* _file_ [*--name* _name_]
	Keeps the private key of a file in OpenSSH's form, asking for its
	passphrase, as an entry named after the file. The file stays; it
	says how to remove it.

*ssh public* _name_
	Prints the public line of a key.

*get* _service_ _user_, *set* _service_ _user_, *del* _service_ _user_
	Do what the *keyring* command of Python's keyring package does, so
	that pip's _subprocess_ provider and twine use your keyring. The
	entry is a password named _service user_. *get* writes it and a
	newline, and when there is none exits with status 1 and writes
	nothing.

*unlock*
	Opens your keyring with your password, asked unseen at a terminal,
	or as a line of the standard input. A wrong password is answered
	only after a wait, as at a sign-in.

*lock*
	Closes your keyring until you unlock it, or sign in with your
	password again.

An entry's name is up to 256 bytes of text, with no control characters;
a secret is up to 16 KiB, of any bytes. A keyring holds up to 8192
entries.

# SSH KEYS

Your session's SSH agent, *ssh-agent-keyring*(1), offers the SSH keys of
your keyring while it is open, so *ssh*(1), *scp*(1) and git take them
without a passphrase and without a file.

# YOUR PASSWORD

Changing your password with *passwd*(1) seals the keyring under the new
one, and its entries stay. When an administrator sets your password
without the old one, the keyring opens only if it is open then, as
while you are signed in; otherwise it is emptied, and *passwd* says so.
No one else holds its key, so a forgotten password loses the keyring:
there is no way back in, by design.

# EXAMPLES

```
$ printf '%s' "$TOKEN" | keyring set example-api
$ keyring get example-api
$ keyring list
example-api
$ keyring ssh new work
ssh-ed25519 AAAA... work
$ keyring add one-time-code forge
Secret for forge:
$ keyring code forge
492039
$ pip config set global.keyring-provider subprocess
```

# EXIT STATUS

0 when it was done; 1 when it was not, saying why, as when the keyring
is locked or has no such entry; 2 for a command line that does not read.

# SEE ALSO

*passwd*(1), *authd*(8), *ssh-agent-keyring*(1), *ssh-add*(1),
*git-credential-keyring*(1),
*ssh-askpass-keyring*(1), *bundle*(1), *systools*(1)
