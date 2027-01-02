dukovo-pkcs11(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-pkcs11 - use the keys of a smart card from programs that take PKCS #11

# DESCRIPTION

A program that supports PKCS #11 can sign and decrypt with a PIV smart card,
or with a security key that has PIV keys. Give it this module:

_/system/libraries/pkcs11/dukovo-cards.so_

The private keys never leave the card. The module asks *keysd*(8), which
works only for the person at the computer and for root. From a session over
SSH the module shows the reader, and no keys.

An OpenSSH that is built with PKCS #11 takes the module with

```
ssh -I /system/libraries/pkcs11/dukovo-cards.so user@host
```

or with this line in its *ssh_config*(5):

```
PKCS11Provider /system/libraries/pkcs11/dukovo-cards.so
```

The *ssh* of this system is built without PKCS #11. Its agent offers the
card's keys itself, so it needs no module.

A program that runs as a Linux program cannot load the module.

# THE PIN

The program asks for the card's PIN. A card stops taking its PIN after a few
wrong ones, so check it before you try again.

*security-key unlock* lets programs use the card without asking for the PIN,
until you run *security-key lock* or take the card out. A program that gave
the PIN itself locks the card again when it is done with it.

The signature key, in slot 9c, wants the PIN again before each signature.
Some programs cannot ask twice. *ssh-agent*(1) of OpenSSH is one: use another
slot with it.

# WHAT IS IN THE MODULE

The module follows PKCS #11 2.40. Each card reader is a slot. Each key of the
card is a certificate, if the card has one, a public key and a private key.
_CKA_ID_ is the PIV slot, such as 9a, and the label is "PIV slot 9a".
Private keys are listed after login.

The mechanisms are CKM_RSA_PKCS, CKM_SHA256_RSA_PKCS, CKM_RSA_PKCS_PSS,
CKM_ECDSA, CKM_ECDSA_SHA256, CKM_EDDSA and CKM_ECDH1_DERIVE, for RSA 2048 to
4096, P-256, P-384 and Ed25519. The module cannot change anything on the
card: it makes no keys and stores no certificates. Use *security-key pin*
to change the PIN.

# WHEN IT DOES NOT WORK

No card is listed: put the card in, and run *security-key* to see whether the
system reads it.

The keys are not listed: sit at the computer, or run the program as root.

_CKR_PIN_LOCKED_: the card takes its PIN no more. Unblock it with the tool
and the PUK that came with it.

# SEE ALSO

*security-key*(1), *keysd*(8), *ssh_config*(5)
