<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1478. An app talks to servers through the web client, whose limits nothing turns off

- Status: Accepted
- Date: 2027-01-01

## Context

An app that shows what is on a server needs more than a library for HTTP.
Every one of them has to hold a server to a size and a time, keep a token out
of files, logs and other servers, show something without a network, leave a
busy server alone, and be tested without the internet. Written anew in each
app, some of that is missing in most, and what is missing is seen only when a
server misbehaves or a token is found where it should not be.

What the system gives: an app with `network.outbound` gets sockets of its own.
The authorities that the computer trusts are a file
([ADR 0192](0192-tls-is-rustls-on-ring-and-mozillas-roots-are-a-file-of-the-systems.md)).
There is no setting for a proxy, and an app of a bundle starts with a clean
environment, so it has none. Whether the connection costs money is a line that
netd(8) writes, which DukUI reads. No app of the image talks to a server of
the web itself, and none of them should carry what that takes.

## Decision

- **It is a crate of its own, `web-client`**, that an app names in its
  `Cargo.toml`. DukUI does not know it, so no app that stays at home carries
  TLS or HTTP. It stands on DukUI for what the two share: `Secret`, `Url`,
  texts in the person's language, and who may have something sent.
- **The system decides, and the app cannot change:**
  - TLS is rustls on ring, by the computer's authorities. There is no call
    that trusts a certificate.
  - Nothing goes in the clear but to this computer and to hosts that the app
    names one by one.
  - Before a request, and before it goes on to another server, DukUI is asked
    whether whoever began the command may have something sent there. Outside a
    task nobody can say, so nothing is sent.
  - At most 10 redirects, none from https to http. Of the headers, only those
    on a short list that says nothing of who asks go on to another server, and
    no body does. What was left behind stays away once a request left its
    server, also on the way back. The next page that a server names counts as a
    redirect.
  - At most 64 KB and 100 lines of headers; an answer is unpacked piece by
    piece and stops at its limit.
  - Reading, and what the app says may be repeated, is repeated at most four
    times, with waits that grow and have chance in them. Nothing is sent to a
    server before the time it named. Connections from before a sleep of the
    computer are not used again.
  - A token is in no error, log, `Debug` form, address or file. A kept answer
    is named by a digest of the account, the address and the headers that are no
    secret, and holds no `Set-Cookie`. With a secret, in a header or in the
    address, and no account it is not kept, nor is one that repeats the secret.
- **The app decides** how large an answer may be (32 MB unless it says
  otherwise), how long a server may be quiet, whether and where answers are
  kept, whose they are, how old one may be to be given without asking, and
  what of this it tells the person. Each answer says how fresh it is.
- **Signing in is with a code** (RFC 8628). The app shows a code, the person
  enters it in their own browser, and the app never sees a password. DukUI
  has the sheet (`code_sheet`), which opens the page only when the person
  presses its button. Tokens come as `Secret`; where they are stored is the
  app's, through a function that is called before new ones are used.
- **Tests use recorded answers.** A file says what is asked and what comes. A
  request that is not in it fails the test, even if the app takes the error for
  one of the server's. A recorder makes such files for a public repository. It
  writes only headers that are on a list, looks for what the requests were
  signed with in every form a server may repeat it in, hides the values of
  fields that are named like secrets and the names of accounts that it is told
  or finds, and writes no file where it cannot tell.

### The crates it stands on

All are from crates.io, are kept up, and were in the tree's lock file before.

- **reqwest** with **hyper** and **h2**: HTTP/1.1 and HTTP/2, one pool of
  connections, proxies. It is what most Rust programs use, and hyper alone
  would leave the pool and the proxies to us. Its redirects, retries, cookies
  and unpacking are off: the limits above are about exactly these, and its own
  have no place to ask DukUI.
- **rustls** on **ring**, with **rustls-platform-verifier**: the system's TLS,
  and the computer's authorities as each system keeps them.
- **flate2** in Rust alone: unpacks gzip a piece at a time, which is what makes
  the limit hold. Brotli and zstd would be two more crates that read bytes of
  strangers, and every server speaks gzip.
- **httpdate**, **base64**, **sha2**, **getrandom**, **url**, **serde_json**:
  one small thing each. **toml** is there with the feature `testing` only.

Links to further pages, limits of servers and RFC 8628 are a page of code each
and are written here.

## Consequences

- An app shows an error as it is: each has a sentence in the person's language
  that names the server and not the address.
- An app cannot reach a server with a certificate of its own making unless the
  person adds the authority to the computer.
- The bundle of an app that uses it carries a TLS and an HTTP of its own, which
  an update of the app brings up to date and one of the system does not.
- A server that only takes sign-ins with a page that leads back to the app is
  not served by this; that is `cx.authenticate`'s.
- The SDK hands it out beside DukUI, by its version and not from crates.io, so
  an app outside the tree has it too. DukUI's promise that calls stay does not
  cover it: such an app may have to follow it from one SDK to the next.
- Its words are in English in an app of another language, unless the app has the
  same messages in its own files.

## Alternatives

- **In DukUI, behind a feature.** Features add up across a build, so one app's
  wish would be in the binary of its neighbors in the workspace, and DukUI's
  promise of stable calls would cover a fast-moving field.
- **A service of the system that fetches for apps.** One pool and one place for
  the rules, but each app's tokens would pass through a program that talks to
  every server of everyone.
- **ureq or curl.** Both block a thread for each request. DukUI's tasks wait on
  tokio, and a list of a hundred pictures is a hundred requests.
