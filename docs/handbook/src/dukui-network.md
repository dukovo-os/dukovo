<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Apps and servers

An app that shows what is on a server takes the crate `web-client`. It holds
each server to a size and a time, keeps answers for when there is no network,
signs in with a code, and has recorded answers for your tests. DukUI itself
has no HTTP, so an app that stays at home carries none
([ADR 1478](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/1478-an-app-talks-to-servers-through-the-web-client.md)).

The SDK hands it out beside DukUI, so an app names both in the same way, by the
SDK's version, which the line for `dukui` in your `Cargo.toml` has. The apps of
Dukovo's own tree name it by its path, `userspace/programs/web-client`.

```toml
[dependencies]
web-client = "1.0.0-alpha.2"

[dev-dependencies]
web-client = { version = "1.0.0-alpha.2", features = ["testing"] }
```

Write these lines by hand. `cargo add` would look on crates.io, and what it may
find there under this name is somebody else's.

The manifest asks for `network.outbound`, and each command that leads to a
request names it in its `uses`. The client asks DukUI before it sends
anything, so you call nothing for that.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:client}}
```

## A request

Run it in a [task](dukui-subscriptions.md) (`cx.spawn`), and take what it
gives as a command:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:fetch}}
```

A `Problem` is why there is no answer. Its `reason()` is a sentence for the
person, so show it as it is: "recipes.example.org takes too
long to answer." No problem holds a token or the address.

`.json(&value)`, `.form(..)` and `.body(..)` are what a request sends.
`.stream()` gives the answer piece by piece as it comes, and
`.download(&path, progress)` writes it to a file, which has the whole of it or
is as it was. A download that broke off goes on where it stopped, also after
the app was started again.

## Pages

`.pages(most)` follows the links to the next page that a server sends, up to
as many pages as you say. `has_more()` is true when the server had more.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:pages}}
```

## Without a network

With a `Store`, an answer that the server can be asked about again (one with an
`ETag` or a `Last-Modified`) is kept in the folder you give. The next request
asks whether it still holds. When the server cannot be reached, the kept
answer comes, and `freshness()` says so and since when: tell the person.
`.not_older_than(age)` takes a kept answer without asking.

Say whose answer it is with `.account(name)`. Without it, an answer to a
request with a token is not kept. `Store::forget(account)` removes what is kept
when the person signs out.

## What is held to a limit

| Limit | Unless you say otherwise |
| --- | --- |
| Time to connect | 10 seconds |
| Time without a byte | 20 seconds |
| Size of an answer, unpacked | 32 MB; `.at_most(bytes)` for one request |
| Redirects | 10, never from https to http |
| Headers of an answer | 64 KB and 100 lines |
| Repeats | 4, with waits that grow, of what may be repeated |

The last three stay as they are, and no time is longer than ten minutes, which is
also how long a whole answer may take with `.send()`. A `GET`, `PUT` or `DELETE` is repeated when the
server cannot be reached or has trouble; any other request only with
`.repeatable()`. A server that says when to come back is not asked before.
Two requests for the same at once are one.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:limits}}
```

## Tokens

A token is a `Secret`. Give it with `.bearer(&token)`, `.basic(name, &password)`
or `.secret_header(name, &token)`. It goes to that server alone: if the server
sends the request on to another one, the token stays behind, and so does each
header that you added, whatever it is called. Nothing goes out
without https, but for this computer and for hosts that you name with
`in_the_clear_to`.

## Signing in with a code

The server gives a short code, the person enters it in their own browser, and
the app never sees a password. Ask the server's people for the two addresses
and for the name of your app.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:sign_in}}
```

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:run}}
```

`code_sheet` shows the code in large letters. The person copies it or reads it,
opens the page with a button, and sees how long the code is good for. The page
never opens by itself. The manifest asks for `link.open` for that button.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:sheet}}
```

`SignedIn::token()` gives a token that is good now, and gets a new one shortly
before it ends, once for all who ask. The function you give it writes the new
tokens to the person's [keyring](../../developer/guides/data.md#secrets);
`Tokens::to_secret` and `from_secret` make one entry of them.
`SignInProblem::Over` means that the person has to sign in again. A server that
gives tokens by hand has `Tokens::given(token)`.

## Tests

`Recorded` stands in for the server. It comes with the crate's feature
`testing`, which belongs in `[dev-dependencies]` only. Waits are over at once,
and everything else is as with a real server.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:test}}
```

A request without an answer fails the test, and the test says which it was. An
`Exchange` can also be `.slow(time)`, `.breaking_off_after(bytes)` or
`.without_network()`, or have `.status(429)`.

`Recorded::read(path)` reads the exchanges from a file, which a `Recorder`
makes from the real server:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/servers.rs:record}}
```

It leaves out tokens, cookies, passwords, addresses for mail and the names of
accounts, and words that look drawn by chance. What the requests were signed
with is found in base64 and in addresses too. Names that stand in no field, such
as that of an organization in a sentence, are yours to `.hide(name)`. An answer
in which it could not tell a secret from the rest, such as a page of HTML with
a password field, is refused, and nothing is written. Read the file before you
commit it.

## Troubleshooting

- "This computer has no network." in an app that has one: the manifest does not
  ask for `network.outbound`, or the person took it back in Settings.
- "… could not prove who it is": the server's certificate is out of date, for
  another name, or from an authority that this computer does not trust. There
  is no way to go on regardless. For a server of a company's own, the
  administrator adds its authority to the computer.
- An answer is never kept: it has no `ETag` and no `Last-Modified`, says
  `no-store` or `Vary: *`, is larger than a quarter of the store, came from
  another address than the one you asked, repeats the token, or was asked for with
  a token, in a header or in the address, and without `.account(..)`.
- The errors are in English in an app that has other languages: a library's words
  do not come along into the bundle. Copy the crate's
  `i18n/en-US/web-client.ftl` into your own `i18n/en-US/`, and translate it in
  `i18n/<language>/` as you do your own. The app's words win over a library's.
- `{problem:?}` prints more for you than the person is told.
