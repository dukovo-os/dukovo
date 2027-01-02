authd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

authd - keep the accounts and check passwords

# SYNOPSIS

*authd*

*authd --erase* [_number_...]

# DESCRIPTION

authd keeps Dukovo's accounts and their passwords (ADR 0218). Spark runs
it as the *authd* service. It alone changes the account files, and it
alone reads the passwords' hashes, it alone starts the sessions of
people who sign in, and it alone runs commands as an administrator:
other programs ask it over a socket, as *login*(1), *user*(8),
*passwd*(1) and *elevate*(8) do.

An account is a name its owner chooses and a password, which may be
empty: nothing else, and never an age, a birth date or an identity
(ADR 0126). Each lives in three files:

- _/system/settings/passwd_ and _/system/settings/group_, in Linux's
  formats, which every program reads (*getpwnam*(3), *ls -l*, *id*(1))
  and which hold no password;
- _/system/state/authd/passwords_, a line _name_*:*_hash_*:* for each
  account, as Linux's _/etc/shadow_ begins, root's and of mode 0600 in a
  folder of mode 0700, which no other service's view holds
  (*service.toml*(5)).

A hash is Argon2id (RFC 9106), at the RFC's second recommendation: 64
MiB of memory, 3 passes and 4 lanes, with a salt of 16 random bytes,
written as a PHC string, as libxcrypt and Python's argon2-cffi write it:

```
alice:$argon2id$v=19$m=65536,t=3,p=4$c29tZXNhbHQ...$GpZ3sK/oH9p7...:
```

A hash says its cost, so one moved from Linux, or made at another cost,
is checked all the same, up to 1 GiB, 16 passes and 16 lanes. An empty
hash is an empty password; an account with no line, or a line authd
cannot read, is locked: no password opens it.

A person may also have a sharing password, which Windows PCs sign in to
the folders *smbd*(8) shares with (ADR 0228), set with *share
password* (*share*(1)). NTLMv2, which the PCs sign in with, needs the
password's NT hash, the MD4 of its UTF-16, which is as good as the
password to anyone who reads it; so it is never the login password's,
and is kept apart, in _/system/state/authd/sharing_, a line
_name_*:*_hash_*:* each, the hash in hexadecimal, root's and of mode
0600 beside the passwords. An account without a line signs in to no
share.
authd writes each file anew beside the old one, syncs it and renames it
over the old one, the hashes first and the passwd file last, so that an
account is there once its user is. Lines it does not read, an
administrator's comments among them, are kept as they are.

No rules are forced on a password (ADR 0218): *user* and *passwd* warn
about an empty one, or one shorter than 8 characters, and ask whether to
keep it; the person who answers decides.

# THE SOCKET

authd answers at _/system/live/authd/socket_, which anyone may connect
to. A request is its fields, each ending in a NUL byte, after which the
client shuts down its end for writing; authd answers with one line,
*ok* or *ok* _text_ when it did what was asked, or *no* _why_, then
closes the connection, but for a session (below):

*check* _name_ _password_
	Whether _password_ is _name_'s. Root asks this of any account, and
	so does *sessiond*; another program only of the account it runs for,
	as a screen lock does, and gets *no* for any other name, there or
	not.

*security-keys* _name_
	The security keys and cards of _name_ (SECURITY KEYS AND CARDS): *here*,
	or *away* when the asker is not at the computer, then for each, after a
	tab, its number, kind, uses, the seconds it was added and last used (0
	for never) and its label. A person asks for their own, root and
	*sessiond* for anyone's, and with an empty _name_ whether anyone signs in
	with one: *ok yes* or *ok no*.

*security-key-add* _name_ _password_ *security-key*|*card* _label_ _uses_ _pin_ _key_
	Adds one, and answers *ok* _number_ once it was asked: _uses_ is
	*sign-in*, *elevate* or both with a comma, and _key_ a card's public
	key in hexadecimal, empty for a security key. _password_ is the
	account's own, never a ticket; root leaves it empty.

*security-key-remove* _name_ _number_
	Takes it away, and answers with its label. The person's own, or root.

*key-proof* _name_ *sign-in*|*elevate* _pin_
	Has one of _name_'s keys asked, with _pin_ or, when that is empty, by
	its own fingerprint reader, and answers *ok* _ticket_. The ticket goes
	where _name_'s password goes in *check*, *session*, *elevate*,
	*unlock*, *screen-session* and *screen-unlock*, once, within a minute.
	Root and *sessiond* ask for anyone; a person's program for that person
	alone, for *elevate*, and only where no prompt of the system's would
	ask.

*passwd* _name_ _current_ _new_
	Sets _name_'s password to _new_. Root changes anyone's, with an
	empty _current_; a user changes only their own, given the one it
	has. *sessiond* changes the password of the person at the screen,
	given their current one.

*add* _name_ _full-name_ *admin*|*user* _password_ [_pair_]...
	Makes an account (below). Only root may. Each _pair_ is a key and
	its value, as two fields: *expires* _DAY_ or *never*, and
	*change-password* *yes* or *no* (ACCOUNTS THAT END).

*add* _name_ _full-name_ *managed* _managers_ _password_ [_pair_]...
	Makes a managed account (MANAGED ACCOUNTS), managed by the people
	_managers_ names, with commas between them. Only root may. The
	pairs are those of *add* above.

*needs-owner*
	*ok yes* if no account can be signed in to yet, which is the case
	while there is no person's account (a number from 1000) and root's
	is locked, with no password line or one authd cannot read; *ok no*
	if one can.

*owner* _name_ _full-name_ _password_
	Makes the owner's account, an administrator's, at a machine's first
	sign-in. Only root may, and only while *needs-owner* says *yes*.

*reset* _name_ _password_
	Sets administrator _name_'s password to _password_, which may be
	empty, from the startup-trouble menu of *login*(1) (ADR 0253). Only
	root may, and only while the kernel was started with
	*startup-trouble* (*dukovo-boot*(7)); an account that is not an
	administrator's is refused, as an administrator changes its
	password with *elevate passwd*. The wrong passwords given for
	_name_ are forgotten, so the new one opens the account at once, and
	a disabled account is enabled. It is a security event, and each
	administrator is told at their next sign-in (see SESSIONS).

*disable* _name_
	Disables the person's account _name_ (ADR 0220): marks it with *!*
	before its hash, as Linux's *usermod -L*, keeping the password;
	ends the commands authd started for it through *elevate*(8) and
	forgets the panes unlocked for it; and has the kernel end the user
	(*radix-names*(2)'s *end*), again until no process of it is left.
	Its sessions and everything it runs end, and a directory it handed
	to another program opens nothing more. Answers *ok* and how many of
	its processes ended. Only root may. A disabled account's right
	password is answered *no the account* _name_ *is disabled*, which
	only someone who knows it learns; a wrong one as any wrong one.
	It refuses the only administrator whose account is enabled, whom
	Rescue and recovery need: *no that would leave no administrator*
	(*ACC-102*). So do *remove*, and *set* when it takes the right away.

*enable* _name_
	Takes the mark away: the account signs in again with the password
	it had. Only root may.

*remove* _name_
	Disables and ends the account as *disable* does, adds its number to
	the retired ones, which no account gets again, and takes its user,
	its own group and its name in other groups out of the account files.
	Answers *ok* and its home, which authd leaves as it is: *user*(8)
	keeps, archives or deletes it. Only root may. A service's account
	(*service*, below) is removed the same way. *bundled*(8) forgets what
	the account allowed its apps, the apps it ran from folders and the
	keys it added for them.

*service* _name_ _bundle_ _home_
	Makes the account of a bundle's service (ADR 0385), as *bundled*(8)
	asks while it installs the bundle: the lowest number from 100 to 999
	that no user or group has and no removed account had, a group of
	its own, a password entry that is disabled, so nothing signs in to
	it, the shell _/system/commands/false_, the full name *A service of*
	_bundle_, and _home_, its data folder, which must be in
	_/shared/services_ and which bundled makes. An account of that name
	with that home is taken up again. Answers *ok* and its number. Only
	root may.

*socket-group* _name_ _bundle_
	Makes the group of a socket that _bundle_ offers to others (ADR
	0477), as *bundled*(8) asks while it installs the bundle: _name_ is
	the name of the account of one of its services and *-socket*, which
	must be a service account of _bundle_'s. The group has the lowest
	number from 100 to 999 that no user or group has and no removed
	account had, and no members. A group of that name with a number of
	that range is taken up again; one with a person's number, or an
	account of that name, is refused. The group goes when the account
	of its service is removed. Answers *ok* and its number. Only root
	may.

*group-add* _name_ _members_
	Makes the group _name_ (ADR 1114), as *group*(8) asks: the lowest
	number from 1000 that no user and no group has and no removed
	account or group had, so that a group's number is never an
	account's. _members_ are the names of people's accounts, with
	commas between them, or empty. The name is one an account's may be
	and that no group or account has, and is none of *root*, *admins*,
	*elevate-without-password*, *console*, *display*, *session*, *nobody*
	and *nogroup*, nor ends in *-socket* (*ACC-111*). A member is an
	account of a person, a number from 1000 to 59999, in at most 32
	groups besides its own
	(*ACC-101*, *ACC-113*), and the group's line in the group file is
	at most 510 bytes without its newline, as the C library reads no
	more of a line (*ACC-113*). Answers *ok* and the number. Only root
	may.

*group-remove* _name_
	Removes the group _name_ and adds its number to the retired ones,
	before it writes the group file, so that the number is never given
	again to an account or a group and files of the group keep it. A
	group with members is removed. Only a group *group-add* makes is
	removed: another is refused (*ACC-112*), as is one that is not there
	(*ACC-110*). Answers *ok* and the number. Only root may.

*group-rename* _name_ _new_
	Renames the group _name_, which keeps its number, so that its files
	keep their group. _new_ is taken as for *group-add*. Answers *ok*.
	Only root may.

*group-members* _name_ *set* _members_
*group-members* _name_ *change* _add_ _remove_
	Changes the members of the group _name_: *set* gives all of them,
	and *change* takes the names of _remove_ out and puts those of
	_add_ in, both lists with commas between the names, in the order
	given and each once. A member is one as for *group-add*; a line
	that is longer than 510 bytes already, written by hand, may lose
	members. A change that changes nothing writes nothing. Answers
	*ok* and the members after, with commas between them. Only root
	may. A change counts from each member's next sign-in, since a
	session takes its groups as it starts.

*rename* _name_ _new_
	Renames the account, its own group, its name in other groups, its
	hash's line and its notices, and moves its home if it is
	_/users/_*name*. Refused while any process acts for it, as
	_/processes_ shows. Only root may.

*set* _name_ [*full-name* _text_] [*admin* *yes*|*no*] [*console* *yes*|*no*] [*managers* _names_] [*expires* _DAY_|*never*] [*change-password* *yes*|*no*]
	Changes the account's full name, whether it is an administrator's,
	its end date and whether its password is to be changed at its next
	sign-in (ACCOUNTS THAT END), or whether it is in the group *console*, whose members sign in to
	the web console without being administrators (WEB CONSOLE). Root
	changes any; anyone changes their own full name, as Linux's chfn
	lets them. Someone made no longer an administrator keeps nothing of
	the admin set: their elevated commands end and their panes lock.
	Someone who may no longer sign in to the web console is signed out
	of it. Putting an account in *admins*, *console* or
	*elevate-without-password* is refused when the group's line in the
	group file would pass 510 bytes without its newline (*ACC-113*).

*session* _name_ _password_ _term_ [_command_ [_console_]]
	Starts _name_'s session, if _password_ is theirs, on the terminal
	sent with the request as a descriptor (*SCM_RIGHTS*), with *TERM*
	set to _term_. With a _command_, the session runs it with the shell's
	*-c*, as *login --session --command* does, and ends with it: *login*(1)
	sends *report failure* when an administrator asks at the failure
	notice to report the failed start. A request without a _command_,
	or with an empty one, starts the person's shell. _console_ is the
	number of the console the terminal is, where it is one of
	*consoled*(8)'s: the session's *XDG_VTNR*. Only root may, as *login*(1) runs. A wrong password
	waits as *check*'s does. The answer is *ok* _process_, the number
	of the session's first process, and the connection stays open: when
	that process ends, authd writes *ended* _status_, its wait status,
	and closes it. See SESSIONS.

*elevate* _mode_ _password-kind_ _password_ _term_ _directory_ [_language_...] *--* [_command_...]
	Runs _command_ as an administrator, or root's shell for the
	_mode_ *shell* or *login* (*command* runs the command), in
	_directory_, for an administrator, after their password unless
	their pane is unlocked: _password-kind_ is *password*, with the
	password after it, or *none* or *ask*, with an empty field; *ask*
	lets consoled ask for it on a console (PROMPTS). Each
	_language_ is a setting *NAME=value* to keep. The request comes
	with four descriptors: the command's standard input, output and
	error, and the read end of a pipe. The answer is *ok password*
	when a password is needed and none came, or *ok* _process_, after
	which the connection stays open as a session's. See ELEVATE.

*unlock* _password-kind_ _password_
	Unlocks the asker's pane for 15 minutes, or 15 more, after the
	password unless it is unlocked: *ok*, or *ok password*.

*forget*
	Locks the asker's pane again. Anyone may ask.

*prompts*
	Asks for the passwords to be asked on the consoles: *ok*, then the
	connection stays open for *ask* and *done* lines (PROMPTS). Only
	root may, as *consoled*(8) runs; a later one takes over.

*prompted* _number_ *password*|*drive-key*|*drive-key-keep*|*once*|*always*|*never*|*cancelled*|*elsewhere* _typed_
	What came of prompt _number_: the password typed, what was typed to
	open a locked drive, with *drive-key-keep* to keep it in the keyring
	too, what the person chose at a question, a prompt closed, or a
	terminal that is not a console's, with an empty _typed_ for all but
	the first three. Only the process that asked *prompts* may.

*choose* _terminal_ _name_ *permission*|*warning*|*grant* _text_
	Asks _name_, on the console of _terminal_, a question of
	*bundled*(8)'s about an app's permission (ADR 0224), whose words
	are _text_, one line: *ok* and what they chose, *ok cancelled*, or
	*ok elsewhere* when the terminal is not a console's or nothing asks
	on the consoles. Only root may, as bundled runs. When _name_ is
	root's and _terminal_ is that of a command authd elevated from a
	pane, the question goes to that pane instead, for the person who
	elevated it, its words beginning *As root, through elevate:*, and
	the audit log says so (ADR 0493).

*share-password* _name_ _current_ *set*|*clear* _new_
	Sets _name_'s sharing password to _new_, or clears it, which ends
	their share sessions (ADR 0228). Root sets anyone's, with an empty
	_current_; a person sets only their own, given their login
	password, which a wrong one waits for as *check*'s does. An empty
	_new_ is refused, and so is an account that is not a person's.

*share-signin* _from_ _negotiate_ _challenge_ _authenticate_
	A PC signs in to the shares from the address _from_: the three
	NTLM messages, in hexadecimal, as the PC sent them and *smbd*(8)
	answered. The request comes with three descriptors: the read end of
	a pipe, the PC's connection, and smbd's log. authd checks NTLMv2
	against the sharing password of the account the PC names, in any
	case, and starts that person's share session (SESSIONS), then
	answers *ok* _name_ _key_, the session key in hexadecimal. A wrong
	password, or a name with no sharing password, waits and is answered
	as *check*'s, by name and address. Only root may, as smbd runs.

*end-shares*
	Ends every share session, as *share off* does: *ok* and how many.
	Only root may.

*nfs-worker* _number_
	Starts *nfsd --worker* as the person numbered _number_, with their
	groups, if it is a person's account and not disabled, or as no one
	(65534) for any other number: the worker that serves an NFS client's
	calls as them (*nfsd*(8), ADR 0343). The request comes with three
	descriptors: the read end of nfsd's pipe to the worker, the write
	end of the pipe back, and nfsd's log. The worker sees the folders of
	the shares that name networks in _/system/settings/shares.toml_,
	each at _/.nfs-_*key*, and nothing else of the system. authd
	answers *ok* and the name it serves as, and notes the start in the
	audit log. Only root may, as nfsd runs.

*ssh-key* _name_ _key_
	Whether the key _key_, in hexadecimal as SSH sends a public key,
	may sign _name_ in over SSH (*sshd*(8), ADR 0347): their account is
	a person's and not disabled, the key is of a kind authd checks
	(*ssh-ed25519*, *ecdsa-sha2-nistp256* or *ecdsa-sha2-nistp384*, or a
	security key's, *sk-ssh-ed25519@openssh.com* or
	*sk-ecdsa-sha2-nistp256@openssh.com*),
	and their _~/.ssh/authorized_keys_ names it, read as sshd(8) says.
	*ok* if it may. sshd asks before a client signs with the key; only
	root may.

*ssh-password* _connection_ _name_ _password_
	Whether _password_ is _name_'s, for an SSH client at _connection_,
	once *sshd_config*(5) lets passwords sign in (ADR 0348). A wrong one
	is answered as for *check*, but counted for the client's address
	(WRONG PASSWORDS, BLOCKING) and recorded as *failed* on the terminal
	*ssh*, from it (SIGN-IN RECORDS). A password from an address that is
	blocked is not read: authd answers *no* and the reason in BLOCKING,
	which ends the connection. An empty password is refused. A right one, of
	a person's account that is not disabled, is answered *ok* and a
	ticket: 32 random bytes, in hexadecimal, that start _name_'s
	sessions on that connection, asked by the process that asked for
	it alone, until it says *ssh-ended*; sshd keeps no password. authd
	keeps 128 tickets at most, and lets the oldest go first. Only root
	may, as sshd runs.

*ssh-session* _connection_ _name_ *key*|*ticket* _proof_ _signature_ _term_ _kind_ _what_ [_language_...]
	Starts the session of someone who signed in over SSH. With *key*,
	_proof_ is what their client signed and _signature_ its
	signature, in hexadecimal (RFC 4252 section 7): authd checks the
	signature against the key the signed request names, that the
	request names _name_, and that the key may sign them in, as for
	*ssh-key*. With *ticket*, _proof_ is a ticket and _signature_ is
	empty: authd checks that it gave the ticket for _name_'s password
	to this connection and this process, and that
	the account is still a person's and not disabled. Then it starts
	_name_'s session (SESSIONS): with the _kind_ *shell* and no _what_,
	their shell; with *command*, *login --session --command* _what_
	(*login*(1)); with *subsystem* and *sftp*, the same with OpenSSH's
	_/system/libraries/ssh/sftp-server_, for SFTP and *scp*; with
	*forward* and no _what_, the connection's forwarder,
	*sshd --forward*, with no shell, and the network of a session but
	nothing else of one's (*sshd*(8), ADR 0349). The request comes
	with the session's terminal, of the type _term_, or with three
	descriptors, the session's standard input, output and error, which
	a forwarder needs. _connection_ is the four words of *SSH_CONNECTION*: the
	client's address and port, then this computer's. The session gets
	*SSH_CLIENT*, *SSH_CONNECTION*, on a terminal *SSH_TTY* and *TERM*,
	and each _language_ that is a *LANG*, *LANGUAGE* or *LC_\** setting.
	authd answers *ok* and the session's first process, and later
	*ended* _status_ on the same connection when that process ends, as
	for *session*. A refusal of a signature, a key or a ticket is noted
	in the audit log, and so is each session started, with the key's
	fingerprint or *a password*. Only root may, as sshd runs; at most
	32 SSH sessions run at once.

*ssh-ended* _ticket_
	The connection given _ticket_ ended: the ticket goes. Only the
	process it was given to may say so.

*ssh-failed* _connection_ _name_
	An SSH connection ended that tried to sign in, was refused every
	time, and never signed in: one failed sign-in for the client's
	address (BLOCKING). _name_ is the account it last tried, or empty.
	sshd says it once, as the connection ends, and not when authd
	counted a password of it already. Only root may, as sshd runs.

*blocked*
	The addresses blocked now, for *firewall blocked* (BLOCKING): *ok*
	and for each its address, when it ends in seconds since 1970, how
	many blocks in a row it has had, and why, a tab between them. Only
	an administrator may, inside *elevate*(8).

*unblock* _address_
	Lifts the block of an IPv4 address or an IPv6 network of 64 bits, an
	IPv6 address standing for its network, and forgets the blocks it had
	before; *ok* and the address as authd names it, or *no* if it is not
	blocked. Only an administrator may, inside *elevate*.

*never-block* _network_ [*remove*]
	Adds _network_ to the *never* list of *blocking.toml*(5), or takes it
	out with *remove*, and keeps the rest of the file; *ok* and the
	network, or *no* if it is in the list already, or is not in it. Only
	an administrator may, inside *elevate*.

*help-start* _minutes_ _key_ _open-ssh_ _term_ _password_
	Starts a help session (HELP SESSIONS) for the asker, a person, for
	_minutes_, 5 to 480, with their shell on the terminal that comes
	with the request, and the ends of two pipes that come with it, which
	sshd is given: the one it reads the help screen from and the one it
	writes the helper's typing to. _key_ is a public key as *ssh-key* gives it, or empty
	for a code. _open-ssh_ is *open-ssh* or empty; with it, and *sshd*
	off, an administrator's _password_ is checked and sshd is started for
	help sign-ins alone. _term_ is the asker's terminal type. authd
	answers *ok*, the session's ID, when it ends in seconds since 1970,
	its code, or *-* with a key, and sshd's host key fingerprint, or *-*
	when sshd made none, and then keeps the connection open to write
	event lines on, until the session ends. Refused for root, for a
	process in a help screen, for someone who has a session already, and
	when sshd is off and *open-ssh* is not given.

*help-end*
	Ends the asker's help session. *ok*.

*help-log* [_id_]
	Without _id_, the transcripts kept for the asker, or for everyone when
	root asks, inside *elevate*(8): *ok* and, for each, its ID, owner,
	start and end in seconds since 1970 (*0* for a session that has not
	ended), separated by spaces, the sessions by tabs. With _id_, that
	transcript's lines, separated by tabs, which only its owner and root
	may ask for.

*help-allow-elevate* _password_
	Lets *elevate* run in the asker's help screen for 15 minutes, once
	_password_ is checked as for *check*. Only an administrator, and not
	from inside the help screen, may. *ok* and the minutes.

*ssh-help-key* _key_
	Whether a help session waits for a helper with the key _key_, for
	sshd to ask before a client signs with it. *ok* if one does. Only
	root may, as sshd runs.

*ssh-help* _connection_ *code* _code_
*ssh-help* _connection_ *key* _signed_ _signature_
	Signs a helper in to the help session whose code _code_ is, typed as
	a person types it, or whose key signed the request, checked as for
	*ssh-session*. *ok* and the session's ID, with four descriptors: the
	help screen's two pipes' ends, for sshd to relay to and from the
	helper; the read end of a pipe of authd's, whose end tells sshd the
	session ended; and the transcript, to write what they type in. A wrong code is counted and
	answered as a wrong password is; an address that is blocked is
	refused unread. Only root may, as sshd runs.

*ssh-help-ended* _id_
	The helper's connection to session _id_ ended, which ends the session.
	Only the sshd process that signed them in may say so.

*keyring-set* _name_ _secret_, *keyring-get* _name_, *keyring-list*, *keyring-remove* _name_
	Keep _secret_, given in hexadecimal, as the entry _name_ of the
	asker's own keyring, answer *ok* and an entry's secret in
	hexadecimal, *ok* and the entries' names separated by tabs, or
	remove one (see KEYRINGS). Anyone may, of their own keyring, while
	it is open.

*keyring-unlock* _password_, *keyring-lock*
	Open the asker's keyring with their password, which waits after a
	wrong one as a sign-in does, or close it now.

*administrator* _ask_
	Has an administrator's work done once they allowed it on the trusted
	prompt, or says what became of such work (AN ADMINISTRATOR'S WORK).
	Only for a program of the system whose launcher says so.

*presses*
	Says that this is the window server of a screen session, which authd
	may ask what the person did: only a *windowd* that the session started
	may. After the *ok* the connection stays open, and authd writes a line
	on it for each question, *press* _ID_ _PROCESS_ _SERIAL_.

*pressed* _id_ *yes* _window_|*no*
	The answer to one of them, from the same process. The window is a number
	that the window server gives no other window, or 0 for one that it cannot
	name.

*left* _window_|*all*
	The same process says that a window closed which it numbered so, or,
	with *all*, that the session locked: the pages that are unlocked in it
	are locked (AN ADMINISTRATOR'S WORK).

*clients-work* *waits*|*goes-on*|*ends*
	The same process says that the person stopped the AI clients. With *waits*
	a job that a client began in this session does its part to the end and
	waits before the next, and a prompt for a client's work closes with a no;
	authd writes *waits* _COUNT_ on the connection of *presses*. *goes-on* has
	the jobs go on, and *ends* ends them where they are, as does the end of
	the window server.

*files* _ask_
	What the file service of a person asks (FILE SERVICES), a line of
	JSON. Only a *docd* that authd started may.

*drives* _ask_
	What the person at the screen asks to have done with a drive (DRIVES),
	a line of JSON. Only a program of the screen session in front may,
	while it is not locked.

*console* _verb_ _field_...
	A request of the web console (ADR 0514): *begin*, *trusted*, *code*,
	*challenge*, *passkey*, *start*, *unlock*, *extend*, *lock*, *end*,
	*elevate*, *run*, *token*, *token-start*, *client*, *client-start*,
	*client-read*, *client-of*, *terminal*, *follow* and
	*follow-end*, which only *admind*(8) asks, as root, and *steps*,
	*app-begin*, *app-confirm*, *app-remove*,
	*passkey-begin*, *passkey-add*, *passkey-remove*, *passkey-rename*,
	*codes*, *trusted-forget*, *token-add*, *token-remove*, *clients*,
	*client-add*, *client-remove* and *client-pass*, which a
	person asks about their own account, from a process that runs as
	them. Binary fields, such as a ticket or a signature, are in
	hexadecimal. WEB CONSOLE says what each does.

*tiles*
	The people the sign-in screen offers, one per line, in order: the
	one who signed in at the screen last first, then the others by
	name, and the guest, when it is on, last (GUEST). A line is
	_name_*:*_full name_*:*_words_, the words being *picture*,
	*signed-in=*_N_ (the person has screen session _N_), *guest*, *open*
	(the password is empty) and *key* (they sign in with a security key or
	card too), as they hold. Nothing says whether an account is disabled, ended or
	managed: that is said only after a right password. Only
	*sessiond*, the account *session*, may ask.

*screen-session* _name_ _password_
	Opens _name_'s graphical session (SCREEN SESSIONS) if _password_ is
	theirs. The request comes with two descriptors: the session's
	display holder, which *sessiond* opened for it, and its end of the
	link to the session's window server. The answer is *ok* _N_, the
	session's number, or a refusal whose first word says which kind:
	*wrong* _seconds_ _tries_ (the wait before the next try, and how
	many wrong passwords came in a row); *closed* _words_ (the account
	is disabled or ended: said only after a right password); *not-now*
	_words_ (outside a managed account's sign-in hours, at a place it
	may not sign in from, or while its time is up); *change-password*
	_ticket_ (the password is to be changed first, ADR 1115); *busy*
	_words_ (eight screen sessions are open already, SES-101, or the
	person has one, or one is being opened: a second request for an
	account is refused as a whole, or the guest's last session is being
	erased, SES-103); and *failed* _words_. For the guest, no password
	is asked or read (GUEST). Only *sessiond* may ask.

*screen-new-password* _ticket_ _new_
	The new password of the person whose *screen-session* was refused
	with *change-password*, with the same two descriptors. The answer is
	that of *screen-session*, or the password policy's words
	(THE PASSWORD POLICY) with the ticket kept for another try until
	it has been held 5 minutes. authd keeps 8 tickets at most, and the
	oldest goes first. Only the process that was given the ticket may.

*screen-ready* _N_ [*terminal*]
	The session's window server is up and in front. authd records the
	sign-in (SIGN-IN RECORDS), as on the terminal *screen*, and starts
	the person's first program, *login --screen* (*login*(1)), joined to
	login session _N_, with the environment *HOME*, *SHELL*, *USER*,
	*LOGNAME*, *PATH*, *LANG* and *EDITOR* as for any session, and
	*XDG_RUNTIME_DIR*, *WAYLAND_DISPLAY*, *XDG_SESSION_TYPE=wayland*,
	*XDG_SESSION_ID=*_N_ and *XDG_CURRENT_DESKTOP=Dukovo*. With
	*terminal*, the person's settings name no command of their own to
	start with: *login* starts none, authd starts
	_/system/commands/terminal_ as for *screen-terminal*, and the
	answer is *ok* and its process number. Refused for a session that
	is ready already. Only *sessiond* may ask.

*screen-terminal* _N_ [*log* [_CLIENT_]]
	Starts _/system/commands/terminal_ (*terminal*(1)) in session _N_,
	for Ctrl+Alt+T in the session's desktop, as the session's first
	program starts: as the person, in their own domain, joined to login
	session _N_, with the same environment and on _/devices/null_. The
	window server does not start it: what it starts runs in the screen
	domain. With *log*, for *Open the actions log* in the desktop's
	status area, the terminal runs _/system/commands/actions_ with the
	arguments *log --wait* in place of the shell, and with a name also
	*--client=*_CLIENT_, for the button of *What it did*. The answer is *ok*
	and the new process's number, and the start is in the audit log. Refused
	for a session that is not ready or is ending. Only *sessiond* may ask.

*screen-app* _N_ _id_ *shown*|*quiet*|*windowless*|*terminal* [_launcher_ [_task_ [_activation_]]]
	Starts the app _id_ in session _N_, for the session's window
	server (APPS): its first command, or what the _launcher_ of its
	manifest that the person chose starts, or the launcher's _task_
	(*launchers*(5)). A *quiet* one's windows open behind the one in
	front until the person uses one. A *windowless* one opens none
	until the person opens the app or a client calls for what a window
	shows, and that one opens behind too: its environment says
	*DUKUI_STARTED_FOR=client*. A *terminal* one's program has no window:
	authd starts _/system/commands/terminal_, which runs *bundle run* on
	it. The answer is *ok* and the process number of the app's runner, or
	of the terminal and the word *terminal*, and the start is in the audit
	log. A *shown* one's environment has _activation_ as
	*XDG_ACTIVATION_TOKEN*: the token by which its window comes in front,
	whichever program shows it (*windowd*(1), *THE DESKTOP'S SHELL*). What is
	not 32 letters and digits is refused. Refused for a session that is not ready or is ending. Only
	*sessiond* may ask.

*screen-program* _N_ *person*|*administrator*|*client* _name_ [_task_ [_folder_ [_activation_]]]
	Starts what the system's own launcher _name_ starts in session _N_, or
	its _task_, as *screen-terminal* starts a terminal. The command is the
	one in _/system/resources/launchers/NAME.toml_ (*launchers*(5)): the
	asker names a launcher and never a command. One that runs in a
	terminal is started in one. As *administrator* the command runs through
	*elevate*(8), which has the secure screen ask for a password. For an
	AI client's call, *client*, it is told *DUKUI_STARTED_FOR=client* and
	opens no window until it is asked for one. It
	starts in _folder_, an absolute path of at most 1024 bytes, which is
	entered with the person's own rights, and in their home folder without
	one or where they may not enter it. _activation_ is as for *screen-app*,
	for a *person* and for what runs in no terminal. The answer is *ok* and the process
	number, with the word *terminal* after the number of a terminal, and
	the start is in the audit log. Refused
	as *screen-terminal* is, and for a launcher or a task there is not.
	Only *sessiond* may ask, and a program of the session that runs in
	a domain of its own (AN ADMINISTRATOR'S WORK).

*screen-run* _N_ *shown*|*quiet* *window*|*terminal* *person*|*administrator* _activation_ _folder_ _words_
	Starts a command that the person typed on the desktop, or one of the
	launchers they made (*launchers*(5)), in session _N_: the program that
	the first of the _words_ names, found on the person's _PATH_ when it is
	no path, with the others as its arguments, and no shell in between. It
	starts in _folder_, a whole path, or in the person's home when that is
	empty. _activation_ is as for *screen-program*, or empty. The program is looked for and the folder entered as the person,
	never as root, by *login --run* (*login*(1)). With *terminal* it runs
	in a terminal's window that stays once it ended (*terminal --stay*);
	as *administrator* it runs there too, through *elevate*(8), which has
	the secure screen ask for a password. The folder and the words have at
	most 32768 bytes together, and there are at most 256 words. The answer
	is *ok* and the process number, with the word *terminal* after the
	number of a terminal, or why it did not start: that there is no such
	program, or that the folder cannot be opened. It comes once that is
	known, and authd answers others meanwhile; a command that has not said
	why it does not start within 10 seconds, as in a folder on a share that
	does not answer, counts as started. The start is in the audit
	log with the program's name and without its arguments, which can hold a
	secret. Refused as *screen-terminal* is. Only those may ask that may
	ask for *screen-program*.

*end-program* _N_ _process_
	Ends the program that _process_ is of, in session _N_: its window
	does not answer, and the person chose *End it* (*windowd*(1), *A
	WINDOW THAT DOES NOT ANSWER*). The program of an app is all that its
	runner started; another is the process and all it started. They are
	killed at once. Refused for a process of another session or another
	account, so for what runs through *elevate*(8), and for the desktop's
	own programs. What a program started as another account keeps
	running. The answer is *ok* and how many processes were ended, or
	why it was not, and both are in the audit log. Refused for a session
	that is not ready or is ending. Only *sessiond* may ask.

*screen-ai-service* _N_
	What session _N_'s window server starts *actionsd* with
	(*windowd*(1), *AI CLIENTS*): the answer *ok* comes with two
	descriptors, the folder in which the service keeps what it knows of
	the person, and a connection to *bundled*(8) that authd opened for
	them. authd makes both anew for each start. Refused for a session
	that is not ready or is ending. Only *sessiond* may ask.

*screen-notifications* _N_
	A connection to *notifyd*(8) for the desktop of session _N_: the
	answer *ok* comes with one descriptor, on which authd has said, as
	root, which account and session it speaks for. The desktop needs no
	right of its own to show and answer the person's notifications.
	Refused as *screen-ai-service* is, and while notifyd does not run.
	Only *sessiond* may ask.

*run-app* _id_ _display_
	Runs the app _id_ for the person who asks, or the guest, with four
	descriptors sent with the request's first bytes: the app's 0, 1
	and 2, and its runner's end of a link to the asker (APPS).
	_display_ is the path of the desktop's socket the app is to show
	its windows on, empty for none. The answer is *ok* and the process
	number of the app's runner. *bundle*(1) asks this for each run of
	an app in its sandbox.

*run-data* _id_
	Starts the runner of one command that is to reach the data of the app
	_id_, for the person who asks, with four descriptors as *run-app*
	takes them. The answer is *ok* and the runner's process number.
	*bundle data* asks this (*bundle*(1)), and the person is asked before
	the command runs (APPS).

*app-desktop*
	A connection to the window server that shows the asker's app, for the
	runner of an app on a screen session's desktop (APPS): *ok* and one
	descriptor. The runner asks as the app starts, and again each time the
	window server was started again. Any other program is refused.

*app-again*
	Another connection to *bundled*(8) for a run of the asker's app, for
	the runner of an app on a desktop whose app was updated while it ran
	and ended to be started again (*bundle*(1)): *ok* and one descriptor.
	Any other program is refused.

*screen-unlock* _N_ _password_
	*ok* if _password_ is the password of session _N_'s person and
	they may sign in now, else *wrong*, *closed* or *not-now* as for
	*screen-session*. A guest session's is *ok* with any password, as
	its lock is a curtain. A session that opened with no password
	(*screen-start*) has its keyring opened by its first unlock with
	the password; a keyring that is open stays as it is. Only *sessiond*
	may ask.

*screen-start* _name_ *auto*|*asked* [_words_...]
	Opens _name_'s screen session as *screen-session* does, but with no
	password, for *session start* and the automatic sign-in
	(*session.toml*(5), *auto-sign-in*). It is *auto* for the
	automatic sign-in and *asked* for root's request; the words after it
	replace the account's first program. The checks of a sign-in hold
	but the password: a person's account, not the guest's, enabled, not
	ended, inside its hours, allowed at the screen, and not one that
	must choose a new password. *auto* is refused for an
	administrator's account, checked at each boot since an account may
	have become one (SES-104). The keyring stays closed until the first
	unlock. The answer is that of *screen-session*, and each start is in
	the audit log. Only *sessiond* may ask.

*ask-time-for* _name_ _minutes_ _password_
	A managed person's request for _minutes_ more past their hours
	(1 to 240), made at the time-up
	lock of their screen session with their own password, as *ask-time*
	does from them (ADR 1111). Only *sessiond* may ask.
	Each ask reaches the managers as a notification from "Family". A
	press of its *Allow*, which *notifyd*(8) tells authd of, is the
	manager's own *answer-ask* with *yes*, from the session they pressed
	in, where the secure screen asks for their password for that ask
	alone.

*end-screen-session* _N_ *asked*|*forced*
	Ends session _N_: with *asked* its processes are hung up, with
	*forced* they are killed. The answer is *ok* and how many it
	signaled; the session's end follows on the *screen-events*
	connection. *sessiond* may ask, and so may root, inside
	*elevate*(8).

*screen-events*
	Keeps the connection open for lines about the sessions:
	*ended* _N_ _how_, with _how_ *signed-out*, *forced* or *keeper*
	(its keeper ended, SES-102); *guest-wiping*, as the guest's last
	session is being erased and the guest cannot sign in;
	*pausing* _N_, *frozen* _N_ _until_ and *thawed* _N_, as a managed
	person's programs are to be paused at the end of their hours two
	seconds from then, are paused until the Unix time _until_, and run
	again (ADR 1111); *working* _N_ [_work_], what the file service of a
	person does whose last session _N_ is, a line of JSON, and without
	_work_ once it does nothing (FILE SERVICES), at most once a second;
	and *guest-ready*, once the guest may
	sign in again, or went off or on, when the tiles are to be asked
	again (GUEST). A guest session ended as authd
	started is told as *ended* _N_ *forced* on the first such
	connection. A later one takes over. Only *sessiond* may ask.

*screen-sessions* _N_[,_N_]...
	After *sessiond* or authd started again: names the sessions
	*sessiond* knows. authd takes back each that the kernel still has as
	the first process of a *screen* login session of that number, in a
	screen domain, for a person, and answers those it keeps, with spaces
	between: each the session's number, and where authd started terminals
	there that still run, *=* and their process numbers with commas
	between, as *412=640,702*. It knows of none that it started before it
	was started again itself.
	A session it has open stays, named or not, until its keeper ends.
	A guest's is never taken back (GUEST). Only *sessiond* may ask.

*session-of* _N_
	Who login session _N_ is (LOGIN SESSIONS): its account, kind,
	terminal, when it started in seconds since 1970, and for an SSH
	session the client's address, in fields with tabs between. Only
	root and *sessiond* may ask.

*guest* *on*|*off* [*now*]
	Turns the guest on, making its account and home, or off, removing
	them once its last session is erased (GUEST). *off* is refused
	while a guest session runs, unless *now* ends that session first,
	killing its processes. *on* is refused with SES-105 when an account
	or a group named *guest* is there that is not the guest's. Only
	root may ask, inside *elevate*(8), as *session guest* does
	(*session*(1)).

*set-picture* _name_ [*remove*]
	Sets _name_'s picture (ADR 1127) to the one file the request sends
	as a descriptor, or with *remove* takes it away, which is no error
	when there is none. The person asks for their own, and root, inside
	*elevate*(8), for anyone's; the guest and the system's accounts
	have none. authd reads at most 512 KiB and one byte from the start
	of the file, which must be a regular file, and refuses one that is
	longer (*a picture is at most 512 KiB*), that is not a PNG or a
	JPEG (*a picture is a PNG or a JPEG*), or whose header gives no
	size, a side of 0 or a side above 4096 (*a picture is at most
	4096 by 4096 pixels*). It never decodes it. The picture is
	_/system/state/pictures/_number, root's, mode 0644, written
	through a temporary file and a rename. Removing an account removes
	its picture, as erasing the guest does. *tiles* says *picture* for a
	person who has one.

authd knows who asks by the connection: the kernel gives it the process
at the other end, and the user and group it acted for when it connected
(*SO_PEERCRED*, *radix-posix*(7)). An administrator is root inside
*elevate*(8): see ELEVATE.

# KEYRINGS

Each person has a keyring (ADR 0393, *keyring*(1)): secrets such as
tokens and passphrases, kept in a file of authd's own, in which nothing
is in the clear. Its entries are sealed with ChaCha20-Poly1305 under a
random key of its own, and that key under one made from the person's
password with Argon2id, with a salt of its own, at their password
hash's cost.

authd opens a keyring when its person signs in with their password, at
a console or over SSH, or asks *keyring-unlock*, and makes it then if
they have none; an account with no password has none. It holds it open
in its own memory while one of their sessions runs, and closes it,
wiping the key, when the last one ends. A sign-in to the web console
(WEB CONSOLE) opens none.

A change of password seals the keyring's key under the new one. When
root sets a password without the old one, or the startup-trouble menu
resets it, a keyring that is not open is emptied, since only the old
password opened it, and the person is told; one whose new password is
empty is emptied too. A removed account's keyring goes with it.

authd says when a keyring opens and closes, and why one did not:

```
authd: keyring of alice: open
authd: keyring of alice: closed
```

# JOBS

authd runs the jobs of people for *timerd*(8) (ADR 0478): the lines of
a crontab (*crontab*(5)) and the jobs of *at*(1). It starts each as the
person and their groups, as it starts a session's first program, in a
view of theirs with their own _/tmp_ and a session's network:
*sh -c* with the command, in the folder the job names (the home for a
crontab line, the folder *at* ran in for an *at* job), with the null
device as its standard input and the descriptor timerd sent as its
standard output and error. Its environment is a session's, without
*TERM*, with the job's own settings over it. authd tells timerd when it
ends, as it tells a sign-in program. Only timerd, which is root, asks.
authd runs 16 jobs at once, and timerd starts no more: one whose time
comes while 16 run waits for one of them to end.

A job runs for a person who is signed in, at a console or over SSH; a
share's session, an elevated command or another job does not count.
For one who is not, it runs only if they asked for that with
*crontab --keep-running on* (*crontab*(1)), or chose nothing and the
system's default says so, and no administrator barred it with
*user set --jobs-signed-out never* (*user*(8)). The default is off
unless _/system/settings/jobs.toml_ holds *keep_running = true*, as the
*server* preset writes. Such a job has no keyring, which opens with the
person's password. Root's jobs always run. A job of a disabled account,
or of one that is no person's, does not run.

A job that does not run because its owner is signed out is counted for
them, and their next sign-in says how many did not, after the notices:

```
2 scheduled jobs of yours did not run while you were signed out, the first on Sat Oct 31 02:00 2026. crontab --keep-running on lets them run then.
```

Each job's start and end is a security event, as a session's is:

```
authd: alice's job crontab alice, for process 40: process 71, while they are signed out
authd: alice's job crontab alice, process 71, ended with status 0x0
```

The setting is kept for the person's account, and read and written by the
person themselves (*crontab --keep-running*) or by an administrator
(*user set --jobs-signed-out*).

# FILE SERVICES

Each person who is signed in has one file service, *docd*, which copies,
moves and deletes files for their programs (ADR 1220). authd makes the
socket their programs reach it by, _/system/live/authd/files/_*uid*_/files_,
at their first session: in a folder of root's, so that no program of theirs
can sit in docd's place, and of mode 0600, so that nobody else connects. Beside
it are two more. _apps_ is for the person's apps in their sandboxes: it is the
only one in an app's view, and docd takes whoever comes by it for an app
(ADR 1221). At _find_, *findd*(8) finds files for the person's programs. authd
waits on all three itself, starts docd as the person at the first connection,
in their own domain and in no session, and hands it the sockets; docd starts
findd. In _/system/state/files_ each person has a folder of their own, mode
0700, for what these services can make again, such as the index of their files.
authd makes it at their sign-in and takes it away with the account.
When docd ends, the next connection starts it again; one that ends within 10
seconds of its start rests first, for a second, and longer each time in a
row, up to 30.

docd connects to authd and says one line of JSON in each *files* request:

- *"serve"*: it is there. *ok* comes with the sockets to listen on, and the
  connection stays open for authd's word that it is to end.
- *{"running": ...}*: what it does, how many files and how long yet, or
  *null*. authd passes it on to *sessiond*(8) for a person with no other
  session, who is asked before a sign-out ends it.
- *{"allow": {"program": N}}*: do the plan that comes with it as root (WORK AS
  AN ADMINISTRATOR), for the program _N_.
- *{"write": {"program": N, "write": ...}}*: put the text that comes with it into
  this file as root (A FILE AS AN ADMINISTRATOR), for the program _N_.
- *{"shared": {"path": ..., "was": ..., "with": [N, ...]}}*: the access list
  of this folder of the person's names these accounts, or nobody any more. With
  _was_ it is the folder that was there before.

authd keeps the shared folders of each person in
_/system/state/authd/shared.json_, up to 256, and writes for each person who is
signed in which folders they share and which others share with them, in
_/system/live/authd/files/_*uid*_/shared.json_. It is a list to find folders
by, *Shared with me* in Atlas, and gives nobody a right to them: the access
lists do. Somebody who is new to a folder gets a notification of it, from one
person 10 in an hour at most. What goes into the list is what docd says of the
person it runs as. authd opens none of the folders.

A managed person whose rules say *sharing* *never* (MANAGED ACCOUNTS) adds
nobody to the list: news of a folder that is new to somebody is refused. What
they shared before stays in it, under another name too, until they take it
back. This is about what Atlas offers and lists: a person with a terminal can
still change an access list with *setfacl*(1).
_shared.json_ also says in *off* what the person's managers keep them from,
*connecting* and *sharing*, and is written again when their rules change.

_/shared/everyone_ is the folder of everyone here (ADR 1234). authd makes it
if it is not there, root's and of the group *everyone*, which it makes too: each
session of a person is in it, whatever the group file says, and one of the
guest is not. Whoever is in it may add to the folder, change what is there and
delete it. authd leaves the rights of a folder that is there as they are, so an
administrator closes it for good with *chmod*(1). Beside it, as it starts
the file service of such a person, authd makes their Trash for shared files,
_/shared/.Trash-_*uid*, which is closed to everyone else.

When the last session of a person ends, authd tells their docd so. It has 10
seconds to finish or take away the file that each of its jobs is at, and is
killed then. An authd that was started again finds each docd that runs by the
number in _/system/live/authd/files/_*uid*_/docd_, and goes on with it.

# WORK AS AN ADMINISTRATOR

No program with a window runs as root for a person's files. One job does (ADR
1222), and the prompt for it is in authd's own words. The plan of the job comes
from docd by a descriptor. authd starts *authd --file-work*, a child that is
root with the tree alone, in the person's domain. It reads the plan and refuses
it, whoever asks, when it would move, rename or delete a place that belongs to
the system (ADR 1235), has more than 10,000 items or 16 MiB, names a path that
is not whole, takes out of the Trash what lies in none, or gives more kinds of
rights than the prompt has room to say. It notes each file's drive, number,
times and size, and says what the prompt has to say. sessiond then asks for the
person's password, on the screen that the program was started from: for an
administrator only, and not over SSH. Three wrong ones close the prompt.

On the yes the child becomes */system/commands/file-job* with the same plan. A
file that is another one by then is left out, and the job says so. On FAT and
exFAT, which keep no time that only the kernel sets, a file is known by its
place, size and date alone. What it makes belongs to the owner of the folder it
is in, and nobody else may write to it: a copy takes no access list with it,
and no right of a group or of everyone to write. Only a folder that is shared
gives its own list to what comes into it (ADR 1264). What it moves is copied
and then deleted where a rename would let somebody write in there who may not,
and always on the way into _/system/settings_ or out of it. A person has at
most 4 such jobs at once and one prompt. Nothing that is found on the disk
makes authd refuse a plan: that would tell a program what is in a folder that
is closed to it. Each job is in the audit log, with the words of its prompt:

```
alice allowed a job with files (password typed): process 812 does "Copy “hosts” into the system's settings?" (hosts, 1 KB; from Downloads to /system/settings; This changes how Dukovo works for everyone here.), for process 640
```

# A FILE AS AN ADMINISTRATOR

An app's text goes over one file of the system's in a way of its own (ADR 1351).
docd sends the text, by a descriptor of a sealed memory file, and says which file
it found: its path, number, size and times, and a hash of what it holds. authd
starts *authd --file-write*, a child that is root with the tree alone, in the
person's domain. It opens the file itself, by a path with no link on the way, and
refuses it when it is any other than docd said, when the person cannot read it,
and when it belongs to Dukovo itself (ADR 1235). It copies both texts into its
own memory and counts the lines. The prompt says the file's name and folder, how
many lines are changed, added and removed, and which app asks. The app's name is
the one authd has from its own note of the app's start.

On the yes the same child writes, over the file that it has held open since. The
new file is made beside the old one with its owner, group, rights, access list
and extended attributes, is written out to the drive and takes the old one's
name. When one of these cannot be kept, or the file was changed while the prompt
was open, nothing is written, and docd is told which. Each such write is in the
audit log as a job is:

```
alice allowed a job with files (password typed): process 812 does "Change a file of the system's settings?" (sshd_config, 1 line changed, 1 added; ...), for process 640
```

# AN ADMINISTRATOR'S WORK

A program of the system asks for other work that needs an administrator with
*administrator* and a line of JSON (ADR 1272): _{"do": {"plan": PLAN, "led": LED}}_
to have a plan done, or _"look"_ for the plans it had done. Which program asks is what the
kernel says of the connection's process, and which kinds of plans it may ask for
its launcher says, in the sealed image (*launchers*(5), *administrator*). Every
other program is refused, whatever it asks.

A plan is of one kind. _settings_ names at most 4 settings of the whole computer,
each with the value it gets, and _services_ one service and whether it starts,
stops, restarts, or starts with the computer:

```
{"version": 1, "do": {"settings": [{"key": "time.zone", "value": "Europe/Berlin"}]}}
{"version": 1, "do": {"service": {"name": "sshd", "act": "restart"}}}
```

The settings are *time.zone*, *time.automatic*, *keyboard.layout*,
*power.screen-off*, *power.sleep*, *power.lid-close*, each of these three with
*-on-battery* too, *power.power-button*, *power.battery-critical-does*,
*reader.voice*, *reader.rate*, *developers.allow*, *copies.daily* and
*copies.weekly*. A setting that is none of them, or a value that it does not
take, is refused before anybody is asked.

_LED_ says what led to it. _{"press": SERIAL}_ is what the person did in a window
of the program, by the serial of its event, or 0 for an act of their screen
reader's. authd asks the window server of the screen session whether that is so,
and hears yes once for each act, within a second of it. With a no, or no answer
within 2 seconds, nobody is asked. _{"client": NAME}_ is the call of an AI client,
which the prompt names. It is refused for a person who elevates without a
password, as nobody would be asked, and from a program that authd did not start,
as whatever did may have it say so.

authd keeps the plan and writes the words of the prompt from it; nothing the
program says stands there. Of each setting the prompt says what it is and what
it becomes, as in "Keyboard layout: English (US) to German". authd reads the
first itself, where the setting is kept, and leaves it out where it cannot. On
the yes it gives that plan, in a memory file that nobody can change, to a
child, *authd --do-plan*, which runs the system's own commands for it one after
another, up to the first that fails. The program is answered when it is done,
with _{"came": "done"}_ or with how many parts were done and why the next was
not. If authd ends meanwhile, the child of a plan that an AI client asked for
begins no further part, since the authd that is started next does not know it
and could not stop it for the person; the log says so. The work goes on when
that program ends, and a window that is opened again finds it by _"look"_, for
10 minutes after its end. A person has one prompt and at most 4 such plans at
once. The audit log has the words of the prompt, and what came of it:

```
alice allowed a change of settings (password typed): process 815 does "Change a setting of this computer?" (Time zone: UTC to Europe/Berlin; “Settings” asks for it; This changes how Dukovo works for everyone here.), for process 640
alice's change of settings, process 815, is done
```

One yes can stand for all that the person changes on a page of Settings. With
_{"unlock": {"page": PAGE, "led": LED}}_ a program asks to have a page unlocked,
which is on a list in the sealed image, _/system/resources/settings/leases/PAGE.toml_:
the page's _name_, and the _settings_ that it may change. The prompt names them all.
On the yes the program is answered _"unlocked"_ and the connection stays open: it is
the lease of the page, which authd keeps in its memory alone. Until it ends, a plan is
done without a question if

- the person's press that led to it, by the word of the window server, was in the
  window that the page was unlocked in, and that window lay open to them,
- the same process asks for it, and
- each of its settings is on the page's list.

Any other plan is asked about as ever, and so is an AI client's call. The lease ends
as the program closes the connection, five minutes after the last change, as the
window closes, as the session locks, as the window server ends and as the program has
another page unlocked. That clock does not follow the computer's, which such a page
can set, and goes on while the computer sleeps.

Only a program that authd started, by the ID of its launcher, gets a lease. It
runs in a domain of its own, *people/=system-*_name_, and in a POSIX session of its
own, so that no other program of the person's can signal it, and what it has started
goes through *screen-program* and *screen-run*, beside the person's others. One that
a terminal or an app started is refused, and has each change asked about.

```
alice unlocked the page date-and-time (password typed) for settings, process 640
alice allowed a change of settings (the page date-and-time is unlocked): process 822 does "Change a setting of this computer?" (Time zone: UTC to Europe/Berlin; ...), for process 640
the page date-and-time of settings, process 640, is locked again: nothing was changed for five minutes
```

# DRIVES

*drives* has a drive ejected, unlocked, renamed, or given to everyone here (ADR
1223), for the person at the screen: from a program of their session, which has
to be the one in front and not locked. The drive is one that *volumed*(8) lists
in _/system/live/disk/drives.json_, by its name there, and not another
person's.

What is on a drive was written by a stranger, so authd reads none of it. A
child of its own, *authd --drive*, does what is asked, as root with the tree
alone, in which it mounts and unmounts for everybody, and answers the program by
itself. It goes on when that program ends, so that a drive is not left unmounted
half way. One thing is done with a drive at a
time, and with 8 drives at once. It is done with the drive that was found, or
that the prompt was about, and not with another that has its name or its device
by then.

A drive that is ejected goes with every other volume on its disk, and once all
is written, a notification says that it can be pulled out. While a program uses
something on the disk, nothing is unmounted, and the answer names the programs,
each by its app's name or else by its process's.

To say that a drive is for everyone here, or no longer, takes an administrator's
password, on the same prompt as for work with files. It is in the audit log.

For a locked drive, one that Windows encrypted with BitLocker, authd starts
*authd --unlock-drive*, which reads what the drive takes. A drive on which
BitLocker is suspended opens at once. For another the person is asked on the
trusted prompt for its password or its recovery key, three times at the most,
and the program that asked learns nothing but whether the drive is open. If the
person wants the key kept, it goes into their keyring once it opened the drive,
as *bitlocker* and the number that Windows gave the drive (KEYRINGS), and opens
it the next time without a question. *keyring remove* takes it out again. One
that does not open the drive stays, unless the person has the new one kept: the
number can be copied to another drive.

# FOLDERS OF OTHER COMPUTERS

Each person has a folder _/network_ of their own, with the shared folders of
other computers (ADR 1231). authd makes it when they sign in, as a filesystem
that a program serves (FUSE) and that is mounted nowhere, and puts it in the
view of every program that it starts for them, but for the workers of the
servers that share this computer's own files. Nobody else has a way to it.
A managed person whose rules say *connecting* *never* has none, from their
next sign-in after the change.

*remote-files*(8) serves it. authd starts that as the person when something
first looks into the folder, or connects to its socket, with the network and a
view that holds nothing of theirs but _~/.local/state/remote-files_. It may end
when nobody needs it, and the folder stays. One that fails takes the calls with
it that it had not answered, and is started again at the next look; one that
fails soon after its start rests first, a second and then longer, up to 30
seconds. authd's log says when it starts and how it ended:

```
authd: started the server of /network for alice, process 812
```

It asks authd for the passwords of other computers, and may read, keep and
remove those entries of the person's keyring (KEYRINGS) whose names begin with
*network* or *ssh* and a space. It asks for signatures of the person's SSH keys
too: authd starts *remote-files --keys* for each computer it signs in to, as
the person, with _~/.ssh_ and without the network, at most 16 at once. Anything
else that it says ends it.

When the person signs out the server has 10 seconds to write out what it holds.
An authd that is started again makes new folders for the programs that start
from then on. Those that run keep theirs, with its server, without the keyring.

# PHONES AND CAMERAS

A phone or a camera that is plugged in is the device _/devices/image0_ or the
next, root's alone (*radix-image*(4)). authd opens it for the person at the
screen and hands it to that person's *phone-files*(8), which it starts as them,
with that device and nothing else, and which shows its files in their _/phones_
(ADR 1232). Nobody else has a way to it, an administrator included, and authd
reads nothing that the phone says.

When somebody else signs in at the screen, or takes their session there up
again, authd asks for the phone back and gives it to them. It goes once nothing
on it is in use, so a copy that is under way ends first. While the screens show
the sign-in it stays whose it was, and one that is plugged in then waits for who
signs in.

# SECURITY KEYS AND CARDS

A person's security keys (FIDO2) and smart cards (PIV) prove who they are in
place of the password at the computer itself (ADR 0990). *user key add* adds
one (*user*(8)).

authd has *keysd* ask the key, since no other program speaks to one, and takes
none of its words for an answer. It makes the challenge for each proof from 32
random bytes, the purpose and the account, and checks the signature with the
public key that it keeps. A security key has to say that somebody touched it
and that it checked them, by its PIN or its fingerprint reader, and its count
of signatures, where it keeps one, has to grow: one that does not may be a copy,
and is refused. A card that a person has added is asked when it is in the
reader, and else their security keys are.

What comes of a right proof is a ticket, *key-ticket:* and 43 characters of 32
random bytes, good once, for a minute, for that account, that purpose and the
user who asked. A ticket that is used for anything else is spent. A ticket never
changes a password, adds a key, signs in over SSH or to the web console, or
opens a keyring.

The asker has to be at the computer: *sessiond*, a program of a screen session
or of a session on a console, or one of root's that none of the sessions from
far away started. Help sessions are far away. One key is asked at a time for
each program and each person, 4 in all, for at most 90 seconds, and a program
that hangs up lets the key go.

A wrong PIN and a wrong signature count as a wrong password does (WRONG
PASSWORDS), and while the next password would wait, a key is not asked. A name
without a key, or of no account, is asked for one like any other at a sign-in,
and never proves anything. Each proof, each refusal and each key added or
removed is in the audit log.

# WRONG PASSWORDS

A wrong password is answered only after a wait: 2 seconds for each of
the first three in a row, then twice as long each time, up to a minute,
for that account asked by that user, or, for a Windows PC's sign-in to
the shares, an SSH client's password and a browser at the web console,
from that address. A try made while one waits waits
its turn, so tries at once do not go faster. A right password ends the
run; one forgotten after 15 minutes with no try ends it too. A name
there is not is checked against a hash all the same, and answered the
same way after the same wait, so that neither the answer nor the time
says whether the account is there.

authd holds 160 connections at a time, and takes 4 requests at once from one
process and 32 from a process that runs as root, as admind does. A
connection that waits for the end of a session, a job or a command is not
counted among its process's requests. The most sessions, jobs and commands
that the consoles, sshd, timerd and the web console have at once leave
places for 32 requests. A connection that sends no whole request in 10
seconds is closed.

The wait slows a guesser who keeps to one account or one address. An
address that guesses at many accounts is blocked: see BLOCKING.

# BLOCKING

authd counts each failed sign-in from the network for the address it
came from, whatever account it named, and blocks an address that keeps
failing (ADR 0479). A failure is a wrong password over SSH, a wrong
sharing password, a wrong help-session code (*help-session*(1)), a wrong
password, second-step code or API token at the web console (*admind*(8)
gives the browser's address), or an SSH connection that tried to sign
in, was refused every time, and ended (*ssh-failed*). An address is an IPv4
address or an IPv6 network of 64 bits, since one computer holds a whole
/64; an IPv4 address written as IPv6 is the IPv4 one.

By default, 5 failures from an address within 10 minutes block it for 10
minutes, and each block that comes within a day of the end of the one
before lasts twice as long, up to a day. A right password from an
address clears its count, but not its record of blocks; at the web
console the whole sign-in must be right, with its second step, so that
someone who knows a password and guesses at its codes is still counted.
The count is in
memory only, and is bounded: past 4096 addresses authd forgets the
oldest.

*blocking.toml*(5) sets these numbers, turns blocking off, and names the
networks that are never blocked. authd looks at the file's time of
change and length before each request it answers, and reads it again if
either changed, so a change needs no restart; a file it cannot read is
logged with its reason and the settings stay as they were. Never
blocked, besides those networks, are loopback, this computer's own
addresses, and the address an administrator is signed in from over SSH
or at the web console while their session lasts, so that a mistyped password cannot lock out
the person who is fixing the computer. The console and the serial port
are not on the network, so they are never blocked.

A block goes to the kernel's firewall (*radix-firewall*(2)
*set_blocked*) as the whole list each time it changes: the address, the
seconds it has left, and the ports it closes, which are those *sshd*,
*smbd* and *admind* listen on, as their service files say, or port 22
when none does. The firewall drops what the address starts on those
ports before any rule, and no more: the address still reaches every
other port. The kernel ends a block when its time is up, even if authd
is late. A block does not end a connection that is open, but authd
answers its next password with "this address is blocked for guessing
passwords for" and how long is left, without reading the password, and
*sshd* ends the connection. The same reason refuses a sharing sign-in.

The blocks are kept in _/system/state/authd/blocked_, mode 0600, so
that they outlast a restart: authd gives the kernel those whose time is
not up as it starts. A block is kept for a day after it ends, so that
the next one lasts longer.

Each block, each unblock and each change of the settings is a line of
the audit log, and each administrator's next sign-in is told how many
addresses were blocked since their last (see SESSIONS):

```
authd: blocked 203.0.113.9 for 10 minutes: 5 wrong passwords over SSH in 2 minutes, for root, admin and test
authd: unblocked 203.0.113.9, for process 412 (user 0)
authd: 192.168.1.0/24 is never blocked, for process 413 (user 0)
```

*firewall blocked* lists the blocks, *firewall unblock* lifts one, and
*firewall never-block* changes the networks that never are
(*firewall*(8)).

# HELP SESSIONS

A help session lets a helper who has no account sign in over SSH as
*help* and work in a shell of the owner's, on the owner's screen, which
the owner watches and ends with one key (ADR 0540). *help-session*(1)
asks for it with *help-start*, sending the help screen's terminal and the
ends of two pipes for sshd.

authd makes a resource domain *help-*_id_ below the owner's own,
*people/*_name_ (see SESSIONS), starts the owner's login shell on the terminal
in that domain, as the owner, with *HELP_SESSION*=_id_, and makes the
transcript. The help screen's shell is a session as SESSIONS describes,
but for its domain. A session waits for its helper with a code, made of 16
letters and digits with no *I*, *O*, *0* or *1*, used once, or with the
key the owner named. While one waits for a code, authd keeps
_/system/live/authd/help-waiting_ in place, so that *sshd*(8) offers
passwords for *help*. When the helper signs in, authd gives sshd the
socket's other end and the transcript, and tells the owner's connection.

Each wrong code is counted for the address it came from, as a wrong
password is (BLOCKING), and answered as one is. Five of them spend the
code, for every session that waited for one, which tells its owner; a
session that has no key to wait for then ends.

authd writes event lines on the connection that *help-start* left open,
each ended by a newline: *helper* _address_ _key_ when a helper signs in,
_key_ being their key's fingerprint or *code*; *left* _minutes_ at 5 and
1 minutes before the end; *elevate* _minutes_ when the owner allows
elevate; *spent*; and last *ended* _why_, which is *owner*, *deadline*,
*helper* (their connection closed), *session* (the shell ended), *spent*
or *refused*, after which it closes the connection. When the connection
closes first, authd ends the session.

A session ends when its owner asks (*help-end*, or the key Ctrl-] in
*help-session*), when its time is up, when the helper's connection or the
shell ends, and when authd or *sshd* restarts. authd then stops the domain,
which ends every process the helper started, closes its pipe to sshd,
which ends the helper's connection, writes the end to the transcript and to the
audit log. What the helper changed in the owner's files stays.

Nothing in a help screen asks for a password, since the helper could draw
the question and read the answer. authd tells a process of the screen by
its place in the session's domain, and refuses what it asks for there,
except from a process that is root, as an elevated command is:
*check*, *unlock*, *passwd*, *share-password*, *help-start* and
*help-allow-elevate* answer
"in a help session, nothing asks for your password: run it from another
terminal", and the keyring's requests "in a help session, the keyring
stays shut: use it from another terminal". *elevate* is refused with
"in a help session, elevate runs only while its owner allows it:
help-session allow-elevate". After *help-allow-elevate*, which asks the
password outside the screen, *elevate* in the screen runs for 15
minutes with no password, and its command runs in the session's domain,
so that the end stops it too.

The transcript, _/system/state/help/_*id*_.log_, is mode 0600 and root's,
and holds a line for each step: *start*, *helper*, *typed*, *elevate*,
*spent* and *end*, as *help-session*(1) describes. sshd writes the
helper's lines, and authd the others. The 20 newest of each owner are
kept; an older one is removed as a new session starts. Each step is also a
line of the audit log:

```
authd: alice started help session k7q2mx until 15:04, for a helper with a code: shell process 412
authd: a helper signed in to alice's help session k7q2mx from 192.168.1.30 with code, for process 431
authd: a wrong help-session code from 192.168.1.30, for process 433
authd: help session k7q2mx of alice ended (owner); the helper from 192.168.1.30 with code changed what the transcript shows, which stays
```

# RESCUE

*dukovo-rescue*(8) starts authd in Rescue when the installed system had SSH
on, so that its administrators sign in over SSH to repair it (ADR
0540). Rescue's live system has accounts of its own, but authd then signs
people in by the installed system's: it takes the users, groups, password
hashes and keys from the root Rescue mounted, through the link
_/system/live/rescue/root_, which dukovo-rescue makes in a folder that only
root writes. A system started without *rescue=* on the kernel's command
line, or a link that is not root's, reads nothing there.

In Rescue authd answers *ssh-key*, *ssh-password*, *ssh-session*,
*ssh-failed*, *ssh-ended*, *blocked* and *unblock*, and refuses every other
request with "Rescue changes no account: authd answers only SSH's
sign-ins here", the help requests among them. It signs in only the
root's administrators, a member of _admins_ other than root, and refuses
anyone else with "only this computer's administrators sign in to Rescue".
It writes nothing to the root: no sign-in record, no notice, no change of
an account; its blocks and counts are in Rescue's own memory, and its audit
lines go to Rescue's log. The sign-in rules over SSH are *sshd*(8)'s, by the
root's _sshd_config_.

An administrator's session over SSH is not their shell. authd starts
*dukovo-rescue --ssh* _name_ on their terminal, as root, as an elevated
command runs, with *SSH_CONNECTION* set and no password asked again; a
command, SFTP or a forwarder is refused. The menu says who signed in, and
its choice to open a shell is the shell.

# SESSIONS

A session is the processes of someone who signed in, acting for their
user and groups (*radix-names*(2)), on the terminal they signed in at
(ADR 0250). authd starts its first process itself, as its own child,
with the *names* capability that Spark gives it because its service
file asks for it (*names = true*, *service.toml*(5)), and that no other
service holds:

- it stamps a copy of its root for the user and their groups, and makes
  one without the bypass right or the control right from that, the
  session's root, so that the session mounts and unmounts nothing;
- it opens _/system/commands/login_ through that root, so that it is a
  program the user may run;
- unless the user is root, it builds a view (ADR 0215) acting for them,
  as the session's root in place of that copy: each name of the root at
  its place, with the user's own _/tmp_ at _tmp_ (see below);
- it makes a process, names it for the user and their groups, and gives
  it that root, the random source, the log, the terminal as its
  descriptors 0, 1 and 2, the network and the jit capability (see
  below), and nothing else of authd's: not its root, not the names
  capability, not the bypass right;
- it gives them the terminal, whose node in _/devices/pts_ then has their
  user and group and mode 0600 (*radix-posix*(7), TERMINALS): one that is
  root's, as those that *consoled*(8), *sshd*(8), *admind*(8) and
  *serial-console*(8) sign people in on are, and no other person's;
- it runs *login --session* in it, with the environment *HOME*,
  *SHELL*, *USER*, *LOGNAME*, *PATH=/system/commands*, *TERM*,
  *LANG=C.UTF-8* and *EDITOR=nano*, and *XDG_VTNR*, the console's
  number, for a sign-in at a console; login makes the terminal the
  controlling terminal of a new session and runs the user's shell in
  their home.

Each person has a _/tmp_ of their own (ADR 0255),
_/system/live/authd/tmp/_*number*, theirs and mode 1777, which authd
makes at their first sign-in; their sessions share it, so tmux and
screen find their servers from any of them, and no one else's view
holds it. It lasts until the computer stops, and removing the account
removes it. Each place of the view is attached without the bypass
right and without control, so the owners and modes of the files decide
as they would without it, and nothing is mounted or attached in it. A
name added to the root after a session started is not in its view
until the next sign-in. Root's sessions, and commands run with
*elevate*(8), keep the whole tree and the system's _/tmp_; root finds a
person's at its real path.

The network comes from the capabilities that authd's service file asks
Spark for (*network.outbound*, *network.listen* and *admin.network*,
ADR 0257). A session connects out, and listens on the ports from 1024,
as anyone may on Linux, but sets up no interface and listens on no port
below 1024: binding one fails with *EACCES*, as on Linux. Root's
sessions, and commands run with *elevate*(8), get the network as authd
holds it, so *ip*(8) sets the interfaces up and a server listens on
port 80.

The jit capability (*radix-jit*(2), ADR 0624) comes from Spark too,
because authd's service file asks for *memory.jit*. authd puts it in
_SLOT_JIT_ of each session, help screen, web terminal, SSH session, job
and elevated command, with the copy and transfer rights, so that their
programs keep it through *fork* and *exec*. Holding it gives no program
memory that is writable and executable: *bundle*(1)'s *run* uses it to
give memory.jit to an app whose bundle was granted it, and *linux*(1)'s
*run --allow-jit* to the Linux program it starts, and neither puts it in
the sandbox. A share session's, an NFS worker's and the web console's
workers do not get it.

The groups are the account's own and each group of
_/system/settings/group_ that lists its name, up to 32. A session
started, and a session ended, with the wait status of its first
process, are security events:

```
authd: alice signed in on pts/0: session process 63, for process 58 (user 0)
authd: alice signed out on pts/0: session process 63 ended with status 0x0
```

Each person's sessions run in a resource domain of theirs,
*people/*_name_, or *people/*_number_ for a name longer than 23 bytes
(ADR 0630): authd makes it at their first session below the *people*
domain, which Spark gives it for its file's *people = true*
(*service.toml*(5)), and lets go of it once no thread runs in it or
below it, so a program left running keeps it for the next session. Every
session runs there: at a console or in the desktop, over SSH and its
forwarder, in the web console, a person's jobs and share sessions, and
the commands they elevate (ADR 0946). A session with a shell, and an
elevated command, holds the domain in SLOT_DOMAIN with the read and
write rights: it makes domains and processes below it, as *linux*(1)'s
*run* and a container do, but cannot change its limits or stop it
(*radix-resource-domain*(2)). Without the *people* domain authd logs
*it holds no people domain, so sessions run in its own* and runs them in
its own domain. A process authd makes ends when authd does, so a restart
of authd ends the sessions it started.

Without the names capability authd logs *no names capability: sign-in
cannot start sessions* when it starts, and refuses *session*.

A share session is a Windows PC's, signed in through *smbd*(8) (ADR
0228): authd starts *smbd --worker* as the person, as it starts a
session's first process, in a view of theirs, with the pipe smbd sent
as its descriptor 0, smbd's log as 1 and 2 and the PC's connection as
3, and no network of its own. It is on the terminal *smb*, from the
PC's address, and ends with the connection, when the person's sharing
password is cleared, or at *end-shares*.

Before a session's programs start, authd writes on its terminal when
the person last signed in, and the wrong passwords typed for them since
(see SIGN-IN RECORDS), as Linux's pam_lastlog does:

```
Last sign-in: Sat Oct 31 12:40 2026 on pts/0
Since then, 1 wrong password was typed for bob, the last on Sat Oct 31 12:44 2026 on pts/1.
```

Then what the person is to be told since they last signed in, which
authd forgets once the session starts: today, that a password was reset
from the startup-trouble menu, which every administrator is told:

```
authd: the password of alice was reset from the startup-trouble menu, by process 61 (user 0)
```

```
Your password was reset from the startup-trouble menu on Sat Oct 31 12:40 2026.
The password of alice was reset from the startup-trouble menu on Sat Oct 31 12:40 2026.
```

# SCREEN SESSIONS

A screen session is a person's graphical session (ADR 1120). *sessiond*
draws the sign-in, lock and secure screens, and sends authd the requests
above; it runs as the account *session*, numbered as a service's (100 to
999), whose name no other account may take. authd makes the account when it
starts, if it is missing: a service account, its home
_/system/state/sessiond_ and no password. For *screen-session* authd
checks the password and the account as for any sign-in, including the
sign-in rules of managed accounts (MANAGED ACCOUNTS) and the end date and
the mark to change the password (ACCOUNTS THAT END), and opens the
person's keyring. Then it:

- makes the person's runtime folder, if there is none (below);
- makes the domain *people/=screen-*_name_, or *people/=screen-*_number_
  for a name too long for a domain name, beside the person's own *people*
  domain, in a name that no account's can be. The person names it,
  because the domain must be there before the keeper starts, whose
  process number numbers the session. A program of the person cannot
  signal processes in it (ADR 0526), a freeze of the person's own domain
  leaves it drawing, and *sessiond*'s end does not stop it. authd holds no
  capability to it once the keeper has started;
- makes the folder _/system/live/authd/screens/_*N*, root's, mode 0755,
  and in it three listening sockets, mode 0600, which no program of the
  person can remove or replace: *wayland-0* and *actions-0*, the person's,
  and *wayland-0.apps*, root's, to which authd connects for the runners of
  apps (APPS). AI clients connect to *actions-0*
  (*windowd*(1), *AI CLIENTS*), and authd has the kernel keep who does
  (*radix-posix*(7));
- starts the keeper, *windowd --keep-screen* (*windowd*(1)), as the
  person, in that domain and a POSIX session of its own, in a new login
  session of kind *screen* (LOGIN SESSIONS) whose number _N_ is the
  keeper's process number, with */devices/null* as its descriptors 0 to
  2, the display holder as 3, the link as 4, and the sockets as 5 to 7,
  and answers *ok* _N_.

The keeper starts the window server, which tells *sessiond* it is up and
is lent the screens. *screen-ready* then starts *login --screen* in the
person's own domain. A person has at most one screen session, and at most
8 are open at once: the ninth is refused with *busy* and SES-101.

A session ends when *sessiond* or root asks (*end-screen-session*), when
its first program ends, which signs the person out, or when its keeper
ends, which leaves nothing to draw it (SES-102). authd then kills what is
left of it, removes its folder, and tells *sessiond* on the
*screen-events* connection. A person's keyring closes when their last
session of any kind ends.

authd keeps nothing about screen sessions on disk. After it starts again,
*sessiond* names the sessions it knows with *screen-sessions*, and authd
takes back each one the kernel still has. Their keepers are no longer its
children, so it finds their end in _/processes_ (*radix-proc*(5)), looking
every 100 ms while it ends one. It signals every session's processes
through the kernel, whoever runs them and whether or not they are below
it (*radix-process*(2)'s *signal_login*, ADR 1139): SIGHUP when the
person signs out, SIGKILL when the session is ended forced or its keeper
fails.

A command asked for with *elevate*(8) from a screen session gets that
session's socket as *WAYLAND_DISPLAY*, _/system/live/authd/screens/_*N*_/wayland-0_,
whatever path *elevate* sent, so a socket the person made in a folder of
theirs is not taken for the session's.

The runtime folder is _/system/live/authd/run/_*uid*, the person's, mode
0700, in a folder of root's, mode 0755. Every program authd starts for a
person, in a session of any kind, a job or a help session, has
*XDG_RUNTIME_DIR* name it, but not an NFS worker (*nfsd*(8)); an elevated
command runs as root and has none. authd removes it, with what is in it,
once the person has no session left and no process of theirs runs.

# APPS

authd starts every app that runs in its sandbox for a person or the
guest, whether they type its command (*run-app*) or their desktop opens it
(*screen-app*), so that no program of theirs makes an app's process
(ADR 1098). What it starts is the app's runner, *bundle run-started*
(*bundle*(1)), as the person, from _/system/commands_, in a view of authd's
own making and with a clean environment. For *run-app* it is started
beside the asker (*radix-process*(2)'s *start_beside*): in its process
group, at its terminal and with its limits, in its login session. For
*screen-app* it joins login session _N_ with _/devices/null_ as its 0, 1
and 2.

For each run authd opens a connection to *bundled*(8), says on it whose
app it is and how it was started, and hands it to the runner as its
descriptor 4. The link to the asker is its descriptor 3. authd does not
read the link and has no part in a run: apps go on when authd starts
again.

With what authd says goes the file tree, opened as the person sees it:
their number, their groups, and root's right to pass a folder's mode, which
only bundled is given. bundled opens the folder of the app's data through
it, in _/users/.app-data/NUMBER_, which no program of the person's walks
into, and hands the runner that folder alone (*bundled*(8), APPS' DATA).
As a person signs in at a console, on a screen or over SSH, authd tells
bundled that their home is there (*home* _NUMBER_), so that data apps kept
in it is moved. It waits for no answer.

A command that *bundle data* runs has a runner of the same kind
(*run-data*), in the person's own view of the tree and in no app's. authd
tells bundled which app it is for and which process asked, and bundled holds
the runner until the person allowed the command on a card. The runner takes
the folder, and never the process that asked, since whoever made that one
may read and take all it has. For an app that is run with arguments that
reach its data, authd tells bundled the process that asked too.

The view holds the folder of the person's apps' temporary files, which is
in _/system/live/bundled/tmp_ and named by the person's number: theirs,
mode 0700, in a folder of root's with the same mode, which no program of
the person's walks into. Each app's folder in it is that app's _/tmp_.
It is erased with the account and at the end of the guest's session.

An app shows its windows on the desktop of the login session it was asked
for in, and a request that names another is refused. From a login session
with no desktop, such as an SSH session, it may name any desktop the
person is signed in to. An app that is asked for on any other desktop runs
with no windows, and says why.

From a console it may also name a desktop the person started there with
*desktop*(1), but only while they have no screen session. The socket of such
a desktop is the person's, and so would be one that a program of theirs
made to see what an app draws and to type in it: authd cannot tell the two
apart. So a second desktop at a console shows no app while the person is
signed in at the screen, and while they are not, a program that waits at a
console can have an app show on a desktop of its own.

The window server of a screen session takes an app's windows from root
alone, since whoever brings them says which app they are of
(*windowd*(1)). authd notes each runner whose app shows on a desktop,
before it runs: a file in _/system/live/authd/runs_ named by its process,
with the account, the screen session or *-* for a console's desktop, how the
app was started, and its ID. A runner that asks *app-desktop* or
*app-again* is found by its process, which the kernel names. For the
first authd connects to its session's *wayland-0.apps*, writes the noted ID
there and hands the connection over. It knows the runners from their notes after it
was started again, and takes a note away once its runner ended.

# GUEST

The guest is an account anyone signs in to at the sign-in screen without
a password, once root turns it on with *session guest on* (ADR 1126). It
is off at first. Its account is *guest*, full name *Guest*, home
_/users/guest_ with the folders *user add* makes, marked in
_/system/state/authd/lifecycle_ as _number_ *guest yes*, with a disabled
password line, so that no password opens it anywhere.

Each guest session has a user number of its own, from the guests'
block, 59000 to 59999, which no other account gets: *user add* skips it.
The guest takes the next number of the block in turn, and the first again
after the last, so that nothing an earlier guest left that is kept by its
number, such as a log line, a crash report, a shared memory object or a
file on a removable disk, is the next guest's to read. authd keeps the
last number given in _/system/state/authd/guest-number_. The block comes
around again after 1,000 guest sessions.

The guest signs in at the screen alone, one session at a time. authd
refuses it every other sign-in: a text console, SSH, the shares, NFS and
the web console. It refuses the guest's own requests to check or set a
password, open its keyring with one, elevate, unlock *elevate*, start a
help session or keep its programs running after its sign-out; and root's
requests to start its jobs (*crontab*(1) and *at*(1) refuse it too), to
change, disable, enable, rename or remove its account, to set a password
of it, to put it in a group or name it a manager, and *bundled*(8)'s
install check for it. Its sessions have no group but its own, whatever
the group file says. Its keyring lives in authd's memory alone, and goes
at its sign-out. Its lock is a curtain: *screen-unlock* asks no password.

When a guest session ends, authd erases it, in this order, and refuses
the guest's sign-in meanwhile (SES-103), telling *sessiond*
*guest-wiping*:

. it stops the domains the session ran in, *people/guest* and its screen
  session's, with *resource_domain.stop*, which ends every process in
  them and below them at once, so that no program slips out by forking,
  and waits up to 5 seconds until no process of the number is left;
. it renames _/users/guest_ to _/users/.wiping/guest-_*time*-*number*,
  a folder of root's, mode 0700, on the same volume, and what the apps
  kept for the number (_/users/.app-data/_*number*) to a folder beside it,
  and starts *authd --erase*, which deletes both, and the number's _/tmp_
  (_/system/live/authd/tmp/_*number*) and runtime folder, while authd
  goes on answering;
. it drops the keyring and the notices for the guest, removes the
  number's sign-in records (the machine's own keep their lines) and its
  grants file, has *bundled*(8) forget its grants (*forget-person*) and
  *notifyd*(8) its notifications, and removes the number's shared memory
  objects in _/devices/shm_;
. it gives the account the next number of the block and a fresh home,
  or, when the guest is turned off, removes the account; and tells
  *sessiond* *guest-ready*.

authd erases the guest each time it starts too, for what a crash left,
which takes a number. A guest session still running then is ended first:
authd tells *sessiond* *ended* _N_ *forced*, never takes it back, and
then erases. authd started again holds no capability to the domains of
that session, and may not signal processes that are not below it: those
it cannot end run on as the last number, which the log says, until the
machine stops. *authd --erase* deletes what waits in _/users/.wiping_ as
authd starts, too.

System V shared memory segments and semaphore sets of the guest's are not
removed: the kernel gives no way to list them by owner yet.

# LOGIN SESSIONS

The kernel gives each process a login session (ADR 1121): a number, which
is the number of its first process and is not used again while the
computer runs, and a kind, shown by _/processes/_*n*_/status_ as the line
*login:* _number_ _kind_ (*radix-proc*(5)). A child has its parent's.
authd starts the first process of every session of a person it starts, and
only it may name one, with the *people* domain it holds
(*radix-process*(2)'s *new_login* and *join_login*):

*screen*
	A graphical session: its keeper's, and the processes below it. The
	person's first program joins it.

*console*
	A sign-in at a text console.

*ssh*
	An SSH session.

*web*
	The web console's terminal and the sessions it starts.

*job*
	A job of *at* or of a timer (JOBS).

*share*
	A share's worker (*smbd*(8), *nfsd*(8)).

*help*
	A help session (HELP SESSIONS).

A command asked for with *elevate*(8) joins the login session of its asker,
so a window it opens belongs to the screen session it shows in. A service
and the kernel's own processes have none, and show *login: 0 none*.

As it starts, authd starts one session for *nobody* that runs *true* and
ends, to see whether a person could sign in, and writes the outcome to
_/system/live/authd/sign-in-check_: *works*, or which step failed and why.
It asks for no password, has no terminal and leaves no sign-in record, and
no request starts it. The health check of *sysupdate*(8) reads the file, so
that an update that nobody can sign in to goes back (BOOT-109, ADR 1363).

*session-of* _N_ answers who a login session is, for root and *sessiond*:
the account, the kind, the terminal, the start, and for *ssh* the client's
address. A service that serves a session tells by a Unix socket's peer
(*radix-file*(2)'s *socket_peer*) whether a client is in it. *who*(1)
lists a screen session as *screen* _N_ in its terminal column.

# SIGN-IN RECORDS

authd records the sign-ins in _/system/state/sign-ins_, for *last*(1),
*lastb*(1) and *lastlog*(8) (ADR 0254), a line of text each: the time
in seconds since the epoch, what happened, and its fields, *-* for
none:

```
1793440000 boot 1.0.0-alpha.2
1793440100 in alice pts/0 - 61
1793440200 failed bob pts/1 -
1793440300 out alice pts/0 - 61
1793440400 down
```

- *boot*: the computer started, with the kernel's release. authd
  records it as it starts, once for each start of the computer, with
  the kernel's time of the start, and notes that time in
  _/system/live/authd/boot_, which *last*(1) tells the start that runs
  by: a time service that sets the clock after the start moves the
  start's time as the clock tells it, and the note stays.
- *down*: authd was asked to end, as Spark asks each service when the
  computer stops. The sessions end with it.
- *in* and *out*: someone signed in, or their session's first process
  ended, with the terminal, where from (*-* at the computer itself),
  and that process, which pairs them.
- *failed*: a wrong password was typed at a sign-in, with the name
  typed.

A web console session (WEB CONSOLE) is recorded on the terminal *web*,
from the browser's address, with its worker's process as the session,
and a wrong password or app code at its sign-in as *failed* there. A
person's own shell in the console's Terminal is recorded on its terminal,
from the browser's address, as an SSH session's is. A
share session (SESSIONS) is recorded on the terminal *smb*, from the
PC's address, and a wrong sharing password as *failed* there. An SSH
session on a terminal is recorded on it, from the client's address; one
without a terminal is not, as on Linux. A wrong password over SSH is
recorded as *failed* on the terminal *ssh*, from the client's address; a
key that does not sign in is not, as Linux's sshd records only
passwords.

The starts and stops are in _system_, which everyone reads. Each
account's sign-ins, sign-outs and wrong passwords are in a file named
by its number, root's and the account's own group's, mode 0640, so the
person and root read it. The wrong passwords typed for names that are
no account's are in _unknown_, root's alone. The directory is 0711, so
no one but root lists it. A file that grew past 512 KiB keeps its
newest 4096 lines, and its newest sign-in with its sign-out and its
newest start if they are older.

# WEB CONSOLE

*admind*(8) is the web console's server (ADR 0514), and holds no secret:
authd checks each password, code, passkey and token, decides who signs
in and what a session may do, starts each session's worker and runs the
commands that an administrator's session runs. The requests are the
*console* ones (THE SOCKET). admind's, which only root may send, are
refused to anyone else; a person's own, about their own account, are
answered for the user the connection gives.

*begin* _address_ _name_ _password_
	Checks the password of _name_ as *check* does, for a browser at
	_address_: the wait after a wrong one is counted for the account
	from that address, and a wrong one is recorded (SIGN-IN RECORDS).
	Then it checks the account's right to the console, and refuses
	root, a disabled account, and one that is neither an administrator's
	nor in the group *console*, saying so only to someone who gave the
	right password. The answer is *ok done* _ticket_, when the sign-in needs no more, *ok
	step* _ticket_ _kinds_, when a second step comes, _kinds_ being
	*app*, *passkey* and *recovery*, joined by commas, or *ok needs-step*
	_ticket_, when the sign-in rules (*admin.toml*(5)) ask for a step the
	account has not got, so that its session may only add one. An
	account marked to change its password is answered *ok new-password*
	_ticket_ in place of *done* or *needs-step*. A ticket
	is 32 random bytes, in hexadecimal, that only the process it was given to
	may use, once, for 5 minutes; authd keeps 128, and lets the oldest go
	first.

*trusted* _ticket_ _token_, *code* _ticket_ _code_
	Give the second step of a sign-in: a browser's token, from "Trust
	this browser", which skips it, or a code. A code is the app's 6
	digits, taken from the step before, now or after, each step once
	(RFC 6238), or a recovery code, taken once; a wrong one waits as a
	wrong password does and is recorded. The answer is *ok done*, or
	*ok new-password* for an account marked to change its password; a
	passkey's second step is answered the same.

*new-password* _ticket_ _password_
	The new password of a sign-in that answered *new-password*, after
	its second step if it has one: never before, so that a password
	alone sets no other. The password policy rules it (*ACC-116*), and
	the one the account has is refused; a refusal leaves the sign-in
	asking until its ticket is too old. It is set as the person's own
	change, which takes the mark away, and the keyring is sealed under
	it with the password the sign-in began with, which authd keeps
	until then and no longer. The answer is *ok done* or *ok
	needs-step*, what the sign-in needs next.

*challenge* _purpose_ _value_ _relying-party_, *passkey* _purpose_ _value_ _answer_...
	A passkey's second step, a passkey alone and a passkey that unlocks
	a session (WebAuthn). *challenge* gives 32 random bytes to be signed,
	for 5 minutes and once, for the account's passkeys at that name;
	*passkey* checks the answer: that the challenge is the one given for
	this purpose, that the browser's page is the console's own, that
	the key is one of the account's for that name, its signature, and
	that its count rises unless it and the one kept are both 0. A
	passkey alone, and one that unlocks, must have checked the person
	(PIN, fingerprint or face). The keys are ES256, EdDSA and RS256, the
	last of 2048 to 4096 bits. A new passkey's attestation is not
	checked. A name that is an address is refused, since no browser
	makes a passkey for one. authd keeps 128 challenges.

*start* _ticket_ *trust*|*once* _browser_
	Starts the session of a sign-in that is done, once, and answers
	*ok* _process_ _session_, and, with *trust*, the token that the
	browser keeps for 30 days. The request comes with three
	descriptors: the pipe of admind's calls, the pipe of the replies,
	and the log. Pipes, since a socket cannot be sent (ADR 0091). authd
	starts the session's worker, *admind --worker*, as the person, with
	their groups and the network of a session and nothing else of one's,
	no shell, its 0 the calls' pipe, its 3 the replies' pipe and its 1
	and 2 the log, as a child of its own; the worker's calls to authd are the person's own requests. The
	session is 16 random bytes, in hexadecimal. A sign-in that needs a
	second step the account has not got starts a session that may only
	add one. authd keeps 64 sessions, and audits and records each
	(SIGN-IN RECORDS).

*unlock* _session_ *password*|*code*|*passkey* _proof_
	Unlocks the session for 15 minutes after the person proves again
	that it is them, with their password, an app's code or a passkey
	that checked them; a recovery code does not do. *extend* sets the
	end to 15 minutes from now, while it is unlocked; *lock* locks it at once;
	*end* ends the session, which the worker's end does too. A session
	past *session-hours* does not unlock, and an end by *idle-minutes*
	is admind's to say. Unlocked sessions are kept in memory only.

*permission-words* _session_ *mine*|*machine* _id_ _permission_
	Prints what the question whether app _id_ may have _permission_ says
	(ADR 1430), as *bundled*(8) words it. *mine* is the session's own
	account; *machine* is root's, and only an administrator may ask for
	it. authd starts a fixed command of *bundle* as root, with the
	descriptors and the pipe that come with the request.

*permission-give* _session_ *mine*|*machine* _id_ _permission_ _list_ *password*|*code*|*passkey* _proof_
	Allows it, after a proof as for *unlock*, asked for each yes, also
	while the session is unlocked. _list_ is the SHA-256 of the app's
	signed list that the words were about. A passkey answers a challenge
	made for this session and this yes alone. A wrong proof waits and is
	counted as for *unlock*. authd then starts the command that has
	*bundled* record the yes, writes it to the audit log, and tells the
	person of it at their next sign-in.

*permission-proven* _process_ _uid_ _id_ _permission_ _list_
	From bundled: whether _process_ is the command authd started for a
	proved yes to just this account, app, permission and list. The answer
	is *ok done* _name_, who proved it, once. Any other ask is refused
	and audited.

*elevate* *session* _session_|*token* _token_ _area_ [_language_...] *--* _command_...
	Runs _command_ as an administrator for an unlocked session, or for
	a token whose scopes name _area_, the console's area of the action
	that runs it, or are *\**, as *elevate* does for a pane (ELEVATE),
	with its four descriptors, and answers as it does. A scope that only
	reads, such as *services:read*, is never enough, and _area_ is never
	*\** itself. The
	account must be an administrator's, and one that may sign in. The
	command is found in _/system/commands_ and _/applications/commands_
	only, by a path with no *.*, *..* or empty part, and is never a
	shell (*nukesh*, *sh*, *bash*, *dash*, *zsh*, *ksh* or *fish*); a
	command has at most 64 arguments and 32 KiB. The command's
	environment, as *elevate*(8)'s, has *DUKOVO\_CONSOLE\_SESSION* too: the
	first 8 characters of the session's ID, or *token* and the token's
	name. The audit log says whose right ran it, and for a token, the
	area.

*run* *session* _session_|*token* _token_ _area_ [_language_...] *--* _command_...
	Runs _command_ as the person of the session or the token's owner
	themselves (ADR 1150), with their own rights and groups and their
	resource domain, which the command holds with the read and write
	rights, as a shell of theirs does, and with its four descriptors, as
	*elevate* has them. It asks for no unlocked session and no
	administrator: a locked session runs it too, and a token needs scopes
	that name _area_ or are *\**, as for *elevate*. The command is found
	and held to the rules of *elevate*'s (no shell, the same limits), and
	its environment is that of a command of the console's, with
	*DUKOVO\_CONSOLE\_SESSION* and each _language_ that is a *LANG*,
	*LANGUAGE* or *LC\_\** setting. The console starts a person's programs no
	other way. A person whose password must be changed first runs none until
	it is (ACC-115), as over SSH without a terminal. At most 24 of these
	commands run at once, everyone's together: another is refused with
	*ADM-105:*. An AI client's token or pass is refused with *ADM-144:*.
	The audit log has a line when it starts and one when it ends.

*token* _token_ _address_, *token-start* _token_
	Check an API token, which has the form dkv_ACCOUNT_SECRET, with
	SECRET 64 hexadecimal digits, and start a worker for its owner as
	*start* does. A wrong token waits as a wrong password does. admind
	asks *token* for each request that brings one, so that a token that
	is removed or ends, or whose account may no longer sign in, stops at
	once, and *token-start* only when an action runs as the token's
	owner. The answer to *token* is *ok* _owner_ _name_ _scopes_ _until_.

*client* _credential_ _address_, *client-start* _credential_, *client-of* _owner_ _name_
	Check what an AI client shows (ADR 0690): a token, of the form
	dkc_OWNER_SECRET, for a client that connects over HTTPS, or a pass,
	dkp_OWNER_SECRET, for one that connects over SSH, with SECRET 64
	hexadecimal digits. The answer is *ok* _owner_ _name_ _way_ _scopes_
	_until_. The client must not have ended, and its owner must be an
	administrator who may sign in to the console. admind asks *client*
	for each message a client sends, so that a client that is removed
	or ends stops at once. A wrong token waits as a wrong password does,
	and counts towards blocking its address; a wrong pass does neither,
	since it comes from this machine, where a count would let any
	program hold a client's owner back. *client-start* starts a worker
	for the client's owner, as *token-start* does. *client-of* answers
	as *client* does for the client _name_ of _owner_, with nothing
	shown, which admind asks before it shows or runs what a client
	asked to change. Neither a token nor a pass runs a command:
	*elevate* and *run* refuse both, before they look anything up, in
	words that start with *ADM-144:*.

*client-read* _credential_ _action_ _arguments_
	Runs one of the console's reads as an administrator for an AI
	client, with the four descriptors that come with the request, and
	answers as *elevate* does. authd takes no command for a client. It
	starts _/system/commands/admind_ *--read* itself, with the areas
	the client was given whole, not their reading alone, the _action_
	and its _arguments_, and that program runs the action's command
	only when it is a read that a client is offered, in one of those
	areas (ADR 0691, *admind*(8)). _action_ is at most 64 letters,
	digits, *.* and *-*, and _arguments_ at most 16 KiB of JSON. A
	client that was given no area whole is refused, in words that start
	with *ADM-144:*. Each read is an audit line.

*terminal* _session_ *own*|*admin* _term_ *shell*|*container*|*devbox* _name_ [_language_...]
	Starts the shell of a pane of the console's Terminal (ADR 0517) on
	the terminal that comes with the request as its one descriptor,
	whose other side admind holds, as *sshd*(8) holds an SSH session's.
	*own* is the person's login shell, started as an SSH session's is,
	after their last sign-in and their notices, and recorded on that
	terminal from the browser's address (SIGN-IN RECORDS). *admin* is
	root's login shell, as *elevate -i* starts it, for an administrator
	whose session is unlocked; it is not recorded, as an elevated
	command is not. _term_ must be a terminal type the machine knows,
	and _language_ is the browser's language settings, as _NAME=value_.
	With *container* or *devbox* and a _name_ (ADR 1151), the pane runs
	*containers shell* _name_ or *devbox enter* _name_ in place of the
	login shell, which authd writes after it has checked the name; _name_
	is empty for *shell*. *own* runs it as an SSH session's command on a
	terminal is run, with no sign-in notices; *admin* runs *containers
	shell* as root, as *elevate* does, and no devbox. Every other rule of
	a pane holds.
	The session must be one that may do all that is a person's, and its
	account one that may still sign in. *admin.toml*(5)'s *[terminal]
	allowed* must let the account, which must have a shell, else the
	refusal starts with *ADM-132:*; and it may run at most four shells
	for each terminal *sessions-per-account* lets it keep (*ADM-130:*),
	so that admind shows the console's own ID. The answer is *ok*
	_process_, the shell's first process; authd does not hold the
	request, and the shell ends when admind closes the terminal or the
	shell exits. An administrator's shell also ends when its session
	locks, its unlock runs out or the session ends: authd looks every
	second while one runs, sends SIGHUP to its process group, and
	SIGKILL 5 seconds later to what is left of the group. The audit log
	has each shell's start and end, and why an administrator's ended.

*follow* _session_ *log* *own*|*all* _service_ _kernel_ _priority_ _grep_ _source_, *follow* _session_ *containers* *mine*|*machine* _name_ _stats_ _logs_ _lines_, *follow-end* _session_ _process_
	Follow the log for the console's Logs page (ADR 0518), or containers for
	its Containers page (ADR 1150). For the log, authd starts
	*log --output json --follow --lines 0* with the options it is given,
	on the two descriptors that come with the request, the write ends of
	the pipes admind reads the output and the errors from. authd checks
	the options as *log*(1) does and writes the command itself; admind
	sends no command, and nothing but *log* and *containers* is started
	this way. An empty
	field is an option not given, and _kernel_ is *kernel* or empty.
	*own* runs as the person, and shows the records of their own
	programs, as *log* does at their terminal (ADR 0252). *all* runs as
	root, as *elevate log* does, for an administrator whose session is
	unlocked, with an audit line for its start and for a refusal; authd
	ends it when the session locks, its unlock runs out or it ends, as an
	administrator's shell (*terminal*) ends. A follow of either kind ends
	with its session.
	For containers, authd writes *containers follow*
	with a name, *--stats*, *--logs* *--lines* and *--output json* from
	the fields, after it has checked them: a _name_ is one container's, and
	empty for every one; _stats_ is *stats* or empty, _logs_ *logs* or
	empty, and a log needs a name. *mine* runs as the person, with their
	resource domain, as *run* does; *machine* runs as root, as *elevate*
	does, under the rules of the whole log. authd keeps at most 32 follows
	at once (ADM-134). The answer is *ok* _process_, and authd does not
	hold the request. *follow-end* ends the follow _process_ of
	_session_, which admind no longer reads: SIGHUP, then SIGKILL 5
	seconds later; authd, which reaps it, signals it, so that the number
	is never another process's.

*steps*, *app-begin*, *app-confirm*, *app-remove*, *passkey-begin*, *passkey-add*, *passkey-remove*, *passkey-rename*, *codes*, *trusted-forget*, *token-add*, *token-remove*
	The person's own second steps and tokens (below). *app-begin*,
	*app-remove*, *passkey-begin*, *passkey-remove*, *codes* and
	*token-add* take the person's password as _proof_, or nothing, from
	the worker of their own console session while it is unlocked.
	*steps* lists them with none of their secrets.

*steps-of* _name_, *steps-reset* _name_, *token-remove-of* _name_ _token_
	Another person's second steps and tokens, as *user*(8) asks them
	(ADR 0562); only root may. *steps-of* answers as *steps* does.
	*steps-reset* removes the app, the passkeys, the recovery codes and
	the trusted browsers, keeps the tokens, tells the person at their
	next sign-in (see SESSIONS), and answers *ok* and how many of each
	went: the app (0 or 1), passkeys, recovery codes and trusted
	browsers. *token-remove-of* removes the token named _token_, or is
	refused with *ACC-104*. Each change is an audit line.

*clients*, *client-add* _proof_ _name_ _way_ _scopes_ _days_, *client-remove* _name_, *client-pass* _name_ _address_
	The person's own AI clients (below). *clients* lists them as JSON,
	with none of their secrets. *client-add* lets one in and takes the
	person's password as _proof_, or nothing, from the worker of their
	own console session while it is unlocked; _way_ is *ssh* or *https*.
	The answer has the token of a client that connects over HTTPS, this
	once, and nothing for one that connects over SSH. *client-remove*
	removes one, and forgets its passes. *client-pass* answers *ok*
	_pass_ _until_, a pass for the person's client _name_, which must
	connect over SSH and not have ended; _address_ is where the asker's
	SSH session says it came from, or empty, and is kept as where the
	client was last used from. It is the asker's word, and proves
	nothing. *client-add* and *client-pass* are refused for an account
	that is not an administrator's, or that may not sign in to the
	console.

*clients-all*, *client-remove-of* _owner_ _name_
	Every account's AI clients, as *clients* lists them, and the
	removal of another account's; only root may, which is an
	administrator inside *elevate*(8) (*admin mcp list --all* and
	*admin mcp remove --of*, *admin*(8)).

*end-session* _name_ _session_ *hang-up*|*kill*
	Sends SIGHUP, or SIGKILL, to each process of the session at the
	machine that process _session_ leads and that acts for the account
	_name_, for *user end* (ADR 0562); only root may. The session must be
	one that authd started for the account, at a terminal or over SSH,
	or it is refused with *ACC-104*: its processes are below authd, and
	the kernel lets a process signal only its own session's and those
	below it, so authd alone can end them. A hang-up tells the person at
	their next sign-in who ended the session. authd answers *ok* and how
	many processes the signal was sent to, and each is an audit line.

Each account's second steps and tokens are kept in one file,
_/system/state/authd/console/_*name*.toml, in a folder of mode 0700,
which only root reads and which no other service's view holds. authd
writes it anew beside the old and renames it, and an account that has
none has no file. It holds the app's secret (base32), each passkey's ID,
public key, name, count, and the name it was made for, recovery codes
as SHA-256 hashes, trusted browsers as SHA-256 hashes of their tokens
with their ends and descriptions, API tokens as SHA-256 hashes with their
scopes and ends, and the handle its passkeys carry. Removing the
account removes the file; renaming it moves the file and ends the
account's tokens.

An account has one authenticator app, 16 passkeys, 10 recovery codes,
16 trusted browsers and 32 tokens. An app is added with *app-begin*,
which makes the secret and keeps it for 10 minutes, and *app-confirm*,
which takes a code of it; the first second step an account adds also
makes the recovery codes. *codes* makes new ones, which end the old.
Removing the last step removes the codes. When the sign-in rules ask the
account for a second step, its last one is not removed. A token is made
with a name of 1 to 32 letters, digits and *-*, scopes, and 1 to 366 days,
and the answer shows it once.

Each account's AI clients are kept in a file of their own,
_/system/state/authd/clients/_*name*.toml, in a folder of mode 0700,
apart from the second steps so that an authd from before them still
reads those. It holds each client's name, how it connects, the SHA-256
of its token when it connects over HTTPS, its scopes, when it ends, when
it was made, and when and from where it was last used, which authd
notes at most once an hour. An account has 16 clients, each with a name
of 1 to 32 of *a* to *z*, *0* to *9* and *-* that is not *add*, *list*,
*remove* or *help*, at most 32 scopes, and 1 to 366 days. A client is
never changed: one that should reach more or less is removed and added
again, so that what it reaches is what its owner saw when adding it. One
that has ended is forgotten 30 days later. Removing the account removes
the file. Renaming it moves the file and ends the clients that connect
over HTTPS, whose tokens name the account.

A pass is in memory only. It lasts 12 hours, or until its client ends
when that is sooner, and authd gives one to the client's owner alone,
which it reads from the socket. A client has 8 passes that work at
once, a ninth ending the oldest, and authd keeps 256. So a client that
connects over SSH is as trusted as its owner's account on this machine:
any program that runs as the owner here can ask for its pass, which is
why a client is added with the owner's password.

A session, a sign-in under way, a challenge and an app being added are
in memory only: authd starting again ends them, and the workers, its
children, end with it. The sign-in rules are in
_/system/settings/admin.toml_, which authd reads at each request that
needs them. Each sign-in with how it was proved, each refusal, each wrong
proof, each unlock, end and command, each change to a second step or
a token, and each AI client let in or removed, each pass given, each wrong
token of a client's and each read run for one as an administrator is in
the audit log; no secret is.

# ELEVATE

*elevate*(8), and *sudo*(8), which is the same program, run a command as
an administrator through authd (ADR 0219). For an *elevate* request
authd:

- finds the asker's account by the user the connection gives, and
  refuses one that is not an administrator's, a member of the *admins*
  group, saying so in the audit log, before any password;
- finds the command in _/system/commands_ and _/applications/commands_
  only, or as given if it holds a */*, and refuses one not found;
- unless the asker's pane is unlocked, answers *ok password* to a
  request without a password, and checks the one that comes, waiting
  after a wrong one as for *check*;
- makes a process, its own child, acting for root as authd does, and
  gives it authd's root, which passes the owners and modes of files
  (the bypass right), the random source, the log, the platform
  capability that its service file's *admin.hardware* gives it, its
  network capabilities, and the three descriptors as its 0, 1 and 2:
  the admin set;
- runs *elevate --started* in it, which makes the first terminal among
  them its controlling terminal in a new session, goes to the
  directory and runs the command, with the environment *elevate*(8)
  describes;
- answers *ok* _process_, unlocks the pane for 15 minutes from then,
  and audits it.

A pane is the terminal of the asker's session, with that session and
when its leader started, as *radix-proc*(5) shows them: another session
on the same terminal is another pane, and a program with no terminal
has none, so it is asked each time. Unlocked panes are kept in memory
only, and forgotten when authd starts again.

Then authd reads the pipe: a line *signal* _number_ sends the command's
process group that signal, and *continue* sends it *SIGCONT*; the end
of the pipe, or of the connection, hangs the command up with *SIGHUP*,
as elevate is gone. When the command stops, authd writes *stopped*
_signal_ on the connection; when it ends, *ended* _status_, and closes
it. The audit lines:

```
authd: alice elevated on pts/0 (password typed): process 81 runs /system/commands/id, for process 77
authd: alice elevated on pts/0 (unlocked): process 84 runs /system/commands/user add bob, for process 77
authd: alice's elevated process 84 on pts/0 ended with status 0x0
authd: alice unlocked elevate on pts/0 for 15 minutes, for process 77
authd: bob, not an administrator, asked to elevate on pts/1: dmesg, for process 93
```

A command line shows as at most 256 characters, with *?* for each
control character. An elevated command runs in authd's resource domain
and ends when authd does.

# PROMPTS

*consoled*(8) asks *prompts* when it starts, so that the password for
elevate, in a pane on a console, is asked where no program draws or
reads (ADR 0251). An *elevate* or *unlock* request whose
_password-kind_ is *ask*, from a locked pane, is then not answered *ok
password*: authd keeps it, with its descriptors, and writes on
consoled's connection

```
ask 12 pts/0 alice /system/commands/user add bob
```

the prompt's number, the pane's terminal, whose password it is and the
command line, empty for *unlock*. consoled answers with a *prompted*
request: authd takes the password typed as the one the request came
with, waiting after a wrong one as ever, and elevate asks again; a
closed prompt is answered *no no password was typed*, and *elsewhere*,
for a terminal that is not a console's, *ok password*, so that elevate
asks itself. A prompt not answered in 5 minutes is given up. When its
elevate goes away first, authd writes *done* _number_, and consoled
takes the prompt off. While no program asks *prompts*, and when it
goes away, *ask* is answered as *none* is.

Where the person has a security key or card to elevate with (SECURITY KEYS
AND CARDS), the line *key* _number_ comes before the one that asks. consoled
and sessiond then offer the key beside the password, ask *key-proof*, and
answer *prompted* with the ticket as the password.

On the connection of *sessiond*(8), which asks *prompts* for the screen
sessions (ADR 1123), a password is asked with

```
screen-ask 14 412 alice elevate ? org.dukovo.disks /system/commands/disk repair
```

the prompt's number, the screen session, whose password it is, the file
name of the program that asks, that of the app it was started in (*?* for
none), the full ID of the app in whose run it is (*-* for none) and the
command line. authd knows that app from its own note of the runner
nearest above the program within the session, never from a name or an
environment.

Work as an administrator is asked for with

```
screen-plan 15 412 alice first ?Copy “hosts” into the system's settings?\t-hosts, 1 KB\t/from Downloads to /system/settings\t!This changes how Dukovo works for everyone here.
```

the prompt's number, the screen session, whose password it is, *first* or
*again* after a wrong one, and authd's words with a tab before each but the
first: the question after *?*, what it is about after *-*, the places after
*/* and what else it means after *!*. A locked drive's key is asked for with

```
screen-drive 16 412 alice first either keeps BACKUP\t465 GB, locked with BitLocker.
```

where the word after *first* or *again* is what opens it, *password*,
*recovery-key* or *either*, and *keeps* says that the person's keyring is open
to keep it, *-* that it is not. When either is closed, or not answered in 5
minutes, the program that asked is told that it was canceled.

A *choose* request is passed on the same way,

```
choose 13 pts/0 alice permission Notes (org.example.notes) asks to: use your documents folder, to read and change it
```

and answered with what consoled says the person chose: *once*,
*always* or *never*, *cancelled*, or *elsewhere*. Without consoled, or
after 5 minutes, it is answered *elsewhere* or *cancelled*.

# MANAGED ACCOUNTS

A managed account (ADR 1110) is a Standard account with one to eight
managers and rules, which authd keeps in _/system/state/authd/managed_;
*user*(8) says what they are. These requests read and change them:

No app and no AI client learns whether an account has managers: the rules
and the asks are told to root, to the system's own accounts (numbers 100
to 999, as *admind*(8), *sessiond*(8) and *notifyd*(8) are) and to a
manager who gives their password. Anyone else, the account's own person
too, has one refusal for each request, the same on every account.

*rules* _name_ [*password*|*ask* _password_]
	The account's rules, as JSON (*user rules --json*). Root, the
	system's own accounts and the account's managers may ask. A manager
	who is not root gives their password, or *ask* lets the console's
	prompt ask for it, unless their pane typed it in the last 15 minutes,
	as for *unlock*; the _password_ field is empty after *ask*. Answers
	*ok password* when one is needed.

*rules* _name_ *password*|*ask*|*none* _password_ _key_ _value_...
	Changes them: _key_ is *installs*, *ai-actions*, *connecting*,
	*sharing* (*allowed* or *never*), *places*, *hours*
	(windows with *;* between them, or empty for any time) or *more*
	(minutes). Root and the account's managers may, a manager with their
	password as above; the _password_ field is empty but after
	*password*.

*connecting* and *sharing* are never asked for. With *connecting* *never*,
authd makes no folder _/network_ for the person at their sign-in (FOLDERS OF
OTHER COMPUTERS), so a change counts from their next one. With *sharing*
*never*, authd takes no news of a folder that is new to somebody (FILE
SERVICES).

*ai-actions* _number_ _client_
	The *ai-actions* rule of the person _number_: *ok allowed*, *ok ask*
	or *ok never*. A person with managers and no such rule has *ask*; one
	with no managers, and a number of no account, has *allowed*. With the
	name of an AI client in _client_, which is empty otherwise, the answer
	where the rule is *ask* is *ok allowed* if the last ask of that
	person for that client was answered yes. Nothing else about their
	asks is told. Root and the system's own accounts may ask.

*ask-time* _minutes_
	Asks the managers of the account that asks for more time (ADR 1111).
	The answer is *ok sent* on every account, whether or not there was
	an ask to file; why one was not filed is in the log.

*ask-ai-actions* _number_ _client_
	Files an ask for a manager's yes to the AI client _client_ acting for
	the person _number_: *ok asked* _N_ where their rule is to ask, and
	otherwise *ok* and the rule's word. Root and the system's own
	accounts may ask.

*install-check* _number_ *first*|*update* _id_ _key_ _name_ _version_ _publisher_ _asks-for_
	Whether the person _number_ may install the bundle for themselves,
	which *bundled*(8) asks (ADR 1113): *ok allowed*, *ok asked* _N_
	after it filed an ask for their managers, or *no* _why_. Only root
	may.

*asks* [*password*|*ask* _password_]
	The asks, as JSON (*user asks --json*): every one for root and the
	system's own accounts, and those of the accounts they manage for a
	manager, with their password as for *rules*.

*answer* _id_ *yes*|*no* *password*|*ask*|*none* _password_
	Answers an ask: root, or a manager of the account that asked, with
	their password as for *rules*. Anyone else has one refusal, whether
	or not there is such an ask.

A managed person signs in where their rules allow and within their
hours, at a console, in the desktop, over SSH and to the shared folders:
authd checks it after the right password (ADR 1112). Their jobs run
within their hours only. While one has a session, authd sends a
notification ten and two minutes before their hours end, then freezes
their resource domain, so that their programs pause, and thaws it when
a manager gives more time or their next window starts. Each change of
rules, answer, pause and thaw is in the audit log.

*lifecycle* _name_
	The end date of _name_'s account, whether its password is to be
	changed at its next sign-in, and when it was last set, as *ok
	expires=*_DAY_ *change-password=yes* *password-changed=*_SECONDS_,
	with *-* for a date or time there is none of, and *no* for the mark
	when it is not set; _SECONDS_ are since 1970. Root asks this of any
	account, and a person of their own; anyone else is refused.

*password-policy* *off*

*password-policy* *least* _N_ *common* *yes*|*no* *name* *yes*|*no*
	Turns the password policy off, or on with the least length _N_
	(8 to 64) and whether it refuses the common passwords and the
	account's name (THE PASSWORD POLICY). Only root may. Each field of
	both, as of every request, ends in a NUL byte. The answer is *ok*
	and what the policy is now: *on:* and its words, or *off:*.

# ACCOUNTS THAT END

An account may have an end date, its last usable day (ADR 1115): it is
usable through that day, and ends at the midnight after it, in the
machine's time zone, which authd reads each time it checks, so a change
of the zone or of daylight time moves the end with the clock. Once it
has ended, nothing signs in to it, at a console, over SSH, to a share or
the web console, and a job of it does not run, as for a disabled account;
the right password is answered *no the account* _name_ *has ended: its
last day was* _DAY_ and what an administrator does (*ACC-114*), which
only someone who knows it learns. A disabled account that has ended is
answered as disabled.

When an account ends, authd ends what runs for it, as *disable* does,
and the web console's sessions of it, and writes it in the audit log.
It looks at the end dates of the people who are signed in only, when
the next is due, so nothing wakes while no one is. Ten minutes and two
minutes before the end, such a person gets a notification, *bob's
account ends at 00:00*, which tells them to save their work. In the last
7 days before it, a sign-in at a console or over SSH says *This account
ends after Wednesday 2027-06-30, at midnight.*

An account that has an end date does not count as the administrator
that must be left (*ACC-102*): *disable*, *remove*, taking the
administrator right away, and giving an end date to the last
administrator who is enabled and has none are refused, since Rescue and
recovery need one that does not end. *enable* does not clear an end
date: an account that has ended is enabled, and the answer says it is
still ended. The startup-trouble menu's *reset* clears the end date and
the mark below, with the password it sets.

An account may also be marked to change its password at its next
sign-in: a session with a terminal starts *login --session*
with *--change-password* (*login*(1)), which asks for a new one before
anything else runs. The web console asks for it after the password and
the second step, before the session starts (*console new-password*). A
session without a terminal, an SSH command run without one, SFTP and
forwarding, and a passkey alone at the web console, is refused after the
password or passkey is right, with *the password of* _name_ *must be
changed first* and what to do (*ACC-115*). Jobs, shares, the screen lock and
*elevate* in a running session do not ask. A *passwd* from the account
itself takes the mark away; root's does not. authd also records when each
password was set, for *lifecycle*.

authd keeps these in _/system/state/authd/lifecycle_, root's alone, a
line each of _NUMBER KEY VALUE_ as the managed accounts' file has:
*expires* _YYYY-MM-DD_, *change-password* *yes*, and *password-changed*
_SECONDS_. A line whose key it does not know is kept as it is, and one
whose value it cannot read is kept, said once in the log, and taken as
no fact. Numbers are never given again, so a rename keeps the lines and a
removal drops them.

# THE PASSWORD POLICY

Unless an administrator turned it on, authd forces nothing on a
password (ADR 0218). _/system/settings/password-policy_ holds it when it
is on (ADR 1116): *least* _N_, *common* *yes*|*no* and *name*
*yes*|*no*, one a line, mode 0644 so that *user policy* and *passwd*(1)
can tell a person before they send a password. Absent, it is off. With
it on, authd refuses a new password that has fewer than _N_ characters
(15 unless the file says another), that is in
_/system/resources/passwords/common_, which holds the passwords people
use most, lowercase, one a line, in byte order, or that holds the
account's name when that has 3 characters or more, with *ACC-116*. The
rules apply to *add*, to *passwd*, root's too, and to *reset*; not to the
owner's first password, as no policy can be set before the first account.
It asks for nothing else: no mix of kinds of characters, and no change
after a time (NIST SP 800-63B-4). A policy file authd cannot read refuses
every new password until it is mended or removed, but for *reset*, which
passes over it and says so in the log, as recovery waits on nothing. A
list of common passwords that is not there is said once in the log, and
the other rules hold. Each change of the policy is in the audit log.

# ACCOUNTS

An account's name is 1 to 32 lowercase letters, digits, *\_*, *-* and
*.*, starting with a letter or *\_*, as Debian's adduser takes them. It
gets the lowest number from 1000 that no user or group has and no
removed account had, a group of
its own of that name and number, the shell *nukesh*(1) and the home
_/users/_*name*, of mode 0700, with _documents_, _downloads_, _desktop_,
_development_, _music_, _pictures_, _videos_ and _applications_, of mode
0755, all the user's. What their apps keep is not in it (*radix-files*(7)).
An administrator's account is also in the *admins* group, number 10, which
authd makes if it is not there.

A system that was installed again over the homes it found does not know
the numbers of accounts removed before. When it makes an account whose
number has a folder in _/users/.app-data_, and no home of that number is
there, authd renames the folder _.before-NUMBER_ first, so that no one is
given what another person's apps kept. It says so in the log, and leaves
the folder for an administrator.

When it starts, authd makes the home of each account that has none,
such as one *ob image --user* made in an image before its first boot,
whose files are all root's. On a machine with no account, whose image
was made without *--user*, the first sign-in makes the owner's
(*login*(1)). It makes the folders while the home is
still root's, and gives the home to its user last, so that a user
already running cannot put a link where a folder is to go.

Each account made, disabled, enabled, removed, renamed or changed, each
group made, removed, renamed or given other members, each
password changed and each wrong password is a security event in the
audit log (*logd*(8)), with the process and user that asked. A name a request gave is shown as at most 64 characters,
with *?* for each control character, so that it cannot start a line of
its own:

```
authd: made the account alice (1000), an administrator's, for process 41 (user 0)
authd: a wrong password for alice, from process 52 (user 0); 1 in a row
```

# FILES

_/system/settings/passwd_
	The users.

_/system/settings/group_
	The groups.

_/system/state/authd/passwords_
	The passwords' hashes, a disabled account's with *!* in front.

_/system/state/authd/lifecycle_
	The accounts' end dates, the marks to change a password and when
	each password was set, root's alone (ACCOUNTS THAT END), and the
	mark of the guest's account (GUEST).

_/system/state/authd/security-keys/_*number*
	The security keys and cards of the account with that number: of each
	its number, label, kind, uses, public key, count and times, as JSON, mode
	0600 (SECURITY KEYS AND CARDS). Without the file the person has none.

_/system/state/authd/shared.json_
	The folders that people share with each other, root's alone (FILE
	SERVICES).

_/system/state/authd/guest-number_
	The user number the last guest session had (GUEST).

_/shared/everyone_
	The folder of everyone here, *For everyone* in Atlas (FILE SERVICES).

_/shared/.Trash-_*uid*
	What a person threw away of the shared files.

_/users/.wiping_
	The guest's last homes, and what the guest's apps kept, waiting for
	*authd --erase* to delete them, root's, mode 0700 (GUEST).

_/users/.app-data/.before-NUMBER_
	What apps kept for an account of a system that was here before
	(ACCOUNTS).

_/system/settings/password-policy_
	The password policy, when it is on (THE PASSWORD POLICY).

_/system/resources/settings/leases/_
	The pages of Settings that an administrator can unlock, and what each
	may change (AN ADMINISTRATOR'S WORK).

_/system/resources/passwords/common_
	The passwords people use most.

_/system/state/authd/retired_
	The numbers of removed accounts, which no account gets again: a
	line _number_:_name_:_date_ each.

_/system/state/authd/notices_
	What each person is told at their next sign-in: a line
	_name_<tab>_text_ each.

_/system/state/authd/managed_
	The managed accounts' managers and rules: a line _number_ _key_
	_value_ each; a line of a key authd does not read is kept.

_/system/state/authd/asks_
	The managed people's asks: a line *next* _N_, then a JSON line
	each.

_/system/state/authd/jobs_
	For each person whose jobs have a setting, a line _number_
	_chosen_ _bar_ _missed_ _first_: whether they keep their jobs
	running while signed out (*on*, *off* or *default*), whether an
	administrator barred it (*barred* or *allowed*), and how many did
	not run since they last signed in, the first at _first_, in seconds
	since 1970 (see JOBS). Only root reads it.

_/system/settings/jobs.toml_
	The system's default for jobs while their owner is signed out:
	*keep_running = true* or *false*. Without it, off.

_/system/settings/blocking.toml_
	When an address that guesses passwords is blocked, and the networks
	that never are (see BLOCKING).

_/system/state/authd/blocked_
	The blocks in force and those a day old at most: a line _address_
	_until_ _started_ _times_ _why_ each. Only root reads it.

_/system/state/help/_*id*_.log_
	A help session's transcript, mode 0600, root's (see HELP SESSIONS).

_/system/state/help/index_
	The transcripts kept, a line each. Only root reads it.

_/system/live/authd/help-waiting_
	Present while a help session waits for a helper with a code, so that
	*sshd*(8) offers passwords for *help*.

_/system/live/authd/help-only_
	Present while *sshd* runs for a help session alone, which
	*help-session start --open-ssh* started it for: it takes sign-ins as
	*help* and no other.

_/system/live/rescue/root_
	In Rescue, the link to the installed system's root, which authd reads
	its accounts through (see RESCUE).

_/system/state/authd/keyrings/_*number*
	Each person's keyring, sealed (see KEYRINGS).

_/system/state/authd/console/_*name*.toml
	Each account's second steps for the web console, and its API
	tokens (see WEB CONSOLE).

_/system/state/authd/clients/_*name*.toml
	Each account's AI clients for the web console (see WEB CONSOLE).

_/system/settings/admin.toml_
	The web console's sign-in rules, which authd reads (*admin.toml*(5)).

_/system/state/sign-ins_
	The sign-in records (see SIGN-IN RECORDS).

_/system/live/authd/boot_
	The time of the start of the computer that runs, as authd recorded
	it in the sign-in records.

_/system/live/authd/socket_
	The socket authd answers at.

_/system/live/authd/files/_*uid*
	The folder of a person's file service (FILE SERVICES), root's: the
	sockets *files* and *find*, theirs, mode 0600, and *docd*, the number
	of its process. The sockets *network* and *phones* are those of the
	servers of _/network_ and _/phones_, theirs too. *shared.json* says
	what they share and what is shared with them, for them alone to read.

_/system/state/files/_*uid*
	What the person's file services can make again, theirs, mode 0700.

_/system/live/disk/drives.json_
	The drives that *volumed*(8) lists, which authd reads (DRIVES).

_/system/live/authd/tmp/_*number*
	Each person's own _/tmp_, which only root lists.

_/system/live/authd/run/_*uid*
	Each person's runtime folder, theirs, mode 0700, which
	*XDG_RUNTIME_DIR* names (SCREEN SESSIONS).

_/system/live/authd/screens/_*N*
	A screen session's folder, root's, mode 0755, with its sockets,
	mode 0600: *wayland-0* and *actions-0*, the person's, and
	*wayland-0.apps*, root's.

_/system/live/authd/runs/_*process*
	The account, screen session and ID of the app that a runner authd
	started is of (APPS), in a folder of root's, mode 0700.

_/system/state/actionsd/_*uid*
	What the service of AI clients keeps of each person, theirs, mode
	0700, in a folder of root's with the same mode, which no program of
	the person's walks into. authd makes it when the service first
	starts, and opens it for the service with the person's rights, not
	root's (*screen-ai-service*).

_/users/_*name*
	Each account's home.

# EXIT STATUS

As a service, authd does not exit but when it is stopped, with 0; it
exits with 1 if it cannot start.

# SEE ALSO

*login*(1), *sshd*(8), *help-session*(1), *dukovo-rescue*(8), *elevate*(8), *sudo*(8), *user*(8), *group*(8), *passwd*(1), *keyring*(1), *id*(1), *last*(1),
*lastlog*(8), *phone-files*(8), *remote-files*(8), *consoled*(8), *admind*(8), *admin.toml*(5), *dukovo-admin*(7), *service*(8),
*timerd*(8), *crontab*(1), *service.toml*(5), *blocking.toml*(5), *firewall*(8), *spark*(8),
*logd*(8), *radix-names*(2), *radix-firewall*(2), *radix-posix*(7), *systools*(1)
