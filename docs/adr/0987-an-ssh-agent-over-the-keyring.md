<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0987. An SSH agent over the keyring

- Status: Accepted
- Date: 2027-01-01

## Context

OpenSSH's agent (ADR 0289) is started by hand in each session and holds
keys read from files. A key in the keyring (ADR 0986) should serve ssh,
scp and git in every session without a file or a command.

## Decision

- `ssh-agent-keyring` speaks draft-ietf-sshm-ssh-agent. It offers the
  keyring's `ssh-key` entries, asking authd at each list and signature,
  and holds what `ssh-add` gives it in memory. Its messages are read by
  its own code; the keys and signatures are RustCrypto's ssh-key, and RSA
  signs with RustCrypto's rsa.
- The OpenSSH port, which is built without OpenSSL (ADR 0289), gains a
  patch that lets its clients carry RSA and ECDSA keys of an agent's.
  Before, they left such a key out of the list without a word. A client
  only passes the public key on and has the agent sign, which takes no
  cryptography: the alternative was OpenSSL in every image for the two
  kinds of key that most smart cards hold (ADR 0989). What computes with
  such a key stays refused: private keys from files, making keys,
  checking signatures, and so the host keys of a server that has no
  Ed25519 key.
- authd makes its socket, in a folder of root's so that no program of the
  person's takes its place, and starts it as the person at the first
  connection: nothing runs while nobody uses it. It ends with the
  person's last session, after 10 minutes with nothing to hold, or when
  its socket is replaced.
- It serves only processes of its own user that authd allows, which are
  not those of a help screen. A sandboxed app does not see the socket.
- sshd carries agent forwarding (`auth-agent-req@openssh.com`) through
  the connection's forwarder (ADR 0349), which listens in the person's
  runtime folder. `AllowAgentForwarding` is yes by default, as OpenSSH's.
- Not offered: asking at each use of a key, smart cards, the destination
  constraints of `session-bind@openssh.com`, and OpenPGP.

## Consequences

An open keyring means that any program of the person's can sign with its
keys, as with an agent that holds them. `keyring lock` takes them away.
OpenSSH's ssh-agent(1) stays for who wants it.
