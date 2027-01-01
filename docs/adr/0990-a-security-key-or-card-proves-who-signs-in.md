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

### Encrypted disks

- **systemd's token, field for field** (`systemd-fido2`), so that either
  system opens what the other enrolled. The key derives a secret from the
  token's 32-byte salt (CTAP2's `hmac-secret`), which goes to the key as it
  is, unhashed, and the secret's base64 is the keyslot's passphrase. Dukovo
  adds one field, the day a key was added, which systemd passes over.
- **Always two factors.** A key has two secrets for each credential: one
  for when it checked the person, by its PIN or its reader, and one for when
  it did not. Dukovo only ever uses the first. So a token that Linux made
  without a PIN is listed, kept and not used.
- **One credential and one salt for all disks of the system**, so that one
  PIN and one touch open a mirror. A second key gets a credential of its own
  and the same salt: the secrets still differ, and one question to keysd
  serves whichever key is plugged in.
- **Nothing is written before the secret came twice the same.** That costs
  three touches, each said before. A secret that is all one byte is refused.
- **The passphrase and the recovery key always work too**, and adding or
  losing a key changes neither.
- **The start asks the key itself.** keysd is on the locked disk, so
  `unlock-root` opens the keys' files, in one more of its places that answer
  (ADR 0978). It asks each key, without a touch, which credential it knows,
  and looks again when the kernel says that its devices changed.
- **The PIN takes the passphrase's place on the screen, and nothing typed for
  one goes to the other.** A key has eight tries, so what was typed as a
  passphrase must not become a wrong PIN. What is typed when a key is found
  stays until it is sent.
- **The last try is never spent before the person was told that it is the
  last**, also when the other tries went on another computer: the key is asked
  for its count before each PIN.
- **The TPM comes first.** A disk that opens by itself needs no key; whoever
  wants the key each time turns the TPM off.
- **Not offered yet**: a key at rescue and at `unlock` on the trusted
  prompt, which take the passphrase or the recovery key, and a key together
  with the TPM for one secret (`deferred.md`).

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
- Whoever has an encrypted disk sees that it opens with a security key, and
  the credential's ID, which says nothing of whose it is. Who watched the PIN
  still needs the key, and who took the key still needs the PIN. Startup files
  grow by the code that speaks to a key.
