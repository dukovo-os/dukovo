windowd-theme(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

windowd-theme - a theme of the desktop: the sizes, colors and fonts of the windows' frames, the menus, the notifications and the tips

# SYNOPSIS

_/system/resources/themes/NAME.toml_

_~/.config/windowd/themes/NAME.toml_

# DESCRIPTION

A theme says how the desktop draws what is its own (*windowd*(1),
*LOOKS*): the frame around every window, the window menu and the lists
of windows, the notifications and the tips. It is a TOML file (ADR
0870).

One theme, *dukovo*, is built into the desktop. Its file is installed
as _/system/resources/themes/dukovo.toml_, to read and to copy from;
the desktop draws with the text it has built in whatever is on the
disk.

A person chooses a theme by its name, *look.name* of *windowd.json*(5).
The desktop looks for a file of that name among the person's themes,
then the system's, and lays the first it finds over the built-in theme
key by key. A theme file therefore holds only what it changes:

```
# ~/.config/windowd/themes/plum.toml
[colors]
plum = "#8E4585"

[light]
ground = "#E6DCE6"
```

This theme is the built-in one with one more window color to choose,
and another desktop behind the windows of its light scheme. A file
named _dukovo.toml_ is laid over the built-in theme too.

# VALUES

A color is *"#RRGGBB"*, or *"#RRGGBBAA"* to let what is under it
show: *"#00000059"* is black that covers 35 parts in 100.

A size is a whole number of pixels of a screen at scale 1. On a
screen at another scale (*windowd.json*(5)) each size is that many
times the scale, to the nearest pixel, a half upwards: a bar of 34 is
43 pixels at 1.25 and 51 at 1.5, and a line of 1 is one pixel at 1.25
and two at 1.5.

A fill runs from the top of a box to its bottom:

```
fill = { top = "#3E5C7E", knee = [41, "#1B3558"], bottom = "#122640" }
```

It goes from *top* to *bottom* evenly, or by way of *knee*, a row and
the color there, if it has one.

A button is glass: four colors from its top to its bottom, of which
the second is just above its middle and the third just below, and the
ring inside its edge:

```
buttons = { stops = ["#A9BDD4", "#6C87A6", "#3F5B7D", "#5D7FA6"], ring = "#C3D3E6" }
```

# SCHEMES

A theme has three schemes (ADR 0871), of which a person chooses one
with *look.theme*: dark, light and high contrast.

The keys outside any table, and the tables whose names do not start
with a scheme's, are the dark scheme. The tables *[light]* and
*[high-contrast]* hold what differs in those schemes and are laid over
the dark scheme key by key: *[light]* holds the keys that stand
outside any table, *[light.active]* is laid over *[active]*,
*[light.panel]* over *[panel]*, and so on.

Beside its scheme a person chooses whether the frames are of glass
(*GLASS* below), which the dark and the light scheme each have.

# THE WINDOW COLOR

*[designed]*
	What the colors of *[active]* and *[inactive]* were designed for:
	*color*, one of the names of *[colors]* or a color; *intensity*,
	of 100; and *contrast*, the least a title stands out from its bar,
	in 10ths to one (45 is 4.5 to one). It is one table for all three
	schemes.

*[colors]*
	The window colors a person chooses by name with *look.color*,
	each a name and a color. A theme file adds names and may give a
	name of the built-in theme another color.

When a person chooses another window color or intensity than the
designed ones, every color of *[active]* and *[inactive]* but a
title and a close button of the window worked in, and *content-ring*,
are turned to it (ADR 0872): the hue goes round as far as the chosen
color is from the designed one, and the strength and the lightness
follow. The frame is then made darker or lighter, as little as it
takes, until its title stands out by *contrast*. A theme's maker draws
the frame once in each scheme, in the designed color.

*turns*
	Whether the scheme takes the window color at all. *false* in the
	built-in high contrast scheme.

*edges-turn*
	Whether a frame's *outline* and *mark*, and *content-line* and
	*button-line*, take it too. *true* in the built-in light scheme.

*lightness*
	How much of the difference in lightness between the chosen color
	and the designed one the frame takes, in 100ths.

# THE FRAME

Outside any table:

*ground*
	The desktop where no window is.

*border*, *bar*, *radius*
	How wide the frame is at the sides and the bottom, how high the
	title bar is, and how round the frame's corners are.

*content-ring*, *content-line*
	The two lines around a window's own pixels, the outer and the
	inner.

*icon-at*, *icon-side*, *icon*, *title-gap*
	Where the icon is from the frame's corner, how large it is, its
	three colors (ground, mark and light), and the space between it
	and the title.

*button-height*, *button-widths*, *buttons-right*, *button-radius*, *button-line*
	The buttons: their height, the widths of minimize, maximize and
	close, the space right of them, how round the group's corners are,
	and the line around each.

*mark-side*, *mark-stroke-tenths*
	The size of a button's mark and how thick its lines are, in 10ths
	of a pixel.

*lit*, *dimmed*
	How far a button's fill goes towards white under the pointer and
	towards black while pressed, of 255, in a tone that gives no *hot*
	or *pressed* of its own.

*grab*, *corner*, *top-edge*, *drag-strip*
	Where the pointer resizes and moves a window: how far outside the
	frame an edge is still taken, how long a corner is, how many of the
	bar's top rows resize, and how much of a shared bar's width always
	moves the window.

*reading-mark-color*
	The box around what the screen reader reads (*desktop-reader*(8)).
	A dark line is drawn outside it, so that it shows on any ground.

*lens-border-color*
	The line around the magnifier's lens (*desktop*(1), *MAGNIFIER*).
	A dark line is drawn outside it too.

The tables *[active]*, the frame of the window a person works in, and
*[inactive]*, the frames of the others:

*fill*
	The frame's fill, over all its rows.

*line*, *line-width*, *line-inset*
	The line inside the frame's edge, how wide it is and how far in.

*outline*, *edge*
	The line outside the frame, and how wide it is.

*title*, *title-shadow*
	The title, and its copy a row lower that sets it off. A shadow that
	covers nothing is not drawn.

*shadow-rows*, *shadow*
	How many rows under the frame its shadow shows, and its color.

*mark*, *close-mark*, *hot-mark*
	The marks on minimize and maximize, on close, and on a button under
	the pointer or pressed if that is another.

*buttons*, *close*
	The glass of minimize and maximize, and of close.

*hot*, *pressed*, *close-hot*, *close-pressed*
	The glass of a button under the pointer and while pressed, for a
	tone that does not want *lit* and *dimmed*. A button's fill fades
	between the two (*look.motion*).

# AN ADMINISTRATOR'S WINDOWS

*[elevated]* is the frame of a window whose program runs as an
administrator in a desktop that is not the administrator's (ADR 0843),
with *[elevated.active]* and *[elevated.inactive]* as *[active]* and
*[inactive]* above. It never takes the window color. Its own keys:

*content-ring*, *button-line*
	As outside the tables, for these frames.

*shield*, *shield-edge*
	The shield in the icon's place: its two colors and its edge.

*word-fill*, *word-line*, *word-color*, *word-radius*, *word-room*
	The word ADMINISTRATOR before the title: its box, the box's line and
	the word's color (each of the active window, then of the others),
	how round the box is and the room around the word.

*[elevated-alternate]* is laid over *[elevated]* when the window
color a person chose is of a hue within 50 degrees of
*[elevated.active]*'s *line*, so that the two cannot be taken for one
another (ADR 0875).

# GLASS

A person may have the frames drawn as glass (*look.frame* of
*windowd.json*(5), ADR 0879). A frame's *fill* is then a tint, a fill
of colors that cover in part, over a blurred picture of what lies
beneath the frame: the desktop and the windows behind it.

*[glass]* holds what the theme's frame of glass has otherwise than
its ordinary frame. When glass is chosen it is laid over the scheme
key by key, as the schemes are laid over one another: the keys of
*[glass]* over those outside any table, *[glass.active]* over
*[active]*, *[glass.inactive]* over *[inactive]*. *[light.glass]*
holds what differs from that in the light scheme. The high contrast
scheme has no glass.

*[glass.pane]* is what only a frame of glass has, and stands nowhere
else. Where a key holds two values, the first is of the window a
person works in and the second of the others.

*blur*
	How far what lies beneath is blurred, from 0 to 64.

*saturate*, *brighten*
	How strong and how light its colors are made, in 100ths: from 0
	to 300, and from 50 to 200. At 100 they are as they were.

*sheen-rows*, *sheen*, *sheen-others*
	The sheen over the frame's top rows: how many rows, no more than
	the bar has; its fill; and how much of it the other windows'
	frames have, in 100ths.

*highlight*
	The bright line along the frame's top, inside its edge.

*glow*, *glow-color*
	The light inside the edge of the window a person works in: how far
	in it reaches, from 0 to 64, and its color at the edge, which
	takes the window color.

*warm-ring*, *warm-ring-color*
	The ring just outside that window's frame: how wide it is, from 0
	to 8, and its color.

*warm-halo*, *warm-halo-color*
	The light around that frame: how far it fades out, from 0 to 64,
	and its color at the frame. Neither it nor the ring takes the
	window color.

*shadow*
	The shadows the frames cast, each as *{ down, blur, color }*: how
	far below the frame it lies, from 0 to 64; how far past the frame's
	edge it fades out, from 0 to 96; and its color where it is
	darkest.

*grain*
	How far a pixel of the frame may differ from the next by the
	grain, of 255: from 0 to 32. A little of it keeps a smooth fill
	from showing bands.

*button-glow*, *button-glow-colors*
	The light around a button under the pointer: how far it fades out,
	from 0 to 32, and its color around minimize and maximize, which
	takes the window color, and around close.

*title-halo*
	How far the title's shadow spreads around its letters, from 0 to
	16, so that the title reads over whatever shows through. Its color
	is the tone's *title-shadow*.

*boxes*
	The shadow that a menu, a list, a notification and a tip cast while
	glass is chosen, written as one of *shadow*. They are solid, and
	their own *shadow-rows* are then not drawn.

A frame of glass has no *shadow-rows* under it: the *pane*'s shadow
is its shadow. A window that is maximized casts none and has no warm
light. The frame of an administrator's window keeps its
own fill, which covers, and casts the same shadow.

# MENUS AND LISTS

*[panel]* is the window menu, the list of windows and the picker of
layouts under a maximize button:

*fill*, *line*, *rule*, *outline*, *shadow-rows*, *shadow*
	The box: its fill, the line inside its edge, the rule between
	groups of rows, and the line and the shadow outside it.

*menu-width*, *list-width*, *radius*, *padding*, *margin*
	How wide a menu and a list are, how round the box is, the room
	inside it, and how near a screen's edge it may come.

*row*, *row-radius*, *gap*, *gap-inset*, *indent*
	A row's height and corners, the height of the gap between groups
	and how far its rule stops short of the box, and where a row's
	words start.

*words*, *words-off*, *key*
	A row's words, the words of a row that cannot be chosen, and the
	key at a row's end.

*chosen*, *chosen-line*, *chosen-words*, *chosen-key*
	The row that is chosen: its fill, its line, its words and its key.

*picture*, *picture-gap*, *picture-room*, *caption-room*, *target*, *target-line*
	The picker of layouts: the size of a layout's picture, the space
	between pictures and inside one, the room under the name at the
	picker's head, and the fill and the line of a part of a layout.

# NOTIFICATIONS

*[banner]* is a notification, and the notice that a password or an
answer is asked for at a console (*desktop*(1), *NOTIFICATIONS*):

*margin*, *width*, *gap*, *radius*, *padding*
	How far from the screen's corner banners stack, how wide one is,
	the space between two, how round, and the room inside: at the
	sides, above and below.

*icon-side*, *icon-down*, *icon-gap*, *line-gap*, *body-gap*, *body-lines*
	The icon's size and place, the space between lines, the space
	above the body, and the most lines a body has.

*fill*, *line*, *outline*, *ring*, *critical-ring*, *shadow-rows*, *shadow*
	The box; a critical notification has a ring *ring* pixels wide in
	*critical-ring*.

*from*, *title*, *body*, *icon*, *warning*
	The colors of the sender's name, the title and the body, and the
	three colors of the icon and of a critical one's.

*ask-fill*, *ask-ring*, *ask-from*, *ask-icon*, *key-fill*, *key-words*, *key-radius*, *key-room*
	The notice that something is asked for: its fill, ring, heading
	and icon, and the box that shows a key in its words.

# TIPS

*[tip]* is the name of a button, shown under it when the pointer
rests on it:

*fill*, *line*, *outline*, *words*, *radius*, *room*
	The box, the name's color, and the room around the name: at the
	sides, then above and below.

*below*
	How far under the button the tip shows.

*shadow-rows*, *shadow*
	The shadow under it.

# TABS

*[tabs]* is the bar of tabs in the title bar of a frame that several
windows of a program share (*windowd*(1), *TABS*):

*height*, *radius*, *widest*, *least*, *between*
	How high a tab is, how round its upper corners, how wide it is at the
	most, and at the least before arrows lead to those that do not fit,
	and the room between two.

*room*, *gap*, *icon-side*, *sign*, *stroke-tenths*
	The room at a tab's sides and between the things in it, the sides of
	the icon and of the plate behind a cross, the plus and an arrow, and
	the thickness of their strokes in tenths of a pixel.

*dot*, *edited*
	How wide the dot of changes not saved is, and its color.

*front*, *front-line*, *top-rows*, *top*
	The tab that shows: its fill, its line, and how many rows along its
	top are in a color of their own.

*other*, *line*, *lit*
	The fill and the line of the other tabs, and the fill of one under the
	pointer.

*sign-lit*, *sign-pressed*, *sign-line*, *sign-pressed-ink*
	The plate of a sign under the pointer and of a pressed one, the line of
	both, and the strokes of a pressed one if the title's color does not
	read there.

*mark-width*, *mark*, *outline*
	The line that shows where a dragged tab goes, and the dashes around the
	window that it makes.

# THE LEVEL

*[level]* is the box shown near the bottom of a screen for a moment when
the brightness changes, the touchpads are turned off or on, or the
charger is plugged in or pulled (*windowd*(1), *LAPTOPS*):

*width*, *padding*, *radius*, *gap*, *lift*
	How wide the box is, the room inside it (at the sides, then above
	and below), how round, the room between the icon, the bar and the
	percent, and how far above the screen's bottom it shows.

*icon-side*, *bar-height*, *bar-radius*, *percent-width*
	The icon's size, the bar's height and roundness, and the column
	the percent is written in.

*fill*, *line*, *words*, *shadow-rows*, *shadow*
	The box, its line, the color of the percent and of a word that
	takes the bar's place, and the shadow under it.

*track*, *track-line*, *bar*
	The bar's track and its line, and the bar's two colors, from its
	left end to its right.

*sun*, *icon-line*, *icon-back*, *off*
	The brightness's sun, the outline of the battery and of the
	touchpad, the fill of the battery's body, and the stroke through a
	touchpad that is off.

*good*, *warn*, *wrong*, *bolt*
	The battery's charge when there is plenty, at 10 percent or less
	and at 5 percent or less, and the bolt of one that charges: its
	fill and its edge.

# APP TOKENS

*[app]* holds the tokens of the programs' own windows, which windowd
tells every program that asks (*dukovo-look*(7)). A token is a key,
written as a dotted key, with a value of the kind it has:

*text*, *muted*, *instruction*, *category*, *link*, *link-hover*
	The colors of body text, captions, a main instruction, a category
	heading and a link, and of a link under the pointer.

*accent*, *on-accent*, *focus*
	The accent fill, the text on it, and the ring around what has the
	keyboard.

*ok*, *warn*, *bad*, *ok-soft*, *warn-soft*, *bad-soft*
	The colors of success, caution and failure, and the ground each
	has in a message.

*background*, *page*, *pane*, *area*, *area-border*, *sunken*, *border*, *control*
	The grounds, the line between them, and the fill of a control.

*button.fill.1* to *button.fill.4*, *button.border*, *button.hover.\**, *button.pressed.\**
	A button's four colors from top to bottom and its edge, and the
	same under the pointer and pressed.

*highlight*, *button.prominent.1* to *button.prominent.4*, *button.prominent.border*, *button.prominent.text*
	What stands out over a scene, such as a game's: the ring around
	what is chosen in it, and the four colors, the edge and the words
	of the one button that goes on.

*segment.chosen.1* to *segment.chosen.4*, *segment.chosen.border*, *segment.chosen.text*
	The four colors, the edge and the words of the chosen part of a
	choice whose parts stand side by side.

*plate.fill*, *plate.border*, *plate.line*
	The ground of words over a scene, which shows through it a little,
	and the outer and the inner line of its edge.

*item.hover.1*, *item.hover.2*, *item.hover.border*, *item.selected.\**
	A list's item under the pointer and one that is chosen.

*field.border-top*, *field.border*
	The edge of a text field: the top line and the others.

*tooltip.fill.1*, *tooltip.fill.2*, *command-bar.1*, *command-bar.2*, *command-bar.border*
	A tip's fill and the command bar's.

*progress.1* to *progress.3*, *progress.paused.1* to *progress.paused.3*, *progress.track*
	A progress bar, one that holds still, and their track.

*slider.fill.1*, *slider.fill.2*
	The top and the bottom of the fill of a slider's filled part and of a
	switch that is on.

*slider.thumb.1*, *slider.thumb.2*, *slider.thumb.border*
	The top and the bottom of the thumb of a slider or a switch, and its
	border.

*placeholder*
	The soft bars and blocks that stand in for content while it loads.

*badge.fill*, *badge.text*
	The ground of a count's badge and its text.

*selection*
	The ground of selected text, which keeps the color of its text; the
	high-contrast scheme draws black text on it.

*label.1* to *label.12*
	The twelve named colors the person chooses from for a calendar, a
	tag or a label: red, orange, yellow, green, mint, teal, blue, indigo,
	purple, pink, brown and gray. Each keeps a contrast of 3:1 with every
	ground of its scheme, so a scheme gives its own lightness for each.

*series.1* to *series.8*
	The colors of a chart's series, in the order the chart names them. A
	ninth series begins again with the first. Each keeps a contrast of 3:1
	with every ground of its scheme; the high-contrast scheme has three
	colors, repeated, since each series has a shape and a dash of its own.

*version.added*, *version.removed*, *version.moved*
	The grounds of the lines of two versions of a text that came, went or
	stand at another place. Text in every color of code keeps a contrast of
	4.5:1 on them.

*version.added-words*, *version.removed-words*
	The grounds of the words in such lines that changed.

*version.gap*
	The hatching where one of the two versions has no line.

*chip.fill*, *chip.border*, *chip.lit*
	The ground and the edge of a chip that is on, such as one thing that a
	list is narrowed to, and what is laid over a chip that the pointer is
	on. The edge keeps a contrast of 3:1 with every ground of its scheme.

*picture.differs*
	What differs between two pictures that are compared. It is drawn over
	the new picture at three tenths of that one's strength, and keeps a
	contrast of 3:1 with it whatever its colors are.

*elevation.dialog*
	The shadow of a dialog: a list of tables with *dx*, *dy*, *blur*,
	*spread* and *color*, which is empty for a shadow it does not have.

*high-contrast.line*
	1 where controls are drawn with a line and no gradient, 0 where
	they are not.

*space.tight*, *space.label*, *space.related*, *space.unrelated*, *space.margin*, *space.section*, *space.indent*
	The spacing, in pixels.

*corner.field*, *corner.button*, *corner.balloon*, *corner.menu*, *corner.window*
	The radius of a corner.

*control-size.height*, *control-size.button-width*, *control-size.row*, *control-size.progress*
	The sizes of the controls.

*motion.short*, *motion.medium*, *motion.long*, *motion.ease*
	The durations of motion, in milliseconds, and the curve, four
	numbers.

*font.ui*, *font.mono*, *font.brand*
	The families of text: a list of names, tried in order.

*[light.app]* and *[high-contrast.app]* are laid over *[app]* key by
key, as the schemes of the other tables are (*SCHEMES*). A color is
as in *VALUES*. A key that is not an app token and a value of another
kind or out of its range are said by file and key (*MISTAKES*); a token
a theme leaves out has the built-in theme's value.

# WORDS

*[fonts]*
	*family*, the family the desktop's words are set in, and
	*fallback*, a list of families tried after it, in their order, for
	a letter it lacks, before any other installed font. The fonts are
	the files under _/system/resources/fonts_, and those of installed
	bundles for a script these do not write. *"Noto Sans"* in the
	built-in theme (ADR 0873). Without the family the desktop writes
	in the consoles' letters and says so.

*[text]*
	The sizes of the letters, in 10ths of a pixel, from 60 to 960:
	*title*, a window's title; *menu*, a row of a menu or a list;
	*from*, *notice-title* and *body*, a banner's three kinds of words;
	*tip*; *word*, the word ADMINISTRATOR; and *level*, the percent and
	the words of the level. *notice-title-weight*, *word-weight* and
	*level-weight* are the weights of the three that are heavier, where
	400 is plain and 700 bold.

Both tables are one for all three schemes.

# MISTAKES

A mistake in a theme never keeps the desktop from starting. A key the
desktop does not know, a color that is not a color and a size
outside what a frame can be drawn with are said on the desktop's
standard error, by the file and the key, and the key keeps what the
built-in theme has:

```
desktop: /users/ada/.config/windowd/themes/plum.toml: `bar` is refused: `bar` is 400, and may be 20 to 128
desktop: /users/ada/.config/windowd/themes/plum.toml: `ground` is refused: `blue` is not a color: a color is #RRGGBB or #RRGGBBAA
desktop: /users/ada/.config/windowd/themes/plum.toml: `sparkle` is refused: a theme has no key of that name (windowd-theme(5))
desktop: there is no theme plum: no /users/ada/.config/windowd/themes/plum.toml, no /system/resources/themes/plum.toml; the theme is dukovo
```

A key that is refused leaves the file's other keys as they are. A key
may be refused for another's sake: a line wider than the border it lies
in is said by the line's name. Keys that hold only together, as a lower
*bar* and the lower *button-height* it needs, are taken if both are in
the file. A file that is not TOML is said so and is as if it were not
there.

# CHANGING A THEME

The desktop reads the theme again with its settings when it is sent
SIGUSR1 (*windowd.json*(5)), and draws everything that shows anew:

```
pkill -USR1 desktop
```

# FILES

_/system/resources/themes/dukovo.toml_
	The built-in theme's file, with every key and a line on each.

_/system/resources/themes/_
	The system's themes, an administrator's to write.

_~/.config/windowd/themes/_
	The person's own, looked in first.

_/system/resources/fonts/_
	The fonts.

# SEE ALSO

*windowd.json*(5), *windowd*(1), *desktop*(1), *dukovo-look*(7)
