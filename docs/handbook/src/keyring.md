<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Passwords and keys

Each person has a keyring, which keeps their secrets: passwords, SSH
keys, one-time codes, tokens for git and other services, Kerberos tickets
and Wi-Fi passwords.
authd keeps it in a file sealed under a key made from the person's
password, so the file holds no secret, and no entry's name, in the
clear. The full references are keyring(1), git-credential-keyring(1),
ssh-askpass-keyring(1), ssh-agent-keyring(1) and authd(8).

## Opening and closing

The keyring opens when you sign in with your password, at the console or
over SSH, and is made then if you have none. It stays open while you are
signed in and closes when your last session ends. A session over SSH that
started with a key, and so without your password, opens it with
`keyring unlock`. `keyring lock` closes it until then.

An account with no password has no keyring, since nothing could lock it.

## Keeping a secret

```
$ keyring set example-api
Secret for example-api:
$ keyring get example-api
$ keyring list
example-api
$ keyring remove example-api
```

`keyring set` asks for the secret unseen at a terminal, or reads the
whole of its standard input, without the last newline, so a script can
pipe one in. `keyring get` writes the secret alone, with a newline only
at a terminal.

## Passwords, notes and codes

An entry may say what it is, so that it can be found again:

```
$ keyring add password forge --site example.org --user alice
Secret for forge:
$ keyring show forge
$ keyring list --kind password
```

`keyring show` writes the secret only with `--secret`. A password that
changes keeps its last ten, which `keyring history forge` lists.

For a site that asks for a code at sign-in, keep the `otpauth://totp/`
address it offers with its QR code, then ask for the code of the moment:

```
$ keyring add one-time-code forge-code
$ keyring code forge-code
492039
```

pip and twine can take their passwords from the keyring, through the
`keyring` command's `get`, `set` and `del` with a service and a user:

```
$ pip config set global.keyring-provider subprocess
$ keyring set https://pypi.example.org/simple alice
```

## git

git keeps its tokens for https in the keyring: the system's gitconfig
names `git-credential-keyring` as git's helper. The first push or fetch
that needs a token asks for it, and once the server takes it, git never
asks again, after a restart too, until the server refuses it. Each token
is an entry named `git https://USER@HOST`. A `~/.gitconfig` of your own
may name another helper, or none.

## SSH keys

Make a key in the keyring, and give its public line to the server or the
site:

```
$ keyring ssh new work
ssh-ed25519 AAAA... work
```

Every session has an SSH agent, which `SSH_AUTH_SOCK` names, and it
offers the keys of your keyring while the keyring is open. `ssh`, `scp`
and git just work, and the private key is never in a file. A key you
have already is moved in with `keyring ssh add ~/.ssh/id_ed25519`, which
asks for its passphrase and says how to remove the file.

`ssh-add` works too: it holds a key in the agent's memory, with `-t` for
a time, `-d` and `-D` to take keys away, and `-x` to lock the agent. A
key of the keyring that `ssh-add -d` names is offered no more until the
agent ends; the keyring keeps it. The agent does not ask you to confirm
each use, so `ssh-add -c` is refused.

To sign git's commits with a key of the keyring, name its public line:

```
$ git config --global gpg.format ssh
$ git config --global user.signingkey "key::$(keyring ssh public work)"
$ git commit -S -m "signed"
```

git runs `ssh-keygen -Y sign`, which asks the agent; nothing more is
needed.

The agent offers the keys of a smart card as well: see [Security keys and
smart cards](security-keys.md#ssh-with-a-smart-card).

When you sign in to another computer with `ssh -A`, programs there can
use your keys while you are connected, and so can that computer's
administrator: forward your agent only to computers you trust. Dukovo's
own sshd takes `ssh -A` unless `AllowAgentForwarding no` says otherwise.

A key that stays in a file is opened through `ssh-askpass-keyring`, which
your session names in `SSH_ASKPASS`. When `ssh-add` asks for its
passphrase the first time, what you type is kept as the entry
`ssh PATH`, once it opens the key. From then on nothing asks:

```
$ ssh-add ~/.ssh/id_ed25519
Enter passphrase for /users/alice/.ssh/id_ed25519:
Identity added: /users/alice/.ssh/id_ed25519 (alice)
```

A passphrase changed with `ssh-keygen -p` is asked for again the next
time, and the new one is kept in place of the old. Other questions, such
as a server's password or whether to trust a host's key, are asked at
the terminal, and are not kept.

## Kerberos

`kinit` keeps your Kerberos tickets in the keyring, each as the entry
`krb5 CLIENT SERVER`, and `kdestroy` removes them. The chapter
[Kerberos](kerberos.md) says more.

## Apps

An app in its sandbox reaches its own entries alone. The name it gives,
such as `token`, is the entry `app ID token` of your keyring, so
`keyring list` shows an app's entries with its ID, and `keyring remove`
forgets one. The app lists only its own, and cannot read what git, ssh
or another app keeps. An app that needs more asks for `keyring.shared`,
which the console's bottom line asks you about with a warning:

```
 [warning] Tokens (org.example.tokens) asks to: use every secret in your keyring: your tokens and passphrases, and other apps'      O: once    A: always    D: don't allow
```

Given, the app reaches every entry by its own name, as your own
programs do; `bundle revoke ID keyring.shared` takes it back. Programs
outside a sandbox, and an app's commands that run with your access,
reach every entry, as on Linux.

## Your password

`passwd` seals the keyring under your new password, and every entry
stays. When an administrator sets your password without the old one, the
keyring is kept only if it is open at that moment, as while you are
signed in; otherwise it is emptied, and `passwd` says so. No one else
holds the keyring's key, so a forgotten password loses the keyring.
There is no way back in, by design.

## Troubleshooting

- **"your keyring is locked"**: the session started without your
  password, or `keyring lock` closed it. `keyring unlock` opens it.
- **git asks for a token every time**: `git config --show-origin
  credential.helper` shows which helper git uses; one of your own in
  `~/.gitconfig` comes before the system's. `GIT_TRACE=1 git push` shows
  git running the helper, and `keyring list` the tokens it kept.
- **ssh offers no key of the keyring**: `ssh-add -l` lists what the
  agent offers. A locked keyring offers none: `keyring unlock`, and
  authd's log says `the SSH agent of alice got no keys`.
- **ssh-add asks for a passphrase every time**: `echo
  $SSH_ASKPASS_REQUIRE` should say `force`; a shell profile may unset
  it. `keyring list` should show `ssh` and the key's path. A key that is
  not an OpenSSH key has its passphrase asked for and not kept.
- **To stop keeping a passphrase or token**: `keyring remove` with the
  entry's name, as `keyring list` shows it.
- **An app does not find its secrets**: it reaches its keyring only
  while `bundle` runs it; `keyring list` outside shows its entries as
  `app ID NAME`. `bundle info ID` shows whether you gave it
  `keyring.shared`.
- **The keyring did not open at a sign-in**: authd's log says why.
  `elevate log -s authd` shows lines such as
  `authd: keyring of alice: open` and `authd: keyring of alice: closed`.
