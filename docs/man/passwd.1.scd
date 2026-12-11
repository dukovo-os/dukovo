passwd(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

passwd - change a password

# SYNOPSIS

*passwd* [_name_]

# DESCRIPTION

*passwd* changes your password, or as root, the password of the account
_name_, through *authd*(8) (ADR 0218).

It asks for the password you have, then the new one twice, unseen, at
the terminal. Root is not asked for the one the account has. With no
terminal, as in a script, each is a line of the standard input, the new
one asked once. No rules are forced on a password unless an
administrator turned the password policy on: an empty one, or one
shorter than 8 characters, or one of the passwords people use most, gets
a warning, and at a terminal the question whether to keep it.

With the password policy on (*user policy*, *user*(8); ADR 1116), a new
password that has fewer characters than the policy's least length (15
unless it says another), that is one of the passwords people use most, or
that holds the account's name, is refused with *ACC-116*, and nothing
changes. The policy is read before the new password is sent, so that the
refusal comes at once; *authd*(8) decides. It asks for nothing else, and
a password is never asked to change after a time (NIST SP 800-63B-4).
Changing your own password takes away the mark that had you change it at
this sign-in (*user set --change-password*); root's *passwd* does not.

A name that no account has is refused with *ACC-101*.

A wrong current password is answered only after a wait, which grows
with each wrong one in a row (*authd*(8)). Only you and root, which an
administrator is inside *elevate*(8), change your password.

Your keyring (*keyring*(1)) is sealed under the new password, and its
entries stay. Root sets a password without the old one, so the keyring
then opens only if it is open, as while its person is signed in;
otherwise it is emptied, and *passwd* says so. An empty password
empties it too: nothing could lock it.

# EXAMPLES

```
$ passwd
Changing the password of alice.
Current password:
New password:
The same again:
The password of alice is changed.
```

# EXIT STATUS

0 when the password was changed; 1 when it was not, saying why.

# SEE ALSO

*user*(8), *login*(1), *keyring*(1), *authd*(8), *systools*(1)
