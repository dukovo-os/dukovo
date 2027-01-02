<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1054. Pictures decode off the UI thread at the size they show into one bounded cache, formats a patent covers are read only by the extra codecs package, and a picture's place needs the Location permission

- Status: Accepted; built in part: pictures from the bundle and held by the app, the decoders for PNG, JPEG, GIF, WebP, SVG, TIFF, BMP, ICO and QOI, decoding at the size shown, the cache, animated pictures and encoding (Phase 23a, 4b-3). Pictures from files wait for the windows pull request (5a), the trim of the cache when memory is low for the subscriptions pull request (5b), metadata and the formats that need the extra codecs or the media service for Phase 26, and pictures from the web for Phase 27
- Date: 2026-12-21

## Context

A picture is the largest thing most apps read from outside themselves,
and the least trusted: a file the person was sent, an avatar from a
server, a photo of 48 megapixels. A list of them must scroll without a
missed frame, hold a screen's worth of pixels and not a folder's, and
survive a file that claims to be a hundred thousand pixels across.
Decoders are also where memory-safety bugs of other systems' desktops have
lived for years, so each one is written in safe Rust or sandboxed.

## Decision

- **A source is a handle that compares by what it names.**
  `ImageSource::asset(name)` names a picture in the bundle's `images`
  folder, by its file name or by its name without an extension (looked
  for as SVG, PNG, WebP, JPEG, then GIF), and `ImageSource::held(image)`
  wraps pixels the app holds. Cloning one takes constant time, and two are
  equal when they name the same bundle picture or share the same pixels,
  so a view makes its sources again on every view and nothing reloads.
  Every other kind of source reads its bytes through one loading seam in
  `image.rs`, which the file chooser's `FileRef` plugs into for
  `ImageSource::file` and DukUI's own fetch for `ImageSource::url`.
- **Every decode runs on the CPU pool, at the size shown.** A widget asks
  for its source's header to lay itself out, then for the picture at the
  box it paints, in device pixels. The work is queued at the priority of
  what shows: a picture in view is user-initiated work, one laid out
  within a screen of the view is utility work, and the work of a widget
  that left the window is taken back before it starts; work already
  running finishes and is kept. A picture in a list row asks for its
  pixels as the row is laid out, so the rows a list builds ahead of the
  view are decoded before they scroll in. A header read once is not read
  again for the decode. The host lays out again the widgets whose
  pictures arrived. While a picture is decoded the widget shows the same
  picture at another size if the cache has one, and otherwise its
  placeholder.
- **Decoders are safe Rust, and SVG is drawn from nothing but its own
  file.** `png` reads PNG and APNG, `zune-jpeg` (without its SIMD
  features, which hold its only `unsafe`) reads JPEG, `gif` reads GIF,
  `image-webp` reads lossy and lossless WebP with its animation, and
  `resvg` draws SVG with no scripts, no animation and no reference to
  another file, font or address. `tiff` reads the first page of a TIFF, a
  strip or a tile at a time, each made RGBA at once. JPEG inside TIFF is
  read by `zune-jpeg` as it is, not through `tiff`'s feature, which would
  turn its SIMD on, and CCITT group 3 by `fax`; the old JPEG compression
  is not read. `tiff`'s only `unsafe` is four casts that give whole numbers
  as bytes, and `half`, which it takes for 16-bit floating point numbers,
  has `unsafe` for the processor's conversions. A TIFF may be given as a
  file instead of its bytes (`decode_tiff_within`, `probe_tiff`), with the
  most bytes to take for its pixels and for the strip or tile being read,
  so that a file larger than memory can be shown; file-worker(8) reads it
  so. BMP, ICO and CUR, and QOI have
  readers of DukUI's own. An ICO gives the smallest of its pictures that
  covers the box, else its largest, and a header gives the largest's size.
  A photo's orientation comes from a small reader of DukUI's own that
  reads the orientation tag of the first Exif directory and nothing else,
  and a TIFF's from that tag of its page. A decoder is safe Rust or
  sandboxed: `jxl`, which reads JPEG XL, has `unsafe` code in how it holds
  pixels, so no app reads such a file within itself. Only file-worker(8)
  does, inside its walls, and only where its memory holds what a pixel was
  measured to take (6 bytes, 9 with alpha, 24 of an animation, whose
  frames it shows). A lossless picture of more than 32 million pixels is
  refused too, as reading it takes longer than the program has. The other
  pictures are refused the same way, by what a pixel of their kind takes:
  a progressive JPEG 10 bytes and a WebP 5 or 8, so that the largest of
  those are said to be too large rather than end the program. A picture keeps its color profile, an ICC
  profile or CICP code points, and is converted when it is drawn. A
  profile the converter cannot read is drawn as sRGB. `zune-jpeg` has no
  scaled decoding, so a JPEG is decoded whole and scaled down on the CPU
  pool. A PNG and a WebP are decoded whole too, their rows made RGBA in
  the decoder's own buffer, and then scaled down. `.fit(Fit::Fill)`
  decodes at the size that covers its box.
- **Limits are checked from the header, before any pixel buffer is made.**
  `probe(bytes)` reads a file's header and gives its format, upright size
  and whether it animates, or an `ImageError`; `decode_within(bytes,
  width, height)` then decodes at the largest size within the box that
  keeps the picture's shape, never larger than the picture itself. A file
  has at most 256 MiB, a still picture at most 64 megapixels (256 MiB
  decoded) with each side at most 65,535, and an animation's canvas at
  most 16 megapixels, since each frame decoded ahead is a picture of that
  size; a larger animation shows its first frame as a still picture, and
  a GIF of one frame has a still picture's limit. A TIFF page is held as
  its RGBA and one strip or tile beside it, so its depth does not limit its
  pixels; a page that is one strip or tile is decoded into the place of its
  pixels. Each WebP frame's own
  header must give the size of its place on the canvas, before the
  decoder makes a buffer of that size. An ICC profile of more than 4 MiB
  is dropped and the picture drawn as sRGB: a WebP's, a TIFF's and a BMP's
  is not read, and a
  PNG's is inflated within a budget of 9 MiB. A WebP's Exif is read
  only up to 64 KiB, and neither is read past the end of the file. An SVG
  has no pixels of its own, so past the pixel cap it is drawn smaller
  rather than refused; one whose entities would expand to more than
  1 MiB is refused, and one nested more than 128 deep. A picture past a
  limit fails with `TooLarge` and shows its placeholder. These limits are
  `Limits`' constants, and the fuzz target `dukui-image` runs every
  decoder, the Exif reader, the profile reader and the conversion on
  arbitrary bytes under them, with any one allocation of more than 512 MiB
  failing the run.
- **An SVG is refused by what it would cost, before it is drawn.** An SVG of
  a few kilobytes can ask for any amount of work: its elements are used
  again through `use`, masks, clip paths, patterns and markers, each filter,
  group and mask is drawn in layers of its own, and a few long lines may
  cross a million times. So it is held to bounds in three steps. First its
  markup is gone over (`svg::markup`): a file of more than 16 MiB, an
  element with more than 128 attributes, more than 64 namespaces, more than
  256 entities or tags nested more than 256 deep is refused, as the XML
  reader takes time and memory by the square of those. What is left it
  parses in about a second. As the file is then read, each element counts
  every time it is used, with the bytes, gradient stops, dashes and CSS
  rules read again for it, and a file of more than a million is refused, or
  one that this takes more than ten seconds for (`usvg` and `simplecss` are
  patched for it, ADR 0182). Last, `svg::cost` walks what was read as
  `resvg` would draw it, at the size it is drawn at, and adds up the pixels
  held at once and the work, which counts each kind of step as it was
  measured, and the edges of each path with the places where they may cross.
  More than 128 megapixels held is refused, and more work than about five
  seconds of one core for a small picture and up to twenty for the largest.
  The work is counted and not timed, so that a picture draws or not alike on
  every computer, and since `resvg` cannot be stopped part way. An estimate
  this simple may be wrong by a few times, mostly by counting too much; a
  hostile picture that it counts too little for takes a minute or so of one
  of the pool's workers. Where `usvg` or `resvg` panics, as they do for some
  filters of extreme sizes, the picture is damaged; `tiny-skia` is patched
  where it panicked in a way that ended the app.
- **One cache, bounded, per app.** Decoded pictures are kept by source and
  decoded size, 64 MB by default (`App::image_cache(bytes)` sets another).
  Each picture handed to a widget comes with a lease that marks it on
  screen while the widget holds it. Past the budget the picture shown
  longest ago without a lease is dropped first, and a picture on screen
  never is, so the cache may pass its budget while more is on screen than
  fits. An animation counts in the budget with its canvas and the frames
  decoded ahead, and past the budget an animation out of sight gives up
  its frames ahead before a still picture is dropped. A trim of the app's
  memory drops every picture not on screen, or every picture at the
  hidden level, and each one is decoded again when it next shows.
- **Animated pictures** play from frames decoded a few ahead on the CPU
  pool. Each frame marks only the picture's widget to be painted again,
  with no layout. A frame that is due but not yet decoded waits, and the
  host is woken when it arrives; a decoder that fails stops the animation
  on the last frame it gave. It stops when it leaves the screen or its
  window cannot be seen. With reduce motion it shows the first frame
  under a play button, which plays it once; Play and Pause are named
  actions of the picture's node; and `.autoplay(false)` keeps a picture
  still until the person plays it.
- **Failures have kinds.** `ImageError` is `Unknown` (no format DukUI
  reads), `ExtraCodecs` (a format that needs the extra codecs package),
  `Damaged`, `TooLarge`, and, for pixels an app made, `Empty` and
  `Length`. A picture that cannot be shown reads as not found,
  unreadable, or the error, and `.failed(..)` makes the element shown
  instead, with `image::retry_button` to try again. Without it the
  placeholder stays and a debug build logs why.
- **A picture's box does not move when it arrives.** `.size_hint(w, h)`
  keeps a box from the start, and a debug build logs a picture in a list
  row with neither a fixed size nor a hint.
- **Making and saving pictures.** `Image::decode`, `from_pixels`,
  `thumbnail` and `encode` run in a task on the CPU pool, never in `view`.
  `encode` writes PNG and lossless WebP; JPEG with a quality, lossy
  WebP and the CICP code points of a picture are listed in
  docs/deferred.md. A
  picture keeps its ICC profile when it is written.
- **Formats a patent covers are never read by DukUI.** HEIC and HEIF are
  read only by the extra codecs package outside `/system`, in its
  sandbox; AVIF, whose decoder is C, is read by the media service's
  sandboxed decoder. Both come in Phase 26, and until then such a file
  fails with `ExtraCodecs`.
- **Pictures from the web are fetched by a program of the system's**,
  web-picture(8), which DukUI starts for each, as an `https` request to
  addresses on the internet alone, in the app's own sandbox and so with the
  app's own right to the network. They are decoded by file-worker(8), a
  process without rights, and kept in memory. A fetch inside the app was
  not taken: every app, game and app of another developer would compile and
  carry TLS, a megabyte and more, and read a server's bytes itself. A
  service that fetches for all apps was not taken either: it would reach
  the network with its own rights and would have to judge each app's. On a
  developer's computer the command `dukovo` answers as web-picture. It reads
  the certificates and what a lookup needs first and then lets go of
  everything but sending to the internet (`sysapi::walls::keep_internet`),
  so that a server that takes it over finds no file, no window, no program
  to start and no machine of the person's network. It keeps the control of
  its own process, which poll(2) and the clock need. Each is
  fetched and decoded once, whole, as another size would be another request;
  past the cache's budget one on screen is made smaller, to about what it
  shows, since its size is its server's choice and not the app's.
  A picture's metadata (`image::metadata`) is read from its header by a
  reader that decodes no pixel, and its place is given only to an app that
  holds the Location permission. A video's file shows its poster frame
  and an audio file the picture in its tags, both decoded by the media
  service and cached with the pictures. These are Phase 26 and 27.

## Consequences

- A list of 48-megapixel photos holds a screen's worth of pixels, and a
  scroll never waits on a decode.
- A hostile file costs at most what the limits allow: every size the file
  gives, a frame's, a profile's, its metadata's and an SVG's entities and
  nesting among them, is checked before the allocation it sizes, and an
  SVG's elements, layers and steps before it is drawn.
- A JPEG, PNG or WebP is decoded whole before it is scaled, so its peak
  memory is its own decoded size, within the 64 megapixel limit, until a
  JPEG decoder with scaled decoding is used and PNG and WebP rows are
  scaled as they are read.
- A picture from a file needs `FileRef`, and a picture from the web the
  fetch, so apps cannot show either yet.
- A decoder with a memory-safety bug is the app's bug, not the system's,
  for the formats read in the app, and is fixed by updating the crate.
- The decoders add `png`, `zune-jpeg`, `gif`, `image-webp`, `resvg`
  and `tiff` to every DukUI app, all under MIT or Apache-2.0 licenses.
