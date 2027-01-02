<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The desktop

The desktop shows the windows of programs on the screens, in place of
a console's text. Each window has a title bar and a frame, and you
move, resize, maximize, minimize and close it with the mouse or the
keys; the console is back when the desktop's program ends. You snap
windows side by side, sort them into several desktops, say where your
monitors stand, and choose how it all looks. The full references are
desktop(1), windowd(1), windowd.json(5), windowd-theme(5),
windowd-pointers(5), desktopd(8), desktop.json(5), launchers(5), consoled(8),
inputd(8), prompt.toml(5), ADRs 0712 to 0729, for apps, elevated
windows and the clipboard ADRs 0840 to 0844, for notifications,
passwords, restarts and the desktop at sign-in ADRs 0845 to 0850, and
for looks, pointers and scale ADRs 0870 to 0879.

## Starting it

Sign in at a console of the machine, and type `desktop` and the program
to run in it:

```
$ desktop /users/ada/apps/editor notes.txt
```

The console's text gives way to the desktop, a dark background with the
pointer in the middle of the first screen, and the program's window
shows when the program has drawn it. A program that opens more windows,
or starts other programs, has them all on the same desktop. Each new
window shows in the middle of the screen the pointer is on, a little
down and to the right of the one before. Click a window to bring it to
the front and type into it.

When the program ends, so does the desktop. The console shows again,
with whatever the program wrote to it, and `desktop` exits as the
program did, so a script can tell how it went.

`desktop` alone shows an empty desktop, which stays until you end it
with its key.

### When you sign in

To have the desktop there whenever you sign in at a console, tell it
once which program it starts with:

```
$ desktop --at-sign-in /users/ada/apps/editor
When you sign in at a console, the desktop starts with: /users/ada/apps/editor
```

From your next sign-in on, your shell starts the desktop before its
first prompt. When the desktop ends you are at that prompt, and `exit`
signs you out. `desktop --at-sign-in` alone says what is set, and
`desktop --at-sign-in off` turns it off again.

A desktop that does not show cannot keep you from your prompt. If it
is started three times at a sign-in and ends each time before it shows
anything, you are back at the console, with a line that says so, and
your next sign-in starts no desktop. Type `desktop` to start it by
hand: once it shows, it starts at sign-in again. `log desktop windowd`
shows what went wrong. And if the screen stays dark with the desktop,
the start menu's **Troubleshooting** has **Start without the desktop
(text consoles only)**, which starts the computer once with no desktop
at any sign-in; see [Updates](updates.md#troubleshooting-at-start).

The setting is yours alone, kept in your `~/.config/windowd.json`, and
it is off until you turn it on: nobody else, and no setting of the
system's, starts a desktop for you. It holds for the consoles of the
machine. A sign-in over SSH or on a serial line starts none.

## Windows

Every window has the same frame, which the desktop draws: a title bar
with the window's title and three buttons at its right end, and a thin
border.

| To | Do this |
| --- | --- |
| Move a window | Drag its title bar. Some of the bar always stays on a screen, so a window cannot be lost off the edge. |
| Resize it | Drag an edge or a corner. You need not hit the thin border exactly: the edges reach a little way out. |
| Maximize it, or have it back as it was | Click the middle button, or double click the title bar. Dragging a maximized window by its bar also has it back. |
| Snap it to a half or a quarter of the screen | Drag it by its bar to an edge of the screen, or press Super with an arrow ([Side by side](#side-by-side)). |
| Minimize it | Click the left button of the three. The window is out of sight and still in the list of windows. |
| Close it | Click the right button, or press Alt+F4. The program is asked to close the window, and may ask you about unsaved work first. |
| See the window's menu | Click the title bar with the right button, or press Alt+Space. |

If you are not sure what a button does, rest the pointer on it: after
half a second its name shows under it, Minimize, Maximize, Restore or
Close.

The menu's Move and Size hand the window to the arrow keys: each press
moves the window, or its right and bottom edges, by 16 pixels, and by
one with Ctrl held. Enter keeps the change, and Esc undoes it.

Some programs have better use for a title bar than a title, as a
browser has for its tabs, and ask the desktop for the part of the bar
between the icon and the buttons. The buttons stay the desktop's and
stay where they are in every window. If you would rather such a
program had the ordinary bar, choose "Full title bar for this app" in
its window's menu: it holds for all that program's windows, and is
remembered.

A program may show a window full screen, as a film or a game does: it
fills its screen with no frame, in front of that screen's other
windows. Super+Down, or Restore in the window's menu (Alt+Space), has
it as it was, and every key of the desktop works meanwhile. A program
that holds the pointer, as a game does to turn its view, gives it up
when you go to another window by the keys.

## Windows as tabs

A program with several windows can show them as tabs of one frame. The bar
of tabs is in the title bar, with an orange dot on a tab whose changes are
not saved. Everything you do to the frame, as moving, snapping or minimizing
it, is done to all its tabs. On the taskbar and in the overview each tab is a
window of its own, while Alt+Tab goes from frame to frame.

| To | Do this |
| --- | --- |
| Go to a tab | Click it, or press Ctrl+Tab for the next and Ctrl+Shift+Tab for the one before. |
| Close a tab | Click its cross, or click the tab with the middle button. The frame's own close button closes them all. |
| Put the tabs in another order | Drag a tab along the bar. A line shows where it goes. |
| Have a tab in a window of its own | Drag it off the bar, or click it with the right button and choose "Move to a new window". |
| Put a tab into another window | Drag it onto the bar of a window of the same program. |
| Put a window's only tab into another | Drag it by its tab, where the window shows one, onto the other's bar. Dragged elsewhere, it moves the window. |
| Leave a tab where it was while you drag it | Press Esc. |

Only windows of the same program go together, and a private window only
goes with private ones.

## Side by side

A window snaps to the left or the right half of its screen, or to the
upper or the lower quarter of a half. A snapped window keeps its frame,
and has the place and the size it had before when you drag it away by
its bar.

| To | Do this |
| --- | --- |
| Snap the window you work in to a half | Press Super+Left or Super+Right. |
| Make a half a quarter, and back | Press Super+Up or Super+Down. Up from an upper quarter maximizes the window; down from a lower one has it as it was. |
| Snap with the mouse | Drag the window by its bar to the left or the right edge of the screen for that half, to an edge near a corner for that quarter, or to the top edge to maximize it. The desktop shades what the window will fill before you let go. |
| Pick from the layouts | Rest the pointer on the maximize button for half a second. The layouts that suit the screen show under it: click the part the window is to fill. Super+Z shows them too, with a digit for each layout and then for each part of it. |
| Pick while you drag | Drag the window to the top of the screen and hold it there for a moment. The layouts come down in a bar: let go on a part of one. |

There are six layouts: two halves, two thirds and one third, three
columns, four quarters, one large and two stacked beside it, and a
quarter, a half and a quarter. The ones with narrow columns show on wide
screens alone.

When you have snapped a window and part of the screen is still free,
the desktop shows your other windows as tiles in the free part. Click
one, or choose it with the arrow keys and Enter, and it fills that part;
Esc puts the tiles away. Two windows side by side are two keys and Enter.
If you would rather have no tiles, set `windows.assist` to `false` in
windowd.json(5); `windows.picker` does the same for the layouts under the
maximize button.

Windows that lie side by side belong together: one more card in the
previews over the taskbar's button brings all of them back at once. With
`windows.groups` set to `false` each window is by itself.

Drag the edge two snapped windows share and both follow: the one
grows as the other shrinks. Each desktop of each screen keeps its own
splits.

To lay out all the windows of a screen at once, click an empty part of
the taskbar with the right button and choose a layout under **Arrange the
windows**. **Put them back** is there until you move one.

## All windows at a glance

In a graphical session, with the taskbar at the foot of the screen:

| To | Do this |
| --- | --- |
| Go back to the window before | Tap Alt+Tab. With Alt held, a panel shows the windows as pictures, and each further Tab goes on to the next. |
| See every window side by side | Press Super+W, or move three fingers up on the touchpad. Type to find one by its title or its app, and click it or press Enter. |
| See the desktops | Press Super+Tab, or move four fingers up. Drag a window onto a desktop to take it there, and click a desktop's name to change it. |
| See the windows of one app | Rest the pointer on its button on the taskbar. Rest it on one of the pictures, and the window itself shows, with the others as outlines. |
| Look at your files | Press Super+E, or click Atlas on the taskbar. A right click on its button lists your pinned folders and the ones you opened last. |
| Get at the desktop | Press Super+D, or move three fingers down. The windows slide out past the edges of the screen, and the same again brings them back. Hold Super+Space to look through the windows without moving them. |

A window whose program has it so, as one that shows a password does, has
no picture in any of these: they show its icon and the words "Contents
hidden". **Hide contents in previews** in the window's menu does the same
for an app of your choice.

## Icons on the desktop

Click the desktop with the right button and choose **New**, then **App or
program...**, to put an app there. An app in the Super menu has **Add to
the desktop** in its menu, and can be dragged there. A double click opens
an icon, F2 renames it, Delete takes it off the desktop, which removes no
app, and icons are dragged to where you want them. **View** and **Sort by**
in the desktop's menu choose their size and their order.

What is in your **Desktop** folder shows there too, and works as it does in
[Atlas](your-files.md): drag files to and from its windows, delete them to the
Trash, make a new folder with **New**. Drop a file on an app's icon or on its
button on the taskbar to open it with that app. **Settings**, **Personalize**,
**Desktop** says whether files, drives, the Trash, your home folder and this
computer show.

With the keyboard, after Super+D:

| Keys | What they do |
| --- | --- |
| Arrows, Home, End, letters | Go to an icon and choose it. With Shift, choose all up to it. |
| Ctrl with an arrow, Ctrl+Space | Go on without changing what is chosen, and choose or let go one more. |
| Ctrl+A | Chooses every icon. |
| Alt with an arrow | Moves the icon, with the other chosen ones if it is chosen. |
| Enter, F2, Alt+Enter | Open, rename, and show App details. |
| Delete, Ctrl+Z | Moves chosen files to the Trash and takes other icons off the desktop, and brings them back. |

## Several desktops

Each screen has a row of desktops of its own, one of which shows. A
window is on one desktop and shows when that one does, and switching
on one monitor leaves the others as they are: the reference on the
second monitor stays while you go through your work on the first.

The keys act on the screen the pointer is on:

| Keys | What they do |
| --- | --- |
| Super+Ctrl+D | Makes a desktop after the one that shows, and shows it. |
| Super+Ctrl+Left, Super+Ctrl+Right | Show the desktop before or after it. With Shift held too, the window you work in goes along. |
| Super+Ctrl+F4 | Closes the desktop that shows. Its windows go to the one before it. The last desktop of a screen does not close. |

A row has at most 16 desktops. Alt+Tab has the windows of the desktops
that show, or of all desktops if you set `switcher.desktops` to `"all"` in
desktop.json(5): choosing a window then takes you to its desktop.

The desktops are there again when you next sign in, and the apps that the
sign-in opens are on the ones they were on. If you would rather begin
with one desktop on each screen, set `windows.keep_desktops` to `false`
in windowd.json(5). To have all monitors change their desktops at once, set
`windows.desktops_together` to `true`.

With `windows.corner` you push the pointer into the top left corner of a
screen, and hold it there for a moment, to see all windows (`"spread"`), to
see the desktops (`"overview"`) or to get at the desktop (`"desktop"`).

## Its keys

These keys belong to the desktop, and no program in it reads them:

| Keys | What they do |
| --- | --- |
| Alt+Tab, Alt+Shift+Tab | Show the windows, the one you last worked in first, and step forwards or backwards through them while Alt is held. Let go of Alt for the window chosen; a minimized one comes back. Alt with the key above Tab steps through the windows of one app. |
| Super+W, Super+Tab | Show every window side by side, and the desktops of the screen ([All windows at a glance](#all-windows-at-a-glance)). |
| Super+D | Moves the windows out of the way of the desktop, and back. |
| Super+Space | Held, shows the windows as outlines, so that you see the desktop through them. |
| Super+Z | Shows the layouts to snap the window into. |
| Super | Tapped by itself, opens the Super menu in a graphical session. In a desktop started with `desktop`, shows the list of windows to stay: choose with the arrow keys and Enter; Esc puts it away. |
| Super+S, Super+X, Super+1 to 9 | With the taskbar, open the Super menu and the Super button's menu, and press the taskbar's buttons (desktop(1), KEYS). |
| Alt+F4 | Asks the window you work in to close. |
| Alt+Space | Shows that window's menu. |
| Ctrl+`` ` `` | Goes into the terminal in an app's window, and back, which closes it there. What runs in it goes on. |
| Ctrl+F6 | Goes between that terminal and the app, and closes nothing. |
| Super with an arrow | Snaps the window to a half or a quarter of its screen ([Side by side](#side-by-side)). A window that is not snapped is maximized by Super+Up and minimized by Super+Down; a maximized or a full-screen one is as it was at Super+Down. |
| Super+Shift+Left, Super+Shift+Right | Carry the window to the screen before or after its own. |
| Super+Ctrl with D, Left, Right or F4 | Make, show and close desktops ([Several desktops](#several-desktops)). |
| Ctrl+Alt+Plus, Ctrl+Alt+Minus | Make everything on the screen the pointer is on larger or smaller ([Text size and keys](text-size-and-keys.md#in-the-desktop)). |
| Super+Plus, Super+Minus, Super+Esc | Turn the magnifier on or make it larger, make it smaller, and turn it off ([Colors and the magnifier](#colors-and-the-magnifier)). Super with the mouse's wheel does the first two. |
| Super+Ctrl+M | Makes the magnifier a lens around the pointer, or the whole screen again. |
| Super+Ctrl+C | Turns the color filter you chose on and off. |
| Super+Ctrl+S | Turns the screen reader on and off, in a desktop you signed in to at the screen ([The screen reader and braille](#the-screen-reader-and-braille)). |
| Super+N | With the taskbar, opens the center with the notifications and puts it away. So does a tap of four fingers on the touchpad. |
| Super+Shift+N | Closes the notifications that the desktop shows itself ([Notifications](#notifications)). |
| Super+A | Puts the keyboard on the card that asks you something, and back on the window ([Cards that ask you](#cards-that-ask-you)). With no card, puts it on the small picture that was just taken ([Pictures of the screen](#pictures-of-the-screen)), or lists what AI clients do now ([AI clients](#ai-clients)). |
| Super+Shift+Esc | Stops all that AI clients do for you, wherever you are, until you let them go on ([AI clients](#ai-clients)). |
| Shift five times | Turns sticky keys on and off ([Text size and keys](text-size-and-keys.md#in-the-desktop)). |
| Alt+Left Shift+Num Lock | Turns mouse keys on and off: the number pad moves the pointer. |
| Print, Super+Shift+S | Holds the screens still for you to mark what to take a picture of ([Pictures of the screen](#pictures-of-the-screen)). |
| Alt+Print, Super+Print | Take a picture of the window you work in, or of the screen the pointer is on. |
| The volume keys | In a graphical session, louder or quieter by 5 in a hundred, and mute, with the level shown on the screen. |
| Ctrl+Alt+T | Opens a terminal in the desktop. It does nothing while the screen is locked. |
| Ctrl+Alt+F1 to Ctrl+Alt+F12 | Show the console of that number. The desktop stays in the console you started it at: that console's key shows it again, as it was, and its programs go on meanwhile. |
| Ctrl+Alt+Backspace | Ends the desktop. Its program is asked to end. |
| Ctrl+Alt+Delete | The secure key, as everywhere. When a password or a question waits ([Passwords and questions](#passwords-and-questions)), the system's prompt shows over the desktop. Otherwise consoled's menu does, and Esc there shows the desktop again. |

At a console, Alt and a function key switch consoles; in the desktop
Ctrl is held too, so that Alt+F4 closes a window as people expect.

## The keyboard and the mouse

The keys type in the layout of the consoles: change it with `keymap`,
before you start the desktop. A layout you wrote yourself has no name
the desktop's programs know, and they type in English (US) with it.
The Caps Lock and Num Lock lights follow the desktop while it shows,
and the console when it shows.

Every keyboard and mouse of the machine works in the desktop, and one
you plug in while it runs works at once. A mouse moved slowly moves the
pointer pixel by pixel; moved fast, it carries the pointer up to two
and a half times as far, so that a wide screen is crossed in one
stroke.

A page that is longer than its window scrolls with the keys, too: Page
Up, Page Down and Space go a page, the arrows a few lines, and Home and
End to an end. In a list all but Space move the choice, and in a text
the cursor.

## Settings

The **Settings** app, in the Super menu, changes them a page at a
time, and what you change there shows at once (settings(1)). Its pages
for the desktop's icons and desktops, the window layouts and the
notifications are under **Personalize** and **System**. **Put this page
back as it was built**, at the foot of a page, undoes all that you chose
there.

You need not know which page has a setting. Open the Super menu and type what
you want to change, such as *show seconds* or *night light*: under **Settings** it
lists the settings that are called that, each with its page. Enter opens the
page with the setting lit. The search box of Settings itself finds the same, and
there you can change it in the list.

| To | Do this |
| --- | --- |
| Run a command | Press Super+R and type it. **Add to Super menu** in the same box keeps it as an app, whose name, icon and keys are on the page **Added by you**. |
| Paste something you copied before | Turn the history on under **Clipboard**. From then on Super+V lists what you copied, until you sign out. It is never written to the disk. |
| Give one desktop a picture of its own | Press Super+Tab, press the desktop with the right button and choose **Change wallpaper...**. |
| Put the taskbar at another edge, or change its size | Choose both under **Taskbar**, with how much of the wallpaper shows through it. |
| Change the keys | Choose the row under **Shortcuts** and press the new keys. Keys of your own can open any app or command. |
| Find out which screen is which | Choose **Show the numbers** under **Display**. |

A new resolution, a turned screen or a screen that is no longer used is
undone after 15 seconds unless you keep it, so a choice that leaves you
with no picture mends itself.

How fast the pointer moves, how quick a double click has to be, how a
held key repeats, which programs may share their title bars and how
notifications show are settings, in a file of your own,
`~/.config/windowd.json`, laid over the system's
`/system/settings/windowd.json`. A pointer half as fast as built, and
keys that repeat more slowly:

```
{
  "pointer": { "speed": -1 },
  "keyboard": { "repeat_delay_ms": 400, "repeat_rate": 20 }
}
```

A running desktop follows the files: what you save holds a moment
later. A mistake in a file never keeps the desktop from
starting: it says which key is wrong and goes on with the rest.
windowd.json(5) lists every key.

## Looks

The desktop has three schemes, and you choose the color of your
windows. Both are settings of the same file:

```
{
  "look": { "theme": "light", "color": "fern", "intensity": 60 }
}
```

| Key | What it chooses | As built |
| --- | --- | --- |
| `theme` | The scheme: `"dark"`, `"light"` or `"high-contrast"` | `"dark"` |
| `color` | The color of the windows' frames: a name, or any color as `"#RRGGBB"` | `"twilight"` |
| `intensity` | How strong that color is, from 15 to 85 | 42 |
| `frame` | `"glass"` lets the desktop and the windows behind show through a window's frame, blurred | `"basic"` |
| `motion` | `"reduced"` has a button change at once under the pointer where it otherwise fades | `"full"` |
| `name` | A theme of your own or of someone else's making, by its name | `"dukovo"` |

The colors with names are `sky`, `twilight`, `steel`, `lagoon`,
`fern`, `duke`, `orchid` and `graphite`. Whatever color you write,
the desktop keeps a window's title readable on its bar: a frame in a
very pale or a very dark color comes out a little darker or lighter
than you wrote it.

With `"frame": "glass"` the frames are of glass, in the dark scheme
and the light one: each is a tint in your window color over a blurred
view of whatever is behind it, the window you work in has a warm
light around it, and a button glows under the pointer. Menus,
notifications and tips stay solid, so that their words are as easy to
read as before. Glass asks more of the processor than Basic while
things move behind a frame, and nothing while the desktop is still.

The high contrast scheme is black and white with one yellow accent,
for when low contrast is hard to read. It takes no window color and
has no glass; your color and your frames are kept for when you go
back.

The desktop's own words, the titles, the menus and the notifications,
are set in Noto Sans. Programs choose their own fonts.

A theme is a text file of sizes and colors, and you can make one.
The built-in theme is there to read, with a line about every key:
`/system/resources/themes/dukovo.toml`. A theme of your own holds only
what it changes. This one, saved as
`~/.config/windowd/themes/plum.toml`, adds a window color and
changes the desktop behind the windows of the light scheme:

```
[colors]
plum = "#8E4585"

[light]
ground = "#E6DCE6"
```

```
{
  "look": { "name": "plum", "theme": "light", "color": "plum" }
}
```

Every window is drawn the new way as soon as you save the settings.
When you change the theme's own file later, tell the desktop to read it
again with `pkill -USR1 desktop`. A mistake in a theme is
said by the file and the key, and that key stays as the built-in theme
has it. windowd-theme(5) lists every key.

## The time and the date

Clocks, dates and calendars follow the country of the machine's time
zone: 9:41 PM and a week from Sunday in Chicago, 21:41 and a week from
Monday in Berlin. A machine on UTC shows 21:41, a week from Monday and
2026-12-09. `timedatectl set-timezone America/Chicago` sets the zone.

Where you are used to something else, say so in `~/.config/windowd.json`,
each key by itself:

```
{
  "region": { "hours": "24", "date": "day-first", "first_day": "monday" }
}
```

`formats` in the same group takes a whole locale, such as `"en-GB"`. The
programs that are open show the change at once. windowd.json(5) has the
rest under TIME AND DATES.

## Colors and the magnifier

A color filter changes the colors of everything the desktop shows, on
every screen, the pointer too. Choose one in `~/.config/windowd.json`:

```
{
  "colors": { "filter": "grayscale" }
}
```

| Filter | What it does |
| --- | --- |
| `inverted` | Light is dark and dark is light. |
| `grayscale` | No colors, only how light each is. |
| `inverted-grayscale` | Both. |
| `red-green` | Moves apart the reds and greens a person with weak green tells apart poorly. |
| `red-green-weak-red` | The same for a person with weak red. |
| `blue-yellow` | The same for the blues and yellows of a person with weak blue. |

Super+Ctrl+C turns your filter off and on again, and the desktop
remembers which. `colors.strength`, from 0 to 100, has less of a filter
show: grayscale at 50 keeps half of each color.

The magnifier shows a part of the screen larger. Super+Plus turns it
on at twice the size, and each press after makes it larger, up to
sixteen times; Super+Minus makes it smaller, Super with the mouse's
wheel does both, and Super+Esc turns it off. The part that shows moves
when the pointer nears its edge, and goes to where you type and to
what the screen reader reads. The desktop's own title bars, menus and
notifications stay sharp up to four times their size.

Super+Ctrl+M makes the magnifier a lens: a box around the pointer that
shows what is under it larger, while the rest of the screen stays as it
is. What is under the pointer's tip in the lens is what a click
reaches.

The consoles are neither filtered nor magnified; there
Ctrl+Alt+Plus gives [bigger text](text-size-and-keys.md#bigger-text).
windowd.json(5) lists every key of both, the magnifier's step and the
lens's size among them.

## The pointer

The pointer can be larger, and another color. Its size is from 24 to
64, 32 as built, and its color white, black or yellow, each with an
edge that shows on any ground. Yellow at 48 is hard to lose:

```
{
  "pointer": { "size": 48, "color": "yellow" }
}
```

The pointer is drawn for the size you ask for, so a large one is as
sharp as a small one, and on a screen that shows everything larger
(`scale`, under [Screens](#screens)) it is larger by as much.

The pointer's shape says what a click would do: the arrow, a beam over
text you can select, a hand over what can be followed, arrows over an
edge that can be dragged, a ring that turns while a program is busy.
With `"motion": "reduced"` the ring stands still.

The shapes are a set of drawings, and you can change any of them. The
built-in set is there to copy from: `/system/resources/pointers/dukovo`
holds an SVG file for each shape and a table, `pointers.toml`, that
names them. A set of your own is a folder with the drawings it changes
and a table for those, here
`~/.config/windowd/pointers/mine/pointers.toml` beside `arrow.svg`:

```
[default]
file = "arrow.svg"
hot = [3, 3]
```

```
{
  "pointer": { "set": "mine" }
}
```

Every other shape stays the built-in set's. `hot` is the point of the
drawing that points. windowd-pointers(5) says how a drawing takes the
pointer's color and lists every shape.

## The touchpad

A laptop's touchpad works as it does on other laptops. One finger moves
the pointer. A quick tap is a click: one finger the left button, two the
right, three the middle. Two fingers moving together scroll. Two fingers
pulled apart or together zoom the window under the pointer. Three
fingers sideways go through the windows, three up show every window side
by side, three down move the windows out of the way, four up show the
desktops, and four sideways go to another desktop. What shows follows
your fingers, and goes back if you do. A palm at the edge of the pad, or a hand that rests while you
type, does not move the pointer. A TrackPoint moves the pointer, and
scrolls while its middle button is held.

A laptop's touchpad key turns the touchpad off and on again, and says so.
Plugging in or unplugging a mouse, or changing a setting, undoes what the
key did.

To change how the touchpad feels, write its keys in
`~/.config/windowd.json`. This one is a little faster, scrolls the other
way, needs two fingers to tell a right click from a left one, turns the
touchpad off while a USB mouse is plugged in, and keeps the three-finger
gestures off:

```
{
  "touchpad": {
    "speed": 0.25,
    "natural_scroll": true,
    "click": "fingers",
    "enabled": "off-with-mouse",
    "gestures": false
  },
  "trackpoint": { "speed": -0.5 }
}
```

`speed` and `scroll_speed` go from -1 to 1. `tap` and `tap_drag_lock`
are true or false, and `palm` is `"off"`, `"normal"` or `"strict"`.
windowd.json(5) lists every key, and windowd(1) says what each gesture
does.

## Screens

The desktop is on every screen that has a monitor. Until you say
otherwise each is in the mode its monitor prefers, side by side from
left to right in the order `hardware screens` lists them
([Screens](screens.md)). Move the pointer off the right edge of one
screen and it is on the next. Plug a monitor in and the desktop is on
it. Pull one out and its windows come to a screen that is left, as far
across and down as they were; plug it in again and they go back.
Super+Shift+Left and Right carry the window you work in from screen to
screen.

Where your monitors stand, and how each shows, are settings. A second
monitor that stands to the left of the first, and a dense panel drawn
half as large again:

```
{
  "screens": {
    "DEL U2720Q": { "scale": 1.5 },
    "virtio0/2": { "mode": "1920x1080@60", "turn": 90 }
  },
  "layouts": [
    { "screens": { "virtio0/2": [0, 0], "DEL U2720Q": [1080, 0] } }
  ]
}
```

A screen is named by its plug, as programs are told it, or by its
monitor's maker and model, which follows the monitor to any plug. Each
may have a `mode`, a `scale` from 1 to 4 in quarters, a `turn` of 90,
180 or 270 degrees for a monitor on its side or hung upside down, and
`"use": false` to leave it dark. At any scale the frames, the lists,
the notices and the pointer are drawn for the screen's own pixels:
lines stay crisp and words sharp at 1.25 and 1.5 as at 2. A layout
gives each screen of one set
its corner on the desktop, and is used when exactly those screens are
in use: your desk and a meeting room each keep their own. The screens
of a layout must touch and must not overlap. The desktop takes the
settings up when you tell it to read them again, with no window lost.

A program that names its windows to the desktop has them shown where
you left them the next time: on the same screen, at the same place and
size, maximized or snapped as they were.

A desktop on which nothing moves draws nothing and uses no processor
time. When something changes, only the changed part of a screen is
drawn.

## Who can start it

The screens belong to the person in front of them. `desktop` asks
consoled for them, and consoled lends them to a program started from
the console that shows, and to root. Typed at a console that is not
showing, or over SSH as yourself, `desktop` says so and ends:

```
desktop: the desktop is started by root, or from the console that shows on the screens
```

Only one program has the screens at a time. While a desktop runs, a
second `desktop` is told:

```
desktop: another program has the screens, or no screen shows the consoles
```

The desktop runs as you, with your rights and no more. It is handed
the screens by consoled and the keyboards and mice by inputd, and both
are silent for it whenever it is not the one showing.

## Programs for the desktop

A program draws its windows as a Wayland client. `desktop` starts its
program with two variables set, which every Wayland library reads:
`WAYLAND_DISPLAY`, the name of the desktop's socket, and
`XDG_RUNTIME_DIR`, the folder it is in, which is yours alone
(`/tmp/runtime-N` for the account of number N, unless your environment
names another). A program you start later from another console finds
the desktop with the same two variables.

windowd(1) lists the protocols a program can use. A program that breaks
a rule of the protocol loses its connection and its windows, and the
desktop and the other programs go on.

## The terminal

`terminal` is the desktop's terminal: your shell in a window, with a
tab for each shell. It is part of the system, in every Dukovo, and is
updated with it, so there is nothing to install:

```
$ desktop terminal
```

The tabs lie in the window's title bar, beside its buttons. Each is
named by what runs in it, or by its folder at a prompt.

| Key | What it does |
|---|---|
| Ctrl+Shift+T | Opens a tab, in the folder of the tab in front |
| Ctrl+Shift+W | Closes the tab in front |
| Ctrl+Tab, Ctrl+Shift+Tab | Goes to the next tab, or the one before |
| Ctrl+Alt+1 to 9 | Goes to the tab at that place; 9 is the last |
| Ctrl+Shift+N | Opens another window |
| Ctrl+C | Copies what is selected; with nothing selected it interrupts, as always |
| Ctrl+V | Pastes |
| Shift+PageUp, Shift+PageDown | Shows a page further back, or further on |
| Ctrl++, Ctrl+-, Ctrl+0 | Makes the text larger, smaller, or as it started |

With the mouse: drag to select, double-click for a word, triple-click
for a line, and the right button copies what is selected or pastes
when nothing is. The wheel scrolls back through the last 10,000 lines
of a tab. A tab can be dragged along the row to another place, and
its cross or the middle button closes it.

If you chose a full title bar, for every window (*Settings*, below)
or with *Full title bar for this app* in the terminal's window menu,
the tabs lie in a row of the window's own beneath the bar. In the bar
the tabs go with the look you chose ([Looks](#looks)): pale with dark
names on the light scheme's bar, black with white lines in high
contrast. The tab in front is always the color of the page it belongs
to.

If the window server is started again, the terminal keeps every tab
and what runs in it, and its window comes back where it was (*If
something is restarted*, below). terminal(1) has every key and what
the terminal answers a program.

## Games

The catalog has five games for the desktop, each a bundle of its own
([Bundles and permissions](bundles.md)). Each asks to show windows and
for nothing else: it has no network and no files but those in its own
folder and those you hand it.

```
$ bundle install meander
$ desktop meander
```

The first time a game opens it shows the game itself and says what to
press; from then on it opens on its home page, with everything there is to
choose. Suit Yourself, with five games in it, always does.

Each follows the desktop's look, light, dark or high contrast. When a
game's window loses the keyboard or the computer sleeps, Meander, Rubble
Rebound and Zenith Zappers pause, and go on from their card; in Mine
Mosaic and Suit Yourself only the clock stands, and everything stays in
sight. Each keeps its results, its preferences and the game under way in
its own folder, which none of your other programs reaches ([What an app
keeps](bundles.md#what-an-app-keeps)). Each tells the screen reader ([The
screen reader and braille](#the-screen-reader-and-braille)) what happens.

<!-- guide: org.dukovo.meander -->

### Meander

*Meander* is a snake game in a garden at night: the snake grows with each
berry, a flower opens where it ate, and the game ends when it hits a wall or
a body.

- **Classic** is one garden for as long as you last, in three sizes, with
  walls or edges that wrap around, at three speeds. After every fifth berry a
  golden one comes for a short while, worth more the sooner you reach it.
- **Mazes** are twenty, in four gardens: hedges; water with bridges; gates and
  one-way turnstiles; and night, where you see only what lies near a light.
- **Today's garden** is the same for everybody, and **two players** play at
  one keyboard.

The arrow keys, W A S D and the number pad turn the snake, a press in the
garden turns it toward the pointer, Space pauses, L says where the berry is,
and F1 shows how to play. The keys can be changed, and help with playing,
such as a slower game, can be turned on; such a game is listed apart from the
best ones. A game you leave comes back as it was.

`meander --text` plays in a terminal, also on a console or over SSH, and
`meander` does the same by itself where no window can open. It has the same
choices, results and game under way; a game is in one place at a time.
`meander --plain` plays in lines, for a screen reader.

<!-- guide: org.dukovo.rubble -->

### Rubble Rebound

*Rubble Rebound* is a brick-breaker in which the walls stand on something. A
brick holds while others join it to the top, a side or iron; break what holds,
and the whole piece comes down. Powers drop out of bricks: a wider paddle, a
slower ball, three balls, a ball that sticks, or another life.

- **The journey** is 24 levels in four places, Quarry, Old Town, Glassworks and
  Summit. Any level you have reached can be started by itself.
- **Your walls** are ones you build, open or are given. The builder says what
  is wrong while you draw, and tries the wall at once.
- A wall is a small text file ending in `.rubble`. Save one as a file and hand
  it on; open one, or drop it on the window, to have it among yours.

Move the paddle with the mouse, a finger, the arrow keys or A and D, and send
the ball with a press or Space. P pauses and F1 shows how to play. The keys can
be changed, and help with playing, such as a slower ball or a solid ground, can
be turned on; such a game is listed apart from the best ones. A game you leave
comes back as it was. rubble(6) has every key and the files.

<!-- guide: org.dukovo.zappers -->

### Zenith Zappers

*Zenith Zappers* is a shooter under the night sky: drones hang in the shape of
a constellation and dive at your ship, which moves freely in the lower part of
the field. Shooting diving drones fills the **Zap**, a bolt that leaps from
drone to drone.

- **Twenty stages**, each cleared one joining the stars of its figure in your
  sky, in gold when no ship was lost. Any stage you have reached can be played
  by itself.
- **Four bosses** stand on every fifth stage, and a new game starts after the
  last one you beat.
- After the twentieth stage comes **Endless**, harder each round.

Steer with the mouse or with the arrow keys or W A S D. Hold Space or the left
button to fire; X or the right button sends the Zap. On a touch screen the ship
goes with one finger, and a second sends the Zap. P pauses and F1 shows how to
play. The keys can be changed, and help with playing, such as a slower game or
a ship that fires by itself, can be turned on; such a game is listed apart from
the best ones. A game you leave comes back as it was. zappers(6) has every key
and the files.

<!-- guide: org.dukovo.mosaic -->

### Mine Mosaic

*Mine Mosaic* finds the mines on a board of tiles by the numbers the open
tiles show, and each board you clear turns out to be one of twenty-four
pictures.

- Boards are small, medium, large or your own size. **Never a guess**, the
  first choice, lays a board that can be cleared by reasoning alone; **Any
  board** lays the mines by chance.
- After a loss, **Why?** shows the safe tile you could have known and how, or
  says that it was bad luck. "Go on anyway" plays on without a time.
- **Today's board** is the same for everybody, and a missed day can be made up
  for a week. Your pictures can be saved.

A press opens a tile and a right press flags it; flag mode swaps the two, for
one button or a finger. The whole game plays by keys and with a screen reader,
and F1 shows how. A board you leave comes back as it was.

<!-- guide: org.dukovo.suits -->

### Suit Yourself

*Suit Yourself* is five games of solitaire, Klondike, Spider, FreeCell,
TriPeaks and Pyramid, with one deck, four cloths and four card backs, and two
or four colors of suits.

- **Each of the five keeps its own game under way**, and there is a deal of
  the day.
- Klondike can deal only games that **can be won**, which is the first choice.
- The **way back** is a line of the whole game under the table: go to any
  moment of it, or undo one move at a time.
- When no move is left that changes anything, it says that the game can't be
  won and offers the last moment to win from. **Hint** shows a move. A game in
  which you took such help is listed apart.

Drag a card, press it once to send it to its best place, or move it by keys;
a screen reader names every card. F1 shows how each solitaire is played.

## Letters of every script

Dukovo has the letters of Latin, Greek and Cyrillic, symbols and emoji. The
letters of the other scripts are in two bundles of the catalog, which every
app, the desktop, the lock screen and the terminal read. An administrator
installs them for everyone, and nothing has to be chosen in an app: a letter
that its own font lacks is taken from them.

`bundle list` says whether a computer has them. To take one away, `elevate
bundle remove ID --for-everyone`; letters that no font has any more show as
boxes.

<!-- guide: org.dukovo.fonts -->

### World Fonts

*World Fonts* has 56 scripts, from Arabic, Hebrew and Devanagari to Thai,
Tibetan and Yi, in 26 MB. They are Noto's fonts, in regular and bold. For
documents and web pages it also has:

- **Noto Serif**, a serif face for Latin, Greek and Cyrillic;
- **Arimo, Tinos and Cousine**, whose letters are as wide as those of Arial,
  Times New Roman and Courier New, so that what was written with those keeps
  its lines and its pages.

`elevate bundle install org.dukovo.fonts --for-everyone`

<!-- guide: org.dukovo.fonts-cjk -->

### Chinese, Japanese and Korean Fonts

These three are as large as all the others together, 40 MB, and so a bundle
of their own. A character that they share is drawn as the language of its text
writes it: in Japan, in Korea, in China, in Taiwan or in Hong Kong.

`elevate bundle install org.dukovo.fonts-cjk --for-everyone`

## Apps

The desktop knows three kinds of program, and learns which one a
program is from the kernel, never from the program:

- **Yours.** The program `desktop` started and what it starts run with
  all you can reach, as a command typed in a shell does.
- **An app.** A bundle's program runs in its sandbox
  ([Bundles and permissions](bundles.md)), which holds nothing of the
  desktop. A bundle that asks to show
  windows says so on its install sheet, *Show windows*, and is given
  the permission `display` with the install. Started from the desktop,
  by its command's name or with `bundle run`, its windows show like
  any other. The desktop knows them as that bundle's whatever the
  program calls itself. A bundle without the permission runs and finds
  no desktop.
- **Root's.** A command run through `elevate` (next section).

To take a bundle's windows away, `bundle revoke ID display`; a run of
it that shows windows stops at once.

## Windows that run as root

`elevate` in the desktop works as at a console, and the command's
windows show on your desktop. So that you can tell them from every
other window, the desktop draws their frame itself, in amber on every
side, with a shield in place of the icon and the word *Administrator*
before the title. No program can draw that frame or any part of it: a
window that paints an amber bar of its own has it inside an ordinary
frame. The list of windows (Alt+Tab) shows the shield and the word on
such a window's row.

The amber is the desktop's own and does not follow the window color
you chose ([Looks](#looks)). If you choose a window color that is
itself near amber, these frames are violet instead, so that the two
can never be taken for one another.

The desktop also keeps such a window apart. What you copy in it can be
pasted only into another window that runs as root, and no program can
send it keys or clicks or read what it shows.

Two things to know:

- `elevate` asks for your password at the system's own prompt, never
  in a window ([Passwords and questions](#passwords-and-questions)).
- The desktop runs as you. An app in its sandbox cannot get at it, so
  against apps the separation holds. A program that runs with your own
  rights could interfere with the desktop itself, as it could with any
  program of yours, so run as root only what you would trust at a
  console. Your password is safe either way: it is never typed into a
  window.

## When the taskbar is not there

With no window open and no taskbar, as when the desktop's own program
stopped, the screen shows one line in its middle: Press Ctrl+Alt+T to
open a terminal. When you signed in at the screen, it adds that
Ctrl+Alt+Delete locks, signs out or shuts down. The line goes when a
window opens or the taskbar is back.

## Signing out with work unsaved

When you sign out, each program is told, and the ones that have
something unsaved say so. If every window closes, you are signed out at
once. Otherwise the sign-out sheet shows over the desktop, headed These
windows have unsaved work, with a row for each window, its program's name
and its title. The sheet has the keys and the mouse while it shows.

- Show brings that window to the front and cancels the sign-out, so that
  you can save.
- Cancel, or Esc, cancels the sign-out. The windows in the sheet stay open
  as they were. Programs that had nothing unsaved have closed by then and
  stay closed, and so does one that keeps your unsaved words itself, such as
  the Text editor: they are there when you open it again.
- Sign out anyway signs out and loses what is not saved.

A program that does not answer in five seconds is treated as one that
cannot be asked, and its windows are listed. A program with something
unsaved in one window may leave its other windows open as well: the sheet
does not list those. When the computer shuts down or restarts for another
reason, such as `shutdown` in a terminal, an update at night or Restart at
the lock screen, there is no sheet: the programs are told, and the session
ends a few seconds later whatever is open.

## Confirming it is you

A program may ask the system to confirm that you are at the computer,
before it shows something private. It never sees your password: the
system's own prompt asks for it, as in the next section. A program can
ask only from the window you are working in, right after you pressed a
key or a mouse button in it. A program you just refused cannot ask again
for ten seconds.

## Passwords and questions

No window ever asks for your password, and none asks whether an app
may have a permission. Both are asked by the system itself, on the
bottom line of the console the desktop stands in, where no program can
draw or read a key.

When `elevate` needs your password, or an app's permission is asked
about, the desktop shows a notice in the corner where notifications
show, in colors no notification has:

> **A password is asked for**
> Press Ctrl Alt Delete to type it at the system's own prompt.

Press Ctrl+Alt+Delete. The console shows, with the prompt on its
bottom line. Type the password and press Enter, or press Esc to close
the prompt, and the desktop is back as it was. For a permission's
question the notice says *An answer is asked for*, and you answer with
the letter the prompt names.

The notice is the desktop's own. No program can show it, and a click
on it does nothing: it only tells you that the system is waiting. The
key is what makes the prompt trustworthy. No program is ever given
Ctrl+Alt+Delete and none can stop it, so whatever a window shows, what
you type after pressing it goes to the system alone. If a window asks
for your password, do not type it there.

An administrator can make that a rule for the whole machine. With

```
secure-key = "required"
```

in `/system/settings/console/prompt.toml`, and `elevate service
consoled reload`, a password prompt takes nothing typed until the key
was pressed, at a console as well: its line says `Ctrl+Alt+Delete:
type it` until then (prompt.toml(5)).

## Notifications

A notification a program sends, as with `notify-send`, shows as a
banner. With the taskbar, banners stand at the bottom right beside the
notification area, at most three, for six seconds unless the program asked
for another time or you set one. A banner can have buttons and a field to
reply in. Its ✕ puts it into the center, where it waits for you. The first
notifications of an app ask whether to keep them: *Keep*, *Quietly* (in the
center only) or *Turn off*.

While an app sees your screen or one of your windows, as in a call, a sign at
the bottom of the screen says which app and what it sees, and has *Stop*. The
notification area has a mark for it as well: press it for the list. What an
app is given never has your notifications in it, nor the center.

Without the taskbar, or while it has stopped, a banner shows in the top
right corner of the screen the pointer is on: an
icon, the program's name, the title and a few lines of the text.

- A banner goes by itself after five seconds, or after the time its
  program asked for. Click it to dismiss it sooner, or press
  Super+Shift+N, which closes all that show.
- A critical one, with a red ring around it, stays until you click
  it.
- At most four show at a time, the newest nearest the corner. The rest
  wait their turn, critical ones first.
- A banner never takes the keyboard from the window you type in.

You see your own programs' notifications and the system's. Another
person's programs cannot put words on your screens, nor read what
yours send. `notifications` lists yours and the system's.

Where and for how long they show is yours to set:

```
{
  "notifications": {
    "position": "bottom-right",
    "timeout_seconds": 10
  }
}
```

The corner is for a desktop with no taskbar, and for one whose taskbar has
stopped. The seconds count with the taskbar too.

## The center and quick settings

The clock, the bell, the marks of the network, sound and battery, Super+N
and a tap of four fingers open the center beside the screen's edge. It and
the Super menu are not open together: opening one closes the other.

- At the top are the quick settings: do not disturb, night light, dark
  theme, accessibility, power mode and network, then the volume and the
  output it plays on, the brightness and the battery. The gear chooses the
  tiles and their order.
- Below them are your notifications, grouped by sender. More than three of
  one are folded into one line. *Clear all* removes them.
- At the foot is the month.

A right press on a mark is the short way to what you change most: the
output that plays, the power mode, an hour of quiet, the address of the
computer. *Choose which icons show...* there hides the marks you do not need
behind a small arrow, and a right press on the clock adds the seconds or
takes the date away.

Do not disturb can be on for an hour, until tomorrow morning or until you
turn it off; `notifications set schedule` gives it hours (notifications(1)).

## Sticks and cards

A USB stick or a memory card you put in is mounted, and a notification says
so, with *Open* and *Eject*. While it is there, a sign in the notification
area lists it with its free room. Eject it before you pull it out. If a
program still uses it, you are told which.

## Pictures of the screen

Press Print, or Super+Shift+S. The screens stand still and dim, and a bar at the
bottom offers what the picture is of:

- **Area**: drag to mark a part. Letting go takes it. Hold Alt as you let go, and
  the frame stays: pull its handles, move it with the arrow keys by one dot, or
  with Ctrl by 16, and press Enter. Shift keeps its shape. The next time you press
  Print the frame is where it was, and Enter takes the same part again.
- **Window**: click the one that is lit. *Shadow* has its shadow in the picture.
- **Screen**: the one the pointer is on.

Beside the pointer the dots under it show large, with their place and color; C
copies the color. *At once* opens a list to take the picture after 3 or 10
seconds, which gives you time to open a menu. *Pointer* has the pointer in the
picture. Esc leaves.

The picture is copied, ready to paste, and a small one stands at the corner for
five seconds, or for twenty while the screen reader is on. Press it to open it,
or drag it into a window: a mail, a chat, a folder. A right press offers *Open
with*, *Save as* and *Move to Trash*. When it goes, the picture is saved in
`~/pictures/screenshots`, or in the folder you chose, and a notification says so.
A window that hides its contents, and one that runs as the administrator, are a
plain plate in it. No program can take a picture of the screen unless you allow
it and pick what it sees. An AI client can only ask you for one, which you mark
and send yourself ([AI clients](ai-clients.md#your-desktop)).

With the keys alone, Tab goes through the bar and Space presses a choice. The
arrows move the frame, or go from window to window or from screen to screen, and
Enter takes what is marked. The screen reader says each of them, and what was
taken with its size. Super+A puts the keyboard on the small picture: Enter opens
it, the menu key has the rest, and Super+A or Esc goes back. Once it is gone, its
notification is in the notification center (Super+N).

The gear on the bar opens **Settings > Screen capture**: where the pictures go,
whether the bar begins with what you took last, whether a frame waits for Enter
without Alt, and whether a window's shadow and the pointer are in the picture.
A folder that is not there, such as one on a drive that is not plugged in, is
said to be gone below its path.

## A color of the screen

Some apps let you pick a color from the screen. The screens stand still, and
what is around the pointer shows large in a box, with the color's code and its
name. Click the color, or go there with the arrow keys (with Shift ten pixels
at a time) and press Enter. Esc leaves. A box on top says which app wants the
color. It gets that one color and nothing else of your screen. Where the box
says "Hidden", something is there that no app may see.

## Cards that ask you

Some things are yours to decide at the moment they come up. The first time
an app wants a key that works in every window, for example, the desktop
asks you on a card near the top of the screen: which app, what for, and
which key.

- The desktop draws the card itself, in front of everything else. No
  program can cover it or press its buttons.
- Keep typing if you like: the card never takes the keyboard. Click a
  button, or press Super+A to put the keyboard on the card. It starts on
  the button that says no; Tab goes on and Enter presses.
- For the first half second a click does nothing, so a card that comes up
  under your pointer is not answered by accident.
- If you do nothing for a minute, the answer is no. With *More time to read
  messages that go away* on in Settings, you have three minutes. Nothing is
  asked while the screen is locked.

With the screen reader on, a card is read out as it appears. With the
magnifier on, the view goes to the card as it appears.

## AI clients

While an AI client acts for you, its name shows on the title bar of the
window it acts in and in a corner of the first screen, and stays for ten
seconds after. Press either mark, or Super+A while no card asks, to see
what each client is doing. The list scrolls with the arrow keys, the wheel
or a drag, and its last line opens the log of what they did. What they
may do is yours to say ([What AI clients may do](ai-clients.md)).

Below each client, **What it did** shows the settings that it changed last, and
**Put back its last changes** gives them the values they had. What a client did
in apps and files is in the log.

To end it all at once, press Super+Shift+Esc, or **Stop all AI clients** in that
list. What was asked is a no, and nothing is done for a client any more. The
corner says **AI clients are stopped** until you press it and choose **Let AI
clients go on**, also after you signed out or started the computer again.

If the clients changed settings since they began, or work with an
administrator's rights that they began is not done yet, a card asks what becomes
of it. **Go on** lets the clients go on. **Stop and put back** gives the settings
the values they had, and says which could not be put back, for example because
you changed them yourself since. **Stay stopped** leaves everything as it is; you
find the question again in the list in the corner. What the clients did in apps
and files is not put back.

A client can ask to have windows shown, moved, laid side by side or closed, a
desktop made, or an app opened. The card says which windows and names their
apps, and has a small picture of how they will lie. A window that is private or
an administrator's is never touched. While you hold a mouse button, or have just
moved the pointer to where a window would come up, a client that need not ask
has to wait.

A client can also ask to put a text on the clipboard. When you paste such a text
in the terminal, it first says **Copied by an AI client** and which one, since
what is pasted there can run. Paste again to use it, or press Esc.

## The screen reader and braille

With the screen reader on, or a braille display plugged in, the
desktop is read to you: the window that has the keyboard, the thing in
it the keyboard is on, what a terminal's programs write, and each
notification. Super+Ctrl+S turns the reader on and off, and `reader on`
has it start with the computer ([The screen reader](screen-reader.md),
[Braille displays](braille-displays.md)).

## Copy and paste

Programs copy and paste between their windows with the keys their
toolkit uses, Ctrl+C and Ctrl+V in most. The desktop has one
clipboard:

- A program copies while its window has the keyboard, and the window
  that has the keyboard pastes.
- A program in the background is told nothing of what you copy. A
  clipboard manager, which has to see every copy, is one of your own
  programs, or an app with the permission `clipboard.read`, *Read the
  clipboard while not in front*, which you are asked about the first
  time the app runs.
- What a window that runs as root copies stays among such windows.
- The copy lives in the program that made it. When that program ends,
  the clipboard is empty.

Text, pictures and files can also be dragged from one program's window into
another's. The program under the pointer learns what you carry only when you let
go there. There is no second clipboard for selected text and the middle mouse
button.

## If something is restarted

The desktop is made to outlast the parts it is built from.

**The window server.** `desktop` is a small program that keeps your
desktop and starts the window server, windowd, which draws it. If the
window server ends without you having ended the desktop, as after an
update of it or a fault, `desktop` starts another in its place. The
screens keep the old picture until the new one draws, and no console
shows between. A program has to connect again to show its windows; a
window with a name of its own (windowd(1), *WINDOWS' PLACES*) that
shows again within 30 seconds is put back on its desktop, at its place
and size, maximized, snapped or minimized as it was. The desktops of
each screen are as they were.

The terminal does so: its tabs and what runs in them go on while there
is no window server, and its window is back with all of them when the
new one draws. An app's windows can come back too, since `bundle`
brings the app's socket to the new window server with the same
permissions.

To start the window server again yourself, as after installing a new
one:

```
$ pkill -USR2 -x desktop
```

A window server that keeps failing is not started for ever: after
three starts within a minute the desktop ends, and `desktop` says why
at the console.

**consoled.** The desktop does not depend on consoled once it has the
screens. If consoled ends, or an administrator restarts it, the
desktop and its windows stay, and the keys keep reaching them. About a
second later the desktop asks the new consoled for its console again,
and from then on Ctrl+Alt+F1 to F12 switch between the consoles and
the desktop as before. That holds for a desktop root started. Your
own desktop belongs to your sign-in at the console, which ends when
consoled does, and the desktop ends with it.

**inputd.** If inputd is restarted, the keyboards and mice you were
using go on working, and the desktop asks the new inputd for them
again. Devices you plug in afterwards work too.

**notifyd.** While notifyd is away no notification shows. The desktop
looks for it again by itself.
