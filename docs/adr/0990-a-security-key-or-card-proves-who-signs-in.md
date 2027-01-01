<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0990. A security key or card proves who signs in

- Status: Accepted
- Date: 2027-01-01

## Context

A password can be seen, guessed and used again elsewhere. A security key
(FIDO2) or a smart card (PIV) holds a key that never leaves it, and its PIN is
worth nothing without it. On Linux pam_u2f and pam_pkcs11 bring them to
sign-ins; by default pam_u2f asks for a touch alone, so whoever holds the key
is in, and any program of the person's may have it blink.

What a key or a card says comes from a stranger (ADR 0988). The screens and
consoles that ask are other programs than authd(8), which decides who signs
in, and programs of the person's own are not to be trusted with the yes.

## Decision

- **authd decides, and takes nobody's word.** It makes each challenge, and
  checks the signature itself with the public key it kept when the key was
  added. `keysd`, the card and the key only carry it. What is signed holds 32
  random bytes, the purpose and the account, so an answer is good for one
  question, one purpose and one person.
- **A key is always two things**: itself, and its PIN or its own fingerprint
  reader. The signature has to say that the key checked its person. A key with
  neither is not added.
- **A right proof is a ticket**: 32 random bytes, good once, for a minute, for
  that account, that purpose and the user who asked. It goes where the password
  goes, so the requests that open sessions and elevate stay one each. One tried
  for anything else is spent. The system's own prompts hand theirs to the
  program they ask for.
- **A ticket is never the password.** Changing the password, adding a key and
  opening the keyring ask for the password itself, and so do SSH and the web
  console. Somebody who has a key and its PIN
  cannot use them to change how the person signs in.
- **The password always works.** A lost key locks nobody out, and there are no
  recovery codes to keep.
- **Only at the computer.** authd finds out where the asker is: the window
  server's screens, a program of a session at the screen or on a console, and
  root's that no session from far away started. A key must not blink for
  somebody far away. A person's own program may ask only where no prompt of the
  system's would, so that none gets a touch that was meant for something else.
- **authd keeps one file for each person who has a key**, root's alone, with
  public keys and no secret. Without the file a person has none.
- **Who has a key shows where people show.** The sign-in with tiles offers the
  key on the panel of a person who has one. Where a name is typed, every name
  is offered it once anyone here has one, and a name without a key is asked for
  one that does not exist.
- **Wrong tries are wrong passwords.** A wrong PIN, a wrong signature and a
  count that did not grow lengthen the same wait.
- **SSH takes the keys that a security key holds for OpenSSH**, `sk-ssh-ed25519`
  and `sk-ecdsa-sha2-nistp256`, when the signature says that somebody touched the
  key. The key is plugged in at the other computer, so this is another thing
  than the above, and stays in `authorized_keys`.

## Alternatives

- **A touch alone, as pam_u2f does by default.** Whoever finds the key in the
  computer is in.
- **A key in addition to the password.** Three things to have at hand, and a
  lost key locks the person out. The password would be typed as often as
  before.
- **The key's yes passed on by the prompts.** consoled and sessiond would
  decide, and a fault in either would sign anyone in.
- **A key that opens the keyring.** The keyring is sealed with the password. A
  key could hold a secret for it, and each key and each card would need its own
  sealed copy. It can come later without changing any of this.

## Consequences

- After a sign-in with a key the keyring is locked, and the session says once
  how to open it.
- An account whose password is empty is not made safer by a key.
- A key is added with the password at the computer, so nobody adds one over SSH
  or from the web console.
- authd waits for a key while it goes on answering others; 4 keys are asked at
  once at the most, one for each person.
