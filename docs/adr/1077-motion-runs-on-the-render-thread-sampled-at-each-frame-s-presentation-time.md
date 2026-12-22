<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1077. Motion runs on the render thread, sampled at each frame's presentation time

- Status: Accepted; built in part: layers, motion and the sealed hand-over, and for lists, tables and trees (Phase 23a, 4a) the scroll layer's ring, the pinned header, the thumb, scroll marks and the section index's highlight placed by scroll-linked constraints while the UI thread is busy, and `scroll(content)` on a scroll layer too; and (4b) an element's opacity, offset, scale and rotation, moving at the window's top level, on an element layer of its own while it moves; the ring across, a layer scrolling both ways and element layers inside a scroll's content or a popup wait (docs/deferred.md)
- Date: 2026-12-12

## Context

A DukUI app's UI thread builds frames: it runs commands, lays out and
records scenes. Most frames of an animation, a scroll or a gesture
change nothing the app owns, only where things are and how they look.
When the UI thread is busy for a few frames, as loading a page or a
large layout makes it, a motion driven from it stops, and a scroll
under the person's finger stops with it. A frame drawn at the time it
was built also shows its motion a little late, by the time between the
build and the refresh it shows at, and by a different amount each
frame.

## Decision

- **Layers are retained pictures** (`dukui_render::layer`). The UI
  thread hands over a layer's scene once and then only changes to its
  properties: opacity, position, scale, rotation, the four insets of
  its clip and a scroll offset. The render thread composes layers into
  the window's buffer on its own (`dukui_render::compose`).
- **The UI thread sends targets and curves, never frames.** A change
  names a property, a motion (one of the three standard curves, a
  spring by response and damping, or a coast with a time constant) and
  a target.
  The render thread samples every moving property at the **predicted
  presentation time** of each frame it draws, from the frame clock's
  refresh and lead (ADR 1078), and a motion starts at the predicted
  time of the first frame that draws it. A new target starts from the
  value the property has then, and a spring or a coast from its
  velocity too, so a motion that changes its mind has no jump.
- **The render thread draws while the UI thread is busy.** It wakes for
  each refresh a moving layer needs, draws the frame and commits it,
  and tells the UI thread when each motion arrived, by layer and
  property, so the app's state follows the screen and not the other way
  round.
- **A scroll moves the origin, never the pixels.** A scroll layer keeps
  a ring of drawn rows, a view's height each side of the view and a
  screen's at most, in bands of 256 rows, and a scroll offset only moves
  where the ring is read. The UI thread records the same rows, and is
  asked for more once an eighth of those ahead is missing. A frame
  draws only the rows that show; the bands beyond them are made between
  frames, one at a time and nearest the view first, and none during a
  resize. Rows that turn out taller or shorter than reckoned above the
  view shift the offset and the motion it is in by as much, so the rows
  that show stay under the finger and a coast keeps its speed. The
  pinned header, the
  scroll bar's thumb, its marks and an index's highlight follow the
  offset by scroll-linked constraints, so they need no frame from the
  UI thread either.
- **Settled is a bound, not a guess.** A spring is settled once its
  envelope can no longer carry it more than half a pixel (1/512 of
  opacity) from the target, a bound that only falls, so a motion never
  ends early and never runs on unseen.
- **Each window keeps a timeline** of its last 256 frames: when input
  arrived, the build, the drawing and the commit, the predicted and the
  real presentation, the damage and the buffers made. Tests and
  diagnostics read it.

## Alternatives

- **Motion on the UI thread**, sampled when each frame is built, as
  most toolkits do. Simple, and every busy frame of the app shows as a
  stall.
- **Motion in the window server.** windowd would need the app's
  layers and their curves, and the app could no longer draw a layer
  differently on its own.
- **Moving the pixels of a scroll.** Each frame of a scroll would copy
  the whole view; with the ring, a frame copies only what newly shows.

## Consequences

- The render thread holds every layer's pixels and the motion state,
  so the UI thread hands over changes through one queue with a lock,
  and the render thread reports back each motion's end.
- A motion's frames show the same distance apart however long each
  took to draw, as they are sampled for when they show.
- Tests drive both threads with the same times: the render thread's
  samples equal the curve's at each presentation time, and a held UI
  thread loses no frame of a motion or a coast.
- The scroll-linked constraints and the gestures that start coasting
  belong to the widgets that use them; the horizontal ring and the
  rest of motion come with them.
