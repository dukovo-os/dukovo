<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Web pages

`web_view` shows a web page as a part of your window: one of your bundle, one of
a site that you name, or HTML that you were given, such as a letter's. The page
runs in the system's web engine, in a sandbox beside your app's. What it needs
from the person, such as a file or an answer, your window asks for in the same
way in every app.

Build your interface with DukUI, and use a page for what is a page already:
lessons, help, a map, mail.

## Say so in bundle.toml

The system starts a web engine for an app that says it shows pages:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/web_pages.toml:uses}}
```

A page of your bundle needs no network, and its `web` folder goes into the
bundle by a line of its own:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/web_pages.toml:folder}}
```

`dukovo check` tells you when one of these is missing.

## Open a page

A `WebSource` says what the page is and what it may do. A `WebPage` is the page
itself, which your component holds:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:WebSource}}
```

A link to a site that you did not name opens in the person's browser. A page of
your bundle is a file in its `web` folder, and runs only the scripts that are
there:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:WebPage}}
```

## Show it

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:web_view}}
```

The view takes the room that it is given. Back, Reload, Find, Zoom and the
clipboard's shortcuts work in it without code of yours. `.fallback` is what
stands there on a computer without a web engine.

Your view is drawn anew when something that it read from the page changes, such
as its title:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:PageState}}
```

## Tell it where to go

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:WebCommand}}
```

With `.on_navigate` your app decides about a link that leaves the sites you
named:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:Navigation}}
```

The address is the page's, so treat it as a stranger's text.

## Let a page call your app

A page reaches nothing of your app but the commands that you mark:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/web_pages.rs:bridge-commands}}
```

Only the pages of the origins in `.bridge(..)` have the object `dukui`:

```js
const points = await dukui.send("course.add-points", { points: 5 });

dukui.addEventListener("message", event => {
  show(event.data); // what the app sent with WebCommand::Post
});
```

The promise gives what your command replies, or fails with why it was refused.
Check what comes in as you would a stranger's:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/web_pages.rs:bridge-run}}
```

A command with `confirm` asks the person first, and says which site wants it. A
password, a file and a command marked `destructive` never go to a page.

## Show someone's HTML

A page of `WebSource::html` has no cookies, runs no script and never has the
bridge. It loads no picture from the web until the person says so:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:RemotePictures}}
```

## Sign in elsewhere

Never ask for another company's password in a web view: your app could read it,
and many companies refuse it. `cx.authenticate` has the system open a window of
its own and gives you the address that the company sends the person back to:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:Authentication}}
```

## Forget what pages keep

Cookies and storage are in your app's own folder, and no other app shares them.
Empty them when the person signs out:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:WebStore}}
```

`.private()` on a source keeps them in memory, for as long as the page is open.

## In a test

`TestWeb` stands in for the web, so a test needs no network and no engine:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:TestWeb}}
```

The page is found and pressed as the rest of the window is. It runs no script:
`bridge_send` does what its script would.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/web.rs:TestWebPage}}
```

## Troubleshooting

- The view shows its fallback: `uses` in `bundle.toml` lacks `dukovo.web/1`, or
  the web engine is not installed. The line that begins with "no web pages:"
  in the app's output says which.
- The page fails at once: its address does not begin with `https`, or the app has
  no `network.outbound`.
- `dukui` is undefined in the page: its origin is not in `.bridge(..)`. An origin is
  matched exactly, and a subdomain is another one.
- A script of the page does not run: a page of the bundle takes scripts only from
  files there and from `.scripts_from(..)`, and none that stands in the HTML.

bundle(1) tells under WEB PAGES what the engine's sandbox holds.
